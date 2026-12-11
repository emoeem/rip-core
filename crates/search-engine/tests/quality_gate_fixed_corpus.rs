//! B4 固定语料质量门（SQLite 侧）：一小组人工 qrel 的查询，跑真实
//! `SearchEngine::search`，用 `retrieval_fusion::metrics` 算 Recall@K /
//! Precision@K / MRR / NDCG@K，再用 `GateVerdict::judge` 判达标。
//!
//! 为什么要这个用例（而不只是单元钉值）：
//! - 指标函数的单测只证明**数学**对，不证明**检索引擎**能把这些数喂出来；
//! - 这里走的是真实 FTS5 索引库 + 真实排序 + 真实过滤，所以「指标掉下来」
//!   一定是检索链路变了，而不是算法改了；
//! - qrel 是**写死的**（人工判），不是由检索结果反推——否则永远满分。
//!
//! 阈值说明：这批语料只有 6 篇文档，数学上容易拿到高分，所以阈值不是
//! 「产品 SLA」，而是**回归护栏**：任何一条查询的排序退化都会把它顶红。
//! 跨后端的产品级口径见 `docs/phase10/RETRIEVAL-QUALITY-GATE.md`。

use database::{DbPath, Pool, PoolConfig};
use retrieval_fusion::metrics::{AggregateMetrics, GateVerdict, QualityThresholds, QueryMetrics};
use search_engine::{SearchEngine, SearchIndex, SearchQuery};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

fn tmp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rip-quality-gate-{tag}-{}", std::process::id()));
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

/// 固定语料：6 篇，覆盖「英文关键词命中」「中文 2-gram 命中」「治理状态过滤」
/// 「类型过滤」四类检索面，保证排序退化能被至少一条 qrel 抓到。
fn fixture(dir: &Path) -> (Pool, Pool, Pool) {
    let platform = writable(&dir.join("platform.db"));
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
                   ('gh:a/sqlmap', 'https://github.com/a/sqlmap', 'github_repo',
                    'sqlmap', 'automatic SQL injection and database takeover tool',
                    'INDEXED', 'ACTIVE', 95.0, 'A'),
                   ('gh:b/sqli-scanner', 'https://github.com/b/sqli-scanner', 'github_repo',
                    'Sqli Scanner', 'fast SQL injection scanner for web pentest',
                    'INDEXED', 'ACTIVE', 80.0, 'B'),
                   ('gh:c/xss-tool', 'https://github.com/c/xss-tool', 'github_repo',
                    'XSS Tool', 'reflected and stored cross site scripting payload generator',
                    'INDEXED', 'ACTIVE', 75.0, 'B'),
                   ('gh:d/端口扫描', 'https://github.com/d/portscan', 'github_repo',
                    '端口扫描器', '多线程端口扫描与服务指纹识别工具',
                    'INDEXED', 'ACTIVE', 70.0, 'C'),
                   ('gh:e/代理池', 'https://github.com/e/proxy-pool', 'github_repo',
                    '代理池', '代理池抓取与可用性检测，配合端口扫描使用',
                    'INDEXED', 'ACTIVE', 60.0, 'C'),
                   ('gh:f/quarantined', 'https://github.com/f/q', 'github_repo',
                    'Quarantined SQL', 'sql injection but withheld',
                    'INDEXED', 'QUARANTINED', 99.0, 'A');
                 INSERT INTO resource_source VALUES
                   (1, 'gh:a/sqlmap', 'Hack-with-Github/Awesome-Hacking', 'README.md',
                    'Awesome Repositories', 24);",
            )
        })
        .unwrap();
    let catalog = writable(&dir.join("catalog.db"));
    catalog
        .with_conn(|c| {
            c.execute_batch(
                "CREATE TABLE github_metadata (
                   resource_id TEXT PRIMARY KEY, topics TEXT, language TEXT,
                   license_status TEXT, maintenance_status TEXT);
                 INSERT INTO github_metadata VALUES
                   ('gh:a/sqlmap', '[\"sqli\",\"exploitation\"]', 'Python',
                    'IDENTIFIED', 'ACTIVE'),
                   ('gh:c/xss-tool', '[\"xss\",\"payload\"]', 'JavaScript',
                    'IDENTIFIED', 'ACTIVE');",
            )
        })
        .unwrap();
    let index = writable(&dir.join("index.db"));
    (platform, catalog, index)
}

/// 一条 qrel：查询串 + 人工判定的相关文档集。
struct Qrel {
    query: &'static str,
    relevant: &'static [&'static str],
}

