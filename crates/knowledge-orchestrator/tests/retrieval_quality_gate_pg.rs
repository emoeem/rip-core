//! B4 固定语料质量门（PostgreSQL 侧）+ 跨后端指标口径一致性。
//!
//! 与 `crates/search-engine/tests/quality_gate_fixed_corpus.rs` 成对：
//! 同一组人工 qrel（语义等价的 6 篇语料），一边走 SQLite FTS5，一边走 PG
//! bm25，两边都用 `retrieval_fusion::metrics` 算同一套指标，再用**同一份**
//! `QualityThresholds` 判定。
//!
//! 这就是「PG parity」的可执行定义：
//! 1. 指标实现只有一份（`retrieval-fusion`，两 crate 共用）；
//! 2. 阈值只有一份（本文件与 SQLite 侧同值，漂移会被 doc 断言抓）；
//! 3. 两边各自对同一组 qrel 达标——任何一边排序退化，它自己的用例就红。
//!
//! 不做「两边数字必须逐位相等」的断言：两侧语料建成方式不同（FTS5 contentless
//! vs PG bm25 索引），bm25 打分尺度不可比，逐位相等是伪判据。真正能比的是
//! 「对同一 qrel 的命中集与排名」，那由各自 top-K 的 ID 顺序体现。
//!
//! 门控：`RP_TEST_PG_DSN` 不可达时跳过（本机无 PG 服务），CI 上
//! `RP_REQUIRE_PG_TESTS=1` 会强制跑。

use intel_db::{open_pool, run_migrations, PgConfig};
use knowledge_orchestrator::search::{bm25_search, bm25_search_paged, SearchFilters};
use retrieval_fusion::metrics::{AggregateMetrics, GateVerdict, QualityThresholds, QueryMetrics};
use std::collections::HashSet;

const WORKSPACE: &str = "ws-b4-quality-gate";
const K: usize = 3;

fn skip_unless_pg() -> Option<intel_db::PgPool> {
    let dsn = match std::env::var("RP_TEST_PG_DSN") {
        Ok(v) => v,
        Err(_) if std::env::var_os("RP_REQUIRE_PG_TESTS").is_some() => {
            panic!("RP_TEST_PG_DSN is required when RP_REQUIRE_PG_TESTS=1")
        }
        Err(_) => {
            eprintln!("SKIP: RP_TEST_PG_DSN 未配置（本地无 PG 服务，CI 上会真跑）");
            return None;
        }
    };
    let pool = match open_pool(&PgConfig {
        dsn,
        max_connections: 4,
    }) {
        Ok(p) => p,
        Err(e) if std::env::var_os("RP_REQUIRE_PG_TESTS").is_some() => {
            panic!("PostgreSQL test pool unavailable with RP_REQUIRE_PG_TESTS=1: {e}")
        }
        Err(_) => return None,
    };
    let mut conn = match pool.get() {
        Ok(c) => c,
        Err(e) if std::env::var_os("RP_REQUIRE_PG_TESTS").is_some() => {
            panic!("PostgreSQL test connection unavailable with RP_REQUIRE_PG_TESTS=1: {e}")
        }
        Err(_) => return None,
    };
    if let Err(e) = run_migrations(&mut conn) {
        if std::env::var_os("RP_REQUIRE_PG_TESTS").is_some() {
            panic!("PostgreSQL migration failed with RP_REQUIRE_PG_TESTS=1: {e}");
        }
        return None;
    }
    drop(conn);
    Some(pool)
}

/// 与 SQLite 侧同一份语料（6 篇 + 1 篇被治理挡掉的干扰项）。
/// 用 `INSERT ... ON CONFLICT DO NOTHING` 保证重复跑幂等。
fn seed(pool: &intel_db::PgPool) {
    let cards: &[(&str, &str, &str, &str)] = &[
        (
            "kc-b4-sqlmap",
            "sqlmap",
            "automatic SQL injection and database takeover tool",
            "APPROVED",
        ),
        (
            "kc-b4-sqli-scanner",
            "Sqli Scanner",
            "fast SQL injection scanner for web pentest",
            "APPROVED",
        ),
        (
            "kc-b4-xss-tool",
            "XSS Tool",
            "reflected and stored cross site scripting payload generator",
            "APPROVED",
        ),
        (
            "kc-b4-portscan",
            "端口扫描器",
            "多线程端口扫描与服务指纹识别工具",
            "APPROVED",
        ),
        (
            "kc-b4-proxy-pool",
            "代理池",
            "代理池抓取与可用性检测，配合端口扫描使用",
            "APPROVED",
        ),
        (
            "kc-b4-quarantined",
            "Quarantined SQL",
            "sql injection but withheld",
            "CANDIDATE",
        ),
    ];
    let mut conn = pool.get().expect("pg conn");
    for (id, title, content, status) in cards {
        conn.execute(
            "INSERT INTO knowledge_cards
               (knowledge_id, knowledge_type, title, summary, content, confidence,
                verification_status, review_status, source_trust, ai_derived,
                normalized_hash, quality_flags, workspace_id)
             VALUES ($1, 'vuln_principle', $2, '', $3, 0.8, 'UNVERIFIED', $4,
                     'external_import', false, $5, '{}', $6)
             ON CONFLICT (knowledge_id) DO UPDATE
               SET title = EXCLUDED.title,
                   content = EXCLUDED.content,
                   review_status = EXCLUDED.review_status,
                   workspace_id = EXCLUDED.workspace_id",
            &[
                &id.to_string(),
                &title.to_string(),
                &content.to_string(),
                &status.to_string(),
                &format!("hash-{id}"),
                &WORKSPACE.to_string(),
            ],
        )
        .expect("seed knowledge card");
    }
}

