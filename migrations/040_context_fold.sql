-- ============================================================================
-- Research Intelligence Platform : 上下文折叠账本（P3）
-- ============================================================================
-- 范围：给「已消费区间 → 结构化摘要块」提供只追加的账本，使长证据进上下文
--   之后仍有回收手段（billion-context 的 compress/decompress 语义）。
--   - context_fold：一次折叠一行；summary_json 是 FoldSummary（facts[] 必填，
--     保真清单的机器可校验形态：path/signature/error/value/decision/
--     constraint/intent/open_objective，path 必须带 file:line）。
--   - context_fold_restore：还原标记（append-only；还原不删折叠行、不改
--     摘要，只是追加一条「已展开」事实，供 search/status 报告）。
--   - 只追加：本文件不提供任何 UPDATE 语义的列被业务改写；restored 状态由
--     context_fold_restore 的存在性推导。
-- 红线：additive 建表，不改既有列；只在开发库副本与测试内存库执行。
-- 幂等：CREATE TABLE/INDEX IF NOT EXISTS + INSERT OR IGNORE + PRAGMA user_version = 40。
-- ============================================================================

CREATE TABLE IF NOT EXISTS context_fold (
  fold_id       TEXT PRIMARY KEY,
  workspace_id  TEXT NOT NULL,
  manifest_id   TEXT NOT NULL,
  from_seq      INTEGER NOT NULL CHECK (from_seq >= 0),
  to_seq        INTEGER NOT NULL CHECK (to_seq > from_seq),
  summary_json  TEXT NOT NULL,
  saved_tokens  INTEGER NOT NULL CHECK (saved_tokens >= 0),
  repay_tokens  INTEGER NOT NULL CHECK (repay_tokens >= 0),
  created_at    TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS ix_context_fold_manifest
  ON context_fold(workspace_id, manifest_id, from_seq);

CREATE TABLE IF NOT EXISTS context_fold_restore (
  fold_id     TEXT NOT NULL REFERENCES context_fold(fold_id) ON DELETE CASCADE,
  workspace_id TEXT NOT NULL,
  restored_at TEXT NOT NULL,
  PRIMARY KEY (fold_id, restored_at)
);

INSERT OR IGNORE INTO schema_version (version, name, description, applied_at, applied_by) VALUES
  (40, 'V40 context fold ledger',
   'P3：上下文折叠账本（context_fold + context_fold_restore，只追加；facts[] 保真清单）；additive 建表',
   strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), '040_context_fold.sql');

PRAGMA user_version = 40;
