# CLI 参考手册（rp-* 12 bin · Phase 9 P9-3 帮助面统一）

| 项       | 值 |
| ---      | --- |
| 状态     | 生效中（P9-3 批次交付；帮助文本以各 bin 实际输出为准，本手册逐条实测对账） |
| 日期     | 2026-11-14 |
| 适用版本 | Phase 9 P9-2 工作树及之后 |
| 相关     | docs/phase9/REST-API-CONTRACT.md（REST 面）、docs/phase9/PHASE9-DESIGN.md（MCP 面）、apps/server/selftest_phase9_rest.sh 第 11 段（帮助面统一口径机器断言）、crates/*/src/bin/*.rs（实现源） |

> rp-* 全族共 13 个 bin：12 个 CLI 入口（本手册逐 bin 覆盖）+ 1 个协议面 rp-mcp（stdio JSON-RPC，非 CLI，见文末注记）。本批次把 12 个 CLI 的帮助面统一为一套口径，并在此给出逐 bin 参考与可复制命令。

## 一、帮助面统一口径（12 bin 全量一致）

1. `--help` / `-h`（argv 任意位置）：用法全文走 **stdout，exit 0**。
2. 误用（无参数、未知子命令、缺必填旗标）：用法全文走 **stderr，exit 2**。
3. 用法骨架统一：首行 `usage: rp-<bin> <synopsis>`；其后 `subcommands:`（或 `commands:` / `flags:`）分节；`exit:` 节声明退出码语义；`help:` 节自指。
4. 机器断言：selftest_phase9_rest.sh 第 11 段实测 12 bin（--help exit 0 + stdout 首行 `usage: rp-<bin>`；无参误用 exit 2）。
5. 统一前差异（本批收口，如实记录）：rp-agent/rp-workflow/rp-context/rp-research/rp-tool/rp-plugin/rp-knowledge-fetch/rp-tool-health 此前不支持 `--help`（只有误用时打 usage exit 2）；rp-review/rp-search-index 此前无参与 `--help` 同路径（stdout exit 0），现无参归误用路径；rp-resolve 此前错误路径不带 usage，现 error + usage 同出。P9-2 发布注记记录的「rp-tool run --help 输出八行用法（exit 2）」按 DOC-STANDARD 快照纪律不回改，行为以本手册与本批 RELEASE 为准（现 exit 0）。

## 二、速览表

| bin | crate | 定位 | --db 缺省 | 构建目标 |
| --- | --- | --- | --- | --- |
| rp-agent | agent-engine | Agent 定义与运行 + 步骤/trace 轨迹 | migrations/dev-p7.db | -p agent-engine --bin rp-agent |
| rp-workflow | workflow-engine | Workflow 定义 CRUD + run 执行与控制 | migrations/dev-p8.db | -p workflow-engine --bin rp-workflow |
| rp-tool | tool-registry | 工具 validate/register/list/get + run/status/cancel（经 rp-mcp 通道） | 必填 | -p tool-registry --bin rp-tool |
| rp-plugin | plugin-orchestrator | 插件生命周期与经 ToolRun 编排的知识摄取 | 必填 | -p plugin-orchestrator --bin rp-plugin |
| rp-context | context-broker | Context 装配/展开/清单/缓存 | migrations/dev-p4.db | -p context-broker --bin rp-context |
| rp-resolve | resource-engine | 资源库关键词解析 | 必填 | -p resource-engine --bin rp-resolve |
| rp-search-index | search-engine | FTS5 索引构建与混合检索 | 派生索引库（--index-db） | -p search-engine --bin rp-search-index |
| rp-review | quality-engine | 治理评审队列（propose/decide/pending/counts） | 必填 | -p quality-engine --bin rp-review |
| rp-research | research-engine | 七能力契约化调用（mock 纯函数） | 无库（Schema 门 + 单行 JSON） | -p research-engine --bin rp-research |
| rp-knowledge-fetch | tool-engine | 知识文档抓取（egress 白名单约束） | 必填 | -p tool-engine --bin rp-knowledge-fetch |
| rp-tool-health | tool-engine | Worker Protocol v1 握手探测 | 无库（spawn worker） | -p tool-engine --bin rp-tool-health |
| rp-ingest | intel-db | Report IR / parsed Document Revision 摄入、状态与重试 | RP_PG_DSN（rip_platform） | -p intel-db --bin rp-ingest |

红线（全族一致）：生产 `migrations/platform*.db` 一律不写（ROADMAP §13）；rp-plugin 与 rp-workflow 显式拒绝 `--db` 指向 platform*.db（`production_db_refused`）。构建一律 `cargo build --offline`（vendor 配置按仓库根 CWD 发现）。

## 三、逐 bin 参考

### 3.1 rp-agent（Agent 定义与运行）

- 子命令：`run`（真实 AgentLoop + 工具派发）、`def-add` / `def-show`（定义与能力绑定）、`run-show` / `run-steps`（运行与步骤轨迹，P7-7）、`trace`（六 ID 全链汇聚，P7-5）。
- 例子（selftest_phase7_trace 同款链路）：
  ~~~bash
  cargo build --offline -q -p tool-registry --bin rp-tool -p agent-engine --bin rp-agent
  rp-tool register --manifest manifests/tools/rip.kb.keyword_search.json --db /tmp/dev.db
  rp-agent def-add --agent-id agent.demo --version 0.1.0 --name Demo --caps "rip.kb.keyword_search" --db /tmp/dev.db
  rp-agent run agent.demo --goal "调研目标" --db /tmp/dev.db
  rp-agent trace <run_id> --db /tmp/dev.db
  ~~~
- 数据面：agent_run / agent_run_step / 013 三记忆表 / 014 控制行（迁移由 CLI 落，临时库即用即建）。
- 费用控制与账本管理见[文档分页与模型费用](DOCUMENT-BUDGET.md#启用模型费用控制)。

### 3.2 rp-workflow（Workflow 定义与执行）

- 子命令：`validate` / `put` / `get` / `list` / `import-legacy` / `run` / `status` / `nodes` / `resume` / `retry` / `cancel`。
- exit 语义：ok=0；run 终态 FAILED / 静态校验拒绝 / 存储失败=1；装载失败 / 受理拒绝 / 用法错误=2。
- 例子（REST 写面同款定义契约 workflow/definition-v1）：
  ~~~bash
  rp-workflow put docs/phase8/samples/p8-tool-node.json --db /tmp/dev.db
  rp-workflow run wf-p8-tool --input '{"target":"example.com"}' --db /tmp/dev.db
  rp-workflow status <run_id> --db /tmp/dev.db
  ~~~
- REST 对应面：POST /api/workflows（put）、POST /api/workflow-runs（run/pause/resume/retry），同一路径语义（见 REST-API-CONTRACT §十）。

### 3.3 rp-tool（工具登记与执行通道）

- 子命令：`validate`（D-TC-02 静态校验）、`register`（登记入 --db）、`health`（Manifest 健康探针）、`reconcile`（tool 表与 manifest 目录对账）、`list` / `get`（目录读面）、`run` / `status` / `cancel`（P9-2 起执行通道）。
- run/status/cancel 实现形态是最小 MCP 客户端：spawn rp-mcp 做一次性 stdio JSON-RPC 交换（与外部 AI 同一执行通道，dispatch.rs 唯一实现）；rp-mcp 二进制缺失报 `mcp_bin_missing`，可用 `RP_MCP_BIN` 指路（缺省 target/debug/rp-mcp）。
- **`reconcile` 默认 dry-run，写库必须显式 `--apply`**（BL-01）：不带 `--apply` 时用只读池打开，**不 migrate、不开 WAL**（这两件事都会改库文件，看一眼不该动库），库不存在直接报 `db_missing` 而不建空库。输出里 `applied` 标明这次是预览还是落库；`orphaned` / `restored` / `unregistered` 三格在 dry-run 下是「真 `--apply` 会动这些行」，两种模式同形，可直接比对。对账语义：库里有行、磁盘无 manifest → `install_state='ORPHANED'` + `lifecycle='DISABLED'`；manifest 回到磁盘 → 只清 `install_state`，`lifecycle` 留给显式 `register`（不替健康探针解封）。`--apply` 幂等，重复跑不会重复计数。
- 例子：
  ~~~bash
  rp-tool validate --manifest manifests/tools/rip.doc.parse.json
  rp-tool register --manifest manifests/tools/rip.doc.parse.json --db rip-data/tool-runs.db
  rp-tool reconcile --db migrations/platform.db          # 只出差异报告，零写入
  rp-tool reconcile --db migrations/platform.db --apply  # 确认后落库
  rp-tool run --db rip-data/tool-runs.db --tool rip.doc.parse --input '{"path":"README.md"}'
  rp-tool status --db rip-data/tool-runs.db --run <run_id>
  ~~~
- 环境变量：`RP_MCP_BIN`（rp-mcp 路径）、令牌经环境注入子进程（RP_MCP_TOKEN 纪律，禁止匿名）。

### 3.4 rp-plugin（插件生命周期）

- 命令族：install / enable / disable / uninstall / activate / deactivate / load / mark-error / list / upgrade / update-check / ingest / sync / review（词表见帮助全文）。
- 特性：生产库拒绝（guard_db_path）；JSON 单行输出（stdout），错误 JSON 到 stderr。
- 例子：
  ~~~bash
  rp-plugin --db migrations/dev-p6.db --plugins-dir rip-data/plugins install <id> --package <dir>
  rp-plugin --db migrations/dev-p6.db list
  ~~~

### 3.5 rp-context（Context Broker）

- 子命令：`assemble`（按 task 装配）、`expand`（清单项展开）、`manifest-show`、`cache-stats`。
- 选中文档的本地装配见[文档分页与模型费用](DOCUMENT-BUDGET.md#生成限额内的文档摘要)。
- 例子：
  ~~~bash
  rp-context assemble --task-id <task_id> --text "研究意图" --db migrations/dev-p4.db --migrations-dir migrations
  ~~~

### 3.6 rp-resolve（资源解析）

- 必填：`--db`、`--keywords`（逗号分隔）；`--migrate-dir` 可对内存库/新库落迁移（幂等）。
- 例子：`rp-resolve --db migrations/platform.db --keywords "agent,trace" --limit 5`
- 注意：platform.db 只读消费（`--writable` 才可写打开；缺省只读）。

### 3.7 rp-search-index（FTS5 索引）

- 模式：`build`（platform + catalog + 可选 RTIS/curation Overlay → 派生索引库，`--rebuild` 可重建）与 `query`（bm25 50% / quality 30% / keyword 覆盖 20%）。
- 当 RTIS curation Overlay 已配置时，构建时同时传入 `--rtis-db` 与 `--curation-overlay`；二者必须成对提供。RTIS 只读，只有 Overlay 明确列出的 POC 元数据进入 FTS。
- POC 过滤键：`evidence-level`、`knowledge-lifecycle`、`poc-severity`、`poc-category`、`poc-cve-id`；Nuclei 过滤键保持独立。
- 例子：
  ~~~bash
  rp-search-index build --platform-db migrations/platform.db --catalog-db <catalog.db> \
    --rtis-db integrations/rtis/knowledge.db --curation-overlay integrations/rtis/curation/k_meta_overlay.json \
    --index-db /tmp/search-index.db --rebuild
  rp-search-index query --index-db /tmp/search-index.db --keywords zeai --resource-type rtis_poc \
    --evidence-level K2 --knowledge-lifecycle Researched --limit 10
  ~~~

### 3.7.1 rp-search-unified（SQLite + PG 统一检索）

- SQLite 通道读取 `platform-search.db` FTS 索引；当该索引按 RTIS + RIP curation Overlay 构建时，可检索 Overlay 明确审核的自有 POC。
- `--sqlite-filters` 支持 `resource-type`、`evidence-level`、`knowledge-lifecycle`、`poc-severity`、`poc-category`、`poc-cve-id`，以及原有 license / maintenance / Nuclei facet。
- SQLite 结果 `detail` 会返回 K 级、Lifecycle、分类、Severity、CVE、来源路径、Commit 与关联 POC IDs。
- 例子（需要可用的 PG DSN；只过滤 SQLite 通道）：
  ~~~bash
  rp-search-unified --query zeai --index-db migrations/platform-search.db \
    --sqlite-filters resource-type=rtis_poc,evidence-level=K2,knowledge-lifecycle=Researched
  ~~~

### 3.8 rp-review（治理评审）

- 子命令：`propose` / `decide` / `pending` / `counts`（quarantine 静态审查提案的双轴状态机面）。
- 例子：`rp-review pending --db migrations/dev-b34.db`

### 3.9 rp-research（研究能力契约化）

- 子命令：`list`（七能力词表）、`run <capability_id> --input '<json>'`（request-v1 校验 → 派发 → result-v1 自检，单行 JSON stdout）。
- exit 语义：SUCCEEDED=0，FAILED=1，用法/契约违规=2，内部不变量违规=3。
- 能力词表：research.planner / research.source-discovery / research.evidence-extraction / research.verification / research.synthesis / research.citation / research.evaluator（P7-6 mock 纯函数实现，真实接线归后续批次）。

### 3.9.1 rp-report（P5 计划报告与质量完整性）

- `list` / `show` / `tasks` 读取 PostgreSQL 报告台账；列表不加载完整 `report_ir`。
- `generate --plan <vp-id>` 将已完成 P5 计划与 Evidence 投影为 Report IR v1，登记 Tool Engine Artifact，再将报告和任务关联持久化。要求显式配置 `RP_DB_PATH` 与 `RP_PG_DSN`；失败不猜测默认数据库。
- 生成是确定性计划观察投影：不重跑 Provider、不生成或伪造漏洞 Finding，RTIS 仍是 Finding 事实来源。Evidence 正文仅在生成时从 P5 数据库读取并以原始字节登记；网页提供到 Evidence 详情的引用入口。
- `evaluate --report <rep-id>` 自动校验 Report IR Schema，并输出 Accuracy、Source Quality、Reproducibility 的输入缺口。它不产生质量分数；无独立 Ground Truth 和经校准来源评估时 verdict 必须为 `INCOMPLETE`。
- HTTP：`GET /api/research/reports`、`GET /api/research/reports/<rep-id>`、`GET /api/research/reports/<rep-id>/evaluation`、`GET /api/research/report-tasks`；完成计划报告入口为 `POST /api/research/plans/<vp-id>/report`。

### 3.10 rp-knowledge-fetch（知识文档抓取）

- 必填 `--db` 与 `--url`；egress 约束经 `--allow-domain` / `--allow-port`（缺省收紧），`--max-bytes` / `--max-redirects` 上限；`--no-require-approved` 显式豁免已核准来源校验。
- 例子：`rp-knowledge-fetch --db migrations/dev-p6.db --url https://example.com/ --allow-domain example.com`

### 3.11 rp-tool-health（Worker 握手探测）

- 命令：`ping --manifest <path> [--timeout-ms <n>]`：spawn worker 一次 Worker Protocol v1 initialize/ping 交换；ok=0，探测失败=1，用法错误=2。
- 例子：`rp-tool-health ping --manifest manifests/tools/rip.doc.parse.json`

### 3.12 rp-ingest（Knowledge Ingestion）

- 子命令：`report`（已存储 Report IR → Finding/Evidence → review candidate）、`document`（已解析 Document Revision → block evidence/identifier mention candidate）、`status`、`candidate`（workspace/ingestion-scoped candidate and bounded evidence lookup）、`semantic-scan`（Nuclei 候选向量化及 review-only 相似建议）、`retry`。
- 请求合同 1.0，要求 workspace、幂等键和 requester。当前 API 只允许 `default` workspace；CLI 可接受其他 workspace，但现有 feedback pipeline 会执行 workspace 隔离检查。
- 摄入任务记录、状态和输出引用存入 PostgreSQL V0015-V0018。`document` 要求先用 `rp-doc parse` 处理对应 revision；仅接受 `APPROVED` 或 `REVIEW_PENDING` parse_state。来源原文不复制，Evidence 引用 IR block、页码/位置、block 哈希和字符偏移。
- Document adapter 抽取 CVE/CWE 标识符提及，并对不超过 64 KiB 的 Nuclei YAML block 静态提取源模板 ID、`info.name` 和受限 severity 词表，作为 `nuclei-template-metadata.v1` 候选。模板请求、payload 等内容不持久化且不会执行；结构化 metadata 被标记为不可信。精确重复及已存在 vulnerability entity 会作为审核信号。新 revision 另记录 block SHA-256 差异；变更 block 上的既有标识符进入 `VERSION_CHANGE_REVIEW`，不合并或覆盖。`REVIEW_PENDING` 解析状态或缺少风险标记会提升审核优先级。`review-batch apply` 只记录人工审核，不验证或发布漏洞事实。
- `semantic-scan` 必须显式传 `--threshold`，`--top-k` 默认为 10；当前只处理同 workspace 内未拒绝、无 metadata 冲突的 Nuclei 候选。向量通过 pinned `rip-embed` / Tool Engine 生成并记录模型、worker 版本和输入哈希。输出与候选详情中的相似项都是 review-only；阈值未完成人工校准，不能视为 Duplicate/Related/Distinct 评估，也不会合并或发布。
- 例子：
  ~~~bash
  cargo build --offline -p intel-db --bin rp-ingest
  export RP_PG_DSN='postgres://...'
  rp-ingest report --report-id rep-... --workspace default \
    --idempotency-key research-run-123 --requester analyst-1
  rp-ingest document --document-id doc-... --revision-id drev-... \
    --workspace default --idempotency-key document-run-123 --requester analyst-1
  rp-ingest status --ingestion-id ing-... --workspace default
  rp-ingest candidate --ingestion-id ing-... --candidate-id ingc-... \
    --workspace default
  # 仅作未校准的相似项建议；需按人工标注结果选择阈值
  rp-ingest semantic-scan --ingestion-id ing-... --workspace default \
    --threshold 0.80 --top-k 10
  rp-ingest retry --ingestion-id ing-... --workspace default
  ~~~

## 四、rp-mcp 注记（协议面，非 CLI）

rp-mcp（crates/mcp-server）是平台 MCP 面（rip.* 前缀，stdio JSON-RPC 2.0 子集），消费方式是协议交换而非命令行旗标，故不入 12 bin CLI 统一口径：无 --help，启动即 stderr ready 横幅并等待 stdin 请求行。要点：`RP_MCP_TOKEN` 禁止匿名（未配置时全部请求 -32001 auth_required）；`RP_DB_PATH`/`RP_AUX_DB` 目录读面；`RP_RUN_DB` 运行库（缺省 rip-data/tool-runs.db）；外部 AI 完整走法见 docs/guides/EXTERNAL-AI-QUICKSTART.md。

## 五、对账与维护纪律

- 帮助文本改动必须重跑 selftest_phase9_rest.sh 第 11 段（12 bin exit/首行断言）与三道门禁（cargo test / clippy / workers unittest）；本手册章节与 bin 实际输出漂移即债，改 bin 先改本手册（同批同提交）。
- **生产注册面只读纪律（BL-01）**：`migrations/platform.db` 是生产 `tool` 表，任何进程默认都不该写它。`rp-mcp` 以只读池打开主库，启动期对账固定 dry-run（只打 stderr 报告）；`rp-tool reconcile` 不带 `--apply` 同样只读。要改注册面只有两条显式路径：`rp-tool register`（登记单条）与 `rp-tool reconcile --apply`（批量对账）。测试一律用 `temp_dir()` 下的自建库，禁止把 `RP_DB_PATH` 指向仓库内 `migrations/platform.db`。
- 新增 bin（后续批次）必须：实现 usage_text()/usage() 双路径（--help stdout exit 0，误用 stderr exit 2）、更新本手册速览表与逐 bin 节、更新 selftest BINS 数组。
