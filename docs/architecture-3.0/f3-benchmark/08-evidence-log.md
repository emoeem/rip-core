# 08 · 取证日志（每条结论可复跑）

- 采集日期：2026-12-13 · 基线 `main @ 2518b001`
- 原则：**没有复跑命令的结论不写进矩阵**。本文按「命令 → 输出摘要 → 用在哪」组织。

## 1. 本仓现状取证（逐维度）

### 1.1 分块能力缺失

```bash
grep -rn "fn split_text\|chunk_size\|chunk_overlap\|text_splitter" crates/ --include=*.rs
```
→ 零命中。命中的 `split_version` / `split_epoch` / `split_kv` / `split_phrase` / `split_engagement` 都是无关工具函数。

```bash
grep -n "MAX_INPUT_BYTES\|def parse_html_tokens\|def parse_markdown_tokens\|def parse_text_tokens\|def build_sections" workers/python/parsing_worker.py
```
→ `MAX_INPUT_BYTES = 10 * 1024 * 1024`、`parse_html_tokens`(:206)、`parse_markdown_tokens`(:217)、`parse_text_tokens`(:265)、`build_sections`(:271)。
→ **结论**：只有 token/section 级切分，无长度预算、无 overlap、无 chunker 标识、无无损可逆断言。用在矩阵第 2 行。

### 1.2 向量只在 PG

```bash
grep -rn "sqlite-vec\|vec0" . --include=*.rs --include=*.toml --include=*.sql
```
→ 零命中。

```bash
grep -n "embedding\|pgvector::Vector" crates/intel-db/src/candidate_semantic.rs crates/intel-db/src/embed_worker.rs
```
→ `candidate_semantic.rs:14-15 pub embedding: &'a pgvector::Vector`、`embed_worker.rs:16 vectors: &[(String, pgvector::Vector)]`。
→ 用在矩阵第 3 行与 `F3-DEP-05/06` 的拒绝理由。

### 1.3 融合写死在双通道

```bash
grep -n "rrf_merge\|DEFAULT_RRF_K\|DEFAULT_MMR_LAMBDA" crates/retrieval-fusion/src/lib.rs crates/unified-search/src/*.rs
```
→ `retrieval-fusion/src/lib.rs:14 pub const DEFAULT_RRF_K: f32 = 60.0`、`:17 pub const DEFAULT_MMR_LAMBDA: f32 = 0.7`；`unified-search/src:276 fn rrf_merge(`、`:281 let k = 60.0_f32;`、`:472 let merged = rrf_merge(pg_hits, sqlite_hits, input.limit);`
→ 用在矩阵第 4 行与 `05-ragflow.md` §3 的对照。

### 1.4 rerank 走容器工具

```bash
grep -n "TOOL_RERANK\|RERANK_TEXT_CAP_BYTES" crates/knowledge-orchestrator/src/search.rs
```
→ `:487 pub const TOOL_RERANK: &str = "rip.rerank.text"`、`:490 pub const RERANK_TEXT_CAP_BYTES: usize = 8 * 1024;`，注释「R2 6.2 流程位置：RRF 之后」「与 embed_worker 同链同模式派发」。
→ 用在矩阵第 5 行与 `F3-DEP-04` 的「延后」理由。

### 1.5 图算法缺失

```bash
grep -rn "petgraph\|topological\|dijkstra\|pagerank\|connected_components" crates/ --include=*.rs --include=*.toml
```
→ 零命中。

```bash
grep -n "pub fn " crates/intel-db/src/knowledge_graph.rs
```
→ 12 个 `pub fn` 全为关系写入/复核：`add_skill_entity_reference_candidate` / `add_skill_tool_mapping_candidate` / `register_entity_ref` / `get_entity_source_assessment` / `entity_source_review_history` / `add_entity_relation` / `add_entity_relation_with_validity` / `link_relation_evidence` / `review_entity_source` / `decide_relation` / `project_stix_relationship_candidates` / `export_approved_stix_objects`。**无任何遍历/排序算法**。

