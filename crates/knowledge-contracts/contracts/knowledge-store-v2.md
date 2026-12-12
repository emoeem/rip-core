# Knowledge Store v2（增量契约）

**契约版本**：2.0.0（与 legacy v1 并行；不是 `CONTRACT_PLANE_VERSION` 的破坏性升级）

## 目标

v2 修正 v1 三个不安全/不确定边界：所有操作必须显式携带 workspace；列表使用类型化过滤与有上限的分页；删除不再由实现方自行决定物理/软删除，而是显式 `deprecate`。

## API

源码：`knowledge_contracts::knowledge_store_v2`。

- `WorkspaceId`：非空、最多 200 bytes。
- `KnowledgeCardDraft` / `KnowledgeCardPatch`：使用 domain 词表类型；创建和更新有共享校验。`Option<Option<T>>` 表示 nullable 字段的 unchanged / clear / set 三态。
- `KnowledgeCardFilter`：知识类型、审核状态、verified-only、AI-derived-only。
- `PageRequest`：offset + `limit`，范围 `1..=1000`；offset 与 end offset 均限制在跨 PostgreSQL/SQLite 可移植的 signed 64-bit 范围；稳定顺序 `(created_at, knowledge_id)`。
- `KnowledgeStoreV2`：`create/get/update/list/deprecate` 的每个方法都要求 WorkspaceId。`update` 实现必须校验合并后的完整记录（例如 AgentDerived 必须保持 `ai_derived=true`），不能只校验 patch 本身。
- `deprecate`：把 review_status 转为 `DEPRECATED` 并追加 append-only review log；重复调用幂等，不物理删除卡片或其关联证据。

`get/update/deprecate` 必须在 SQL 中同时按 `(workspace_id, knowledge_id)` 定位；不能先按全局 ID 查询再在应用层判断 workspace。跨 workspace 与不存在 ID 对调用方统一表现为 NotFound，避免泄漏对象存在性。

## Compatibility

legacy `knowledge_contracts::knowledge_store::KnowledgeStore` v1 保留原样，现有十模块契约清单与 `CONTRACT_PLANE_VERSION=1.0.0` 不变。v2 作为独立 additive module 发布，等 PG adapter、conformance suite 和所有调用方迁移完成后再讨论 plane major version。

## Implementation status

生产 PostgreSQL adapter 已落地：`knowledge_orchestrator::PostgresKnowledgeStoreV2`（`crates/knowledge-orchestrator/src/knowledge_store_v2_adapter.rs`）实现本 trait 五个方法。

分层遵守 §API 的三条 SQL 硬要求，写入面仍锁在 F2 唯一写入方矩阵声明的文件里：

- SQL 与事务原语全部在 `intel-db::card_repo`（`get_card_v2` / `lock_card_v2_tx` / `save_card_v2_tx` / `deprecate_card_v2_tx` / `list_cards_v2`）——`knowledge_cards` 与 `knowledge_review_log` 的 INSERT/UPDATE 只出现在该文件。
- `update` 走单事务 `SELECT ... FOR UPDATE`（同时按 `knowledge_id` 与 `workspace_id`）→ 应用 patch → **校验合并后完整记录** → 全量写回可变列并重算 `normalized_hash`；校验失败整个事务回滚，库里不留半改状态。
- `deprecate` 单事务：已 `DEPRECATED` 直接返回（不追加日志，幂等）；否则状态转移 + 一条 `decision='deprecated'` 的 `knowledge_review_log`。物理删除不在本契约面。
- `list` 用 SQL 侧 typed 过滤 + `(created_at, knowledge_id)` 排序 + `LIMIT n+1` 探测下一页；默认 `review_status <> 'DEPRECATED'`，显式传 `Deprecated` 才读墓碑。
- `intel-db` 不反向依赖本 crate（保持 `dependency-baseline` 无新边），合并后校验放在 adapter。

验证：

