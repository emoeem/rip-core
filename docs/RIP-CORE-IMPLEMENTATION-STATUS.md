# RIP Core 后续治理实施状态

| 项 | 值 |
|---|---|
| 状态 | 分阶段实施中；已完成第一批工程门禁与外部消费者接入 |
| 日期 | 2026-12-10 |
| 代码基线 | Git HEAD `d91558927a45b808f1cc8844128b091247f9b2ac` |
| 工作区 | 保留原有三项未提交修改；本轮新增工程治理改动 |
| 执行纪律 | 不自动提交、不推送、不 reset、不清理用户工作区 |

## 一、当前产品定位

RIP Core 是一套可复用的工程能力内核，目标是把工具、插件、知识契约、检索、工作流、Agent、审计和运行时治理能力提供给多个独立应用使用。

当前仓库仍是 RIP 完整平台的 Monorepo，不应把「Kernel 逻辑分层通过」表述成「所有 Core crate 已可独立发行」。三分架构（Kernel / Domain / App）与五层依赖约束解决不同问题：前者定义业务可拆卸边界，后者约束代码依赖方向。

## 二、已完成的工作

### 2.1 基线与架构复核

| 检查 | 本轮实测 |
|---|---|
| Git HEAD | `d91558927a45b808f1cc8844128b091247f9b2ac` |
| Cargo Workspace package | 32（另有三个独立 package，不计入 workspace） |
| 三分架构 | Kernel 24 / Domain 5 / App 3 |
| 普通依赖边 | 114 |
| 三分架构检查 | PASS，0 violations |
| 五层依赖检查 | PASS，0 新增违规、0 stale baseline |
| 领域耦合检查 | PASS，0 violations / 0 data errors |
| 文档 IA 门禁 | PASS |

命令：

```bash
python3 scripts/arch_three_way_check.py
python3 scripts/arch_dep_check.py
python3 scripts/arch_domain_coupling_check.py
python3 scripts/verify_gates.py --gate 5
```

### 2.2 格式治理

此前检查发现 44 个 Rust 文件与 rustfmt 输出不一致，Web 有 12 个源码/测试文件及一个 pnpm lockfile 被 Prettier 报告。

本轮完成：

- 对 44 个 Rust 文件运行 `cargo fmt --all`。
- 对 12 个 Web 源码/测试文件运行 Prettier。
- 将非当前 npm 消费入口的 `pnpm-lock.yaml` 加入 `web/.prettierignore`，避免格式化工具改写包管理器锁文件。
- CI Rust job 增加 `cargo fmt --all -- --check`。
- CI Web job 增加 `npm run format:check`。

验收命令：

```bash
cargo fmt --all -- --check
cd web && npm run format:check
```

### 2.3 外部消费者接入

新增：

- `scripts/core_external_consumer_smoke.sh`
- `docs/RIP-CORE-EXTERNAL-CONSUMER-PROOF.md`
- `docs/RIP-CORE-CONSUMER-QUICKSTART.md`

烟测在仓库外创建独立 Cargo package，通过普通 path dependency 引入六个 workspace crate 与三个独立 package（retrieval-fusion、tool-state-machine、report-contract），调用公开 API，并实际执行测试断言。2026-12-10 实测 1 passed / 0 failed，脚本输出 `CORE_EXTERNAL_CONSUMER=PASS`。

CI Rust job 已接入该烟测。

### 2.4 大文件职责拆分

本轮对四处具有清晰职责边界的超大文件完成了无行为目标的模块拆分：

| 原文件 | 原行数 | 新结构 | 目标 crate 验收 |
|---|---:|---|---|
| plugin-runtime/src/ingest.rs | 4,547 | 摄取编排、来源解析、Markdown、Nuclei、RTIS、测试分离；解析器再按来源拆分 | 93 passed / 3 ignored |
| search-engine/src/index.rs | 2,460 | RTIS 专用索引适配移至 index/source_adapter.rs | 33 passed / 0 ignored |
| agent-engine/src/agent_loop.rs | 2,757 | transcript fold、parallel dispatch、keyword planner 分离 | 82 passed / 0 ignored |
| mcp-server/src/dispatch.rs | 2,485 | Policy Resolver 输入装配与决策载荷移至 dispatch/resolver.rs | 38 passed / 0 ignored |

拆分原则：

- 保持现有公开入口路径和函数签名。
- 仅将原有私有实现移动到子模块；跨模块访问使用 pub(super)。
- 不改写业务算法、不改变数据库 schema、不更改运行时配置。
- 每个 crate 拆分后立即运行自身全量测试。

