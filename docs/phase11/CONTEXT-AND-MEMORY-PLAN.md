# 记忆层与上下文组合方案（参照 dsh-mnemon / billion-context）

- 状态：**方案（待实现）**
- 对象仓库：`/media/emo/code/pensting/rip-core`
- 参照项目：
  - `dsh-mnemon`（github.com/omdsh-dev/dsh-mnemon，MIT）——分层记忆 + Source/Strategy/Core 组合 + 每轮阅读回执
  - `billion-context`（github.com/ranxianglei/billion-context，MIT）——模型自决的增量分块折叠、可逆、prefix-cache 友好、折叠经济学
- 落点：`crates/context-broker`（上下文装配面，已有）+ **新 crate `crates/memory-plane`**（记忆层）+ `migrations/038`、`039`
- 关联 E10 缺口：本方案直接消掉 **R3（多租户隔离）**与 **B2 的「跨 workspace」半边**，并为 **D2/E1** 提供可度量指标

---

## 0. 结论先行：采纳 / 改造 / 不采纳

| 机制（来源） | 判定 | 在 RIP 的形态 |
|---|---|---|
| 三层记忆：常驻运行时记忆 / 可检索项目文档 / 按需记忆空间（mnemon） | **采纳** | `memory-plane` 的三种 `MemorySource`：`Runtime`（每轮注入、硬上限）、`Documents`（先检索后读）、`Spaces`（按需 recall） |
| Source 拥有数据 + Strategy 决定参与方式 + Core 校验成**每轮唯一不可变 View**（mnemon） | **采纳** | `Strategy` trait（layered / general / light-ceiling）+ `TurnView`（不可变、带 selection_hash）+ 现有 `Broker::assemble` 收敛为其实现 |
| 每轮**阅读回执**（读了哪些文档/记忆、写了什么、一键可查）（mnemon） | **采纳（改造）** | 复用既有 `context_manifest` / `context_manifest_item` / `context_ref_log` 三表，补 `event=read_memory/write_memory` 与 `workspace_id`；**不新建一套审计** |
| 写入前去重 / 蒸馏 / 回执（mnemon） | **采纳（简化）** | `MemorySpace::write` 内做 content_hash 幂等 + 同 subject 冲突保留双版本（不自动裁决），回执返回命中的 space + revision |
| 记忆 revision 历史与回滚（mnemon） | **采纳** | `memory_entry` + `memory_revision`（只追加） |
| 可替换 Provider（Mnemon Native / Mem0 / Honcho …8 家）（mnemon） | **改造** | 只保留一个 `MemoryProvider` trait + 本地 SQLite 实现；第三方 provider 不实现（无网络、无凭据、无验收手段） |
| Skills 自进化、市场安装、WebUI 全套（mnemon） | **不采纳** | RIP 不是 DSH 插件；技能演进属另一产品面 |
| 模型自决折叠：`compress` / `decompress` / `search_context` / `acp_status`（bili） | **采纳** | `context-broker::fold` 四方法同名同语义，落 `context_fold` 表；工具输出与证据正文是首批折叠对象 |
| 增量分块 + 可逆 + **前缀稳定**（折叠只追加摘要块，不动已有前缀）（bili） | **采纳** | 折叠记录 append-only；`TurnView` 的 selection_hash 只覆盖「未折叠」段，折叠不改变既有条目的 hash |
| 折叠保真清单（路径/行号/签名/错误原文/决策理由/约束/精确值/用户意图/未完成目标）（bili） | **采纳（作为 schema 约束）** | `FoldSummary` 必填字段：`facts[]`（结构化：kind=path/signature/error/value/decision/constraint/intent/open_objective，附 `file:line`） |
| 折叠经济学：breakeven、别折太小的块、命中率归因（bili） | **采纳** | `fold_status` 返回 `saved_tokens / repay_tokens / breakeven_turns / hit_rate`；小于 `min_fold_tokens` 的请求直接拒绝并说明 |
| HTTP 代理 / MITM / 20+ 客户端适配矩阵（bili） | **不采纳** | RIP 是进程内装配层，不代理模型流量 |

一句话：**记忆学 mnemon 的「分层 + 策略 + 每轮回执」，节省学 bili 的「可逆折叠 + 保真清单 + 经济学」，两者都落在 RIP 已有的 manifest/预算/Artifact 事实上，不另起一套。**

---

