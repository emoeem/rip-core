//! Unified `RunnerV2` lifecycle conformance suite (E1.12).
//!
//! Every case drives the Engine-owned coordinator (`Engine::run_runner`) with a
//! scripted Runner and asserts the durable outcome: ToolRun status, envelope
//! error, artifact rows and progress rows. The suite is storage-level truth —
//! it never trusts the Runner's own report.
//!
//! Covered: success, tool failure, infra failure, timeout, cancel,
//! cancel/completion race, terminal replay, partial artifacts, artifact batch
//! rollback, duplicate metadata rejection, progress persistence, progress
//! rate limit, progress after terminalization.

use database::{migrate, DbPath, Pool, PoolConfig};
use domain::ToolRunStatus;
use runner_contracts::{
    RunControl, RunnerArtifact, RunnerBudget, RunnerContext, RunnerEnvironment,
    RunnerFailure, RunnerOutcome, RunnerProgress, RunnerRequest, RunnerV2,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tool_engine::Engine;
use tool_registry::Registry;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn fresh_engine(min_progress_interval_ms: Option<u64>) -> Engine {
    let pool = Pool::open(PoolConfig {
        path: DbPath::Memory,
        readonly: false,
        max_connections: 1,
        busy_timeout: Duration::from_secs(1),
    })
    .unwrap();
    migrate(&pool, &repo_root().join("migrations")).unwrap();
    let registry = Registry::open(pool.clone());
    registry.register(&debug_manifest()).unwrap();
    let engine = Engine::open(pool, registry);
    match min_progress_interval_ms {
        Some(interval) => engine.with_progress_min_interval_ms(interval),
        None => engine,
    }
}

fn debug_manifest() -> Value {
    json!({
        "schema_version": "1",
        "id": "rip.t.conf",
        "name": "Conformance Probe",
        "version": "0.1.0",
        "kind": "tool",
        "family": "utility",
        "description": "E1.12 conformance fixture",
        "runtime": {
            "type": "python_worker",
            "protocol_version": "1",
            "worker_name": "conf-worker",
            "command": ["python3", "-I", "crates/tool-engine/tests/fixtures/debug_worker.py"],
            "restart": "pooled"
        },
        "input_schema": {"type": "object"},
        "output_schema": {"type": "object"},
        "resources": {"cpu": "1", "memory": "256Mi", "timeout_seconds": 60},
        "network": {"mode": "none"},
        "secrets": [],
        "permission_level": "T0",
        "idempotent": true,
        "health": {"probe": {"type": "worker_ping"}},
        "provenance": {
            "origin": "rip-native",
            "license": "repo-internal",
            "dependencies": [],
            "tested": "E1.12 conformance"
        }
    })
}

fn submit(engine: &Engine, run_id: &str) {
    engine
        .submit(&json!({
            "protocol_version": "1",
            "tool_id": "rip.t.conf",
            "run_id": run_id,
            "input": {"probe": true},
            "workspace_id": "ws-conf",
            "budget": {"timeout_seconds": 60, "max_output_bytes": 1048576}
        }))
        .unwrap();
}

fn request(engine: &Engine, run_id: &str) -> RunnerRequest {
    let row = engine
        .pool()
        .with_conn(|c| {
            c.query_row(
                "SELECT tool_id, tool_version, submit_key, replay_json FROM tool_run WHERE run_id = ?1",
                [run_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                },
            )
        })
        .unwrap();
    let replay: Value = serde_json::from_str(&row.3).unwrap();
    let task = replay
        .get("input_sanitized")
        .cloned()
        .unwrap_or_else(|| json!({}));
    RunnerRequest {
        run_id: run_id.to_string(),
        tool_id: row.0,
        tool_version: row.1,
        task,
        budget: RunnerBudget::try_new(60_000, 1_048_576).unwrap(),
        idempotency_key: row.2,
    }
}

fn status(engine: &Engine, run_id: &str) -> String {
    engine
        .pool()
        .with_conn(|c| {
            c.query_row(
                "SELECT status FROM tool_run WHERE run_id = ?1",
                [run_id],
                |r| r.get::<_, String>(0),
            )
        })
        .unwrap()
}

fn artifact_count(engine: &Engine, run_id: &str) -> i64 {
    engine
        .pool()
        .with_conn(|c| {
            c.query_row(
                "SELECT COUNT(*) FROM artifact WHERE run_id = ?1",
                [run_id],
                |r| r.get(0),
            )
        })
        .unwrap()
}

fn progress_rows(engine: &Engine, run_id: &str) -> Vec<(i64, String)> {
    engine
        .pool()
        .with_conn(|c| {
            let mut stmt = c
                .prepare("SELECT seq, phase FROM tool_run_progress WHERE run_id = ?1 ORDER BY seq")
                .unwrap();
            let rows = stmt
                .query_map([run_id], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            Ok::<Vec<(i64, String)>, database::rusqlite::Error>(rows)
        })
        .unwrap()
}

fn environment() -> RunnerEnvironment {
    RunnerEnvironment {
        runtime_type: "native_rust".to_string(),
        runtime_node_id: Some("conformance-node".to_string()),
        image_digest: Some(format!("sha256:{}", "a".repeat(64))),
        worker_protocol_version: Some("1".to_string()),
        host_fingerprint_hash: Some("0".repeat(64)),
    }
}

/// Scripted Runner: returns a fixed outcome, optionally reports progress and
/// optionally runs a hook (used for the cancel/completion race).
struct ScriptedRunner {
    outcome: Option<RunnerOutcome>,
    failure: Option<RunnerFailure>,
    artifacts: Vec<RunnerArtifact>,
    progress: Vec<RunnerProgress>,
    hook: Option<Box<dyn Fn() + Send + Sync>>,
    progress_results: Arc<Mutex<Vec<Result<(), String>>>>,
}

impl ScriptedRunner {
    fn new(outcome: RunnerOutcome) -> Self {
        Self {
            outcome: Some(outcome),
            failure: None,
            artifacts: Vec::new(),
            progress: Vec::new(),
            hook: None,
            progress_results: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn failing(failure: RunnerFailure) -> Self {
        Self {
            outcome: None,
            failure: Some(failure),
            artifacts: Vec::new(),
            progress: Vec::new(),
            hook: None,
            progress_results: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

impl RunnerV2 for ScriptedRunner {
    fn execute(
        &self,
        _request: &RunnerRequest,
        _context: &RunnerContext,
        control: &dyn RunControl,
    ) -> Result<runner_contracts::RunnerExecution, RunnerFailure> {
        if let Some(hook) = &self.hook {
            hook();
        }
        for progress in &self.progress {
            let result = control.report_progress(progress.clone());
            self.progress_results
                .lock()
                .unwrap()
                .push(result.map_err(|error| error.message));
        }
        if let Some(failure) = &self.failure {
            return Err(failure.clone());
        }
        Ok(runner_contracts::RunnerExecution {
            outcome: self
                .outcome
                .clone()
                .expect("scripted runner needs an outcome"),
            artifacts: self.artifacts.clone(),
            environment: environment(),
            elapsed_ms: 7,
        })
    }
}

fn succeeded() -> RunnerOutcome {
    RunnerOutcome::Succeeded {
        data: json!({"ok": true}),
        cached: false,
        usage: None,
    }
}

fn valid_artifact(index: usize) -> RunnerArtifact {
    RunnerArtifact {
        role: "primary".to_string(),
        uri: format!("ripartifact://rn-conf/part-{index}"),
        sha256: "b".repeat(64),
        size_bytes: 12,
        mime_type: "application/json".to_string(),
        provenance: "E1.12 conformance".to_string(),
    }
}

#[test]
fn success_commits_single_terminal_state_and_environment() {
    let engine = fresh_engine(None);
    submit(&engine, "rn-conf-success");
    let request = request(&engine, "rn-conf-success");
    let runner = ScriptedRunner::new(succeeded());
    let out = engine
        .run_runner(
            "rn-conf-success",
            &runner,
            &request,
            "fallback-rt",
        )
        .unwrap();
    assert_eq!(out.envelope.status, ToolRunStatus::Succeeded);
    assert_eq!(out.envelope.result.as_ref().unwrap()["ok"], json!(true));
    // Runtime environment from the Runner wins over the fallback label.
    assert_eq!(out.envelope.environment.runtime_type, "native_rust");
    assert_eq!(
        out.envelope.environment.image_digest.as_deref(),
        Some(format!("sha256:{}", "a".repeat(64)).as_str()),
        "Runner image digest must survive into the terminal envelope (E1.9)"
    );
    assert_eq!(
        out.envelope.environment.host_fingerprint_hash.as_deref(),
        Some("0".repeat(64).as_str())
    );
    assert_eq!(status(&engine, "rn-conf-success"), "SUCCEEDED");
    assert_eq!(out.transcript.last(), Some(&ToolRunStatus::Succeeded));
}

#[test]
fn tool_failure_preserves_category_and_code() {
    let engine = fresh_engine(None);
    submit(&engine, "rn-conf-toolfail");
    let request = request(&engine, "rn-conf-toolfail");
    let runner = ScriptedRunner::new(RunnerOutcome::Failed {
        category: "VALIDATION".to_string(),
        code: json!(-32602),
        message: "bad input".to_string(),
        retryable: false,
    });
    let out = engine
        .run_runner("rn-conf-toolfail", &runner, &request, "native_rust")
        .unwrap();
    assert_eq!(out.envelope.status, ToolRunStatus::Failed);
    let error = out.envelope.error.as_ref().unwrap();
    assert_eq!(error.category, "VALIDATION");
    assert_eq!(error.code, json!(-32602));
    assert_eq!(status(&engine, "rn-conf-toolfail"), "FAILED");
}

#[test]
fn infra_failure_from_runner_maps_to_failed() {
    let engine = fresh_engine(None);
    submit(&engine, "rn-conf-infra");
    let request = request(&engine, "rn-conf-infra");
    let runner = ScriptedRunner::failing(RunnerFailure {
        category: "INFRA".to_string(),
        code: json!("WORKER_HANDSHAKE_FAILED"),
        message: "cannot spawn".to_string(),
        retryable: true,
        summary: Some("worker 握手失败".to_string()),
    });
    let out = engine
        .run_runner("rn-conf-infra", &runner, &request, "native_rust")
        .unwrap();
    assert_eq!(out.envelope.status, ToolRunStatus::Failed);
    assert_eq!(out.envelope.error.as_ref().unwrap().category, "INFRA");
    assert_eq!(status(&engine, "rn-conf-infra"), "FAILED");
}

#[test]
fn timeout_maps_to_timed_out() {
    let engine = fresh_engine(None);
    submit(&engine, "rn-conf-timeout");
    let request = request(&engine, "rn-conf-timeout");
    let runner = ScriptedRunner::new(RunnerOutcome::TimedOut {
        message: "budget exhausted".to_string(),
    });
    let out = engine
        .run_runner("rn-conf-timeout", &runner, &request, "native_rust")
        .unwrap();
    assert_eq!(out.envelope.status, ToolRunStatus::TimedOut);
    assert_eq!(out.envelope.error.as_ref().unwrap().code, json!(-32002));
    assert_eq!(status(&engine, "rn-conf-timeout"), "TIMED_OUT");
}

#[test]
fn cancel_outcome_maps_to_cancelled() {
    let engine = fresh_engine(None);
    submit(&engine, "rn-conf-cancel");
    let request = request(&engine, "rn-conf-cancel");
    let runner = ScriptedRunner::new(RunnerOutcome::Cancelled {
        message: "cooperative cancel observed".to_string(),
    });
    let out = engine
        .run_runner("rn-conf-cancel", &runner, &request, "native_rust")
        .unwrap();
    assert_eq!(out.envelope.status, ToolRunStatus::Cancelled);
    assert_eq!(out.envelope.error.as_ref().unwrap().code, json!(-32004));
    assert_eq!(status(&engine, "rn-conf-cancel"), "CANCELLED");
}

#[test]
fn cancel_completion_race_keeps_cancelled_and_drops_success_payload() {
    let engine = fresh_engine(None);
    submit(&engine, "rn-conf-race");
    let request = request(&engine, "rn-conf-race");
    // Accept cancellation while the Runner is still executing, then let the
    // Runner report success: the terminal CAS must keep CANCELLED.
    let cancel_engine = engine.clone();
    let mut runner = ScriptedRunner::new(succeeded());
    runner.hook = Some(Box::new(move || {
        cancel_engine.request_cancel("rn-conf-race").unwrap();
    }));
    let out = engine
        .run_runner("rn-conf-race", &runner, &request, "native_rust")
        .unwrap();
    assert_eq!(out.envelope.status, ToolRunStatus::Cancelled);
    assert!(out.envelope.result.is_none(), "cancelled run must not keep a success payload");
    assert_eq!(out.envelope.error.as_ref().unwrap().category, "CANCELLED");
    assert_eq!(status(&engine, "rn-conf-race"), "CANCELLED");
}

#[test]
fn terminal_replay_is_rejected_without_a_second_terminal_state() {
    let engine = fresh_engine(None);
    submit(&engine, "rn-conf-replay");
    let request = request(&engine, "rn-conf-replay");
    let first = ScriptedRunner::new(succeeded());
    engine
        .run_runner("rn-conf-replay", &first, &request, "native_rust")
        .unwrap();
    let second = ScriptedRunner::new(succeeded());
    let replay = engine.run_runner(
        "rn-conf-replay",
        &second,
        &request,
        "native_rust",
    );
    assert!(replay.is_err(), "a terminal run must not be driven twice");
    assert_eq!(status(&engine, "rn-conf-replay"), "SUCCEEDED");
}

#[test]
fn partial_artifacts_are_registered_in_one_batch() {
    let engine = fresh_engine(None);
    submit(&engine, "rn-conf-artifacts");
    let request = request(&engine, "rn-conf-artifacts");
    let mut runner = ScriptedRunner::new(succeeded());
    runner.artifacts = vec![valid_artifact(0), valid_artifact(1)];
    let out = engine
        .run_runner("rn-conf-artifacts", &runner, &request, "native_rust")
        .unwrap();
    assert_eq!(out.envelope.status, ToolRunStatus::Succeeded);
    assert_eq!(artifact_count(&engine, "rn-conf-artifacts"), 2);
    assert_eq!(out.envelope.artifacts.len(), 2);
}

#[test]
fn artifact_batch_conflict_rolls_back_the_whole_batch() {
    let engine = fresh_engine(None);
    submit(&engine, "rn-conf-rollback");
    let request = request(&engine, "rn-conf-rollback");
    // Pre-seed a row that collides with the second artifact id; the batch insert
    // must fail and leave nothing behind (index 0 included).
    let now = domain::time::now_iso();
    engine
        .pool()
        .with_conn(|c| {
            c.execute(
                "INSERT INTO artifact (artifact_id, run_id, role, uri, sha256, size_bytes,
                 mime_type, provenance, trace_id, created_at, schema_version)
                 VALUES (?1, ?2, 'primary', 'ripartifact://pre', ?3, 1,
                         'application/json', 'seed', NULL, ?4, 1)",
                database::rusqlite::params![
                    "art-rn-conf-rollback-runner-1",
                    "rn-conf-rollback",
                    "c".repeat(64),
                    now
                ],
            )
        })
        .unwrap();
    let mut runner = ScriptedRunner::new(succeeded());
    runner.artifacts = vec![valid_artifact(0), valid_artifact(1)];
    let out = engine
        .run_runner("rn-conf-rollback", &runner, &request, "native_rust")
        .unwrap();
    assert_eq!(out.envelope.status, ToolRunStatus::Failed);
    assert_eq!(
        out.envelope.error.as_ref().unwrap().code,
        json!("ARTIFACT_REGISTRATION_FAILED")
    );
    // Only the pre-seeded row remains: the first artifact of the batch is gone.
    assert_eq!(artifact_count(&engine, "rn-conf-rollback"), 1);
    assert_eq!(status(&engine, "rn-conf-rollback"), "FAILED");
}

#[test]
fn invalid_artifact_metadata_rejects_before_any_write() {
    let engine = fresh_engine(None);
    submit(&engine, "rn-conf-badmeta");
    let request = request(&engine, "rn-conf-badmeta");
    let mut bad = valid_artifact(0);
    bad.role = "bogus-role".to_string();
    let mut runner = ScriptedRunner::new(succeeded());
    runner.artifacts = vec![bad];
    let out = engine
        .run_runner("rn-conf-badmeta", &runner, &request, "native_rust")
        .unwrap();
    assert_eq!(out.envelope.status, ToolRunStatus::Failed);
    assert_eq!(
        out.envelope.error.as_ref().unwrap().code,
        json!("INVALID_RUNNER_ARTIFACT")
    );
    assert_eq!(artifact_count(&engine, "rn-conf-badmeta"), 0);
}

#[test]
fn progress_is_persisted_with_monotonic_sequence_and_never_terminalizes() {
    let engine = fresh_engine(Some(0));
    submit(&engine, "rn-conf-progress");
    let request = request(&engine, "rn-conf-progress");
    let mut runner = ScriptedRunner::new(succeeded());
    runner.progress = vec![
        RunnerProgress {
            phase: "prepare".to_string(),
            message: Some("warming".to_string()),
            fraction: Some(0.25),
        },
        RunnerProgress {
            phase: "execute".to_string(),
            message: None,
            fraction: Some(0.75),
        },
    ];
    let out = engine
        .run_runner("rn-conf-progress", &runner, &request, "native_rust")
        .unwrap();
    assert_eq!(out.envelope.status, ToolRunStatus::Succeeded);
    assert_eq!(
        progress_rows(&engine, "rn-conf-progress"),
        vec![(1, "prepare".to_string()), (2, "execute".to_string())]
    );
    assert!(runner.progress_results.lock().unwrap().iter().all(Result::is_ok));
}

#[test]
fn progress_rate_limit_rejects_oversampled_events() {
    let engine = fresh_engine(Some(60_000));
    submit(&engine, "rn-conf-ratelimit");
    let request = request(&engine, "rn-conf-ratelimit");
    let mut runner = ScriptedRunner::new(succeeded());
    runner.progress = vec![
        RunnerProgress {
            phase: "one".to_string(),
            message: None,
            fraction: None,
        },
        RunnerProgress {
            phase: "two".to_string(),
            message: None,
            fraction: None,
        },
    ];
    engine
        .run_runner(
            "rn-conf-ratelimit",
            &runner,
            &request,
            "native_rust",
        )
        .unwrap();
    let results = runner.progress_results.lock().unwrap().clone();
    assert!(results[0].is_ok(), "first event must be accepted");
    assert!(results[1].is_err(), "second event must be rate limited");
    assert_eq!(progress_rows(&engine, "rn-conf-ratelimit").len(), 1);
}

#[test]
fn progress_after_terminalization_is_rejected() {
    let engine = fresh_engine(Some(0));
    submit(&engine, "rn-conf-after");
    let request = request(&engine, "rn-conf-after");
    let runner = ScriptedRunner::new(succeeded());
    engine
        .run_runner("rn-conf-after", &runner, &request, "native_rust")
        .unwrap();
    let late = engine.record_progress(
        "rn-conf-after",
        &RunnerProgress {
            phase: "late".to_string(),
            message: None,
            fraction: None,
        },
    );
    assert!(matches!(
        late,
        Err(tool_engine::EngineError::NotRunning { .. })
    ));
    assert_eq!(progress_rows(&engine, "rn-conf-after").len(), 0);
}
