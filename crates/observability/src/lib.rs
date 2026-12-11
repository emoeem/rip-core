//! 指标导出：把「已经量到过的数字」变成监控栈能抓的样本（E10 R6）。
//!
//! 这个 crate 只做一件事，且刻意不做第二件：**不采集**。采集发生在别处
//! （`#[ignore]` 基准、`scripts/perf_percentiles.sh`、`scripts/soak_dispatch.sh`），
//! 落地成三类文件：
//!
//! | 来源 | 文件 | 谁写 |
//! | --- | --- | --- |
//! | 历史中位数 | `docs/phase10/perf-baseline/log.jsonl` | 基准跑 + autoresearch ledger |
//! | 尾部延迟 | `docs/phase10/PERF-PERCENTILES.md` | `scripts/perf_percentiles.sh` |
//! | soak | `docs/phase10/SOAK-EVIDENCE.md` | `scripts/soak_dispatch.sh` |
//!
//! 本 crate 把它们读成 [`Sample`]，渲染成 Prometheus textfile（`node_exporter` 的
//! textfile collector 直接吃），并算「回归 → 1」的判据。这样监控栈上看到的
//! 一定是**量过的数**，而不是文档里抄来的经验值——`docs/phase10/METRICS-AND-ALERTS.md`
//! 的纪律（没量过就不编阈值）靠这里的来源可追溯性守住。
//!
//! 为什么不是「加一个 /metrics HTTP 端点」：当前没有长驻的对外服务面（矩阵 R6
//! 已写明），硬造一个端点等于造一条没人抓的假链路。textfile 方案今天就能接
//! node_exporter / cron + 推送网关，且不改变任何运行形态。

pub mod ledger;
pub mod markdown;
pub mod render;
pub mod slo;

pub use ledger::{LedgerSnapshot, PerfRun};
pub use markdown::{Percentiles, SoakSnapshot};
pub use render::{render_textfile, Sample};
pub use slo::{compute as compute_slo, RunFact, SloReport};

/// 已发布的不回归门（见 `docs/phase10/METRICS-AND-ALERTS.md` §2：
/// `assemble_ms` 2.399 × 1.2、`dispatch_ms` 0.474 × 1.2）。
pub const ASSEMBLE_REGRESSION_LIMIT_MS: f64 = 2.879;
pub const DISPATCH_REGRESSION_LIMIT_MS: f64 = 0.569;

/// 一组来源合成一次导出的完整结果。
#[derive(Debug, Default, Clone)]
pub struct Export {
    pub samples: Vec<Sample>,
    /// 命中的回归项（人类可读），供 `--check` 打印。
    pub regressions: Vec<String>,
}

/// 汇总三类来源。任何来源缺失都不是错误：指标少几条好过导出整份失败
/// （监控里 `absent()` 能表达「没数据」，但一次 fail 会让人以为服务死了）。
pub fn compose(
    ledger: Option<&LedgerSnapshot>,
    percentiles: Option<&Percentiles>,
    soak: Option<&SoakSnapshot>,
    assemble_limit_ms: f64,
    dispatch_limit_ms: f64,
) -> Export {
    let mut out = Export::default();

    if let Some(ledger) = ledger {
        out.samples.push(Sample::gauge(
            "rip_perf_runs",
            "perf ledger 里记录过的 run 条数（快照，不是计数器）",
            ledger.runs.len() as f64,
        ));
        if let Some(latest) = ledger.latest() {
            if let Some(v) = latest.assemble_ms {
                out.samples.push(Sample::gauge(
                    "rip_perf_assemble_ms_median",
                    "Phase 4 上下文装配中位耗时（最近一次记录）",
                    v,
                ));
                if v > assemble_limit_ms {
                    out.regressions
                        .push(format!("assemble_ms={v:.3} > 门 {assemble_limit_ms:.3}"));
                }
            }
            if let Some(v) = latest.dispatch_ms {
                out.samples.push(Sample::gauge(
                    "rip_perf_dispatch_ms_median",
                    "Phase 2 工具派发中位延迟（最近一次记录）",
                    v,
                ));
                if v > dispatch_limit_ms {
                    out.regressions
                        .push(format!("dispatch_ms={v:.3} > 门 {dispatch_limit_ms:.3}"));
                }
            }
        }
    }

    if let Some(p) = percentiles {
        for metrics in &p.metrics {
            for (stat, value) in metrics.guard_samples() {
                out.samples.push(Sample::gauge(
                    &format!("rip_perf_{}_{stat}", metrics.metric),
                    &format!(
                        "{} 的 {} 分位（n={}，来源 PERCENTILES）",
                        metrics.metric, stat, metrics.n
                    ),
                    value,
                ));
            }
        }
    }

    if let Some(s) = soak {
        if let Some(v) = s.mean_ms {
            out.samples.push(Sample::gauge(
                "rip_soak_mean_ms",
                "soak 期间 dispatch 平均耗时",
                v,
            ));
        }
        if let Some(v) = s.iterations {
            out.samples.push(Sample::gauge(
                "rip_soak_iterations",
                "soak 跑过的 dispatch 次数（快照，不是计数器）",
                v as f64,
            ));
        }
        if let Some(v) = s.window_last_p95 {
            out.samples.push(Sample::gauge(
                "rip_soak_window_last_p95_ms",
                "soak 末窗 p95（看有没有台阶）",
                v,
            ));
        }
        if let Some(v) = s.rss_delta_mib {
            out.samples.push(Sample::gauge(
                "rip_soak_rss_delta_mib",
                "soak 期间常驻内存增长（含内存库合法行增长）",
                v,
            ));
        }
    }

    out.samples.push(Sample::gauge(
        "rip_perf_regression",
        "1 = 有指标越过已发布的不回归门，0 = 正常",
        if out.regressions.is_empty() { 0.0 } else { 1.0 },
    ));

    out
}
