//! Connector Hub 的对外契约实现侧（a5，契约文件
//! `schemas/connector-hub/connector-contract-v1.json`）。
//!
//! 分三层，与契约文件的「只固定 (operation, 入参, 出参, 错误码)」对齐：
//! - **契约层**（本模块的 [`Envelope`]）：只包含可序列化字段，禁用实现耦合词
//!   （`rmcp` / `tokio` / `sqlx` / `rusqlite` / `hyper` / `Command::new`）；
//! - **校验层**（[`Envelope::validate`]）：draft 2020-12 校验 + `auth_kind=none`
//!   与 auth 块的互斥断言（契约里 `allOf[0]` 的机器实现）；
//! - **执行层**（[`ConnectorTransport`] trait）：由具体 transport 实现，本模块
//!   只定义接口，不绑定任何 HTTP/git 客户端——换实现不改契约。
//!
//! 为什么不在这一层做真正的 fetch：F3 只交付「注册面 + 契约」，实际拉取在 F5
//! 的 connector 执行器里（方案 §9 备选 D 的否决理由）。本模块给出 trait 与
//! 一个 [`NoopTransport`]，让契约测试与 a5 的 round-trip 断言可执行。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::RegistryError;

/// 契约文件相对仓库根的路径。
pub const CONTRACT_REL_PATH: &str = "schemas/connector-hub/connector-contract-v1.json";

/// 协议版本（契约 `protocol_version` 是 `const "1"`）。
pub const PROTOCOL_VERSION: &str = "1";

/// transport 五值（复用 plugin `source_type` 词表，避免第二套派发器）。
pub const TRANSPORT_KINDS: [&str; 5] = ["local_dir", "git", "archive", "mcp_server", "http_api"];

/// 鉴权形态五值。
pub const AUTH_KINDS: [&str; 5] = ["none", "bearer", "api_key", "oauth2", "mcp_token"];

/// 四操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    /// 拉取并落地到 `target`。
    Fetch,
    /// 校验（哈希 / manifest id）。
    Verify,
    /// 列出可拉取项。
    List,
    /// 探测可达性。
    Health,
}

impl Operation {
    /// 词表。
    pub fn as_str(self) -> &'static str {
        match self {
            Operation::Fetch => "fetch",
            Operation::Verify => "verify",
            Operation::List => "list",
            Operation::Health => "health",
        }
    }

    /// 解析词表。
    pub fn parse(s: &str) -> Result<Self, RegistryError> {
        Ok(match s {
            "fetch" => Operation::Fetch,
            "verify" => Operation::Verify,
            "list" => Operation::List,
            "health" => Operation::Health,
            other => {
                return Err(RegistryError::Contract(format!(
                    "unknown operation `{other}` (expected fetch/verify/list/health)"
                )))
            }
        })
    }
}

/// 关联锚（`run_id` + `trace_id` 必填）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Correlation {
    /// 研究 run。
    pub run_id: String,
    /// 链路锚。
    pub trace_id: String,
    /// 研究任务。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    /// 插件。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin_id: Option<String>,
    /// 通用关联 ID。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub correlation_id: Option<String>,
}

/// 凭据引用（只给环境变量名 / vault 键名，永不承载凭据值）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct AuthRef {
    /// 环境变量名（`^[A-Z][A-Z0-9_]*$`）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub env: Option<String>,
    /// 请求头名。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
    /// vault 键名。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vault_key: Option<String>,
}

/// 操作入参（字段集是四操作的并集，靠契约 `allOf` 按 operation 收窄）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct RequestBody {
    /// 仅 `http_api` 使用。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// 仅 `http_api` 使用。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// 期望状态码。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_status: Option<i64>,
    /// 非 `http_api` 的 source 引用。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_ref: Option<String>,
    /// git 浅克隆。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shallow: Option<bool>,
    /// 响应体上限。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<i64>,
    /// 期望 sha256。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_sha256: Option<String>,
    /// 期望 manifest id。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_manifest_id: Option<String>,
    /// 超时毫秒。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<i64>,
}

/// 一次 Connector Hub 调用（对外契约的全部输入）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    /// 协议版本，恒 `"1"`。
    pub protocol_version: String,
    /// 对应 `registry_entry` 里 `kind='connector'` 的 entry_key。
    pub connector_id: String,
    /// transport 五值之一。
    pub transport_kind: String,
    /// 鉴权形态。
    pub auth_kind: String,
    /// 操作。
    pub operation: Operation,
    /// 关联锚。
    pub correlation: Correlation,
    /// 落地目标（fetch 必填）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// 凭据引用（`auth_kind != none` 时必填）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auth: Option<AuthRef>,
    /// 操作入参。
    pub request: RequestBody,
}

