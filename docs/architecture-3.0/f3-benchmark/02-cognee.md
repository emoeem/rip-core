# 02 · Cognee（topoteretes/cognee，Python）

- 采集：2026-12-13，GitHub 目录列表 API + `raw.githubusercontent.com` 单文件取原文
- 语言/形态：Python 3.10+，pip 包 + 容器化部署；无 Rust 组件
- 结论先行：**不可整块复用**（Python 运行时 + 外部图库 + LLM 编排深度绑定）；可照搬的是**三处契约形态**：分块器注册表、run 所有权锁、真值子空间评估。

## 1. 能力路径

| 层 | 路径 | 观察 |
|---|---|---|
| 入口 | `cognee/api/` | 对外 API 是 Python 函数式（`cognee.add` / `cognee.cognify` / `cognee.search`） |
| 摄取 | `modules/ingestion/` | 按文件类型分派 loader，产出 `Document` |
| 认知化 | `modules/cognify/` | `chunking_tasks.py` / `memory_pipelines.py` / `memory_status.py` / `routing.py` / **`recovery.py`** / **`rollback.py`** / `estimator.py` |
| 分块 | `modules/chunking/`（13 文件） | 见 §2 |
| 检索 | `modules/retrieval/`（50+ 文件） | 见 §3 |
| 搜索策略 | `modules/search/search_type_policy.py` + `dataset_routing/` + `methods/` | 见 §4 |
| 流水线 | `modules/pipelines/` | `execution/`（`data_item_executor` / `run_pipeline_shard` / `sharded_executor` / `shard_store` / `task_resolvers` / `worker` / `process_backend` / `messages`）、`layers/`（`validate_pipeline_tasks.py` / `setup_and_check_environment.py` / `resolve_authorized_user_dataset.py` / `pipeline_execution_mode.py`）、`tasks/task.py`、`queues/`、`operations/`、`models/`、`run_ownership.py`、`provenance_config.py` |
| 图 | `modules/graph/` + `modules/ontology/` | 图存外部图库（Kuzu/Neo4j 等），本仓不用 |
| 评估 | `modules/truth_subspace/` | `align.py` / `build.py` / `centroids.py` / `constants.py` / `models.py` |
| 其它 | `modules/provenance` / `conflicts` / `session_distillation` / `presort` / `memify` | 会话蒸馏与冲突检测 |

## 2. 可借鉴点 A：分块器注册表 + chunker_id 戳记 + 无损可逆断言

`modules/chunking/chunker_registry.py` 原文要点（逐条摘录，未改写）：

- 「Chunkers a deployment adds by name, so `DEFAULT_CHUNKER` can select one.」
- 「Only registered names resolve: a name is never treated as an import path.」→ **禁止字符串当 import path**，杜绝配置即代码执行。
- 「a chunker has to: declare its own `chunker_id`. cognee stamps it on every chunk the chunker yields without one (`stamp_chunk`); a chunk yielded with another id fails the run.」
- 「`update()` compares it with the id on the stored chunks, and rebuilds a document another chunker cut;」
- 「**cut without overlap or loss: its chunk texts, joined in order, are the document's text. A document whose chunks do not join back to its text is rebuilt in full**」→ 无损可逆性是可断言的**不变量**，不是文档约定。

配套文件：`chunk_policy.py`（策略）、`chunk_id.py`（id 生成）、`incremental_chunking.py`（增量重切）、`external_metadata.py`（外部元数据透传）、`models/`。

**为什么这条最值钱**：本仓 `workers/python/parsing_worker.py:271 build_sections` 只做 token/section 级切分，没有长度预算、没有 overlap、没有 chunker 标识、没有可逆断言。换分块算法时无法判断「旧 chunk 还能不能对齐原文」，也无法安全重建。

**落到本仓的形态**（不改任何已定 trait）：

1. 新增 `ChunkerId` 类型（newtype over `&str`，白名单校验，禁止路径字符）。
2. 新增 `trait Chunker`（独立于 `DocumentParser`，`DocumentParser` 签名不动）：`fn chunker_id(&self) -> ChunkerId; fn chunk(&self, text: &str, policy: &ChunkPolicy) -> Vec<Chunk>;`
3. 注册表：`register(name, ctor)` + 只按名字解析。
4. 断言：`assert_lossless(&chunks, original_text)` —— 按序拼接必须逐字节等于原文；不等则整篇重建。

