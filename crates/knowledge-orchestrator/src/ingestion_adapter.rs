//! Adapter from the typed L1 Ingestion Engine v2 port to the existing durable
//! PostgreSQL `knowledge_ingestions` implementation.

use intel_db::ingestion::{
    self, IngestionSource, KnowledgeIngestionRequest, KnowledgeIngestionStatus,
};
use intel_db::{IntelError, PgPool};
use knowledge_contracts::error::ContractError;
use knowledge_contracts::ingestion_v2::{
    IngestionEngineV2, IngestionFailure, IngestionJobId, IngestionJobRequest, IngestionJobSnapshot,
    IngestionJobState, IngestionSourceKind,
};
use knowledge_contracts::knowledge_store_v2::WorkspaceId;

/// PostgreSQL-backed implementation of the typed durable ingestion port.
///
/// This adapter delegates persistence, idempotency, lease reclamation and
/// source processing to `intel-db::ingestion`; it does not duplicate job SQL.
#[derive(Clone)]
pub struct PostgresIngestionEngine {
    pool: PgPool,
}

impl PostgresIngestionEngine {
    /// Construct from the shared Intel DB pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn map_error(error: IntelError) -> ContractError {
    match error {
        IntelError::Invalid(reason) => ContractError::Invalid {
            module: "ingestion-v2",
            reason,
        },
        other => ContractError::Io {
            module: "ingestion-v2",
            reason: other.to_string(),
        },
    }
}

fn to_backend_request(request: &IngestionJobRequest) -> KnowledgeIngestionRequest {
    let source = match &request.source {
        knowledge_contracts::ingestion_v2::IngestionSourceRef::ResearchReport { report_id } => {
            IngestionSource::ResearchReport {
                report_id: report_id.clone(),
            }
        }
        knowledge_contracts::ingestion_v2::IngestionSourceRef::DocumentRevision {
            document_id,
            revision_id,
        } => IngestionSource::DocumentRevision {
            document_id: document_id.clone(),
            revision_id: revision_id.clone(),
        },
    };
    KnowledgeIngestionRequest {
        // The v2 public Rust API maps to the existing persisted v1 storage
        // protocol. A storage protocol migration is not implied by this adapter.
        contract_version: ingestion::CONTRACT_VERSION.to_string(),
        workspace_id: request.workspace_id.as_str().to_string(),
        idempotency_key: request.idempotency_key.as_str().to_string(),
        source,
        requester: request.requester.clone(),
        run_id: request.run_id.as_ref().map(ToString::to_string),
        trace_id: request.trace_id.as_ref().map(ToString::to_string),
    }
}

fn map_status(status: KnowledgeIngestionStatus) -> Result<IngestionJobSnapshot, ContractError> {
    let job_id = IngestionJobId::try_new(status.ingestion_id)?;
    let workspace_id = WorkspaceId::try_new(status.workspace_id)?;
    let source_kind = match status.source_kind.as_str() {
        "research_report" => IngestionSourceKind::ResearchReport,
        "document_revision" => IngestionSourceKind::DocumentRevision,
        other => {
            return Err(ContractError::Invalid {
                module: "ingestion-v2",
                reason: format!("unknown persisted source kind {other:?}"),
            })
        }
    };
    let state = IngestionJobState::parse(&status.status)?;
    let expected_prefix = match source_kind {
        IngestionSourceKind::ResearchReport => "rep-",
        IngestionSourceKind::DocumentRevision => "drev-",
    };
    if !intel_db::ingestion::valid_source_id(&status.source_ref, expected_prefix) {
        return Err(ContractError::Invalid {
            module: "ingestion-v2",
            reason: format!("persisted source_ref does not match {expected_prefix:?}"),
        });
    }
    let attempt_count =
        u32::try_from(status.attempt_count).map_err(|_| ContractError::Invalid {
            module: "ingestion-v2",
            reason: "persisted attempt_count is negative".to_string(),
        })?;
    let failure = match (status.error_code, status.error_message) {
        (Some(code), Some(message)) => Some(IngestionFailure { code, message }),
        (None, None) => None,
        _ => {
            return Err(ContractError::Invalid {
                module: "ingestion-v2",
                reason: "persisted failure code/message pair is incomplete".to_string(),
            })
        }
    };
    let snapshot = IngestionJobSnapshot {
        job_id,
        workspace_id,
        source_kind,
        source_ref: status.source_ref,
        state,
        attempt_count,
        result: status.result,
        failure,
        created_at: status.created_at,
        updated_at: status.updated_at,
    };
    snapshot.validate()?;
    Ok(snapshot)
}

impl IngestionEngineV2 for PostgresIngestionEngine {
    fn submit(&self, request: &IngestionJobRequest) -> Result<IngestionJobSnapshot, ContractError> {
        request.validate()?;
        let backend_request = to_backend_request(request);
        let status = ingestion::submit_report(&self.pool, &backend_request).map_err(map_error)?;
        map_status(status)
    }

