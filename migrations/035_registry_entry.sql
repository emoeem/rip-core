-- 035_registry_entry.sql —— L2 Capability Plane 统一注册项（F3 提案稿，未入 migrations/）
--
-- 语义边界（F3 方案 §4）：
--   * 本迁移只加**注册面**，不动任何既有表结构，不改 tool/plugin/skill/workflow 的列。
--   * `registry_entry` 对九类注册项给出**同一套公共注册元数据**：
--       - kind ∈ 九类；entry_key 沿用各类既有命名规则；version 为 semver。
--       - lifecycle / governance / trust_level / permission_level 四列与既有
--         tool.lifecycle、plugin.state、plugin.trust_level 词表对齐（见 §4.2 映射表）。
--       - rollout_* 两列是本期新设计的「启停与灰度」承载，历史上不存在任何等价物。
--   * `authority` 列区分事实源归属，避免「第二套事实体系」（AGENTS.md 硬约束）：
--       - 'registry_entry'：该类在仓里没有自己的表（mcp_gateway / connector /
--         parser / model_provider / evaluator），本表是唯一事实源。
--       - 'external'：该类已有原表（tool / plugin / skill / workflow），本表只存
--         注册元数据 + locator，业务字段（name/description/schema/provenance…）
--         仍只在原表，禁止复制进来。一致性由 `rp-registry reconcile` 校验。
--   * 判据（可机器验证）：同一 entry_key 在两个 authority 之间不得同时出现；
--     authority='external' 的行必须有 contract_ref 指向其在原表的定位键。
--
-- 回滚（§4.6）：DROP TABLE registry_entry_rollout; DROP TABLE registry_entry_ext;
--   DROP INDEX ix_registry_entry_*; DROP TABLE registry_entry;
--   三张表都是新增表，无数据迁移风险；回滚前需 `rp-registry export --format=json`
--   留一份快照，回滚后由 reconcile 报出「清单有、表无」的缺口清单。

BEGIN IMMEDIATE;

CREATE TABLE IF NOT EXISTS registry_entry (
    entry_id            TEXT PRIMARY KEY,
    kind                TEXT NOT NULL CHECK (kind IN (
                            'tool','plugin','skill','workflow',
                            'mcp_gateway','connector','parser','model_provider','evaluator')),
    entry_key           TEXT NOT NULL CHECK (length(entry_key) BETWEEN 1 AND 128),
    version             TEXT NOT NULL CHECK (version GLOB '[0-9]*.[0-9]*.[0-9]*'),
    contract_version    TEXT NOT NULL CHECK (contract_version GLOB '[0-9]*.[0-9]*.[0-9]*'),
    authority           TEXT NOT NULL CHECK (authority IN ('registry_entry','external')),
    lifecycle           TEXT NOT NULL CHECK (lifecycle IN (
                            'REGISTERED','VALIDATED','ENABLED','DISABLED','DEPRECATED','RETIRED')),
    governance          TEXT NOT NULL DEFAULT 'ACTIVE' CHECK (governance IN (
                            'ACTIVE','QUARANTINED','REJECTED','ARCHIVED')),
    trust_level         TEXT NOT NULL CHECK (trust_level IN (
                            'official','audited','registered','local','untrusted')),
    permission_level    TEXT NOT NULL CHECK (permission_level IN ('T0','T1','T2')),
    owner_crate         TEXT NOT NULL CHECK (length(owner_crate) BETWEEN 1 AND 64),
    contract_ref        TEXT NOT NULL CHECK (length(contract_ref) BETWEEN 1 AND 512),
    manifest_ref        TEXT,
    content_hash        TEXT NOT NULL CHECK (length(content_hash) = 64),
    supersedes          TEXT REFERENCES registry_entry(entry_id),
    rollout_stage       TEXT NOT NULL DEFAULT 'off' CHECK (rollout_stage IN (
                            'off','canary','on','draining','retired')),
    rollout_percent     INTEGER NOT NULL DEFAULT 0 CHECK (rollout_percent BETWEEN 0 AND 100),
    source_system       TEXT NOT NULL,
    source_pk           TEXT,
    created_at          TEXT NOT NULL,
    updated_at          TEXT NOT NULL,
    schema_version      INTEGER NOT NULL DEFAULT 1,
    UNIQUE (kind, entry_key, version)
);