仍需继续拆分的文件包括 agent-engine/src/agent_loop.rs（主循环仍约 2,393 行）、mcp-server/src/dispatch.rs（主调度仍约 2,169 行）和 tool-engine/src/adapter/native_rust.rs（约 2,077 行）。本轮只抽取了可独立验证的辅助职责，没有宣称这些大文件已经完成模块化。

### 2.5 资产摘要保护

全量 rustfmt 规范化了两个此前被内容摘要钉保护的 RTIS 源文件：poc.rs 与 task.rs。逐项审阅确认差异仅为换行、缩进和参数布局，没有业务 token、常量、分支或返回结构变化。保留 first_batch_b5 的内容钉，并更新到本轮已审阅的 SHA-256；first_batch_b5 两项回归均通过。

### 2.6 Plugin Knowledge Source Store Port（第一阶段）

在原有 `plugin-runtime::ingest` 的解析/编排与 SQLite 写入之间增加 `KnowledgeSourceStore` 端口：

- `KnowledgeSourceStore` 定义来源权益校验与批次持久化接口。
- `IngestBatch` / `IngestWriteReport` 作为解析结果与存储回执载荷。
- 新增 `ingest_knowledge_source_with_store`，允许调用方注入自己的 Adapter。
- 原有 `ingest_knowledge_source[_with_opts](&Pool, ...)` 保持兼容，由 `SqliteKnowledgeSourceStore` 承接原 SQL、事务、幂等和 dry-run SAVEPOINT 回滚。
- SQLite 写入实现移至 `crates/plugin-runtime/src/ingest/sqlite_store.rs`；原有 `knowledge_ingest`、`knowledge_source_entry` 和 Nuclei 快照对账语义不变。
- 新增 `crates/plugin-runtime/tests/knowledge_source_store_port.rs`，以独立 integration-test crate 实现内存 Adapter，并覆盖真实 Markdown 解析、来源权益拒绝 fail-closed、Manifest 权限闸先于 Adapter 三条路径。

验收：`cargo test --offline -p plugin-runtime` 通过（单元测试 40 passed / 0 failed / 3 ignored；所有 integration-test suites 通过，新 adapter consumer tests 3 passed）；`cargo clippy --offline -p plugin-runtime --all-targets -- -D warnings`、`cargo fmt --all -- --check`、`git diff --check` 通过。

**边界：这只是存储目标端口的第一阶段，不等于独立 Ingestion SDK。** Parser/Collector 仍在 plugin-runtime；RTIS/Nuclei 来源读取仍依赖来源包的 SQLite 结构；DTO 与 RuntimeError 仍属于 plugin-runtime；Trait 的事务/dry-run 约束还需 conformance suite。详细边界见 [RIP-CORE-KNOWLEDGE-SOURCE-STORE-PORT.md](RIP-CORE-KNOWLEDGE-SOURCE-STORE-PORT.md)。

### 2.7 独立 RRF / MMR 检索融合包

新增 `crates/retrieval-fusion`：

- 纯 Rust package，无任何第三方依赖；显式从根 Cargo Workspace 排除，避免为了登记新 tier 而修改受保护的 `scripts/three_way_baseline.json`。
- `FusionHit` 将稳定 ID、相关分、来源标记和文本相似字段抽象成调用方实现的适配边界。
- `reciprocal_rank_fusion` 实现跨通道 RRF；对同分结果按 stable ID 排序，保证确定性。
- `maximal_marginal_relevance` 实现基于词面 Jaccard 的 MMR；校验 lambda、非有限分数与 limit 边界。
- `knowledge-orchestrator::search::SearchHit` 实现 `FusionHit`；原有 `rrf_fuse`、`mmr_diversify`、常量与调用路径保持兼容。MMR 仍在 rerank 后使用，不把 RRF 分数误作 0-1 相关分。
- 独立 manifest 测试、fmt、clippy 被显式加入 CI；外部消费者烟测从仓库外实现 trait 并调用算法。

验收：独立包 4 tests passed；`knowledge-orchestrator --lib` 17 passed；`unified-search --lib` 回归在本轮 workspace 测试中覆盖；独立外部消费者 smoke 继续覆盖该包。

详细接口与限制见 [RIP-CORE-RETRIEVAL-FUSION.md](RIP-CORE-RETRIEVAL-FUSION.md)。

### 2.8 独立工具执行状态机 package

新增 `crates/tool-state-machine`：

- 零第三方依赖，独立于根 Workspace；不引入 domain、数据库或 Runner。
- 中性化八个工具运行状态、11 个合法状态对、终态不可迁出规则和协作取消请求条件。
- `tool-engine::state` 保留原 API，以适配函数将 `domain::ToolRunStatus` 转换为独立枚举并委托决策。
- parity test 对照原有公开 transition list；原 `contract_min_set` 全路径回归通过。
- CI 与外部 consumer smoke 显式覆盖 standalone package。

