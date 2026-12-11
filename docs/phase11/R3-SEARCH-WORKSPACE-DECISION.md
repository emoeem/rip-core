# R3 剩余面决议提案：search-engine / plugin-runtime 的 workspace 下推

状态：**提案（待人复核）**。本轮只做到「把问题量清楚 + 给出可选项」，没有改
`search-engine` / `plugin-runtime` 的代码 —— 原因见 §2，不是排期问题。

## 1. 事实（本机实测，不是推测）

| 事实 | 证据 |
|---|---|
| 检索索引里没有 workspace 维度 | `crates/search-engine/src/index.rs:44-79` 的 `search_index_doc` 建表语句：36 列，无 `workspace_id` |
| 索引的输入端也没有 workspace | `crates/search-engine/src/index.rs:251` 的 `INSERT INTO search_index_doc(...)` 只从 `resource` 表及其派生列取数；`migrations/001_init.sql:105` 的 `resource` 表本身没有 `workspace_id` 列 |
| 所以「给索引加一列」等于给派生表加一个**没有真值来源**的列 | 若用 `DEFAULT 'default'`，所有历史与未来行都是 `'default'`，按它过滤只会把「隔离」降级成一个永远为真的标签 |
| plugin-runtime 侧同样零命中 | `grep -rn workspace_id crates/plugin-runtime/src` → 0 行；插件可见性当前由 registry 的 governance + 插件可见双闸表达 |

## 2. 为什么这一轮不做

隔离的价值在于**约束**：查不到就是查不到，而不是「查得到但被过滤掉了」。

- 当前 `resource` 是**全局单一知识目录**（同一份 CVE/PoC/仓库条目被所有任务共享）。
  给它加 workspace 会立刻引出一个产品问题：同一条 `gh:owner/repo` 在两个 workspace
  里是同一实体还是两条实体？
- 检索索引是**可重建派生物**（`index.rs` 顶部注释与 `search_index_meta` 的重建约定）。
  派生表的列必须有上游真值，否则重建两次会得到两个不同答案——那比没有隔离更糟。

## 3. 三个可选项

### 选项 A：全局目录 + 检索期过滤（推荐）
- `resource` 保持全局；新增 `resource_scope(workspace_id, resource_id, visibility)` 关系表
  （`visibility ∈ {shared, private}`）。
- 索引里加 `workspace_id` 作为**冗余加速列**，重建时由 `resource_scope` LEFT JOIN 展开
  （`shared` 行在每张 workspace 各一份索引行，`private` 只在其所属 workspace）。
- 查询面：`WHERE workspace_id = ?`；`shared` 条目对所有 workspace 可见。
- 代价：索引体积随 (shared 条目 × workspace 数) 增长；需重写索引重建器。
- 收益：不改 `resource` 主键语义，同一实体仍是同一实体。

### 选项 B：resource 表加 workspace，实体按 workspace 分裂
- 每条知识归属唯一 workspace，跨 workspace 不共享。
- 代价：`resource_id` 唯一性从全局变 (workspace, resource_id)，`UNIQUE(resource_id)`
  与所有引用它的外键、`rtis` 导入路径、`knowledge-contracts` 的幂等键全部要改。
- 收益：语义最干净；代价是数据模型级改动 + 迁移不可逆。

### 选项 C：不隔离（明确列为不支持）
- 在 `docs/phase10/SUPPORT-AND-UNSUPPORTED.md` 里声明「检索层不做 workspace 隔离，
  多租户隔离只到上下文装配（context-broker）为止」。
- 代价：多租户能力实际是半套；但**诚实**，且不引入假隔离。

## 4. 建议

选 **A**，分两步：

1. 只做 `resource_scope` + 关系表与写入面（不改索引、不改查询），先把「谁拥有哪条知识」
   这个事实落库；
2. 等 `resource_scope` 有真实数据后，再改索引重建器展开冗余列并加查询过滤。

理由：第 1 步是**不可逆性最低**的一步，且它单独就有价值（归属可视化、孤儿扫描）；
第 2 步一旦做了，索引重建器就是唯一真相，回滚成本高，必须有真实数据支撑再动。

## 5. 复核要点（给评审人）

- 是否同意「隔离必须落在有真值的列上，派生表不许自己编 workspace」这条原则；
- 若选 A：`shared` 条目的可见性由谁治理（谁能把条目设成 shared）；
- 若选 B：能否接受 `resource` 主键语义变更带来的迁移不可逆；
- 若选 C：是否需要同步修改矩阵 §2 的 R3 判定（从「部分」改为「按设计不支持」）。

---

## 决议（2026-12-11，产品/用户选择：**A**）

**A 已落地第一步**：`migrations/041_resource_scope.sql` + `crates/database/src/resource_scope.rs`。

- 表：`resource_scope(resource_id TEXT, workspace_id TEXT, granted_at, granted_by, PRIMARY KEY(resource_id, workspace_id))`，
  索引 `ix_resource_scope_workspace(workspace_id, resource_id)`。
- 语义 fail-closed：**没有行 = 不可见**；历史资源**不回填**（回填就是把全部存量塞进
  `default`，正是本方案要避免的假隔离）。
- Rust API：`grant / revoke / is_visible / workspaces_of / resources_in / visible_count /
  visible_filter_sql`。空标识（`""` 或全空白）一律 `DbError::Validation` 拒绝，避免
  「空字符串 = 全部」的反向默认。
- 单测 5 条（`cargo test -p database --lib resource_scope`）：fail-closed 默认、幂等授权
  不改写首个授权人、多 workspace 归属与分页、撤销、空标识拒绝、以及过滤片段在真实查询里
  只放行本 workspace 资源。
- 迁移链尾 40 → 41，`LATEST_MIGRATION_VERSION` 单点更新；四处硬编码链尾断言已同步
  （`migrations_agent_data_plane` / `migrations_context_broker` / `migrations_runtime_node` /
  `migrations_tool_contract`）。`cargo test -p database` 全绿。

**还没做的（A 的第二步，刻意留后）**：检索层消费。`crates/search-engine` 与
`crates/plugin-runtime` 目前仍没有 workspace 概念，`visible_filter_sql("d.resource_id")`
是给它们准备的接入点；索引侧真值来源（`resource` 表要不要有 workspace 维度、还是维持
「资源全局 + 授权表」）需要单独一条设计任务，不在本次决议范围内。

**为什么不是 B**：实测 `search_index_doc` 36 列无 workspace、数据源 `resource` 表亦无
workspace 列，B 只会产出恒为 `default` 的假标签——假隔离比无隔离更难被发现。
