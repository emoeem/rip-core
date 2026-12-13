# 01 · 对标矩阵（20 维度 × 4 项目 + 分界结论）

- 卡片 `t-3ee1eaf6` · 基线 `main @ 2518b001` · 采集日期 2026-12-13
- 词表：`已有` / `借鉴` / `依赖:F3-DEP-NN` / `拒绝:F3-DEP-NN` / `拒绝(不适用)`，见 `00-index.md` §3
- 机器检查：`python3 docs/architecture-3.0/f3-benchmark/verify/f3_matrix_check.py`

## 1. 主矩阵

> 「rip-core 现状」列全部带 `file:line`，取证命令见 `08-evidence-log.md`。
> 「分界结论」列是**唯一裁决**：`借鉴` = 只抄形态不引代码；`依赖` = 允许进 `Cargo.toml`（须过 F4）。

| # | 能力维度 | rip-core 现状 | Cognee | Onyx | Dify | RAGFlow | 分界结论 |
|---|---|---|---|---|---|---|---|
| 1 | 文档解析（PDF/Office/OCR） | 六通道外包给容器工具：`crates/document-router/src/channel.rs` 的 `TOOL_PDF_TEXT`/`TOOL_OFFICE_TO_PDF`/`TOOL_IMAGE_OCR`；Office 走 LibreOffice 转 PDF 再解析 | Python 侧不解析，交给 `unstructured`/`langchain` loader；`cognify` 只吃已抽好的文本 | `connectors/*` 92 个源各自产 `Document`；解析在 `onyx/connectors/file/`，PDF 依赖外部库 | `api/core/rag/extractor/` 按扩展名分派 `extractor.py`；Office/PDF 均有独立抽取器 | 已重构为 Go：`internal/deepdoc/`（native + parser 按 image/office/pdf 分目录） | `借鉴`（Dify 的「按扩展名分派 + 每格式独立抽取器」形态）；原生 xlsx 结构化读取可 `依赖:F3-DEP-02`（calamine），但**不改** `document-router` 六通道契约 |
| 2 | 分块与 chunk 元数据 | **缺失**。`crates/` 无 `chunk_size`/`chunk_overlap`/`text_splitter`；`workers/python/parsing_worker.py:206/217/265` 只有 `parse_*_tokens` 与 `:271 build_sections` | `modules/chunking/` 13 文件：`Chunker.py`/`TextChunker.py`/`text_chunker_with_overlap.py`/`chunker_registry.py`/`chunk_id.py`/`chunk_policy.py`/`incremental_chunking.py` | `onyx/indexing/` + `DEFAULT_MAX_CHUNK_SIZE`；chunk 带 `DocMetadataAwareIndexChunk` | `api/core/rag/splitter/`：`EnhanceRecursiveCharacterTextSplitter`（按字符计）、另有按 token 计的路径（依赖 `ModelInstance`） | Go 侧重构，分块并入 `internal/parser/`（main 分支路径已变，仅作方向记录） | `借鉴` Cognee 三条硬约束（注册式分块器 + `chunker_id` 戳记 + 拼接可逆断言）；切分算法本身 `依赖:F3-DEP-01`（text-splitter，MIT） |
| 3 | 嵌入与向量存储 | PG 侧 `pgvector`：`crates/intel-db/src/candidate_semantic.rs:14-15`、`embed_worker.rs:16`；SQLite 侧**无向量**（无 `sqlite-vec`/`vec0`） | 向量存 LanceDB/Postgres/pgvector 多后端可切 | 向量在 Vespa/OpenSearch（`document_index/` 双后端） | `api/core/rag/embedding/` 多 provider + `index_processor` | `internal/engine/` 八后端：elasticsearch/opensearch/infinity/oceanbase/seekdb/serenedb/opengauss/vastbase | `已有`（PG+pgvector 已满足）；`sqlite-vec` 仅 alpha 版（v0.1.10-alpha.4）→ `拒绝:F3-DEP-05`；`usearch` 无需求驱动 → `拒绝:F3-DEP-06` |
| 4 | 混合检索与融合 | `crates/retrieval-fusion/src/lib.rs:14 DEFAULT_RRF_K=60.0`、`:17 DEFAULT_MMR_LAMBDA=0.7`；跨库归并 `crates/unified-search/src:276 rrf_merge(`、`:281 k=60.0`、`:472` PG+SQLite 双通道 | `modules/retrieval/` 50+ 检索器：`bm25_retriever`/`chunks_retriever`/`summaries_retriever`/`jaccard_retrival`/`hybrid/`/`temporal_hybrid/`；`register_retriever.py` 注册式 | `document_index/` + `FILTER_SEMANTICS.md` 五类过滤；`QueryType` 区分语义/关键词 | `api/core/rag/retrieval/` + `rerank/`，pipeline 串接 | `internal/engine/engine.go` `Search(ctx, *types.SearchRequest)` 统一入口，后端差异靠参数显式化 | `已有`（RRF+MMR 已实现）；Cognee 的**检索器注册表**形态 `借鉴`（用于未来新增检索通道而不改 `rrf_merge` 签名） |
| 5 | 重排序（rerank） | `crates/knowledge-orchestrator/src/search.rs:487 TOOL_RERANK="rip.rerank.text"`、`:490 RERANK_TEXT_CAP_BYTES=8*1024`；注释「R2 6.2 流程位置：RRF 之后」 | 无独立 rerank 层，靠检索器排序 | `context/search/` 内有 rerank 模型接入 | `api/core/rag/rerank/` 多 provider | `internal/engine/` 由后端负责 | `已有`（容器化 pairwise 推理已接）；本地 ONNX 化可 `依赖:F3-DEP-04`（fastembed），但**与现容器链重复** → 列为**延后**，本轮不引入 |
| 6 | 图/实体关系建模 | `crates/intel-db/src/knowledge_graph.rs` 12 个 `pub fn` 全是关系写入/复核（`add_entity_relation`/`decide_relation`/`link_relation_evidence`/`export_approved_stix_objects`）；`crates/knowledge-contracts/src/knowledge_graph.rs:25 trait KnowledgeGraph` | `modules/graph/` + `modules/ontology/`，图存外部图库 | `onyx/kg/` 轻量实体抽取 | 无（Dify 走 RAG 不建图） | 无图面 | `已有`（关系写入+复核+STIX 导出齐全）；`oxigraph` 会引入第二套图存储 → `拒绝:F3-DEP-08` |
| 7 | 图算法（遍历/环检测/拓扑序） | **缺失**。无 `petgraph`；无 `topological`/`dijkstra`/`bfs`/`pagerank`/`connected_components`；环检测靠递归 CTE + 深度帽 64：`crates/workflow-engine/src/collab.rs:411` "dependency chain from {dep} exceeds depth cap 64 (cycle suspected)" | `modules/pipelines/` 有 DAG 分片执行，算法靠自写 | 无 | 工作流图有环检测（`api/core/workflow/`） | 无 | `依赖:F3-DEP-03`（petgraph，MIT OR Apache-2.0）。**澄清**：petgraph 是算法库，不是图数据库，与 `10-reuse-candidate-matrix.md` 的「Graph database → Do not add」不冲突 |
| 8 | 任务队列与调度 | **无通用队列**（apalis 等零命中）；`crates/verification-engine/src/scheduler.rs` 只有预算调度（`pending_items`/`runtime_budget_ok`/`budget_exhausted_result`） | `modules/pipelines/`：`execution/`（`sharded_executor`/`shard_store`/`worker`/`process_backend`）+ `queues/` + `run_ownership.py` 文件锁所有权 | `background/` celery 类任务 | `api/schedule/` + celery | `internal/syncer` + `internal/engine/nats` | `借鉴`（Cognee 的「所有权锁 + 年龄可恢复」模型）；队列库本身 `拒绝(不适用)`——Rust 侧需先有确定需求再选型 |
| 9 | 重试与退避 | 只有透传：`crates/tool-engine/src/adapter/mod.rs:62/132/157/162` 的 `retryable: bool`；退避只有 `crates/wsw-runtime/src/fuzz/backoff.rs:150 exponential_growth_then_cap()` 一处自研 | 无通用退避库 | 无 | 无 | 无 | `依赖:F3-DEP-07`（backon，Apache-2.0，dl 137M）——把 `wsw-runtime` 的 fuzz 专用退避升级为可复用层，**不动** `retryable` 语义 |
| 10 | 跨进程互斥锁 | **缺失**。无 `fd-lock`/`fs4`/`fs2`；只有进程内 `crates/tool-engine/src/adapter/podman_host.rs:174/179/231/253 try_locked`（slot 计数） | `run_ownership.py`：`from filelock import FileLock, Timeout` + `lock.acquire(timeout=0)` + `_lock_path` 注释「Only UUIDs from our run records can select a lock, never arbitrary paths.」 | 无 | 无 | 无 | `借鉴` Cognee 的「UUID 白名单 + timeout=0 非阻塞 + 年龄判可恢复」三件套；实现用 `依赖:F3-DEP-09`（fd-lock v4.0.4，MIT OR Apache-2.0，dl 79.8M）。`fs2` 自 2018 未更新 → `拒绝:F3-DEP-10` |
| 11 | Schema 校验 | `crates/registry-plane/Cargo.toml:21-22` jsonschema 0.56；`crates/tool-registry/src/jsonschema_lite.rs` 已是 `pub use database::jsonschema_lite::{...}` 下沉门面 | 无集中校验 | 无 | 无 | 无 | `已有`（含下沉门面）；不再新增候选 |
| 12 | 工具/能力注册与派发 | 九类注册项：`crates/registry-plane/src/model.rs` KINDS + `mcp-server/src/catalog.rs:38 TOOL_LIFECYCLE[5]`、`:47 TOOL_GOVERNANCE[4]`；`plugin-registry/src/source/mod.rs:107-142` 按 `source_type` 分派 `&dyn Source`（未知值 `source_type_unknown`） | 无统一注册面 | `connectors/` 92 源 + `capabilities.py` 三值枚举 | `api/core/plugin/` 插件模型 | `internal/engine/` 后端注册 | `已有`（本仓注册面比四者都完整）；`借鉴` Onyx `capabilities.py` 的**叶子模块**手法（`CredentialCapability(str, Enum)` 独立成文件以避免 capability 框架与 source-operations 双向依赖） |
| 13 | Connector 增量拉取契约 | `crates/registry-plane/src/connector/mod.rs:276 pub trait ConnectorTransport` + `TRANSPORT_KINDS[5]`/`AUTH_KINDS[5]`/`enum Operation{Fetch,Verify,List,Health}`；头注释「F3 只交付注册面+契约，实际拉取在 F5」 | 无 connector 概念 | `connectors/connector_runner.py`：`BaseConnector`/`CheckpointedConnector`/`CheckpointedConnectorWithPermSync`/`LoadConnector`/`PollConnector` + `CheckpointOutput`/`ConnectorCheckpoint`/`ConnectorFailure` + `batched_doc_ids(...)` | `api/core/rag/datasource/` 数据源抽象 | `internal/syncer` | `借鉴` Onyx 的「三态能力分离」（load 全量 / poll 增量 / perm-sync 权限同步各自独立声明）+ checkpoint 对象。**不改** `ConnectorTransport` 现有签名，只在其后追加能力声明 |
| 14 | 权限与 ACL 过滤 | `crates/registry-plane/src/authz.rs`：`permission_rank`/`permission_rank_of`/`can_invoke`/`can_invoke_with_rollout` —— 单一 rank 比较，**无 ACL/租户/文档级** | 无 | `document_index/FILTER_SEMANTICS.md` 五类：Visibility(恒应用)/Tenant(AND)/ACL(OR-within-AND-with-rest)/Narrowing(source_type+tags+时间窗)/Knowledge scope；原文「All categories are AND'd together. Within the knowledge scope category, individual filters are OR'd.」 | `api/core/rbac/` | `internal/permission` | `借鉴` 五类过滤语义 + 时间窗闭区间口径；**不改** `can_invoke` 签名（属 L2 已定契约），登记为 F5 风险项 |
| 15 | 分层依赖治理 | `crates/` 40 个 crate；已有 `scripts/arch_dep_check.py`/`arch_three_way_check.py`/`kernel_type_leak_scan.py` | 无 | 无 | `api/.importlinter`：import-linter 契约 `[importlinter:contract:domain-boundary]`「Domain code depends on no application, persistence, framework, configuration, queue, transport, or legacy kernel code」+ `external-agents-application` 契约 | Go 包边界靠编译期 | `借鉴` Dify 把分层规则写成**可执行 linter 契约**（本仓是脚本，可对标其契约化表达）；不引 Python 工具 |
| 16 | 外部契约漂移锁定 | `schemas/connector-hub/connector-contract-v1.json` + `PROTOCOL_VERSION="1"`（人工版本号，无哈希） | 无 | 无 | `api/knowledge-fs-contract.lock.json`：`schemaVersion=6` + `sourceProvenanceSha256`/`openapiSha256`/`capabilityPolicySha256`/`capabilityV2AuthManifestSha256`/`productOperationManifestSha256` 等 10 个哈希字段 | 无 | `借鉴` Dify 的**契约锁文件**形态（把外部契约哈希钉进仓库，漂移即红）；可覆盖 `connector-contract-v1.json` 当前的纯版本号风险 |
| 17 | 观测与追踪 | `crates/observability/`；`crates/audit-engine/` | 无 | `onyx/tracing/` | `api/core/telemetry/` | `internal/observability` | `已有` |
| 18 | 评估（evaluation） | `crates/quality-engine/`、`crates/knowledge-contracts/src/evaluation.rs:24 trait Evaluation` | `modules/truth_subspace/`（`align.py`/`build.py`/`centroids.py`）把结论投射到「真值子空间」再比对 | `onyx/evals/` | `api/core/evaluation/` | 无 | `借鉴` Cognee `truth_subspace` 的「先投射再比对」思路（对 `Evaluation` 契约的实现侧，不动 trait） |
| 19 | MCP 协议面 | `crates/mcp-server/`（rmcp v3.13.0）；`catalog.rs:172 open`/`:213 list_registry`/`:227 list_registry_with_schema`/`:286 tool_schema` | 无 | `onyx/mcp_server/` | `api/core/mcp/` | `internal/mcp` | `已有`（rmcp 已引入）；无新候选 |
| 20 | 工作流编排与恢复 | `crates/workflow-engine/`（`exec/mod.rs:111 ToolRunDriver`、`exec/node_agent.rs:100 AgentNodeDriver`）；环检测 `collab.rs:393-417` | `modules/pipelines/` 分片执行 + `recovery.py`/`rollback.py` | 无 | `api/core/workflow/nodes/`（agent/datasource/human_input/knowledge_index/knowledge_retrieval/trigger_*） | 无 | `已有`（driver 抽象已备）；`借鉴` Cognee `recovery.py`/`rollback.py` 的恢复语义分层 |