CREATE INDEX IF NOT EXISTS ix_registry_entry_kind_lifecycle
    ON registry_entry (kind, lifecycle);
CREATE INDEX IF NOT EXISTS ix_registry_entry_updated
    ON registry_entry (updated_at DESC);
CREATE INDEX IF NOT EXISTS ix_registry_entry_rollout
    ON registry_entry (kind, rollout_stage) WHERE rollout_stage <> 'off';
CREATE INDEX IF NOT EXISTS ix_registry_entry_key
    ON registry_entry (entry_key);

-- 九类各自扩展字段：只存「公共模型表达不了的」，键名受 §4.3 对照表白名单约束。
CREATE TABLE IF NOT EXISTS registry_entry_ext (
    entry_id            TEXT NOT NULL REFERENCES registry_entry(entry_id) ON DELETE CASCADE,
    ext_key             TEXT NOT NULL CHECK (length(ext_key) BETWEEN 1 AND 64),
    ext_value_json      TEXT NOT NULL,
    schema_version      INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (entry_id, ext_key)
);

-- 启停与灰度：append-only 批次流水，current 状态 = 未撤销的最新一行。
CREATE TABLE IF NOT EXISTS registry_entry_rollout (
    rollout_id          INTEGER PRIMARY KEY AUTOINCREMENT,
    entry_id            TEXT NOT NULL REFERENCES registry_entry(entry_id) ON DELETE CASCADE,
    stage               TEXT NOT NULL CHECK (stage IN ('off','canary','on','draining','retired')),
    percent             INTEGER NOT NULL CHECK (percent BETWEEN 0 AND 100),
    reason              TEXT NOT NULL CHECK (length(reason) BETWEEN 1 AND 512),
    by_actor            TEXT NOT NULL CHECK (length(by_actor) BETWEEN 1 AND 128),
    effective_at        TEXT NOT NULL,
    revoked_at          TEXT,
    schema_version      INTEGER NOT NULL DEFAULT 1
);

CREATE INDEX IF NOT EXISTS ix_registry_rollout_entry
    ON registry_entry_rollout (entry_id, effective_at DESC);

-- 契约测试锚点：每个注册项声明「哪条契约测试证明它符合公共模型」。
-- 由 `rp-registry contract-test` 消费；F6 门禁①按本表反查漏测项。
CREATE TABLE IF NOT EXISTS registry_contract_test (
    test_id             TEXT PRIMARY KEY,
    kind                TEXT NOT NULL,
    entry_key           TEXT NOT NULL,
    version             TEXT NOT NULL,
    test_kind           TEXT NOT NULL CHECK (test_kind IN ('unit','integration','e2e')),
    command             TEXT NOT NULL,
    expect_exit         INTEGER NOT NULL DEFAULT 0,
    last_run_at         TEXT,
    last_exit           INTEGER,
    last_result         TEXT CHECK (last_result IN ('pass','fail') OR last_result IS NULL),
    schema_version      INTEGER NOT NULL DEFAULT 1
);

CREATE INDEX IF NOT EXISTS ix_registry_contract_test_entry
    ON registry_contract_test (kind, entry_key, version);

-- 登记行：035 原先只写了 DDL，没落 schema_version（执行器只补 PRAGMA
-- user_version，不看登记表）。2026-12-11 补——否则按 schema_version 对账
-- 会以为链断在 034。
INSERT OR IGNORE INTO schema_version (version, name, description, applied_at, applied_by) VALUES
  (35, 'V35 registry entry',
   'L2 能力面统一注册项：registry_entry / registry_contract_test 等表（多态 kind + 版本 + 生命周期/治理/信任/权限四列）',
   strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), '035_registry_entry.sql');

PRAGMA user_version = 35;
COMMIT;
