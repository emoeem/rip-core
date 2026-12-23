# RIP：Research Intelligence Platform

RIP 是一个面向持续研究的情报工作台。它把**所用的资料版本、每次工具运行的证据、报告里的引用**分别存下来并建立关联。换人接手、资料更新，或需要复核一份报告时，可以沿着记录找回当时的依据，不必从头重做。

## 为什么开发 RIP

RIP 起于 ERI 的资源目录与 RTIS 的知识检索。两者解决了「有什么资料」和「怎么找到资料」，但从找到资料到交付结论，中间仍靠研究者在文档、脚本输出和报告之间手工维护对应关系。原文一更新，旧报告的链接就可能指到新版本；工具失败或根本没运行，也容易在交接时被误读为「已经验证，没有发现」。把更多材料塞给模型并不能解决这些问题，还会增加输入成本。

RIP 把这些对应关系变成独立的记录：**选了哪一版材料、哪一步查了什么、留下了什么、哪些结果可以进入知识库**。平台已有文档导入和检索、Agent 与工作流、证据报告和审核入口；可以在 [Web 工作台](web/README.md#页面与依赖)查看，也能通过 CLI、REST 或 MCP 使用各自已开放的能力。

## RIP 怎么做：以复核一份维护报告为例

假设团队交接一份设备维护报告，需要确认「保养周期」引用的是哪版手册，以及对应检查是否真的执行过。以下用同一场景说明各条已实现的路径，不是「上传手册便自动完成整项研究」的承诺。

1. **找对当时用的版本。** 研究者从检索结果里选出手册。文档装配入口读取所选文档的当前修订，生成上下文清单，记录每份被纳入材料的文档 ID、修订 ID 和内容哈希。如果报告发布后手册升级了版本，按旧清单展开仍读原来固定的修订；旧版不可读或文档被软删除时，明确报错，不会偷偷改读最新版。[文档来源实现](crates/context-broker/src/bin/rp-context/documents.rs#L62-L151) · [修订查询](crates/intel-db/src/document_repo.rs#L556-L588)
2. **知道一条结果从哪来。** 在已接通的验证计划到报告路径中，`ToolRun` 记录哪次工具运行和执行状态；`Evidence` 保存该计划项的结构化结果和运行关联；`Artifact` 保留这份已存证据的确切字节。登记产物时，系统核对证据负载的哈希，要求关联的 ToolRun 已结束且轨迹 ID 一致。这里的「原始字节」是已存的证据负载，不等同于工具的全部原始输出。[产物登记](crates/tool-engine/src/derived_artifact.rs#L28-L115)
3. **把观察、未测与结论分开。** 报告从已完成的计划读取已存证据，生成结构化报告（Report IR），并关联到原任务。缺结果的项目显示 `NOT_TESTED`，不会算作已测；计划结果即使标了 `CONFIRMED`，在这个报告投影中也只是观察，不自动成为正式结论。集成测试对同一份已存样例生成两次，断言报告 ID 相同、只有一份该产物，而且产物字节和已存证据逐字节一致。这个测试验证的是报告重生成，没有重新执行工具。[报告覆盖逻辑](crates/verification-engine/src/report.rs#L110-L139) · [观察与结论的边界](crates/verification-engine/src/report.rs#L215-L259) · [集成用例](crates/knowledge-orchestrator/tests/report_generation_e2e.rs#L215-L284)
4. **让下一轮研究能复用，但不把猜测写成知识。** 另一条反馈路径只让带明确证据的已确认 Finding（正式发现）进入知识审核队列。规范化内容命中既有知识时，交给审核者决定复用或拒绝；提升也只生成候选知识卡，还要经过正式审核。上一步报告里的观察不会直接变成已批准知识。[知识反馈与审核](docs/rip3/PHASE-7-KNOWLEDGE-FEEDBACK.md#人工审核流程)

这样，接手的人能分清「当时依据哪份材料」「这个检查是否实际做过」「哪些结论已经评审」，而不是只接到一份无法复核的报告。

## 已落地的优化：从问题到机制

### 找得到，但不必把全部材料交给模型

- **召回兼顾精确词与不同表述。** 料号能靠关键词命中，「定期换件」和「预防性更换」则可能由向量召回。倒数排名融合（RRF）按各路名次加权，不直接相加量纲不同的原始分数；同一 ID 合并，跨通道都靠前的条目得分更高，同分时按 ID 稳定排序。融合是独立 Rust 包，不依赖 PostgreSQL、SQLite 或模型服务；它保证合并口径一致，不代表检索一定更准。[混合检索入口](crates/knowledge-orchestrator/src/search.rs#L357-L412) · [融合实现](crates/retrieval-fusion/src/lib.rs#L33-L72)
- **选中材料不等于把全文塞进上下文。** 本地文档模式接受显式选择的纯文本或 Markdown，摘要最多取首段 512 个字符。相同摘要只放一份，但每个纳入的来源仍有各自的引用；计量基于序列化后的摘要和引用，不只算正文。预算不够时先保留仅引用，连引用也放不下才移除条目。按需展开仍核对固定版本，由 SQLite 在同一事务里检查并扣减余额，避免并发重复花同一份额度。[装配降级](crates/context-broker/src/assemble.rs#L1019-L1058) · [展开计量](crates/context-broker/src/manifest.rs#L545-L565) · [文档模式说明](docs/guides/DOCUMENT-BUDGET.md#生成限额内的文档摘要)

### 文档多了，列表仍只读当前这一页

工作台每页请求 50 条；后端用上一页末行的「创建时间 + 文档 ID」续页，并用工作区开头的复合索引定位。游标与工作区和删除筛选绑定；每次多读一条判断是否还有下一页，不用把全量文档送到前端再切页。PostgreSQL 18.7 上，10 万条合成文档预热后各测五次，应用 V0026 前后首页查询执行时间中位数从 **41.77 ms 降到 0.33 ms**，约第 9 万行之后的深页从 **18.22 ms 降到 0.35 ms**，深页返回相同的 51 条记录，其中一条用于判断是否还有下一页。这是数据库执行时间，不是页面响应时间，也不是与其他产品的跑分。[分页查询](crates/intel-db/src/document_repo.rs#L358-L421) · [复合索引](migrations_pg/V0026__document_pagination.sql) · [基准记录](docs/guides/DOCUMENT-BUDGET.md#验证结果)

### 并行任务共用额度，在发模型请求前做检查

启用费用配置后，Agent 规划器和工作流的 Agent 节点共用同一套账本逻辑。系统按估算输入和最大输出预留费用，在一个 SQLite 写事务内同时检查任务累计、项目日限和工作区月限。若两个进程同时申请最后一笔额度，先成功记账的请求占用余额，另一个会在调用模型前被拒绝。回包后按预留时的费率和实际用量结算；超时或用量缺失则保留预留，查到账单后再补账。预留是事前控制，不是供应商账单的硬上限，实际超出预留的费用也照实入账。[预留与结算实现](crates/agent-engine/src/spend.rs#L230-L352) · [并发与补账测试](crates/agent-engine/tests/spend_limits.rs#L29-L87)

### 统一执行记录，且不因中断从头来过

工具清单声明工具身份、输入约束和运行配置，由同一个工具执行层处理，产物与证据沿用同一套记录。**Native-first**：经审核的可信工具可以走原生进程或项目级 Python 环境，需要隔离时选择相应后端；原生进程不是沙箱。工作流落盘检查点后，恢复会保留已完成节点，重新调度中断时未完成的节点。仓库的本地模拟用例断言：完成节点仍为第 1 次执行，被打断的节点在第 2 次完成。这解决的是本地续跑，不代表外部副作用只发生一次，也不等于整项研究自动重放。[运行时设计](docs/phase0/NATIVE-FIRST-HYBRID-RUNTIME-STRATEGY.md) · [恢复用例](crates/workflow-engine/tests/run_execution.rs#L547-L595)

## 哪些场景选 RIP 更合适

RIP 的优势是**不用分别搭建资料版本、执行证据、报告与知识审核之间的连接**。当交付物需要留档、复核、交接时，这比单独比较检索算法或工作流节点数量更有意义。下面对照各项目官方文档说明选型，产品能力可以重叠，不把对方文档没介绍的能力判为没有。

| 对照项目 | 什么时候 RIP 更合适、有何具体收益 | 什么时候优先考虑对方 |
| --- | --- | --- |
| [Dify](https://docs.dify.ai/en/self-host/use-dify/nodes/knowledge-retrieval) | 团队要维护的是研究档案，而非只交付一个应用。RIP 按任务关联报告、证据和运行记录，复核时不用从不同应用的运行输出中手工拼档。 | 主要目标是快速用可视化流程、模型和知识库节点搭建 AI 应用。 |
| [RAGFlow](https://github.com/infiniflow/ragflow/blob/main/README.md) | 报告依据既有文档，也有工具产生的结构化结果。RIP 让固定文档版本与带字节校验的工具证据各自可查，能分清「原文写了什么」和「这次检查得到什么」。 | 核心难题是复杂文档的解析、版面或表格理解，以及文档问答的引用定位。RIP 没有同语料对照来证明解析或引用效果更好。 |
| [Haystack](https://docs.haystack.deepset.ai/docs/pipelines) | 需要的是能操作和交接的研究工作台。RIP 已把检索、工具运行、证据和报告落到有入口可查的记录，团队不必从组件管线起步再设计这套数据关系。 | 已有 Python 应用，需要自由组装、测试和替换检索或生成组件。 |
| [Microsoft GraphRAG](https://microsoft.github.io/graphrag/query/overview/) | 图谱关系要经过审批才能作为正式知识使用。RIP 区分候选和已批准关系；审批要求存在当前有效、带哈希且已审核的证据来源，并记录审核人和理由。[关系审核实现](crates/intel-db/src/knowledge_graph.rs#L838-L902) | 主要任务是用已有图谱和社区摘要回答跨文档问题，而非审批每条关系。 |
| [GPT Researcher](https://docs.gptr.dev/docs/gpt-researcher/gptr/deep_research) | 研究报告需要反复复核和更新。RIP 能从同一份已存证据生成报告、保留未覆盖项，并让合格发现进入知识审核；不用为查明旧报告依据而再跑一次研究。 | 主要需求是按可配置的广度、深度和并发多轮搜集资料，快速产出带引用的报告。 |
| [LangGraph](https://docs.langchain.com/oss/python/langgraph/durable-execution) | 除了恢复工作流状态，还希望交接人能看到研究任务、ToolRun 和证据之间的关系。RIP 把本地续跑和这套研究记录放在一个产品里，少做一层集成。 | 重点是构建可编程的 Agent 图、控制状态和中断恢复机制，并自行决定研究数据怎么存。 |
| [Temporal](https://docs.temporal.io/durable-execution) | 主要跑单机研究流程，想让中断后已经完成的节点不必再跑。RIP 可以用本地检查点续跑，不用为此另部署工作流服务。 | 需要多 Worker 持久执行、基于事件历史的回放或跨部署版本管理。RIP 的本地续跑未达到这一范围。 |
| [DeerFlow](https://deerflow.tech/en/docs/harness/design-principles) | 研究成果要作为团队长期资产保存。RIP 把资料版本、工具证据和知识审核留在任务之外可独立查询的记录里，后续接手不必从旧的 Agent 对话或记忆反推依据。 | 要的是以子智能体、技能、记忆和沙箱为基础的通用 Agent 助手。 |

## 当前能力边界

- **可追溯不等于已证实。** 评估器检查证据覆盖、引用锚点和部分元数据；语义准确性与来源质量仍未完成验收。不能用报告可复核替代事实核验。
- **可续跑、可重生成不等于可自动重放。** 工作流可从已有检查点续跑，报告可从已存输入重生成；当前研究运行清单可用于生成重放计划，但并不执行整项研究重放。[复现性验收](docs/rip3/final-acceptance/EVALUATOR-REPRODUCIBILITY-REPORT.md#what-this-does-not-establish)
- **本地切片不等于全流程生产验收。** 文档上下文仍需显式选择，常规 Agent 不会自动选用这批文档；SQLite 运营数据与 PostgreSQL 情报数据也要分别迁移和恢复。部署及尚未验收的环节见[存储与迁移](docs/rip3/12-STORAGE-AND-MIGRATION.md)、[就绪度矩阵](docs/phase10/PRODUCTION-READINESS-MATRIX.md)和 [RIP 3.0 验收记录](docs/rip3/final-acceptance/RIP3-FINAL-ACCEPTANCE-REPORT.md)。

## 快速上手

在 Linux 的仓库根目录运行。Rust 版本由 [rust-toolchain.toml](rust-toolchain.toml) 固定，CI 使用 Python 3.12。预装工具链后，可使用仓库内的 `vendor/` 依赖离线校验 `Cargo.lock`；成功时第一条命令退出码为 0，无标准输出。

```bash
cargo metadata --offline --locked --format-version 1 > /dev/null
python3 scripts/tests/test_readme_consistency.py
```

运行工程验证：

```bash
python3 scripts/verify_gates.py
cargo test --offline --locked --workspace
cargo clippy --offline --locked --workspace --all-targets -- -D warnings
python3 -m unittest discover -s workers/python/tests
```

前端需要 Node.js 22.12 或更高版本，见 [Web 工作台](web/README.md)。后端与运行数据准备见[安装指南](docs/guides/INSTALL.md)。

迁移按锁定的源快照对账，不拿变动中的活源比较。在本地通过 `RP_TARGET_DB` 为 `python3 migrations/verify.py` 指定目标库；对账一致率必须达 100%，才可切流或推送迁移交付。CI 不运行这项对账，生产衍生快照不入库。详见[迁移指南](docs/guides/MIGRATION.md)。

## 仓库结构与维护

| 路径 | 职责 |
| --- | --- |
| [`crates/`](crates/) | Rust 核心：检索、上下文、工具执行、Agent、工作流、证据与 MCP。 |
| [`apps/server/`](apps/server/) · [`web/`](web/) | REST 服务与 React 工作台。 |
| [`workers/python/`](workers/python/) | 文档解析、嵌入、评估等 Worker。 |
| [`manifests/`](manifests/) · [`schemas/`](schemas/) | 工具、插件、工作流等声明与接口契约。 |
| [`migrations/`](migrations/) · [`migrations_pg/`](migrations_pg/) | SQLite 与 PostgreSQL 的迁移、初始化和对账入口。 |
| [`integrations/rtis/`](integrations/rtis/) | RTIS 兼容接入层。 |

维护入口：[文档索引](docs/README.md) · [跨会话交接](docs/SESSION-HANDOFF.md) · [备份与恢复](docs/guides/BACKUP-RESTORE.md) · [迁移](docs/guides/MIGRATION.md) · [升级](docs/guides/UPGRADE.md) · [CI 配置](.github/workflows/ci.yml)。

## License

RIP 自有代码采用 [Apache License 2.0](LICENSE) 开源。第三方依赖、素材和数据仍受各自的许可证或使用条款约束，见 [NOTICE](NOTICE)。
