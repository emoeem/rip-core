//! Typed durable Ingestion Job contract, aligned with the existing PostgreSQL
//! knowledge_ingestions protocol.

use serde_json::Value;

use domain::ids::{RunId, TraceId};

use crate::error::ContractError;
use crate::knowledge_store_v2::WorkspaceId;

/// Maximum idempotency-key length in bytes.
pub const IDEMPOTENCY_KEY_MAX_LEN: usize = 256;
/// Maximum requester identifier length in bytes.
pub const REQUESTER_MAX_LEN: usize = 200;

/// Durable ingestion job identifier (`ing-` prefix).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct IngestionJobId(String);

impl IngestionJobId {
    /// Validate and construct an ingestion job identifier.
    pub fn try_new(value: impl Into<String>) -> Result<Self, ContractError> {
        let value = value.into();
        let suffix = value.strip_prefix("ing-").unwrap_or_default();
        if suffix.is_empty()
            || value.len() > 200
            || !suffix
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        {
            return Err(ContractError::Invalid {
                module: "ingestion-v2",
                reason: "job_id must use ing- prefix and a bounded ASCII suffix".to_string(),
            });
        }
        Ok(Self(value))
    }

    /// Borrow the stable identifier.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Caller-provided idempotency key, unique within one workspace.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct IdempotencyKey(String);

impl IdempotencyKey {
    /// Validate and construct an idempotency key.
    pub fn try_new(value: impl Into<String>) -> Result<Self, ContractError> {
        let value = value.into();
        if value.trim().is_empty() || value.len() > IDEMPOTENCY_KEY_MAX_LEN {
            return Err(ContractError::Invalid {
                module: "ingestion-v2",
                reason: format!(
                    "idempotency_key must be non-empty and <= {IDEMPOTENCY_KEY_MAX_LEN} bytes"
                ),
            });
        }
        Ok(Self(value))
    }

    /// Borrow the key.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Source authority reference. Raw source bodies are not copied into the job row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IngestionSourceRef {
    /// Previously stored and validated Research Report IR.
    ResearchReport {
        /// `rep-` report identifier.
        report_id: String,
    },
    /// Immutable parsed Document revision.
    DocumentRevision {
        /// `doc-` document identifier.
        document_id: String,
        /// `drev-` revision identifier.
        revision_id: String,
    },
}

impl IngestionSourceRef {
    /// Validate source identifiers before any database access.
    pub fn validate(&self) -> Result<(), ContractError> {
        let valid = |value: &str, prefix: &str| {
            let suffix = value.strip_prefix(prefix).unwrap_or_default();
            !suffix.is_empty()
                && value.len() <= 200
                && suffix
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        };
        let ok = match self {
            Self::ResearchReport { report_id } => valid(report_id, "rep-"),
            Self::DocumentRevision {
                document_id,
                revision_id,
            } => valid(document_id, "doc-") && valid(revision_id, "drev-"),
        };
        if ok {
            Ok(())
        } else {
            Err(ContractError::Invalid {
                module: "ingestion-v2",
                reason: "source reference has an invalid identifier or prefix".to_string(),
            })
        }
    }
}

/// Typed durable job submission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestionJobRequest {
    /// Workspace owning the job and idempotency key.
    pub workspace_id: WorkspaceId,
    /// Idempotency key, unique within workspace.
    pub idempotency_key: IdempotencyKey,
    /// Authoritative source reference.
    pub source: IngestionSourceRef,
    /// Requesting user or service.
    pub requester: String,
    /// Optional existing ToolRun correlation.
    pub run_id: Option<RunId>,
    /// Optional trace correlation.
    pub trace_id: Option<TraceId>,
}

