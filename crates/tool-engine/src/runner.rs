//! Runner Port: storage-neutral execution contracts plus legacy lifecycle drivers.
//!
//! `RunnerV2` lives in the independent `runner-contracts` package and never
//! receives Engine, Registry, or database handles. The legacy `RunDriver` below
//! remains as a compatibility facade while lifecycle orchestration migrates.

use std::time::Instant;

use domain::ToolRunStatus;

use serde_json::{json, Value};

use crate::adapter::python_worker::{execute_via_engine, AdapterCall, PythonWorkerAdapter};
use crate::adapter::AdapterOutcome;
use crate::mock_runner::MockRunner;
use crate::{DriveOutcome, Engine, EngineError, RunRow, TerminalParts};

pub use runner_contracts::{
    NoopRunControl, RunControl, RunControlError, RunnerArtifact, RunnerBudget, RunnerContext,
    RunnerContractError, RunnerEnvironment, RunnerExecution, RunnerFailure, RunnerOutcome,
    RunnerProgress, RunnerRequest, RunnerV2,
};

/// Drives one accepted QUEUED ToolRun to a terminal result (legacy facade).
///
/// This interface still receives Engine and is retained for compatibility only.
/// New runtime implementations should implement [`RunnerV2`] instead.
pub trait RunDriver: Send + Sync {
    /// Execute the accepted run and return its validated terminal envelope.
    fn drive(&self, engine: &Engine, run_id: &str) -> Result<DriveOutcome, EngineError>;
}

/// Engine-owned lifecycle coordinator for one accepted Runner execution.
///
/// It owns the QUEUED → PREPARING → RUNNING transitions and consumes itself
/// when committing the single terminal transition. Runtime adapters only
/// produce an execution result; they cannot commit ToolRun state themselves.
pub(crate) struct RunnerOrchestrator<'a> {
    engine: &'a Engine,
    row: RunRow,
    started: Instant,
    transcript: Vec<ToolRunStatus>,
}

impl<'a> RunnerOrchestrator<'a> {
    /// Claim a queued run and move it into PREPARING using a status compare-and-set.
    pub(crate) fn begin(engine: &'a Engine, run_id: &str) -> Result<Self, EngineError> {
        let row = engine.load_row(run_id)?;
        if row.status != ToolRunStatus::Queued {
            return Err(EngineError::NotStartable {
                status: row.status,
                run_id: run_id.to_string(),
            });
        }
        engine.advance(
            run_id,
            ToolRunStatus::Queued,
            ToolRunStatus::Preparing,
            false,
        )?;
        Ok(Self {
            engine,
            row,
            started: Instant::now(),
            transcript: vec![ToolRunStatus::Queued, ToolRunStatus::Preparing],
        })
    }

    /// Immutable accepted run projection for host-side request preparation.
    pub(crate) fn row(&self) -> &RunRow {
        &self.row
    }

    /// Mark execution as running after runtime preparation/handshake succeeds.
    pub(crate) fn start_running(&mut self) -> Result<(), EngineError> {
        self.engine.advance(
            &self.row.run_id,
            ToolRunStatus::Preparing,
            ToolRunStatus::Running,
            false,
        )?;
        self.transcript.push(ToolRunStatus::Running);
        Ok(())
    }

