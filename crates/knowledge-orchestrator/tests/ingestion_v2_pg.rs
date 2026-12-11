//! Live PostgreSQL conformance for the typed Ingestion Engine v2 adapter.
//!
//! Run only against a disposable database (CI: `rip_test`; local: `rip_it_*`):
//! `RP_TEST_PG_DSN=... RP_REQUIRE_PG_TESTS=1 cargo test -p knowledge-orchestrator --test ingestion_v2_pg`

use intel_db::report_repo::{self, StoreReportInput};
use intel_db::{open_pool, run_migrations, PgConfig, PgPool};
use knowledge_contracts::error::ContractError;
use knowledge_contracts::ingestion_v2::{
    IdempotencyKey, IngestionEngineV2, IngestionJobId, IngestionJobRequest, IngestionJobState,
    IngestionSourceRef,
};
use knowledge_contracts::knowledge_store_v2::WorkspaceId;
use knowledge_orchestrator::PostgresIngestionEngine;
use serde_json::{json, Value};
use std::sync::{Arc, Barrier};

fn pool() -> Option<PgPool> {
    let dsn = match std::env::var("RP_TEST_PG_DSN") {
        Ok(value) => value,
        Err(_) if std::env::var_os("RP_REQUIRE_PG_TESTS").is_some() => {
            panic!("RP_TEST_PG_DSN is required when RP_REQUIRE_PG_TESTS=1")
        }
        Err(_) => {
            eprintln!("SKIP: RP_TEST_PG_DSN not configured (live PostgreSQL adapter test)");
            return None;
        }
    };
    let pool = match open_pool(&PgConfig {
        dsn,
        max_connections: 8,
    }) {
        Ok(pool) => pool,
        Err(error) if std::env::var_os("RP_REQUIRE_PG_TESTS").is_some() => {
            panic!("PostgreSQL unavailable with RP_REQUIRE_PG_TESTS=1: {error}")
        }
        Err(error) => {
            eprintln!("SKIP: PostgreSQL unavailable ({error})");
            return None;
        }
    };
    let mut conn = pool.get().expect("connect to disposable PostgreSQL");
    let database: String = conn
        .query_one("SELECT current_database()", &[])
        .unwrap()
        .get(0);
    assert!(
        database == "rip_test"
            || database.starts_with("rip_it_")
            || database.starts_with("rip_h2_ingestion_"),
        "refusing to run mutating ingestion tests against non-disposable database {database:?}"
    );
    if let Err(error) = run_migrations(&mut conn) {
        if std::env::var_os("RP_REQUIRE_PG_TESTS").is_some() {
            panic!("PostgreSQL migrations failed with RP_REQUIRE_PG_TESTS=1: {error}");
        }
        eprintln!("SKIP: PostgreSQL migrations unavailable ({error})");
        return None;
    }
    Some(pool)
}

fn tag() -> String {
    format!(
        "{}{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock after Unix epoch")
            .as_nanos()
    )
}

fn request(workspace: &str, key: &str, report_id: &str) -> IngestionJobRequest {
    IngestionJobRequest {
        workspace_id: WorkspaceId::try_new(workspace).unwrap(),
        idempotency_key: IdempotencyKey::try_new(key).unwrap(),
        source: IngestionSourceRef::ResearchReport {
            report_id: report_id.to_string(),
        },
        requester: "ingestion-v2-pg-test".to_string(),
        run_id: None,
        trace_id: None,
    }
}

fn seed_report(pool: &PgPool, report_id: &str, task_id: &str, findings: Value) {
    report_repo::store_report(
        pool,
        &StoreReportInput {
            task_id: task_id.to_string(),
            report_ir: json!({
                "report_id": report_id,
                "task_ref": {"task_id": task_id},
                "findings": findings,
            }),
        },
    )
    .unwrap();
}

fn row_count(pool: &PgPool, workspace: &str, key: &str) -> i64 {
    let mut conn = pool.get().unwrap();
    conn.query_one(
        "SELECT count(*) FROM knowledge_ingestions
         WHERE workspace_id=$1 AND idempotency_key=$2",
        &[&workspace, &key],
    )
    .unwrap()
    .get(0)
}