## 3. 可借鉴点 B：run 所有权锁（跨进程恢复的前提）

`modules/pipelines/run_ownership.py` 原文：

- 「OS-backed ownership for safe recovery on a shared system directory. Age makes a run eligible for recovery; acquiring its existing ownership lock proves the writer has released it or died. Missing markers (including legacy rows and workers with a different filesystem) are deliberately unverifiable.」
- 实现：`from filelock import FileLock, Timeout`；`lock.acquire(timeout=0)`（非阻塞，拿不到就判「别人还活着」）。
- `def _lock_path(token: str) -> Path:` 注释「Only UUIDs from our run records can select a lock, never arbitrary paths.」→ 锁路径只由记录里的 UUID 派生，杜绝路径注入。
- `path.mkdir(parents=True, exist_ok=True)` 先建目录再抢锁。

**三件套**：① 年龄判「可恢复」；② `timeout=0` 抢锁证明写者已退出；③ 锁名只接受 UUID 白名单。缺任一条，恢复都会变成双写。

本仓现状：`crates/tool-engine/src/adapter/podman_host.rs:174/179/231/253 try_locked` 只是进程内 slot 计数，跨进程无效 → 见 `01-matrix.md` 第 10 行与 `06-ecosystem-candidates.md` 的 `F3-DEP-09`。

## 4. 可借鉴点 C：检索器注册表（极简版）

`modules/retrieval/register_retriever.py` 全文只有一行核心逻辑：

```python
def use_retriever(search_type: SearchType, retriever: type[BaseRetriever]):
    registered_community_retrievers[search_type] = retriever
```

配 `registered_community_retrievers.py` 做内置清单。价值不在代码（6 行），在于**「新增检索通道 = 注册一个类型，不改融合函数」**这条边界。本仓 `crates/unified-search/src:276 rrf_merge(` 目前是固定参数，未来加通道要改签名；可先只留注册位，不动实现。

## 5. 可借鉴点 D：危险查询默认关闭

`modules/search/search_type_policy.py` 原文：「Raw Cypher (CYPHER, NATURAL_LANGUAGE) is opt-in through `ALLOW_CYPHER_QUERY=true`.」→ **能力默认关，显式开关才开**。本仓对位：`crates/registry-plane/src/authz.rs` 的 `can_invoke_with_rollout` 已有 rollout 分级，可把「原生查询类工具」纳入默认关集合。

## 6. 可借鉴点 E：真值子空间评估

`modules/truth_subspace/`：`build.py` 建子空间、`centroids.py` 算中心、`align.py` 对齐、`models.py` 定义结构。做法是**把候选结论先投射到「已知为真的子空间」再比对**，而不是直接文本相似度。

本仓对位：`crates/knowledge-contracts/src/evaluation.rs:24 trait Evaluation` 的实现侧可选用该思路；trait 不动。判为 `借鉴`，不排期。

## 7. 明确不借鉴

| 项 | 理由 |
|---|---|
| Python 运行时 / pip 依赖链 | 与本仓 Rust Core 范式冲突，且引入第二套进程模型 |
| 外部图库（Kuzu/Neo4j） | `10-reuse-candidate-matrix.md` 已定「Graph database → Do not add before load proof」 |
| `memory_pipelines.py` 的 LLM 编排 | 本仓 `agent-engine` + `workflow-engine` 已是编排层，重复 |
| `sharded_executor` / `process_backend` | 本仓无分片执行需求；`verification-engine/src/scheduler.rs` 的预算调度已覆盖当前场景 |
| `recovery.py` / `rollback.py` 的实现 | 恢复语义可借鉴（见第 3 节），实现依赖其 pipeline 状态机，不可移植 |

## 8. 版本与许可

- 仓库：`topoteretes/cognee`，Python，Apache-2.0。
- 本次未锁定 commit（GitHub API 403 rate limit，改用 raw 单文件取，取到即当前默认分支 HEAD）。**因此本文所有引用只对「2026-12-13 的默认分支」成立**，属方向性证据，不作为版本契约。