/// 载入契约文件。
pub fn load_contract(root: &std::path::Path) -> Result<Value, RegistryError> {
    let path = root.join(CONTRACT_REL_PATH);
    let text = std::fs::read_to_string(&path)
        .map_err(|e| RegistryError::Io(format!("{}: {e}", path.display())))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| RegistryError::Contract(format!("{}: {e}", path.display())))?;
    Ok(value)
}

impl Envelope {
    /// 序列化成契约 JSON（`serde_json::Value`，可直接喂给 schema 校验）。
    pub fn to_value(&self) -> Result<Value, RegistryError> {
        serde_json::to_value(self).map_err(|e| RegistryError::Contract(e.to_string()))
    }

    /// 从契约 JSON 反序列化。
    pub fn from_value(v: &Value) -> Result<Self, RegistryError> {
        serde_json::from_value(v.clone()).map_err(|e| RegistryError::Contract(e.to_string()))
    }

    /// 契约校验：schema 全量 + 两条本层独有的断言。
    ///
    /// 断言一（契约 `allOf[0]`）：`auth_kind=none` 不得带 auth 块，反之必带。
    /// 断言二（契约 `allOf[1]`）：`http_api` ⇔ `request.url`，其余 ⇔ `source_ref`。
    /// 这两条在 schema 里已表达，但 CLI 报错要能指到具体字段，所以在代码里
    /// 再断一次（不是双写语义，是把 schema 错误翻译成人话）。
    pub fn validate(&self, schema: &Value) -> Result<(), RegistryError> {
        let instance = self.to_value()?;
        crate::contract::validate_instance(schema, &instance)?;
        self.check_auth()?;
        self.check_transport_target()?;
        Ok(())
    }

    /// `auth_kind` 与 auth 块的互斥一致性。
    pub fn check_auth(&self) -> Result<(), RegistryError> {
        let has_auth = self.auth.is_some();
        let none = self.auth_kind == "none";
        if none && has_auth {
            return Err(RegistryError::Contract(
                "auth_kind=none 不得出现 auth 块".into(),
            ));
        }
        if !none && !has_auth {
            return Err(RegistryError::Contract(format!(
                "auth_kind={} 必须给 auth 块（env 或 vault_key）",
                self.auth_kind
            )));
        }
        if let Some(a) = &self.auth {
            if a.env.is_none() && a.vault_key.is_none() {
                return Err(RegistryError::Contract(
                    "auth 块至少要给 env 或 vault_key 之一".into(),
                ));
            }
            // 契约层用 anyOf/env|vault_key 表达，语义层必须同口径：
            // 两个都给意味着「凭据来源」有二义，绝不接受。
            if a.env.is_some() && a.vault_key.is_some() {
                return Err(RegistryError::Contract(
                    "auth 块的 env 与 vault_key 互斥，只能给一个".into(),
                ));
            }
        }
        Ok(())
    }

    /// transport ⇔ 入参形态的互斥。
    pub fn check_transport_target(&self) -> Result<(), RegistryError> {
        let http = self.transport_kind == "http_api";
        match (
            http,
            self.request.url.is_some(),
            self.request.source_ref.is_some(),
        ) {
            (true, false, _) => Err(RegistryError::Contract(
                "transport_kind=http_api 需要 request.url".into(),
            )),
            (true, true, true) => Err(RegistryError::Contract(
                "http_api 不得同时给 request.source_ref".into(),
            )),
            (false, true, _) => Err(RegistryError::Contract(format!(
                "transport_kind={} 不得使用 request.url（应用 source_ref）",
                self.transport_kind
            ))),
            (false, false, false) => Err(RegistryError::Contract(format!(
                "transport_kind={} 需要 request.source_ref",
                self.transport_kind
            ))),
            _ => Ok(()),
        }
    }

    /// operation=fetch 的落地要求。
    pub fn check_fetch(&self) -> Result<(), RegistryError> {
        if self.operation != Operation::Fetch {
            return Ok(());
        }
        if self.target.as_deref().unwrap_or("").trim().is_empty() {
            return Err(RegistryError::Contract(
                "operation=fetch 需要 target".into(),
            ));
        }
        if self.request.max_bytes.is_none() {
            return Err(RegistryError::Contract(
                "operation=fetch 需要 request.max_bytes".into(),
            ));
        }
        Ok(())
    }
}

/// 执行层接口：换实现不改契约（契约层只依赖本 trait）。
pub trait ConnectorTransport {
    /// transport 词表值（必须与 `Envelope.transport_kind` 匹配）。
    fn kind(&self) -> &'static str;

