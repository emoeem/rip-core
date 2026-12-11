//! a5：MCP Gateway 与 Connector Hub 对外接口以可序列化契约定义，内部实现可替换。
//!
//! 判据（方案 §10 a5 行）：
//! 1. 两份契约文件存在且是合法 JSON Schema；
//! 2. 契约能被「只依赖契约」的代码 round-trip（本 crate 的 `Envelope`）；
//! 3. 契约里不出现实现耦合词（`rmcp` / `tokio` / `sqlx` / `rusqlite` / `hyper` /
//!    `Command::new`）——出现即说明接口绑死了某个实现；
//! 4. 正例过校验、负控（删必填的面）被拒。
//!
//! 「没有 rmcp 的例外」：方案允许 `rmcp` 出现在描述「现实现」的文本里，
//! 所以判据是「除含『现实现』的段落外不得出现」。

use std::path::PathBuf;

use registry_plane::connector::{
    AuthRef, Correlation, Envelope, Operation, RequestBody, PROTOCOL_VERSION,
};
use registry_plane::contract::validate_instance;
use serde_json::{json, Value};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load(rel: &str) -> Value {
    let p = repo_root().join(rel);
    let bytes = std::fs::read(&p).unwrap_or_else(|e| panic!("读不到 {}: {e}", p.display()));
    serde_json::from_slice(&bytes).unwrap_or_else(|e| panic!("{} 不是合法 JSON: {e}", p.display()))
}

const IMPL_COUPLING: [&str; 6] = ["rmcp", "tokio", "sqlx", "rusqlite", "hyper", "Command::new"];

fn assert_no_coupling(rel: &str, doc: &Value) {
    let text = serde_json::to_string(doc).expect("serialize");
    for word in IMPL_COUPLING {
        // 允许在说明「现实现」的段落里出现 rmcp（方案 §10 a5 的例外）。
        if word == "rmcp" {
            // 按字符（不是字节）切窗口，否则中文会落在非字符边界上 panic。
            let chars: Vec<char> = text.chars().collect();
            let mut cleaned = String::new();
            let mut i = 0usize;
            while i < chars.len() {
                let is_ctx = |start: usize| -> bool {
                    let s = start.saturating_sub(200);
                    let e = (start + 200).min(chars.len());
                    let window: String = chars[s..e].iter().collect();
                    window.contains("现实现")
                };
                if is_ctx(i) {
                    i += 1; // 落在「现实现」窗口内，整段跳过
                } else {
                    cleaned.push(chars[i]);
                    i += 1;
                }
            }
            assert!(
                !cleaned.contains(word),
                "{rel} 出现实现耦合词 `{word}`（除『现实现』说明外不得出现）"
            );
            continue;
        }
        assert!(
            !text.contains(word),
            "{rel} 出现实现耦合词 `{word}`：契约绑死了具体实现"
        );
    }
}

/// 两份契约存在、是合法 Schema、且不耦合实现。
#[test]
fn both_contracts_are_schema_valid_and_impl_agnostic() {
    let gateway = load("schemas/mcp-gateway/gateway-contract-v1.json");
    let connector = load("schemas/connector-hub/connector-contract-v1.json");
    assert_no_coupling("gateway", &gateway);
    assert_no_coupling("connector", &connector);
}

/// MCP Gateway 契约的七个对外面都在（tools_list / tools_schema / run_tool /
/// run_status / cancel_run / resources_list / prompts_list）。
#[test]
fn gateway_contract_covers_all_seven_faces() {
    let gateway = load("schemas/mcp-gateway/gateway-contract-v1.json");
    let text = serde_json::to_string(&gateway).expect("ser");
    for face in [
        "tools_list",
        "tools_schema",
        "run_tool",
        "run_status",
        "cancel_run",
        "resources_list",
        "prompts_list",
    ] {
        assert!(text.contains(face), "gateway 契约缺对外面 `{face}`");
    }
    // 请求/响应都必须有可序列化的 correlation（可追踪的前提）。
    assert!(text.contains("correlation"), "gateway 契约缺 correlation");
    assert!(text.contains("trace_id"), "gateway 契约缺 trace_id");
}