验收：独立包 3 tests passed；`tool-engine --test contract_min_set` 8 passed；clippy 与外部 consumer smoke 通过。

该抽取只完成状态机内核；Tool Engine 的数据库协调、预算、Runner Adapter、Artifact 与 Envelope 仍保留在 `tool-engine`。

### 2.9 Context Broker Manifest Store Port

新增 `ContextManifestStore: Send + Sync`，并将 `Broker` 泛型化为 `Broker<M: ContextManifestStore = ManifestStore>`：

- `ManifestStore` 继续作为默认 SQLite Adapter，原有 `Broker::new(..., ManifestStore, ...)` 调用不需要修改。
- 自定义 Adapter 可以实现 append-only header/item/ref-event 写入、manifest read-back 和 expanded-token 事件推导。
- 新增 `context-broker/tests/manifest_store_port.rs`：用内存 Adapter 实际驱动 `Broker::assemble`，再经同一端口读回 Manifest、Catalog item 与 Assembled 事件。
- 既有 `ContextSource` 仍负责候选与内容来源；新端口只解耦 Manifest 持久化，不把来源读取和持久化职责混在一起。
- 新增 `knowledge-contracts::context::Context` 的生产实现：`Broker<M>` 直接实现 L1 `assemble` / `expand` / `budget_report`；JSON 请求字段校验与 ContextBrokerError → ContractError 映射集中在 `contract_adapter.rs`。
- 内存 Store integration test 通过 L1 trait 调用真实 Broker 装配，再读取预算报告；缺字段 expand 请求 fail-closed。

验收：Store Port 与 L1 Context contract integration tests 2 passed；`context-broker --lib` 11 passed；clippy 零警告。

**边界：** DTO、Intent、Layer/Kind 词表和来源模型仍依赖 context-broker/domain；Context trait v1 使用 Value，`expand` 返回 JSON projection，尚未形成独立 Context SDK。详见 [RIP-CORE-CONTEXT-MANIFEST-STORE-PORT.md](RIP-CORE-CONTEXT-MANIFEST-STORE-PORT.md)。

### 2.10 Retrieval L1 契约双后端适配

`knowledge-contracts::retrieval::Retrieval` 之前只有 trait 与契约文档，没有生产实现。现在 `search-engine::SearchEngine` 实现该 trait：

- `search` 将 JSON 解析为 `SearchQuery`，调用 SQLite FTS5/BM25 引擎，并将底层查询/存储错误映射为 `ContractError`。
- `fuse` / `diversify` 将通道/命中 JSON 解析为 `SearchHit`，委托给独立 `retrieval-fusion` 包。
- `SearchQuery` / `SearchFilters` / `SearchHit` 增加 serde 输入形状；缺省字段使用默认值。
- 新增适配器单测，覆盖 RRF 跨通道共识、MMR 多样化和 malformed payload 拒绝。

验收：`cargo test --offline -p search-engine --tests` 通过（33 unit + 2 integration）。

随后新增 `knowledge-orchestrator::retrieval_adapter::PostgresRetrieval`，把 PostgreSQL BM25 + pgvector hybrid search 接入同一 trait，并复用 RRF/MMR。workspace_id 必填、approved_only 默认 true、knowledge_type fail-closed；底层 SQL 保留 workspace/review/risk 前置谓词。

验收：`knowledge-orchestrator --lib` 17 passed；adapter 输入测试覆盖 workspace、类型词表、approved-only 默认和 malformed filter。尚缺 live PostgreSQL + pg_search/pgvector 端到端与跨后端排名 parity 测试。v1 仍使用 Value，两个 adapter 的 search JSON shape 还未统一。

详见 [RIP-CORE-RETRIEVAL-PORT.md](RIP-CORE-RETRIEVAL-PORT.md)。

### 2.11 Report IR v1 独立契约包

将原 `report-engine::ir` 数据模型与校验器提取为独立 `report-contract` package：

- 只依赖 serde / serde_json / jsonschema；不依赖 database、domain、report-engine 或 RIP runtime。
- 原 `report_engine::ir::*` 保留兼容重导出，既有渲染器和调用方不需要同步迁移。
- Report IR v1 schema 继续以根 `schemas/report-ir/report-ir-v1.schema.json` 为单一事实源，通过 `include_str!` 编译期嵌入；该 package 的 Git/path 消费需要保留仓库根 schema 资产。
- 新增 standalone package tests：规范 fixture、未知字段/词表 fail-closed、跨字段约束、关联 ID 长度边界和 JSON round-trip。
- 外部消费者 smoke 已直接依赖 `report-contract` 并调用 `from_json()`。