    /// Commit exactly one terminal transition and build the validated envelope.
    /// Consuming `self` prevents duplicate terminal callbacks through this coordinator.
    pub(crate) fn terminalize(
        self,
        status: ToolRunStatus,
        parts: TerminalParts,
    ) -> Result<DriveOutcome, EngineError> {
        if !status.is_terminal() {
            return Err(EngineError::Envelope(format!(
                "RunnerOrchestrator cannot terminalize to non-terminal status {status:?}"
            )));
        }
        let current = *self.transcript.last().ok_or_else(|| {
            EngineError::Envelope("RunnerOrchestrator transcript is empty".to_string())
        })?;
        let committed = self
            .engine
            .commit_terminal(&self.row.run_id, current, status)?;
        let mut parts = parts;
        if committed == ToolRunStatus::Cancelled && status == ToolRunStatus::Succeeded {
            parts.result = None;
            parts.summary = None;
            parts.truncated = false;
            parts.cached = false;
            parts.error = Some(crate::envelope::EnvelopeError {
                category: "CANCELLED".to_string(),
                code: json!(-32004),
                message: "completion superseded by an accepted cancellation request".to_string(),
                retryable: false,
                detail_ref: None,
            });
        }
        let mut transcript = self.transcript;
        transcript.push(committed);
        let elapsed_ms = self.started.elapsed().as_millis().min(u64::MAX as u128) as u64;
        let envelope = self
            .engine
            .build_envelope(&self.row, committed, parts, elapsed_ms)?;
        Ok(DriveOutcome {
            envelope,
            transcript,
        })
    }

