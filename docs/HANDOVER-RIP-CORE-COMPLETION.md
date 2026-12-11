# RIP Core 后续全部工作交接与完成计划

> **本文件是 RIP Core 后续工程工作的主交接入口。** 接手者必须先完成“0. 接手检查”，再按阶段依赖推进；不要从某个未完成文件直接开改，也不要把已完成的第一阶段工作重新做一遍。

| 项目 | 当前记录 |
|---|---|
| 文档版本 | 1.0 |
| 编写日期 | 2026-12-10 |
| 仓库 | `emoeem/research-intelligence-platform` 中的 `rip-core` 子项目 |
| 工作目录 | `/media/emo/code/pensting/rip-core` |
| 当前分支 | `main` |
| Git 基线 HEAD | `d91558927a45b808f1cc8844128b091247f9b2ac` |
| 工作区状态 | 92 个 tracked paths 有修改、41 个 untracked paths（以编写本文件时的 `git status --short` 为准） |
| 当前结论 | **工程治理第一批已完成；RIP Core 完整产品化与生产就绪尚未完成** |
| 提交纪律 | 未经用户明确要求，不 commit、不 push、不 reset、不 clean、不 stash、不 checkout、不 rebase |

## 1. 目标与完成定义

RIP Core 的目标不是把现有代码简单拆成更多 crate，也不是把数据库表做成索引。它应成为可被多个独立应用复用的工程能力内核：提供稳定的工具执行、插件接入、知识存储、知识摄取、上下文装配、检索融合、报告契约、审计和运行时接口；应用层通过明确的 Port/Adapter 接入，不需要依赖 RIP 平台的内部数据库、Agent 实现或 UI。

本计划的最终目标是达到以下状态：

1. **边界清晰**：Kernel 不依赖具体业务应用；Domain 通过 Adapter 使用 Kernel；App 不反向侵入 Kernel。
2. **契约稳定**：对外 API 有版本、兼容策略、错误模型、数据模型和迁移说明。
3. **可替换实现**：数据库、执行器、插件来源、检索后端、报告渲染等实现可替换，且有 conformance tests。
4. **可独立消费**：在仓库外的新 Cargo 项目中，使用固定 Git revision 或 path dependency 能解析、编译并运行公开 API；独立 package 的资源依赖完整。
5. **数据安全**：所有多租户读写强制 workspace scope；审计追加写；失败、重试、超时、取消和终态语义不含糊。
6. **可验证交付**：Rust、Python、Web、数据库迁移、外部消费者、资源闭包和 CI 都有可重复验收。
7. **生产就绪**：备份恢复、权限、可观测性、部署、升级回滚、数据隔离和灾备有真实环境证据。

**只有以上七项都具备证据，才可将 RIP Core 标记为“完成 / Production Ready”。** 单次 Workspace 测试全绿、目录拆分完成或 CI YAML 检查通过，都不能单独作为最终完成依据。

## 2. 接手检查（每次开始工作前必做）

### 2.1 先保护工作区

```bash
cd /media/emo/code/pensting/rip-core
git status --short --branch
git rev-parse HEAD
git diff --stat
git ls-files --others --exclude-standard
```

本计划编写时确认以下三个路径属于用户原有未提交内容，必须保留原样，除非用户明确要求修改：

- `Cargo.toml`
- `docs/RIP-CORE-EXTRACTION.md`
- `docs/RIP-CITATION-AUDIT-R5.md`（未跟踪文件）

当前工作区还有大量前序工程改动。**不要把所有 dirty files 自动视为本轮助手可覆盖的文件。** 修改任何已有 dirty path 前，先查看该文件的当前内容和 diff，判断是否会覆盖用户修改；无法判断归属时先停下来询问。

### 2.2 阅读现有事实文档

按顺序阅读：

1. `docs/RIP-CORE-IMPLEMENTATION-STATUS.md`：已完成、未完成和当前验证口径。
2. `docs/RIP-CORE-EXTRACTION.md`：原始能力提取与兼容边界。
3. `docs/RIP-MODULARIZATION.md`：Kernel / Domain / App 与五层依赖边界。
4. `docs/RIP-CORE-CONSUMER-QUICKSTART.md`：当前消费者接入方式和限制。
5. `docs/RIP-CORE-EXTERNAL-CONSUMER-PROOF.md`：已验证的外部消费范围。
6. `docs/architecture-3.0/13-l1-data-ownership-matrix.md`：数据表写入权威归属。
7. 各模块专项文档：Runner、Knowledge Source Store、Context Manifest Store、Retrieval、Report Contract、Tool State Machine、Dependency Risk、Compile Asset Audit。
8. `docs/rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md` 与最终验收报告：RIP3 整体仍为 `NOT PRODUCTION READY`，不要把历史阶段交付状态误读为能力完整。

### 2.3 建立本轮基线

至少运行并保存结果：

```bash
cargo fmt --all -- --check
cargo test --offline --workspace --no-fail-fast
cargo clippy --offline --workspace --all-targets -- -D warnings
python3 scripts/arch_three_way_check.py
python3 scripts/arch_dep_check.py
python3 scripts/arch_domain_coupling_check.py
python3 scripts/core_compile_asset_audit.py
python3 scripts/verify_gates.py --gate 5
bash scripts/core_external_consumer_smoke.sh
git diff --check
```

