//! 注册面统一模型（F3，方案 §3.2/§3.3/§3.4 与 §8.1）。
//!
//! 九类注册项（tool / plugin / skill / workflow / mcp_gateway / connector /
//! parser / model_provider / evaluator）共用同一组公共字段与同一套生命周期
//! 语义，差异全部收敛到 `ext` 扩展字段白名单（由
//! `schemas/registry-entry/v1.json` 的 `allOf` + `if/then` 分支表达）。
//!
//! 结构合法 ≠ 可登记：本模块只承载「字段与枚举」的结构事实，语义一致性
//! （版本严格递增、ext 与 kind 匹配、owner 表派生一致）由 [`crate::store`]
//! 与 [`crate::reconcile`] 在写入路径上校验。

use std::fmt;

use serde_json::Value;

/// 注册面错误（不引 thiserror：与 tool-registry 的 `RegistryError` 同风格，
/// 保持「同一个仓一套错误手写惯例」）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    /// 契约校验失败（JSON Schema 或语义规则）。
    Contract(String),
    /// 版本比较失败（downgrade / 重复 / 无法解析）。
    Version(String),
    /// 条目不存在。
    NotFound(String),
    /// 数据库错误（含 SQLite 约束冲突）。
    Db(String),
    /// 文件 / 目录错误。
    Io(String),
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegistryError::Contract(m) => write!(f, "contract: {m}"),
            RegistryError::Version(m) => write!(f, "version: {m}"),
            RegistryError::NotFound(m) => write!(f, "not found: {m}"),
            RegistryError::Db(m) => write!(f, "db: {m}"),
            RegistryError::Io(m) => write!(f, "io: {m}"),
        }
    }
}

impl std::error::Error for RegistryError {}

impl From<database::DbError> for RegistryError {
    fn from(e: database::DbError) -> Self {
        RegistryError::Db(e.to_string())
    }
}

impl From<rusqlite::Error> for RegistryError {
    fn from(e: rusqlite::Error) -> Self {
        RegistryError::Db(e.to_string())
    }
}

impl From<std::io::Error> for RegistryError {
    fn from(e: std::io::Error) -> Self {
        RegistryError::Io(e.to_string())
    }
}

impl From<serde_json::Error> for RegistryError {
    fn from(e: serde_json::Error) -> Self {
        RegistryError::Contract(e.to_string())
    }
}

pub use database::rusqlite;

/// 注册项类别（九类，DB CHECK 与 schema `kind` 枚举同源）。
pub const KINDS: [&str; 9] = [
    "tool",
    "plugin",
    "skill",
    "workflow",
    "mcp_gateway",
    "connector",
    "parser",
    "model_provider",
    "evaluator",
];

/// 注册项类别。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// 工具（owner 表 `tool`/`tool_version`，authority=external）。
    Tool,
    /// 插件（owner 表 `plugin`，authority=external）。
    Plugin,
    /// 技能（owner 表 `skill`，authority=external）。
    Skill,
    /// 工作流（owner 表 `workflow`/`workflow_definition`，authority=external）。
    Workflow,
    /// MCP 网关（authority=registry_entry）。
    McpGateway,
    /// 外部连接器（authority=registry_entry）。
    Connector,
    /// 解析器（authority=registry_entry，owner_crate=document-router）。
    Parser,
    /// 模型供应商（authority=registry_entry，owner_crate=agent-engine）。
    ModelProvider,
    /// 评估器（authority=registry_entry，owner_crate=research-engine）。
    Evaluator,
}

