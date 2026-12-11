-- ============================================================================
-- 045: KnowledgeStoreV2 的 SQLite 落地表（B3 缺口收口）
-- ============================================================================
-- 为什么需要它：
--   `KnowledgeStoreV2` 端口此前只有 PG 一处生产实现
--   （knowledge_store_v2_adapter.rs -> PG knowledge_cards），SQLite 侧没有表也没有
--   实现，于是 conformance 只覆盖 1/2 存储。本迁移给 SQLite 建一张与 PG
--   `knowledge_cards` 词形对齐的表，供 `SqliteKnowledgeStoreV2` 使用。
--
-- 与 PG 的对齐点：
--   * 列名同词（knowledge_id / knowledge_type / verification_status / review_status
--     / evidence_level / source_trust / ai_derived / quality_flags / workspace_id）；
--   * CHECK 词表逐字照抄 V0004__knowledge_governance.sql，存储侧写坏值直接被拒；
--   * `workspace_id TEXT NOT NULL` + `(workspace_id, knowledge_id)` 索引：
--     所有读写都按 workspace 收口，跨租户一律 NotFound。
--
-- 生命周期（为什么不建 deleted_at）：
--   契约 `KnowledgeStoreV2` 明示「物理删除不在本面」，删除语义 = `deprecate`
--   （review_status -> 'DEPRECATED' + append-only 审核日志）。所以软删除标记就是
--   review_status，`get`/`list` 侧由 `list` 默认过滤 DEPRECATED 承担，不再另设
--   deleted_at 列制造第二套真相。
--
-- 幂等：CREATE TABLE/INDEX IF NOT EXISTS + PRAGMA user_version = 45。
-- 红线（ROADMAP §13）：只在开发库副本与测试内存库执行。
-- ============================================================================

CREATE TABLE IF NOT EXISTS knowledge_card_v2 (
  knowledge_id        TEXT PRIMARY KEY,            -- kc- 前缀
  workspace_id        TEXT NOT NULL,               -- 租户边界（所有读写必经）
  knowledge_type      TEXT NOT NULL CHECK (knowledge_type IN
      ('vuln_principle','vuln_signature','exploit_condition','detection_method',
       'fix_method','security_technique','tool_usage','research_case')),
  title               TEXT NOT NULL,
  summary             TEXT NOT NULL DEFAULT '',
  content             TEXT NOT NULL DEFAULT '',
  structured_content  TEXT,                        -- JSON 文本（可空）
  confidence          REAL NOT NULL DEFAULT 0.5 CHECK (confidence >= 0 AND confidence <= 1),
  quality_score       REAL CHECK (quality_score >= 0 AND quality_score <= 1),
  verification_status TEXT NOT NULL DEFAULT 'UNVERIFIED'
                        CHECK (verification_status IN ('UNVERIFIED','VERIFIED')),
  review_status       TEXT NOT NULL DEFAULT 'DISCOVERED' CHECK (review_status IN
      ('DISCOVERED','PARSED','CANDIDATE','APPROVED','QUARANTINED','REJECTED','DEPRECATED')),
  evidence_level      TEXT CHECK (evidence_level IN ('K0','K1','K2','K3','K4')),
  source_trust        TEXT NOT NULL DEFAULT 'external_import' CHECK (source_trust IN
      ('external_import','rtis_snapshot','agent_derived','manual')),
  ai_derived          INTEGER NOT NULL DEFAULT 0 CHECK (ai_derived IN (0,1)),
  quality_flags_json  TEXT NOT NULL DEFAULT '[]',  -- JSON 字符串数组
  normalized_hash     TEXT,
  created_at          TEXT NOT NULL,               -- RFC3339 UTC
  updated_at          TEXT NOT NULL,
  -- 原则 C 的库级护栏：agent_derived 必须标 ai_derived（合并后校验之外的第二道防线）
  CHECK (source_trust <> 'agent_derived' OR ai_derived = 1)
);

CREATE INDEX IF NOT EXISTS ix_knowledge_card_v2_workspace
  ON knowledge_card_v2(workspace_id, knowledge_id);
CREATE INDEX IF NOT EXISTS ix_knowledge_card_v2_list
  ON knowledge_card_v2(workspace_id, review_status, created_at, knowledge_id);

-- append-only 审核日志（deprecate 幂等：同卡重复废弃不追加第二条）
CREATE TABLE IF NOT EXISTS knowledge_card_v2_review_log (
  log_id         INTEGER PRIMARY KEY AUTOINCREMENT,
  knowledge_id   TEXT NOT NULL,
  workspace_id   TEXT NOT NULL,
  from_status    TEXT NOT NULL,
  to_status      TEXT NOT NULL,
  decision       TEXT NOT NULL,
  actor          TEXT NOT NULL,
  reason         TEXT NOT NULL,
  created_at     TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS ix_knowledge_card_v2_review_log
  ON knowledge_card_v2_review_log(workspace_id, knowledge_id);

PRAGMA user_version = 45;

-- schema_version 登记行（migrations_registration 判据：每条迁移必须留一行、
-- 一版恰好一行）。字段与 044 同形：版本、名字、说明、时间、来源文件。
INSERT OR IGNORE INTO schema_version (version, name, description, applied_at, applied_by) VALUES
  (45, 'V45 KnowledgeStoreV2 SQLite tables',
   'B3：为 KnowledgeStoreV2 建 SQLite 落地表 knowledge_card_v2（列名/CHECK 词表与 PG knowledge_cards 对齐）+ knowledge_card_v2_review_log（deprecate 的 append-only 审计）；workspace_id 为租户边界列并建 (workspace_id, knowledge_id) 索引，list 索引覆盖 (workspace_id, review_status, created_at, knowledge_id)',
   strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), '045_knowledge_store_v2.sql');
