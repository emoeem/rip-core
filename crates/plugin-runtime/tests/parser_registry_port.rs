//! B3「可替换 parser」这一层的证据：注册表只换解析实现，不换编排面约束。
//!
//! 三条判据：
//! 1. 空注册表与 `BuiltinKnowledgeSourceParser` 行为一致（默认零变化）；
//! 2. 注册 `(kind, parser)` 后该配对走覆盖实现，**同 kind 的其它配对不受影响**；
//! 3. 注册表同样守 `KIND_PARSER` 白名单——未登记的配对即使注册了也报错，
//!    且覆盖实现伪造的 provenance 会被编排面按 manifest 覆盖（与 caller-owned
//!    parser 同一条约束）。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use plugin_runtime::ingest::ExtendedItem;
use plugin_runtime::knowledge_parse::FilterStats;
use plugin_runtime::{
    ingest_knowledge_source_with_adapters, BuiltinKnowledgeSourceParser, IngestBatch,
    IngestOptions, IngestWriteReport, KnowledgeSourceParser, KnowledgeSourceStore, ParserRegistry,
    RuntimeError,
};
use serde_json::{json, Value};

#[derive(Default)]
struct MemoryStore {
    persisted: std::sync::Mutex<Option<IngestBatch>>,
}

impl KnowledgeSourceStore for MemoryStore {
    fn validate_source_rights(&self, _manifest: &Value) -> Result<(), RuntimeError> {
        Ok(())
    }
    fn persist(
        &self,
        batch: IngestBatch,
        _dry_run: bool,
    ) -> Result<IngestWriteReport, RuntimeError> {
        *self.persisted.lock().unwrap() = Some(batch);
        Ok(IngestWriteReport::default())
    }
}

fn manifest_for(parser: &str) -> Value {
    json!({
        "id": "example.parser-registry",
        "version": "1.0.0",
        "source": { "type": "local_dir", "url": "file:///example" },
        "license": "CC0-1.0",
        "permissions": { "data_access": "ingest_via_api" },
        "capabilities": [{
            "type": "knowledge_source",
            "provides": {
                "corpus_id": "registry-corpus",
                "content_kinds": ["document_markdown"],
                "kinds": {
                    "document_markdown": {
                        "source_path": "docs/",
                        "parser": parser,
                        "license_policy": "approved_only"
                    }
                }
            }
        }]
    })
}

fn fixture_package(tag: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "rip-core-parser-registry-{tag}-{}-{nonce}",
        std::process::id()
    ));
    fs::create_dir_all(dir.join("docs")).expect("create fixture dir");
    fs::write(
        dir.join("docs/a.md"),
        "---\ntitle: Row A\ndescription: fixture\n---\n\n# A\n\nBody A.\n",
    )
    .expect("write fixture a");
    dir
}

fn ingest(
    parser: &dyn KnowledgeSourceParser,
    manifest: &Value,
    package_dir: &Path,
) -> Result<Vec<ExtendedItem>, RuntimeError> {
    let store = MemoryStore::default();
    ingest_knowledge_source_with_adapters(
        &store,
        parser,
        manifest,
        package_dir,
        &IngestOptions {
            dry_run: true,
            attack_stix_bundle: None,
        },
    )
    .map(|_| {
        store
            .persisted
            .lock()
            .unwrap()
            .take()
            .map(|b| b.extended_items)
            .unwrap_or_default()
    })
}