## 2. 单元格统计（a1 的自证）

一张矩阵里每行的「分界结论」格可能同时出现多个裁决 token（例：第 1 行主裁决 `借鉴`，另注 `依赖:F3-DEP-02`）。因此本表把**两个不同口径分列**，不混用：

- **首 token 行数**：该行「分界结论」格里**第一个**出现的裁决 token 属于该类的行数。这一列按行计数，五类相加必须等于矩阵行数（20）。
- **token 出现次数**：该 token 在全部 20 行里出现的总次数，含出现在非首位（附注）的。这一列按出现次数计，**不等于**行数，不可相加求行数。

| 分界结论 | 首 token 行数 | 首 token 行号 | token 出现次数 | 非首位出现于 |
|---|---:|---|---:|---|
| `已有` | 9 | 3、4、5、6、11、12、17、19、20 | 9 | — |
| `借鉴` | 9 | 1、2、8、10、13、14、15、16、18 | 12 | 4、12、20 |
| `依赖:F3-DEP-NN` | 2 | 7(→03)、9(→07) | 6 | 1(→02)、2(→01)、5(→04)、10(→09) |
| `拒绝:F3-DEP-NN` | 0 | —（无任何行以此为首裁决） | 4 | 3(→05、06)、6(→08)、10(→10) |
| `拒绝(不适用)` | 0 | —（同上） | 1 | 8（队列库） |
| **合计** | **20** | 20 行全部有值，`待研究` 计数 = 0 | — | token 次数合计 32（含重复引用，非行数） |