impl IngestionJobRequest {
    /// Validate all request fields before persistence or source lookup.
    pub fn validate(&self) -> Result<(), ContractError> {
        self.source.validate()?;
        if self.requester.trim().is_empty() || self.requester.len() > REQUESTER_MAX_LEN {
            return Err(ContractError::Invalid {
                module: "ingestion-v2",
                reason: format!("requester must be non-empty and <= {REQUESTER_MAX_LEN} bytes"),
            });
        }
        Ok(())
    }
}

/// Durable job lifecycle, matching the persisted knowledge_ingestions state vocabulary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestionJobState {
    /// Persisted, waiting for a worker claim.
    Pending,
    /// Claimed by a worker; lease may be reclaimed after expiry.
    Processing,
    /// Processing finished with candidates awaiting human review.
    ReviewPending,
    /// Processing finished with no review queue work.
    Completed,
    /// Processing failed; explicit retry may claim it again.
    Failed,
}

impl IngestionJobState {
    /// Persisted uppercase state word.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "PENDING",
            Self::Processing => "PROCESSING",
            Self::ReviewPending => "REVIEW_PENDING",
            Self::Completed => "COMPLETED",
            Self::Failed => "FAILED",
        }
    }

    /// Parse a persisted state word, rejecting unknown states.
    pub fn parse(value: &str) -> Result<Self, ContractError> {
        match value {
            "PENDING" => Ok(Self::Pending),
            "PROCESSING" => Ok(Self::Processing),
            "REVIEW_PENDING" => Ok(Self::ReviewPending),
            "COMPLETED" => Ok(Self::Completed),
            "FAILED" => Ok(Self::Failed),
            other => Err(ContractError::Invalid {
                module: "ingestion-v2",
                reason: format!("unknown persisted job state {other:?}"),
            }),
        }
    }
}

/// Source discriminator persisted with a job snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestionSourceKind {
    /// Stored research report.
    ResearchReport,
    /// Immutable document revision.
    DocumentRevision,
}

/// Failure details from a terminal FAILED job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestionFailure {
    /// Stable machine-readable error code.
    pub code: String,
    /// Bounded human-readable diagnostic.
    pub message: String,
}

/// Durable ingestion status snapshot.
#[derive(Debug, Clone)]
pub struct IngestionJobSnapshot {
    /// Stable job ID.
    pub job_id: IngestionJobId,
    /// Owning workspace.
    pub workspace_id: WorkspaceId,
    /// Source kind.
    pub source_kind: IngestionSourceKind,
    /// Source reference (`rep-` report ID or `drev-` revision ID).
    pub source_ref: String,
    /// Current durable lifecycle state.
    pub state: IngestionJobState,
    /// Number of successful processing claims, not submit attempts.
    pub attempt_count: u32,
    /// Result envelope after processing completes.
    pub result: Option<Value>,
    /// Failure details when state is Failed.
    pub failure: Option<IngestionFailure>,
    /// Creation timestamp as database text.
    pub created_at: String,
    /// Last update timestamp as database text.
    pub updated_at: String,
}

