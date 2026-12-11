//! R8 性能基准：真实插件库上的 `PluginSource::candidates` 冷查询耗时。
//!
//! 为什么单独一个文件：`dev-p6.db`（462 MB，`knowledge.cve-v5|0.1.0` 有
//! 144 449 条 APPROVED）不在 CI 里，常规测试流不该碰它。`#[ignore]` + 环境
//! 变量显式指定库路径，本地跑、把数字贴进矩阵：
//!
//! ```text
//! RIP_BENCH_DB=migrations/dev-p6.db \
//!   cargo test --offline -p context-broker --test plugin_source_bench \
//!   -- --ignored --nocapture
//! ```
//!
//! 打印 `METRIC candidates_ms=<中位数>` 与命中条数。R8 三轮优化的判据：
//! 第一轮 instr 预筛、第二轮多词门槛、第三轮 `PREFILTER_ROW_CAP` 截断，
//! 每一轮都必须让这个数字下降且**不改召回**（召回由 `--lib` 里的
//! `sql_prefilter_is_superset_of_relevance_scoring` 与
//! `row_cap_keeps_the_highest_hit_rows` 钉住）。

use context_broker::{ContextSource, IntentQuery, PluginSource};
use database::{DbPath, Pool, PoolConfig};
use std::time::{Duration, Instant};

fn with_real_db() -> Option<Pool> {
    let path = std::env::var("RIP_BENCH_DB").ok()?;
    let path = std::path::PathBuf::from(path);
    if !path.exists() {
        eprintln!("RIP_BENCH_DB={} does not exist; skipping", path.display());
        return None;
    }
    Some(
        Pool::open(PoolConfig {
            path: DbPath::File(path),
            readonly: true,
            max_connections: 1,
            busy_timeout: Duration::from_secs(5),
        })
        .expect("open bench db read-only"),
    )
}

fn query(text: &str) -> IntentQuery {
    IntentQuery {
        text_normalized: text.to_string(),
        families: Vec::new(),
        knowledge_intents: Vec::new(),
        target_slots: Vec::new(),
        task_verbs: Vec::new(),
        constraints: Vec::new(),
        confidence: 1.0,
    }
}

#[test]
#[ignore = "needs RIP_BENCH_DB pointing at a real plugin database"]
fn bench_candidates_on_real_library() {
    let Some(pool) = with_real_db() else {
        return;
    };
    // 仓库里最大的那个插件；不存在就退到第一个有数的。
    let plugin_id: String = pool
        .with_conn(|c| {
            c.query_row(
                "SELECT plugin_id FROM knowledge_source_entry
                 WHERE review_status='APPROVED'
                 GROUP BY plugin_id ORDER BY count(*) DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
        })
        .expect("pick biggest plugin");
    let total: i64 = pool
        .with_conn(|c| {
            c.query_row(
                "SELECT count(*) FROM knowledge_source_entry
                 WHERE plugin_id=?1 AND review_status='APPROVED'",
                [&plugin_id],
                |r| r.get(0),
            )
        })
        .unwrap();
    let source = PluginSource::new(pool, plugin_id.clone());

    // 高频词（命中全库）+ 多词（考验门槛与排序）+ 低频词，各取 5 次中位数。
    for q in ["cve", "sql injection", "kingdee"] {
        let mut samples = Vec::new();
        let mut hits = 0;
        for _ in 0..5 {
            let start = Instant::now();
            hits = source.candidates(&query(q), 20).expect("candidates").len();
            samples.push(start.elapsed());
        }
        samples.sort();
        let median = samples[samples.len() / 2];
        println!(
            "plugin={plugin_id} approved={total} query={q:?} hits={hits} \
             METRIC candidates_ms={:.1}",
            median.as_secs_f64() * 1000.0
        );
    }
}
