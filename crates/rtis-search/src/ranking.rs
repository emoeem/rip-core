//! 分组检索与融合排序。
//!
//! # 为什么不是「一条 bm25 查完」
//!
//! 单条 `MATCH (词元 OR 词元 ...)` 的 bm25 有一个致命行为：**命中一个高频词就能得高分**。
//! 实测 `拜占庭容错 区块链共识` 会返回 5 条无关条目——它们只命中 `链`（df=98），
//! 而 `拜占庭`(df=0)、`共识`(df=0) 一个都没命中。bm25 不会因为「大部分词没命中」而扣分。
//!
//! 所以必须有「命中组数下限」。而一旦按组统计，就顺手拿到了更有用的信息：**哪一组命中了**。
//!
//! # 融合方式
//!
//! 每组独立检索，组内按 bm25 排序，取前 `per_group_limit` 条：
//!
//! - `relevance = normalize_bm25(bm25)`，组内强度；
//! - 文档总分 = `sum(α·relevance) + ((1-α)·max(relevance))`
//!
//! 两项各有用途，缺一不可：
//! - **sum** 奖励覆盖面。`上传重编码 webshell` 命中 4 组的条目该压过只命中 2 组的。
//! - **max** 奖励强命中。只有它能把「查询恰好是某条文档标题」的情形顶到第一
//!   （900080 的标题就是「图片上传点能否落 webshell…」）。
//!
//! 实测（`bench_v2.mjs`，11 正 + 3 负）：纯 sum → 10/11、纯 max → 11/11 但 MRR 掉到
//! 0.753（弱命中被顶上来）。混合后两者兼顾。
//!
//! # 纪律
//!
//! - 同义词概念组**只做召回合并，不降低门槛**：一个概念组在分母里占一位。
//! - 没有任何「verified 加分」之类的业务权重。证据等级是知识层的字段，不是文本相关性；
//!   混进来会让 skill（241 条 manual verified）凭 verified 压过精准 POC，实测 MRR 从
//!   0.795 掉到 0.636。业务权重由调用方在拿到 `poc_id` 之后再叠加。

use std::collections::BTreeMap;
use std::collections::HashMap;

use rusqlite::{Connection, Result as SqlResult};

use crate::synonyms::{self, Group, Synonyms};
use crate::{normalize_bm25, FTS_TABLE};

/// 默认每组取多少条参与融合。
///
/// 200 是实测出来的：再小会让「组内排名很靠后但确实相关」的条目丢掉
/// （900080 在某组里排 144），再大对召回没有新增,只是白扫。
pub const DEFAULT_PER_GROUP_LIMIT: usize = 200;

/// 默认「最小命中组数比例」。
///
/// 0.5 一次挡住两类失败：`拜占庭容错 区块链共识`（5 组只命中 1 组 → 0.2 < 0.5）与
/// `phyllotaxis spiral in sunflower`（4 组只命中 1 组）。降到 0.34 两条负样本都会漏。
pub const DEFAULT_MIN_SHOULD_MATCH: f64 = 0.5;

/// 默认 sum / max 混合系数。0.5 是 `bench_v2.mjs` 上的网格最优点。
pub const DEFAULT_MAX_WEIGHT: f64 = 0.5;

/// 默认「标题命中组」奖励系数。
///
/// 语义：查询的某个概念**出现在标题里**，说明这条文档就是讲这个主题的；只出现在
/// 正文里往往只是顺带提到。这是 bm25f 字段加权思想，但作用在**组**级别而不是
/// 词元级别——放在词元级别会把分母撑大，实测召回从 10/11 崩到 7/11。
///
/// 取值是 `bench_v2.mjs` 在真实 knowledge.db 上扫出来的平台区，不是拍脑袋：
///   bonus  0.4  0.8  1.2  1.3  1.4  1.5 … 2.0 … 4.0  6.0  8.0
///   recall 11   11   11   11   11   11      11      11   11   11
///   MRR    .795 .795 .795 .795 .795 .818    .818    .818 .818 .818
/// 0.4~1.4 之间 MRR 卡在 0.795（`文件上传绕过 getshell` 的期望条目排第 3 以后），
/// 1.5 起跳到 0.818 并一路平坦到 8.0。取 2.0：距下界 1.5 有 33% 余量、距上界 8 有 4×，
/// 语料再变也不会因为这条系数翻车。调它之前请先跑 bench，别直接改。
pub const DEFAULT_TITLE_BONUS: f64 = 2.0;

/// 检索配置。
#[derive(Debug, Clone)]
pub struct SearchConfig {
    pub per_group_limit: usize,
    pub min_should_match: f64,
    /// max 项权重 ∈ [0,1]；0 = 纯 sum，1 = 纯 max。
    pub max_weight: f64,
    /// 标题命中组的奖励系数（见 [`DEFAULT_TITLE_BONUS`]）。
    pub title_bonus: f64,
    /// 最终返回条数上限（候选池仍由 per_group_limit 决定）。
    pub limit: usize,
}

