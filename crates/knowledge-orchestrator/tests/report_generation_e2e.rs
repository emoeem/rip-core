//! End-to-end P5 plan → ToolRun/Evidence → Artifact → Report IR → task ledger.
//!
//! Requires the disposable PostgreSQL test database configured by CI. The
//! operations DB and Artifact directory are created under a unique temp path.

use database::{DbPath, Pool, PoolConfig};
use intel_db::{open_pool, run_migrations, PgConfig, PgPool};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;
use verification_engine::store::{NewItem, PlanStore};

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "rip-report-generation-e2e-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct PgCleanup {
    pool: PgPool,
    task_id: String,
}

impl Drop for PgCleanup {
    fn drop(&mut self) {
        let Ok(mut conn) = self.pool.get() else {
            return;
        };
        let _ = conn.execute(
            "DELETE FROM research_task_reports WHERE task_id = $1",
            &[&self.task_id],
        );
        let _ = conn.execute(
            "UPDATE research_tasks SET latest_report_id = NULL WHERE task_id = $1",
            &[&self.task_id],
        );
        let _ = conn.execute("DELETE FROM reports WHERE task_id = $1", &[&self.task_id]);
        let _ = conn.execute(
            "DELETE FROM research_tasks WHERE task_id = $1",
            &[&self.task_id],
        );
    }
}

fn test_pg_pool() -> Option<PgPool> {
    let dsn = match std::env::var("RP_TEST_PG_DSN") {
        Ok(dsn) if !dsn.trim().is_empty() => dsn,
        _ if std::env::var_os("RP_REQUIRE_PG_TESTS").is_some() => {
            panic!("RP_REQUIRE_PG_TESTS is set but RP_TEST_PG_DSN is missing")
        }
        _ => {
            eprintln!("SKIP: RP_TEST_PG_DSN is not configured");
            return None;
        }
    };
    let pool = open_pool(&PgConfig {
        dsn,
        max_connections: 4,
    })
    .expect("disposable PostgreSQL test database must be reachable");
    let mut conn = pool.get().unwrap();
    run_migrations(&mut conn).unwrap();
    Some(pool)
}

fn run_report(
    args: &[&str],
    pg_dsn: &str,
    db_path: &std::path::Path,
    artifacts: &std::path::Path,
) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_rp-report"))
        .args(args)
        .env("RP_PG_DSN", pg_dsn)
        .env("RP_DB_PATH", db_path)
        .env("RP_EVIDENCE_ARTIFACTS_DIR", artifacts)
        .output()
        .expect("rp-report binary must execute");
    assert!(
        output.status.success(),
        "rp-report {:?} failed: stdout={} stderr={}",
        args,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("rp-report must emit JSON")
}