验收：独立包 4 tests passed；`report-engine` 既有 48 个 unit/integration tests 全通过；外部消费者 smoke 1 passed。该包当前仍 `publish = false`，且 schema 资产尚未独立复制到 crates.io 包内，故目前证明的是同仓 Git/path 复用，不是 crates.io 发布就绪。

详见 [RIP-CORE-REPORT-CONTRACT.md](RIP-CORE-REPORT-CONTRACT.md)。

### 2.12 F2 数据写入归属收敛

修正 F2 所有权检查在模块拆分后的旧路径，并把仍位于 L2 编排层的 PostgreSQL 写入下沉到 `intel-db`：

- 新增 `intel-db::embed_worker::upsert_card_vectors`，`knowledge-orchestrator` 只负责推理/批处理，不再直接写 `knowledge_card_vectors`。
- 新增 `intel-db::candidate_semantic` 两个事务接口，分别原子 upsert 候选向量、替换本次 ingestion 的 review-only 相似建议快照；编排层不再直接写 `knowledge_ingestion_candidate_vectors` / `knowledge_ingestion_candidate_similarity_suggestions`。
- Plugin Runtime 的两张来源表 SQL 语句作为唯一常量留在 F2 约定的 `ingest.rs` 归属模块；`ingest/sqlite_store.rs` 只执行这些语句并拥有事务/SAVEPOINT，不复制 SQL。
- `ingest/tests.rs` 增加 crate-level `#![cfg(test)]` 标记，并将唯一直接 SQL 状态翻转改为调用受控 `knowledge_review::set_review_status`；测试模块不再包含生产表写入 SQL。
- 更新 `docs/architecture-3.0/13-l1-data-ownership-matrix.md` 的实际文件位置；不修改 BASELINE，也不新增豁免项。

验收：`f2_contract_check.py ownership` 通过，26 张有写入的知识表全部有归属声明；9 条原有违规仍按既有 baseline 显式登记，未新增违规。`intel-db --lib` 35 passed；`knowledge-orchestrator --lib` 17 passed；`parser_pipeline` 6 passed。

### 2.13 Plugin Knowledge Parser Port

为 `KnowledgeSourceStore` 增加并列的 `KnowledgeSourceParser` 注入边界：

- 新增 `KnowledgeSourceParser` trait 与 `BuiltinKnowledgeSourceParser` 默认实现。
- Orchestrator 不再直接 match 调用具体 parser；通过 trait 接收 `kind + KindConfig + package root + snapshot context`，返回 `ExtendedItem + FilterStats`。
- 新增 `ingest_knowledge_source_with_adapters`，允许调用方同时注入 Parser 与 Store；原 `ingest_knowledge_source_with_store` 保持兼容并默认使用内置 parser。
- manifest permission、固定 parser allowlist、content kind、license policy、max_entries 与持久化权限仍由 orchestrator 控制。
- Parser 返回后，Orchestrator 校验 item.kind 必须与声明一致，并强制重写 license / rights / source type / URL / path / commit，防止自定义 parser 伪造来源快照。
- 集成测试使用 CountingParser + MemoryStore，验证实际调用、标准化输出、dry-run、伪造 provenance 被覆盖及错误 content kind fail-closed。

验收：`plugin-runtime --lib` 40 passed / 3 ignored；Store/Parser Port integration 4 passed；Clippy 零警告。

**范围：** 该 trait 当前仍属于 plugin-runtime L2，且只允许替换现有白名单 content kind 的解析实现；尚不是独立 L1 Ingestion SDK，也没有新的 parser plugin discovery / registry。

详见 [RIP-CORE-KNOWLEDGE-SOURCE-STORE-PORT.md](RIP-CORE-KNOWLEDGE-SOURCE-STORE-PORT.md)。

### 2.15 Runner Port ownership correction + Runner v2 first batch

