# 文档分页与模型费用

## 部署文档分页

升级前按[备份恢复指南](BACKUP-RESTORE.md)备份数据库。使用本批次的 `rp-db-migrate --apply` 和目标库的 `RP_PG_DSN` 应用迁移，确认版本 `V0026` 已登记。大表建索引可能占用维护窗口。随后同步发布 `rp-doc`、API 和 Web 工作台，确保 API 通过 `RP_DOC_BIN` 找到新版 `rp-doc`。

工作台每页请求 50 条。CLI 与 API 可指定 1 至 100 条。沿用响应的 `next_cursor` 翻页，直到 `has_more` 为 `false`。游标与工作区、是否包含已删除文档的条件绑定；更换条件时从首页读取。分页查询使用现有表，不会自行迁移；旧客户端不传分页参数时仍使用原有响应格式和行为。

```bash
rp-doc list --workspace library --limit 50
rp-doc list --workspace library --limit 50 --cursor "$next_cursor"
```

## 生成限额内的文档摘要

`rp-context assemble --documents` 处理显式选中的文档。设置 `RP_PG_DSN` 和 `RIP_OBJECT_STORE_DIR`，使用独立的 SQLite 路径记录清单。此模式面向本机操作，调用方选择自己有权访问的工作区。

```bash
rp-context assemble --documents --workspace library --db "$context_db" \
  --task-id reading-01 --budget 6000 --text '整理果园记录' \
  --document-id "$document_a" --document-id "$document_b"
rp-context manifest-show --documents --workspace library --db "$context_db" \
  --manifest-id "$manifest_id"
rp-context expand --documents --workspace library --db "$context_db" \
  --manifest-id "$manifest_id" --item-id "$item_id"
```

- 每次可选最多 64 份有效的纯文本或 Markdown 文档。摘要取首段的最多 512 个字符。超过 64 KiB 的文档只尝试纳入引用，正文展开也受此上限约束。
- 标题、转义后的摘要、引用与结构字段都纳入实际序列化后的计量。完全相同的摘要只装入一次，每个纳入的来源仍保留自己的版本与内容哈希。预算不足时先降为仅引用，再移除放不下的条目。`--budget` 是装配总预算，其中只有一部分分给知识摘要。
- 展开操作读清单中固定的版本。SQLite 在同一事务内检查并扣减清单签发时的剩余额度，后续调用无需重新传 `--budget`。文档软删除或固定版本不可读时，展开会报错。
- 装配和展开在本地进行。此入口可以生成供调用方使用的上下文，常规 Agent 运行目前不会自动选择这批文档。

## 启用模型费用控制

`rp-agent` 的 LLM 规划器和工作流的 Agent 节点使用同一套记账逻辑。设置两个不同的绝对路径 `RIP_LLM_BUDGET_FILE` 和 `RIP_LLM_LEDGER_DB`。两项都未设置时沿用原有行为；只设置一项时，LLM 规划器初始化报错。同一工作区的进程要共享一份账本，并对月限额使用一致配置。账本放在运行账号专用的数据目录，生产配置和账本留在 Git 之外。修改配置后让运行进程重新加载。

费用单位是微元，1 元等于 1,000,000 微元。下列 JSON 是模拟费率。应将 `model` 换成与 `RIP_LLM_MODEL` 一致的模型 ID，并填入实际费率和上限。

```json
{
  "project": "library",
  "model": "example-model",
  "price_version": "example-v1",
  "input_micros_per_million": 2000000,
  "output_micros_per_million": 8000000,
  "task_micros": 50000,
  "day_micros": 5000000,
  "month_micros": 100000000
}
```

- 发出请求前按估算输入量和最大输出量预留，检查任务累计、项目日限额与工作区月限额。日、月按预留入账时的 UTC 日期归属。跨运行累计同一任务的额度时复用 `--task-id`，未绑定任务时按运行 ID 单独记账。
- 单次输入和输出上限可分别用 `RIP_LLM_MAX_PROMPT_TOKENS` 与 `RIP_LLM_MAX_OUTPUT_TOKENS` 设置，例如 6000 和 800。`RIP_LLM_TOKENIZER_DIR` 指向生成模型对应的 `tokenizer.json` 所在目录。消息包裹与供应商特有的开销仍为估算，同一规划器实例会按已返回的输入用量向上校准。
- 请求有完整用量时按预留时的费率结算。超出预留的实际费用也会入账，后续请求再按剩余额度判断。超时或用量缺失时保留预留，等待核对。金额按普通输入和输出费率计算，缓存折扣和供应商附加费用需以账单核准。

## 查账和补账

```bash
rp-agent spend report --workspace library
rp-agent spend settle --workspace library --id "$receipt_id" \
  --input-tokens "$confirmed_input" --output-tokens "$confirmed_output"
```

`report` 只读打开已有账本，返回指定工作区与项目的累计金额及最早 100 条待结算记录。补账使用供应商确认的两个 Token 数，确认请求未计费后才能按两个零结算。重复提交同一笔且两个计数都一致时，命令返回原金额。任一计数冲突都会报错。账本记录费率、标识和计数。

## 验证结果

在 PostgreSQL 18.7 中插入 10 万条合成文档，并比较 `V0026` 应用前后的查询耗时。预热后各运行五次 `EXPLAIN ANALYZE`，取执行时间中位数。首页从 41.77 ms 降至 0.33 ms，约第 9 万行后的深页从 18.22 ms 降至 0.35 ms。深页改用复合索引，迁移前后返回相同的 51 条记录，其中 1 条用于判断下一页。该数据只涵盖数据库执行时间。

隔离回归覆盖了游标跨工作区与条件校验、重复摘要保留各来源、固定版本重读、并发展开和费用预留、超额停止、未知用量保留及补账幂等。后续验收包括供应商真实账单对照、百万级数据、SQLite 检索全表读取与长期对话成本。
