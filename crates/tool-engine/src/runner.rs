//! Runner Port: storage-neutral execution contracts plus legacy lifecycle drivers.
//!
//! `RunnerV2` lives in the independent `runner-contracts` package and never
//! receives Engine, Registry, or database handles. The legacy `RunDriver` below
//! remains as a compatibility facade while lifecycle orchestration migrates.

use std::sync::Arc;
use std::time::Instant;

use domain::ToolRunStatus;

use serde_json::{json, Value};

use crate::adapter::python_worker::{execute_via_engine, AdapterCall, PythonWorkerAdapter};
use crate::adapter::AdapterOutcome;
use crate::adapter::{execute_container_via_engine, execute_native_rust_via_engine};
use crate::adapter::{
    ContainerCall, NativeRustAdapter, NativeRustCall, NetworkPlan, PodmanHostAdapter,
};
use crate::capability::CapabilityProvider;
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

// ---------------------------------------------------------------------------
// 存储中立 RunnerV2 的 native_rust / podman_host 视图。
//
// 两个 adapter 的既有链路（`execute_native_rust_via_engine` /
// `execute_container_via_engine`）都要 `&Engine` 做取消轮询、预算读取与
// PREPARING/RUNNING/终态推进，而 `RunnerV2::execute` 的签名是存储中立的。
// 这里不重构 1885/1173 行的 adapter，只加一层把 `(Engine, run_id)` 在构造期
// 钉死的包装：Port 仍是唯一入口，链路的签名与内部逻辑一字未改。
// ---------------------------------------------------------------------------

/// `request.validate()` 的 Port 级前置校验（两个包装共用同一判据）。
fn validate_runner_request(request: &RunnerRequest) -> Result<(), RunnerFailure> {
    request.validate().map_err(|error| RunnerFailure {
        category: "VALIDATION".to_string(),
        code: json!("INVALID_RUNNER_REQUEST"),
        message: error.to_string(),
        retryable: false,
        summary: None,
    })
}

/// 包装期钉死的 run 与请求里的 run 必须一致，否则是「请求说 A、执行 B」。
fn ensure_bound_run(request: &RunnerRequest, bound_run_id: &str) -> Result<(), RunnerFailure> {
    if request.run_id == bound_run_id {
        return Ok(());
    }
    Err(RunnerFailure {
        category: "VALIDATION".to_string(),
        code: json!("RUN_ID_MISMATCH"),
        message: format!(
            "request run_id {:?} does not match the bound run {:?}",
            request.run_id, bound_run_id
        ),
        retryable: false,
        summary: None,
    })
}

/// `Instant` → `elapsed_ms`（饱和到 u64）。
fn elapsed_millis(started: Instant) -> u64 {
    started.elapsed().as_millis().min(u64::MAX as u128) as u64
}

/// `EngineError` → `RunnerFailure`。九个变体逐一显式映射，不留 `_ =>` 兜底：
/// 新增变体时必须在这里表态，不允许静默归入 INFRA。
fn map_engine_error(error: EngineError) -> RunnerFailure {
    match error {
        EngineError::Rejected(rejection) => RunnerFailure {
            category: "VALIDATION".to_string(),
            code: json!("SUBMISSION_REJECTED"),
            message: format!("submission rejected (D-TC-05): {}", rejection.reason()),
            retryable: false,
            summary: None,
        },
        EngineError::NotFound(run_id) => RunnerFailure {
            category: "INFRA".to_string(),
            code: json!("RUN_NOT_FOUND"),
            message: format!("run {run_id:?} not found"),
            retryable: false,
            summary: None,
        },
        EngineError::InvalidTransition { from, to } => RunnerFailure {
            category: "INFRA".to_string(),
            code: json!("ILLEGAL_TRANSITION"),
            message: format!(
                "illegal transition {from:?} -> {to:?} (TOOL-CONTRACT 3.2)"
            ),
            retryable: false,
            summary: None,
        },
        EngineError::NotStartable { status, run_id } => RunnerFailure {
            category: "INFRA".to_string(),
            code: json!("RUN_NOT_STARTABLE"),
            message: format!("run {run_id} not startable in state {status:?}"),
            retryable: false,
            summary: None,
        },
        EngineError::Stuck(reason) => RunnerFailure {
            category: "INFRA".to_string(),
            code: json!("RUNNER_STUCK"),
            message: format!("runner stuck: {reason}"),
            retryable: false,
            summary: None,
        },
        EngineError::NotRunning { status, run_id } => RunnerFailure {
            category: "INFRA".to_string(),
            code: json!("RUN_NOT_RUNNING"),
            message: format!("run {run_id} is {status:?}; progress is only accepted while RUNNING"),
            retryable: false,
            summary: None,
        },
        EngineError::ProgressRateLimited {
            run_id,
            last_recorded_at_ms,
            min_interval_ms,
        } => RunnerFailure {
            category: "INFRA".to_string(),
            code: json!("PROGRESS_RATE_LIMITED"),
            message: format!(
                "progress for run {run_id} rate limited (last at {last_recorded_at_ms}ms, min interval {min_interval_ms}ms)"
            ),
            retryable: true,
            summary: None,
        },
        EngineError::Envelope(reason) => RunnerFailure {
            category: "INFRA".to_string(),
            code: json!("ENVELOPE_INVALID"),
            message: format!("envelope error: {reason}"),
            retryable: false,
            summary: None,
        },
        EngineError::Storage(reason) => RunnerFailure {
            category: "INFRA".to_string(),
            code: json!("STORAGE_FAILURE"),
            message: format!("storage error: {reason}"),
            retryable: true,
            summary: None,
        },
    }
}