- 旧 `RunDriver` 已从 `agent-engine::tool_link` 下沉至 `tool-engine::runner`；旧 Agent 路径保留兼容 re-export。
- 新增独立 `crates/runner-contracts` package（当前 0.1.0 / publish=false），依赖闭包只有 serde_json；它不依赖 Engine、Registry、Agent、SQLite 或 PostgreSQL。
- 新契约包含 `RunnerRequest`、`RunnerContext`、`RunnerBudget`、`RunControl`、`RunnerOutcome`、`RunnerArtifact`、`RunnerEnvironment`、`RunnerExecution`、`RunnerFailure` 与 `RunnerV2`。
- `PythonWorkerAdapter` 与 `tool_engine::PythonWorkerRunner` 已实现 RunnerV2；`execute_via_engine` 已通过 RunnerV2 执行，Engine 构造 Request/Context 并提供 Engine-backed `RunControl`。
- `EngineRunControl` 轮询持久化 cancel_requested_at，兼容定时取消；真实 Python debug worker 测试覆盖无 Engine 的独立 control 与外部 Engine.request_cancel 两条路径。
- Engine 已将 `RunnerArtifact` 校验并桥接到 Artifact 表；Artifact batch 使用单事务登记，避免写入失败后留下部分记录。Python Worker 当前返回空 artifacts，旧截断 artifact 路径保留。
- `RunnerEnvironment` 的 runtime_type / runtime_node_id 进入终态信封；image_digest / host_fingerprint 尚未贯通。
- 新增仓库外 consumer smoke，验证第三方只依赖 runner-contracts 即可实现 RunnerV2。

验收：runner-contracts 2 unit + 1 external consumer passed；tool-engine 72 unit tests + 全部 integration tests 通过（python_worker_e2e 10 passed）；runner-contracts 与 tool-engine Clippy 零警告；外部 consumer smoke `CORE_EXTERNAL_CONSUMER=PASS`。

**边界仍未完成：** 旧 `RunDriver::drive` 仍接收 `&Engine`；尚未抽取通用 Engine-owned RunnerOrchestrator；进度持久化、artifact bytes/materialization 与 URI policy、Container/Native Rust v2 adapter、完整跨 Runner conformance 尚未完成。独立 package 仍未发布。详见 [RIP-CORE-RUNNER-PORT.md](RIP-CORE-RUNNER-PORT.md)。

详见 [RIP-CORE-RUNNER-PORT.md](RIP-CORE-RUNNER-PORT.md)。

### 2.16 KnowledgeStore v2 typed contract

新增 `knowledge_contracts::knowledge_store_v2::KnowledgeStoreV2`，保留 legacy v1：

- 每个方法都显式传入经过校验的 `WorkspaceId`；ID 读写契约要求存储实现使用 `(workspace_id, knowledge_id)` 作为定位条件，跨 workspace 与不存在统一返回 NotFound。
- 引入 typed Draft / Patch / Filter / Record / Page，confidence 和 title 共用输入校验；nullable patch 用 `Option<Option<T>>` 表达 unchanged / clear / set。
- PageRequest 限制 `limit=1..=1000`，并要求 `(created_at, knowledge_id)` 稳定排序。
- 移除模糊 delete 语义：v2 `deprecate` 明确对应 review_status=DEPRECATED + append-only review log；重复 deprecate 幂等，不物理删除证据链。
- 新增独立 consumer conformance test，验证跨 workspace 隔离、分页、软废弃审计幂等、nullable patch 清空。

验收：Knowledge Contracts 11 unit tests；v1 consumer 2 passed；KnowledgeStore v2 consumer 2 passed；Clippy 零警告。

**已完成生产 PostgreSQL Adapter（2026-12-11）：** `knowledge-orchestrator::PostgresKnowledgeStoreV2` 已实现 `KnowledgeStoreV2` 五个方法；SQL/事务原语在 `intel-db::card_repo`，`intel-db` 不反向依赖 `knowledge-contracts`。真实隔离 PG conformance 6 passed / 0 failed，覆盖 workspace 隔离、三态 nullable patch、合并后校验/事务回滚、typed filter/分页、deprecate 幂等审计日志、并发写锁无丢失更新；四处判别力负控均能让对应测试变红。详见 `crates/knowledge-contracts/contracts/knowledge-store-v2.md`。

**边界：** v1 `CONTRACT_PLANE_VERSION=1.0.0` 不变，v2 是 additive module；PostgreSQL Adapter 生产部署和真实环境备份/恢复仍归生产就绪阶段验收。

详见 `crates/knowledge-contracts/contracts/knowledge-store-v2.md`。

### 2.17 Ingestion Engine v2 + PostgreSQL Adapter

- 新增 `knowledge_contracts::ingestion_v2::IngestionEngineV2` typed port：workspace、幂等键、来源引用、requester、RunId / TraceId 均为显式类型。
- 状态机严格对齐现有持久化词表：PENDING / PROCESSING / REVIEW_PENDING / COMPLETED / FAILED；attempt_count 定义为 claim 次数。
- 明确同 workspace/key 同请求幂等、不同请求冲突、30 分钟 PROCESSING lease reclaim、retry 对 PENDING/FAILED/过期 PROCESSING 的语义。
- 明确本版没有 cancel：存储状态词表与 worker 取消协议均未支持，接口不伪造 CANCELLED。
- `knowledge-orchestrator::PostgresIngestionEngine` 实现 trait，委托现有 `intel-db::ingestion`，不复制 SQL、不新增迁移；公开 typed v2 到存储 contract_version=1.0 的映射有单测。
- 独立 consumer test 覆盖 workspace 隔离、幂等冲突、failed retry；adapter 单测覆盖五态映射、来源前缀与 failure 配对 fail-closed。

