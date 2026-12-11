//! 调用方鉴权判定（方案 §3.4 二维判定，纯函数，可单测）。
//!
//! ```text
//! 可调用 ⇔ lifecycle ∈ {ENABLED} ∧ governance = ACTIVE ∧ rollout_stage ∈ {on, canary}
//!         ∧ 调用方持有的 token 覆盖 (permission_level, trust_level)
//! ```
//!
//! 不发明 MCP 标准外的认证字段（旧 `_meta.rp.auth` 已退役）；token 的
//! 覆盖上界由部署方给定，缺省 `T0` + `registered`。

use crate::model::{RegistryEntry, TrustLevel};

/// 调用方持有的 token 上界。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallerToken {
    /// 调用方标识（审计与灰度分流用）。
    pub caller_id: String,
    /// 允许的最高权限档（`T0` < `T1` < `T2`，语义是「可触达的最重副作用」）。
    pub permission_ceiling: &'static str,
    /// 允许的最不严格信任档（比它更严格的也允许）。
    pub trust_ceiling: TrustLevel,
}

impl CallerToken {
    /// 部署方缺省上界：`T0` + `registered`（§3.4）。
    pub fn default_for(caller_id: &str) -> Self {
        Self {
            caller_id: caller_id.to_string(),
            permission_ceiling: "T0",
            trust_ceiling: TrustLevel::Registered,
        }
    }

    /// 构造任意上界（供配置载入与测试）。
    pub fn new(
        caller_id: &str,
        permission_ceiling: &'static str,
        trust_ceiling: TrustLevel,
    ) -> Self {
        Self {
            caller_id: caller_id.to_string(),
            permission_ceiling,
            trust_ceiling,
        }
    }

    /// 该 token 的权限档定序（T0=0/T1=1/T2=2）。
    pub fn permission_rank(&self) -> u8 {
        match self.permission_ceiling {
            "T2" => 2,
            "T1" => 1,
            _ => 0,
        }
    }
}

/// 注册项权限档定序。
pub fn permission_rank_of(level: &str) -> u8 {
    match level {
        "T2" => 2,
        "T1" => 1,
        _ => 0,
    }
}

/// 判定是否可调用（不含灰度百分比分流，那一步由
/// [`crate::rollout::select`] 单独做，因为它是按调用方稳定的二选一）。
pub fn can_invoke(entry: &RegistryEntry, caller: &CallerToken) -> bool {
    if !entry.is_exposed() {
        return false;
    }
    // 权限档：注册项要求的档不得高于 token 的上界。
    let need_rank = permission_rank_of(entry.permission_level.as_str());
    if need_rank > caller.permission_rank() {
        return false;
    }
    // 信任档：注册项的信任档不得比 token 的信任上界更「不严格」。
    // 即 entry.trust_level.strictness() <= caller.trust_ceiling.strictness()。
    if entry.trust_level.strictness() > caller.trust_ceiling.strictness() {
        return false;
    }
    true
}

/// 完整的可调用判定：状态判定 + 灰度分流（`canary` 才走分流）。
pub fn can_invoke_with_rollout(entry: &RegistryEntry, caller: &CallerToken) -> bool {
    if !can_invoke(entry, caller) {
        return false;
    }
    if entry.rollout_stage == crate::model::RolloutStage::Canary {
        return crate::rollout::select(&entry.entry_id, &caller.caller_id, entry.rollout_percent);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;
    use serde_json::Value;

    fn entry(
        lifecycle: Lifecycle,
        governance: Governance,
        level: &str,
        trust: TrustLevel,
    ) -> RegistryEntry {
        RegistryEntry {
            entry_id: "tool:x@1.0.0".into(),
            kind: Kind::Tool,
            entry_key: "x".into(),
            version: "1.0.0".into(),
            contract_version: "1.0.0".into(),
            authority: Authority::External,
            lifecycle,
            governance,
            trust_level: trust,
            permission_level: PermissionLevel::parse(level).unwrap(),
            owner_crate: "tool-registry".into(),
            contract_ref: "x".into(),
            manifest_ref: None,
            content_hash: "0".repeat(64),
            supersedes: None,
            rollout_stage: RolloutStage::On,
            rollout_percent: 100,
            source_system: "registry-plane".into(),
            source_pk: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
            schema_version: 1,
            ext: Value::Null,
        }
    }

    #[test]
    fn disabled_not_invokable() {
        let e = entry(
            Lifecycle::Disabled,
            Governance::Active,
            "T0",
            TrustLevel::Official,
        );
        assert!(!can_invoke(&e, &CallerToken::default_for("c")));
    }

    #[test]
    fn quarantined_not_invokable() {
        let e = entry(
            Lifecycle::Enabled,
            Governance::Quarantined,
            "T0",
            TrustLevel::Official,
        );
        assert!(!can_invoke(&e, &CallerToken::default_for("c")));
    }

    #[test]
    fn off_rollout_not_invokable() {
        let mut e = entry(
            Lifecycle::Enabled,
            Governance::Active,
            "T0",
            TrustLevel::Official,
        );
        e.rollout_stage = RolloutStage::Off;
        assert!(!can_invoke(&e, &CallerToken::default_for("c")));
    }

    #[test]
    fn enabling_needs_all_three() {
        let e = entry(
            Lifecycle::Enabled,
            Governance::Active,
            "T0",
            TrustLevel::Official,
        );
        assert!(can_invoke(&e, &CallerToken::default_for("c")));
    }

    #[test]
    fn permission_ceiling_enforced() {
        let e = entry(
            Lifecycle::Enabled,
            Governance::Active,
            "T2",
            TrustLevel::Official,
        );
        assert!(!can_invoke(&e, &CallerToken::default_for("c")));
        let t1 = CallerToken::new("c", "T1", TrustLevel::Registered);
        assert!(!can_invoke(&e, &t1));
        let t2 = CallerToken::new("c", "T2", TrustLevel::Registered);
        assert!(can_invoke(&e, &t2));
    }

    #[test]
    fn trust_ceiling_enforced() {
        let e = entry(
            Lifecycle::Enabled,
            Governance::Active,
            "T0",
            TrustLevel::Local,
        );
        assert!(!can_invoke(&e, &CallerToken::default_for("c")));
        let wide = CallerToken::new("c", "T0", TrustLevel::Untrusted);
        assert!(can_invoke(&e, &wide));
    }

    #[test]
    fn stricter_trust_always_ok() {
        let e = entry(
            Lifecycle::Enabled,
            Governance::Active,
            "T0",
            TrustLevel::Official,
        );
        let narrow = CallerToken::new("c", "T0", TrustLevel::Official);
        assert!(can_invoke(&e, &narrow));
    }

    #[test]
    fn canary_goes_through_bucket() {
        let mut e = entry(
            Lifecycle::Enabled,
            Governance::Active,
            "T0",
            TrustLevel::Official,
        );
        e.rollout_stage = RolloutStage::Canary;
        e.rollout_percent = 0;
        assert!(!can_invoke_with_rollout(&e, &CallerToken::default_for("c")));
        e.rollout_percent = 100;
        assert!(can_invoke_with_rollout(&e, &CallerToken::default_for("c")));
    }
}