```bash
grep -n "depth cap 64\|cycle suspected" crates/workflow-engine/src/collab.rs
```
→ `:411` "dependency chain from {dep} exceeds depth cap 64 (cycle suspected)"；环检测在 `:393-417`，递归 CTE 实现。
→ 用在矩阵第 6/7 行与 `F3-DEP-03`。

### 1.6 无跨进程锁

```bash
grep -rn "fd-lock\|fs4\|fs2\|filelock" crates/ Cargo.toml --include=*.rs --include=*.toml
```
→ 零命中。

```bash
grep -n "try_locked" crates/tool-engine/src/adapter/podman_host.rs
```
→ `:174` / `:179` / `:231` / `:253`，均为进程内 slot 计数。
→ 用在矩阵第 10 行与 `F3-DEP-09/10`。

### 1.7 Office 无原生解析

```bash
grep -rn "calamine\|umya" crates/ --include=*.rs --include=*.toml
```
→ 零命中。

```bash
grep -n "OfficeSubtype\|word/document.xml\|xl/workbook.xml\|ppt/presentation.xml" crates/document-router/src/sniff.rs
```
→ `:10` 按 zip marker 判型；`:27-28` 记录「sample.xlsx 首条目为 docProps/app.xml，首条目规则会把合法 xlsx 误判 zip_other」。
→ 用在矩阵第 1 行与 `F3-DEP-02`。

### 1.8 鉴权只有 rank

```bash
grep -n "fn default_for\|fn new\|fn permission_rank\|fn can_invoke" crates/registry-plane/src/authz.rs
```
→ `default_for(caller_id)` / `new` / `permission_rank` / `permission_rank_of(level)` / `can_invoke(entry, caller)` / `can_invoke_with_rollout(entry, caller)`。
→ 用在矩阵第 14 行与 `03-onyx.md` §4。

### 1.9 Connector 有契约无实现

```bash
grep -n "CONTRACT_REL_PATH\|PROTOCOL_VERSION\|TRANSPORT_KINDS\|AUTH_KINDS\|enum Operation\|pub trait ConnectorTransport" crates/registry-plane/src/connector/mod.rs
```
→ `CONTRACT_REL_PATH = "schemas/connector-hub/connector-contract-v1.json"`、`PROTOCOL_VERSION = "1"`、`TRANSPORT_KINDS: [&str;5] = ["local_dir","git","archive","mcp_server","http_api"]`、`AUTH_KINDS: [&str;5] = ["none","bearer","api_key","oauth2","mcp_token"]`、`enum Operation { Fetch, Verify, List, Health }`、`:276 pub trait ConnectorTransport`。
头注释原文：「F3 只交付『注册面 + 契约』，实际拉取在 F5 的 connector 执行器里（方案 §9 备选 D 的否决理由）。本模块给出 trait 与一个 NoopTransport」
→ 用在矩阵第 13 行与 `03-onyx.md` §2。

### 1.10 无通用队列 / 退避只有一处

```bash
grep -rn "apalis\|celery\|sidekiq\|retry" crates/ --include=*.toml
```
→ 无队列库。`retry` 仅 `crates/tool-engine/src/adapter/mod.rs:62/132/157/162` 的 `retryable: bool` 透传。

```bash
grep -rn "backoff\|exponential" crates/wsw-runtime/src/fuzz/backoff.rs
```
→ `:150 fn exponential_growth_then_cap()`；测试 `tests/fuzz_job.rs:394 backoff_honors_retry_after_between_sends`、`:435 backoff_disabled_by_default_keeps_fast_path`。
→ 用在矩阵第 8/9 行与 `F3-DEP-07`。

## 2. 四项目取证

### 2.1 方法

```bash
# 目录列表
curl -sS -H "Accept: application/vnd.github+json" \
  "https://api.github.com/repos/<org>/<repo>/contents/<path>"
# 单文件原文（GitHub API 403 后改用）
curl -sS "https://raw.githubusercontent.com/<org>/<repo>/main/<path>"
```

