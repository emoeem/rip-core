//! a2：九类注册项在同一注册模型下表达。
//!
//! 每条样例都走真实签发路径（`RegistryPlane::validate_manifest`），再验
//! 「九类齐、公共字段一致、扩展字段各自收窄、契约过、哈希可复算」。
//!
//! 对应验收：a1（统一注册模型）、a2（九类对照表不缺项）。

use std::path::{Path, PathBuf};

use registry_plane::model::RegistryEntry;
use registry_plane::store::RegistryPlane;

/// 九类各一条最小合法样例。字段口径来自 `schemas/registry-entry/v1.json`
/// 的 allOf 分派（每类的 authority / owner_crate / ext 白名单都不同）。
fn sample(kind: &str) -> serde_json::Value {
    let mut base = serde_json::json!({
        "schema_version": "1",
        "kind": kind,
        "version": "1.0.0",
        "contract_version": "1.0.0",
        "governance": "ACTIVE",
        "content_hash": "b".repeat(64),
        "rollout_stage": "on",
        "rollout_percent": 100,
        "source_system": "registry-plane",
    });
    let (entry_key, authority, owner_crate, lifecycle, trust, perm, ext) = match kind {
        "tool" => (
            "rip.doc.parse",
            "external",
            "tool-registry",
            "ENABLED",
            "official",
            "T1",
            serde_json::json!({
                "runtime_type": "python_worker",
                "family": "document",
                "probe_type": "worker_ping",
            }),
        ),
        "plugin" => (
            "knowledge.mitre-attack",
            "external",
            "plugin-registry",
            "ENABLED",
            "audited",
            "T1",
            serde_json::json!({
                "plugin_kind": "knowledge",
                "source_type": "local_dir",
                "lock_sha256": "a".repeat(64),
                "update_pending": false,
            }),
        ),
        "skill" => (
            "active-scan",
            "external",
            "intel-db",
            "ENABLED",
            "registered",
            "T1",
            serde_json::json!({
                "roles": ["recon"],
                "body_ref": "skills/active-scan.md",
                "required_tools": ["nmap"],
            }),
        ),
        "workflow" => (
            "WF-03",
            "external",
            "workflow-engine",
            "ENABLED",
            "registered",
            "T1",
            serde_json::json!({
                "workflow_int_version": 1,
                "compat": "graph-v1",
                "node_count": 3,
                "edge_count": 2,
            }),
        ),
        "mcp_gateway" => (
            "rip.mcp.default",
            "registry_entry",
            "mcp-server",
            "ENABLED",
            "official",
            "T0",
            serde_json::json!({
                "transport": "stdio",
                "protocol_version": "2025-06-18",
                "prompt_face": true,
                "resource_face": true,
                "auth_scheme": "env_token",
            }),
        ),
        "connector" => (
            "http.api.v1",
            "registry_entry",
            "registry-plane",
            "REGISTERED",
            "registered",
            "T1",
            serde_json::json!({
                "transport_kind": "http_api",
                "auth_kind": "bearer",
                "egress_policy": "allowlist",
                "operations": ["fetch", "verify", "list", "health"],
            }),
        ),
        "parser" => (
            "parse.markdown",
            "registry_entry",
            "document-router",
            "ENABLED",
            "official",
            "T0",
            serde_json::json!({
                "input_formats": [".md"],
                "requires_ocr": false,
                "worker_capability": "parse.markdown",
            }),
        ),
        "model_provider" => (
            "openai.compatible",
            "registry_entry",
            "agent-engine",
            "ENABLED",
            "official",
            "T0",
            serde_json::json!({
                "api_style": "openai-compatible",
                "models": ["deepseek-chat"],
                "max_output_tokens": 8192,
            }),
        ),
        "evaluator" => (
            "evaluate.knowledge",
            "registry_entry",
            "research-engine",
            "REGISTERED",
            "official",
            "T1",
            serde_json::json!({
                "dimensions": ["completeness"],
                "subject_kinds": ["Synthesis"],
                "canonical_prefix": "syn-",
                "default_verdict": "INCOMPLETE",
            }),
        ),
        other => panic!("未知 kind: {other}"),
    };
    let obj = base.as_object_mut().expect("object");
    obj.insert("entry_key".into(), serde_json::json!(entry_key));
    obj.insert("authority".into(), serde_json::json!(authority));
    obj.insert("owner_crate".into(), serde_json::json!(owner_crate));
    obj.insert("lifecycle".into(), serde_json::json!(lifecycle));
    obj.insert("trust_level".into(), serde_json::json!(trust));
    obj.insert("permission_level".into(), serde_json::json!(perm));
    obj.insert(
        "contract_ref".into(),
        serde_json::json!("schemas/registry-entry/v1.json"),
    );
    obj.insert("ext".into(), ext);
    base
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn write_manifest(dir: &Path, name: &str, value: &serde_json::Value) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, serde_json::to_vec_pretty(value).expect("serialize"))
        .expect("write manifest");
    path
}

fn plane() -> RegistryPlane {
    RegistryPlane::open(&repo_root()).expect("open registry plane")
}