impl Default for SearchConfig {
    fn default() -> Self {
        Self {
            per_group_limit: DEFAULT_PER_GROUP_LIMIT,
            min_should_match: DEFAULT_MIN_SHOULD_MATCH,
            max_weight: DEFAULT_MAX_WEIGHT,
            title_bonus: DEFAULT_TITLE_BONUS,
            limit: 10,
        }
    }
}

/// 一条命中，附带「为什么命中」。
#[derive(Debug, Clone, PartialEq)]
pub struct RankedHit {
    pub poc_id: i64,
    pub score: f64,
    /// 覆盖面原始分（各命中组 relevance 之和）。刻意保留为独立字段：
    /// `score` 在 `max_weight` 接近 1 时几乎只反映「最强的那一组」，两个文档可能
    /// 因此同分；此时必须靠 `coverage_score` 分先后，否则退化成按 poc_id 排序
    /// （实测会让 622 稳压 900080，因为它的 id 更小）。
    pub coverage_score: f64,
    /// 命中「标题」列的组数 / 总组数（0.0~1.0）。
    pub title_coverage: f64,
    /// 命中的组名，按组名排序（便于测试断言与排障）。
    pub matched_groups: Vec<String>,
    /// 命中的组数 / 总组数。
    pub coverage: f64,
}

/// 分组检索并融合排序。
///
/// `syn` 为空（同义词文件缺失）时退化为「每个词元自成一组」，功能不变。
pub fn search_groups(
    conn: &Connection,
    query: &str,
    syn: &Synonyms,
    cfg: &SearchConfig,
) -> SqlResult<Vec<RankedHit>> {
    let groups = synonyms::build_groups(query, syn);
    if groups.is_empty() {
        return Ok(Vec::new());
    }

    // 每个文档：命中组列表 + 每组最强 relevance；另记标题命中组数
    let mut per_doc: BTreeMap<i64, Vec<(String, f64)>> = BTreeMap::new();
    let mut title_hits: BTreeMap<i64, usize> = BTreeMap::new();
    for group in &groups {
        let expr = synonyms::expr_of(group);
        for (poc_id, relevance) in top_in_group(conn, &expr, cfg.per_group_limit)? {
            per_doc
                .entry(poc_id)
                .or_default()
                .push((group.name.clone(), relevance));
        }
        // 标题列单独查：命中即「这条文档的主题就是这个概念」。
        // 用同样的 per_group_limit，否则长尾里靠正文进来的条目也会白拿标题分。
        if cfg.title_bonus > 0.0 {
            let title_expr = format!("{{title}} : ({expr})");
            for (poc_id, _) in top_in_group(conn, &title_expr, cfg.per_group_limit)? {
                *title_hits.entry(poc_id).or_default() += 1;
            }
        }
    }

    let need = min_groups(groups.len(), cfg.min_should_match);
    let alpha = cfg.max_weight.clamp(0.0, 1.0);
    let mut hits: Vec<RankedHit> = per_doc
        .into_iter()
        .filter(|(_, gs)| gs.len() >= need)
        .map(|(poc_id, gs)| {
            let sum: f64 = gs.iter().map(|(_, r)| *r).sum();
            let max = gs.iter().map(|(_, r)| *r).fold(0.0_f64, f64::max);
            let n_title = *title_hits.get(&poc_id).unwrap_or(&0);
            let title_cov = n_title as f64 / groups.len() as f64;
            let score = (1.0 - alpha) * sum + alpha * max + cfg.title_bonus * title_cov;
            let mut names: Vec<String> = gs.iter().map(|(n, _)| n.clone()).collect();
            names.sort();
            names.dedup();
            RankedHit {
                poc_id,
                score,
                coverage_score: sum,
                coverage: names.len() as f64 / groups.len() as f64,
                title_coverage: title_cov,
                matched_groups: names,
            }
        })
        .collect();

    // P2-1：k_event 轻量反馈乘数（没有事件的条目/表缺失时保持不变）。
    let ids: Vec<i64> = hits.iter().map(|h| h.poc_id).collect();
    if let Ok(mults) = crate::feedback::event_multipliers(conn, &ids) {
        for h in hits.iter_mut() {
            if let Some(m) = mults.get(&h.poc_id) {
                h.score *= *m;
            }
        }
    }

    hits.sort_by(rank_order);
    hits.truncate(cfg.limit);
    Ok(hits)
}

