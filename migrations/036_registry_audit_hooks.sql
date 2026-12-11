-- 036_registry_audit_hooks.sql —— 注册面变更审计的落库侧面（F3 提案稿，未入 migrations/）
--
-- 为什么需要本迁移：实测 `rp-tool register` 完整跑通（校验→版本比对→体检→事务落库→
-- current/superseded 切换）后，`audit_event` 计数 1 → 1 不变。a4 要求「注册项变更
-- 产生可审计记录」，所以必须在写路径上补审计。
--
-- 两种实现路径（方案 §5.2 的取舍，本文件给的是路径 B 的兜底）：
--   A. 应用层：在 tool-registry::store::register 的事务内调
--      audit_engine::AuditEngine::emit（+12 行，需给 tool-registry 加 audit-engine 依赖）。
--      → 优点：语义清晰、actor/correlation 可传；缺点：跨 crate 依赖。
--   B. 存储层：本文件用 SQLite TRIGGER 在 registry_entry / tool / tool_version 上挂
--      变更钩子，直接 INSERT audit_event。
--      → 优点：零跨 crate 依赖、任何写入方（含手工 sqlite3）都留痕，
--        天然覆盖「绕过 CLI 直写」的场景；缺点：拿不到应用层 actor，
--        退化为 source_system + 'trigger' 标记。
--
-- 采用组合：**B 作为底线（不可绕过），A 作为增强（提供 actor/approval 上下文）**。
-- 理由：审计的核心价值是「漏不掉」。只有触发器能保证这一点——应用层实现一旦
-- 有人新写一条 INSERT 就漏。A 在其上补 actor，两者同时存在时 B 会写一条
-- action='registry.register' 且 detail 带 source='trigger' 的行，A 写一条带真实
-- actor 的行；查询按 (entity_id, ts) 去重展示，保留 actor 非空的那条。
--
-- 回滚：
--   DROP TRIGGER IF EXISTS trg_registry_entry_insert;
--   DROP TRIGGER IF EXISTS trg_registry_entry_update;
--   DROP TRIGGER IF EXISTS trg_tool_version_insert;

BEGIN IMMEDIATE;

-- 1) registry_entry 新增即留痕（九类统一入口）
CREATE TRIGGER IF NOT EXISTS trg_registry_entry_insert
AFTER INSERT ON registry_entry
BEGIN
    INSERT INTO audit_event (
        ts, actor, action, entity_type, entity_id, correlation_id, detail,
        permission_level, source_system, source_pk,
        created_at, updated_at, schema_version
    ) VALUES (
        strftime('%Y-%m-%dT%H:%M:%fZ','now'),
        'trigger:registry_entry',
        'registry.register',
        'registry_entry',
        NEW.entry_id,
        NULL,
        json_object(
            'kind', NEW.kind,
            'entry_key', NEW.entry_key,
            'version', NEW.version,
            'authority', NEW.authority,
            'lifecycle', NEW.lifecycle,
            'source', 'trigger'
        ),
        NEW.permission_level,
        NEW.source_system,
        NEW.entry_id,
        strftime('%Y-%m-%dT%H:%M:%fZ','now'),
        strftime('%Y-%m-%dT%H:%M:%fZ','now'),
        1
    );
END;

-- 2) registry_entry 生命周期/灰度变化留痕（区分 upgrade 与 retire）
CREATE TRIGGER IF NOT EXISTS trg_registry_entry_update
AFTER UPDATE ON registry_entry
WHEN OLD.lifecycle IS NOT NEW.lifecycle
  OR OLD.rollout_stage IS NOT NEW.rollout_stage
  OR OLD.rollout_percent IS NOT NEW.rollout_percent
  OR OLD.version IS NOT NEW.version
BEGIN
    INSERT INTO audit_event (
        ts, actor, action, entity_type, entity_id, correlation_id, detail,
        permission_level, source_system, source_pk,
        created_at, updated_at, schema_version
    ) VALUES (
        strftime('%Y-%m-%dT%H:%M:%fZ','now'),
        'trigger:registry_entry',
        CASE
            WHEN OLD.version IS NOT NEW.version THEN 'registry.upgrade'
            WHEN NEW.lifecycle = 'RETIRED'      THEN 'registry.retire'
            WHEN OLD.rollout_stage IS NOT NEW.rollout_stage
              OR OLD.rollout_percent IS NOT NEW.rollout_percent THEN 'registry.rollout'
            ELSE 'registry.update'
        END,
        'registry_entry',
        NEW.entry_id,
        NULL,
        json_object(
            'kind', NEW.kind,
            'entry_key', NEW.entry_key,
            'from_version', OLD.version,
            'to_version', NEW.version,
            'from_lifecycle', OLD.lifecycle,
            'to_lifecycle', NEW.lifecycle,
            'from_rollout_stage', OLD.rollout_stage,
            'to_rollout_stage', NEW.rollout_stage,
            'from_rollout_percent', OLD.rollout_percent,
            'to_rollout_percent', NEW.rollout_percent,
            'source', 'trigger'
        ),
        NEW.permission_level,
        NEW.source_system,
        NEW.entry_id,
        strftime('%Y-%m-%dT%H:%M:%fZ','now'),
        strftime('%Y-%m-%dT%H:%M:%fZ','now'),
        1
    );
END;

-- 3) tool_version 新增即留痕 —— 让「已有原表」的 tool 类也能被审计覆盖，
--    无需改 tool-registry 的一行代码（这就是 a4 的最小可行修复）。
--    注意：action 用注册面词形，entity_type 用 'registry_entry' 以便统一查询；
--    entity_id 用 tool_id@version 形态，因为 registry_entry.entry_id 由 reconcile 派生，
--    此刻可能还不存在。
CREATE TRIGGER IF NOT EXISTS trg_tool_version_insert
AFTER INSERT ON tool_version
WHEN NEW.status = 'current'
BEGIN
    INSERT INTO audit_event (
        ts, actor, action, entity_type, entity_id, correlation_id, detail,
        permission_level, source_system, source_pk,
        created_at, updated_at, schema_version
    ) VALUES (
        strftime('%Y-%m-%dT%H:%M:%fZ','now'),
        'trigger:tool_version',
        'registry.register',
        'registry_entry',
        NEW.tool_id || '@' || NEW.version,
        NULL,
        json_object(
            'kind', 'tool',
            'entry_key', NEW.tool_id,
            'version', NEW.version,
            'content_hash', NEW.content_hash,
            'source', 'trigger'
        ),
        NULL,
        'tool-registry',
        NEW.tool_id,
        strftime('%Y-%m-%dT%H:%M:%fZ','now'),
        strftime('%Y-%m-%dT%H:%M:%fZ','now'),
        1
    );
END;

-- 登记行：同 035，原文件只有 DDL + 触发器。
INSERT OR IGNORE INTO schema_version (version, name, description, applied_at, applied_by) VALUES
  (36, 'V36 registry audit hooks',
   '注册面变更审计：tool/plugin/skill/workflow 表上的审计触发器 + audit_event 联动',
   strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), '036_registry_audit_hooks.sql');

PRAGMA user_version = 36;
COMMIT;
