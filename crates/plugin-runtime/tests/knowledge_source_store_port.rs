//! External-consumer proof for the plugin knowledge-source persistence port.

use std::fs;
use std::path::Path;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Mutex,
};
use std::time::{SystemTime, UNIX_EPOCH};

use plugin_runtime::ingest::{ExtendedItem, KindConfig, SnapshotCtx};
use plugin_runtime::knowledge_parse::FilterStats;
use plugin_runtime::{
    ingest_knowledge_source_with_adapters, ingest_knowledge_source_with_store,
    BuiltinKnowledgeSourceParser, IngestBatch, IngestOptions, IngestWriteReport,
    KnowledgeSourceParser, KnowledgeSourceStore, RuntimeError,
};
use serde_json::{json, Value};

struct CountingParser {
    calls: Arc<AtomicUsize>,
}

impl KnowledgeSourceParser for CountingParser {
    fn parse(
        &self,
        kind: &str,
        config: &KindConfig,
        package_dir: &Path,
        nuclei_template_root: &Path,
        snapshot: &SnapshotCtx,
    ) -> Result<(Vec<ExtendedItem>, FilterStats), RuntimeError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let (mut items, stats) = BuiltinKnowledgeSourceParser.parse(
            kind,
            config,
            package_dir,
            nuclei_template_root,
            snapshot,
        )?;
        if let Some(item) = items.first_mut() {
            // A custom parser may provide content, but not authoritatively
            // rewrite the source's license, rights policy or provenance.
            item.license_status = "FORGED".to_string();
            item.rights_policy = "catalog_only".to_string();
            item.source_type = "remote_git".to_string();
            item.source_url = "https://forged.invalid".to_string();
            item.source_path = "../../outside".to_string();
            item.source_commit = Some("forged-commit".to_string());
        }
        Ok((items, stats))
    }
}

#[derive(Default)]
struct MemoryStore {
    validated: Mutex<bool>,
    persisted: Mutex<Option<(IngestBatch, bool)>>,
}

impl KnowledgeSourceStore for MemoryStore {
    fn validate_source_rights(&self, manifest: &Value) -> Result<(), RuntimeError> {
        if manifest["permissions"]["data_access"] != "ingest_via_api" {
            return Err(RuntimeError::new(
                "rights_denied",
                "ingest permission missing",
            ));
        }
        *self.validated.lock().unwrap() = true;
        Ok(())
    }

    fn persist(
        &self,
        batch: IngestBatch,
        dry_run: bool,
    ) -> Result<IngestWriteReport, RuntimeError> {
        *self.persisted.lock().unwrap() = Some((batch, dry_run));
        Ok(IngestWriteReport::default())
    }
}

#[test]
fn caller_owned_parser_and_store_can_drive_the_ingestion_orchestrator() {
    let store = MemoryStore::default();
    let parser_calls = Arc::new(AtomicUsize::new(0));
    let parser = CountingParser {
        calls: Arc::clone(&parser_calls),
    };
    let manifest = json!({
        "id": "example.knowledge-source",
        "version": "1.2.3",
        "source": { "type": "local_dir", "url": "file:///example" },
        "license": "CC0-1.0",
        "permissions": { "data_access": "ingest_via_api" },
        "capabilities": [{
            "type": "knowledge_source",
            "provides": {
                "corpus_id": "example-corpus",
                "content_kinds": ["document_markdown"],
                "kinds": {
                    "document_markdown": {
                        "source_path": "docs/",
                        "parser": "markdown_doc",
                        "license_policy": "approved_only"
                    }
                }
            }
        }]
    });
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock after epoch")
        .as_nanos();
    let package_dir = std::env::temp_dir().join(format!(
        "rip-core-store-port-{}-{nonce}",
        std::process::id()
    ));
    fs::create_dir_all(package_dir.join("docs")).expect("create fixture directory");
    fs::write(
        package_dir.join("docs/guide.md"),
        "---\ntitle: Adapter Boundary\ndescription: parser output fixture\n---\n\n# Ingestion\n\nParsed body.\n",
    )
    .expect("write Markdown fixture");

    let report = ingest_knowledge_source_with_adapters(
        &store,
        &parser,
        &manifest,
        &package_dir,
        &IngestOptions {
            dry_run: true,
            attack_stix_bundle: None,
        },
    )
    .expect("caller-provided store should receive the parsed batch");

    assert_eq!(report.plugin_id, "example.knowledge-source");
    assert_eq!(report.plugin_version, "1.2.3");
    assert_eq!(report.corpus_id, "example-corpus");
    assert!(report.dry_run);
    assert!(*store.validated.lock().unwrap());
    assert_eq!(parser_calls.load(Ordering::SeqCst), 1);

    let persisted = store.persisted.lock().unwrap();
    let (batch, dry_run) = persisted.as_ref().expect("store.persist must be called");
    assert_eq!(batch.plugin_id, "example.knowledge-source");
    assert_eq!(batch.plugin_version, "1.2.3");
    assert_eq!(batch.corpus_id, "example-corpus");
    assert!(batch.rtis_items.is_empty());
    assert_eq!(batch.extended_items.len(), 1);
    assert_eq!(batch.extended_items[0].kind, "document_markdown");
    assert_eq!(batch.extended_items[0].title, "Adapter Boundary");
    assert!(batch.extended_items[0].body.contains("Parsed body."));
    assert_eq!(batch.extended_items[0].license_status, "CC0-1.0");
    assert_eq!(batch.extended_items[0].rights_policy, "approved_only");
    assert_eq!(batch.extended_items[0].source_type, "local_dir");
    assert_eq!(batch.extended_items[0].source_url, "file:///example");
    assert_eq!(batch.extended_items[0].source_path, "docs/");
    assert!(batch.extended_items[0].source_commit.is_none());
    assert!(*dry_run, "dry-run intent must be forwarded to the adapter");
    drop(persisted);
    fs::remove_dir_all(package_dir).expect("remove only this test's temporary fixture");
}

