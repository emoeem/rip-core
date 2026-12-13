# 03 · Onyx（onyx-dot-app/onyx，Python）

- 采集：2026-12-13，GitHub 目录列表 API + `raw.githubusercontent.com` 单文件取原文
- 语言/形态：Python（FastAPI）+ Next.js；92 个 connector 目录；容器化部署
- 结论先行：**不可整块复用**；可照搬三处契约形态：**connector 三态能力分离 + checkpoint 对象**、**索引过滤五类分层语义**、**capability 叶子模块**。其中第 1 条正好补上本仓 `ConnectorTransport`「有契约无实现」的缺口。

## 1. 能力路径

| 层 | 路径 | 观察 |
|---|---|---|
| 连接器 | `backend/onyx/connectors/`（92 个源目录） | 每个源一个目录，各自实现 connector 类 |
| 连接器契约 | `connectors/connector_runner.py` | 见 §2 |
| 能力声明 | `connectors/capabilities.py` | 见 §3 |
| 索引 | `backend/onyx/document_index/` | `interfaces.py` 抽象 + `FILTER_SEMANTICS.md` + Vespa/OpenSearch 双后端 |
| 索引流水线 | `onyx/indexing/` | `index_attempt` / `document_indexing` / `chunking` |
| 联邦连接器 | `onyx/federated_connectors/` | 外部系统直连（不落库） |
| 知识图 | `onyx/kg/` | 轻量实体抽取 |
| 模型 | `onyx/llm/` | 多 provider |
| MCP | `onyx/mcp_server/` | MCP server 侧 |
| 评估 | `onyx/evals/` | 检索/回答质量评测 |
| 配置治理 | `onyx/config_hash.py` / `config_diff.py` / `credential_families.py` | 配置哈希与凭据族 |
| 其它 | `skills/` / `tools/` / `sandbox_proxy/` / `microvm/` / `tracing/` | 沙箱与追踪 |

## 2. 可借鉴点 A：connector 三态能力分离 + checkpoint（**本卡最高价值项**）

`backend/onyx/connectors/connector_runner.py` 的类与类型（原文符号）：

- 基类：`BaseConnector`
- 增量：`CheckpointedConnector` / `CheckpointedConnectorWithPermSync`
- 全量：`LoadConnector`
- 轮询：`PollConnector`
- 数据对象：`CheckpointOutput` / `ConnectorCheckpoint` / `ConnectorFailure`
- 工具：`batched_doc_ids(checkpoint_connector_generator, batch_size)`
- 类型别名：`TimeRange = tuple[datetime, datetime]`

**关键设计**：三种能力（全量 load / 增量 poll / 权限同步 perm-sync）**分开声明为不同基类**，而不是一个基类里塞三个可选方法。调用方按类型判断能力，不需要 `hasattr` 探测。`ConnectorFailure` 把「单文档失败」与「整批失败」分开表达，`CheckpointOutput` 同时带「产出的文档」与「下一个 checkpoint」，使**失败可续跑且不重复**。

**本仓现状（`crates/registry-plane/src/connector/mod.rs`）**：

- `pub const CONTRACT_REL_PATH: &str = "schemas/connector-hub/connector-contract-v1.json"`
- `pub const PROTOCOL_VERSION: &str = "1"`
- `pub const TRANSPORT_KINDS: [&str; 5] = ["local_dir", "git", "archive", "mcp_server", "http_api"]`
- `pub const AUTH_KINDS: [&str; 5] = ["none", "bearer", "api_key", "oauth2", "mcp_token"]`
- `pub enum Operation { Fetch, Verify, List, Health }`
- `:276 pub trait ConnectorTransport`
- 头注释：「F3 只交付『注册面 + 契约』，实际拉取在 F5 的 connector 执行器里（方案 §9 备选 D 的否决理由）。本模块给出 trait 与一个 NoopTransport」

→ **有契约、无实现、无能力分层、无 checkpoint**。这正是 a3 需要挂靠的位置。

**落地形态（不改 `ConnectorTransport` 签名）**：

1. 在 `connector/mod.rs` 旁新增 `capability` 子模块，定义三值枚举（对齐 Onyx）：
   `enum ConnectorCapability { Indexing, DocPermissionSync, ExternalGroupSync }`（`#[non_exhaustive]`）。
2. 新增**独立** trait（不动既有 trait）：
   ```rust
   pub trait CheckpointedTransport: ConnectorTransport {
       fn capability(&self) -> &'static [ConnectorCapability];
       fn poll(&self, cursor: Option<&Checkpoint>) -> Result<CheckpointOutput, ConnectorError>;
   }
   ```