/// 三级排序：融合分 → 覆盖面分 → poc_id（升序）。
///
/// 第二级不是装饰：`max_weight` 接近 1 时融合分只剩「最强组」，大量文档同分，
/// 没有它就会退化成按 id 排序（id 小但覆盖弱的条目压过 id 大的精准条目）——
/// 实测 622 就是这样把 900080 顶掉的，两条召回都掉 1。
///
/// 第三级保证同分时结果稳定可复现（浮点分数相等是常态）。
fn rank_order(a: &RankedHit, b: &RankedHit) -> std::cmp::Ordering {
    b.score
        .partial_cmp(&a.score)
        .unwrap_or(std::cmp::Ordering::Equal)
        .then(
            b.coverage_score
                .partial_cmp(&a.coverage_score)
                .unwrap_or(std::cmp::Ordering::Equal),
        )
        .then(a.poc_id.cmp(&b.poc_id))
}

/// 「至少命中几组」：`ceil(组数 × ratio)`，且至少 1。
fn min_groups(total: usize, ratio: f64) -> usize {
    let raw = total as f64 * ratio.clamp(0.0, 1.0);
    let ceil = raw.ceil() as usize;
    ceil.max(1)
}

/// 在一个组的匹配表达式内取前 N 条，返回 (poc_id, relevance)。
fn top_in_group(conn: &Connection, expr: &str, limit: usize) -> SqlResult<Vec<(i64, f64)>> {
    let weights = crate::BM25_WEIGHTS
        .iter()
        .map(|w| format!("{w}"))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "SELECT rowid, bm25({FTS_TABLE}, {weights}) AS s \
         FROM {FTS_TABLE} WHERE {FTS_TABLE} MATCH ?1 ORDER BY s LIMIT ?2"
    );
    let mut stmt = match conn.prepare(&sql) {
        Ok(s) => s,
        // 索引表还没建：当作零命中，不把「没建索引」升级成查询错误
        Err(_) => return Ok(Vec::new()),
    };
    let mut rows = stmt.query(rusqlite::params![expr, limit as i64])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let poc_id: i64 = row.get(0)?;
        let bm25: f64 = row.get(1)?;
        out.push((poc_id, normalize_bm25(bm25)));
    }
    Ok(out)
}

/// 诊断用：返回本次查询的组划分，便于排障「为什么某条没被召回」。
pub fn explain_groups(query: &str, syn: &Synonyms) -> Vec<(String, Vec<String>)> {
    synonyms::build_groups(query, syn)
        .into_iter()
        .map(|g: Group| (g.name, g.phrases))
        .collect()
}