> 读法：第 5 行（重排序）主裁决是 `已有`，附注 `依赖:F3-DEP-04`（fastembed）但同句写明「与现容器链重复 → 列为**延后**，本轮不引入」，所以它计入 `依赖` 的 token 次数、不计入首 token 行数，也不在 F3 的 6 条引入清单里（06 §2 只列 6 条实引入）。
> `拒绝` 两类首 token 行数为 0 是**正常**的：20 个维度里没有任何一维的**主裁决**是拒绝，拒绝都发生在「已有能力之外另提一个候选」的附注位置。这是本表按首 token 归类后的真实形态，不是漏填。

## 3. a3 的映射表（依赖 → F2 自研项）

`F2-<layer>-<slug>` 是本卡定义的**稳定键**。F2（`t-84e65879`）产出盘点表后按同一键对齐一次；若 F2 换了键名，以本表 `(crate, capability)` 二元组做对齐锚点，不依赖编号字面。

| F3-DEP | crate | F2 键 | 被替换/被新增的自研范围（crate + file） | 形态 |
|---|---|---|---|---|
| F3-DEP-01 | text-splitter | `F2-L1-chunking` | 新增：`workers/python/parsing_worker.py:271 build_sections` 之后的长度预算切分（当前无 Rust 侧分块） | 新增能力 |
| F3-DEP-02 | calamine | `F2-L1-parse` | 新增：`crates/document-router/src/sniff.rs` 判出 `OfficeSubtype::Xlsx` 后的原生结构化读取（现走 `TOOL_OFFICE_TO_PDF`） | 新增能力（旁路，不改六通道） |
| F3-DEP-03 | petgraph | `F2-L2-workflow` | 替换：`crates/workflow-engine/src/collab.rs:393-417` 的递归 CTE 环检测（深度帽 64 的兜底） | 同语义替换 |
| F3-DEP-04 | fastembed | `F2-L1-embedding` | 延后：`crates/knowledge-orchestrator/src/search.rs:487` 容器化 rerank 的本地 ONNX 备选 | 新增能力（本轮不引入） |
| F3-DEP-07 | backon | `F2-L0-retry` | 替换：`crates/wsw-runtime/src/fuzz/backoff.rs:150` 的 fuzz 专用退避 → 通用层 | 同语义替换 |
| F3-DEP-09 | fd-lock | `F2-L0-lock` | 新增：跨进程互斥（现只有 `podman_host.rs:174` 进程内 slot） | 新增能力 |
| F3-DEP-11 | lol_html | `F2-L1-parse` | 新增：HTML 清洗（`parsing_worker.py:206 parse_html_tokens` 的 Rust 侧对位） | 新增能力 |
| F3-DEP-12 | camino | `F2-L0-path` | 可选：UTF-8 路径类型（仅当 F2 判「路径处理有隐患」时） | 延后 |
| F3-DEP-13 | pulldown-cmark | `F2-L1-parse` | 不引入：`comrak=1.1.0` 已在用，属重复能力 | 拒绝 |
| F3-DEP-14 | comrak（升级 1.1.0→1.4.0） | `F2-L1-parse` | 可选：BSD-2-Clause 仍在白名单；升级需过 F4 活跃度与回归 | 延后 |
| F3-DEP-15 | scraper | `F2-L1-parse` | 拒绝：**ISC 许可证**不在 F4 白名单（Apache-2.0/MIT/BSD） | 拒绝 |
| F3-DEP-16 | tantivy | `F2-L1-retrieval` | 拒绝：与 `crates/search-engine`（SQLite FTS5）+ PG BM25 重复 | 拒绝 |
| F3-DEP-17 | stix（v0.3.0） | `F2-L1-stix` | 拒绝：2021 年后未更新，不满足「近 6 个月有提交」；本仓 `export_approved_stix_objects` 已自研 | 拒绝 |
| F3-DEP-18 | fs4 | `F2-L0-lock` | 拒绝：与 F3-DEP-09 同能力，二者取一，选 `fd-lock` | 拒绝 |