#[test]
fn completed_plan_generates_an_idempotent_artifact_backed_report_and_incomplete_evaluation() {
    let Some(pg_pool) = test_pg_pool() else {
        return;
    };
    let pg_dsn = std::env::var("RP_TEST_PG_DSN").unwrap();
    let task_id = format!(
        "task-report-e2e-{}-{}",
        std::process::id(),
        domain::time::now_compact_micros()
    );
    let _cleanup = PgCleanup {
        pool: pg_pool.clone(),
        task_id: task_id.clone(),
    };
    let temp = TestDirectory::new();
    let db_path = temp.path().join("operations.sqlite");
    let artifacts_root = temp.path().join("artifacts");
    let ops_pool = Pool::open(PoolConfig {
        path: DbPath::File(db_path.clone()),
        readonly: false,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    })
    .unwrap();
    let migrations = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    database::migrate(&ops_pool, &migrations).unwrap();

    let store = PlanStore::new(ops_pool.clone());
    let plan = store
        .create_plan(
            Some(&task_id),
            "report-e2e",
            Some("Report generation integration test"),
            None,
            None,
        )
        .unwrap();
    let item = store
        .add_item(
            &plan.plan_id,
            NewItem {
                knowledge_ref: None,
                rtis_poc_id: None,
                provider_id: "fixture-provider".to_owned(),
                provider_version: Some("1".to_owned()),
                target_ref: "https://example.test/".to_owned(),
                dedup_fingerprint: "a".repeat(64),
                applicability_status: "applicable".to_owned(),
                applicability_reasons: vec![],
                risk_class: "low_impact".to_owned(),
                request_budget: 1,
                timeout_budget_s: 30,
                execution_order: 1,
                expected_observation: Some("fixture observation".to_owned()),
                dimension: "assets".to_owned(),
            },
        )
        .unwrap();
    let run_id = format!("run-report-e2e-{}", domain::time::now_compact_micros());
    let trace_id = format!("trace-report-e2e-{}", domain::time::now_compact_micros());
    ops_pool
        .with_conn(|conn| {
            conn.execute(
                "INSERT INTO tool (tool_id, name, created_at, updated_at)
                 VALUES ('tool:report-e2e', 'report-e2e fixture', 'now', 'now')
                 ON CONFLICT (tool_id) DO NOTHING",
                [],
            )?;
            conn.execute(
                "INSERT INTO tool_run (run_id, tool_id, workspace_id, status, trace_id,
                                       created_at, updated_at)
                 VALUES (?1, 'tool:report-e2e', 'report-e2e', 'SUCCEEDED', ?2, 'now', 'now')",
                database::rusqlite::params![run_id, trace_id],
            )?;
            Ok::<_, database::rusqlite::Error>(())
        })
        .unwrap();
    store.set_plan_status(&plan.plan_id, "executing").unwrap();
    store
        .set_result(
            &item.item_id,
            "CONFIRMED",
            Some("fixture result"),
            None,
            Some(&run_id),
            Some(&trace_id),
        )
        .unwrap();
    let (evidence, duplicate) = store
        .record_evidence(
            &item.item_id,
            &plan.plan_id,
            Some(&run_id),
            Some(&trace_id),
            "provider_result",
            &json!({"observation":"fixture"}),
        )
        .unwrap();
    assert!(!duplicate);
    store.set_plan_status(&plan.plan_id, "completed").unwrap();
    drop(store);
    drop(ops_pool);

    let first = run_report(
        &["generate", "--plan", &plan.plan_id],
        &pg_dsn,
        &db_path,
        &artifacts_root,
    );
    let report_id = first["report_id"].as_str().unwrap().to_owned();
    assert_eq!(first["evaluation_status"], "INCOMPLETE");
    assert_eq!(first["evidence_count"], 1);
    assert!(first["task_linked"].as_bool().unwrap());

    let second = run_report(
        &["generate", "--plan", &plan.plan_id],
        &pg_dsn,
        &db_path,
        &artifacts_root,
    );
    assert_eq!(second["report_id"], report_id);

    let stored = intel_db::report_repo::load_report(&pg_pool, &report_id)
        .unwrap()
        .expect("generated report must be readable");
    assert_eq!(stored.report_ir["findings"], json!([]));
    assert_eq!(
        stored.report_ir["properties"]["rip"]["evidence_refs"][0]["evidence_id"],
        evidence.evidence_id
    );
    let evaluation = run_report(
        &["evaluate", "--report", &report_id],
        &pg_dsn,
        &db_path,
        &artifacts_root,
    );
    assert_eq!(evaluation["evaluation_status"], "INCOMPLETE");
    assert_eq!(
        evaluation["assessment"]["dimensions"]["accuracy"]["independent_ground_truth"],
        false
    );
    assert_eq!(
        evaluation["assessment"]["dimensions"]["source_quality"]["score"],
        Value::Null
    );

    let artifact_id = stored.report_ir["properties"]["rip"]["evidence_refs"][0]["artifact_id"]
        .as_str()
        .unwrap();
    let artifact_path = artifacts_root
        .join("derived")
        .join(format!("{artifact_id}.json"));
    let artifact_bytes = std::fs::read(&artifact_path).unwrap();
    assert_eq!(artifact_bytes, evidence.payload_json.as_bytes());
    let artifact_count = Pool::open(PoolConfig {
        path: DbPath::File(db_path),
        readonly: true,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    })
    .unwrap()
    .with_conn(|conn| {
        conn.query_row(
            "SELECT COUNT(*) FROM artifact WHERE artifact_id = ?1",
            [artifact_id],
            |row| row.get::<_, i64>(0),
        )
    })
    .unwrap();
    assert_eq!(
        artifact_count, 1,
        "generation replay must not duplicate Artifact"
    );
}