## 1. 两个项目的机制拆解（只取能验证的部分）

### 1.1 dsh-mnemon

可验证机制（来自 README 与插件清单）：

1. **三类记忆各有归属**：`runtime memory`（USER.md / MEMORY.md，每轮注入，紧凑）→ `project documents`（Markdown + 检索 + revision + 归档）→ `memory spaces`（Provider 支撑的长期证据，按需 recall）。
2. **组合三段式**：Source 拥有数据与操作 → Strategy 决定「谁常驻、谁可检索、谁按需、用什么工具与预算」→ Core 校验成**每轮唯一不可变 View**，由宿主钉在该轮。
3. **策略可换而不搬数据**：Layered（默认）/ General（一个预算内全给）/ Light（常驻硬上限）/ Scoped（有序 + 可写子集）。切换策略不动存储。
4. **回执可见**：每轮列出读到的文档与记忆、写入去向；写入前经任务 Agent 去重与蒸馏。
5. **数据本地默认**：本地文件 + Mnemon Native；关闭组件不删数据；换存储位置不搬数据。

对 RIP 的直接含义：RIP 已经有「回执」（`context_manifest*`）、「预算」（`BudgetPolicy`）、「按需展开」（`expand`）、「Artifact 引用」。缺的正是**分层记忆的第三类（长期证据空间）**、**策略可换**、**每轮不可变 View 的显式契约**。

### 1.2 billion-context

可验证机制：

1. **模型自决**何时折、折什么，四个工具（`compress` / `decompress` / `search_context` / `acp_status`）。
2. **增量分块**：按区间折，不是全局摘要；折完可 `decompress` 还原。
3. **前缀缓存友好**：折叠只把已消费区间换成摘要块，不重排前缀；健康会话前缀命中率 96–99%，压缩本身成本 ≤2%。
4. **保真优先**：路径带行号、签名、错误原文、决策理由、约束、精确值、用户意图、未完成目标——这些不许被摘要吞掉。
5. **经济学**：不是「越小越好」，折叠本身要付 re-pay 成本；有 breakeven 与命中率归因（`/acp-cache`）。

对 RIP 的直接含义：RIP 的工具输出已经是 Artifact 引用（不预装正文），但**长证据一旦进上下文就没有回收手段**；`expand` 只能进不能退。折叠账本正好补这一环。

---

## 2. RIP 现状对照

| 能力 | 现状 | 证据 |
|---|---|---|
| 装配入口 | `Broker::assemble / expand / manifest` | `crates/context-broker/src/assemble.rs:132/665/797` |
| 四级加载 + 预算 | `BudgetPolicy`、`est_tokens`、`budget_report` | `crates/context-broker/src/policy.rs`、`estimate.rs` |
| 回执/审计 | `context_manifest`、`context_manifest_item`、`context_ref_log` 三表只追加 | `crates/context-broker/src/manifest.rs:146/177/216` |
| 源端口 | `ContextSource { candidates, load }`，六实现 | `crates/context-broker/src/source.rs`、`sources/*` |
| 缓存失效 | `cache.rs`（491 行）+ `cache_invalidation` 10 例 | 实测绿 |
| **多租户** | `context_manifest` **无 workspace 列**；`grep -rn workspace_id crates/context-broker/src` = 0 | E10 R3 |
| **长期记忆** | 无（知识库是 kcard/知识层，不是「工作记忆 + 证据空间」） | `grep -rn "memory" crates/` 仅零散命中 |
| **折叠/回收** | 无（只有 `expand` 单向进） | 同上 |
| **策略可换** | 无（装配流程写死） | `assemble.rs` |

---

## 3. 目标架构

```
                 ┌──────────── memory-plane（新 crate）────────────┐
                 │  RuntimeMemory    DocumentsSource   MemorySpace │
                 │  (每轮常驻)        (先检索后读)      (按需 recall)  │
                 └───────────────┬─────────────────────────────────┘
                                 │ 实现 MemorySource trait（带 workspace 作用域）
┌────────────────────────────────▼─────────────────────────────────┐
│ context-broker                                                   │
│  Strategy{Layered|General|LightCeiling}  ──► 选择/预算/降级       │
│  Core: validate → TurnView（不可变、selection_hash、receipt）      │
│  fold: compress / decompress / search_context / fold_status       │
└────────────────────────────────┬─────────────────────────────────┘
                                 │ 只追加事件
                    context_manifest* + context_fold + memory_*
```

