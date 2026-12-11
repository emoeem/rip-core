//! Adapter integration tests for the typed retrieval contract (v2).
//!
//! 三件事必须成立：
//! 1. `to_v1_query` 把每个可表达的请求字段都搬到 v1 `SearchQuery`（漏搬 = 过滤
//!    被静默丢弃，测试逐字段断言就是为了钉死这一点）；
//! 2. 同一查询走 v1 `Retrieval::search` 与 v2 `search_v2` 得到**逐位相同**的
//!    `resource_id` 序列（这是「v2 是 v1 的 typed 镜像」的硬判据）；
//! 3. 非法请求在触碰索引之前就被拒（用一个根本没建过索引的库当负控：如果
//!    validate 在 search 之后，这里会先撞 `IndexNotReady` 而不是 `Invalid`）。

use database::{DbPath, Pool, PoolConfig};
use knowledge_contracts::error::ContractError;
use knowledge_contracts::retrieval::Retrieval;
use knowledge_contracts::retrieval_v2::{RetrievalFiltersV2, RetrievalRequestV2, RetrievalV2};
use search_engine::contract_adapter_v2::to_v1_query;
use search_engine::{SearchEngine, SearchIndex, SearchQuery};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn tmp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "rip-retrieval-v2-adapter-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn writable(path: &Path) -> Pool {
    Pool::open(PoolConfig {
        path: DbPath::File(path.to_path_buf()),
        readonly: false,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    })
    .unwrap()
}

/// 与 `rebuild_after_restore.rs` 同款文件库三源夹具（三行 resource + github_metadata），
/// 另加两行不同 governance/grade 的资源，让「过滤有没有生效」可判。
fn fixture(dir: &Path, tag: &str) -> (Pool, Pool, Pool) {
    let platform = writable(&dir.join(format!("platform-{tag}.db")));
    platform
        .with_conn(|c| {
            c.execute_batch(
                "CREATE TABLE resource (
                   resource_id TEXT PRIMARY KEY, canonical_url TEXT NOT NULL,
                   resource_type TEXT NOT NULL, name TEXT NOT NULL, description TEXT,
                   lifecycle TEXT NOT NULL, governance TEXT NOT NULL,
                   quality_final_score REAL, quality_grade TEXT);
                 CREATE TABLE resource_source (
                   id INTEGER PRIMARY KEY, resource_id TEXT NOT NULL,
                   source_repository TEXT NOT NULL, source_file TEXT NOT NULL,
                   source_section TEXT NOT NULL, source_position INTEGER);
                 INSERT INTO resource VALUES
                   ('gh:a/fuzz-tool', 'https://github.com/a/fuzz-tool', 'github_repo',
                    'Fuzz Tool', 'a fuzzing tool for payloads 渗透', 'INDEXED', 'ACTIVE',
                    80.0, 'B'),
                   ('gh:b/cjk-tool', 'https://github.com/b/cjk-tool', 'github_repo',
                    '中文代理工具', '端口扫描与代理', 'INDEXED', 'ACTIVE', 70.0, 'C'),
                   ('gh:c/quarantined', 'https://github.com/c/q', 'github_repo',
                    'Quarantined', 'fuzzing but hidden', 'INDEXED', 'QUARANTINED',
                    95.0, 'A'),
                   ('gh:d/candidate', 'https://github.com/d/c', 'github_repo',
                    'Candidate Fuzz', 'fuzzing candidate row', 'INDEXED', 'CANDIDATE',
                    50.0, 'C'),
                   ('gh:e/tool-url', 'https://example.test/tool', 'url',
                    'Example Fuzzing Tool', 'another fuzzing page', 'INDEXED', 'ACTIVE',
                    85.0, 'A');
                 INSERT INTO resource_source VALUES
                   (1, 'gh:a/fuzz-tool', 'Hack-with-Github/Awesome-Hacking', 'README.md',
                    'Awesome Repositories', 24),
                   (2, 'gh:b/cjk-tool', 'Org/Chinese-List', 'README.md', '常用工具', 1);",
            )
        })
        .unwrap();
    let catalog = writable(&dir.join(format!("catalog-{tag}.db")));
    catalog
        .with_conn(|c| {
            c.execute_batch(
                "CREATE TABLE github_metadata (
                   resource_id TEXT PRIMARY KEY, topics TEXT, language TEXT,
                   license_status TEXT, maintenance_status TEXT);
                 INSERT INTO github_metadata VALUES
                   ('gh:a/fuzz-tool', '[\"fuzzing\",\"security\"]', 'Python',
                    'IDENTIFIED', 'ACTIVE'),
                   ('gh:d/candidate', '[\"fuzzing\"]', 'Go', 'NO_LICENSE_FILE', 'STALE'),
                   ('gh:c/quarantined', '[\"fuzzing\"]', null, null, null);",
            )
        })
        .unwrap();
    let index = writable(&dir.join(format!("index-{tag}.db")));
    (platform, catalog, index)
}