#[test]
fn adapter_submit_status_replay_conflict_and_workspace_scope() {
    let Some(pool) = pool() else { return };
    let tag = tag();
    let workspace = format!("ws-ingv2-{tag}");
    let report_id = format!("rep-ingv2-{tag}");
    let task_id = format!("task-ingv2-{tag}");
    let key = format!("ingv2-key-{tag}");
    seed_report(&pool, &report_id, &task_id, json!([]));

    let adapter = PostgresIngestionEngine::new(pool.clone());
    let request = request(&workspace, &key, &report_id);
    let submitted = adapter.submit(&request).unwrap();
    assert_eq!(submitted.state, IngestionJobState::Completed);
    assert_eq!(submitted.attempt_count, 1);
    assert_eq!(submitted.source_ref, report_id);
    assert_eq!(submitted.result.as_ref().unwrap()["published"], false);

    let status = adapter
        .status(&request.workspace_id, &submitted.job_id)
        .unwrap();
    assert_eq!(status.job_id, submitted.job_id);
    assert_eq!(status.state, IngestionJobState::Completed);

    let other_workspace = WorkspaceId::try_new(format!("other-{tag}")).unwrap();
    assert!(matches!(
        adapter.status(&other_workspace, &submitted.job_id),
        Err(ContractError::NotFound { .. })
    ));

    let replayed = adapter.submit(&request).unwrap();
    assert_eq!(replayed.job_id, submitted.job_id);
    assert_eq!(replayed.state, IngestionJobState::Completed);

    let mut conflicting = request.clone();
    conflicting.requester = "different-requester".to_string();
    assert!(matches!(
        adapter.submit(&conflicting),
        Err(ContractError::Invalid { .. })
    ));
    assert_eq!(row_count(&pool, &workspace, &key), 1);
}

#[test]
fn failed_job_can_be_retried_after_authoritative_source_is_repaired() {
    let Some(pool) = pool() else { return };
    let tag = tag();
    let workspace = format!("ws-ingv2-retry-{tag}");
    let report_id = format!("rep-ingv2-retry-{tag}");
    let task_id = format!("task-ingv2-retry-{tag}");
    let key = format!("ingv2-retry-key-{tag}");
    // Missing finding_id is rejected by the existing ingestion domain path.
    seed_report(
        &pool,
        &report_id,
        &task_id,
        json!([{"title":"invalid fixture"}]),
    );

    let adapter = PostgresIngestionEngine::new(pool.clone());
    let request = request(&workspace, &key, &report_id);
    assert!(matches!(
        adapter.submit(&request),
        Err(ContractError::Invalid { .. })
    ));

    let mut conn = pool.get().unwrap();
    let raw_id: String = conn
        .query_one(
            "SELECT ingestion_id FROM knowledge_ingestions
             WHERE workspace_id=$1 AND idempotency_key=$2",
            &[&workspace, &key],
        )
        .unwrap()
        .get(0);
    let job_id = IngestionJobId::try_new(raw_id).unwrap();
    let failed = adapter.status(&request.workspace_id, &job_id).unwrap();
    assert_eq!(failed.state, IngestionJobState::Failed);
    assert_eq!(failed.attempt_count, 1);
    assert!(failed.failure.is_some());

    // Repair only the authoritative source fixture; the persisted job request
    // and idempotency key remain unchanged, so retry exercises the real replay path.
    let repaired_ir = json!({
        "report_id": report_id,
        "task_ref": {"task_id": task_id},
        "findings": [],
    });
    conn.execute(
        "UPDATE reports SET report_ir=$2 WHERE report_id=$1",
        &[&report_id, &repaired_ir],
    )
    .unwrap();
    drop(conn);

    let wrong_workspace = WorkspaceId::try_new(format!("wrong-workspace-{tag}")).unwrap();
    assert!(matches!(
        adapter.retry(&wrong_workspace, &job_id),
        Err(ContractError::NotFound { .. })
    ));

    let retried = adapter.retry(&request.workspace_id, &job_id).unwrap();
    assert_eq!(retried.job_id, job_id);
    assert_eq!(retried.state, IngestionJobState::Completed);
    assert_eq!(retried.attempt_count, 2);
    assert!(retried.failure.is_none());
    assert!(retried.result.is_some());
    assert_eq!(row_count(&pool, &workspace, &key), 1);
}