三条硬纪律：

1. **不新增第二套审计**：记忆读写与折叠都写既有 `context_ref_log` 的事件词表。
2. **不可变 View**：`TurnView` 一旦产生，同 `manifest_id` 的重复装配必须返回同一 `selection_hash`（已有 `assemble_stability` 用例），策略切换必须换 `manifest_id` 而不是改写旧 View。
3. **workspace 从 schema 到 trait 一路带下去**：任何缺少 `workspace_id` 的读取路径一律拒绝（fail-closed），不是「默认全局」。

---

## 4. 数据模型（迁移）

### 4.1 `migrations/038_context_workspace_scope.sql`

```sql
-- 上下文清单与条目按 workspace 作用域；历史行回填为 'default'。
ALTER TABLE context_manifest      ADD COLUMN workspace_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE context_manifest_item ADD COLUMN workspace_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE context_ref_log       ADD COLUMN workspace_id TEXT NOT NULL DEFAULT 'default';
CREATE INDEX idx_context_manifest_ws   ON context_manifest(workspace_id, task_id);
CREATE INDEX idx_manifest_item_ws      ON context_manifest_item(workspace_id, manifest_id);
```

> 回填 `default` 是**兼容**而非**安全**：新写入必须显式给 workspace；读取 `manifest(manifest_id)` 要求调用方给出 workspace 并匹配，否则 `WorkspaceMismatch`。这样跨租户读旧清单也会被拒。

### 4.2 `migrations/039_memory_plane.sql`

```sql
CREATE TABLE memory_space (
  space_id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, name TEXT NOT NULL,
  strategy TEXT NOT NULL,          -- layered/general/light
  created_at TEXT NOT NULL,
  UNIQUE(workspace_id, name)
);
CREATE TABLE memory_entry (
  entry_id TEXT PRIMARY KEY, space_id TEXT NOT NULL REFERENCES memory_space(space_id),
  workspace_id TEXT NOT NULL,
  subject TEXT NOT NULL,           -- 去重口径：同 subject 才知道是「同一件事」
  content_sha256 TEXT NOT NULL,    -- 幂等口径
  body TEXT NOT NULL, category TEXT NOT NULL,
  importance TEXT NOT NULL DEFAULT 'normal',
  entities_json TEXT NOT NULL DEFAULT '[]',
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
  UNIQUE(space_id, content_sha256)
);
CREATE TABLE memory_revision (        -- 只追加
  revision_id INTEGER PRIMARY KEY AUTOINCREMENT,
  entry_id TEXT NOT NULL REFERENCES memory_entry(entry_id),
  workspace_id TEXT NOT NULL, body TEXT NOT NULL, created_at TEXT NOT NULL
);
CREATE TABLE context_fold (           -- 折叠账本（只追加）
  fold_id TEXT PRIMARY KEY, manifest_id TEXT NOT NULL, workspace_id TEXT NOT NULL,
  from_seq INTEGER NOT NULL, to_seq INTEGER NOT NULL,
  summary_json TEXT NOT NULL,         -- FoldSummary{facts[], narrative, tokens}
  saved_tokens INTEGER NOT NULL, repay_tokens INTEGER NOT NULL,
  created_at TEXT NOT NULL, restored_at TEXT
);
CREATE INDEX idx_fold_manifest ON context_fold(workspace_id, manifest_id);
```

---

## 5. 接口（Rust）