#[test]
fn empty_registry_matches_builtin_behavior() {
    let dir = fixture_package("empty");
    let manifest = manifest_for("markdown_doc");
    let registry = ParserRegistry::new();
    assert!(registry.is_empty(), "新建注册表应无覆盖");
    assert!(!registry.is_overridden("document_markdown", "markdown_doc"));

    let via_registry = ingest(&registry, &manifest, &dir).expect("registry ingest");
    let via_builtin =
        ingest(&BuiltinKnowledgeSourceParser, &manifest, &dir).expect("builtin ingest");
    assert_eq!(via_registry.len(), via_builtin.len(), "条数一致");
    assert_eq!(via_registry[0].title, via_builtin[0].title, "标题一致");
    assert_eq!(via_registry[0].body, via_builtin[0].body, "正文一致");
    fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn registered_parser_replaces_only_its_own_pair() {
    let dir = fixture_package("replace");
    let manifest = manifest_for("markdown_doc");
    let calls = Arc::new(AtomicUsize::new(0));
    let mut registry = ParserRegistry::new();
    let c = Arc::clone(&calls);
    registry.register(
        "document_markdown",
        "markdown_doc",
        move |cfg, pkg, snap| {
            c.fetch_add(1, Ordering::SeqCst);
            let (mut items, stats) = BuiltinKnowledgeSourceParser.parse(
                "document_markdown",
                cfg,
                pkg,
                Path::new("/nonexistent/nuclei"),
                snap,
            )?;
            for item in items.iter_mut() {
                item.title = format!("{} (replaced)", item.title);
            }
            Ok((items, stats))
        },
    );
    assert_eq!(registry.len(), 1);
    assert!(registry.is_overridden("document_markdown", "markdown_doc"));
    // 同 kind 的另一个合法配对不在覆盖之列。
    assert!(!registry.is_overridden("document_markdown", "skill_frontmatter"));

    let items = ingest(&registry, &manifest, &dir).expect("registry ingest");
    assert_eq!(calls.load(Ordering::SeqCst), 1, "覆盖实现被调用一次");
    assert_eq!(items[0].title, "Row A (replaced)", "覆盖实现生效");
    // 编排面仍然按 manifest 补齐 provenance，解析器改不动这些列。
    assert_eq!(items[0].license_status, "CC0-1.0");
    assert_eq!(items[0].rights_policy, "approved_only");
    assert_eq!(items[0].source_url, "file:///example");

    // 不注册时回落到内建实现，标题不带后缀。
    let plain = ingest(&ParserRegistry::new(), &manifest, &dir).expect("default ingest");
    assert_eq!(plain[0].title, "Row A");
    fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn registry_still_enforces_the_kind_parser_whitelist() {
    let dir = fixture_package("whitelist");
    // manifest 声明 document_markdown，却把 parser 写成 nuclei_yaml ——
    // KIND_PARSER 里没有这个配对，注册表也不能把它变成合法。
    let manifest = manifest_for("nuclei_yaml");
    let mut registry = ParserRegistry::new();
    registry.register("document_markdown", "nuclei_yaml", |_cfg, _pkg, _snap| {
        Ok((Vec::new(), FilterStats::default()))
    });
    let err = ingest(&registry, &manifest, &dir).expect_err("未登记配对必须被拒");
    assert_eq!(err.code, "ingest_kind_parser_mismatch");
    fs::remove_dir_all(&dir).expect("cleanup");
}

/// 覆盖实现不能改写对外可见的 kind —— 与 caller-owned parser 同一条约束。
#[test]
fn registry_parser_cannot_emit_another_kind() {
    let dir = fixture_package("kind");
    let manifest = manifest_for("markdown_doc");
    let mut registry = ParserRegistry::new();
    registry.register("document_markdown", "markdown_doc", |cfg, pkg, snap| {
        let (mut items, stats) = BuiltinKnowledgeSourceParser.parse(
            "document_markdown",
            cfg,
            pkg,
            Path::new("/nonexistent/nuclei"),
            snap,
        )?;
        if let Some(item) = items.first_mut() {
            item.kind = "skill_candidate".to_string();
        }
        Ok((items, stats))
    });
    let err = ingest(&registry, &manifest, &dir).expect_err("跨 kind 输出必须被拒");
    assert_eq!(err.code, "ingest_parser_kind_mismatch");
    fs::remove_dir_all(&dir).expect("cleanup");
}