    /// 执行一次调用，返回结构化结果（已经序列化成 JSON）。
    fn execute(&self, envelope: &Envelope) -> Result<Value, RegistryError>;
}

/// 空实现：不做任何 I/O，只回显契约（契约测试与 a5 round-trip 用）。
pub struct NoopTransport;

impl ConnectorTransport for NoopTransport {
    fn kind(&self) -> &'static str {
        "http_api"
    }

    fn execute(&self, envelope: &Envelope) -> Result<Value, RegistryError> {
        Ok(serde_json::json!({
            "protocol_version": PROTOCOL_VERSION,
            "connector_id": envelope.connector_id,
            "operation": envelope.operation.as_str(),
            "correlation": envelope.correlation,
            "result": "noop",
        }))
    }
}

/// 错误码（契约「不固定传输，固定错误码」的那一半）。
pub mod error_codes {
    /// 目标不可达。
    pub const UNREACHABLE: &str = "unreachable";
    /// 响应超出 `max_bytes`。
    pub const TOO_LARGE: &str = "too_large";
    /// 状态码不符 `expected_status`。
    pub const STATUS_MISMATCH: &str = "status_mismatch";
    /// 哈希不符 `expected_sha256`。
    pub const HASH_MISMATCH: &str = "hash_mismatch";
    /// manifest id 不符。
    pub const MANIFEST_MISMATCH: &str = "manifest_mismatch";
    /// 鉴权被拒。
    pub const UNAUTHORIZED: &str = "unauthorized";
    /// 出网策略拒绝。
    pub const EGRESS_DENIED: &str = "egress_denied";
    /// transport 实现不支持该形态（如 mcp_server 的 URL 形态）。
    pub const ENDPOINT_FORM_UNSUPPORTED: &str = "endpoint_form_unsupported";
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Envelope {
        Envelope {
            protocol_version: PROTOCOL_VERSION.into(),
            connector_id: "http.api.v1".into(),
            transport_kind: "http_api".into(),
            auth_kind: "none".into(),
            operation: Operation::Health,
            correlation: Correlation {
                run_id: "run-1".into(),
                trace_id: "trace-1".into(),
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
        }
    }

    #[test]
    fn operation_roundtrip() {
        for op in ["fetch", "verify", "list", "health"] {
            assert_eq!(Operation::parse(op).unwrap().as_str(), op);
        }
        assert!(Operation::parse("download").is_err());
    }

    #[test]
    fn auth_none_rejects_auth_block() {
        let mut e = base();
        e.auth = Some(AuthRef {
            env: Some("TOKEN".into()),
            ..Default::default()
        });
        assert!(e.check_auth().is_err());
    }

    #[test]
    fn auth_bearer_requires_block() {
        let mut e = base();
        e.auth_kind = "bearer".into();
        assert!(e.check_auth().is_err());
        e.auth = Some(AuthRef {
            env: Some("TOKEN".into()),
            ..Default::default()
        });
        assert!(e.check_auth().is_ok());
    }

    #[test]
    fn transport_mutual_exclusion() {
        // http_api: 必须有 url，且不得给 source_ref
        let mut e = base();
        e.request.source_ref = Some("repo://x".into());
        assert!(
            e.check_transport_target().is_err(),
            "http_api + source_ref 应被拒"
        );
        e.request.source_ref = None;
        assert!(e.check_transport_target().is_ok(), "http_api + url 应通过");

        // 非 http_api: 必须有 source_ref，且不得给 url
        let mut e = base();
        e.transport_kind = "local_dir".into();
        assert!(
            e.check_transport_target().is_err(),
            "local_dir 带 url 应被拒（应用 source_ref）"
        );
        e.request.url = None;
        assert!(
            e.check_transport_target().is_err(),
            "local_dir 无 source_ref 应被拒"
        );
        e.request.source_ref = Some("repo://x".into());
        assert!(
            e.check_transport_target().is_ok(),
            "local_dir + source_ref 应通过"
        );
    }

    #[test]
    fn fetch_requires_target_and_max_bytes() {
        let mut e = base();
        e.operation = Operation::Fetch;
        assert!(e.check_fetch().is_err());
        e.target = Some("in/x.bin".into());
        assert!(e.check_fetch().is_err());
        e.request.max_bytes = Some(1024);
        assert!(e.check_fetch().is_ok());
    }

    #[test]
    fn noop_returns_correlation() {
        let e = base();
        let out = NoopTransport.execute(&e).unwrap();
        assert_eq!(out["correlation"]["trace_id"], "trace-1");
        assert_eq!(out["result"], "noop");
    }
}