    /// Execute one `RunnerV2` under the unified lifecycle and commit exactly one
    /// terminal state (E1.2 generic `execute` flow).
    ///
    /// Preconditions: the run is QUEUED (moved to PREPARING by `begin`) or
    /// already RUNNING. Adapter-specific preparation (`ensure_ready`, venv
    /// probing, sandbox setup) still happens in the adapter before this call or
    /// is reported through `RunnerFailure`.
    ///
    /// Postconditions: result/artifact validation, transactional artifact
    /// registration and the terminal CAS happen here — never in the Runner.
    pub(crate) fn execute(
        mut self,
        request: &RunnerRequest,
        control: &dyn RunControl,
        runner: &dyn RunnerV2,
        fallback_runtime_type: &str,
    ) -> Result<DriveOutcome, EngineError> {
        if self.transcript.last() == Some(&ToolRunStatus::Preparing) {
            self.start_running()?;
        }
        if self.transcript.last() != Some(&ToolRunStatus::Running) {
            return Err(EngineError::Envelope(
                "RunnerOrchestrator::execute requires a RUNNING run".to_string(),
            ));
        }
        if request.run_id != self.row.run_id {
            return Err(EngineError::Envelope(format!(
                "RunnerRequest run_id {} does not match orchestrator run {}",
                request.run_id, self.row.run_id
            )));
        }
        let run_id = self.row.run_id.clone();
        let context = self.engine.runner_context(&run_id)?;

        let execution = match RunnerV2::execute(runner, request, &context, control) {
            Ok(execution) => execution,
            Err(failure) => {
                let summary = failure
                    .summary
                    .unwrap_or_else(|| "RunnerV2 preparation failed (INFRA)".to_string());
                return self.terminalize(
                    ToolRunStatus::Failed,
                    TerminalParts {
                        environment: None,
                        result: None,
                        error: Some(crate::envelope::EnvelopeError {
                            category: failure.category,
                            code: failure.code,
                            message: failure.message,
                            retryable: failure.retryable,
                            detail_ref: None,
                        }),
                        summary: Some(summary),
                        artifacts: Vec::new(),
                        truncated: false,
                        cached: false,
                        runtime_type: fallback_runtime_type.to_string(),
                        runtime_node_id: None,
                    },
                );
            }
        };

        let RunnerExecution {
            outcome,
            artifacts: runner_artifacts,
            environment,
            elapsed_ms: _,
        } = execution;
        let runtime_type = if environment.runtime_type.is_empty() {
            fallback_runtime_type.to_string()
        } else {
            environment.runtime_type
        };
        let runtime_node_id = environment.runtime_node_id;

        // Preserve the Runner-reported environment (image digest / host
        // fingerprint / protocol version) in the terminal envelope (E1.9).
        let parts_environment = RunnerEnvironment {
            runtime_type: if runtime_type.is_empty() {
                fallback_runtime_type.to_string()
            } else {
                runtime_type.clone()
            },
            runtime_node_id: runtime_node_id.clone(),
            image_digest: environment.image_digest.clone(),
            worker_protocol_version: environment.worker_protocol_version.clone(),
            host_fingerprint_hash: environment.host_fingerprint_hash.clone(),
        };

        let artifacts = match normalize_runner_artifacts(&run_id, &runner_artifacts) {
            Ok(artifacts) => artifacts,
            Err(message) => {
                return self.terminalize(
                    ToolRunStatus::Failed,
                    TerminalParts {
                        environment: None,
                        result: None,
                        error: Some(crate::envelope::EnvelopeError {
                            category: "EXECUTION".to_string(),
                            code: json!("INVALID_RUNNER_ARTIFACT"),
                            message,
                            retryable: false,
                            detail_ref: None,
                        }),
                        summary: Some("Runner returned invalid artifact metadata".to_string()),
                        artifacts: Vec::new(),
                        truncated: false,
                        cached: false,
                        runtime_type: runtime_type.clone(),
                        runtime_node_id: runtime_node_id.clone(),
                    },
                );
            }
        };
        if let Err(error) = self.engine.insert_artifacts(&run_id, &artifacts) {
            return self.terminalize(
                ToolRunStatus::Failed,
                TerminalParts {
                    environment: None,
                    result: None,
                    error: Some(crate::envelope::EnvelopeError {
                        category: "INFRA".to_string(),
                        code: json!("ARTIFACT_REGISTRATION_FAILED"),
                        message: error.to_string(),
                        retryable: true,
                        detail_ref: None,
                    }),
                    summary: Some(
                        "artifact batch registration failed; batch rolled back".to_string(),
                    ),
                    artifacts: Vec::new(),
                    truncated: false,
                    cached: false,
                    runtime_type,
                    runtime_node_id,
                },
            );
        }

        match outcome {
            RunnerOutcome::Succeeded {
                data,
                cached,
                usage: _,
            } => {
                let tool_label = format!("{} v{}", self.row.tool_id, self.row.tool_version);
                let (_, output_schema) = self
                    .engine
                    .registry()
                    .schemas(&self.row.tool_id, Some(&self.row.tool_version))?;
                if let Err(error) =
                    tool_registry::jsonschema_lite::validate_instance(&output_schema, &data)
                {
                    return self.terminalize(
                        ToolRunStatus::Failed,
                        TerminalParts {
                            environment: Some(parts_environment.clone()),
                            result: None,
                            error: Some(crate::envelope::EnvelopeError {
                                category: "EXECUTION".to_string(),
                                code: json!(-32006),
                                message: format!("structured result failed output_schema: {error}"),
                                retryable: false,
                                detail_ref: None,
                            }),
                            summary: Some(format!("结构化结果校验失败: {error}")),
                            artifacts,
                            truncated: false,
                            cached: false,
                            runtime_type,
                            runtime_node_id,
                        },
                    );
                }
                self.terminalize(
                    ToolRunStatus::Succeeded,
                    TerminalParts {
                        environment: Some(parts_environment.clone()),
                        result: Some(data),
                        error: None,
                        summary: Some(format!("{tool_label} 执行成功")),
                        artifacts,
                        truncated: false,
                        cached,
                        runtime_type,
                        runtime_node_id,
                    },
                )
            }
            RunnerOutcome::Failed {
                category,
                code,
                message,
                retryable,
            } => {
                let summary = format!("{category}: {message}");
                self.terminalize(
                    ToolRunStatus::Failed,
                    TerminalParts {
                        environment: Some(parts_environment.clone()),
                        result: None,
                        error: Some(crate::envelope::EnvelopeError {
                            category,
                            code,
                            message,
                            retryable,
                            detail_ref: None,
                        }),
                        summary: Some(summary),
                        artifacts,
                        truncated: false,
                        cached: false,
                        runtime_type,
                        runtime_node_id,
                    },
                )
            }
            RunnerOutcome::TimedOut { message } => self.terminalize(
                ToolRunStatus::TimedOut,
                TerminalParts {
                    environment: Some(parts_environment.clone()),
                    result: None,
                    error: Some(crate::envelope::EnvelopeError {
                        category: "TIMEOUT".to_string(),
                        code: json!(-32002),
                        message,
                        retryable: true,
                        detail_ref: None,
                    }),
                    summary: Some("执行预算耗尽（TIMED_OUT）".to_string()),
                    artifacts,
                    truncated: false,
                    cached: false,
                    runtime_type,
                    runtime_node_id,
                },
            ),
            RunnerOutcome::Cancelled { message } => self.terminalize(
                ToolRunStatus::Cancelled,
                TerminalParts {
                    environment: Some(parts_environment.clone()),
                    result: None,
                    error: Some(crate::envelope::EnvelopeError {
                        category: "CANCELLED".to_string(),
                        code: json!(-32004),
                        message,
                        retryable: false,
                        detail_ref: None,
                    }),
                    summary: Some("已按协作式取消终止".to_string()),
                    artifacts,
                    truncated: false,
                    cached: false,
                    runtime_type,
                    runtime_node_id,
                },
            ),
        }
    }
}