/// 信封里的 usage 投影成 RunnerOutcome 的 usage 载荷（Succeeded 分支用）。
fn usage_payload(usage: &crate::envelope::Usage) -> Value {
    json!({
        "elapsed_ms": usage.elapsed_ms,
        "output_bytes": usage.output_bytes,
        "truncated": usage.truncated,
        "cpu_ms": usage.cpu_ms,
        "max_rss_bytes": usage.max_rss_bytes,
    })
}

/// `DriveOutcome` → `(RunnerOutcome, artifacts, environment)`。
///
/// 八个终态/非终态变体逐一显式分支：非终态出现说明链路在没 terminalize 的
/// 情况下把控制权交回来了，那是 INFRA 级不变量破坏，不伪装成成功。
fn map_drive_outcome(
    outcome: DriveOutcome,
) -> Result<(RunnerOutcome, Vec<RunnerArtifact>, RunnerEnvironment), RunnerFailure> {
    let DriveOutcome { envelope, .. } = outcome;

    let artifacts: Vec<RunnerArtifact> = envelope
        .artifacts
        .iter()
        .map(|artifact| RunnerArtifact {
            role: artifact.role.clone(),
            uri: artifact.uri.clone(),
            sha256: artifact.sha256.clone(),
            size_bytes: artifact.size_bytes,
            mime_type: artifact.mime_type.clone(),
            provenance: artifact.provenance.clone(),
        })
        .collect();

    let environment = RunnerEnvironment {
        runtime_type: envelope.environment.runtime_type.clone(),
        runtime_node_id: envelope.environment.runtime_node_id.clone(),
        image_digest: envelope.environment.image_digest.clone(),
        worker_protocol_version: envelope.environment.worker_protocol_version.clone(),
        host_fingerprint_hash: envelope.environment.host_fingerprint_hash.clone(),
    };

    let runner_outcome = match envelope.status {
        ToolRunStatus::Succeeded => RunnerOutcome::Succeeded {
            data: envelope.result.clone().unwrap_or(Value::Null),
            cached: envelope.replay.cached,
            usage: Some(usage_payload(&envelope.usage)),
        },
        ToolRunStatus::Failed => match envelope.error.as_ref() {
            Some(error) => RunnerOutcome::Failed {
                category: error.category.clone(),
                code: error.code.clone(),
                message: error.message.clone(),
                retryable: error.retryable,
            },
            None => {
                return Err(RunnerFailure {
                    category: "INFRA".to_string(),
                    code: json!("ENVELOPE_MISSING_ERROR"),
                    message: "FAILED envelope carried no error object".to_string(),
                    retryable: false,
                    summary: None,
                })
            }
        },
        ToolRunStatus::TimedOut => RunnerOutcome::TimedOut {
            message: envelope
                .error
                .as_ref()
                .map(|error| error.message.clone())
                .or_else(|| envelope.summary.clone())
                .unwrap_or_else(|| "execution budget exceeded".to_string()),
        },
        ToolRunStatus::Cancelled => RunnerOutcome::Cancelled {
            message: envelope
                .error
                .as_ref()
                .map(|error| error.message.clone())
                .or_else(|| envelope.summary.clone())
                .unwrap_or_else(|| "cooperative cancellation observed".to_string()),
        },
        // 非终态：四条分支各自表态，不合并、不兜底。
        ToolRunStatus::Queued => {
            return Err(non_terminal_failure("QUEUED"));
        }
        ToolRunStatus::WaitingForRunner => {
            return Err(non_terminal_failure("WAITING_FOR_RUNNER"));
        }
        ToolRunStatus::Preparing => {
            return Err(non_terminal_failure("PREPARING"));
        }
        ToolRunStatus::Running => {
            return Err(non_terminal_failure("RUNNING"));
        }
    };

    Ok((runner_outcome, artifacts, environment))
}

