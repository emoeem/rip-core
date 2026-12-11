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