/// Validate Runner artifact metadata and map it to envelope artifacts with
/// deterministic, run-scoped IDs. Duplicate IDs and invalid metadata reject the
/// whole batch before any database write happens.
fn normalize_runner_artifacts(
    run_id: &str,
    artifacts: &[RunnerArtifact],
) -> Result<Vec<crate::envelope::EnvelopeArtifact>, String> {
    let mut seen = std::collections::HashSet::new();
    let mut normalized = Vec::with_capacity(artifacts.len());
    for (index, artifact) in artifacts.iter().enumerate() {
        artifact.validate().map_err(|error| error.to_string())?;
        let artifact_id = format!("art-{run_id}-runner-{index}");
        domain::ArtifactId::try_new(artifact_id.clone()).map_err(|error| error.to_string())?;
        if !seen.insert(artifact_id.clone()) {
            return Err(format!("duplicate runner artifact id {artifact_id}"));
        }
        normalized.push(crate::envelope::EnvelopeArtifact {
            artifact_id,
            role: artifact.role.clone(),
            uri: artifact.uri.clone(),
            sha256: artifact.sha256.clone(),
            size_bytes: artifact.size_bytes,
            mime_type: artifact.mime_type.clone(),
            provenance: artifact.provenance.clone(),
        });
    }
    Ok(normalized)
}

/// Deterministic Mock Runner driver for contract tests and local harnesses.
pub struct MockDriver {
    /// Injected terminal behavior and lifecycle fault controls.
    pub runner: MockRunner,
}

impl MockDriver {
    /// Construct a normal successful mock driver.
    pub fn succeed(result: Value, summary: impl Into<String>) -> Self {
        Self {
            runner: MockRunner::succeed(result, summary),
        }
    }
}

impl RunDriver for MockDriver {
    fn drive(&self, engine: &Engine, run_id: &str) -> Result<DriveOutcome, EngineError> {
        engine.drive(run_id, &self.runner)
    }
}

/// Host python_worker driver; adapter configuration is supplied by the caller.
pub struct PythonWorkerDriver {
    /// Configured worker process adapter.
    pub adapter: PythonWorkerAdapter,
}

impl RunDriver for PythonWorkerDriver {
    fn drive(&self, engine: &Engine, run_id: &str) -> Result<DriveOutcome, EngineError> {
        execute_via_engine(AdapterCall {
            engine,
            run_id,
            adapter: &self.adapter,
            cancel_after: None,
        })
    }
}

/// Standalone Python Worker implementation of the storage-neutral Runner v2 port.
pub struct PythonWorkerRunner {
    /// Configured worker process adapter.
    pub adapter: PythonWorkerAdapter,
}