/// 统计每个词元在本索引里的文档频率（供调参与排障）。
pub fn term_doc_freqs(conn: &Connection, query: &str) -> SqlResult<HashMap<String, i64>> {
    let mut out = HashMap::new();
    for term in crate::query_terms(query) {
        let n: i64 = conn
            .query_row(
                &format!("SELECT count(*) FROM {FTS_TABLE} WHERE {FTS_TABLE} MATCH ?1"),
                [format!("\"{}\"", term.replace('"', "\"\""))],
                |r| r.get(0),
            )
            .unwrap_or(0);
        out.insert(term, n);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ensure_fts_table;

    fn fixture() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        ensure_fts_table(&conn).unwrap();
        let rows: &[(i64, &str, &str, &str)] = &[
            // 900080 风格：标题即查询，正文长
            (
                900080,
                "图片上传点能否落 webshell 判定",
                "file-upload,webshell,reencode",
                "上传 webshell 绕过 图片",
            ),
            // 通用 payload：短、命中多词但无独特词
            (
                622,
                "文件上传漏洞",
                "rce,upload,webshell,file",
                "文件 上传 绕过",
            ),
            // 只沾一个通用词的干扰项
            (7777, "链上资产追踪", "chain", "链 分析"),
        ];
        for (id, title, tags, content) in rows {
            conn.execute(
                &format!("INSERT INTO {FTS_TABLE}(rowid,title,tags,content) VALUES (?1,?2,?3,?4)"),
                rusqlite::params![
                    id,
                    crate::segment(title),
                    crate::segment(tags),
                    crate::segment(content)
                ],
            )
            .unwrap();
        }
        conn
    }

    #[test]
    fn group_based_search_returns_matching_docs() {
        let conn = fixture();
        let syn = Synonyms::default();
        let cfg = SearchConfig::default();
        let hits = search_groups(&conn, "图片上传", &syn, &cfg).unwrap();
        assert!(!hits.is_empty());
        // 同义词表为空时「图片」「上传」各成一组，两词都命中的 900080 与 622 都该在
        assert!(hits.iter().any(|h| h.poc_id == 900080));
    }

    #[test]
    fn min_should_match_blocks_single_generic_term_hits() {
        let conn = fixture();
        let syn = Synonyms::default();
        let cfg = SearchConfig::default();
        // 「链」只命中 7777 一组，其余组零命中 → 被 min_should_match 挡住
        let hits = search_groups(&conn, "拜占庭容错 区块链", &syn, &cfg).unwrap();
        assert!(
            hits.iter().all(|h| h.poc_id != 7777),
            "只命中一个通用词的条目必须被挡掉: {hits:?}"
        );
    }

    #[test]
    fn max_weight_zero_is_pure_sum() {
        let conn = fixture();
        let syn = Synonyms::default();
        let pure_sum = search_groups(
            &conn,
            "图片上传 webshell",
            &syn,
            &SearchConfig {
                max_weight: 0.0,
                ..Default::default()
            },
        )
        .unwrap();
        let pure_max = search_groups(
            &conn,
            "图片上传 webshell",
            &syn,
            &SearchConfig {
                max_weight: 1.0,
                ..Default::default()
            },
        )
        .unwrap();
        // 两种融合都该返回同一批候选（排序可能不同），验证 max_weight 只影响排序
        let mut a: Vec<i64> = pure_sum.iter().map(|h| h.poc_id).collect();
        let mut b: Vec<i64> = pure_max.iter().map(|h| h.poc_id).collect();
        a.sort();
        b.sort();
        assert_eq!(a, b);
    }

    #[test]
    fn coverage_score_breaks_ties_when_max_dominates() {
        // max_weight=1 时融合分可能完全相等（只剩「最强组」）。此时必须让覆盖面大的胜出，
        // 而不是让 id 小的胜出——实测 622(id 小、覆盖弱) 就是这样压掉 900080 的。
        let small_id_weak = RankedHit {
            poc_id: 622,
            score: 0.9,
            title_coverage: 0.0,
            coverage_score: 0.9,
            coverage: 0.33,
            matched_groups: vec!["upload".into()],
        };
        let big_id_strong = RankedHit {
            poc_id: 900080,
            score: 0.9,
            title_coverage: 0.0,
            coverage_score: 2.4,
            coverage: 1.0,
            matched_groups: vec!["bypass".into(), "upload".into(), "webshell".into()],
        };
        let mut v = vec![small_id_weak.clone(), big_id_strong.clone()];
        v.sort_by(rank_order);
        assert_eq!(v[0].poc_id, 900080, "覆盖面大的必须排前: {v:?}");
    }

    #[test]
    fn rank_order_is_total_and_stable() {
        // 完全同分同覆盖 → 按 id 升序，结果可复现
        let a = RankedHit {
            poc_id: 5,
            score: 1.0,
            coverage_score: 1.0,
            coverage: 1.0,
            title_coverage: 0.0,
            matched_groups: vec!["x".into()],
        };
        let b = RankedHit {
            poc_id: 7,
            ..a.clone()
        };
        let mut v = [b, a];
        v.sort_by(rank_order);
        assert_eq!(v.iter().map(|h| h.poc_id).collect::<Vec<_>>(), vec![5, 7]);
    }

    #[test]
    fn empty_query_and_missing_index_are_not_errors() {
        let conn = fixture();
        let syn = Synonyms::default();
        assert!(search_groups(&conn, "", &syn, &SearchConfig::default())
            .unwrap()
            .is_empty());

        let bare = Connection::open_in_memory().unwrap();
        assert!(search_groups(&bare, "上传", &syn, &SearchConfig::default())
            .unwrap()
            .is_empty());
    }

    #[test]
    fn coverage_is_reported() {
        let conn = fixture();
        let syn = Synonyms::default();
        let hits = search_groups(&conn, "上传 webshell", &syn, &SearchConfig::default()).unwrap();
        assert!(!hits.is_empty());
        for h in &hits {
            assert!(h.coverage > 0.0 && h.coverage <= 1.0, "{h:?}");
            assert!(!h.matched_groups.is_empty());
            assert!(h.coverage_score > 0.0, "{h:?}");
        }
    }

    #[test]
    fn min_groups_rounds_up_and_never_zero() {
        assert_eq!(min_groups(4, 0.5), 2);
        assert_eq!(min_groups(5, 0.5), 3);
        assert_eq!(min_groups(1, 0.5), 1);
        assert_eq!(min_groups(3, 0.0), 1);
        assert_eq!(min_groups(3, 1.0), 3);
    }

    #[test]
    fn explain_groups_shows_partition() {
        let syn = Synonyms::from_json_str(r#"{"upload":["上传","图片上传"]}"#);
        let g = explain_groups("图片上传 webshell", &syn);
        assert_eq!(g.len(), 2, "{g:?}");
        assert_eq!(g[0].0, "upload");
        assert_eq!(g[1].0, "webshell");
    }
}