/// 非终态信封的统一上报（每个非终态变体各自调用一次，保持分支显式）。
fn non_terminal_failure(status: &str) -> RunnerFailure {
    RunnerFailure {
        category: "INFRA".to_string(),
        code: json!("NON_TERMINAL_DRIVE_OUTCOME"),
        message: format!("drive returned a non-terminal envelope in state {status}"),
        retryable: false,
        summary: None,
    }
}

/// 把一个 `(Engine, RunId, Manifest)` 绑到 native_rust adapter 上的 RunnerV2 视图。
///
/// 存在原因：`RunnerV2` 是存储中立的（签名里没有 Engine），但 native_rust 的
/// 既有链路需要 Engine 做取消轮询与状态推进。这个类型把「哪一次 run」钉死在
/// 构造期，让 `execute` 的签名保持中立——Port 仍是唯一入口。
///
/// 被包装的 run 必须已在本 Engine 上受理（QUEUED）：链路自己完成
/// QUEUED→PREPARING→RUNNING→终态，调用方不要再套 [`Engine::run_runner`]
/// （那会二次 begin 并撞 `NotStartable`）。
#[derive(Clone)]
pub struct NativeRustRunner {
    /// 已配置的 native_rust adapter。
    pub adapter: NativeRustAdapter,
    /// 受理本次 run 的引擎（取消轮询与状态推进的唯一来源）。
    pub engine: Engine,
    /// 已受理（QUEUED）的 run id。
    pub run_id: String,
    /// 工具 Manifest（runtime/resources/secrets 面由此读取）。
    pub manifest: Value,
    /// Capability Provider（Manifest 带 capability_ref 时必传）。
    pub capability: Option<Arc<dyn CapabilityProvider>>,
}

impl RunnerV2 for NativeRustRunner {
    fn execute(
        &self,
        request: &RunnerRequest,
        _context: &RunnerContext,
        _control: &dyn RunControl,
    ) -> Result<RunnerExecution, RunnerFailure> {
        validate_runner_request(request)?;
        ensure_bound_run(request, &self.run_id)?;

        let started = Instant::now();
        let outcome = execute_native_rust_via_engine(NativeRustCall {
            engine: &self.engine,
            run_id: &self.run_id,
            adapter: &self.adapter,
            manifest: &self.manifest,
            capability: self.capability.as_deref(),
        })
        .map_err(map_engine_error)?;

        let (outcome, artifacts, environment) = map_drive_outcome(outcome)?;
        Ok(RunnerExecution {
            outcome,
            artifacts,
            environment,
            elapsed_ms: elapsed_millis(started),
        })
    }
}

/// 把一个 `(Engine, RunId, Manifest)` 绑到 podman_host adapter 上的 RunnerV2 视图。
///
/// 与 [`NativeRustRunner`] 同构；容器面额外需要镜像引用、入口命令、工具族
/// （族内并发闸键）与网络计划，这些在构造期由 [`PodmanRunner::from_manifest`]
/// 从 Manifest 读一次，执行期不再回查 Registry。
#[derive(Clone)]
pub struct PodmanRunner {
    /// 已配置的 podman_host adapter。
    pub adapter: PodmanHostAdapter,
    /// 受理本次 run 的引擎（取消轮询与状态推进的唯一来源）。
    pub engine: Engine,
    /// 已受理（QUEUED）的 run id。
    pub run_id: String,
    /// 工具 Manifest（runtime/network/family 面由此读取）。
    pub manifest: Value,
    /// 镜像引用（`name@sha256:<64hex>`，来自 Manifest `runtime.image`）。
    pub image: String,
    /// 入口命令（Manifest `runtime.entrypoint`）。
    pub entrypoint: Vec<String>,
    /// 工具族（Manifest `family`；每工具族并发闸的键）。
    pub family: String,
    /// 网络计划（Manifest `network.mode` 的执行面）。
    pub network: NetworkPlan,
    /// caller 归属（`None` = legacy 直通路径）。
    pub caller: Option<String>,
    /// caller 顶层帽（`None` = 不限）。
    pub caller_cap: Option<usize>,
}