三个排除在 Workspace 之外的独立 package 必须单独验收：

```bash
for p in retrieval-fusion tool-state-machine report-contract; do
  cargo fmt --manifest-path "crates/$p/Cargo.toml" -- --check
  cargo test --manifest-path "crates/$p/Cargo.toml" --offline
  cargo clippy --manifest-path "crates/$p/Cargo.toml" --offline --all-targets -- -D warnings
done
```

Web / Python 检查按当前 CI 和 ADR 执行，不要擅自扩大 CI 的 Python 第三方依赖安装面。把实际结果写入新的批次报告，不能直接复制本文件中的历史数字。

## 3. 当前已完成基线（不要重复实施）

### 3.1 架构与工程治理

- Kernel / Domain / App 三分架构与五层依赖检查已有门禁。
- Rust / Web 格式治理已加入 CI。
- 外部消费者 smoke 已加入 CI。
- 编译期资源闭包审计器已加入 CI，扫描生产代码 `include_str!` / `include_bytes!` 等引用。
- 依赖风险台账已建立；当前 cargo audit 的 4 条 unmaintained、4 条 yanked 警告均有记录，不等于漏洞。
- CI YAML 有 actionlint 检查。
- 原有架构 baseline 与受保护扫描脚本必须继续保持原样，除非先完成专门 ADR 和审批。

### 3.2 已完成的模块化/Port 工作

| 能力 | 当前成果 | 尚不能宣称的内容 |
|---|---|---|
| RRF / MMR | 独立 `crates/retrieval-fusion`，纯 Rust、零第三方依赖，旧 API 兼容适配 | 整个 Retrieval SDK 已独立稳定 |
| Tool State Machine | 独立 `crates/tool-state-machine`，状态跃迁与终态规则抽离 | Tool Engine 的数据库、Runner、Artifact 已解耦 |
| Report IR | 独立 `crates/report-contract`，保留旧重导出 | 报告渲染器已独立；schema 已适合独立发布 |
| Plugin Knowledge Source | Store Port、SQLite Adapter、Parser 注入第一阶段已完成 | L1 Parser Registry、Collector、来源读取和 Store conformance 已完整中性化 |
| Context Broker | Manifest Store Port、默认 SQLite Adapter、L1 Context trait 已接入 | Context SDK、typed request/result、预算与来源边界完全独立 |
| Retrieval | SQLite SearchEngine 与 PostgreSQL PostgresRetrieval 已实现 L1 v1 trait，并共享 RRF/MMR | 两后端请求形状统一、真实 PG parity 与稳定 typed v2 API 已完成 |
| Runner | 独立 `runner-contracts`、Python Worker RunnerV2、Engine-backed RunControl、事务化 Artifact metadata bridge 已接入 | 通用 Engine-owned RunnerOrchestrator、Container/Native adapter、artifact materialization/URI policy、完整 conformance 尚未完成 |
| Knowledge Store | typed v2 contract、生产 PostgreSQL Adapter、6 项真实隔离 PG conformance、四处判别力负控已完成 | 正式发布与生产部署/备份恢复演练仍待 H8/H10 |
| Ingestion | typed v2 contract + `PostgresIngestionEngine` + 5 项真实隔离 PG conformance 已完成 | DocumentRevision v2 端到端 adapter path、更多故障注入场景仍可补强 |

### 3.3 已拆分的大文件

- `plugin-runtime/src/ingest.rs`：解析器、来源、SQLite Store、测试等已按职责拆分。
- `search-engine/src/index.rs`：RTIS source adapter 已移出。
- `agent-engine/src/agent_loop.rs`：fold、parallel、planner 已抽出。
- `mcp-server/src/dispatch.rs`：resolver 已抽出。

剩余大文件的行数会随变更而变化，开始拆分前必须重新测量并做职责映射，不要依赖旧行数机械切割。

### 3.4 最近一次全量验证记录（历史快照）

2026-12-11 最近一次完整回归：251 个 Workspace 测试组，1,830 passed / 0 failed / 6 ignored；Workspace Clippy `-D warnings` 通过。四个 Workspace 外 standalone packages 另有 14 项通过。真实隔离 PostgreSQL conformance 单独运行：KnowledgeStore v2 6 passed、Ingestion v2 5 passed；这两组数据库证据不计入 Workspace 测试汇总。

日志：`/tmp/rip-core-h3-workspace.log`、`/tmp/rip-core-h3-clippy.log`、`/tmp/rip-core-h3-runner-contracts.log`（仅在本次执行机器上可能存在）。

## 4. 七个可复用能力候选：逐项收口标准

以下七项是架构抽象任务，不以“多一个 trait”作为完成标准。每项都必须具备独立依赖闭包、契约说明、真实 Adapter、外部消费者测试、失败语义和兼容路径。

### 4.1 Tool Execution / Runner（P1）

**当前（H3 两批已交付）：** 新增独立 `crates/runner-contracts` package，定义 storage-neutral `RunnerV2` / `RunnerRequest` / `RunnerContext` / `RunControl` / `RunnerOutcome` / Artifact / Environment 契约；依赖树只有 `serde_json`。Python Worker 已实现 RunnerV2，`execute_via_engine` 通过新 trait 执行；Engine 提供持久化取消控制 adapter，并桥接 RunnerArtifact 元数据登记。真实 worker 的 timed cancel 与外部 Engine cancel 测试、仓库外 consumer smoke 均通过。旧 `RunDriver` 仍保留为兼容生命周期 facade。

