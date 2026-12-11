#!/usr/bin/env bash
# Exercise reusable Core crates and standalone packages from outside RIP Core.
# This catches consumer-facing API, dependency-closure, and compile-time asset regressions.
set -euo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CONSUMER="$(mktemp -d "${TMPDIR:-/tmp}/rip-core-consumer.XXXXXX")"
trap 'rm -rf "$CONSUMER"' EXIT

mkdir -p "$CONSUMER/src" "$CONSUMER/.cargo"

cat > "$CONSUMER/Cargo.toml" <<EOF
[package]
name = "rip-core-external-consumer"
version = "0.1.0"
edition = "2021"

[dependencies]
tool-registry = { path = "$REPO/crates/tool-registry" }
audit-engine = { path = "$REPO/crates/audit-engine" }
runtime-gateway = { path = "$REPO/crates/runtime-gateway" }
knowledge-contracts = { path = "$REPO/crates/knowledge-contracts" }
plugin-registry = { path = "$REPO/crates/plugin-registry" }
retrieval-fusion = { path = "$REPO/crates/retrieval-fusion" }
tool-state-machine = { path = "$REPO/crates/tool-state-machine" }
report-contract = { path = "$REPO/crates/report-contract" }
runner-contracts = { path = "$REPO/crates/runner-contracts" }
tool-engine = { path = "$REPO/crates/tool-engine" }
serde_json = "1.0"
EOF

cat > "$CONSUMER/.cargo/config.toml" <<EOF
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "$REPO/vendor"
EOF

cat > "$CONSUMER/src/lib.rs" <<'EOF'
#[test]
fn external_consumer_can_use_stable_public_surfaces() {
    assert_eq!(audit_engine::BUFFER_CAP, 1024);
    assert_eq!(audit_engine::plugin_actions::INSTALL, "plugin.install");

    assert_eq!(knowledge_contracts::CONTRACT_PLANE_VERSION, "1.0.0");
    assert_eq!(knowledge_contracts::CONTRACTS.len(), 10);
    assert_eq!(knowledge_contracts::contract_docs().len(), 10);
    let scope = knowledge_contracts::knowledge_store_v2::WorkspaceId::try_new("external-workspace")
        .expect("typed Knowledge Store v2 workspace scope");
    assert_eq!(scope.as_str(), "external-workspace");
    let page = knowledge_contracts::knowledge_store_v2::PageRequest::try_new(0, 25)
        .expect("bounded typed pagination");
    assert_eq!(page.limit, 25);
    let job_id = knowledge_contracts::ingestion_v2::IngestionJobId::try_new("ing-external")
        .expect("typed durable ingestion job ID");
    assert_eq!(job_id.as_str(), "ing-external");
    assert_eq!(
        knowledge_contracts::ingestion_v2::IngestionJobState::parse("REVIEW_PENDING")
            .expect("persisted job state"),
        knowledge_contracts::ingestion_v2::IngestionJobState::ReviewPending
    );

    struct ExternalRunner;
    impl tool_engine::RunDriver for ExternalRunner {
        fn drive(
            &self,
            _engine: &tool_engine::Engine,
            _run_id: &str,
        ) -> Result<tool_engine::DriveOutcome, tool_engine::EngineError> {
            unreachable!("external smoke validates the port surface only")
        }
    }
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<ExternalRunner>();
    let _runner: Box<dyn tool_engine::RunDriver> = Box::new(ExternalRunner);

    struct StorageNeutralRunner;
    impl runner_contracts::RunnerV2 for StorageNeutralRunner {
        fn execute(
            &self,
            request: &runner_contracts::RunnerRequest,
            _context: &runner_contracts::RunnerContext,
            _control: &dyn runner_contracts::RunControl,
        ) -> Result<runner_contracts::RunnerExecution, runner_contracts::RunnerFailure> {
            request.validate().map_err(|error| runner_contracts::RunnerFailure {
                category: "VALIDATION".into(),
                code: serde_json::json!("INVALID_REQUEST"),
                message: error.to_string(),
                retryable: false,
                summary: None,
            })?;
            Ok(runner_contracts::RunnerExecution {
                outcome: runner_contracts::RunnerOutcome::Succeeded {
                    data: request.task.clone(),
                    cached: false,
                    usage: None,
                },
                artifacts: Vec::new(),
                environment: Default::default(),
                elapsed_ms: 0,
            })
        }
    }
    let request = runner_contracts::RunnerRequest {
        run_id: "rn-smoke".into(),
        tool_id: "external.smoke".into(),
        tool_version: "1.0.0".into(),
        task: serde_json::json!({"ping":true}),
        budget: runner_contracts::RunnerBudget::try_new(1000, 4096).unwrap(),
        idempotency_key: None,
    };
    let execution = runner_contracts::RunnerV2::execute(
        &StorageNeutralRunner,
        &request,
        &runner_contracts::RunnerContext::default(),
        &runner_contracts::NoopRunControl,
    ).expect("storage-neutral Runner v2 contract");
    assert!(matches!(execution.outcome, runner_contracts::RunnerOutcome::Succeeded { .. }));

    assert_eq!(runtime_gateway::DEFAULT_PROBE_INTERVAL.as_secs(), 600);
    assert_eq!(tool_registry::SUPPORTED_SCHEMA_VERSION, "1");
    assert_eq!(plugin_registry::SUPPORTED_SCHEMA_VERSION, "1");
    assert!(!plugin_registry::v1_schema_json().is_empty());
    assert!(plugin_registry::parse_document("{}").is_ok());

    let report = serde_json::json!({
        "schema_version": "1",
        "report_id": "rep-external",
        "report_kind": "management_report",
        "title": "External consumer",
        "generated_at": "2026-12-10T00:00:00Z",
        "findings": []
    });
    let parsed = report_contract::from_json(&report).expect("standalone Report IR contract");
    assert_eq!(parsed.report_id, "rep-external");

    #[derive(Clone)]
    struct Hit { id: String, title: String, score: f32 }
    impl retrieval_fusion::FusionHit for Hit {
        fn fusion_id(&self) -> &str { &self.id }
        fn fusion_score(&self) -> f32 { self.score }
        fn set_fusion_score(&mut self, score: f32) { self.score = score; }
        fn set_fusion_source(&mut self) {}
        fn fusion_text(&self) -> &str { &self.title }
    }
    let first = vec![Hit { id: "shared".into(), title: "shared topic".into(), score: 0.9 }];
    let second = vec![Hit { id: "shared".into(), title: "shared topic".into(), score: 0.8 }];
    let fused = retrieval_fusion::reciprocal_rank_fusion(&[first, second], 5, 60.0);
    assert_eq!(fused.len(), 1);
    assert_eq!(fused[0].id, "shared");

    use tool_state_machine::RunState;
    assert!(tool_state_machine::is_legal(RunState::Queued, RunState::Preparing));
    assert!(!tool_state_machine::is_legal(RunState::Succeeded, RunState::Running));
}
EOF

cd "$CONSUMER"
cargo generate-lockfile --offline
cargo test --offline --locked
echo "CORE_EXTERNAL_CONSUMER=PASS"