```rust
// memory-plane
pub trait MemorySource: Send + Sync {
    fn id(&self) -> &str;                        // runtime | documents | space:<id>
    fn tier(&self) -> MemoryTier;                // Resident | Document | Space
    fn recall(&self, ws: &WorkspaceId, q: &MemoryQuery, budget_tokens: u64)
        -> Result<Vec<MemoryHit>, MemoryError>;
    fn load(&self, ws: &WorkspaceId, r: &MemoryRef) -> Result<MemoryBody, MemoryError>;
    fn write(&self, ws: &WorkspaceId, c: MemoryCandidate) -> Result<WriteReceipt, MemoryError>;
    fn revisions(&self, ws: &WorkspaceId, id: &str) -> Result<Vec<MemoryRevision>, MemoryError>;
}

pub trait Strategy: Send + Sync {               // 策略可换，数据不动
    fn id(&self) -> &str;                        // layered | general | light-ceiling
    fn plan(&self, req: &AssembleRequest, avail: &[MemorySourceInfo]) -> Result<Plan, MemoryError>;
}

pub struct TurnView {                            // 不可变
    pub manifest_id: String,
    pub workspace_id: String,
    pub items: Vec<ViewItem>,                    // 含 tier / reason / est_tokens
    pub receipt: Receipt,                        // reads[] / writes[] / folds[]
    pub selection_hash: String,
}

// context-broker::fold
pub fn compress(&self, ws: &WorkspaceId, manifest_id: &str, range: SeqRange,
                summary: FoldSummary, opts: FoldOpts) -> Result<FoldReceipt, FoldError>;
pub fn decompress(&self, ws: &WorkspaceId, fold_id: &str) -> Result<Restored, FoldError>;
pub fn search_context(&self, ws: &WorkspaceId, manifest_id: &str, kw: &str)
    -> Result<Vec<FoldHit>, FoldError>;
pub fn fold_status(&self, ws: &WorkspaceId, manifest_id: &str) -> Result<FoldStatus, FoldError>;
```

`FoldSummary` 的 `facts[]` 是**必填**（`facts.is_empty()` → `FoldError::NoFacts`），字段 `kind ∈ {path, signature, error, value, decision, constraint, intent, open_objective}`，`path` 类必须带 `file:line`。

---

## 6. 分期与验收（每期都可独立合入）

| 期 | 内容 | 验收命令 | 通过判据 |
|---|---|---|---|
| **P0** | 迁移 038 + workspace 贯穿 broker（assemble 请求必带 ws；`manifest()` 校验 ws）| `cargo test -p context-broker`；新增 `tests/workspace_isolation.rs` | 5 个新用例：跨 ws 读清单被拒、跨 ws expand 被拒、同 ws 正常、历史 'default' 行不被其它 ws 读到、缺失 ws 编译期不可表达（类型上 `WorkspaceId` 非空构造） |
| **P1** | `memory-plane` 骨架：三源 + SQLite provider + 幂等写入 + revision | `cargo test -p memory-plane` | 8 例：runtime 常驻注入受硬上限、documents 检索命中、space 按需、重复写幂等（同 sha 不新增行）、同 subject 双版本共存、revision 全量可回读、跨 ws 不可见、写回执带 space+revision |
| **P2** | `Strategy`：layered / general / light-ceiling + 预算拆分 | `cargo test -p context-broker --test strategy_compose` | 策略切换不搬数据（同一 space 在三策略下均可达）；light-ceiling 超限时按 tier 降级且 `budget_report` 可解释；layered 与 general 的选择差异有结构化 reason |
| **P3** | `fold` 四方法 + 账本 + 经济学 | `cargo test -p context-broker --test fold_ledger` | `compress` 后 `search_context` 能命中摘要里的 fact；`decompress` 逐字节还原；`saved/repay/breakeven` 数字与构造输入一致；`facts` 为空被拒；小于 `min_fold_tokens` 被拒 |
| **P4** | 接入：工具输出（`tool-engine` Artifact 投影）与知识证据（`resource-engine`）走 fold 首选路径；指标导出 | `cargo test -p tool-engine --test artifact_fold`；`rp-context-econ --db <sqlite> --json` | 长输出折叠后 `TurnView` token 下降且 facts 保留；econ 脚本打印 saved/repay/hit_rate |
| **P5** | E10 收口：把 R3/B2 的状态从「部分」改「通过」并留证 | `docs/phase10/PRODUCTION-READINESS-MATRIX.md` 更新 + `cargo test -p context-broker --test workspace_isolation` | 矩阵里 R3 有实跑证据与命令；跨 ws 负向用例在同一次运行里红转绿 |

---

## 7. 风险与边界

1. **schema 改动不可逆**：038/039 只加列/加表，不回填业务语义；`ALTER TABLE ... DEFAULT 'default'` 在 SQLite 是 O(1) 元数据变更，但**旧行归属 'default' 意味着旧数据在语义上是「未分区」**——所以读取路径必须 fail-closed，而不是把 'default' 当合法租户放行（否则等于没隔离）。
2. **策略与既有装配流程的兼容**：现有 `Broker::assemble` 有大量既有用例（`assemble_contract` 12、`assemble_stability`、`acceptance_*`）。策略层必须**默认等价于现状**（`Layered` = 现在的行为），新行为只在显式选择时出现；每期结束跑全量 `-p context-broker`。
3. **折叠不是无损**：`facts[]` 是保真的唯一保证，所以「facts 为空即拒绝」是硬门；`narrative` 允许丢细节，`facts` 不允许。
4. **不引入新审计体系**：折叠与记忆事件都写 `context_ref_log`，否则 M5 的「单一事实源」会被自己破坏。
5. **性能**：`fold_status` 与 `search_context` 必须走索引（`idx_fold_manifest`），不扫描全文；`assemble` 的 P95 目标不劣于现状 `assemble_ms=2.399`（n=20 中位）。