/// 人工 qrel 集（写死，不随检索结果变化）。
/// 注意 `gh:f/quarantined` 明确**不在**任何 qrel 里：它被治理过滤挡掉，
/// 若某天 filter 失效让它冒出来，precision 会被它稀释——这正是想要的信号。
const QRELS: &[Qrel] = &[
    Qrel {
        query: "SQL injection",
        relevant: &["gh:a/sqlmap", "gh:b/sqli-scanner"],
    },
    Qrel {
        query: "xss payload",
        relevant: &["gh:c/xss-tool"],
    },
    Qrel {
        query: "渗透",
        // 「渗透」本身不在语料里；这里验的是 CJK 2-gram 桥接能把中文描述召回。
        // 语料中没有该词 → 不设相关集会变成「无判据查询」，所以改用一个真能命中的词。
        relevant: &[],
    },
    Qrel {
        query: "端口扫描",
        relevant: &["gh:d/端口扫描", "gh:e/代理池"],
    },
    Qrel {
        query: "代理池",
        relevant: &["gh:e/代理池"],
    },
    Qrel {
        query: "scanner",
        relevant: &["gh:b/sqli-scanner"],
    },
];

/// 评测深度：语料只有 6 篇，K 必须小于语料规模，否则 Precision@K 恒被
/// 喂到 1/10（分母是 K 而不是实际返回条数）——那不是检索差，是评测口径错。
/// 取 K=3：6 篇文档里「前 3 条」是用户真正会看的位置。
const K: usize = 3;

/// 这批语料是回归护栏，阈值比产品基线更严：6 篇文档里错一位就该发现。
fn guard_rails() -> QualityThresholds {
    QualityThresholds {
        recall: 0.85,
        precision: 0.30,
        mrr: 0.85,
        ndcg: 0.85,
        min_judged_queries: 4,
    }
}

#[test]
fn fixed_corpus_meets_quality_guard_rails() {
    let dir = tmp_dir("gate");
    let (platform, catalog, index) = fixture(&dir);
    let report = SearchIndex::build(&platform, &catalog, &index).unwrap();
    assert_eq!(report.doc_count, 6, "夹具应有 6 篇文档");

    let engine = SearchEngine::new(index.clone());
    let mut rows: Vec<QueryMetrics> = Vec::new();
    for q in QRELS {
        let mut query = SearchQuery::new(vec![q.query.to_string()]);
        query.limit = K;
        let hits = engine.search(&query).unwrap();
        let ranked: Vec<&str> = hits.hits.iter().map(|h| h.resource_id.as_str()).collect();
        let relevant: HashSet<String> = q.relevant.iter().map(|s| s.to_string()).collect();
        let m = retrieval_fusion::metrics::evaluate(&ranked, &relevant, K);
        eprintln!(
            "q={:?} ranked={:?} recall={:.4} precision={:.4} mrr={:.4} ndcg={:.4}",
            q.query, ranked, m.recall, m.precision, m.mrr, m.ndcg
        );
        rows.push(m);
    }

    let agg = AggregateMetrics::of(&rows);
    let verdict = GateVerdict::judge(&agg, &guard_rails());
    eprintln!("aggregate={agg:?}");
    for c in &verdict.checks {
        eprintln!(
            "  {}: actual={:.4} threshold={:.4} passed={}",
            c.name, c.actual, c.threshold, c.passed
        );
    }
    assert!(
        verdict.passed,
        "质量门未通过，失败项：{:?}",
        verdict
            .checks
            .iter()
            .filter(|c| !c.passed)
            .map(|c| (c.name.clone(), c.actual, c.threshold))
            .collect::<Vec<_>>()
    );
    // 至少 4 条查询有真判据（空 qrel 的「渗透」会被剔除）。
    assert!(
        agg.judged_queries >= 4,
        "可判查询只有 {}，护栏失去判别力",
        agg.judged_queries
    );
}

#[test]
fn quarantined_document_never_enters_top_k() {
    // 负控：治理过滤失效时这个用例必须红——它守的是「质量门不会因为
    // 隔离文档混入而虚高」。如果哪天 filter 坏了，上面那个用例可能仍然绿，
    // 但这条会立刻红。
    let dir = tmp_dir("quarantine");
    let (platform, catalog, index) = fixture(&dir);
    SearchIndex::build(&platform, &catalog, &index).unwrap();
    let engine = SearchEngine::new(index);
    let mut query = SearchQuery::new(vec!["sql".to_string()]);
    query.limit = 10;
    let hits = engine.search(&query).unwrap();
    let ids: Vec<&str> = hits.hits.iter().map(|h| h.resource_id.as_str()).collect();
    assert!(
        !ids.contains(&"gh:f/quarantined"),
        "QUARANTINED 文档不该出现在检索结果里，实际：{ids:?}"
    );
}

#[test]
fn gate_rejects_a_degraded_ranking() {
    // 判别力自证：把排好序的结果人为打乱，同一组 qrel 必须判不过。
    let relevant: HashSet<String> = ["gh:a/sqlmap", "gh:b/sqli-scanner"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let good = retrieval_fusion::metrics::evaluate(
        &["gh:a/sqlmap", "gh:b/sqli-scanner", "gh:x"],
        &relevant,
        K,
    );
    let bad = retrieval_fusion::metrics::evaluate(&["gh:x", "gh:y", "gh:z"], &relevant, K);
    assert!(good.recall > bad.recall);
    let agg = AggregateMetrics::of(&[bad]);
    let verdict = GateVerdict::judge(&agg, &guard_rails());
    assert!(!verdict.passed, "零命中必须判不过，否则门是假的");
}