**踩到的坑**：GitHub API 对未认证请求限速，实测返回 403（出口 IP 31.59.135.32）。改用 `raw.githubusercontent.com` 逐文件取原文——**能取到文件内容，但拿不到 commit sha**。因此本卡对四项目的引用一律标注「只对 2026-12-13 默认分支成立」，不冒充版本契约。

### 2.2 逐项落点

| 项目 | 关键文件（实际取到原文） | 用在 |
|---|---|---|
| Cognee | `modules/chunking/chunker_registry.py`、`modules/pipelines/run_ownership.py`、`modules/retrieval/register_retriever.py`、`modules/search/search_type_policy.py` | `02-cognee.md` §2/§3/§4/§5 |
| Onyx | `backend/onyx/connectors/connector_runner.py`、`backend/onyx/connectors/capabilities.py`、`backend/onyx/document_index/interfaces.py`、`backend/onyx/document_index/FILTER_SEMANTICS.md` | `03-onyx.md` §2/§3/§4 |
| Dify | `api/.importlinter`、`api/knowledge-fs-contract.lock.json`、`api/core/rag/splitter/fixed_text_splitter.py` | `04-dify.md` §2/§3/§4 |
| RAGFlow | `internal/engine/engine.go` | `05-ragflow.md` §3 |

**404 记录（重要）**：`internal/deepdoc/parser/pdf_parser.go`、`internal/parser/chunk.go` 均 404 → RAGFlow 的解析/分块两层**不作证据**，只作方向记录。这是「目录名 ≠ 实现」的取证纪律。

### 2.3 RAGFlow 语言判定

目录结构为 `internal/` + `cmd/`、文件后缀 `.go`、`engine.go` 内含 `type EngineType string` 与 `interface` 声明 → **已重构为 Go**。需求原文的风险条目 4 把它列为「Python/容器化架构」，**实测不成立**，需在报告里更正。

## 3. 已引入 crate 现状（workspace 全表）

`Cargo.toml` 的 `[workspace.dependencies]` 名称序列：

```
url rusqlite serde serde_json toml serde_yaml_ng chrono rmcp async-openai tokio
postgres r2d2 r2d2_postgres refinery pgvector http http-body http-body-util
httparse bytes sha2 base64 comrak pdf-writer subsetter skrifa crc32fast domain
knowledge-contracts database audit-engine resource-engine search-engine intel-db
knowledge-orchestrator unified-search quality-engine tool-registry tool-engine
document-router runtime-gateway context-broker plugin-registry plugin-runtime
agent-engine
```

按能力对位（矩阵第 11/19 行的依据）：

| 能力 | 已引入 | 位置 |
|---|---|---|
| JSON Schema 校验 | jsonschema 0.56 | `crates/registry-plane/Cargo.toml:21-22`；`crates/tool-registry/src/jsonschema_lite.rs` 为 `pub use database::jsonschema_lite::{apply_defaults, check_schema_document, validate_instance};` 门面 |
| Markdown 解析 | comrak =1.1.0 | workspace |
| PDF 写入 | pdf-writer 0.15.0 | workspace |
| 向量 | pgvector 0.4 | workspace |
| SQLite | rusqlite 0.41.1（bundled+backup+cache+fallible_uint） | workspace |
| Tokenizer | tokenizers 0.21.4 | **仅** `crates/context-broker/Cargo.toml:37`，features `["fancy-regex"]`，**workspace 未钉版** |
| MCP | rmcp v3.13.0 | workspace + `crates/mcp-server` |

## 4. 42 个 `pub trait` 清单（B2 的锚点）