/// 九类样例全部通过契约校验 —— 这是 a2「同一模型下表达」的可执行判据。
#[test]
fn all_nine_kinds_validate_under_one_model() {
    let plane = plane();
    let dir = std::env::temp_dir().join(format!("rp-nine-kinds-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");

    let kinds = [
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
    let mut parsed: Vec<RegistryEntry> = Vec::new();
    for kind in kinds {
        let mut v = sample(kind);
        // content_hash 必须与规范化 JSON 一致，否则契约层会拒（这是设计）。
        let recomputed = RegistryEntry::recompute_content_hash(&v);
        let obj = v.as_object_mut().expect("object");
        obj.insert("content_hash".into(), serde_json::json!(recomputed));
        let path = write_manifest(&dir, &format!("{kind}.json"), &v);
        let entry = plane
            .validate_manifest(&path)
            .unwrap_or_else(|e| panic!("{kind} 契约不过: {e}"));
        assert_eq!(entry.kind.as_str(), kind);
        parsed.push(entry);
    }

    assert_eq!(parsed.len(), 9, "九类必须都有样例");

    // 公共字段：九类的同一组元数据字段必须都存在且非空。
    for e in &parsed {
        for (name, value) in [
            ("entry_id", e.entry_id.clone()),
            ("entry_key", e.entry_key.clone()),
            ("version", e.version.clone()),
            ("contract_version", e.contract_version.clone()),
            ("authority", e.authority.as_str().to_string()),
            ("lifecycle", e.lifecycle.as_str().to_string()),
            ("governance", e.governance.as_str().to_string()),
            ("trust_level", e.trust_level.as_str().to_string()),
            ("permission_level", e.permission_level.as_str().to_string()),
            ("owner_crate", e.owner_crate.clone()),
            ("contract_ref", e.contract_ref.clone()),
            ("content_hash", e.content_hash.clone()),
            ("rollout_stage", e.rollout_stage.as_str().to_string()),
            ("source_system", e.source_system.clone()),
        ] {
            assert!(
                !value.trim().is_empty(),
                "{} 的 {name} 不能为空",
                e.kind.as_str()
            );
        }
        assert_eq!(
            e.content_hash.len(),
            64,
            "{} content_hash 必须是 sha256 hex",
            e.kind.as_str()
        );
    }

    // 扩展字段隔离：四类 external 的 owner_crate 必须是各自的 owner crate。
    let owner_of = |k: &str| {
        parsed
            .iter()
            .find(|e| e.kind.as_str() == k)
            .map(|e| e.owner_crate.clone())
            .unwrap()
    };
    assert_eq!(owner_of("tool"), "tool-registry");
    assert_eq!(owner_of("plugin"), "plugin-registry");
    assert_eq!(owner_of("skill"), "intel-db");
    assert_eq!(owner_of("workflow"), "workflow-engine");
    // 五类 registry_entry 权威的 owner_crate。
    assert_eq!(owner_of("mcp_gateway"), "mcp-server");
    assert_eq!(owner_of("connector"), "registry-plane");
    assert_eq!(owner_of("parser"), "document-router");
    assert_eq!(owner_of("model_provider"), "agent-engine");
    assert_eq!(owner_of("evaluator"), "research-engine");

    // authority 分组：external 恰四类（原表是唯一事实源），其余五类以注册面为准。
    let external: Vec<&str> = parsed
        .iter()
        .filter(|e| e.kind.is_external_authority())
        .map(|e| e.kind.as_str())
        .collect();
    assert_eq!(external, vec!["tool", "plugin", "skill", "workflow"]);

    // 每类的 ext 必须带上自己的扩展键（不是空对象）。
    for e in &parsed {
        let ext = e
            .ext
            .as_object()
            .unwrap_or_else(|| panic!("{} 缺 ext", e.kind.as_str()));
        assert!(!ext.is_empty(), "{} 的 ext 不能为空", e.kind.as_str());
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// 负控：把 parser 的扩展字段塞进 tool，契约必须拒 —— 证明「九类共用一张表
/// 但扩展字段不串味」不是靠约定而是靠契约。
#[test]
fn ext_fields_do_not_leak_across_kinds() {
    let plane = plane();
    let dir = std::env::temp_dir().join(format!("rp-ext-leak-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");

    let mut v = sample("tool");
    let ext = v.get_mut("ext").expect("ext").as_object_mut().expect("obj");
    ext.insert("input_formats".into(), serde_json::json!([".md"]));
    let recomputed = RegistryEntry::recompute_content_hash(&v);
    v.as_object_mut()
        .expect("object")
        .insert("content_hash".into(), serde_json::json!(recomputed));

    let path = write_manifest(&dir, "tool-with-parser-ext.json", &v);
    let err = plane
        .validate_manifest(&path)
        .expect_err("tool 带 parser 的 ext 必须被拒");
    let msg = err.to_string();
    assert!(
        msg.contains("不满足契约") || msg.contains("not allowed") || msg.contains("unevaluated"),
        "错误文案应指向契约不满足，实得: {msg}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// 负控：entry_key 命名规则按 kind 分派。workflow 必须 `WF-\d{2}`，
/// 其余是点分小写。两条都要真的被拒。
#[test]
fn entry_key_pattern_is_dispatched_per_kind() {
    let plane = plane();
    let dir = std::env::temp_dir().join(format!("rp-key-pattern-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");

    let mut wf = sample("workflow");
    wf.as_object_mut()
        .expect("object")
        .insert("entry_key".into(), serde_json::json!("scan.deep"));
    let h = RegistryEntry::recompute_content_hash(&wf);
    wf.as_object_mut()
        .expect("object")
        .insert("content_hash".into(), serde_json::json!(h));
    let p1 = write_manifest(&dir, "wf-bad-key.json", &wf);
    assert!(
        plane.validate_manifest(&p1).is_err(),
        "workflow 的 entry_key 必须是 WF-NN"
    );

    let mut tool = sample("tool");
    tool.as_object_mut()
        .expect("object")
        .insert("entry_key".into(), serde_json::json!("Rip.Doc.Parse"));
    let h = RegistryEntry::recompute_content_hash(&tool);
    tool.as_object_mut()
        .expect("object")
        .insert("content_hash".into(), serde_json::json!(h));
    let p2 = write_manifest(&dir, "tool-bad-key.json", &tool);
    assert!(
        plane.validate_manifest(&p2).is_err(),
        "tool 的 entry_key 必须小写点分"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
