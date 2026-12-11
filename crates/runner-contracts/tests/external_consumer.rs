use runner_contracts::{
    NoopRunControl, RunnerBudget, RunnerContext, RunnerExecution, RunnerFailure, RunnerOutcome,
    RunnerRequest, RunnerV2,
};

struct ThirdPartyRunner;

impl RunnerV2 for ThirdPartyRunner {
    fn execute(
        &self,
        request: &RunnerRequest,
        _context: &RunnerContext,
        _control: &dyn runner_contracts::RunControl,
    ) -> Result<RunnerExecution, RunnerFailure> {
        request.validate().map_err(|error| RunnerFailure {
            category: "VALIDATION".into(),
            code: serde_json::json!("INVALID_RUNNER_REQUEST"),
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
            environment: Default::default(),
            elapsed_ms: 1,
        })
    }
}

#[test]
fn third_party_implements_runner_without_tool_engine_or_database() {
    let request = RunnerRequest {
        run_id: "rn-external-1".into(),
        tool_id: "example.external".into(),
        tool_version: "1.0.0".into(),
        task: serde_json::json!({"input":"hello"}),
        budget: RunnerBudget::try_new(1000, 4096).unwrap(),
        idempotency_key: Some("external-key-1".into()),
    };
    let execution = ThirdPartyRunner
        .execute(&request, &RunnerContext::default(), &NoopRunControl)
        .unwrap();
    assert!(matches!(execution.outcome, RunnerOutcome::Succeeded { .. }));
}