impl Kind {
    /// 词表（与 DB CHECK / schema enum 逐字一致）。
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Tool => "tool",
            Kind::Plugin => "plugin",
            Kind::Skill => "skill",
            Kind::Workflow => "workflow",
            Kind::McpGateway => "mcp_gateway",
            Kind::Connector => "connector",
            Kind::Parser => "parser",
            Kind::ModelProvider => "model_provider",
            Kind::Evaluator => "evaluator",
        }
    }

    /// 解析词表。
    pub fn parse(s: &str) -> Result<Self, RegistryError> {
        Ok(match s {
            "tool" => Kind::Tool,
            "plugin" => Kind::Plugin,
            "skill" => Kind::Skill,
            "workflow" => Kind::Workflow,
            "mcp_gateway" => Kind::McpGateway,
            "connector" => Kind::Connector,
            "parser" => Kind::Parser,
            "model_provider" => Kind::ModelProvider,
            "evaluator" => Kind::Evaluator,
            other => {
                return Err(RegistryError::Contract(format!(
                    "unknown kind `{other}` (expected one of {})",
                    KINDS.join("/")
                )))
            }
        })
    }

    /// 该类是否由 owner 原表承载（authority=external）。
    pub fn is_external_authority(self) -> bool {
        matches!(
            self,
            Kind::Tool | Kind::Plugin | Kind::Skill | Kind::Workflow
        )
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 公共生命周期六态（方案 §3.2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Lifecycle {
    /// 已登记，未校验。
    Registered,
    /// 已校验，未启用。
    Validated,
    /// 可用。
    Enabled,
    /// 被关（数据不动）。
    Disabled,
    /// 已弃用（仍在发现面，标记退出中）。
    Deprecated,
    /// 终态，只剩审计。
    Retired,
}

impl Lifecycle {
    /// 词表。
    pub fn as_str(self) -> &'static str {
        match self {
            Lifecycle::Registered => "REGISTERED",
            Lifecycle::Validated => "VALIDATED",
            Lifecycle::Enabled => "ENABLED",
            Lifecycle::Disabled => "DISABLED",
            Lifecycle::Deprecated => "DEPRECATED",
            Lifecycle::Retired => "RETIRED",
        }
    }

    /// 解析词表。
    pub fn parse(s: &str) -> Result<Self, RegistryError> {
        Ok(match s {
            "REGISTERED" => Lifecycle::Registered,
            "VALIDATED" => Lifecycle::Validated,
            "ENABLED" => Lifecycle::Enabled,
            "DISABLED" => Lifecycle::Disabled,
            "DEPRECATED" => Lifecycle::Deprecated,
            "RETIRED" => Lifecycle::Retired,
            other => {
                return Err(RegistryError::Contract(format!(
                    "unknown lifecycle `{other}`"
                )))
            }
        })
    }
}

impl fmt::Display for Lifecycle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 治理四态（与 lifecycle 正交：谁来决定它能不能被用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Governance {
    /// 正常。
    Active,
    /// 已隔离（坏掉，等待人工处置）。
    Quarantined,
    /// 被拒。
    Rejected,
    /// 已归档。
    Archived,
}

impl Governance {
    /// 词表。
    pub fn as_str(self) -> &'static str {
        match self {
            Governance::Active => "ACTIVE",
            Governance::Quarantined => "QUARANTINED",
            Governance::Rejected => "REJECTED",
            Governance::Archived => "ARCHIVED",
        }
    }

    /// 解析词表。
    pub fn parse(s: &str) -> Result<Self, RegistryError> {
        Ok(match s {
            "ACTIVE" => Governance::Active,
            "QUARANTINED" => Governance::Quarantined,
            "REJECTED" => Governance::Rejected,
            "ARCHIVED" => Governance::Archived,
            other => {
                return Err(RegistryError::Contract(format!(
                    "unknown governance `{other}`"
                )))
            }
        })
    }
}

impl fmt::Display for Governance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 信任档五值（plugin 四态 + tool-engine::policy::TrustLevel 三态，合并去重）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TrustLevel {
    /// 官方。
    Official,
    /// 已审计。
    Audited,
    /// 已登记（未审计）。
    Registered,
    /// 本地。
    Local,
    /// 不可信（允许登记，不允许默认开启）。
    Untrusted,
}