struct WrongKindParser;

impl KnowledgeSourceParser for WrongKindParser {
    fn parse(
        &self,
        kind: &str,
        config: &KindConfig,
        package_dir: &Path,
        nuclei_template_root: &Path,
        snapshot: &SnapshotCtx,
    ) -> Result<(Vec<ExtendedItem>, FilterStats), RuntimeError> {
        let (mut items, stats) = BuiltinKnowledgeSourceParser.parse(
            kind,
            config,
            package_dir,
            nuclei_template_root,
            snapshot,
        )?;
        if let Some(item) = items.first_mut() {
            item.kind = "skill_candidate".to_string();
        }
        Ok((items, stats))
    }
}

#[test]
fn parser_cannot_emit_an_item_for_another_content_kind() {
    let store = MemoryStore::default();
    let manifest = json!({
        "id": "example.wrong-parser-kind",
        "version": "1.0.0",
        "source": { "type": "local_dir", "url": "file:///example" },
        "license": "CC0-1.0",
        "permissions": { "data_access": "ingest_via_api" },
        "capabilities": [{
            "type": "knowledge_source",
            "provides": {
                "corpus_id": "wrong-kind",
                "content_kinds": ["document_markdown"],
                "kinds": {
                    "document_markdown": {
                        "source_path": "docs/",
                        "parser": "markdown_doc",
                        "license_policy": "approved_only"
                    }
                }
            }
        }]
    });
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock after epoch")
        .as_nanos();
    let package_dir = std::env::temp_dir().join(format!(
        "rip-core-parser-kind-{}-{nonce}",
        std::process::id()
    ));
    fs::create_dir_all(package_dir.join("docs")).expect("create fixture directory");
    fs::write(package_dir.join("docs/guide.md"), "# Guide\n\nBody.\n")
        .expect("write Markdown fixture");

    let error = ingest_knowledge_source_with_adapters(
        &store,
        &WrongKindParser,
        &manifest,
        &package_dir,
        &IngestOptions::default(),
    )
    .expect_err("parser must not change the declared content kind");
    assert_eq!(error.code, "ingest_parser_kind_mismatch");
    assert!(store.persisted.lock().unwrap().is_none());
    fs::remove_dir_all(package_dir).expect("remove only this test's temporary fixture");
}

#[derive(Default)]
struct RejectingRightsStore {
    persist_called: std::sync::atomic::AtomicBool,
}

impl KnowledgeSourceStore for RejectingRightsStore {
    fn validate_source_rights(&self, _manifest: &Value) -> Result<(), RuntimeError> {
        Err(RuntimeError::new(
            "source_rights_rejected",
            "adapter rejected unapproved source rights",
        ))
    }

    fn persist(
        &self,
        _batch: IngestBatch,
        _dry_run: bool,
    ) -> Result<IngestWriteReport, RuntimeError> {
        self.persist_called
            .store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(IngestWriteReport::default())
    }
}

#[test]
fn source_rights_failure_stops_before_persistence() {
    let store = RejectingRightsStore::default();
    let manifest = json!({
        "id": "example.rejected-source",
        "version": "1.0.0",
        "permissions": { "data_access": "ingest_via_api" },
        "capabilities": [{
            "type": "knowledge_source",
            "provides": { "corpus_id": "rejected", "content_kinds": [] }
        }]
    });

    let error = ingest_knowledge_source_with_store(
        &store,
        &manifest,
        &std::env::temp_dir(),
        &IngestOptions::default(),
    )
    .expect_err("source rights rejection must fail closed");

    assert_eq!(error.code, "source_rights_rejected");
    assert!(!store
        .persist_called
        .load(std::sync::atomic::Ordering::SeqCst));
}

#[derive(Default)]
struct CountingStore {
    validation_called: std::sync::atomic::AtomicBool,
    persist_called: std::sync::atomic::AtomicBool,
}

impl KnowledgeSourceStore for CountingStore {
    fn validate_source_rights(&self, _manifest: &Value) -> Result<(), RuntimeError> {
        self.validation_called
            .store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    fn persist(
        &self,
        _batch: IngestBatch,
        _dry_run: bool,
    ) -> Result<IngestWriteReport, RuntimeError> {
        self.persist_called
            .store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(IngestWriteReport::default())
    }
}

#[test]
fn manifest_permission_gate_runs_before_any_adapter_call() {
    let store = CountingStore::default();
    let manifest = json!({
        "id": "example.read-only-source",
        "version": "1.0.0",
        "permissions": { "data_access": "read_only" },
        "capabilities": [{
            "type": "knowledge_source",
            "provides": { "corpus_id": "read-only", "content_kinds": [] }
        }]
    });

    let error = ingest_knowledge_source_with_store(
        &store,
        &manifest,
        &std::env::temp_dir(),
        &IngestOptions::default(),
    )
    .expect_err("read-only plugin must not reach a store adapter");

    assert_eq!(error.code, "ingest_permission_denied");
    assert!(!store
        .validation_called
        .load(std::sync::atomic::Ordering::SeqCst));
    assert!(!store
        .persist_called
        .load(std::sync::atomic::Ordering::SeqCst));
}