```
agent-engine/src/agent_loop.rs:133                 Planner
agent-engine/src/broker_link.rs:19                 IntentConfirmer
agent-engine/src/llm_planner.rs:39                 ChatProvider: Send + Sync
context-broker/src/manifest.rs:106                 ContextManifestStore
context-broker/src/source.rs:61                    ContextSource
intel-db/src/object_store.rs:22                    ObjectStore
knowledge-contracts/src/context.rs:24              Context
knowledge-contracts/src/entity_relation.rs:29      EntityRelation
knowledge-contracts/src/evaluation.rs:24           Evaluation
knowledge-contracts/src/evidence.rs:25             Evidence
knowledge-contracts/src/ingestion.rs:27            Ingestion
knowledge-contracts/src/ingestion_v2.rs:311        IngestionEngineV2
knowledge-contracts/src/knowledge_graph.rs:25      KnowledgeGraph
knowledge-contracts/src/knowledge_store.rs:23      KnowledgeStore
knowledge-contracts/src/knowledge_store_v2.rs:275  KnowledgeStoreV2
knowledge-contracts/src/memory.rs:30               Memory
knowledge-contracts/src/retrieval.rs:24            Retrieval
knowledge-contracts/src/retrieval_v2.rs:109        RetrievalV2
knowledge-contracts/src/version.rs:24              Version
knowledge-orchestrator/src/parser.rs:167           DocumentParser
knowledge-orchestrator/src/parser.rs:173           OCRProvider
memory-plane/src/model.rs:248                      MemorySource
plugin-registry/src/source/mod.rs:80               Source
plugin-runtime/src/ingest.rs:277                   KnowledgeSourceStore
plugin-runtime/src/ingest/parser_port.rs:14        KnowledgeSourceParser
plugin-runtime/src/ingest/parser_port.rs:177       KnowledgeSourceCollector
registry-plane/src/connector/mod.rs:276            ConnectorTransport
research-engine/src/capabilities/mod.rs:24         CapabilityExec
resource-engine/src/repository.rs:11               ResourceRepository
retrieval-fusion/src/lib.rs:20                     FusionHit: Clone
runner-contracts/src/lib.rs:161                    RunControl
runner-contracts/src/lib.rs:342                    RunnerV2
runtime-gateway/src/heartbeat.rs:36                HeartbeatProbe
tool-engine/src/capability.rs:836                  CapabilityProvider
tool-engine/src/document_fetch.rs:200              Transport
tool-engine/src/runner.rs:34                       RunDriver
verification-engine/src/matcher.rs:59              KnowledgeChannel
verification-engine/src/provider.rs:87             VerificationProvider
workflow-engine/src/exec/mod.rs:112                ToolRunDriver
workflow-engine/src/exec/node_agent.rs:100         AgentNodeDriver
wsw-message/src/artifact.rs:88                     BodyArtifactRegistrar
wsw-runtime/src/listener.rs:131                    DnsResolver
```

（42 行，`knowledge-contracts` 13 个 + 其余 29 个；`crates/api-inventory/tests/api_break_detect.rs` 里的同形字面量是断言字符串，不计入。）**本卡结论不修改其中任何一个的签名。**

## 5. 红线原文

```bash
grep -n "reqwest" crates/wsw-runtime/Cargo.toml crates/wsw-message/Cargo.toml
```
→ `crates/wsw-runtime/Cargo.toml:116` 注释「reqwest 双检词形：Cargo.toml 直接依赖 reqwest = 0 硬门」；`crates/wsw-message/Cargo.toml:15`「不含 reqwest 等高层客户端（红线 6；发送面 WSW-3 用 hyper client 随现有栈）」。
→ 用在 `07-boundary-rules.md` B3。

## 6. 机器检查

```bash
python3 docs/architecture-3.0/f3-benchmark/verify/f3_matrix_check.py
```
校验项见脚本头部 docstring（C1–C14）；期望输出 `OK: 20 dimensions, 18 deps, 0 pending`，无 `FAIL:` 段，且 `PASS` 行数为 **17**（C1×2 + C2 + C3×2 + C4×2 + C5..C14 各 1）。

> **顺带修正**：本节原写「14 行全 PASS」，实测为 **13**（C1–C10 共 13 处 `ok()` 调用；C3、C4 各拆成两条，故不是 10）。该计数在加 C11–C14 之前就已经写错，属独立于 C11–C14 的笔误。