**实施：**

1. 仍需画出一次 ToolRun 从受理、授权、预算、排队、执行、产物登记、审计到 terminalization 的时序图，并标明每个副作用的唯一 owner。
2. **已完成第一版：** `runner-contracts::RunnerRequest` 定义 run/tool/version、validated task、budget、idempotency key；后续按需要 additive 扩展 capability snapshot 与绝对 deadline。
3. **已完成第一版：** `RunnerContext` / `RunControl` 提供 workspace/task/trace/caller 只读元数据、协作取消与进度接口；Engine-backed control adapter 尚待实现。
4. **已完成第一版：** `RunnerOutcome` / `RunnerExecution` / `RunnerArtifact` / `RunnerEnvironment` 定义执行结果、usage、产物元数据和运行环境；Engine 侧 ArtifactRef 登记桥接尚待实现。
5. Engine 继续独占状态转换、权限、预算、Artifact/Evidence 登记和 terminal envelope 校验；需要实现统一 `RunnerOrchestrator`。
6. **已接入 Python Worker 第一版。** Container、Native Rust、Mock driver 的 v2 adapter 和完整 conformance 仍待完成；继续固定 argv、工作目录、环境变量白名单、资源限制和进程清理。
7. 旧 `RunDriver` 保留兼容 facade；只有调用方完成迁移且兼容窗口结束后才讨论移除。

**已验收：** 外部 crate 只依赖 `runner-contracts` 即可实现 Runner；真实 Python debug worker 通过独立 RunControl 触发协作取消；runner-contracts 2 unit + 1 consumer tests、tool-engine 全量测试、Clippy 和 external consumer smoke 通过。

**剩余验收：** 通用 Engine-owned RunnerOrchestrator、Container / Native Rust adapter、进度持久化、artifact bytes/materialization 与 URI policy、跨 Runner 的 worker crash / partial artifact / duplicate callback / terminal replay conformance。旧 `RunDriver` 尚未废弃；package 尚未正式发布。

### 4.2 Context Assembly / Budget（P1）

**当前：** `ContextManifestStore` 与 L1 `Context` 已有实现，但 DTO、Intent、Layer/Kind、来源读取仍与 context-broker/domain 耦合，v1 trait 使用 JSON Value。

**实施：**

1. 分离 `ContextRequest`、`ContextPlan`、`ContextItem`、`ContextManifest`、`BudgetPolicy`、`BudgetReport`、`ExpansionRequest` 等稳定类型。
2. 明确 token 估算器是可替换 Port；明确预算截断顺序、必选项、优先级、去重、扩展和缓存失效语义。
3. 将候选来源读取抽象成 `ContextSource`；Manifest 持久化继续走 `ContextManifestStore`；不得让一个 Store trait 同时承担来源读取与审计写入。
4. 定义来源授权、workspace scope、引用有效期、内容扩展权限和敏感字段处理。
5. 对现有 JSON v1 做兼容适配，新增 typed v2，不能直接改变 v1 payload。

**验收：** 内存 Adapter conformance、SQLite Adapter conformance、预算边界/确定性/去重/缓存失效/跨 workspace 隔离测试；第三方 crate 可实现 ContextSource 和 ManifestStore；旧 Agent/Workflow 上下文回归不变。

### 4.3 Plugin Knowledge Ingestion（P1）

**当前：** `KnowledgeSourceStore` 和 `KnowledgeSourceParser` 已注入第一阶段；Parser/Collector 和来源读取仍在 plugin-runtime L2，Store trait 尚缺完整 conformance suite。

**实施：**

1. 把 parser 输入/输出 DTO 从 `plugin-runtime` 私有模型提升到中性 contract crate；不得携带 SQLite row 或 domain 内部结构。
2. 设计 L1 Parser Registry：按 manifest 声明、内容类型、版本和 capability 选择 parser；allowlist、manifest permission、license/rights/provenance 仍由受信任 orchestrator 强制执行。
3. 抽离 Collector / SourceReader Port：来源快照、ETag/commit、文件大小、网络限制和错误语义明确；解析器不能自行提升来源权限。
4. 明确 Store conformance：幂等、事务、批次原子性、dry-run/no-write、重复来源、冲突、部分失败、审计事件和权限拒绝。
5. 将 SQLite Adapter 留在 plugin-runtime；需要时增加 PostgreSQL Adapter，但不能让 Kernel 直接依赖 Domain/业务数据库。
6. 原有 `ingest_knowledge_source*` 保持兼容 facade，迁移调用方后再决定废弃窗口。

**验收：** 至少 Memory + SQLite 两个 Adapter 通过同一 conformance suite；恶意 parser 伪造 license/source/commit 被覆盖或拒绝；超大输入、路径穿越、无权限、重复批次、dry-run 无写入均有测试；独立消费者可实现 Parser、SourceReader、Store。

### 4.4 Report IR / Rendering（P1）

