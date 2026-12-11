//! Adapter from the L1 Context contract to the concrete Context Broker.

use crate::{AssembleRequest, Broker, ContextBrokerError, ContextManifestStore};
use knowledge_contracts::context::Context as ContextPort;
use knowledge_contracts::error::ContractError;
use serde_json::{json, Value};

fn required_string<'a>(value: &'a Value, field: &'static str) -> Result<&'a str, ContractError> {
    value
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| invalid(format!("{field} must be a string")))
}

fn parse_assemble_request(value: &Value) -> Result<AssembleRequest, ContractError> {
    let trace_id = match value.get("trace_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(value)) => Some(value.clone()),
        Some(_) => return Err(invalid("trace_id must be a string or null")),
    };
    Ok(AssembleRequest {
        task_id: required_string(value, "task_id")?.to_string(),
        text: required_string(value, "text")?.to_string(),
        correlation_id: required_string(value, "correlation_id")?.to_string(),
        trace_id,
        actor: required_string(value, "actor")?.to_string(),
    })
}

fn extract_budget_report(assembled: &Value) -> Result<Value, ContractError> {
    let report = assembled
        .get("budget_report")
        .and_then(Value::as_object)
        .ok_or_else(|| invalid("assembled.budget_report must be an object"))?;
    if report.get("total_tokens").and_then(Value::as_u64).is_none() {
        return Err(invalid(
            "assembled.budget_report.total_tokens must be an unsigned integer",
        ));
    }
    for field in ["allocated", "used"] {
        if !report.get(field).is_some_and(Value::is_object) {
            return Err(invalid(format!(
                "assembled.budget_report.{field} must be an object"
            )));
        }
    }
    if !report.get("evicted").is_some_and(Value::is_array) {
        return Err(invalid("assembled.budget_report.evicted must be an array"));
    }
    Ok(Value::Object(report.clone()))
}

fn invalid(reason: impl Into<String>) -> ContractError {
    ContractError::Invalid {
        module: "context",
        reason: reason.into(),
    }
}

fn map_error(error: ContextBrokerError) -> ContractError {
    match error {
        ContextBrokerError::InvalidInput { field, reason }
        | ContextBrokerError::Policy { field, reason } => invalid(format!("{field}: {reason}")),
        ContextBrokerError::Workspace { reason } => ContractError::Invalid {
            module: "context",
            reason: format!("workspace: {reason}"),
        },
        ContextBrokerError::Source { source, reason } => ContractError::Io {
            module: "context",
            reason: format!("source {source}: {reason}"),
        },
    }
}

impl<M: ContextManifestStore> ContextPort for Broker<M> {
    fn assemble(&self, request: &Value) -> Result<Value, ContractError> {
        let request = parse_assemble_request(request)?;
        let assembled = Broker::assemble(self, &request).map_err(map_error)?;
        serde_json::to_value(assembled).map_err(|error| ContractError::Io {
            module: "context",
            reason: format!("serialize assembled context: {error}"),
        })
    }

    fn expand(&self, content_ref: &Value) -> Result<Value, ContractError> {
        let manifest_id = required_string(content_ref, "manifest_id")?;
        let item_id = required_string(content_ref, "item_id")?;
        let expanded = Broker::expand(self, manifest_id, item_id).map_err(map_error)?;
        Ok(json!({
            "manifest_id": expanded.manifest_id,
            "item_id": expanded.item_id,
            "granted_tokens": expanded.granted_tokens,
            "remaining_l3": expanded.remaining_l3,
            "content": {
                "reference": {
                    "source": expanded.content.reference.source,
                    "ref_id": expanded.content.reference.ref_id,
                    "ref_version": expanded.content.reference.ref_version,
                    "content_hash": expanded.content.reference.content_hash,
                    "uri": expanded.content.reference.uri,
                },
                "body": expanded.content.body,
                "est_tokens": expanded.content.est_tokens,
            }
        }))
    }

    fn budget_report(&self, assembled: &Value) -> Result<Value, ContractError> {
        extract_budget_report(assembled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_request_requires_typed_fields_and_optional_trace() {
        assert!(parse_assemble_request(&json!({"task_id": 42})).is_err());
        let parsed = parse_assemble_request(&json!({
            "task_id": "task-1",
            "text": "summarize",
            "correlation_id": "corr-1",
            "trace_id": null,
            "actor": "test"
        }))
        .unwrap();
        assert_eq!(parsed.task_id, "task-1");
        assert!(parsed.trace_id.is_none());
    }

    #[test]
    fn budget_report_fails_closed_on_missing_or_malformed_projection() {
        assert!(extract_budget_report(&json!({})).is_err());
        assert!(extract_budget_report(&json!({"budget_report": []})).is_err());
        assert!(extract_budget_report(&json!({
            "budget_report": {"total_tokens": "8192", "allocated": {}, "used": {}, "evicted": []}
        }))
        .is_err());
        let report = extract_budget_report(&json!({
            "budget_report": {
                "total_tokens": 8192,
                "allocated": {},
                "used": {},
                "evicted": []
            }
        }))
        .unwrap();
        assert_eq!(report["total_tokens"], 8192);
    }
}
