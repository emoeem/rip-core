-- ============================================================================
-- Research Intelligence Platform : Runner progress 事件表（E1.8）
-- ============================================================================
-- 范围：为 RUNNING 期的 RunnerV2 协作进度提供持久化落点。
--   - 单调序号：PK (run_id, seq)，seq 由 Engine 在事务内按 max(seq)+1 分配，
--     重复/乱序回调不会制造回退。
--   - 速率限制：Engine 侧按 recorded_at_ms 与最小间隔拒绝过密上报，
--     数据库只保存被接受的事件。
--   - run scope：外键指向 tool_run(run_id)，跨 run 写入在行级不可见。
--   - 终态隔离：Engine 只允许 RUNNING 行写入；progress 不改变 ToolRun 状态
--     （终态仍只由 commit_terminal 的 CAS 提交）。
-- 红线：additive 建表，不改既有列；开发库与测试内存库执行，不写 platform.db。
-- 幂等：CREATE TABLE/INDEX IF NOT EXISTS + INSERT OR IGNORE。
-- ============================================================================

CREATE TABLE IF NOT EXISTS tool_run_progress (
  run_id          TEXT NOT NULL REFERENCES tool_run(run_id),
  seq             INTEGER NOT NULL CHECK (seq > 0),
  phase           TEXT NOT NULL CHECK (length(phase) > 0 AND length(phase) <= 80),
  message         TEXT CHECK (message IS NULL OR length(message) <= 2048),
  fraction        REAL CHECK (fraction IS NULL OR (fraction >= 0.0 AND fraction <= 1.0)),
  recorded_at_ms  INTEGER NOT NULL CHECK (recorded_at_ms >= 0),
  recorded_at     TEXT NOT NULL,
  schema_version  INTEGER NOT NULL DEFAULT 1,
  PRIMARY KEY (run_id, seq)
);

CREATE INDEX IF NOT EXISTS ix_tool_run_progress_run
  ON tool_run_progress(run_id, seq);

INSERT OR IGNORE INTO schema_version (version, name, description, applied_at, applied_by) VALUES
  (37, 'V37 additive runner progress events (tool_run_progress)',
   'E1.8：RUNNING 期 RunnerV2 协作进度持久化（run scope、单调 seq、速率限制由 tool-engine 统一执行）；additive 建表，不改既有列',
   strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), '037_tool_run_progress.sql');