- 内存消费者 conformance：`cargo test -p knowledge-contracts --test knowledge_store_v2_consumable`
- 生产 adapter PG conformance：`RP_TEST_PG_DSN=<dsn> RP_REQUIRE_PG_TESTS=1 cargo test -p knowledge-orchestrator --test knowledge_store_v2_pg`（六个用例覆盖 workspace 隔离 / 三态 nullable / 合并后校验与事务回滚 / typed 过滤与越界分页 / deprecate 幂等及审计日志 / 并发写锁与无丢失更新）
- 判别力负控已实测（改一处 → 跑测试 → 恢复），四处各自都能让对应用例变红：
  1. 把 `list` 的 `review_status <> 'DEPRECATED'` 换成恒真 → 墓碑默认隐藏用例红；
  2. 去掉 adapter 里合并后的 `ai_derived` 闸 → 合并校验用例红；
  3. 去掉 `get` 的 `workspace_id` 条件 → 跨 workspace NotFound 用例红；
  4. 去掉 `lock_card_v2_tx` 的 `FOR UPDATE` → 并发写覆盖用例红（断言「并发写被覆盖」）。

  第 4 条特别说明：单纯观察「UPDATE 是否等锁」没有判别力（不带 `FOR UPDATE` 的 UPDATE 自己也会等写锁）；真正的判别点是**读发生在锁内还是锁外**——锁外读会基于旧值整行回写，覆盖掉并发写者已提交的字段。

## 存储中立 conformance suite（2026-12-11）

判据此前只写在 PG 测试里，于是「再加一个实现」没有机器可读的验收面。现已抽出：

- 判据本体：`knowledge_contracts::store_conformance`（`crates/knowledge-contracts/src/store_conformance.rs`），只依赖本 crate 的 trait，任何实现三行接入：`let results = store_conformance::run_all(&store, &ws_a, &ws_b);`
- 十条判据：`case_create_then_get`、`case_cross_workspace_get_is_not_found`、`case_cross_workspace_update_is_rejected`、`case_cross_workspace_delete_is_rejected`、`case_delete_is_scoped_and_observable`、`case_list_is_workspace_scoped`、`case_list_pagination_is_stable`、`case_update_validates_merged_record`、`case_deprecate_is_idempotent`、`case_create_rejects_invalid_draft`。
- 每条都带正向控制（同 workspace 写后自读 / 合法草稿必须被接受），防「全拒也是绿」。`case_*_delete_*` 验的是 `deprecate` 生命周期（本契约无物理删除），不是 SQL `DELETE`。

第二个存储实现：`knowledge_orchestrator::SqliteKnowledgeStoreV2`（`crates/knowledge-orchestrator/src/knowledge_store_v2_sqlite.rs`），表在 `migrations/045_knowledge_store_v2.sql`（`knowledge_card_v2` + `knowledge_card_v2_review_log`，列名与 CHECK 词表逐字对齐 PG `knowledge_cards`）。**归属**：这两张表已在 F2 唯一写入方矩阵里声明为 Knowledge Store 模块、允许写入文件就是 `knowledge_store_v2_sqlite.rs`（`python3 scripts/f2_contract_check.py ownership` 的 28 张表之一）；此前矩阵漏登，`test_f2_contract_check.py` 在 CI 判红，2026-12-12 补正。差异只在方言与事务原语：`database::Pool` 的 `BEGIN IMMEDIATE`，契约错误一律回滚（被拒的跨 workspace `update` 必须零副作用）。**没有 `deleted_at`**：软删除的单一真相是 `review_status`，不再造第二套标记。

跑法：`cargo test -p knowledge-orchestrator --test knowledge_store_v2_conformance_sqlite`（两个用例：真实现全绿 + `BadStore` 变异负控）。

判别力负控（存储中立，随 suite 自带）：`BadStore` 把 `get/list/update/deprecate` 的入参 workspace 一律改写成固定 workspace，`run_all` 必须红且点名 `case_cross_workspace_get_is_not_found`。没有这条，suite 全绿只证明「判据什么都没查」。