#[test]
fn concurrent_identical_submissions_create_one_job_and_one_claim() {
    let Some(pool) = pool() else { return };
    let tag = tag();
    let workspace = format!("ws-ingv2-race-{tag}");
    let report_id = format!("rep-ingv2-race-{tag}");
    let task_id = format!("task-ingv2-race-{tag}");
    let key = format!("ingv2-race-key-{tag}");
    seed_report(&pool, &report_id, &task_id, json!([]));

    let adapter = Arc::new(PostgresIngestionEngine::new(pool.clone()));
    let request = request(&workspace, &key, &report_id);
    let barrier = Arc::new(Barrier::new(2));
    let workers = (0..2)
        .map(|_| {
            let adapter = Arc::clone(&adapter);
            let barrier = Arc::clone(&barrier);
            let request = request.clone();
            std::thread::spawn(move || {
                barrier.wait();
                adapter.submit(&request).unwrap()
            })
        })
        .collect::<Vec<_>>();
    let first = workers
        .into_iter()
        .map(|worker| worker.join().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(first[0].job_id, first[1].job_id);

    let final_status = adapter
        .status(&request.workspace_id, &first[0].job_id)
        .unwrap();
    assert_eq!(final_status.state, IngestionJobState::Completed);
    assert_eq!(final_status.attempt_count, 1);
    assert_eq!(row_count(&pool, &workspace, &key), 1);
}

#[test]
fn retry_reclaims_an_expired_processing_lease_once() {
    let Some(pool) = pool() else { return };
    let tag = tag();
    let workspace = format!("ws-ingv2-lease-{tag}");
    let report_id = format!("rep-ingv2-lease-{tag}");
    let task_id = format!("task-ingv2-lease-{tag}");
    let key = format!("ingv2-lease-key-{tag}");
    seed_report(&pool, &report_id, &task_id, json!([]));

    let adapter = PostgresIngestionEngine::new(pool.clone());
    let request = request(&workspace, &key, &report_id);
    let submitted = adapter.submit(&request).unwrap();
    assert_eq!(submitted.state, IngestionJobState::Completed);
    assert_eq!(submitted.attempt_count, 1);

    // Simulate a worker crash after claim: the persisted job is PROCESSING,
    // has no terminal payload, and its lease is older than the 30-minute TTL.
    let mut conn = pool.get().unwrap();
    conn.execute(
        "UPDATE knowledge_ingestions
         SET status='PROCESSING',started_at=now()-interval '31 minutes',
             completed_at=NULL,result_json=NULL,error_code=NULL,error_message=NULL
         WHERE ingestion_id=$1 AND workspace_id=$2",
        &[&submitted.job_id.as_str(), &workspace],
    )
    .unwrap();
    drop(conn);

    let reclaimed = adapter
        .retry(&request.workspace_id, &submitted.job_id)
        .unwrap();
    assert_eq!(reclaimed.job_id, submitted.job_id);
    assert_eq!(reclaimed.state, IngestionJobState::Completed);
    assert_eq!(reclaimed.attempt_count, 2);
    assert_eq!(row_count(&pool, &workspace, &key), 1);
}

#[test]
fn confirmed_finding_finishes_in_review_pending_without_publishing() {
    let Some(pool) = pool() else { return };
    let tag = tag();
    let workspace = format!("ws-ingv2-review-{tag}");
    let report_id = format!("rep-ingv2-review-{tag}");
    let task_id = format!("task-ingv2-review-{tag}");
    let key = format!("ingv2-review-key-{tag}");
    let finding_id = format!("find-ingv2-{tag}");
    let evidence_id = format!("ev-ingv2-{tag}");
    let finding = json!({
        "finding_id": finding_id,
        "title": "Integration fixture finding",
        "severity": "HIGH",
        "result_state": "confirmed",
        "evidence": [{
            "evidence_id": evidence_id,
            "artifact_id": format!("artifact-{tag}"),
            "tool_run_id": format!("run-{tag}"),
            "trace_id": format!("trace-{tag}"),
            "uri": format!("ripartifact://ingestion-v2/{tag}"),
            "content_hash": "a".repeat(64),
            "evidence_type": "provider_result"
        }]
    });
    seed_report(&pool, &report_id, &task_id, json!([finding]));

    let adapter = PostgresIngestionEngine::new(pool.clone());
    let request = request(&workspace, &key, &report_id);
    let completed = adapter.submit(&request).unwrap();
    assert_eq!(completed.state, IngestionJobState::ReviewPending);
    assert_eq!(completed.attempt_count, 1);
    assert_eq!(completed.result.as_ref().unwrap()["candidates_created"], 1);
    assert_eq!(completed.result.as_ref().unwrap()["published"], false);
    assert_eq!(row_count(&pool, &workspace, &key), 1);
}
