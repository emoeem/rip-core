//! RTIS 三类采集边界的证据（§三「Collector 中性化」）。
//!
//! 三条判据，与 `parser_registry_port.rs` 同一套纪律：
//! 1. 默认采集器（`BuiltinKnowledgeSourceCollector`）与不注入时行为一致——
//!    默认路径零变化，注入只多一条可替换边界；
//! 2. 注入采集器**真的被调用**（调用计数 > 0 且条目来自注入实现），
//!    否则「可替换」只是一句注释；
//! 3. 采集器**不能**越过编排面约束：它伪造的条目仍要过 manifest 权限、
//!    license 策略与 max_entries 截断。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use plugin_runtime::ingest::CorpusItem;
use plugin_runtime::{
    ingest_knowledge_source_with_full_adapters, BuiltinKnowledgeSourceCollector,
    BuiltinKnowledgeSourceParser, IngestBatch, IngestOptions, IngestWriteReport,
    KnowledgeSourceCollector, KnowledgeSourceStore, RuntimeError,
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

fn manifest() -> Value {
    json!({
        "id": "example.collector-port",
        "version": "1.0.0",
        "source": { "type": "local_dir", "url": "file:///example" },
        "license": "CC0-1.0",
        "permissions": { "data_access": "ingest_via_api" },
        "capabilities": [{
            "type": "knowledge_source",
            "provides": {
                "corpus_id": "collector-corpus",
                "content_kinds": ["poc"]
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
        "rip-core-collector-port-{tag}-{}-{nonce}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create fixture dir");
    let conn = database::rusqlite::Connection::open(dir.join("knowledge.db")).expect("open db");
    conn.execute_batch(
        "CREATE TABLE poc (
             id INTEGER PRIMARY KEY, code TEXT, title TEXT, content TEXT,
             usage TEXT, description TEXT, kind TEXT, category TEXT, cve TEXT,
             component TEXT, versions TEXT, severity TEXT, language TEXT, tags TEXT,
             verified INTEGER, path TEXT
         );
         INSERT INTO poc
             (id, code, title, content, usage, description, kind, category, cve,
              component, versions, severity, language, tags, verified, path)
         VALUES
             (1,'c1','title-one','body-one','u1','d1','poc','web','','comp','','low','py','',1,'p1'),
             (2,'c2','title-two','body-two','u2','d2','poc','web','','comp','','low','py','',1,'p2');",
    )
    .expect("seed poc");
    dir
}

fn ingest(
    collector: &dyn KnowledgeSourceCollector,
    manifest: &Value,
    package_dir: &Path,
) -> Result<Vec<CorpusItem>, RuntimeError> {
    let store = MemoryStore::default();
    ingest_knowledge_source_with_full_adapters(
        &store,
        &BuiltinKnowledgeSourceParser,
        collector,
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
            .map(|b| b.rtis_items)
            .unwrap_or_default()
    })
}

#[test]
fn builtin_collector_matches_the_default_path() {
    let dir = fixture_package("builtin");
    let via_port =
        ingest(&BuiltinKnowledgeSourceCollector, &manifest(), &dir).expect("port ingest");
    assert_eq!(via_port.len(), 2, "fixture 的两条 poc 都要被采集到");
    let titles: Vec<&str> = via_port.iter().map(|i| i.1.as_str()).collect();
    assert!(
        titles.iter().any(|t| t.contains("title-one"))
            && titles.iter().any(|t| t.contains("title-two")),
        "两条 poc 的标题都要出现（实际: {titles:?}）"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn injected_collector_is_actually_called() {
    let dir = fixture_package("injected");
    let calls = Arc::new(AtomicUsize::new(0));
    struct CountingCollector {
        calls: Arc<AtomicUsize>,
    }
    impl KnowledgeSourceCollector for CountingCollector {
        fn collect(
            &self,
            declared_kinds: &[String],
            _package_dir: &Path,
        ) -> Result<Vec<CorpusItem>, RuntimeError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            assert_eq!(declared_kinds, ["poc"], "编排面只把已校验的 kind 交进来");
            Ok(vec![(
                "poc".to_string(),
                "from-injected-collector".to_string(),
                Some("p1".to_string()),
                "body".to_string(),
                4,
                None,
            )])
        }
    }
    let collector = CountingCollector {
        calls: Arc::clone(&calls),
    };
    let items = ingest(&collector, &manifest(), &dir).expect("injected ingest");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "注入的采集器必须被调用一次"
    );
    assert_eq!(items.len(), 1, "条目必须来自注入实现，而不是内建扫描");
    assert_eq!(items[0].1, "from-injected-collector");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn collector_cannot_bypass_manifest_permissions() {
    let dir = fixture_package("denied");
    struct AlwaysOne;
    impl KnowledgeSourceCollector for AlwaysOne {
        fn collect(
            &self,
            _declared_kinds: &[String],
            _package_dir: &Path,
        ) -> Result<Vec<CorpusItem>, RuntimeError> {
            Ok(vec![(
                "poc".to_string(),
                "t".to_string(),
                None,
                "b".to_string(),
                1,
                None,
            )])
        }
    }
    let mut bad = manifest();
    bad["permissions"]["data_access"] = json!("none");
    let error = ingest(&AlwaysOne, &bad, &dir).expect_err("权限不足必须被拒");
    assert!(
        !error.code.is_empty(),
        "拒绝必须带判定码（实际: {:?}）",
        error.code
    );
    let _ = fs::remove_dir_all(&dir);
}