验收：Knowledge Contracts 11 unit tests + v1 consumer 2 + KnowledgeStore v2 consumer 2 + Ingestion v2 consumer 2；Knowledge Orchestrator 20 unit tests；两 crate Clippy 零警告。

**已完成真实 PostgreSQL Adapter conformance（2026-12-11）：** 新增 `crates/knowledge-orchestrator/tests/ingestion_v2_pg.rs`，在一次性隔离 PostgreSQL 17.11 数据库上 5 passed / 0 failed。覆盖 submit/status、同请求 replay、同 key 不同请求 conflict、workspace-scoped NotFound、并发相同提交只创建一个 job/claim、失败后修复权威来源并 retry、30 分钟过期 PROCESSING lease reclaim、REVIEW_PENDING 且 published=false。测试运行前强制检查数据库名，只允许 `rip_test`（CI disposable service）、`rip_it_*` 或 `rip_h2_ingestion_*`；本地使用 `rip_h2_ingestion_20261211c`，测试结束已删除该临时库。Adapter 的 `retry` 先按 workspace 查询，不存在或跨 workspace 统一返回 `ContractError::NotFound`。CI PostgreSQL job 已加入该 target，且已有 `RP_REQUIRE_PG_TESTS=1` fail-fast 环境变量。

**边界：** live v2 PG conformance 的主路径覆盖 ResearchReport；DocumentRevision 映射由 Adapter 单测覆盖，底层真实 DocumentRevision ingestion 仍由既有 parser pipeline PG suite 覆盖。v2 仍映射到存储 `contract_version=1.0`，不提供未实现的 cancel。

详见 `crates/knowledge-contracts/contracts/ingestion-v2.md`。

### 2.18 CI 与 Python 依赖治理口径

- STIX 互操作测试依赖 `stix2`，CI 仍按 `RT-2-ADR-VENV-GOVERNANCE.md D8.2` 保持裸 Python 与零第三方依赖安装面；这两组测试在 CI 显式 skip，不擅自安装完整 requirements lock。
- `workers/python/.venv` 的完整 Python 测试本轮实测 256 项通过；lock 完整性另 5 项通过。CI 仍保持裸 Python 与零第三方安装面，这是与本地 venv 不同的覆盖口径。
- Runner Port、KnowledgeStore v2 与 Ingestion Engine v2 加入后的完整 Workspace 回归：249 个测试组，1,816 passed / 0 failed / 6 ignored；`first_batch_b2` 的 protected-scripts 测试也通过。
- 2026-12-11 H3 / H1 / H2 合并回归：251 个 Workspace 测试组，1,830 passed / 0 failed / 6 ignored；Workspace Clippy `-D warnings` 通过。四个 Workspace 外 standalone packages 单独验收：`retrieval-fusion` 4、`tool-state-machine` 3、`report-contract` 4、`runner-contracts` 3，合计 14 passed；另有真实隔离 PG conformance：KnowledgeStore v2 6 passed、Ingestion v2 5 passed（分库运行，不计入 Workspace 汇总）。
- 三个 Workspace 外 standalone package 单独验收：`retrieval-fusion` 4 passed，`tool-state-machine` 3 passed，`report-contract` 4 passed；独立包合计 11 passed。当前已验收口径为 1,827 passed / 0 failed / 6 ignored。
- Web 验收：TypeScript typecheck、Prettier、24 个 Vitest 文件 / 162 项测试、生产 build 全部通过（Web 代码本轮仅格式治理）。
- 最终 Rust 静态检查：Workspace Clippy `-D warnings` 通过；三个独立 package 各自 fmt / test / Clippy 通过；外部消费者 1 passed。
- CI YAML 经 actionlint 与 YAML parser 检查通过；外部消费者 smoke 与编译期资源闭包扫描均接入 CI。
- Cargo 依赖审计返回 8 条已允许警告（4 条 unmaintained、4 条 yanked），无漏洞型公告，退出码 0；风险链与升级条件已登记到 RIP-CORE-DEPENDENCY-RISK.md，不盲目升级无修复线依赖。
- 保留受保护的 scripts/arch_three_way_check.py 与 scripts/three_way_baseline.json 原样不变；外置 ingest 测试模块在文件顶部显式标记 cfg(test)，遵循原扫描器的测试代码跳过规则。
- 新增 scripts/tests/test_arch_three_way_check.py 两项回归测试，覆盖外置测试模块自标记与未标记源码仍被统计，并接入 Python CI job。
- 三分词汇门禁沿用原始 baseline，当前实测 0 violations；verification-engine 69/69、search-engine 64/68、intel-db 60/60、context-broker 54/54、report-engine 33/44、plugin-runtime 29/30、unified-search 5/5。
- 编译期资源闭包扫描通过：39 个生产 include 引用，11 个 crate-local，28 个 Workspace 外部引用（27 个唯一文件），缺失路径 0、越界路径 0；审计清单见 RIP-CORE-COMPILE-ASSET-AUDIT.md。
- 审计器对 inline 与 out-of-line cfg(test) 代码做排除，确认 report-engine 的 main-report.json 引用属于测试模块，不误报为生产依赖；没有复制或移动 fixture。

