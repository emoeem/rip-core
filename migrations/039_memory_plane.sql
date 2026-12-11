-- ============================================================================
-- Research Intelligence Platform : 分层记忆平面 P1（memory-plane）
-- ============================================================================
-- 范围：为 crates/memory-plane 的三种 MemorySource 提供持久化落点。
--   - memory_space：workspace 作用域的记忆空间（name 在 workspace 内唯一）；
--   - memory_entry：空间内条目，幂等口径 = UNIQUE(space_id, content_sha256)，
--     同一内容重复写入不再新增行、不再新增 revision；
--   - memory_revision：条目版本历史，只追加（本 crate 对该表无 UPDATE/DELETE）；
--   - memory_space_binding：空间与消费方（task / agent / manifest …）的绑定，
--     同 (workspace, space, kind, target) 幂等。
--   所有表都带 workspace_id TEXT NOT NULL；读取路径一律按 workspace 精确过滤，
--   跨 workspace 不可见（fail-closed，不存在「全局可见桶」）。
-- 红线：additive 建表，不改既有列、不动任何既有行；只在开发库副本与测试
--   内存库执行，不写 platform.db。LATEST_MIGRATION_VERSION 的推进由主线统一
--   处理，本文件不修改 crates/database/src/lib.rs。
-- 幂等：CREATE TABLE/INDEX IF NOT EXISTS + INSERT OR IGNORE +
--   PRAGMA user_version = 39。
-- ============================================================================

CREATE TABLE IF NOT EXISTS memory_space (
  space_id      TEXT PRIMARY KEY,
  workspace_id  TEXT NOT NULL,
  name          TEXT NOT NULL CHECK (length(name) > 0 AND length(name) <= 128),
  strategy      TEXT NOT NULL CHECK (length(strategy) > 0 AND length(strategy) <= 32),
  created_at    TEXT NOT NULL,
  UNIQUE(workspace_id, name)
);

CREATE TABLE IF NOT EXISTS memory_entry (
  entry_id        TEXT PRIMARY KEY,
  space_id        TEXT NOT NULL REFERENCES memory_space(space_id),
  workspace_id    TEXT NOT NULL,
  subject         TEXT NOT NULL CHECK (length(subject) > 0 AND length(subject) <= 512),
  content_sha256  TEXT NOT NULL CHECK (length(content_sha256) = 64),
  body            TEXT NOT NULL,
  category        TEXT NOT NULL CHECK (length(category) > 0 AND length(category) <= 64),
  importance      TEXT NOT NULL DEFAULT 'normal'
                  CHECK (importance IN ('low', 'normal', 'high', 'critical')),
  entities_json   TEXT NOT NULL DEFAULT '[]',
  created_at      TEXT NOT NULL,
  updated_at      TEXT NOT NULL,
  UNIQUE(space_id, content_sha256)
);

CREATE TABLE IF NOT EXISTS memory_revision (
  revision_id   INTEGER PRIMARY KEY AUTOINCREMENT,
  entry_id      TEXT NOT NULL REFERENCES memory_entry(entry_id),
  workspace_id  TEXT NOT NULL,
  body          TEXT NOT NULL,
  created_at    TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS memory_space_binding (
  binding_id    TEXT PRIMARY KEY,
  space_id      TEXT NOT NULL REFERENCES memory_space(space_id),
  workspace_id  TEXT NOT NULL,
  bound_kind    TEXT NOT NULL CHECK (length(bound_kind) > 0 AND length(bound_kind) <= 64),
  bound_id      TEXT NOT NULL CHECK (length(bound_id) > 0 AND length(bound_id) <= 256),
  created_at    TEXT NOT NULL,
  UNIQUE(workspace_id, space_id, bound_kind, bound_id)
);

CREATE INDEX IF NOT EXISTS ix_memory_space_workspace
  ON memory_space(workspace_id, name);

CREATE INDEX IF NOT EXISTS ix_memory_entry_space_workspace
  ON memory_entry(workspace_id, space_id, subject);

CREATE INDEX IF NOT EXISTS ix_memory_entry_content
  ON memory_entry(space_id, content_sha256);

CREATE INDEX IF NOT EXISTS ix_memory_revision_entry
  ON memory_revision(workspace_id, entry_id, revision_id);

CREATE INDEX IF NOT EXISTS ix_memory_space_binding_space
  ON memory_space_binding(workspace_id, space_id, bound_kind);

INSERT OR IGNORE INTO schema_version (version, name, description, applied_at, applied_by) VALUES
  (39, 'V39 memory plane P1 (memory_space / memory_entry / memory_revision / memory_space_binding)',
   'P1：分层记忆平面四表——workspace 作用域、内容 sha256 幂等、revision 只追加、空间绑定幂等；additive 建表',
   strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), '039_memory_plane.sql');

PRAGMA user_version = 39;