impl TrustLevel {
    /// 词表。
    pub fn as_str(self) -> &'static str {
        match self {
            TrustLevel::Official => "official",
            TrustLevel::Audited => "audited",
            TrustLevel::Registered => "registered",
            TrustLevel::Local => "local",
            TrustLevel::Untrusted => "untrusted",
        }
    }

    /// 解析词表。
    pub fn parse(s: &str) -> Result<Self, RegistryError> {
        Ok(match s {
            "official" => TrustLevel::Official,
            "audited" => TrustLevel::Audited,
            "registered" => TrustLevel::Registered,
            "local" => TrustLevel::Local,
            "untrusted" => TrustLevel::Untrusted,
            other => {
                return Err(RegistryError::Contract(format!(
                    "unknown trust_level `{other}`"
                )))
            }
        })
    }

    /// 严格度排序（越大越严格；鉴权上界比较用）。
    pub fn strictness(self) -> u8 {
        match self {
            TrustLevel::Official => 0,
            TrustLevel::Audited => 1,
            TrustLevel::Registered => 2,
            TrustLevel::Local => 3,
            TrustLevel::Untrusted => 4,
        }
    }
}

impl fmt::Display for TrustLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 权限档三值（沿用 `tool.permission_level` 既有列语义）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PermissionLevel {
    /// T0：只读 / 无副作用。
    T0,
    /// T1：写业务数据。
    T1,
    /// T2：需显式 authorization_ref（D-TC-05）。
    T2,
}

impl PermissionLevel {
    /// 词表。
    pub fn as_str(self) -> &'static str {
        match self {
            PermissionLevel::T0 => "T0",
            PermissionLevel::T1 => "T1",
            PermissionLevel::T2 => "T2",
        }
    }

    /// 解析词表。
    pub fn parse(s: &str) -> Result<Self, RegistryError> {
        Ok(match s {
            "T0" => PermissionLevel::T0,
            "T1" => PermissionLevel::T1,
            "T2" => PermissionLevel::T2,
            other => {
                return Err(RegistryError::Contract(format!(
                    "unknown permission_level `{other}` (expected T0/T1/T2)"
                )))
            }
        })
    }
}

impl fmt::Display for PermissionLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 灰度五阶（方案 §7.2）。`rollout_stage` 是快照列，真相在
/// `registry_entry_rollout` 追加流水。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RolloutStage {
    /// 已登记，不对外暴露（默认值：避免首次 reconcile 等于全量发布）。
    Off,
    /// 暴露但按 percent 分流。
    Canary,
    /// 全量。
    On,
    /// 不再接新调用，等在飞结束。
    Draining,
    /// 终态。
    Retired,
}

impl RolloutStage {
    /// 词表。
    pub fn as_str(self) -> &'static str {
        match self {
            RolloutStage::Off => "off",
            RolloutStage::Canary => "canary",
            RolloutStage::On => "on",
            RolloutStage::Draining => "draining",
            RolloutStage::Retired => "retired",
        }
    }

    /// 解析词表。
    pub fn parse(s: &str) -> Result<Self, RegistryError> {
        Ok(match s {
            "off" => RolloutStage::Off,
            "canary" => RolloutStage::Canary,
            "on" => RolloutStage::On,
            "draining" => RolloutStage::Draining,
            "retired" => RolloutStage::Retired,
            other => {
                return Err(RegistryError::Contract(format!(
                    "unknown rollout_stage `{other}`"
                )))
            }
        })
    }
}

impl fmt::Display for RolloutStage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 事实源归属（方案 §2.1 authority 双轨）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Authority {
    /// registry_entry 自身是唯一事实源。
    RegistryEntry,
    /// owner 原表是唯一事实源，本行是指针。
    External,
}

impl Authority {
    /// 词表。
    pub fn as_str(self) -> &'static str {
        match self {
            Authority::RegistryEntry => "registry_entry",
            Authority::External => "external",
        }
    }

    /// 解析词表。
    pub fn parse(s: &str) -> Result<Self, RegistryError> {
        Ok(match s {
            "registry_entry" => Authority::RegistryEntry,
            "external" => Authority::External,
            other => {
                return Err(RegistryError::Contract(format!(
                    "unknown authority `{other}`"
                )))
            }
        })
    }
}