## 三、仍未完成的治理任务

下列事项不能因为第一批门禁通过就标为完成。

| 优先级 | 任务 | 当前状态 | 验收标准 |
|---|---|---|---|
| P1 | 七个「抽 trait 后可复用」候选模块的独立消费者验证 | 部分完成；RRF/MMR、Tool State Machine、Report IR Contract 已独立 package；Plugin Knowledge Source 与 Context Broker 有可注入 Store Port，Context Broker 已实现 L1 Context trait；Retrieval L1 已接 SQLite/PG 两个 Adapter。**Parser 注入 Port 与 Collector 中性化已完成（2026-12-12）**：`ParserRegistry` 按 `(content_kind, parser_key)` 配对粒度覆盖（换 `cisa_kev_json` 不会连带换掉同 kind 的 `markdown_links`），另新增 `KnowledgeSourceCollector` 把 RTIS 三类的读路径（`knowledge.db` 专有表布局）也变成可注入边界——默认 `BuiltinKnowledgeSourceCollector` 逐行保持原行为，注入入口 `ingest_knowledge_source_with_full_adapters`；`crates/plugin-runtime/tests/collector_port.rs` 三条判据（默认路径等价 / 注入采集器真被调用且条目来自它 / 采集器越不过 manifest 权限）全绿。**Store conformance suite 已完成**：`knowledge_contracts::store_conformance` 十条判据，PG 与 SQLite 两个实现共用同一份，随 suite 自带 `BadStore` 变异负控。**仍缺**：**解析出口到收口层的端到端已补（2026-12-12）**：`crates/document-router/tests/untrusted_handoff_e2e.rs` 走真实 PDF 通道（真 pdfinfo/pdftotext 子 run）把 `outcome.unified` 原样交给 `report_engine::untrusted::attach_to_ir`，四条判据（含两条负控与一次变异负控）。仍缺：完整 Runner Port、live PG parity 的自动化、报告渲染器独立包。**typed v2 request schema 已完成（Retrieval；v1 保留兼容）**：`knowledge-contracts::retrieval_v2`（`RetrievalRequestV2` / `RetrievalFiltersV2` / `RetrievalHitV2` / `RetrievalResponseV2` + `trait RetrievalV2`）把原先 `serde_json::Value` 的收发边界换成编译期形状，`validate()` fail-closed（空/超长关键词、limit、offset、质量下界、workspace_id、NUL）；实现在 `search-engine::contract_adapter_v2`，v1 `Retrieval::search(&Value)` 与 v1 adapter 行为一字未动。范围仅此一条边界：Context manifest 仍是 v1 JSON（见 `RIP-CORE-CONTEXT-MANIFEST-STORE-PORT.md`），Ingestion 的 typed v2 已有独立记录（上文 `PostgresIngestionEngine` 条目），二者不在本轮范围内 | 每个模块有隔离依赖闭包、外部消费者测试和行为测试 |
| P1 | 数据库/领域类型解耦评估 | **已完成（typed v2 落地）**：`knowledge_contracts::knowledge_store_v2`——`WorkspaceId::try_new`（非空 + 72 字节上限）作为每个方法的必填参数（含按全局 ID 的 `get`），`KnowledgeCardPatch` 类型化取代任意 JSON，`Page{offset,limit}` 有界定分页，`deprecate` 是唯一生命周期出口（无物理删除，软删除单一真相是 `review_status`），错误一律 `ContractError` 且被拒的跨 workspace `update` 必须零副作用。两个适配器（PG `PostgresKnowledgeStoreV2` / SQLite `SqliteKnowledgeStoreV2`）**同一套 10 条 conformance 判据**（`knowledge_contracts::store_conformance`）+ `BadStore` 变异负控（把入参 workspace 一律改写成固定 workspace，必须红并点名 `case_cross_workspace_get_is_not_found`） | 每个模块有隔离依赖闭包、外部消费者测试和行为测试 |
| P1 | Core 稳定 API 与兼容策略 | **已完成**：①公开 API 清单 `docs/api/API-INVENTORY.md` + `api-inventory.json`（42 crate × 版本/MSRV/许可/publish/stability/依赖数/pub 条目/features，`rp-api inventory` 生成，`--require-license` 门禁）；②SemVer 规则 `docs/adr/ADR-002-semver-and-api-compatibility.md`（experimental / pre-release / stable 三段语义 + `CONTRACT_PLANE_VERSION` 与包版本两条线何时联动 + 弃用周期 + feature/MSRV policy）与 `docs/api/API-COMPATIBILITY-POLICY.md`；③破坏性变更：`crates/api-inventory/src/api_break.rs` 六类判定码（REMOVED / SIGNATURE / ENUM_VARIANT / STRUCT_FIELD / TRAIT_METHOD / VISIBILITY）+ 13 条测试 + 两条变异负控，`rp-api snapshot --check` 对 4 个承诺包逐字节比基线；④兼容矩阵 `docs/api/CONTRACT-MATRIX.md` 九维度（版本/MSRV/许可/稳定性/签名基线/feature/平台/错误语义/兼容策略）各自指向唯一权威来源，其中平台矩阵 `PLATFORM-MATRIX.md` + `platform-matrix.json` 由 `platform.rs` 扫 `cfg` 谓词生成、新增分支即红。**边界**：语义级「同签名不同行为」靠契约测试兜，不靠签名比对；运行面仍只有 Linux x86_64 | 公开 API 清单、SemVer 规则、破坏性变更 ADR、兼容矩阵 |
| P1 | Git dependency / release 供给链 | **已完成远程 Git fetch 验证**：CI job「远程 Git 消费者（钉定 revision）」在干净 runner 上 success（2026-12-12，run `48925655171`），消费的是钉定 commit 的第二仓库，不是本地 path 也不是缓存；本地另有 path consumer smoke 覆盖同一组公开 API | 使用固定 revision 的第二仓库消费测试；不要求立即发布 crates.io |
| P1 | 全部编译期资产依赖盘点 | 已完成静态扫描；交付打包策略仍待版本发布阶段验收 | 39 条生产引用全部解析，27 个 Workspace 外部资源有清单与 CI 检查 |
| P2 | 超大源文件职责拆分 | 部分完成；四处拆分已验收，三处主文件仍然偏大 | 按职责拆模块，保持公开 API 与行为测试不变 |
| P2 | 依赖风险台账 | 已完成；8 条 warning 均有依赖链和处理决策 | 每条 warning 有直接依赖链、风险级别、替代方案和复查日期 |
| P2 | 完整生产就绪审计 | 未完成 | PostgreSQL、备份恢复、权限、可观测性、灾备和部署矩阵单独验收 |