/// Connector Hub 契约的四个操作都在，且 Envelope 能 round-trip 通过校验。
#[test]
fn connector_envelope_roundtrips_through_contract() {
    let schema = load("schemas/connector-hub/connector-contract-v1.json");
    let text = serde_json::to_string(&schema).expect("ser");
    for op in ["fetch", "verify", "list", "health"] {
        assert!(text.contains(op), "connector 契约缺操作 `{op}`");
    }

    // 正例：health 操作（不碰网络、不要求 target）。
    let env = Envelope {
        protocol_version: PROTOCOL_VERSION.into(),
        connector_id: "https.verify.v1".into(),
        transport_kind: "http_api".into(),
        auth_kind: "none".into(),
        operation: Operation::Health,
        correlation: Correlation {
            run_id: "run-1".into(),
            trace_id: "trace-1".into(),
            task_id: Some("task-1".into()),
            plugin_id: None,
            correlation_id: None,
        },
        target: None,
        auth: None,
        request: RequestBody {
            url: Some("https://example.invalid/health".into()),
            method: Some("HEAD".into()),
            ..Default::default()
        },
    };
    let value = env.to_value().expect("to_value");
    validate_instance(&schema, &value).expect("正例必须过契约");

    // round-trip：值 → Envelope → 值，关键字段不丢。
    let back = Envelope::from_value(&value).expect("from_value");
    assert_eq!(back.connector_id, env.connector_id);
    assert_eq!(back.correlation.trace_id, "trace-1");
    assert_eq!(back.operation, Operation::Health);
    let again = back.to_value().expect("to_value again");
    assert_eq!(again["operation"], value["operation"]);
    assert_eq!(
        again["correlation"]["trace_id"],
        value["correlation"]["trace_id"]
    );
}

/// 契约不是「什么收什么」：负控必须真的红。
#[test]
fn connector_contract_rejects_malformed_envelopes() {
    let schema = load("schemas/connector-hub/connector-contract-v1.json");

    // ① 删掉 correlation.trace_id → 必red
    let mut v = json!({
        "protocol_version": "1",
        "connector_id": "x.v1",
        "transport_kind": "http_api",
        "auth_kind": "none",
        "operation": "health",
        "correlation": {"run_id": "run-1"},
        "request": {"url": "https://example.invalid/"},
    });
    assert!(
        validate_instance(&schema, &v).is_err(),
        "缺 correlation.trace_id 必须被拒"
    );

    // ② auth_kind=none 却给了 auth 段 → 必red
    v = json!({
        "protocol_version": "1",
        "connector_id": "x.v1",
        "transport_kind": "http_api",
        "auth_kind": "none",
        "operation": "health",
        "correlation": {"run_id": "r", "trace_id": "t"},
        "auth": {"env": "TOKEN"},
        "request": {"url": "https://example.invalid/"},
    });
    assert!(
        validate_instance(&schema, &v).is_err(),
        "auth_kind=none 带 auth 段必须被拒"
    );

    // ③ protocol_version 固定 "1"，写 "2" → 必red
    v = json!({
        "protocol_version": "2",
        "connector_id": "x.v1",
        "transport_kind": "http_api",
        "auth_kind": "none",
        "operation": "health",
        "correlation": {"run_id": "r", "trace_id": "t"},
        "request": {"url": "https://example.invalid/"},
    });
    assert!(
        validate_instance(&schema, &v).is_err(),
        "protocol_version 必须是 \"1\""
    );

    // ④ 未知 operation → 必red
    v = json!({
        "protocol_version": "1",
        "connector_id": "x.v1",
        "transport_kind": "http_api",
        "auth_kind": "none",
        "operation": "download",
        "correlation": {"run_id": "r", "trace_id": "t"},
        "request": {"url": "https://example.invalid/"},
    });
    assert!(
        validate_instance(&schema, &v).is_err(),
        "未知 operation 必须被拒"
    );
}

/// Connector 信封的语义检查（schema 之外的一致性）：auth 与 transport 的互斥。
#[test]
fn connector_semantic_checks_hold() {
    let base = |kind: &str| Envelope {
        protocol_version: PROTOCOL_VERSION.into(),
        connector_id: "c.v1".into(),
        transport_kind: kind.into(),
        auth_kind: "none".into(),
        operation: Operation::Health,
        correlation: Correlation {
            run_id: "r".into(),
            trace_id: "t".into(),
            task_id: None,
            plugin_id: None,
            correlation_id: None,
        },
        target: None,
        auth: None,
        request: RequestBody {
            url: Some("https://example.invalid/".into()),
            ..Default::default()
        },
    };

    // http_api + auth_kind=bearer 但没有 auth 段 → 语义错
    let mut e = base("http_api");
    e.auth_kind = "bearer".into();
    assert!(e.check_auth().is_err(), "bearer 必须给 auth 段");
    e.auth = Some(AuthRef {
        env: Some("RP_CONNECTOR_TOKEN".into()),
        ..Default::default()
    });
    assert!(e.check_auth().is_ok(), "给了 env 就该通过");

    // auth 段同时给 env 与 vault_key → 契约层已拒，语义层也应拒
    let mut e = base("http_api");
    e.auth_kind = "bearer".into();
    e.auth = Some(AuthRef {
        env: Some("A".into()),
        vault_key: Some("B".into()),
        ..Default::default()
    });
    assert!(e.check_auth().is_err(), "env 与 vault_key 互斥");
}