fn base_request() -> RetrievalRequestV2 {
    RetrievalRequestV2 {
        keywords: vec!["fuzzing".to_string()],
        filters: RetrievalFiltersV2::default(),
        limit: 50,
        offset: 0,
        workspace_id: "default".to_string(),
    }
}

#[test]
fn to_v1_query_maps_every_field() {
    let mut request = base_request();
    request.keywords = vec!["fuzzing".to_string(), "端口".to_string()];
    request.limit = 7;
    request.offset = 3;
    request.filters.resource_type = Some("github_repo".to_string());
    request.filters.license_status = Some("IDENTIFIED".to_string());
    request.filters.governance = Some("ACTIVE".to_string());
    // 0.65 = B 带下界，可精确投影成 quality_grade = 'B'。
    request.filters.min_quality = Some(0.65);
    request.workspace_id = "tenant-a".to_string();

    let query = to_v1_query(&request);

    assert_eq!(
        query.keywords,
        vec!["fuzzing".to_string(), "端口".to_string()]
    );
    assert_eq!(query.limit, 7);
    assert_eq!(query.offset, 3);
    assert_eq!(query.filters.resource_type.as_deref(), Some("github_repo"));
    assert_eq!(query.filters.license_status.as_deref(), Some("IDENTIFIED"));
    assert!(
        !query.filters.include_candidates,
        "governance=ACTIVE 必须映射成 include_candidates=false"
    );
    assert_eq!(query.filters.grade.as_deref(), Some("B"));
    // 其余 v1 过滤维度一律不应被 v2 请求意外打开。
    assert_eq!(query.filters.maintenance_status, None);
    assert_eq!(query.filters.nuclei_severity, None);
    assert_eq!(query.filters.evidence_level, None);
}

#[test]
fn v2_search_returns_same_hits_as_v1_adapter() {
    let dir = tmp_dir("parity");
    let (platform, catalog, index) = fixture(&dir, "parity");
    SearchIndex::build(&platform, &catalog, &index).unwrap();
    let engine = SearchEngine::new(index.clone());

    let request = base_request();
    let v2 = engine.search_v2(&request).unwrap();

    // v1 走 JSON：把同一个请求按 v1 能接受的形状喂进去。
    let v1_query = to_v1_query(&request);
    let payload = serde_json::to_value(&v1_query).unwrap();
    let v1_hits = Retrieval::search(&engine, &payload).unwrap();

    let v2_ids: Vec<String> = v2.hits.iter().map(|h| h.resource_id.clone()).collect();
    let v1_ids: Vec<String> = v1_hits
        .iter()
        .map(|hit| {
            hit.get("resource_id")
                .and_then(|v| v.as_str())
                .expect("v1 hit must carry resource_id")
                .to_string()
        })
        .collect();

    assert!(!v2_ids.is_empty(), "parity fixture must produce hits");
    assert_eq!(
        v2_ids, v1_ids,
        "v2 must return the exact same ordered resource_id sequence as v1"
    );
    assert_eq!(v2.hits.len() as u64, v1_ids.len() as u64);
    assert_eq!(v2.total, v2.hits.len() as u64, "fixture fits in one page");

    // 命中是 ACTIVE 行：QUARANTINED 的 'fuzzing but hidden' 不该出现。
    assert!(
        !v2_ids.contains(&"gh:c/quarantined".to_string()),
        "quarantined row must stay invisible"
    );

    // v2 的 typed 字段与 v1 输出的同名字段逐个对齐（防止映射时串字段）。
    for (typed, raw) in v2.hits.iter().zip(v1_hits.iter()) {
        assert_eq!(
            Some(typed.name.as_str()),
            raw.get("name").and_then(|v| v.as_str())
        );
        assert_eq!(
            Some(typed.canonical_url.as_str()),
            raw.get("canonical_url").and_then(|v| v.as_str())
        );
        assert_eq!(
            Some(typed.resource_type.as_str()),
            raw.get("resource_type").and_then(|v| v.as_str())
        );
        let raw_score = raw
            .get("score")
            .and_then(|v| v.as_f64())
            .expect("v1 hit score");
        assert!((typed.score - raw_score).abs() < 1e-9);
    }
}

