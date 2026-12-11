# ADR-004：workspace（租户）隔离边界——哪些表按租户隔离，哪些是全局目录

- 状态：已采纳（2026-12-11）
- 决策者：项目 owner（E10 R3 收口）
- 取代：无（此前只有散落在各 crate 的实现，没有成文的边界说明；矩阵 R3 行把它记成「三处关键组件零隔离」）

## 背景

E10 R3 的原始判据是「多租户安全（workspace 隔离贯穿各层）」，矩阵里记的缺口是三条 `grep -rn workspace_id crates/<crate>/src` 结果为 0：

- `crates/context-broker/src` = 0，且 `migrations/008_context_broker.sql:44` 的 `context_manifest` 没有 workspace 列；
- `crates/search-engine/src` = 0；
- `crates/plugin-runtime/src` = 0。

前两条已经被 038 迁移与 broker 的作用域下推补掉（见下「已隔离面」）。剩下的 search-engine / plugin-runtime 到底该「补隔离」还是「本来就不该隔离」，需要一个书面决议，否则每次审计都会重新开一次这条发现。

关键事实：这两个 crate 读的是**平台目录**，不是租户数据。

| 表 | 定义处 | 有 `workspace_id` 吗 |
| --- | --- | --- |
| `resource` / `tool` / `skill` | `migrations/001_init.sql` | 无 |
| `plugin` | `migrations/009_plugin.sql` | 无 |
| `knowledge_source_entry` | `migrations/011_knowledge_sources.sql` | 无 |
| `search_index_doc` | 索引运行时建（`crates/search-engine/src/index.rs`） | 无 |
| `context_manifest` / `context_manifest_item` / `context_ref_log` | `migrations/008` + `038_context_workspace_scope.sql` | 有（`NOT NULL DEFAULT 'default'`，历史行回填） |
| intel 族（`i_*`）与 knowledge store v2 | `migrations/02x`、`03x` | 有 |

`grep -rn "workspace_id" migrations/*.sql | grep -iE "CREATE TABLE|ALTER TABLE"` 的唯一命中是 `038`（给 `context_manifest` / `context_manifest_item` / `context_ref_log` 三表补列）。`041_resource_scope.sql` 走的是另一条路：不碰 `resource` 目录本体，新建独立关系表 `resource_scope` 表达「哪个资源属于哪个 workspace」——它的注释已经把理由写在文件头（「直接给 search_index_doc 加 workspace_id 只会得到恒为 'default' 的假标签」），与本 ADR 第 2 条一致。也就是说：**目录类表在 schema 层就没有租户维度**，不是漏了，是从没打算有；租户维度落在关系表与租户数据面上。

## 决策

### 1. 两类面，两套规则

| 面 | 归属 | 规则 |
| --- | --- | --- |
| 租户数据面：上下文装配、情报库、知识入库/检索、记忆、任务与工具执行记录 | 单个 workspace | 读写都必须带 `workspace_id`；跨 workspace 读必须 fail-closed（返回错误或空，不得静默扩大范围） |
| 平台目录面：`tool` / `skill` / `plugin` / `resource` / `knowledge_source_entry` / `search_index_doc` | 全平台共享 | **不**按 workspace 切分。租户看得到「平台有哪些工具/插件/资源」是特性，不是泄漏；真正的隔离发生在**执行**（`tool-engine` 的权限级别与 workspace 校验）与**结果回填**（写回时带 workspace） |

### 2. search-engine 不引入 workspace 列

`search-engine` 只索引上面那张「平台目录面」的表（`index.rs` 的 SELECT 全部来自 `resource` / `resource_source` / `github_metadata` / `skill` / `tool` / `plugin` / `knowledge_source_entry`），因此：

- 不给 `search_index_doc` 加 `workspace_id`；
- 不在 `SearchQuery` 上加租户过滤参数（加了也没有列可过滤，只会变成安慰剂开关）；
- 租户视角的过滤由**调用方**完成：`unified-search` 把目录命中与租户对象（intel/knowledge）命中合并时，租户对象那一路已经带作用域（`crates/unified-search/src` 有 3 处 `workspace_id`）。

### 3. plugin-runtime 同样不加

`plugin-runtime` 消费的是插件清单与能力声明（`capability/tool_register.rs` 里的 `fs_perm` 枚举是**文件权限**语义的 `task_workspace_ro`，不是租户字段）。插件的可用性由 `plugin-orchestrator`（2 处 workspace 命中）在启用时按 workspace 决定，运行时只管执行。

### 4. 什么情况下这个决议要翻案

出现下面任一条，就必须新开 ADR 并给目录表加 `workspace_id` + 索引 + 迁移：

1. 支持「租户自建工具 / 自建插件」（`tool`、`plugin` 行由租户创建）；
2. 支持租户级资源库（同一 `resource_id` 对不同租户可见性不同）；
3. 检索结果需要按租户做**索引层**过滤（例如目录条目本身含敏感元数据）。

在翻案之前，任何「search-engine 没有 workspace ⇒ 隔离缺口」的审计结论都应与本 ADR 对齐，不得直接记成缺陷。

## 已隔离面（现状证据，2026-12-11 复核）

`grep -rn workspace_id crates/*/src | wc -l` 按 crate 分布（前 8）：

| crate | 命中数 | 说明 |
| --- | --- | --- |
| `intel-db` | 165 | 情报库全表带 workspace |
| `knowledge-orchestrator` | 97 | 入库/检索带作用域 |
| `context-broker` | 65 | 038 之后装配、重读、fold 全带 `workspace_id`，读取路径 fail-closed（`src/manifest.rs:272`、`:316`） |
| `verification-engine` | 36 | 校验任务按 workspace |
| `database` | 28 | 迁移与连接面 |
| `mcp-server` | 22 | 外部调用作用域 |
| `agent-engine` | 18 | 运行记录与上下文回链 |
| `tool-engine` | 16 | 执行面 workspace 校验 |

负向用例（跨 workspace 必须失败）本地可跑的部分：

| 测试 | 位置 |
| --- | --- |
| `cross_workspace_manifest_read_is_rejected` / `cross_workspace_expand_is_rejected` | `crates/context-broker/tests/workspace_isolation.rs:72`、`:91` |
| `cross_workspace_cannot_read_or_restore` | `crates/context-broker/tests/fold_ledger.rs:180` |
| `cross_workspace.is_err()`（SQLite） | `crates/intel-db/tests/phase7_maintenance.rs:243-258` |
| 记忆面作用域 | `crates/memory-plane/tests/memory_plane.rs` |

矩阵 R3 行原先写「三处负向用例全在 PG 上（本机跑不了，无法复核）」，这条已经不成立：上面四条是 SQLite / 内存库，`cargo test --offline --workspace` 就会跑。

## 后果

- 正面：审计不再反复把「目录表没有 workspace」记成缺陷；实现者不会为了「看起来隔离」在索引层加一个没有数据支撑的过滤参数（那类参数会在真正需要过滤时给出错误的安全感）。
- 负面：`tool` / `plugin` 表的可见性对全租户一致。若未来有「某些工具只在某租户可见」的需求，必须先做第 4 条的迁移，届时 `search_index_doc` 也要重建索引。
- 中立：`resource_scope`（041）与 `resource` 目录是两回事——前者是「某 workspace 对某资源的授权范围」，后者是资源本体。维护时不要把两者混成一个字段。
