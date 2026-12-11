//! 检索质量指标（Recall@K / Precision@K / MRR / NDCG@K）与质量门判据。
//!
//! 为什么放在这个 crate：这些是**纯排序数学**，和 RRF/MMR 同层——不碰 SQL、
//! 不碰 embedding、不碰 workspace。SQLite（search-engine）与 PostgreSQL
//! （knowledge-orchestrator）两个后端必须用同一份实现算同一个数，否则
//! 「跨后端 parity」就退化成两份各算各的实现对比。
//!
//! 判据纪律（沿用 R2 6.8）：
//! - 相关性来自显式 qrel，**不用检索结果自判**（否则永远满分）；
//! - qrel 为空集的查询不进平均（分母为 0 时返回 0，调用方需自行剔除）。
//!
//! 本 crate 是 `exclude` 出 workspace 的独立契约包，**刻意保持零依赖**（不引入
//! serde）：需要 JSON 的调用方自己按字段映射，这样指标层永远能在任何环境里
//! `cargo build --offline` 单独构建。

/// 单条查询的评测结果（K 已固化在 `k` 字段里，便于行级 JSON 输出）。
#[derive(Debug, Clone, PartialEq)]
pub struct QueryMetrics {
    /// 本次评测的 K。
    pub k: usize,
    /// `|relevant ∩ top-K| / |relevant|`（qrel 为空时为 0，调用方应剔除）。
    pub recall: f64,
    /// `|relevant ∩ top-K| / K`。
    pub precision: f64,
    /// 首个相关命中的排名倒数；无相关命中为 0。
    pub mrr: f64,
    /// 二值相关 NDCG@K（IDCG 用完整 qrel 集，未检出的相关文档在分母扣分）。
    pub ndcg: f64,
    /// 该查询 qrel 的相关文档数（聚合时用来判断「这条该不该进平均」）。
    pub relevant_count: usize,
}

impl QueryMetrics {
    /// 该查询是否参与聚合：qrel 为空说明没有判据，平均里必须剔除——
    /// 否则「把无判据查询算成 0 分」会伪造出质量退化。
    pub fn is_judgeable(&self) -> bool {
        self.relevant_count > 0
    }
}

/// 对一条查询的排名结果算全部四个指标。
///
/// `ranked` 是按相关性降序的稳定 ID 序列（截断交给调用方或本函数的 K）。
/// `relevant` 是显式 qrel 相关集合。
pub fn evaluate(
    ranked: &[&str],
    relevant: &std::collections::HashSet<String>,
    k: usize,
) -> QueryMetrics {
    let top: Vec<&str> = ranked.iter().copied().take(k).collect();
    let hits = top.iter().filter(|id| relevant.contains(**id)).count();

    let recall = if relevant.is_empty() {
        0.0
    } else {
        hits as f64 / relevant.len() as f64
    };
    let precision = if k == 0 { 0.0 } else { hits as f64 / k as f64 };
    let mrr = ranked
        .iter()
        .position(|id| relevant.contains(*id))
        .map(|p| 1.0 / (p + 1) as f64)
        .unwrap_or(0.0);
    let ndcg = ndcg_at_k(&top, relevant);

    QueryMetrics {
        k,
        recall,
        precision,
        mrr,
        ndcg,
        relevant_count: relevant.len(),
    }
}

/// NDCG@K（二值相关）。DCG = Σ rel_i / log2(i+2)，IDCG 用 `min(|relevant|, K)`
/// 个理想位置同式——相关文档没被检出时 IDCG 不缩水，所以同时反映排序与召回。
pub fn ndcg_at_k(top: &[&str], relevant: &std::collections::HashSet<String>) -> f64 {
    let dcg: f64 = top
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let rel = if relevant.contains(*id) { 1.0 } else { 0.0 };
            rel / (i as f64 + 2.0).log2()
        })
        .sum();
    let ideal_hits = relevant.len().min(top.len());
    let idcg: f64 = (0..ideal_hits).map(|i| 1.0 / (i as f64 + 2.0).log2()).sum();
    if idcg == 0.0 {
        0.0
    } else {
        dcg / idcg
    }
}