3. `CheckpointOutput { docs: Vec<FetchedDoc>, next: Checkpoint, failures: Vec<DocFailure> }`，`DocFailure` 带 `doc_id + reason + retryable`（与 `crates/tool-engine/src/adapter/mod.rs:62` 的 `retryable: bool` 同词形，不新造概念）。
4. `batched_doc_ids` 的对位：`fn batched<T>(it: impl Iterator<Item = T>, n: usize) -> impl Iterator<Item = Vec<T>>`，不引第三方。

## 3. 可借鉴点 B：capability 叶子模块（避免双向依赖）

`backend/onyx/connectors/capabilities.py` 原文：

```python
class CredentialCapability(str, Enum):
    INDEXING = "indexing"
    DOC_PERMISSION_SYNC = "doc_permission_sync"
    EXTERNAL_GROUP_SYNC = "external_group_sync"
```

docstring：「A leaf module: both the capability-check framework and the source-operations layer tag things with capabilities, and neither may import the other for it.」

**手法**：两个互相不能 import 的层，都需要「能力标签」这一概念 → 把它抽成**只有枚举、零依赖**的叶子模块，两边都只依赖叶子。

**本仓对位**：`crates/plugin-registry/src/source/mod.rs:107-142` 按 `source_type` 分派 `&dyn Source`，未知值报 `source_type_unknown`；`crates/registry-plane/src/connector/mod.rs` 注释自称「transport 五值（复用 plugin `source_type` 词表，避免第二套派发器）」。这两处共用词表，正是「叶子模块」该出现的地方——但当前是**字符串常量复制**，没有单一来源。建议把 `TRANSPORT_KINDS` 与 plugin 的 `source_type` 词表收敛到一个零依赖叶子 crate（如 `crates/knowledge-contracts` 的子模块或新建 `crates/capability-vocab`），两边都只依赖它。

## 4. 可借鉴点 C：索引过滤五类分层语义

`backend/onyx/document_index/FILTER_SEMANTICS.md` 五类：

| 类 | 语义 |
|---|---|
| Visibility | **恒应用**（不可被调用方关掉） |
| Tenant | AND |
| ACL | OR-within-AND-with-rest（组内 OR，与其余条件 AND） |
| Narrowing | source_type + tags + 时间窗 |
| Knowledge scope | document_set + attached_document_ids + hierarchy_node_ids + persona_id_filter + project_id_filter |

原文：「All categories are AND'd together. Within the knowledge scope category, individual filters are OR'd.」；时间窗是**闭区间** `[start, end]`；`persona search_start_date` 折进 `updated_at_range.start`。

`document_index/interfaces.py` 的 `class DocumentIndex`（abc）+ `DocumentInsertionRecord` / `DocumentSectionRequest` / `IndexingMetadata` / `MetadataUpdateRequest`，import `DocumentAccess` / `IndexFilters` / `InferenceChunk` / `DEFAULT_MAX_CHUNK_SIZE` / `DocMetadataAwareIndexChunk` / `Embedding` → **索引后端抽象与过滤对象分离**，后端实现不解析过滤语义。

**本仓现状**：`crates/registry-plane/src/authz.rs` 有 `default_for(caller_id)` / `new` / `permission_rank` / `permission_rank_of(level)` / `can_invoke(entry, caller)` / `can_invoke_with_rollout(entry, caller)` —— **单一 rank 比较**，没有租户、没有文档级 ACL、没有「恒应用」层。

**为什么只能借鉴不能改**：`can_invoke` 属 L2 已定契约（`01-matrix.md` §3 的红线「不改 42 个 pub trait」）。所以本卡登记为 **F5 风险项**：检索面若要支持文档级权限，需在 `can_invoke` 之外新增过滤对象，不能塞进 rank 比较。

## 5. 明确不借鉴

| 项 | 理由 |
|---|---|
| 92 个 connector 的具体实现 | 每源一套 HTTP 方言，与本仓 connector 定位（注册面）不同层 |
| Vespa / OpenSearch 双后端 | 本仓是 PG(pgvector) + SQLite(FTS5)，换后端等于重做 `unified-search` |
| `microvm/` / `sandbox_proxy/` | 本仓隔离走 Podman（`tool-engine/src/adapter/podman_host.rs`），已有更贴合的边界 |
| Next.js 前端 | 非本卡范围 |
| `config_hash.py` / `credential_families.py` | 属凭据治理，F3 不展开 |

## 6. 版本与许可

- 仓库：`onyx-dot-app/onyx`，MIT（主仓）+ 部分企业目录另授权。
- 未锁定 commit（同 §02 的 GitHub API 限制）；引用只对 2026-12-13 默认分支成立。
- 注意：本仓若借鉴其代码形态，需确认目标文件是否落在企业授权目录内；本卡结论均为**形态借鉴**（不复制代码），故不受此限。