#[test]
fn v2_filters_match_a_hand_built_v1_query() {
    // parity 测试两侧都用 `to_v1_query`，所以它证明的是「同一查询两侧一致」，
    // 不能证明过滤字段真的搬过去了。这里换成**手写**的 v1 `SearchQuery`：
    // 如果 `to_v1_query` 漏搬某个过滤维度，两条结果就会分叉。
    let dir = tmp_dir("hand-built");
    let (platform, catalog, index) = fixture(&dir, "hand-built");
    SearchIndex::build(&platform, &catalog, &index).unwrap();
    let engine = SearchEngine::new(index.clone());

    let mut request = base_request();
    request.filters.resource_type = Some("url".to_string());

    let mut hand_built = SearchQuery::new(vec!["fuzzing".to_string()]);
    hand_built.filters.resource_type = Some("url".to_string());
    hand_built.limit = request.limit as usize;
    hand_built.offset = request.offset as usize;

    let v2_ids: Vec<String> = engine
        .search_v2(&request)
        .unwrap()
        .hits
        .into_iter()
        .map(|h| h.resource_id)
        .collect();
    let expected: Vec<String> = engine
        .search(&hand_built)
        .unwrap()
        .hits
        .into_iter()
        .map(|h| h.resource_id)
        .collect();

    assert_eq!(v2_ids, expected, "v2 filter must reach the engine intact");
    // 判别力：这个过滤确实把结果收窄到了 url 行，否则上面的相等没意义。
    assert_eq!(v2_ids, vec!["gh:e/tool-url".to_string()]);

    // grade 过滤同理（0.80 -> A 带）：手写 SearchQuery 用 grade='A'。
    let mut grade_request = base_request();
    grade_request.filters.min_quality = Some(0.80);
    let mut grade_query = SearchQuery::new(vec!["fuzzing".to_string()]);
    grade_query.filters.grade = Some("A".to_string());
    grade_query.limit = grade_request.limit as usize;
    let v2_grade: Vec<String> = engine
        .search_v2(&grade_request)
        .unwrap()
        .hits
        .into_iter()
        .map(|h| h.resource_id)
        .collect();
    let expected_grade: Vec<String> = engine
        .search(&grade_query)
        .unwrap()
        .hits
        .into_iter()
        .map(|h| h.resource_id)
        .collect();
    assert_eq!(v2_grade, expected_grade);
    assert_eq!(v2_grade, vec!["gh:e/tool-url".to_string()]);
}

#[test]
fn v2_rejects_invalid_request_before_touching_index() {
    // 负控：这个库从来没建过索引。若 validate 晚于 search，错误会是
    // IndexNotReady/Io；能拿到 Invalid 就证明校验发生在开库之前。
    let dir = tmp_dir("negative-control");
    let unbuilt = writable(&dir.join("index-never-built.db"));
    let engine = SearchEngine::new(unbuilt.clone());

    let mut request = base_request();
    request.limit = 0;

    match engine.search_v2(&request) {
        Err(ContractError::Invalid { module, reason }) => {
            assert_eq!(module, "retrieval");
            assert!(
                reason.contains("limit"),
                "reason should name the failing field, got {reason}"
            );
        }
        other => panic!("expected Invalid before index access, got {other:?}"),
    }

    // 对照：同一未建索引的引擎跑合法请求，就必须在索引层失败——
    // 证明上一条的 Invalid 不是「引擎永远报 Invalid」造成的假绿。
    match engine.search_v2(&base_request()) {
        Err(ContractError::Invalid { module, .. }) => {
            panic!("valid request must not be rejected by the contract layer (module={module})")
        }
        Err(_) => {}
        Ok(_) => panic!("valid request against an unbuilt index must fail at the index"),
    }

    // 纯逻辑二次确认：v1 直接把 limit=0 交给引擎会先撞 ensure_ready，
    // v2 的顺序差异由此可辨。
    let mut v1_query = SearchQuery::new(vec!["fuzzing".to_string()]);
    v1_query.limit = 0;
    assert!(engine.search(&v1_query).is_err());
}