    fn status(
        &self,
        workspace: &WorkspaceId,
        job_id: &IngestionJobId,
    ) -> Result<IngestionJobSnapshot, ContractError> {
        let status = ingestion::get_status(&self.pool, workspace.as_str(), job_id.as_str())
            .map_err(map_error)?
            .ok_or_else(|| ContractError::NotFound {
                module: "ingestion-v2",
                id: job_id.as_str().to_string(),
            })?;
        map_status(status)
    }

    fn retry(
        &self,
        workspace: &WorkspaceId,
        job_id: &IngestionJobId,
    ) -> Result<IngestionJobSnapshot, ContractError> {
        // Preserve the contract's NotFound semantics for both unknown IDs and
        // IDs owned by another workspace; the legacy storage API reports both
        // as IntelError::Invalid and must not leak tenant existence.
        if ingestion::get_status(&self.pool, workspace.as_str(), job_id.as_str())
            .map_err(map_error)?
            .is_none()
        {
            return Err(ContractError::NotFound {
                module: "ingestion-v2",
                id: job_id.as_str().to_string(),
            });
        }
        let status = ingestion::retry_ingestion(&self.pool, workspace.as_str(), job_id.as_str())
            .map_err(map_error)?;
        map_status(status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(state: &str) -> KnowledgeIngestionStatus {
        KnowledgeIngestionStatus {
            ingestion_id: "ing-123".to_string(),
            workspace_id: "workspace-a".to_string(),
            source_kind: "research_report".to_string(),
            source_ref: "rep-123".to_string(),
            status: state.to_string(),
            attempt_count: 1,
            result: matches!(state, "REVIEW_PENDING" | "COMPLETED")
                .then(|| serde_json::json!({"ok":true})),
            error_code: (state == "FAILED").then(|| "ingestion_failed".to_string()),
            error_message: (state == "FAILED").then(|| "fixture failure".to_string()),
            created_at: "2026-12-10 00:00:00+00".to_string(),
            updated_at: "2026-12-10 00:00:01+00".to_string(),
        }
    }

    #[test]
    fn maps_every_persisted_lifecycle_state_without_losing_attempts() {
        for (word, expected) in [
            ("PENDING", IngestionJobState::Pending),
            ("PROCESSING", IngestionJobState::Processing),
            ("REVIEW_PENDING", IngestionJobState::ReviewPending),
            ("COMPLETED", IngestionJobState::Completed),
            ("FAILED", IngestionJobState::Failed),
        ] {
            let mapped = map_status(status(word)).unwrap();
            assert_eq!(mapped.state, expected);
            assert_eq!(mapped.attempt_count, 1);
        }
    }

    #[test]
    fn request_adapter_preserves_scope_idempotency_source_and_correlations() {
        let request = IngestionJobRequest {
            workspace_id: WorkspaceId::try_new("workspace-v2").unwrap(),
            idempotency_key: knowledge_contracts::ingestion_v2::IdempotencyKey::try_new(
                "report-key-1",
            )
            .unwrap(),
            source: knowledge_contracts::ingestion_v2::IngestionSourceRef::DocumentRevision {
                document_id: "doc-123".to_string(),
                revision_id: "drev-456".to_string(),
            },
            requester: "integration-test".to_string(),
            run_id: Some(domain::ids::RunId::try_new("run-123").unwrap()),
            trace_id: Some(domain::ids::TraceId::try_new("trace-123").unwrap()),
        };
        request.validate().unwrap();
        let mapped = to_backend_request(&request);
        assert_eq!(mapped.contract_version, ingestion::CONTRACT_VERSION);
        assert_eq!(mapped.workspace_id, "workspace-v2");
        assert_eq!(mapped.idempotency_key, "report-key-1");
        assert!(matches!(
            mapped.source,
            IngestionSource::DocumentRevision { ref document_id, ref revision_id }
                if document_id == "doc-123" && revision_id == "drev-456"
        ));
        assert_eq!(mapped.run_id.as_deref(), Some("run-123"));
        assert_eq!(mapped.trace_id.as_deref(), Some("trace-123"));
    }

    #[test]
    fn malformed_persisted_state_or_failure_pair_fails_closed() {
        assert!(map_status(status("CANCELLED")).is_err());
        let mut wrong_source = status("COMPLETED");
        wrong_source.source_ref = "drev-123".to_string();
        assert!(map_status(wrong_source).is_err());
        let mut incomplete = status("FAILED");
        incomplete.error_message = None;
        assert!(map_status(incomplete).is_err());
        let mut missing_failure = status("FAILED");
        missing_failure.error_code = None;
        missing_failure.error_message = None;
        assert!(map_status(missing_failure).is_err());
    }
}
