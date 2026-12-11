//! Storage-neutral contracts for runtime-specific Tool execution.
//!
//! This package deliberately has no dependency on Tool Engine, Agent, Registry,
//! SQLite, PostgreSQL, or any RIP application crate. It describes only the
//! immutable request, caller context, cooperative control, execution result,
//! artifacts, and environment returned by an execution adapter.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use serde_json::Value;
use std::fmt;

/// Validated execution budget passed to a Runner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunnerBudget {
    /// Maximum execution duration in milliseconds.
    pub timeout_ms: u64,
    /// Maximum structured output size in bytes.
    pub max_output_bytes: u64,
}

impl RunnerBudget {
    /// Construct a budget, rejecting zero or unbounded values.
    pub fn try_new(timeout_ms: u64, max_output_bytes: u64) -> Result<Self, RunnerContractError> {
        if !(1..=600_000).contains(&timeout_ms) {
            return Err(RunnerContractError::Invalid(
                "timeout_ms must be within 1..=600000".to_string(),
            ));
        }
        if !(256..=67_108_864).contains(&max_output_bytes) {
            return Err(RunnerContractError::Invalid(
                "max_output_bytes must be within 256..=67108864".to_string(),
            ));
        }
        Ok(Self {
            timeout_ms,
            max_output_bytes,
        })
    }
}

/// Immutable, already-validated request for one runtime execution.
#[derive(Debug, Clone, PartialEq)]
pub struct RunnerRequest {
    /// Stable ToolRun identifier assigned by the lifecycle owner.
    pub run_id: String,
    /// Registered tool identifier.
    pub tool_id: String,
    /// Pinned tool version selected during acceptance.
    pub tool_version: String,
    /// Input after schema validation, defaults, and host-side shaping.
    pub task: Value,
    /// Resolved execution budget.
    pub budget: RunnerBudget,
    /// Optional idempotency key forwarded to the worker protocol.
    pub idempotency_key: Option<String>,
}

impl RunnerRequest {
    /// Validate the immutable execution identity and budget.
    pub fn validate(&self) -> Result<(), RunnerContractError> {
        for (name, value) in [
            ("run_id", self.run_id.as_str()),
            ("tool_id", self.tool_id.as_str()),
            ("tool_version", self.tool_version.as_str()),
        ] {
            if value.trim().is_empty() {
                return Err(RunnerContractError::Invalid(format!(
                    "{name} must not be empty"
                )));
            }
        }
        RunnerBudget::try_new(self.budget.timeout_ms, self.budget.max_output_bytes)?;
        if self
            .idempotency_key
            .as_deref()
            .is_some_and(|key| key.trim().is_empty() || key.len() > 256)
        {
            return Err(RunnerContractError::Invalid(
                "idempotency_key must be non-empty and <= 256 bytes when present".to_string(),
            ));
        }
        Ok(())
    }
}

/// Read-only caller and tenancy metadata; contains no database handles.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunnerContext {
    /// Workspace owning the run.
    pub workspace_id: String,
    /// Optional research task correlation.
    pub task_id: Option<String>,
    /// Optional trace correlation.
    pub trace_id: Option<String>,
    /// Optional caller identity.
    pub caller_id: Option<String>,
}

/// A bounded progress update emitted by a Runner.
#[derive(Debug, Clone, PartialEq)]
pub struct RunnerProgress {
    /// Stable phase label such as `starting`, `executing`, or `collecting`.
    pub phase: String,
    /// Optional human-readable progress message.
    pub message: Option<String>,
    /// Optional normalized progress in the inclusive range [0, 1].
    pub fraction: Option<f32>,
}

impl RunnerProgress {
    /// Validate a progress update before forwarding it to the lifecycle owner.
    pub fn validate(&self) -> Result<(), RunnerContractError> {
        if self.phase.trim().is_empty() || self.phase.len() > 80 {
            return Err(RunnerContractError::Invalid(
                "progress phase must be non-empty and <= 80 bytes".to_string(),
            ));
        }
        if self
            .fraction
            .is_some_and(|value| !value.is_finite() || !(0.0..=1.0).contains(&value))
        {
            return Err(RunnerContractError::Invalid(
                "progress fraction must be finite and within [0,1]".to_string(),
            ));
        }
        if self
            .message
            .as_deref()
            .is_some_and(|message| message.len() > 2048)
        {
            return Err(RunnerContractError::Invalid(
                "progress message must be <= 2048 bytes".to_string(),
            ));
        }
        Ok(())
    }
}