## 四、重要边界

1. 当前外部消费者 smoke 覆盖六个 Workspace crate 与三个独立 package 的选定公开 API 和依赖解析，不代表这些 crate 的所有行为都已通过外部集成测试。
2. `publish = false` 仍保留；没有发布到 crates.io，也没有承诺 SemVer 稳定。
3. 不把 Python、React、数据库迁移和运行时资产强行塞进 Rust crate；它们需要有独立的组件交付与版本契约。编译期资源扫描已完成，但独立 crate 打包时仍须携带审计列出的 Workspace 外部资源。
4. 不对 `plugin-runtime/src/ingest.rs`、`agent-engine/src/agent_loop.rs` 等大文件做机械拆分。先完成职责映射、边界测试和最小迁移，再拆分。
5. RIP 平台已有文档中的 NOT PRODUCTION READY 声明继续有效；本轮工程门禁通过不改变该结论。

## 五、复核入口

- [RIP Core 外部消费者接入烟测](RIP-CORE-EXTERNAL-CONSUMER-PROOF.md)
- [RIP Core 消费者接入指南](RIP-CORE-CONSUMER-QUICKSTART.md)
- [独立检索融合包](RIP-CORE-RETRIEVAL-FUSION.md)
- [独立工具执行状态机](RIP-CORE-TOOL-STATE-MACHINE.md)
- [Context Manifest Store Port](RIP-CORE-CONTEXT-MANIFEST-STORE-PORT.md)
- [Retrieval L1 Adapter](RIP-CORE-RETRIEVAL-PORT.md)
- [Report IR Contract](RIP-CORE-REPORT-CONTRACT.md)
- [核心能力提取清单](RIP-CORE-EXTRACTION.md)
- [模块化拆分说明](RIP-MODULARIZATION.md)
- [独立编译证明（历史实验）](RIP-CORE-COMPILE-PROOF.md)
