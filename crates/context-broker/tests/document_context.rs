//! End-to-end checkout of ordinary text documents in a disposable PostgreSQL schema.

use intel_db::document_repo::{import_document, new_revision, ImportInput};
use intel_db::object_store::LocalFsStore;
use intel_db::{open_pool, PgConfig, PgPool};
use serde_json::Value;
use std::process::{Command, Output};

struct Schema {
    admin: PgPool,
    name: String,
}

impl Drop for Schema {
    fn drop(&mut self) {
        if let Ok(mut conn) = self.admin.get() {
            let _ = conn.batch_execute(&format!("DROP SCHEMA IF EXISTS {} CASCADE", self.name));
        }
    }
}

fn scoped_dsn(dsn: &str, schema: &str) -> String {
    if dsn.starts_with("postgres://") || dsn.starts_with("postgresql://") {
        let separator = if dsn.contains('?') { '&' } else { '?' };
        format!("{dsn}{separator}options=-csearch_path%3D{schema}")
    } else {
        format!("{dsn} options='-csearch_path={schema}'")
    }
}

fn json(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn invalid_document_budget_is_rejected_before_opening_stores() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("contexts.sqlite");
    for invalid in ["0", "6000o"] {
        let output = Command::new(env!("CARGO_BIN_EXE_rp-context"))
            .env_clear()
            .current_dir(tmp.path())
            .args([
                "assemble",
                "--documents",
                "--workspace",
                "library",
                "--task-id",
                "reading",
                "--document-id",
                "doc-note",
                "--budget",
                invalid,
                "--db",
            ])
            .arg(&db)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr)
            .contains("--budget requires a positive integer"));
        assert!(!db.exists());
    }
}

#[test]
fn duplicate_excerpts_keep_versioned_citations_across_processes() {
    let Ok(dsn) = std::env::var("RP_TEST_PG_DSN") else {
        assert!(
            std::env::var_os("RP_REQUIRE_PG_TESTS").is_none(),
            "RP_TEST_PG_DSN is required"
        );
        eprintln!("SKIP: RP_TEST_PG_DSN not configured");
        return;
    };
    let admin = open_pool(&PgConfig {
        dsn: dsn.clone(),
        max_connections: 1,
    })
    .unwrap();
    let schema = format!(
        "doc_context_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    admin
        .get()
        .unwrap()
        .batch_execute(&format!("CREATE SCHEMA {schema}"))
        .unwrap();
    let schema = Schema {
        admin,
        name: schema,
    };
    let dsn = scoped_dsn(&dsn, &schema.name);
    let pool = open_pool(&PgConfig {
        dsn: dsn.clone(),
        max_connections: 2,
    })
    .unwrap();
    pool.get()
        .unwrap()
        .batch_execute(include_str!(
            "../../../migrations_pg/V0002__document_domain.sql"
        ))
        .unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let objects = tmp.path().join("objects");
    let store = LocalFsStore::new(&objects);
    let run_db = tmp.path().join("contexts.sqlite");
    let migrations = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    let sample = |title: &str, workspace: &str| ImportInput {
        title: title.into(),
        document_type: "markdown".into(),
        original_filename: "notes.md".into(),
        mime_type: "text/markdown".into(),
        language: None,
        workspace_id: workspace.into(),
        visibility: domain::DocumentVisibility::Private,
        source_type: "upload".into(),
        source_url: String::new(),
        source_commit: None,
    };
    let excerpt = "Orchard watering schedule";
    let version_a = format!("{excerpt}\n\nWater the apple trees on Monday.");
    let version_b = format!("{excerpt}\n\nWater the pear trees on Tuesday.");
    let a = import_document(
        &pool,
        &store,
        &sample("Orchard A", "library"),
        version_a.as_bytes(),
    )
    .unwrap();
    let b = import_document(
        &pool,
        &store,
        &sample("Orchard B", "library"),
        version_b.as_bytes(),
    )
    .unwrap();
    let private = import_document(
        &pool,
        &store,
        &sample("Orchard Other", "other"),
        b"Orchard in another workspace",
    )
    .unwrap();
    let call = |action: &str, workspace: &str, args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_rp-context"))
            .env_clear()
            .env("RP_PG_DSN", &dsn)
            .env("RIP_OBJECT_STORE_DIR", &objects)
            .current_dir(tmp.path())
            .arg(action)
            .args(["--documents", "--workspace", workspace])
            .arg("--db")
            .arg(&run_db)
            .arg("--migrations-dir")
            .arg(&migrations)
            .args(args)
            .output()
            .unwrap()
    };
    let context = json(call(
        "assemble",
        "library",
        &[
            "--task-id",
            "reading",
            "--text",
            "orchard",
            "--document-id",
            a.document_id.as_str(),
            "--document-id",
            b.document_id.as_str(),
        ],
    ));
    let rows = context["layers"]["l2"]["knowledge_summaries"]
        .as_array()
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows.iter().filter(|row| row["summary"] == excerpt).count(),
        1
    );
    let citations: Vec<_> = context["citations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["source"] == "documents")
        .collect();
    let cost = context_broker::est_tokens(
        &serde_json::json!({"knowledge_summaries": rows, "citations": citations}).to_string(),
    );
    assert_eq!(context["budget_report"]["used"]["l2_knowledge"], cost);
    assert_eq!(citations.len(), 2);
    let manifest = context["manifest_id"].as_str().unwrap();
    let view = json(call(
        "manifest-show",
        "library",
        &["--manifest-id", manifest],
    ));
    let items = view["items"].as_array().unwrap();
    assert_eq!(
        items
            .iter()
            .filter(|i| i["source"] == "documents" && i["included"] == "summary")
            .count(),
        1
    );

    new_revision(
        &pool,
        &store,
        &a.document_id,
        b"Orchard schedule replaced",
        None,
        None,
    )
    .unwrap();
    for (doc, original) in [(&a, &version_a), (&b, &version_b)] {
        let row = citations
            .iter()
            .find(|row| row["ref_id"] == doc.document_id.as_str())
            .unwrap();
        assert_eq!(row["version"], doc.revision_id.as_str());
        assert_eq!(
            row["content_hash"],
            database::sha256_hex(original.as_bytes())
        );
        let args = [
            "--manifest-id",
            manifest,
            "--item-id",
            row["item_id"].as_str().unwrap(),
        ];
        assert_eq!(
            json(call("expand", "library", &args))["body"],
            original.as_str()
        );
        assert!(!call("expand", "other", &args).status.success());
    }
    assert!(!call(
        "assemble",
        "library",
        &[
            "--task-id",
            "reading",
            "--document-id",
            private.document_id.as_str(),
        ]
    )
    .status
    .success());
}
