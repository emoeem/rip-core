//! Public billing contract, using independent connections to one private SQLite file.
use agent_engine::spend::{Budget, Meter, Scope, Usage};
use std::sync::{Arc, Barrier};

fn policy() -> Budget {
    serde_json::from_str(
        r#"{
        "project":"archive", "model":"example", "price_version":"v1",
        "input_micros_per_million":2000000,"output_micros_per_million":8000000,
        "task_micros":18400,"day_micros":18400,"month_micros":18400
    }"#,
    )
    .unwrap()
}

fn scope() -> Scope<'static> {
    Scope {
        workspace: "library",
        task: "reading",
        run: "sample",
    }
}

const FULL: Usage = Usage {
    input: 6000,
    output: 800,
};

#[test]
fn one_last_reservation_across_connections() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("spend.sqlite");
    let start = Arc::new(Barrier::new(2));
    let workers = ["task-a", "task-b"].map(|task| {
        let meter = Meter::open(&path, policy()).unwrap();
        let start = start.clone();
        std::thread::spawn(move || {
            start.wait();
            meter.reserve(Scope { task, ..scope() }, "example", FULL)
        })
    });
    let results = workers.map(|w| w.join().unwrap());
    assert_eq!(
        results.iter().filter(|r| r.is_ok()).count(),
        1,
        "{results:?}"
    );
    assert!(results
        .iter()
        .any(|r| r.as_ref().is_err_and(|e| e.contains("budget exceeded"))));
    let report = Meter::open(&path, policy())
        .unwrap()
        .report("library")
        .unwrap();
    assert_eq!(report.reserved_micros, 18_400);
    assert_eq!(report.settled_micros, 0);
}

#[test]
fn reconcile_after_restart_uses_the_original_price_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("spend.sqlite");
    let id = Meter::open(&path, policy())
        .unwrap()
        .reserve(scope(), "example", FULL)
        .unwrap();
    let mut updated = policy();
    updated.price_version = "v2".into();
    updated.input_micros_per_million *= 5;
    let meter = Meter::open(&path, updated).unwrap();
    let actual = Usage {
        input: 100,
        output: 10,
    };
    assert_eq!(meter.pending("library").unwrap()[0].id, id);
    assert!(meter.pending("other").unwrap().is_empty());
    assert!(meter.settle("other", &id, actual).is_err());
    assert!(meter.reserve(scope(), "example", actual).is_err());
    assert_eq!(meter.settle("library", &id, actual).unwrap(), 280);
    assert_eq!(meter.settle("library", &id, actual).unwrap(), 280);
    assert!(meter.settle("library", &id, FULL).is_err());
    let report = meter.report("library").unwrap();
    assert_eq!((report.reserved_micros, report.settled_micros), (0, 280));
    assert!(meter.pending("library").unwrap().is_empty());
    meter.reserve(scope(), "example", actual).unwrap();
    assert_eq!(meter.report("library").unwrap().reserved_micros, 1080);
}

#[test]
fn limits_follow_logical_task_project_and_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.db");
    let meter = Meter::open(&path, policy()).unwrap();
    let id = meter.reserve(scope(), "example", FULL).unwrap();
    let retry = Scope {
        run: "retry",
        ..scope()
    };
    assert!(meter
        .reserve(retry, "example", FULL)
        .unwrap_err()
        .contains("task budget"));
    let next = Scope {
        task: "other",
        ..scope()
    };
    assert!(meter
        .reserve(next, "example", FULL)
        .unwrap_err()
        .contains("project/day"));
    let other = Meter::open(
        &path,
        Budget {
            project: "other".into(),
            ..policy()
        },
    )
    .unwrap();
    assert!(other
        .reserve(next, "example", FULL)
        .unwrap_err()
        .contains("workspace/month"));
    assert!(other.settle("library", &id, FULL).is_err());
    assert!(meter
        .reserve(
            Scope {
                workspace: "elsewhere",
                ..scope()
            },
            "example",
            FULL
        )
        .is_ok());
    let over = Usage {
        input: 6001,
        ..FULL
    };
    assert_eq!(meter.settle("library", &id, over).unwrap(), 18402);
    assert!(meter
        .reserve(
            scope(),
            "example",
            Usage {
                input: 1,
                output: 0
            }
        )
        .is_err());
}

#[test]
fn financial_config_is_explicit_and_fail_closed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ledger.sqlite");
    let config = dir.path().join("policy.json");
    assert!(Meter::configured(None, None).unwrap().is_none());
    assert!(Meter::configured(Some(&config), None).is_err());
    assert!(Meter::configured(None, Some(&path)).is_err());
    std::fs::write(&config, b"{}").unwrap();
    assert!(Meter::configured(Some(&config), Some(&path)).is_err());
    assert!(!path.exists());
    std::fs::write(&config, serde_json::to_vec(&policy()).unwrap()).unwrap();
    let meter = Meter::configured(Some(&config), Some(&path))
        .unwrap()
        .unwrap();
    assert!(meter.reserve(scope(), "unpriced", FULL).is_err());
    assert!(meter
        .reserve(
            scope(),
            "example",
            Usage {
                input: u64::MAX,
                output: 1
            }
        )
        .is_err());
    assert!(meter.pending("library").unwrap().is_empty());
}

#[test]
fn ledger_cli_reconciles_only_existing_scoped_receipts() {
    let dir = tempfile::tempdir().unwrap();
    let ledger = dir.path().join("billing.sqlite");
    let config = dir.path().join("tariff.json");
    std::fs::write(&config, serde_json::to_vec(&policy()).unwrap()).unwrap();
    let cli = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_rp-agent"))
            .env_clear()
            .env("RIP_LLM_BUDGET_FILE", &config)
            .env("RIP_LLM_LEDGER_DB", &ledger)
            .current_dir(dir.path())
            .arg("spend")
            .args(args)
            .output()
            .unwrap()
    };
    let run = |args: &[&str]| -> serde_json::Value {
        let output = cli(args);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let report = ["report", "--workspace", "library"];
    assert!(!cli(&report).status.success());
    assert!(!ledger.exists());
    let id = Meter::open(&ledger, policy())
        .unwrap()
        .reserve(scope(), "example", FULL)
        .unwrap();
    let before = std::fs::read(&ledger).unwrap();
    let receipt = run(&report);
    assert_eq!(receipt["reserved_micros"], 18_400);
    assert_eq!(receipt["pending"][0]["id"], id);
    assert_eq!(
        run(&["report", "--workspace", "other"])["pending"],
        serde_json::json!([])
    );
    assert_eq!(std::fs::read(&ledger).unwrap(), before);
    let mut settle = [
        "settle",
        "--workspace",
        "other",
        "--id",
        &id,
        "--input-tokens",
        "100",
        "--output-tokens",
        "10",
    ];
    assert!(!cli(&settle).status.success());
    settle[2] = "library";
    assert!(!cli(&settle[..7]).status.success());
    assert_eq!(run(&settle)["charged_micros"], 280);
    assert_eq!(run(&settle)["charged_micros"], 280);
    settle[8] = "11";
    assert!(!cli(&settle).status.success());
    let after = run(&report);
    assert_eq!(after["reserved_micros"], 0);
    assert_eq!(after["settled_micros"], 280);
    assert_eq!(after["pending"], serde_json::json!([]));
    assert!(!dir.path().join("migrations").exists());
}