**当前：** `report-contract` 独立包只覆盖 IR 类型与校验；渲染器仍在 report-engine，IR schema 通过 Workspace 根路径 `include_str!` 引入，包仍 `publish = false`。

**实施：**

1. 明确 IR 与 Renderer 分离：IR 是稳定数据契约，Renderer 是输出格式实现。
2. 抽取 `ReportRenderer` / `RenderRequest` / `RenderArtifact`；渲染配置、资源引用、模板版本、locale、source map 和 provenance 类型化。
3. 将 Markdown/HTML/PDF 等具体渲染实现放在独立 Adapter；字体、CSS、模板、图片和 schema 等资源都进入资源闭包清单。
4. 规定不可信内容转义、模板注入防护、链接策略、PDF 资源加载和敏感数据脱敏。
5. 把 `report-ir-v1.schema.json` 变为可携带的 package asset（或明确由独立 schema package 提供），不要让独立包依赖仓库根目录。
6. 保留 `report_engine::ir` 旧重导出与现有报告生成路径。

**验收：** 仓库外消费者只依赖 contract + renderer API；Golden tests 覆盖各格式、locale、超大报告、缺失资源、恶意 HTML/Markdown、schema 版本差异；资源在 `cargo package --list` / fresh Git clone 中完整。

### 4.5 BM25 / Vector Retrieval（P1）

**当前：** SQLite FTS5/BM25 与 PostgreSQL BM25+pgvector 已实现 Retrieval v1；v1 JSON schema 两后端不同，真实 PG extension 测试与排名 parity 缺失。

**实施：**

1. 设计 typed `RetrievalRequest`、`RetrievalFilter`、`RetrievalHit`、`RetrievalPage`、`RetrievalTrace` v2。
2. 统一 workspace、审核状态、风险过滤、知识类型、时间范围、分页、排序和 score semantics；安全过滤必须在 SQL 查询阶段执行，不能先跨租户取数再在应用层过滤。
3. 将 BM25、Vector、Hybrid 三种通道的权重、归一化、缺失向量、空查询、超时、降级和索引未就绪语义写入契约。
4. SQLite 与 PG adapter 共享相同 conformance suite；PG 专项测试验证 pg_search / pgvector 扩展与 migration。
5. 固定语料做跨后端相关性评估，记录 Recall@K、MRR、nDCG@K、P95 latency；不要求不同数据库的原始分数相等，但排序质量差异必须在阈值内。
6. RRF/MMR 继续复用独立 `retrieval-fusion`，不得复制实现。

**验收：** 两个后端的 typed v2 request/response 一致；安全谓词与 workspace isolation 通过真实数据库测试；固定语料 ranking parity 达标；旧 JSON v1 仍可运行。

### 4.6 RRF / MMR（P2，已完成主体）

**当前：** 独立 `retrieval-fusion` 已有实现与独立测试。

**收口：** 补充 fuzz/property tests（空通道、重复 ID、非有限分、同分稳定性、极端 limit/lambda）；明确分数范围、文本相似度定义和 deterministic ordering；为算法变更记录基准。若无实质缺口，不要重写已完成实现。

**验收：** 独立 package tests + 外部 consumer tests + property tests；融合结果确定性；不引入 DB/Domain 依赖。

### 4.7 Document / Media Channel Orchestration（P1）

**当前：** 尚无足够证据表明文档解析、媒体元数据抽取、OCR/ASR、切块、Embedding 和索引更新已形成中性统一的 L1 Port。

**实施：**

1. 先盘点 Document Router、Research Engine、Plugin Runtime、RTIS、Media/OCR/ASR worker 的数据流与重复职责。
2. 定义 `IngestionChannel`、`DocumentRef`、`MediaRef`、`ExtractionArtifact`、`Chunk`、`EmbeddingRequest`、`IndexUpdate` 等中性 DTO。
3. 区分 source fetch、content extraction、normalization、chunking、embedding、indexing 六个阶段；每阶段有独立输入输出与错误/重试语义。
4. 文件/媒体本体留在用户配置的对象存储或来源系统；Knowledge Core 默认只保存引用、元数据、摘要和必要证据，不擅自复制大型媒体文件。
5. 规定 MIME sniffing、文件大小、解压炸弹、路径穿越、OCR/ASR 超时、内容脱敏和 provenance。
6. 用 Adapter 接入现有 Document Router 与媒体 Worker，不让 Kernel 依赖某个具体 OCR/ASR 服务。

**验收：** PDF、HTML、Markdown、图片 OCR、音频 ASR 至少各有一条端到端测试路径；测试覆盖拒绝格式、空文档、损坏媒体、超限、重试、部分结果和来源引用；不同 Worker 可替换。

## 5. 数据层解耦与知识数据安全（P1）

### 5.1 KnowledgeStore v2 PostgreSQL Adapter（最高优先级）

**已完成（2026-12-11）：** `knowledge_orchestrator::PostgresKnowledgeStoreV2` 实现 `KnowledgeStoreV2` 五个方法，SQL/事务原语在 `intel-db::card_repo`（`get_card_v2` / `lock_card_v2_tx` / `save_card_v2_tx` / `deprecate_card_v2_tx` / `list_cards_v2`），写入面仍锁在 F2 唯一写入方矩阵声明的文件内，`intel-db` 不反向依赖 `knowledge-contracts`。