/// Error returned by the lifecycle owner's cancellation/progress control.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunControlError {
    /// Human-readable control-plane failure.
    pub message: String,
}

impl fmt::Display for RunControlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "run control error: {}", self.message)
    }
}

impl std::error::Error for RunControlError {}

/// Cooperative control channel supplied by the lifecycle owner.
///
/// Implementations must be fast and non-blocking. A Runner may poll cancellation
/// between protocol reads or process supervision intervals. Progress is advisory;
/// it must never be treated as evidence of successful completion.
pub trait RunControl: Send + Sync {
    /// Whether the owner has requested cooperative cancellation.
    fn cancellation_requested(&self) -> Result<bool, RunControlError>;

    /// Report advisory progress; the default implementation discards it.
    fn report_progress(&self, _progress: RunnerProgress) -> Result<(), RunControlError> {
        Ok(())
    }
}

/// Control implementation that never requests cancellation and ignores progress.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoopRunControl;

impl RunControl for NoopRunControl {
    fn cancellation_requested(&self) -> Result<bool, RunControlError> {
        Ok(false)
    }
}

/// Runtime-level outcome before Engine terminalization and envelope validation.
#[derive(Debug, Clone, PartialEq)]
pub enum RunnerOutcome {
    /// The runtime returned structured output.
    Succeeded {
        /// Structured result payload.
        data: Value,
        /// Whether the runtime satisfied the request from its idempotency cache.
        cached: bool,
        /// Optional runtime usage payload.
        usage: Option<Value>,
    },
    /// The runtime completed with a tool-level error.
    Failed {
        /// Standard Tool Contract error category.
        category: String,
        /// Runtime or worker error code.
        code: Value,
        /// Human-readable diagnostic.
        message: String,
        /// Whether retry may succeed without changing the request.
        retryable: bool,
    },
    /// The runtime enforced the execution budget.
    TimedOut {
        /// Timeout diagnostic.
        message: String,
    },
    /// Cooperative cancellation was observed by the runtime.
    Cancelled {
        /// Cancellation diagnostic.
        message: String,
    },
}

/// Artifact metadata produced by a Runner; Engine remains responsible for registration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerArtifact {
    /// Artifact role: primary, attachment, stdout, stderr, or log.
    pub role: String,
    /// Runtime-local or externally addressable artifact URI.
    pub uri: String,
    /// Lowercase SHA-256 digest of the artifact bytes.
    pub sha256: String,
    /// Exact artifact size in bytes.
    pub size_bytes: u64,
    /// MIME type.
    pub mime_type: String,
    /// Provenance describing how the artifact was produced.
    pub provenance: String,
}

impl RunnerArtifact {
    /// Validate artifact metadata before the Engine persists an ArtifactRef.
    pub fn validate(&self) -> Result<(), RunnerContractError> {
        if !matches!(
            self.role.as_str(),
            "primary" | "attachment" | "stdout" | "stderr" | "log"
        ) {
            return Err(RunnerContractError::Invalid(
                "unsupported artifact role".to_string(),
            ));
        }
        if self.uri.trim().is_empty()
            || self.uri.chars().any(char::is_control)
            || self.mime_type.trim().is_empty()
        {
            return Err(RunnerContractError::Invalid(
                "artifact uri must be non-empty and contain no control characters; mime_type must not be empty".to_string(),
            ));
        }
        if self.size_bytes > i64::MAX as u64 {
            return Err(RunnerContractError::Invalid(
                "artifact size_bytes exceeds the storage signed 64-bit range".to_string(),
            ));
        }
        if self.sha256.len() != 64
            || !self
                .sha256
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(RunnerContractError::Invalid(
                "artifact sha256 must be 64 lowercase hexadecimal characters".to_string(),
            ));
        }
        if self.provenance.trim().is_empty() || self.provenance.len() > 2048 {
            return Err(RunnerContractError::Invalid(
                "artifact provenance must be non-empty and <= 2048 bytes".to_string(),
            ));
        }
        Ok(())
    }
}