C11–C14 是 2026-12-13 补入的自洽性检查，专门堵 C1–C10 的结构盲区：C1–C10 只验行数/列数/词表/编号连续/拒绝有理由/数字断言这些**结构**属性，对「统计表算错」「同一口径在两个文件里写不一样」「标题里的中文数字写错」完全不敏感。实证：把三处缺陷（§2 `借鉴` 少计第 2 行、06 白名单含 ISC 而拒因称 ISC 不在白名单、06 §2 标题「五条」实为 6 行）全部还原后，C1–C10 仍然 13 项全 PASS / EXIT=0，C11–C14 才把它们逐条抓出来。

### 6.1 判别力负控脚本（`verify/f3_negctl.py`）

C11–C14 的判别力不靠一次性手工注入，而是固化成一个可复跑脚本：

```bash
python3 docs/architecture-3.0/f3-benchmark/verify/f3_negctl.py
# → OK: 8 处变异全部被独立抓到，复原后全绿   /  EXIT=0
```

| 变异 | 注入 | 必须变红的断言 |
|---|---|---|
| M1 | `01-matrix.md` §2 `借鉴` 首 token 行数 9→8（删第 2 行） | C11 |
| M2 | `06-ecosystem-candidates.md` 白名单加回 ISC | C12（跨文件不一致 + 自相矛盾） |
| M3 | `06-ecosystem-candidates.md` §2 标题「六条」→「五条」 | C13 |
| M4 | `01-matrix.md` 合计 20→21 | C11（合计闭合项） |
| M5 | `06-ecosystem-candidates.md` F3-DEP-07 `依赖`→`延后` | C14 |
| M6 | `01-matrix.md` `拒绝` token 出现次数 4→3 | C11（次数列） |
| M7 | `01-matrix.md` `拒绝` 非首位行漏第 10 行 | C11（附注集合） |
| M8 | `01-matrix.md` 伪造 `拒绝` 首 token 行数为 1 | C11（首 token 行数） |

实现要点：脚本把整个 `f3-benchmark/` 复制到临时目录再变异，**不碰工作树**（`git status` 全程干净）；副本里用符号链接把 `crates/` 与 `10-reuse-candidate-matrix.md` 指回真实仓库，因此 C9/C10 的实测对账仍然生效。每条变异后自动还原并复跑，最后必须回到 17 PASS / `EXIT=0`。

> 踩坑记录一：初版 `run()` 跑的是 `HERE/f3_matrix_check.py`（仓库里那份）而不是副本里那份，结果 5 处变异全部「未被抓到」——负控脚本自身必须钉在被变异的那棵树上，否则测的是另一个对象。
> 踩坑记录二：C11 初版只查 `已有`/`借鉴`/`依赖` 三类，`拒绝` 两类完全没进断言，于是统计表里「`拒绝` 写 4 行却只列 3 个行号」这类矛盾抓不出来。M6–M8 就是补上这两类之后加的负控。

### 6.2 C11 重写：统计表原本混用了两种口径

初版 C11 只对账「首 token 行数」这一列，漏掉了两件事：

1. **`拒绝` 两类根本没查**。初版 `actual` 字典只装了 `已有`/`借鉴`/`依赖`，`拒绝:F3-DEP-NN` 与 `拒绝(不适用)` 仅做了「所列行确实含该 token」的单向验证，没有对账计数与行号集合。实测：旧表写「`拒绝:F3-DEP-NN` | 4 | 3(→05/06)、6(→08)、10(→10)」——计数 4 是 **token 出现次数**（05、06、08、10 四个 token），行号列却只有 **3 行**（3、6、10）。两列语义不同却排在同一张表里，靠人眼几乎看不出来。
2. **旧表的「行数」列对 `拒绝` 两类其实是 token 次数**。旧表五行相加 = 9+9+2+4+1 = **25 ≠ 合计 20**，这正是「混用口径」的算术痕迹。开发轮只把 `借鉴` 与 `依赖` 两行改对，`拒绝` 两行仍是次数口径，于是表仍然不自洽。

