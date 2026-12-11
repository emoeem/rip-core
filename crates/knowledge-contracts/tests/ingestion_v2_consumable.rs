//! External-consumer conformance for the typed durable Ingestion Engine v2 port.

use std::collections::HashMap;
use std::sync::Mutex;

use knowledge_contracts::error::ContractError;
use knowledge_contracts::ingestion_v2::{
    IdempotencyKey, IngestionEngineV2, IngestionFailure, IngestionJobId, IngestionJobRequest,
    IngestionJobSnapshot, IngestionJobState, IngestionSourceKind, IngestionSourceRef,
};
use knowledge_contracts::knowledge_store_v2::WorkspaceId;
use serde_json::json;

#[derive(Default)]
struct MemoryIngestion {
    next: Mutex<u64>,
    jobs: Mutex<HashMap<(String, String), (IngestionJobRequest, IngestionJobSnapshot)>>,
}

impl MemoryIngestion {
    fn snapshot(
        job_id: IngestionJobId,
        request: &IngestionJobRequest,
        state: IngestionJobState,
        attempt_count: u32,
    ) -> IngestionJobSnapshot {
        let (source_kind, source_ref) = match &request.source {
            IngestionSourceRef::ResearchReport { report_id } => {
                (IngestionSourceKind::ResearchReport, report_id.clone())
            }
            IngestionSourceRef::DocumentRevision { revision_id, .. } => {
                (IngestionSourceKind::DocumentRevision, revision_id.clone())
            }
        };
        IngestionJobSnapshot {
            job_id,
            workspace_id: request.workspace_id.clone(),
            source_kind,
            source_ref,
            state,
            attempt_count,
            result: (state == IngestionJobState::Completed)
                .then(|| json!({"candidates_created": 0})),
            failure: None,
            created_at: "2026-12-10T00:00:00Z".to_string(),
            updated_at: "2026-12-10T00:00:00Z".to_string(),
        }
    }

    fn not_found(job_id: &IngestionJobId) -> ContractError {
        ContractError::NotFound {
            module: "ingestion-v2",
            id: job_id.as_str().to_string(),
        }
    }
}

impl IngestionEngineV2 for MemoryIngestion {
    fn submit(&self, request: &IngestionJobRequest) -> Result<IngestionJobSnapshot, ContractError> {
        request.validate()?;
        let key = (
            request.workspace_id.as_str().to_string(),
            request.idempotency_key.as_str().to_string(),
        );
        let mut jobs = self.jobs.lock().unwrap();
        if let Some((existing_request, snapshot)) = jobs.get(&key) {
            if existing_request != request {
                return Err(ContractError::Invalid {
                    module: "ingestion-v2",
                    reason: "idempotency key reused with different request".to_string(),
                });
            }
            return Ok(snapshot.clone());
        }
        let mut next = self.next.lock().unwrap();
        *next += 1;
        let id = IngestionJobId::try_new(format!("ing-{next}")).unwrap();
        let snapshot = Self::snapshot(id, request, IngestionJobState::Completed, 1);
        snapshot.validate()?;
        jobs.insert(key, (request.clone(), snapshot.clone()));
        Ok(snapshot)
    }

    fn status(
        &self,
        workspace: &WorkspaceId,
        job_id: &IngestionJobId,
    ) -> Result<IngestionJobSnapshot, ContractError> {
        self.jobs
            .lock()
            .unwrap()
            .values()
            .find(|(_, snapshot)| snapshot.workspace_id == *workspace && snapshot.job_id == *job_id)
            .map(|(_, snapshot)| snapshot.clone())
            .ok_or_else(|| Self::not_found(job_id))
    }

    fn retry(
        &self,
        workspace: &WorkspaceId,
        job_id: &IngestionJobId,
    ) -> Result<IngestionJobSnapshot, ContractError> {
        let mut jobs = self.jobs.lock().unwrap();
        let (_, snapshot) = jobs
            .values_mut()
            .find(|(_, snapshot)| snapshot.workspace_id == *workspace && snapshot.job_id == *job_id)
            .ok_or_else(|| Self::not_found(job_id))?;
        if snapshot.state == IngestionJobState::Failed {
            snapshot.state = IngestionJobState::Processing;
            snapshot.attempt_count += 1;
            snapshot.failure = None;
            snapshot.result = None;
        }
        Ok(snapshot.clone())
    }
}

fn request(workspace: &str) -> IngestionJobRequest {
    IngestionJobRequest {
        workspace_id: WorkspaceId::try_new(workspace).unwrap(),
        idempotency_key: IdempotencyKey::try_new("report-import-001").unwrap(),
        source: IngestionSourceRef::ResearchReport {
            report_id: "rep-001".to_string(),
        },
        requester: "agent:research".to_string(),
        run_id: None,
        trace_id: None,
    }
}

#[test]
fn v2_idempotency_and_workspace_scoping_are_explicit() {
    let engine = MemoryIngestion::default();
    let request = request("workspace-a");
    let first = engine.submit(&request).unwrap();
    let replay = engine.submit(&request).unwrap();
    assert_eq!(first.job_id, replay.job_id);
    assert_eq!(replay.attempt_count, 1);
    assert_eq!(
        engine
            .status(&request.workspace_id, &first.job_id)
            .unwrap()
            .state,
        IngestionJobState::Completed
    );

    let mut conflicting = request.clone();
    conflicting.requester = "different-requester".to_string();
    assert!(engine.submit(&conflicting).is_err());

    let other_workspace = WorkspaceId::try_new("workspace-b").unwrap();
    assert!(matches!(
        engine.status(&other_workspace, &first.job_id),
        Err(ContractError::NotFound { .. })
    ));
}

#[test]
fn failed_jobs_can_be_retried_without_reusing_a_terminal_result() {
    let engine = MemoryIngestion::default();
    let request = request("workspace-retry");
    let mut failed = MemoryIngestion::snapshot(
        IngestionJobId::try_new("ing-retry").unwrap(),
        &request,
        IngestionJobState::Failed,
        1,
    );
    failed.result = None;
    failed.failure = Some(IngestionFailure {
        code: "worker_failed".to_string(),
        message: "temporary worker failure".to_string(),
    });
    failed.validate().unwrap();
    engine.jobs.lock().unwrap().insert(
        (
            request.workspace_id.as_str().to_string(),
            request.idempotency_key.as_str().to_string(),
        ),
        (request.clone(), failed),
    );
    let retried = engine
        .retry(
            &request.workspace_id,
            &IngestionJobId::try_new("ing-retry").unwrap(),
        )
        .unwrap();
    assert_eq!(retried.state, IngestionJobState::Processing);
    assert_eq!(retried.attempt_count, 2);
    assert!(retried.failure.is_none());
    assert!(retried.result.is_none());
}
