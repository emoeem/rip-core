-- ============================================================================
-- Research Intelligence Platform : 资源级 workspace 授权（E10 R3 方案 A）
-- ============================================================================
-- 为什么是关系表而不是给索引加列：
--   search_index_doc 的 36 个列里没有 workspace，而它的真值来源 `resource`
--   表也没有 workspace 列（001_init.sql:105 起）。直接给 search_index_doc 加
--   workspace_id 只会得到恒为 'default' 的假标签——看起来隔离了，实际全员可见，
--   比不做更糟（「假隔离」比「无隔离」更难被发现）。
--
--   所以先建一张独立的关系表，把「哪个资源属于哪个 workspace」显式表达出来，
--   由 Broker/检索层在查询时 JOIN。资源本身仍不分片，分片的是可见性。
--
-- 语义：
--   - 一个资源可以同时属于多个 workspace（多对多）；同一 workspace 内不重复。
--   - 没有行的资源 = 不属于任何 workspace = 任何按 workspace 过滤的查询都看不见。
--     这是 fail-closed 的默认：新资源必须显式 grant 才可见。
--   - 历史数据不回填。回填等于把全部存量资源一次性放进 'default'，那正是本方案
--     要避免的假隔离；需要全量可见时由运维显式批量 grant 并留审计。
--   - workspace_id 只是文本标识，与 context_manifest.workspace_id（038）同一口径。
--
-- 红线：additive DDL。不改既有表、不改既有行、不动 resource 表结构。
-- 幂等：CREATE TABLE/INDEX IF NOT EXISTS + INSERT OR IGNORE + PRAGMA user_version = 41。
-- ============================================================================

CREATE TABLE IF NOT EXISTS resource_scope (
  resource_id  TEXT NOT NULL,
  workspace_id TEXT NOT NULL,
  granted_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
  granted_by   TEXT NOT NULL DEFAULT 'migration',
  PRIMARY KEY (resource_id, workspace_id)
);

-- 主查询形态：给定 workspace 列出可见资源（检索侧过滤用）。
CREATE INDEX IF NOT EXISTS ix_resource_scope_workspace
  ON resource_scope(workspace_id, resource_id);

INSERT OR IGNORE INTO schema_version (version, name, description, applied_at, applied_by) VALUES
  (41, 'V41 resource scope',
   'E10 R3 方案 A：resource_scope(resource_id, workspace_id) 多对多授权表；未 grant 即不可见（fail-closed），历史资源不回填',
   strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), '041_resource_scope.sql');

PRAGMA user_version = 41;