impl fmt::Display for Authority {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 一条注册项（`registry_entry` 行的内存形态）。
#[derive(Debug, Clone, PartialEq)]
pub struct RegistryEntry {
    /// 主键：`<kind>:<entry_key>@<version>`。
    pub entry_id: String,
    /// 类别。
    pub kind: Kind,
    /// 注册项标识（`<domain>.<name>` 或 `WF-NN`）。
    pub entry_key: String,
    /// 实现版本（严格 semver）。
    pub version: String,
    /// 遵守的契约版本（与实现版本解耦）。
    pub contract_version: String,
    /// 事实源归属。
    pub authority: Authority,
    /// 生命周期。
    pub lifecycle: Lifecycle,
    /// 治理状态。
    pub governance: Governance,
    /// 信任档。
    pub trust_level: TrustLevel,
    /// 权限档。
    pub permission_level: PermissionLevel,
    /// 承载实现的 crate。
    pub owner_crate: String,
    /// 契约文件路径（schema / manifest / 表引用）。
    pub contract_ref: String,
    /// 提交清单路径（`manifests/` 相对路径，可空）。
    pub manifest_ref: Option<String>,
    /// 规范化内容哈希（sha256 小写 hex，64 位）。
    pub content_hash: String,
    /// 被本版取代的前一版 `entry_id`。
    pub supersedes: Option<String>,
    /// 灰度快照列。
    pub rollout_stage: RolloutStage,
    /// 灰度百分比（0..100）。
    pub rollout_percent: i64,
    /// 事实源系统（`registry-plane` / `tool-registry` / …）。
    pub source_system: String,
    /// 事实源主键（owner 表主键，可空）。
    pub source_pk: Option<String>,
    /// 创建时间（UTC ISO8601）。
    pub created_at: String,
    /// 更新时间（UTC ISO8601）。
    pub updated_at: String,
    /// 行 schema 版本。
    pub schema_version: i64,
    /// 扩展字段（九类各自的差异面，白名单由 schema 收窄）。
    pub ext: Value,
}

impl RegistryEntry {
    /// 由注册项 JSON（manifest）构造，不做 schema 校验（校验在
    /// [`crate::contract::validate_entry`] 里先跑）。
    pub fn from_manifest(v: &Value) -> Result<Self, RegistryError> {
        let s = |k: &str| -> Result<String, RegistryError> {
            v.get(k)
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| RegistryError::Contract(format!("missing string field `{k}`")))
        };
        let kind = Kind::parse(&s("kind")?)?;
        let entry_key = s("entry_key")?;
        let version = s("version")?;
        let now = domain::time::now_iso();
        let ext = v.get("ext").cloned().unwrap_or(Value::Null);
        Ok(RegistryEntry {
            entry_id: entry_id_of(kind, &entry_key, &version),
            kind,
            entry_key,
            version,
            contract_version: s("contract_version")?,
            authority: Authority::parse(&s("authority")?)?,
            lifecycle: Lifecycle::parse(&s("lifecycle")?)?,
            governance: Governance::parse(&s("governance")?)?,
            trust_level: TrustLevel::parse(&s("trust_level")?)?,
            permission_level: PermissionLevel::parse(&s("permission_level")?)?,
            owner_crate: s("owner_crate")?,
            contract_ref: s("contract_ref")?,
            manifest_ref: v
                .get("manifest_ref")
                .and_then(Value::as_str)
                .map(str::to_string),
            content_hash: s("content_hash")?,
            supersedes: v
                .get("supersedes")
                .and_then(Value::as_str)
                .map(str::to_string),
            rollout_stage: RolloutStage::parse(&s("rollout_stage")?)?,
            rollout_percent: v
                .get("rollout_percent")
                .and_then(Value::as_i64)
                .ok_or_else(|| RegistryError::Contract("missing `rollout_percent`".into()))?,
            source_system: s("source_system")?,
            source_pk: v
                .get("source_pk")
                .and_then(Value::as_str)
                .map(str::to_string),
            created_at: now.clone(),
            updated_at: now,
            schema_version: v
                .get("schema_version")
                .and_then(|x| x.as_str().and_then(|t| t.parse().ok()))
                .unwrap_or(1),
            ext,
        })
    }

