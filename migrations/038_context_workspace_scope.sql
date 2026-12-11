-- ============================================================================
-- Research Intelligence Platform : 上下文清单的 workspace 作用域（E10 R3）
-- ============================================================================
-- 范围：给 context-broker 的三张只追加表补 workspace_id，使「同一
--   manifest_id」在跨租户读取时不可见。
--   - 历史行回填 'default'（兼容），但读取路径必须带 workspace 并精确匹配，
--     因此 'default' 不是「全局可见」，而是「迁移前的未分区数据」；
--   - 新写入由 Broker 显式传入 WorkspaceId（非空构造），缺失即编译期不可表达；
--   - 只加列 + 加索引，不改既有列语义，不动任何既有行内容。
-- 红线：additive DDL，只在开发库副本与测试内存库执行，不写 platform.db。
-- 幂等：ALTER TABLE ADD COLUMN 由迁移执行器逐行守卫（列已存在则跳过），
--   CREATE INDEX IF NOT EXISTS + INSERT OR IGNORE + PRAGMA user_version = 38。
-- ============================================================================

ALTER TABLE context_manifest ADD COLUMN workspace_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE context_manifest_item ADD COLUMN workspace_id TEXT NOT NULL DEFAULT 'default';
ALTER TABLE context_ref_log ADD COLUMN workspace_id TEXT NOT NULL DEFAULT 'default';

CREATE INDEX IF NOT EXISTS ix_context_manifest_workspace ON context_manifest(workspace_id, task_id);
CREATE INDEX IF NOT EXISTS ix_context_manifest_item_workspace ON context_manifest_item(workspace_id, manifest_id);
CREATE INDEX IF NOT EXISTS ix_context_ref_log_workspace ON context_ref_log(workspace_id, manifest_id);

INSERT OR IGNORE INTO schema_version (version, name, description, applied_at, applied_by) VALUES
  (38, 'V38 context manifest workspace scope',
   'E10 R3：context_manifest / context_manifest_item / context_ref_log 三表补 workspace_id（历史行回填 default，读取路径 fail-closed）；additive DDL',
   strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), '038_context_workspace_scope.sql');

PRAGMA user_version = 38;