重写后的 C11 把口径拆成**两列**，并在表头写明：

| 列 | 语义 | 约束 |
|---|---|---|
| 首 token 行数 | 该行「分界结论」格第一个裁决 token 属于该类的行数 | 五类相加 == 矩阵行数 20 |
| token 出现次数 | 该 token 在 20 行里出现的总次数（含非首位附注） | 独立对账，不参与行数求和 |

`01-matrix.md` §2 相应改为五列（分界结论 / 首 token 行数 / 首 token 行号 / token 出现次数 / 非首位出现于），实测分布：

- `已有` 9 行（3、4、5、6、11、12、17、19、20），token 9 次，无非首位出现
- `借鉴` 9 行（1、2、8、10、13、14、15、16、18），token 12 次，非首位出现于 4、12、20
- `依赖:F3-DEP-NN` 2 行（7→03、9→07），token 6 次，非首位出现于 1(→02)、2(→01)、5(→04)、10(→09)
- `拒绝:F3-DEP-NN` **0 行**（无任何维度以拒绝为主裁决），token 4 次，非首位出现于 3(→05、06)、6(→08)、10(→10)
- `拒绝(不适用)` **0 行**，token 1 次，非首位出现于 8

五类首 token 行数相加 = 9+9+2+0+0 = **20** = 矩阵行数 = 合计，闭合。旧表漏记的第 5 行 `依赖:F3-DEP-04`（fastembed）在「非首位出现于」里补回；06 §2 只列 6 条实引入，故第 5 行不计入 F3 引入清单，两处口径不冲突。

## 7. 未做 / 做不了的

| 项 | 原因 |
|---|---|
| 四项目的 commit sha | GitHub API 403（未认证限速） |
| `cargo tree` 级别的传递闭包验证 | 六条依赖尚未引入，无法 `cargo tree`；属 F4 范围 |
| vendored 离线构建复验 | 同上，引入后由 F4 执行 |
| RAGFlow 解析/分块实现细节 | 目标路径 404 |
| Cognee `modules/graph/` 具体后端 | 未展开（本卡判 `拒绝`，不需细节） |

## 8. 口径修正轮（开发棒 2026-12-13）

方案轮交付后自查发现两处**数字断言与实测不符**，本棒逐条改正并新增机器检查项固化：

| # | 位置 | 原口径 | 实测 | 处理 |
|---|---|---|---|---|
| 1 | 本文 §4 标题与尾注、`00-index.md` §4-2、`07-boundary-rules.md` B2/§3-3、`03-onyx.md` §4 | 原写 29 个 `pub trait`，`knowledge-contracts` 15 + 其余 14 | **42** 个，`knowledge-contracts` **13** + 其余 **29** | 清单补齐 12 条，全文档数字改 42 |
| 2 | `00-index.md` §2、`01-matrix.md` §4 表头 | 原写 10 号文档「11 行结论表」「11 行中的 10 行」 | 10 号文档结论表 **10** 行（C8 也只抽到 10 条） | 全部改 10，并把「9 行词一致 + Graph database 1 行澄清」写实 |

漏登的 12 条（分布在 8 个 crate）。已排除「没写 `///` 注释所以漏了」这个猜测：脚本逐条上溯，**42 条声明全部带 `///`**，有无注释不是判别因素；可核实的差异只是它们都不属于 `knowledge-contracts` 主契约族，属后加的能力型 trait：

```
retrieval-fusion/src/lib.rs:20                FusionHit: Clone
runner-contracts/src/lib.rs:342               RunnerV2
runtime-gateway/src/heartbeat.rs:36           HeartbeatProbe
tool-engine/src/capability.rs:836             CapabilityProvider
tool-engine/src/document_fetch.rs:200         Transport
tool-engine/src/runner.rs:34                  RunDriver
verification-engine/src/matcher.rs:59         KnowledgeChannel
verification-engine/src/provider.rs:87        VerificationProvider
workflow-engine/src/exec/mod.rs:112           ToolRunDriver
workflow-engine/src/exec/node_agent.rs:100    AgentNodeDriver
wsw-message/src/artifact.rs:88                BodyArtifactRegistrar
wsw-runtime/src/listener.rs:131               DnsResolver
```