PG conformance：`crates/knowledge-orchestrator/tests/knowledge_store_v2_pg.rs` 六个用例（workspace 隔离 / 三态 nullable / 合并后校验与事务回滚 / typed 过滤与越界分页 / 重复 deprecate 幂等且日志只一条 / 并发写不丢更新）。跑法：`RP_TEST_PG_DSN=<隔离库 dsn> RP_REQUIRE_PG_TESTS=1 cargo test -p knowledge-orchestrator --test knowledge_store_v2_pg`。四处判别力负控已实测（见契约文档 Implementation status）。

**结论：H1 已完成，不要重复实现。** 以下实施顺序保留为审计记录和复核清单；后续只在 conformance 暴露缺陷时补修。

**原实施步骤：**

1. 审计 `intel-db::card_repo`、迁移、索引、review log 表、所有写入入口和 F2 ownership matrix。
2. 在 `intel-db` 增加明确的 workspace-scoped repository 方法；所有 `get/update/deprecate` SQL 的 WHERE 同时包含 `workspace_id` 与 `knowledge_id`。
3. `update` 在事务中读取当前记录、应用 patch、校验合并后的完整记录（包括 AgentDerived、verified、risk、evidence 约束），再写入；并发更新使用版本号/CAS 或明确锁策略。
4. `deprecate` 在单个事务中完成状态变更与 append-only review log；重复调用幂等；不能物理删除卡片/证据。
5. `list` 只允许 typed filter，排序固定 `(created_at, knowledge_id)`，limit 1–1000；禁止把任意 JSON SQL 谓词暴露给 v2。
6. 在隔离 PostgreSQL 数据库验证 Adapter，不允许连接生产 DSN 做破坏性测试。
7. 让 PG Adapter 实现 `KnowledgeStoreV2`，不让 `knowledge-contracts` 依赖 `intel-db`；依赖方向应为 adapter crate → contract crate + DB crate。
8. 将相同 conformance suite 同时运行在 Memory 与 PostgreSQL Adapter 上。

**必须覆盖：** 同 ID 不同 workspace、越权 get/update/deprecate、patch clear/set/unchanged、并发更新、重复 deprecate、review log append-only、事务中途失败回滚、分页边界和稳定顺序、AgentDerived 完整记录约束。

### 5.2 Ingestion Engine v2 live PostgreSQL integration（P1）

**已完成第一阶段 conformance（2026-12-11）。**

**当前：** `PostgresIngestionEngine` 已将 typed v2 接口映射到现有 `intel-db::ingestion`，没有复制 SQL、没有新建表。新增 `tests/ingestion_v2_pg.rs`，真实 PostgreSQL 17.11 disposable database 5 passed / 0 failed；CI `postgres` job 已加入该 target。测试数据库名有 allowlist guard，拒绝长期业务库。

已覆盖：submit/status、相同请求 replay、相同 key 不同请求 conflict、workspace isolation、失败映射与修复来源后 retry、过期 PROCESSING lease reclaim、并发 submit 唯一 job/claim、REVIEW_PENDING 且不自动发布。`retry` 的未知 job / 跨 workspace job 统一映射为 `ContractError::NotFound`。

**剩余限制：** 新 v2 conformance 的完整端到端主路径使用 ResearchReport；DocumentRevision 的 adapter 映射有单测，底层 PG parser pipeline 另有集成测试。v2 仍映射存储 `contract_version=1.0`，没有 cancel 状态。

**实施：**

1. 使用专用隔离 PostgreSQL DB，加载仓库要求的 migrations 与 pg extensions。
2. 测试 submit、同请求 replay、同 key 不同 payload conflict、status、workspace isolation、retry、lease reclaim、failure mapping、review-pending 和完成态。
3. 验证并发 submit 的幂等唯一性、attempt_count 的 claim 语义、租约过期边界与 worker crash 恢复。
4. 检查存储 contract_version=1.0 到公开 v2 的映射，不得误称数据库协议已升级到 v2。
5. 将测试接入 CI 的可用 PostgreSQL service，或建立明确的专用集成 job；不能把 live PG 测试悄悄 skip 后仍报全绿。

### 5.3 Domain / Database type decoupling（P1）

1. 搜索 Kernel 公共 API 中的 `PgPool`、SQLite `Pool`、SQL row struct、domain entity、ORM 类型泄漏。
2. 画出每个依赖的所有权矩阵，确定数据模型的唯一权威层；`domain` 不应反向依赖 `intel-db`，`knowledge-contracts` 不应暴露 DB pool。
3. 把 SQL、事务、migration、row mapping 放入 DB adapter crate；把跨组件契约 DTO 放入 contracts；领域规则保留在 domain/service，不在两个位置复制。
4. 不为“解耦”而一次性搬迁全部 SQL；按一个 bounded context 一个 Adapter 迁移，每批有旧/新 parity tests。
5. 更新架构依赖检查与 ownership matrix；不能靠修改 baseline 或加豁免消除真实违规。

**验收：** Kernel contract crate 的依赖树无具体 DB driver；所有写表路径有唯一 owner；跨 workspace 安全谓词在 SQL 层；迁移回归、事务回滚、并发测试通过。

## 6. Core API 稳定化与发布供给链（P1）

### 6.1 API inventory / SemVer