> 表内 14 行 + 矩阵行内直标的 4 条（05/06/08/10）= `06-ecosystem-candidates.md` 的完整候选集 **18 条**，编号 F3-DEP-01..18 连续、一一对应、无别名（由 `verify/f3_matrix_check.py` 校验）。
> 分布：`依赖` 6 条（01/02/03/07/09/11）、`延后` 3 条（04/12/14）、`拒绝` 9 条（05/06/08/10/13/15/16/17/18）。

## 4. 与 `10-reuse-candidate-matrix.md` 的逐行对账

| 10 号文档的 10 行 | 本矩阵对应行 | 本矩阵结论 | 是否修订 |
|---|---|---|---|
| Manifest validation → tool-registry + jsonschema-lite → Retain | 11 | `已有` | 否 |
| Tool execution → tool-engine + Podman/native → Retain | 12 | `已有` | 否 |
| Context assembly → context-broker → Retain | 4 | `已有` | 否 |
| Agent execution → agent-engine → Retain | 20 | `已有` | 否 |
| Workflow recovery → workflow-engine → Retain | 20 | `已有` | 否 |
| Research contracts → research-engine → Retain and realign | 17/18 | `已有` | 否 |
| Report and citations → report-engine → Retain | 17 | `已有` | 否 |
| STIX mapping → POC after model definition | 6 | `已有` + `拒绝:F3-DEP-17` | 否（stix crate 的拒绝强化了「不引外部 STIX 实现」） |
| **Graph database → Do not add before load proof** | 7 | `依赖:F3-DEP-03`（petgraph） | **澄清，非修订**：petgraph 无存储、无查询语言，不构成图数据库 |
| Mixed retrieval → Extend, do not replace | 4 | `已有` | 否 |

**0 条修订。** 唯一需要文字澄清的是 petgraph 与「不引图数据库」的关系，已在第 7 行与本节写明。