/// 一组查询的聚合指标（只对可判查询求平均，并报出被剔除的条数）。
#[derive(Debug, Clone, PartialEq)]
pub struct AggregateMetrics {
    /// 参与平均的查询数（qrel 非空）。
    pub judged_queries: usize,
    /// 因 qrel 为空被剔除的查询数。
    pub unjudgeable_queries: usize,
    /// 各指标在可判查询上的均值。
    pub recall: f64,
    /// Precision@K 均值。
    pub precision: f64,
    /// MRR 均值。
    pub mrr: f64,
    /// NDCG@K 均值。
    pub ndcg: f64,
}

impl AggregateMetrics {
    /// 聚合：只平均 `is_judgeable()` 的行。
    pub fn of(rows: &[QueryMetrics]) -> Self {
        let judged: Vec<&QueryMetrics> = rows.iter().filter(|r| r.is_judgeable()).collect();
        let n = judged.len();
        let mean = |pick: fn(&QueryMetrics) -> f64| -> f64 {
            if n == 0 {
                0.0
            } else {
                judged.iter().map(|r| pick(r)).sum::<f64>() / n as f64
            }
        };
        Self {
            judged_queries: n,
            unjudgeable_queries: rows.len() - n,
            recall: mean(|r| r.recall),
            precision: mean(|r| r.precision),
            mrr: mean(|r| r.mrr),
            ndcg: mean(|r| r.ndcg),
        }
    }
}

/// 质量门阈值（下限，全部为 `>=`）。放在契约层而不是散在脚本里：跨后端
/// parity 要求两个后端对着同一组数字判定，阈值各写一份必然漂移。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QualityThresholds {
    /// Recall@K 下限。
    pub recall: f64,
    /// Precision@K 下限。
    pub precision: f64,
    /// MRR 下限。
    pub mrr: f64,
    /// NDCG@K 下限。
    pub ndcg: f64,
    /// 至少要判多少条查询才允许出结论（防止 1 条查询刷出「达标」）。
    pub min_judged_queries: usize,
}

impl QualityThresholds {
    /// 当前固定语料的基线（2026-12-11 实测，见 docs/phase10/RETRIEVAL-QUALITY-GATE.md）。
    /// 取「实测值向下取两位小数」再留 0.02 余量，目的是抓退化而不是卡新上限。
    pub const BASELINE: Self = Self {
        recall: 0.50,
        precision: 0.30,
        mrr: 0.60,
        ndcg: 0.60,
        min_judged_queries: 5,
    };
}

/// 单项判据。
#[derive(Debug, Clone, PartialEq)]
pub struct GateCheck {
    /// 指标名（recall / precision / mrr / ndcg / judged_queries）。
    pub name: String,
    /// 实测值。
    pub actual: f64,
    /// 要求的下限。
    pub threshold: f64,
    /// 是否通过。
    pub passed: bool,
}

/// 质量门结论。
#[derive(Debug, Clone, PartialEq)]
pub struct GateVerdict {
    /// 逐项判据。
    pub checks: Vec<GateCheck>,
    /// 全部通过才为 true。
    pub passed: bool,
}