1. 列出每个计划对外 crate 的 public modules、types、traits、feature flags、错误类型、MSRV 和资源依赖。
2. 分类：internal / experimental / stable；当前 workspace version `0.2.0` 和 `publish = false` 不能被误认为稳定承诺。
3. 建立 API compatibility 检查（例如 cargo-public-api 或等价工具），保存基线；每次 PR 检查新增/移除/签名变化。
4. 写 ADR：SemVer 规则、弃用窗口、兼容 facade、feature policy、MSRV、最低 Rust 版本、错误兼容策略、数据契约独立版本策略。
5. 明确 `CONTRACT_PLANE_VERSION` 与每个独立 contract module 的版本关系；additive module 不自动等于 plane major bump。
6. 生成 `CHANGELOG`、release notes、迁移指南和支持矩阵。

### 6.2 固定 Git revision 的真实消费者验证

**当前：** path dependency smoke 已通过；曾做过一次使用本机缓存的 `file://` Git 实验，但不是干净 CARGO_HOME 的远程 fetch。

**实施：**

1. 在仓库外创建第二个临时 consumer repo，设置全新 `CARGO_HOME`，不复用当前仓库 Git/Cargo 缓存。
2. 通过远程 Git URL + 固定 commit SHA 引入选定 crate，验证 cargo fetch / metadata / build / test。
3. 至少覆盖 Kernel 核心 crate、独立 standalone packages、features 和平台条件；记录 Rust 版本、OS、网络来源和 commit。
4. 测试断网/缓存缺失时错误信息可理解；不使用 branch/tag 浮动依赖作为稳定示例。
5. Git dependency 验收不等于 crates.io 发布验收；若后续发布 crates.io，再增加 cargo package/publish dry-run 和 package contents audit。

### 6.3 27 个 Workspace 外部编译期资源的交付

**当前：** 编译期资源扫描已通过：39 个生产引用、11 个 crate-local、28 个 workspace external references、27 个 unique external assets，missing=0 / outside-workspace=0。独立包交付仍未完成。

**实施：**

1. 按 crate 列出 27 个文件的来源、许可证、大小、是否可再分发、是否包含运行时数据。
2. 对每个目标 package 选择策略：`include` 到 crate、独立 asset package、build-time generated asset、运行时显式配置；不得通过 `../..` 偶然读取仓库根文件。
3. 明确资产版本和 SHA256；运行时可更新数据不得混入编译期不可变资源。
4. 用 `cargo package --list`、`cargo package --no-verify`（或等价审查流程）检查最终归档内容；在临时目录解包后独立编译。
5. 更新 `core_compile_asset_audit.py`，使它同时验证 package manifest 中的交付声明，而不只验证源码路径存在。

### 6.4 独立 package 发布门

三个现有 standalone package `retrieval-fusion`、`tool-state-machine`、`report-contract` 当前在根 Workspace `exclude`，分别维护自己的 manifest/测试。未来决定是否正式纳入 workspace 或独立仓库前，先做 ADR。不可仅为方便而把它们纳入 Workspace，导致受保护三分架构 baseline 失效。

## 7. 大文件与模块边界治理（P2）

已完成四处拆分，不要重新执行。剩余候选至少包括：

- `crates/agent-engine/src/agent_loop.rs`
- `crates/mcp-server/src/dispatch.rs`
- `crates/tool-engine/src/adapter/native_rust.rs`

**每个文件按以下步骤处理：**

1. 统计函数/类型/状态变更/数据库写入/外部副作用清单。
2. 建立调用图与职责图；识别哪些只是私有 helper，哪些是真正的独立 Port。
3. 先补行为测试和边界测试，再抽取单一职责模块。
4. 只迁移实现，不顺便重写算法；保持旧公开路径 re-export。
5. 拆分后运行所属 crate 全量测试、Clippy、架构扫描、外部 consumer smoke。
6. 检查编译时间、循环依赖和 `pub` 扩散；不要用 `pub` 代替正确的模块可见性。

若拆分不能降低耦合或无法建立独立测试，不应仅为了行数而拆。

## 8. 依赖、CI 与生产就绪（P1/P2）

### 8.1 依赖风险复查

参考 `docs/RIP-CORE-DEPENDENCY-RISK.md`。当前记录的 4 unmaintained + 4 yanked 不是漏洞结论。按上游修复、漏洞公告或升级窗口触发专项迁移；不盲目替换 `unsafe-libyaml`、不局部 pin serde 家族、不删除 Cargo.lock。

每次升级必须做：`cargo tree -i` 引入链、许可证、MSRV、API diff、全 Workspace tests、性能和序列化兼容回归。

### 8.2 CI 最终门禁

最终 CI 至少应验证：

- Rust fmt、Workspace tests、Clippy `-D warnings`；三个 standalone packages 的 fmt/test/clippy。
- Python 单测和锁文件一致性；STIX 互操作测试按现有 ADR 明确标注 skip 或在专用 job 安装锁定依赖，不能隐藏覆盖缺口。
- Web typecheck、format、Vitest、production build；Playwright/视觉门按仓库现有约定运行。
- 三分架构、五层依赖、领域耦合、F2 ownership、compile asset audit、external consumer smoke。
- migration / live PG integration、SQLite/PG conformance、backup restore smoke。
- API compatibility、package contents、fresh Git consumer。