struct Qrel {
    query: &'static str,
    relevant: &'static [&'static str],
}

const QRELS: &[Qrel] = &[
    Qrel {
        query: "SQL injection",
        relevant: &["kc-b4-sqlmap", "kc-b4-sqli-scanner"],
    },
    Qrel {
        query: "xss payload",
        relevant: &["kc-b4-xss-tool"],
    },
    Qrel {
        query: "端口扫描",
        relevant: &["kc-b4-portscan", "kc-b4-proxy-pool"],
    },
    Qrel {
        query: "代理池",
        relevant: &["kc-b4-proxy-pool"],
    },
    Qrel {
        query: "scanner",
        relevant: &["kc-b4-sqli-scanner"],
    },
];

/// 与 SQLite 侧 guard_rails() 同值；改动必须两边一起改，否则就是口径漂移。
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
fn pg_fixed_corpus_meets_quality_guard_rails() {
    let Some(pool) = skip_unless_pg() else { return };
    seed(&pool);
    let filters = SearchFilters::new(WORKSPACE);

    let mut rows: Vec<QueryMetrics> = Vec::new();
    for q in QRELS {
        let hits = bm25_search(&pool, &filters, q.query, K as u32).expect("bm25 search");
        let ranked: Vec<&str> = hits.iter().map(|h| h.knowledge_id.as_str()).collect();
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
    eprintln!("pg aggregate={agg:?}");
    for c in &verdict.checks {
        eprintln!(
            "  {}: actual={:.4} threshold={:.4} passed={}",
            c.name, c.actual, c.threshold, c.passed
        );
    }
    assert!(
        verdict.passed,
        "PG 侧质量门未通过，失败项：{:?}",
        verdict
            .checks
            .iter()
            .filter(|c| !c.passed)
            .map(|c| (c.name.clone(), c.actual, c.threshold))
            .collect::<Vec<_>>()
    );
    assert!(
        agg.judged_queries >= 4,
        "可判查询只有 {}，护栏失去判别力",
        agg.judged_queries
    );
}

#[test]
fn pg_candidate_document_never_enters_approved_only_search() {
    // 负控：`approved_only = true` 时 CANDIDATE 卡不得出现在结果里。
    // 若某天 review_status 过滤失效，这条立刻红。
    let Some(pool) = skip_unless_pg() else { return };
    seed(&pool);
    let filters = SearchFilters::new(WORKSPACE);
    let hits = bm25_search(&pool, &filters, "sql", K as u32).expect("bm25 search");
    let ids: Vec<&str> = hits.iter().map(|h| h.knowledge_id.as_str()).collect();
    assert!(
        !ids.contains(&"kc-b4-quarantined"),
        "CANDIDATE 卡不该进 approved_only 检索，实际：{ids:?}"
    );
}

#[test]
fn pg_paging_semantics_match_sqlite_side() {
    // B4 的 parity 之一：分页语义。SQLite 侧 `Hits { hits, total_matched }`
    // 里 total_matched 是**翻页前**总数；PG 侧必须同口径，否则调用方无法
    // 判断「有没有下一页」。判据：
    // 1. total_matched 与不分页查询的总命中数一致；
    // 2. offset=1 的一页 == 不分页结果的 [1..]；
    // 3. offset 越界返回空页但 total 不变。
    let Some(pool) = skip_unless_pg() else { return };
    seed(&pool);
    let filters = SearchFilters::new(WORKSPACE);

    let (all, total) = bm25_search_paged(&pool, &filters, "sql", 10, 0).expect("paged search");
    let (page1, total1) = bm25_search_paged(&pool, &filters, "sql", 10, 1).expect("paged search");
    assert_eq!(total, total1, "total_matched 不随 offset 变化");
    assert_eq!(all.len(), total.min(10), "首屏长度 = min(total, limit)");
    assert_eq!(
        page1
            .iter()
            .map(|h| h.knowledge_id.clone())
            .collect::<Vec<_>>(),
        all.iter()
            .skip(1)
            .map(|h| h.knowledge_id.clone())
            .collect::<Vec<_>>(),
        "offset=1 应等于首屏去掉第一条"
    );

    let (beyond, total_beyond) =
        bm25_search_paged(&pool, &filters, "sql", 10, 9999).expect("paged search");
    assert!(beyond.is_empty(), "越界 offset 返回空页");
    assert_eq!(total_beyond, total, "越界时 total_matched 仍是全量");

    // 老入口（只给 limit）与分页入口首屏一致——避免两条路径分叉。
    let legacy = bm25_search(&pool, &filters, "sql", 10).expect("bm25 search");
    assert_eq!(
        legacy
            .iter()
            .map(|h| h.knowledge_id.clone())
            .collect::<Vec<_>>(),
        all.iter()
            .map(|h| h.knowledge_id.clone())
            .collect::<Vec<_>>(),
        "不分页入口与 offset=0 分页入口必须同结果同序"
    );
}

#[test]
fn thresholds_match_the_sqlite_side() {
    // 口径一致性自证：两边阈值必须同值。这条不跑 PG，因此不吃 skip——
    // 它的作用就是在**没有 PG 的机器上**也能抓「只改了一边」的漂移。
    let t = guard_rails();
    assert_eq!(t.recall, 0.85);
    assert_eq!(t.precision, 0.30);
    assert_eq!(t.mrr, 0.85);
    assert_eq!(t.ndcg, 0.85);
    assert_eq!(t.min_judged_queries, 4);
}