/// Runtime environment metadata; no host secrets or raw environment variables.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunnerEnvironment {
    /// Runtime discriminator from the Tool Contract vocabulary.
    pub runtime_type: String,
    /// Optional remote runtime node identifier.
    pub runtime_node_id: Option<String>,
    /// Optional immutable container image digest.
    pub image_digest: Option<String>,
    /// Optional worker protocol version.
    pub worker_protocol_version: Option<String>,
    /// Optional non-secret host fingerprint digest.
    pub host_fingerprint_hash: Option<String>,
}

/// Completed runtime execution; Engine validates output and owns terminalization.
#[derive(Debug, Clone, PartialEq)]
pub struct RunnerExecution {
    /// Runtime outcome, not a terminal ToolRun status.
    pub outcome: RunnerOutcome,
    /// Artifact metadata; no Artifact database writes occur in the Runner.
    pub artifacts: Vec<RunnerArtifact>,
    /// Runtime environment metadata.
    pub environment: RunnerEnvironment,
    /// Wall-clock duration measured by the adapter.
    pub elapsed_ms: u64,
}

/// Infrastructure or preparation failure that prevented a runtime outcome.
#[derive(Debug, Clone, PartialEq)]
pub struct RunnerFailure {
    /// Standard Tool Contract error category.
    pub category: String,
    /// Stable error code.
    pub code: Value,
    /// Human-readable diagnostic.
    pub message: String,
    /// Whether the failure is retryable.
    pub retryable: bool,
    /// Optional terminal summary override.
    pub summary: Option<String>,
}

/// Error raised when a Runner contract value is invalid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunnerContractError {
    /// Invalid identity, budget, progress, or artifact metadata.
    Invalid(String),
}

impl fmt::Display for RunnerContractError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(reason) => write!(f, "invalid runner contract: {reason}"),
        }
    }
}

impl std::error::Error for RunnerContractError {}

/// Storage-neutral runtime execution interface.
///
/// Implementations receive no Engine, Registry, SQL pool, filesystem root, or
/// mutable ToolRun state. They return data and artifact metadata; only the
/// lifecycle owner may validate output schemas, register artifacts, and commit
/// terminal state.
pub trait RunnerV2: Send + Sync {
    /// Execute one immutable request under the supplied cooperative control.
    fn execute(
        &self,
        request: &RunnerRequest,
        context: &RunnerContext,
        control: &dyn RunControl,
    ) -> Result<RunnerExecution, RunnerFailure>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_and_request_validation_are_bounded() {
        assert!(RunnerBudget::try_new(1, 256).is_ok());
        assert!(RunnerBudget::try_new(600_001, 256).is_err());
        assert!(RunnerBudget::try_new(100, 255).is_err());
        let request = RunnerRequest {
            run_id: "rn-1".into(),
            tool_id: "rip.example".into(),
            tool_version: "1.0.0".into(),
            task: serde_json::json!({"ok":true}),
            budget: RunnerBudget::try_new(1000, 1024).unwrap(),
            idempotency_key: None,
        };
        assert!(request.validate().is_ok());
    }

    #[test]
    fn artifact_and_progress_validation_fail_closed() {
        let artifact = RunnerArtifact {
            role: "primary".into(),
            uri: "artifact://one".into(),
            sha256: "a".repeat(64),
            size_bytes: 1,
            mime_type: "application/json".into(),
            provenance: "runner output".into(),
        };
        assert!(artifact.validate().is_ok());
        let mut oversized = artifact.clone();
        oversized.size_bytes = i64::MAX as u64 + 1;
        assert!(oversized.validate().is_err());
        let mut invalid = artifact;
        invalid.sha256 = "A".repeat(64);
        assert!(invalid.validate().is_err());
        assert!(RunnerProgress {
            phase: "executing".into(),
            message: None,
            fraction: Some(f32::NAN),
        }
        .validate()
        .is_err());
    }
}