任何 `SKIP` 必须记录原因、适用环境和替代验证；不得把 skip 当作通过。

### 8.3 生产就绪矩阵

逐项形成测试证据和运维文档：

| 领域 | 必须验收的内容 |
|---|---|
| 数据库迁移 | 全新安装、逐版本升级、重复执行、失败回滚、schema drift |
| 多租户安全 | 所有查询/写入 workspace scope；跨租户负向测试；权限绕过测试 |
| 备份恢复 | 定时备份、校验、异机恢复、恢复后 FTS/vector/index 重建与行数对账 |
| 权限与密钥 | secret 不进日志/错误/Artifact；最小权限；撤销即时生效 |
| 可观测性 | trace/run/correlation ID；指标、结构化日志、错误归因、审计链 |
| 执行安全 | subprocess 隔离、资源限制、网络策略、文件系统边界、取消和超时 |
| 并发与容量 | 负载模型、队列积压、数据库连接池、限流、背压、P95/P99 |
| 灾备 | RPO/RTO、故障演练、恢复步骤、外部依赖不可用时的降级策略 |
| 发布升级 | 兼容矩阵、migration ordering、回滚窗口、不可逆迁移说明 |
| 部署 | Linux / Windows / macOS（若声明支持）的依赖、安装、权限和升级矩阵 |

**最终生产结论必须来自实际演练。** 没有执行过的数据库恢复、远程 Git fetch、跨平台构建或故障演练，必须明确标记 NOT VERIFIED。

## 9. 推荐执行顺序与阶段交付

按依赖顺序推进，避免并行修改共享 contracts / migrations / CI 基线造成冲突。

| 阶段 | 优先级 | 主要交付 | 完成门槛 |
|---|---|---|---|
| H0 接手与基线 | 阻断项 | 干净的基线记录、dirty paths 归属、测试结果快照 | 不覆盖用户改动，所有失败有分类 |
| H1 KnowledgeStore PG | P1 | `intel-db` typed repository + PG Adapter + conformance suite | 已完成：6 项真实 PG conformance + 四处判别力负控通过 |
| H2 Ingestion PG | P1 | `ingestion_v2_pg.rs` + CI PostgreSQL job | 第一阶段完成：5 项真实 PG conformance 通过；DocumentRevision v2 full adapter path 仍可补强 |
| H3 Runner v2 | P1 | `runner-contracts` + Python Worker RunnerV2 + Engine cancel/artifact bridge | 两批完成；通用 orchestrator、Container/Native adapter、Artifact materialization 和完整行为矩阵仍待完成 |
| H4 Context / Plugin Ports | P1 | typed Context v2、Parser Registry、Collector、Store conformance | Memory/SQLite adapter 共用 conformance suite |
| H5 Retrieval v2 | P1 | 统一 typed request/response、PG/SQLite parity | live PG extension tests + 固定语料 ranking quality 达标 |
| H6 Report / Media | P1 | Renderer Port、资源封装、Document/Media Channel | 多格式/多媒体端到端与安全测试通过 |
| H7 DB / Domain 解耦 | P1 | ownership matrix、DB adapter 边界、依赖检查 | Kernel contracts 无 DB driver / domain 内部类型泄漏 |
| H8 API / Supply Chain | P1 | API inventory、SemVer ADR、fresh Git consumer、asset packaging | 新环境固定 revision build + package contents 完整 |
| H9 大文件与技术债 | P2 | 剩余大文件按职责拆分、依赖风险更新 | crate tests、Clippy、architecture gates 全绿 |
| H10 Production Readiness | 最终门 | 部署、权限、备份恢复、可观测性、容量与灾备证据 | 全矩阵有实测结果，RIP3 NOT PRODUCTION READY 结论经正式复核后才可调整 |

阶段 H1/H2 可在不同分支或独立工作目录并行研究，但共享 migration、`intel-db` 写入接口和 CI 变更必须串行整合。

## 10. 每个批次的工程实施模板

每次只交付一个可审阅的批次：

1. **审计**：读现有实现、调用方、migration、ownership matrix、既有测试和 dirty diff。
2. **设计**：写接口草案、依赖方向、状态机、错误语义、数据权限和兼容策略。
3. **ADR / contract**：破坏性变化前先写 ADR；新能力优先 additive，不直接破坏 v1。
4. **最小实现**：一个 Port + 一个 Adapter + 一个独立 consumer；不顺手重构无关文件。
5. **行为测试**：正常、异常、权限、并发、重试、幂等、回滚和边界值。
6. **兼容测试**：旧 API / 旧数据库 / 旧调用方行为保持或提供明确迁移。
7. **质量门**：fmt、crate tests、Clippy、Workspace tests、架构门禁、资源扫描、外部 consumer。
8. **文档**：契约、接入示例、限制、运维要求、测试证据、未完成事项。
9. **回归与报告**：列出改动文件、验证命令、通过/失败/skip、风险和下一批次。
10. **停手条件**：发现用户 dirty changes 冲突、数据迁移风险、生产 DB 连接、baseline 需要修改或接口语义不确定时，先停下来说明，不自行猜测。

## 11. 绝对禁止事项与变更纪律

