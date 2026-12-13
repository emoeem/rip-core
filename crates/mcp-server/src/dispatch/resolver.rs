use super::*;
use std::sync::OnceLock;

// ---------------------------------------------------------------------------
// DI-3/RT-4 D3①：Resolver 输入装配（tests/policy_resolver_manifests.rs
// extract_facts/to_input 测试面形态的生产搬运；决策本体零改动——policy.rs
// 纯函数面零 diff，本模块只做 Manifest 直读派生 + 宿主子事实装配）。
// ---------------------------------------------------------------------------

/// Resolver 宿主能力子事实的进程级目录装配（rp-mcp.rs:192 同款种子来源 =
/// RunChannel.capability_seed_path）。OnceLock 首次装配后复用（D3① 装配一次）；
/// 首装后异 seed 路径（测试夹具面）旁路即时装配不进缓存。目录只读消费
/// （红线 2：决策面零写入入口）。
static RESOLVER_CATALOG: OnceLock<(PathBuf, StaticCatalogProvider)> = OnceLock::new();

/// 64 位小写 hex 钉值形态核验（policy.rs admission 同规则本地副本）。
fn resolver_sha256_hex(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// trust 派生来源回显词形（期望表测试同款；D3 派生路径可解释性）。
fn resolver_trust_source(tool_id: &str, origin: Option<&str>, identity_pinned: bool) -> String {
    match origin {
        Some("rip-native") => format!("provenance.origin=rip-native（自研在仓，{tool_id}）"),
        Some("internal-kit") => {
            format!("provenance.origin=internal-kit（平台发行 kit，{tool_id}）")
        }
        Some(other) => {
            if identity_pinned {
                format!("provenance.origin={other} + 身份钉值在位（{tool_id}）")
            } else {
                format!("provenance.origin={other} 钉值缺省 → registered（{tool_id}）")
            }
        }
        None => "provenance.origin 未声明 → registered".to_string(),
    }
}

/// Manifest 事实面（全部 owned；供 [`resolver_build_input`] 借用）。
pub(super) struct ResolverFacts {
    pub(super) tool_id: String,
    pub(super) declared: String,
    pub(super) origin: Option<String>,
    pub(super) license_present: bool,
    pub(super) identity_pinned: bool,
    pub(super) trust_source: String,
    pub(super) network_mode: Option<String>,
    pub(super) secrets_present: bool,
    pub(super) probe_type: Option<String>,
    pub(super) capability_ref: Option<String>,
    pub(super) venv_declared: bool,
    pub(super) binary_path: Option<String>,
    pub(super) binary_sha256: Option<String>,
    pub(super) pin_kind: Option<String>,
    pub(super) binary_version: Option<String>,
    pub(super) has_argv_or_subcommand: bool,
    pub(super) has_budget: bool,
    pub(super) permission_level: Option<String>,
}

/// Manifest 直读事实抽取（期望表 extract_facts 同字段口径；INFRA 失败仅在
/// 结构损坏时发生——常规词表外/缺省交由 decide() 声明面规则承载）。
pub(super) fn resolver_extract_facts(manifest: &Value) -> Result<ResolverFacts, String> {
    let runtime = manifest
        .get("runtime")
        .ok_or_else(|| "manifest has no runtime block".to_string())?;
    let declared = runtime
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let origin = manifest
        .get("provenance")
        .and_then(|p| p.get("origin"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let license_present = manifest
        .get("provenance")
        .and_then(|p| p.get("license"))
        .and_then(Value::as_str)
        .is_some();
    // 身份钉值 = 内容哈希，或（系统工具）版本号 —— 两者都是「可核验的身份」，
    // 版本钉缺了它就会被当成 registered 而被动升级到容器（BL-03 语义收敛）。
    let identity_pinned = match declared.as_str() {
        "native_rust" => {
            runtime
                .get("binary_sha256")
                .and_then(Value::as_str)
                .map(resolver_sha256_hex)
                .unwrap_or(false)
                || (runtime.get("pin_kind").and_then(Value::as_str) == Some("version")
                    && runtime
                        .get("binary_version")
                        .and_then(Value::as_str)
                        .map(|v| !v.trim().is_empty())
                        .unwrap_or(false))
        }
        "podman_host" => runtime
            .get("image")
            .and_then(Value::as_str)
            .and_then(|img| img.find("@sha256:").map(|i| &img[i + 9..]))
            .map(resolver_sha256_hex)
            .unwrap_or(false),
        _ => false,
    };
    let network_mode = manifest
        .get("network")
        .and_then(|n| n.get("mode"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let secrets_present = manifest
        .get("secrets")
        .and_then(Value::as_array)
        .map(|a| !a.is_empty())
        .unwrap_or(false);
    let probe_type = manifest
        .get("health")
        .and_then(|h| h.get("probe"))
        .and_then(|p| p.get("type"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let capability_ref = runtime
        .get("capability_ref")
        .and_then(Value::as_str)
        .map(str::to_string);
    let venv_declared = runtime.get("venv").map(|v| !v.is_null()).unwrap_or(false);
    // `${VAR}` / `${VAR:-fallback}` 先展开再做准入判定：清单不再绑死某台机器的目录，
    // 展开失败（变量缺失且无兜底）时保留原文，让准入闸照实报「非绝对路径」。
    let binary_path = runtime
        .get("binary")
        .and_then(Value::as_str)
        .map(|raw| tool_registry::pin::expand_path(raw).unwrap_or_else(|_| raw.to_string()));
    let pin_kind = runtime
        .get("pin_kind")
        .and_then(Value::as_str)
        .map(str::to_string);
    let binary_version = runtime
        .get("binary_version")
        .and_then(Value::as_str)
        .map(str::to_string);
    let binary_sha256 = runtime
        .get("binary_sha256")
        .and_then(Value::as_str)
        .map(str::to_string);
    let has_argv_or_subcommand =
        runtime.get("argv_template").is_some() || runtime.get("subcommand").is_some();
    let resources = manifest.get("resources");
    let has_budget = resources
        .and_then(|r| r.get("timeout_seconds"))
        .and_then(Value::as_i64)
        .is_some()
        && resources
            .and_then(|r| r.get("max_output_bytes"))
            .and_then(Value::as_i64)
            .is_some();
    let permission_level = manifest
        .get("permission_level")
        .and_then(Value::as_str)
        .map(str::to_string);
    let tool_id = manifest
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let trust_source = resolver_trust_source(&tool_id, origin.as_deref(), identity_pinned);
    Ok(ResolverFacts {
        tool_id,
        declared,
        origin,
        license_present,
        identity_pinned,
        trust_source,
        network_mode,
        secrets_present,
        probe_type,
        capability_ref,
        venv_declared,
        binary_path,
        binary_sha256,
        pin_kind,
        binary_version,
        has_argv_or_subcommand,
        has_budget,
        permission_level,
    })
}

/// venv 真探测（D3①：venv_declared=true → `venv::probe`；五态——含失败态
/// status——如实进 DecisionInput，拒绝语义统一由 decide() R1 产出 RT3_
/// VENV_UNAVAILABLE。探测失败零系统解释器回退，fail-closed 先于 adapter
/// ensure_ready 双层纵深，省 worker 进程拉起）。
pub(super) fn resolver_probe_venv(
    manifest: &Value,
    working_dir: Option<&Path>,
) -> Result<Option<tool_engine::venv::VenvStatus>, String> {
    let declared = manifest
        .get("runtime")
        .and_then(|r| r.get("venv"))
        .filter(|v| !v.is_null());
    let Some(block) = declared else {
        return Ok(None);
    };
    let config: tool_engine::venv::VenvConfig = serde_json::from_value(block.clone())
        .map_err(|e| format!("manifest runtime.venv invalid: {e}"))?;
    match tool_engine::venv::probe(&config, working_dir, None) {
        Ok(identity) => Ok(Some(identity.status)),
        Err(failure) => Ok(Some(failure.status)),
    }
}

/// 宿主能力目录条目装配（capability_ref 在场 → CapabilityProvider::get；
/// freshness 非 fresh / 条目缺即 N7 拒——拒绝语义由 decide() R1 承载，
/// 这里只装配。missing 时 None 与期望表测试同口径）。
pub(super) fn resolver_capability_input(
    seed_path: &Path,
    capability_ref: Option<&str>,
) -> Result<Option<ResolverCapabilityInput>, String> {
    let Some(cap_ref) = capability_ref else {
        return Ok(None);
    };
    // 进程级缓存（D3① 装配一次）：同 seed 路径命中即复用。
    if let Some((cached_path, provider)) = RESOLVER_CATALOG.get() {
        if cached_path == seed_path {
            return resolver_capability_extract(provider, cap_ref);
        }
    }
    // 未命中 → 即时装配；缓存空位则首装（异 seed 路径不覆盖既有缓存）。
    let provider = StaticCatalogProvider::load(seed_path)
        .map_err(|e| format!("capability seed load failed: {e}"))?;
    if RESOLVER_CATALOG.get().is_none() {
        let _ = RESOLVER_CATALOG.set((seed_path.to_path_buf(), provider));
    }
    if let Some((cached_path, provider)) = RESOLVER_CATALOG.get() {
        if cached_path == seed_path {
            return resolver_capability_extract(provider, cap_ref);
        }
    }
    // 缓存被异 seed 路径占用（测试夹具面）：旁路装配值提取后即弃。
    let provider = StaticCatalogProvider::load(seed_path)
        .map_err(|e| format!("capability seed load failed: {e}"))?;
    resolver_capability_extract(&provider, cap_ref)
}

/// 目录条目 → CapabilityInput 提取（期望表 to_input capability 块同口径）。
fn resolver_capability_extract(
    provider: &StaticCatalogProvider,
    cap_ref: &str,
) -> Result<Option<ResolverCapabilityInput>, String> {
    let id =
        CapabilityId::new(cap_ref).map_err(|e| format!("capability_ref 词表 {cap_ref:?}：{e}"))?;
    Ok(provider.get(&id).map(|cached| ResolverCapabilityInput {
        capability_id: cap_ref.to_string(),
        status: cached.entry.status,
        freshness: cached.freshness,
        fingerprint: cached.entry.fingerprint.as_ref().map(|f| f.0.clone()),
        catalog_constraints: cached
            .entry
            .constraints
            .iter()
            .map(|c| format!("catalog:{}:{}", c.code.as_str(), c.detail))
            .collect(),
    }))
}

/// 事实面 + 宿主子事实 → DecisionInput（期望表 to_input 同口径；input_risk =
/// trusted_low_risk 固定基线档，D3①——Router 侧输入风险分类器接入登记后续批；
/// egress_wired=true / vm_ready=false 同基线：podman_vm adapter 设计保留面）。
pub(super) fn resolver_build_input<'a>(
    facts: &'a ResolverFacts,
    capability: Option<ResolverCapabilityInput>,
    venv_status: Option<tool_engine::venv::VenvStatus>,
) -> DecisionInput<'a> {
    let trust = derive_trust(
        facts.origin.as_deref(),
        facts.license_present,
        facts.identity_pinned,
    );
    // 词表外声明无 complexity 派生判据（derive_dependency_complexity Err）：
    // 取 Simple 基线让 R0 通过、由 decide() N10b 产出 RT3_RUNTIME_VOCAB 硬拒
    // （policy_resolver_matrix 词表外行同款形状；禁 panic 面）。
    let complexity =
        derive_dependency_complexity(&facts.declared).unwrap_or(DependencyComplexity::Simple);
    let isolation = derive_isolation_requirement(
        facts.network_mode.as_deref(),
        InputRisk::TrustedLowRisk,
        facts.secrets_present,
    );
    let mut d = DecisionInput::base(&facts.tool_id);
    d.declared_runtime = Some(&facts.declared);
    d.trust_level = Some(trust);
    d.input_risk = Some(InputRisk::TrustedLowRisk);
    d.dependency_complexity = Some(complexity);
    d.isolation_requirement = Some(isolation);
    d.trust_source = Some(&facts.trust_source);
    d.capability_ref = facts.capability_ref.as_deref();
    d.capability = capability;
    d.venv_declared = facts.venv_declared;
    d.venv_status = venv_status;
    d.network_mode = facts.network_mode.as_deref();
    d.secrets_present = facts.secrets_present;
    d.probe_type = facts.probe_type.as_deref();
    d.egress_wired = true;
    d.vm_ready = false;
    d.binary_path = facts.binary_path.as_deref();
    d.binary_sha256 = facts.binary_sha256.as_deref();
    d.pin_kind = facts.pin_kind.as_deref();
    d.binary_version = facts.binary_version.as_deref();
    d.has_argv_or_subcommand = facts.has_argv_or_subcommand;
    d.has_budget = facts.has_budget;
    d.permission_level = facts.permission_level.as_deref();
    d
}

/// Resolver Reject 载荷（D3②）：受理拒绝（submit 前拒绝不落 run 行，
/// BudgetDenied 受理拒绝同型）；code/category 沿 RejectInfo 九类词表
/// （envelope.rs:14-23 词表内，RT3_ 码表判据 10 消费面）。
pub(super) fn resolver_reject_payload(decision: &RuntimeDecision) -> Value {
    let reject = decision.reject.as_ref().expect("Reject carries RejectInfo");
    json!({
        "ok": false,
        "error": {
            "category": reject.category,
            "code": reject.code.as_str(),
            "message": reject.message,
        },
        "note": "PolicyResolver 派发闸拒绝（DI-3/RT-4 D3②）：受理拒绝不落 run 行，fail-closed 零降级",
    })
}

/// Inconsistent 载荷（D3②）：POLICY_DENIED + gap 清单随 payload 回显
/// （迁移完成态 28 assign 下 unreachable；未来新登记声明↔决策不一致即拒，
/// 防绕过）。
pub(super) fn resolver_inconsistent_payload(decision: &RuntimeDecision) -> Value {
    json!({
        "ok": false,
        "error": {
            "category": "POLICY_DENIED",
            "message": format!(
                "声明与派生目标不一致（cross_check.consistent=false，声明 {:?}）：Resolver 派发闸硬拒，迁移建议 gap {} 项随 payload 回显",
                decision.cross_check.manifest_runtime,
                decision.gap.len()
            ),
            "gap": decision.gap,
        },
        "note": "PolicyResolver 派发闸拒绝（DI-3/RT-4 D3②）：声明↔目标冲突语境（N6/N9/R6 缺口）不派发",
    })
}