impl PodmanRunner {
    /// 从 Manifest 读出容器面所需的四个字段（镜像/入口/族/网络）。
    ///
    /// 与派发面（`mcp-server::dispatch`）同一读法：缺 `runtime.image` 或
    /// `runtime.entrypoint` 直接报错，不猜默认值——猜错会以错误镜像执行。
    pub fn from_manifest(
        engine: Engine,
        run_id: impl Into<String>,
        adapter: PodmanHostAdapter,
        manifest: Value,
    ) -> Result<Self, RunnerFailure> {
        let runtime = manifest.get("runtime").ok_or_else(|| RunnerFailure {
            category: "VALIDATION".to_string(),
            code: json!("MANIFEST_MISSING_RUNTIME"),
            message: "manifest has no runtime object".to_string(),
            retryable: false,
            summary: None,
        })?;
        let image = runtime
            .get("image")
            .and_then(Value::as_str)
            .ok_or_else(|| RunnerFailure {
                category: "VALIDATION".to_string(),
                code: json!("MANIFEST_MISSING_IMAGE"),
                message: "manifest runtime.image is required for podman_host".to_string(),
                retryable: false,
                summary: None,
            })?
            .to_string();
        let entrypoint: Vec<String> = runtime
            .get("entrypoint")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        if entrypoint.is_empty() {
            return Err(RunnerFailure {
                category: "VALIDATION".to_string(),
                code: json!("MANIFEST_MISSING_ENTRYPOINT"),
                message: "manifest runtime.entrypoint must be a non-empty string array".to_string(),
                retryable: false,
                summary: None,
            });
        }
        let family = manifest
            .get("family")
            .and_then(Value::as_str)
            .unwrap_or("default")
            .to_string();
        let network = match manifest
            .get("network")
            .and_then(|network| network.get("mode"))
            .and_then(Value::as_str)
        {
            Some("egress_allowlist") => {
                let ports: Vec<u16> = manifest
                    .get("network")
                    .and_then(|network| network.get("egress"))
                    .and_then(|egress| egress.get("ports"))
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|port| port.as_u64().map(|value| value as u16))
                            .collect()
                    })
                    .unwrap_or_else(|| vec![80, 443]);
                NetworkPlan::EgressAllowlist { ports }
            }
            Some("none") => NetworkPlan::None,
            Some(_) | None => NetworkPlan::None,
        };

        Ok(Self {
            adapter,
            engine,
            run_id: run_id.into(),
            manifest,
            image,
            entrypoint,
            family,
            network,
            caller: None,
            caller_cap: None,
        })
    }
}

impl RunnerV2 for PodmanRunner {
    fn execute(
        &self,
        request: &RunnerRequest,
        _context: &RunnerContext,
        _control: &dyn RunControl,
    ) -> Result<RunnerExecution, RunnerFailure> {
        validate_runner_request(request)?;
        ensure_bound_run(request, &self.run_id)?;

        let started = Instant::now();
        let outcome = execute_container_via_engine(ContainerCall {
            engine: &self.engine,
            run_id: &self.run_id,
            adapter: &self.adapter,
            image: &self.image,
            entrypoint: &self.entrypoint,
            family: &self.family,
            network: self.network.clone(),
            caller: self.caller.as_deref(),
            caller_cap: self.caller_cap,
        })
        .map_err(map_engine_error)?;

        let (outcome, artifacts, environment) = map_drive_outcome(outcome)?;
        Ok(RunnerExecution {
            outcome,
            artifacts,
            environment,
            elapsed_ms: elapsed_millis(started),
        })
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