impl IngestionJobSnapshot {
    /// Validate state/result/failure consistency on the adapter boundary.
    pub fn validate(&self) -> Result<(), ContractError> {
        if self.source_ref.trim().is_empty()
            || self.created_at.trim().is_empty()
            || self.updated_at.trim().is_empty()
        {
            return Err(ContractError::Invalid {
                module: "ingestion-v2",
                reason: "job snapshot source_ref and timestamps must be non-empty".to_string(),
            });
        }
        let expected_prefix = match self.source_kind {
            IngestionSourceKind::ResearchReport => "rep-",
            IngestionSourceKind::DocumentRevision => "drev-",
        };
        let suffix = self
            .source_ref
            .strip_prefix(expected_prefix)
            .unwrap_or_default();
        if suffix.is_empty()
            || self.source_ref.len() > 200
            || !suffix
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        {
            return Err(ContractError::Invalid {
                module: "ingestion-v2",
                reason: format!("source_ref must match {expected_prefix:?} identifier shape"),
            });
        }
        if self.state != IngestionJobState::Pending && self.attempt_count == 0 {
            return Err(ContractError::Invalid {
                module: "ingestion-v2",
                reason: "claimed or terminal job must have attempt_count >= 1".to_string(),
            });
        }
        match self.state {
            IngestionJobState::Failed if self.failure.is_none() => Err(ContractError::Invalid {
                module: "ingestion-v2",
                reason: "FAILED job must include failure details".to_string(),
            }),
            IngestionJobState::Failed if self.result.is_some() => Err(ContractError::Invalid {
                module: "ingestion-v2",
                reason: "FAILED job must not expose a success result".to_string(),
            }),
            IngestionJobState::ReviewPending | IngestionJobState::Completed
                if self.result.is_none() =>
            {
                Err(ContractError::Invalid {
                    module: "ingestion-v2",
                    reason: "completed job must include a result envelope".to_string(),
                })
            }
            IngestionJobState::Pending | IngestionJobState::Processing if self.result.is_some() => {
                Err(ContractError::Invalid {
                    module: "ingestion-v2",
                    reason: "uncompleted job must not expose a result envelope".to_string(),
                })
            }
            state if state != IngestionJobState::Failed && self.failure.is_some() => {
                Err(ContractError::Invalid {
                    module: "ingestion-v2",
                    reason: "non-failed job must not include failure details".to_string(),
                })
            }
            _ => Ok(()),
        }
    }
}

/// Durable Ingestion Engine v2 port.
///
/// Same workspace/key + same request returns the existing job. Reusing a key
/// with different request content is a conflict. Retry is idempotent: it claims
/// PENDING/FAILED jobs or expired PROCESSING leases, and otherwise returns the
/// current state. There is deliberately no cancel method until the persistence
/// model has a cancellation state and a safe in-flight cancellation protocol.
pub trait IngestionEngineV2: Send + Sync {
    /// Persist and process (or replay) one idempotent ingestion request.
    fn submit(&self, request: &IngestionJobRequest) -> Result<IngestionJobSnapshot, ContractError>;

    /// Read one job only within the supplied workspace.
    fn status(
        &self,
        workspace: &WorkspaceId,
        job_id: &IngestionJobId,
    ) -> Result<IngestionJobSnapshot, ContractError>;

    /// Retry a failed job or reclaim an expired processing lease.
    fn retry(
        &self,
        workspace: &WorkspaceId,
        job_id: &IngestionJobId,
    ) -> Result<IngestionJobSnapshot, ContractError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> IngestionJobRequest {
        IngestionJobRequest {
            workspace_id: WorkspaceId::try_new("workspace-a").unwrap(),
            idempotency_key: IdempotencyKey::try_new("ingest:report:1").unwrap(),
            source: IngestionSourceRef::ResearchReport {
                report_id: "rep-123".to_string(),
            },
            requester: "agent-1".to_string(),
            run_id: None,
            trace_id: None,
        }
    }

    #[test]
    fn request_validation_is_fail_closed_before_database_access() {
        assert!(request().validate().is_ok());
        let mut bad = request();
        bad.requester = " ".to_string();
        assert!(bad.validate().is_err());
        let mut bad = request();
        bad.source = IngestionSourceRef::ResearchReport {
            report_id: "report-123".to_string(),
        };
        assert!(bad.validate().is_err());
        assert!(IngestionJobId::try_new("bad-id").is_err());
        assert!(IdempotencyKey::try_new(" ").is_err());
    }

    #[test]
    fn persisted_state_vocabulary_is_exact_and_unknown_values_fail_closed() {
        for state in [
            IngestionJobState::Pending,
            IngestionJobState::Processing,
            IngestionJobState::ReviewPending,
            IngestionJobState::Completed,
            IngestionJobState::Failed,
        ] {
            assert_eq!(IngestionJobState::parse(state.as_str()).unwrap(), state);
        }
        assert!(IngestionJobState::parse("CANCELLED").is_err());
    }
}