`runner-contracts/src/lib.rs` 原清单只写 `RunControl` 且未标行号，实际该文件有 **两条**：`:161 RunControl`、`:342 RunnerV2`。

**「有 dyn 派发才算契约」不是判据**：12 条里有 3 条 dyn 用量为 0（`FusionHit` / `VerificationProvider` / `BodyArtifactRegistrar`），但 `ToolRunDriver` 有 14 处、`CapabilityProvider` 8 处、`KnowledgeChannel` 6 处。B2 的边界是「签名一律不动」，与是否被 dyn 引用无关，故一律计入。

**这个数字为什么容易数错**：`crates/api-inventory/tests/api_break_detect.rs:24` 的 `FROZEN` 常量里内嵌了一段 `pub trait RunControl` 字面量（该行以 `runner-contracts` 开头，`pub trait` 在行中间），于是**未锚定**的 `grep -rn "pub trait " --include=*.rs crates/` 得到 **43**；用行首锚定的正则 `^[[:space:]]*pub trait[[:space:]]+[A-Za-z_]` 得 **42**。C9 用的是锚定正则，本身就不会命中该字面量；它对 `tests/` 的跳过是防御性冗余，不是 42 这个数字正确性的来源（实测：锚定正则下 `tests/` 命中数为 0，去掉跳过仍是 42）。再叠上「`runner-contracts/src/lib.rs` 一个文件里有两条、原清单只记一条且没标行号」这一处，最终落成 29。C9 现在按三元组比对，这三种错法（多算字面量、漏登、行号缺失）都会被直接点名。

**检查器新增两项**（防止同类漂移再发生）：

- **C9**：解析本文 §4 代码块，与 `crates/**/*.rs` 真实声明做**三元组**（相对路径、trait 名、行号）逐条对账，条数/漏登/多登/行号偏移全部判失败；扫描时跳过 `tests/` 目录以免把断言字面量当声明。
- **C10**：扫所有 `0N-*.md`，凡出现「N 个 `pub trait`」「N 行结论表」的数字，必须等于 C9 的实测条数与 10 号文档实测行数。

**判别力验证**（负控，均恢复原状后复跑绿）：

| 变异 | 期望 | 实测（`EXIT` / 命中行） |
|---|---|---|
| A. 规范正文数字：`00-index.md` 的 10 行改回 11 行 + `03-onyx.md` 的 42 个改回 29 个 | C10 两条都失败 | `EXIT=1`，`C10 00-index.md 写「11 行结论表」，实测 10 行`、`C10 03-onyx.md 写「29 个 pub trait」，实测 42` |
| B. 清单漏登：删掉 `runner-contracts/src/lib.rs:342 RunnerV2` 一行 | C9 失败 | `EXIT=1`，`C9 清单条数 41 与真实声明 42 不一致` + `漏登 1 条 [('runner-contracts/src/lib.rs','RunnerV2',342)]` |
| C. `07-boundary-rules.md` B2 行 42 个改回 29 个 | C10 失败 | `EXIT=1`，`C10 07-boundary-rules.md 写「29 个 pub trait」，实测 42` |
| 三次变异后均 `cp` 还原 | 全绿 | `EXIT=0`，13 行 PASS |

C10 的跳过范围是刻意收窄的：只跳过**标题含「修正」的章节**与含「原写」字样的行（那是引用旧值的修正记录与负控记录），规范正文里的数字一律照查——否则修正记录本身会把检查项变成永远绿。第一版只硬编码跳过本文 §8，加完 `00-index.md` §5 后立刻假红，遂改为按标题识别。