    /// `entry_id` 生成规则：`<kind>:<entry_key>@<version>`。
    pub fn new_entry_id(kind: Kind, entry_key: &str, version: &str) -> String {
        entry_id_of(kind, entry_key, version)
    }

    /// 规范化内容哈希：去掉 `content_hash` 后的键序无关紧凑 JSON 的 sha256。
    ///
    /// 与 `manifests/model-providers/openai.compatible.json` 里预置的
    /// `content_hash` 可复算一致（`serde_json::Map` 是 BTreeMap，键序即字典序；
    /// `to_string` 不转义非 ASCII），因此这是「登记前可离线校验」的算法。
    pub fn recompute_content_hash(v: &Value) -> String {
        let mut body = v.clone();
        if let Value::Object(map) = &mut body {
            map.remove("content_hash");
        }
        let canonical = serde_json::to_string(&body).unwrap_or_default();
        sha256_hex(canonical.as_bytes())
    }

    /// 该行是否可被调用（不含 token 覆盖判定，见 [`crate::authz::can_invoke`]）。
    pub fn is_exposed(&self) -> bool {
        self.lifecycle == Lifecycle::Enabled
            && self.governance == Governance::Active
            && matches!(self.rollout_stage, RolloutStage::On | RolloutStage::Canary)
    }

    /// 扩展字段的键值对（写 `registry_entry_ext` 用）。
    pub fn ext_pairs(&self) -> Vec<(String, String)> {
        match &self.ext {
            Value::Object(map) => map
                .iter()
                .map(|(k, v)| (k.clone(), serde_json::to_string(v).unwrap_or_default()))
                .collect(),
            _ => Vec::new(),
        }
    }
}

fn entry_id_of(kind: Kind, entry_key: &str, version: &str) -> String {
    format!("{kind}:{entry_key}@{version}")
}

/// sha256 小写 hex（与 `tool-registry::hash::sha256_hex` 同口径；本 crate
/// 不引 tool-registry 依赖，避免为一行哈希把 registry 拉进内核闭包）。
pub fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(data);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn kind_roundtrip_covers_nine() {
        for k in KINDS {
            assert_eq!(Kind::parse(k).unwrap().as_str(), k);
        }
        assert!(Kind::parse("Tool").is_err());
    }

    #[test]
    fn lifecycle_roundtrip() {
        for s in [
            "REGISTERED",
            "VALIDATED",
            "ENABLED",
            "DISABLED",
            "DEPRECATED",
            "RETIRED",
        ] {
            assert_eq!(Lifecycle::parse(s).unwrap().as_str(), s);
        }
    }

    #[test]
    fn rollout_stage_roundtrip() {
        for s in ["off", "canary", "on", "draining", "retired"] {
            assert_eq!(RolloutStage::parse(s).unwrap().as_str(), s);
        }
    }

    #[test]
    fn entry_id_shape() {
        assert_eq!(
            RegistryEntry::new_entry_id(Kind::Tool, "rip.doc.parse", "0.1.0"),
            "tool:rip.doc.parse@0.1.0"
        );
    }

    #[test]
    fn content_hash_ignores_own_field() {
        let a = json!({"kind": "tool", "content_hash": "x"});
        let b = json!({"content_hash": "y", "kind": "tool"});
        assert_eq!(
            RegistryEntry::recompute_content_hash(&a),
            RegistryEntry::recompute_content_hash(&b)
        );
        assert_eq!(RegistryEntry::recompute_content_hash(&a).len(), 64);
    }

    #[test]
    fn external_authority_set() {
        assert!(Kind::Tool.is_external_authority());
        assert!(!Kind::ModelProvider.is_external_authority());
        assert!(!Kind::Connector.is_external_authority());
    }
}