---

## 8. 与 E10 的关系

- **R3（多租户）**：P0 直接给 `context-broker` 加 workspace；`search-engine` 与 `plugin-runtime` 的 workspace 下推作为 P5 的追加项（同批次做，判据同 P0）。
- **B2（跨 workspace conformance）**：P0 的 5 个负向/正向用例就是 B2 缺的那半边。
- **D2（可观测）**：P3/P4 的 `saved/repay/hit_rate` 是第一批真正可导出的指标，把「只有 trace 一条腿」补成两条。
- **E1（P1 阶段完成）**：本方案不改变 P1 结论，但消掉了「上下文与检索跨租户可见」这个上线即泄漏的缺口。

---

## 9. 实施记录（2026-12-11，按方案顺序落地）

本节是**实际做了什么**，与 §5/§6 的意图逐条对照；与方案有偏差的地方单独标出，
不回头美化方案原文。

### 9.1 P0 workspace 隔离（context-broker）— 已完成

- 迁移 `migrations/038_context_workspace_scope.sql`：`context_manifest` /
  `context_manifest_item` / `context_ref_log` 三表加
  `workspace_id TEXT NOT NULL DEFAULT 'default'`，并建三个按 workspace 过滤的索引。
- `crates/context-broker/src/workspace.rs`：`WorkspaceId`（trim 后非空、≤128 字节、
  空/超长 fail-closed）；`legacy_default()` 供历史入口使用；`owns()` 用精确相等，
  不做前缀匹配（`ws-a` 不能读 `ws-a2`）。
- 读面全部下推到 SQL：`manifest_in` / `items_in` / `expanded_tokens_in` /
  `ref_events_in` 都带 `AND workspace_id = ?`；跨 workspace 读返回
  `manifest ... not found`（不泄漏存在性，错误串里不含对方 workspace 名）。
- **与方案的偏差（必须记）**：方案 §5 写的是给 `AssembleRequest` 加 workspace 字段。
  实际实现选了**新增 `assemble_in(workspace, req)` 兼容入口**，因为 `AssembleRequest`
  在 21 处被构造（含 workflow-engine、mcp-server、测试载具），加字段会把这次改动
  扩大成跨 crate 重构。代价是：隔离不是类型层强制，而是「生产调用面必须走 `_in`」
  + SQL 过滤 + fail-closed。`assemble()` 保留为 `'default'` workspace 的兼容入口。
- 判据：`crates/context-broker/tests/workspace_isolation.rs` 5 条（含「跨 workspace
  的错误串不含对方 id」与「直接 SQL 查 `workspace_id` 列」）。

### 9.2 P1 记忆三层（新 crate `memory-plane`）— 已完成

- 迁移 `migrations/039_memory_plane.sql`：`memory_space` / `memory_entry` /
  `memory_revision` / `memory_space_binding` 四表，全部带 `workspace_id`；
  `UNIQUE(space_id, content_sha256)` 承载幂等。
- `MemorySource` trait + 三个实现：`RuntimeMemory`（常驻，importance 降序 + 硬上限 +
  `truncated` 标记）、`DocumentsSource`（recall 只给标题/摘要，`load` 才给正文）、
  `SpaceSource`（真 SQLite，事务内 space→dedup→entry→revision 只追加）。
- 判据：`crates/memory-plane/tests/memory_plane.rs` 8 条，覆盖「recall 不含正文标记、
  load 才有」「二次同内容 deduped 且 SQL `COUNT(*)=1`」「同 subject 不同正文保留两条」
  「跨 workspace 不可见」「硬上限截断可见」。

### 9.3 P2 选择策略可换（strategy.first）— 已完成