impl GateVerdict {
    /// 全过才算过；失败项由 `checks` 逐条列出（不返回单个 bool 让人猜）。
    pub fn judge(agg: &AggregateMetrics, t: &QualityThresholds) -> Self {
        let mk = |name: &str, actual: f64, threshold: f64| GateCheck {
            name: name.to_string(),
            actual,
            threshold,
            passed: actual >= threshold,
        };
        let checks = vec![
            mk(
                "judged_queries",
                agg.judged_queries as f64,
                t.min_judged_queries as f64,
            ),
            mk("recall", agg.recall, t.recall),
            mk("precision", agg.precision, t.precision),
            mk("mrr", agg.mrr, t.mrr),
            mk("ndcg", agg.ndcg, t.ndcg),
        ];
        let passed = checks.iter().all(|c| c.passed);
        Self { checks, passed }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn rel(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn perfect_ranking_scores_one() {
        let relevant = rel(&["a", "b"]);
        let m = evaluate(&["a", "b", "c"], &relevant, 10);
        assert_eq!(m.recall, 1.0);
        assert_eq!(m.precision, 0.2, "3 条结果里 2 条相关 / K=10");
        assert_eq!(m.mrr, 1.0);
        assert_eq!(m.ndcg, 1.0);
    }

    #[test]
    fn missed_relevant_documents_cost_recall_and_ndcg() {
        let relevant = rel(&["a", "b"]);
        // 只检出 a：recall 减半，NDCG 的分母仍是 2 个理想位置
        let m = evaluate(&["x", "a", "y"], &relevant, 10);
        assert_eq!(m.recall, 0.5);
        assert!((m.mrr - 0.5).abs() < 1e-12, "第 2 位命中 → 1/2");
        let expected_ndcg = (1.0 / 3.0_f64.log2()) / (1.0 + 1.0 / 3.0_f64.log2());
        assert!((m.ndcg - expected_ndcg).abs() < 1e-12);
    }

    #[test]
    fn empty_qrel_is_not_judgeable_and_excluded_from_average() {
        let judged = evaluate(&["a"], &rel(&["a"]), 10);
        let empty = evaluate(&["a"], &HashSet::new(), 10);
        assert!(!empty.is_judgeable());
        let agg = AggregateMetrics::of(&[judged, empty]);
        assert_eq!(agg.judged_queries, 1);
        assert_eq!(agg.unjudgeable_queries, 1);
        // 空 qrel 没有把 recall 拉到 0.5
        assert_eq!(agg.recall, 1.0);
    }

    #[test]
    fn all_unjudgeable_reports_zero_not_nan() {
        let empty = evaluate(&["a"], &HashSet::new(), 10);
        let agg = AggregateMetrics::of(&[empty]);
        assert_eq!(agg.judged_queries, 0);
        assert_eq!(agg.recall, 0.0);
        assert!(agg.recall.is_finite());
    }

    #[test]
    fn gate_flags_each_failing_metric_separately() {
        let agg = AggregateMetrics {
            judged_queries: 10,
            unjudgeable_queries: 0,
            recall: 0.61,
            precision: 0.10, // 低于 0.30
            mrr: 0.90,
            ndcg: 0.70,
        };
        let v = GateVerdict::judge(&agg, &QualityThresholds::BASELINE);
        assert!(!v.passed);
        let failed: Vec<&str> = v
            .checks
            .iter()
            .filter(|c| !c.passed)
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(failed, vec!["precision"]);
    }

    #[test]
    fn too_few_judged_queries_blocks_the_gate() {
        let agg = AggregateMetrics {
            judged_queries: 2,
            unjudgeable_queries: 0,
            recall: 0.99,
            precision: 0.99,
            mrr: 0.99,
            ndcg: 0.99,
        };
        let v = GateVerdict::judge(&agg, &QualityThresholds::BASELINE);
        assert!(!v.passed, "2 条查询刷不出达标结论");
        assert_eq!(v.checks[0].name, "judged_queries");
        assert!(!v.checks[0].passed);
    }

    #[test]
    fn k_truncation_caps_recall_denominator_hits() {
        let relevant = rel(&["a", "b", "c"]);
        // K=2 时最多命中 2 条
        let m = evaluate(&["a", "b", "c"], &relevant, 2);
        assert!((m.recall - 2.0 / 3.0).abs() < 1e-12);
        assert_eq!(m.precision, 1.0);
    }
}