- 不自动 commit / push；不 reset、clean、stash、checkout、rebase；不覆盖用户未提交内容。
- 不修改 `scripts/three_way_baseline.json`、架构扫描器豁免和历史验收证据来制造门禁通过。
- 不删除或重写 Cargo.lock；不为清空 warning 盲目升级依赖。
- 不把数据库 Pool、SQL row、Domain 内部对象泄漏到 Kernel 公共 contracts。
- 不把 workspace scope 放到应用层过滤；必须在 DB 查询谓词中落实。
- 不允许 Plugin Parser 自行声明信任、许可证、来源权限或绕过 manifest allowlist。
- 不让 Runner adapter 直接写终态、绕过预算/权限/Artifact/Evidence/审计。
- 不把 `REVIEW_PENDING` 当成已批准知识，不把 `FAILED` 当成可重复成功，不伪造不存在的 cancel 状态。
- 不在生产数据库运行破坏性集成测试；必须使用隔离测试数据库和独立凭据。
- 不因“行数太大”机械拆文件；不为达成抽象而复制 SQL 或业务规则。
- 不将历史测试数字、历史 CI 成功或 path smoke 夸大为远程发布、PG parity 或生产就绪证据。

## 12. 最终验收清单（全部勾选后才能结项）

### 架构与模块化

- [ ] 七个能力候选均有稳定边界、依赖闭包、行为测试和外部消费者验证。
- [ ] Runner 不依赖 Engine/数据库；Context、Plugin、Retrieval、Report、Media 各自有明确 Port/Adapter。
- [ ] DB / Domain / Kernel 依赖方向检查通过；所有数据写入 owner 唯一。
- [ ] 剩余超大文件已按职责治理，或有明确保留理由。

### 数据与安全

- [x] KnowledgeStore v2 PostgreSQL Adapter 真实 conformance 全通过（`tests/knowledge_store_v2_pg.rs`，6 用例，四处负控已验证判别力）。
- [x] Ingestion v2 PostgreSQL Adapter 真实隔离 PG conformance 通过（5 项；ResearchReport 主路径，DocumentRevision adapter 映射单测 + 底层 PG parser suite）。
- [ ] workspace isolation、权限、审计、事务、并发、幂等、重试和回滚测试全通过。
- [ ] SQLite / PostgreSQL 检索 parity 和固定语料质量门达标。

### 消费与发布

- [ ] API inventory、SemVer / compatibility ADR、弃用策略完成。
- [ ] 全新 CARGO_HOME 的远程 Git 固定 revision consumer 测试通过。
- [ ] 所有编译期外部资产可随目标 crate 完整交付，package 解包后独立构建通过。
- [ ] 目标 crate 的 features、MSRV、平台和许可证矩阵明确。

### 工程质量与生产

- [ ] Rust / Python / Web / migrations / CI 全门禁通过，所有 SKIP 有书面原因。
- [ ] 备份恢复、权限撤销、部署升级、故障和容量演练有实测证据。
- [ ] 文档与代码版本一致；消费者快速上手能在新环境复现。
- [ ] RIP3 最终能力状态文件已基于证据更新，不再存在未解释的 NOT PRODUCTION READY 项。

### 结项声明

结项报告必须给出：

- 交付的 crates / API / Adapter / migration 清单；
- 实际执行的命令、环境、commit SHA、测试通过/失败/忽略数字；
- PostgreSQL、远程 Git、资源打包和生产演练的证据位置；
- API 稳定等级、MSRV、平台和兼容矩阵；
- 未解决风险、明确不支持的能力和后续维护责任。

只要任一 P1 项未完成，结论必须写“RIP Core 部分完成 / 尚未 Production Ready”，不得写“全部完成”。

## 13. 相关文档入口

- [当前工程实施状态](RIP-CORE-IMPLEMENTATION-STATUS.md)
- [消费者接入指南](RIP-CORE-CONSUMER-QUICKSTART.md)
- [外部消费者证明](RIP-CORE-EXTERNAL-CONSUMER-PROOF.md)
- [Runner Port](RIP-CORE-RUNNER-PORT.md)
- [Knowledge Source Store / Parser Port](RIP-CORE-KNOWLEDGE-SOURCE-STORE-PORT.md)
- [Context Manifest Store Port](RIP-CORE-CONTEXT-MANIFEST-STORE-PORT.md)
- [Retrieval Port](RIP-CORE-RETRIEVAL-PORT.md)
- [Retrieval Fusion](RIP-CORE-RETRIEVAL-FUSION.md)
- [Tool State Machine](RIP-CORE-TOOL-STATE-MACHINE.md)
- [Report Contract](RIP-CORE-REPORT-CONTRACT.md)
- [Knowledge Store v2 contract](../crates/knowledge-contracts/contracts/knowledge-store-v2.md)
- [Ingestion v2 contract](../crates/knowledge-contracts/contracts/ingestion-v2.md)
- [Compile-time asset audit](RIP-CORE-COMPILE-ASSET-AUDIT.md)
- [Dependency risk ledger](RIP-CORE-DEPENDENCY-RISK.md)
- [Kernel / Domain / App modularization](RIP-MODULARIZATION.md)
- [RIP3 capability status](rip3/RIP3-COMPREHENSIVE-CAPABILITY-STATUS.md)