- `crates/context-broker/src/strategy.rs`：`StrategyKind::{Relevance, CheapestFirst}`
  + `OrderKey` + 纯函数 `compare(kind, a, b)`；`StrategyKind::parse` 对未知值报错
  （不静默回落默认）。
- 接线：`Broker::assemble_with_strategy(ws, req, strategy)`；`assemble_in` 委托
  `StrategyKind::Relevance`，因此**默认行为与历史逐字节一致**。
- **只做排序**：策略不影响预算分配、打分权重、降级链。方案 §3 里提到的「策略决定
  参与形态」这一步没做，理由是 `InclusionForm` 的降级链是设计稿 §5.3 的固定条款，
  改成可配需要先改设计，不在本轮。
- 判据：`tests/strategy_order.rs` 6 条（含「同键回落 item_id 稳定序」「未知值被拒」）
  + `tests/strategy_assemble.rs` 2 条（同一候选集在两种策略下装填顺序真的翻转；
  默认入口与显式 Relevance 的 `selection_hash` 相等）。
- 踩到的坑（写进注释免得下次再踩）：装填成本由 `candidate_est_tokens()` 按
  `summary` 现场重算，`Candidate.est_tokens` 字段不参与；`ManifestView.items` 的
  行序也不是装填序，断言只能看 `citations[]` 或 `selection_seq`。

### 9.4 P3 折叠账本 — 已完成

- 迁移 `migrations/040_context_fold.sql`：`context_fold` + `context_fold_restore`
  （只追加还原标记，不 UPDATE 折叠行）。
- `crates/context-broker/src/fold.rs`：`FoldSummary` 带 **`facts[]` 保真清单**，
  `validate()` 拒绝空 facts、拒绝没有行号的 path 事实；`compress` 拒绝
  `range_tokens < min_fold_tokens`（折太小反而亏）与 `repay >= range`（无收益）；
  `decompress` 逐字段还原；`search_context` 按关键词在叙述 + 事实里检索。
- 经济学：`saved_tokens` / `repay_tokens` / `breakeven_turns` 都进回执与 `status`。
- 判据：`tests/fold_ledger.rs` 8 条。
- **与方案的偏差**：方案 §4 里 `context_fold` 还带 `strategy` 与 `facts_kind` 统计列，
  实际只保留必要列（`summary_json` 里已含 facts），避免为了报表先把 schema 撑宽。

### 9.5 P4 经济学可复算 — 已完成

- `crates/context-broker/src/bin/rp-context-econ.rs`（**Rust 实现**，2026-12-11 由
  Python 版改写：仓库里唯一要长期跟随 schema 变化的运维小工具，写成 Python 就得
  在两处维护「`context_fold` 有哪些列」；Rust 版直接走 `database::Pool` 只读打开，
  列名跟迁移走。原 `scripts/context_econ.py` 已删除，不留两套实现）：读 `context_fold` +
  `context_fold_restore`，输出 saved / repay / restored_cost / net_saved /
  breakeven / per-manifest 明细；`--json` 给机器读；`--self-test` 用
  `migrations/040_context_fold.sql` 建临时库自证算术（7 项断言）。
- 只读纪律：`PoolConfig{readonly:true}` 打开；不建表、不改库（`--self-test` 用内存库 +
  真实 `migrations/` 全链迁移，跑完即弃）。
- 判据：`cargo run -p context-broker --bin rp-context-econ -- --self-test` →
  `self-test ok: folds, saved, repay, restored_cost, net_saved, breakeven, manifest_folds`；
  对 `migrations/platform-dryrun.db` 实跑输出 `no folds recorded`。

### 9.6 未做的部分（明确列出，不假装）

| 项 | 状态 | 原因 |
|---|---|---|
| P5 provider 矩阵 / HTTP 代理 | 未做 | 方案 §2 已定「只保留本地 SQLite provider」；第三方 provider 需要真实凭据面，离线环境无法验证 |
| 策略决定参与形态 | 未做 | 会改设计稿 §5.3 的降级链，需先改设计 |
| search-engine / plugin-runtime 的 workspace 下推 | 未做 | 本轮只清 context-broker；两者是 E10 R3 的剩余部分 |
| 折叠的自动触发（按阈值在装配面自动折） | 未做 | 需要先有真实长会话数据定阈值，否则是拍脑袋 |
| online 学习排序 | 未做 | `tool_execution` 成功率数据 Phase 4 恒空（`score.rs` w5 注释），没有数据就没有策略 |