impl RunnerV2 for PythonWorkerAdapter {
    fn execute(
        &self,
        request: &RunnerRequest,
        _context: &RunnerContext,
        control: &dyn RunControl,
    ) -> Result<RunnerExecution, RunnerFailure> {
        request.validate().map_err(|error| RunnerFailure {
            category: "VALIDATION".to_string(),
            code: json!("INVALID_RUNNER_REQUEST"),
            message: error.to_string(),
            retryable: false,
            summary: None,
        })?;

        let started = Instant::now();
        let outcome = self
            .execute_with_control(
                &request.task,
                request.budget.timeout_ms,
                request.budget.max_output_bytes,
                request.idempotency_key.as_deref(),
                control,
            )
            .map_err(|failure| match failure.envelope_override {
                Some(override_shape) => RunnerFailure {
                    category: override_shape.category.clone(),
                    code: override_shape.code.clone(),
                    message: override_shape.message.clone(),
                    retryable: override_shape.retryable,
                    summary: Some(override_shape.summary.clone()),
                },
                None => RunnerFailure {
                    category: "INFRA".to_string(),
                    code: json!("WORKER_ADAPTER_FAILURE"),
                    message: failure.message,
                    retryable: true,
                    summary: Some("Python Worker adapter failed".to_string()),
                },
            })?;

        let outcome = match outcome {
            AdapterOutcome::Succeeded {
                data,
                cached,
                usage,
            } => RunnerOutcome::Succeeded {
                data,
                cached,
                usage,
            },
            AdapterOutcome::Failed {
                category,
                code: _,
                message,
                retryable: _,
            } if category == "CANCELLED" => RunnerOutcome::Cancelled { message },
            AdapterOutcome::Failed {
                category,
                code,
                message,
                retryable,
            } => RunnerOutcome::Failed {
                category,
                code,
                message,
                retryable,
            },
            AdapterOutcome::TimedOut { message } => RunnerOutcome::TimedOut { message },
            AdapterOutcome::Cancelled { message } => RunnerOutcome::Cancelled { message },
        };

        Ok(RunnerExecution {
            outcome,
            artifacts: Vec::new(),
            environment: RunnerEnvironment {
                runtime_type: "python_worker".to_string(),
                runtime_node_id: Some("host-cachyos".to_string()),
                worker_protocol_version: Some("1".to_string()),
                ..RunnerEnvironment::default()
            },
            elapsed_ms: started.elapsed().as_millis().min(u64::MAX as u128) as u64,
        })
    }
}

impl RunnerV2 for PythonWorkerRunner {
    fn execute(
        &self,
        request: &RunnerRequest,
        context: &RunnerContext,
        control: &dyn RunControl,
    ) -> Result<RunnerExecution, RunnerFailure> {
        RunnerV2::execute(&self.adapter, request, context, control)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct ConsumerRunner;

    impl RunnerV2 for ConsumerRunner {
        fn execute(
            &self,
            request: &RunnerRequest,
            _context: &RunnerContext,
            _control: &dyn RunControl,
        ) -> Result<RunnerExecution, RunnerFailure> {
            request.validate().map_err(|error| RunnerFailure {
                category: "VALIDATION".into(),
                code: json!("INVALID"),
                message: error.to_string(),
                retryable: false,
                summary: None,
            })?;
            Ok(RunnerExecution {
                outcome: RunnerOutcome::Succeeded {
                    data: request.task.clone(),
                    cached: false,
                    usage: None,
                },
                artifacts: Vec::new(),
                environment: RunnerEnvironment {
                    runtime_type: "external_test".into(),
                    ..RunnerEnvironment::default()
                },
                elapsed_ms: 0,
            })
        }
    }

    #[test]
    fn runner_v2_is_implementable_without_engine_or_database_types() {
        let request = RunnerRequest {
            run_id: "rn-contract-test".into(),
            tool_id: "example.test".into(),
            tool_version: "1.0.0".into(),
            task: json!({"hello":"world"}),
            budget: RunnerBudget::try_new(1000, 4096).unwrap(),
            idempotency_key: None,
        };
        let result = ConsumerRunner
            .execute(&request, &RunnerContext::default(), &NoopRunControl)
            .unwrap();
        assert!(matches!(result.outcome, RunnerOutcome::Succeeded { .. }));
    }
}
