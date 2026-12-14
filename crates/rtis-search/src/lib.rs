//! RTIS 知识层检索核心：jieba 分词 + SQLite FTS5 `bm25()` 相关性排序。
//!
//! 取代两处手写实现：
//! - `integrations/rtis/rtis-bridge.js` 的 `_candidates`（8 字段 LIKE 扫表）与
//!   `scoreRow`（手写 3.0/2.0/1.0 字段加权 + 覆盖率门禁 + SAT 饱和）；
//! - `integrations/rtis/rt.py` 的 `poc search`（同为 LIKE 扫表，无相关性排序）。
//!
//! 为什么换成 FTS5 bm25：字段加权、文档长度归一、词频饱和这三件事 bm25 都有原生实现，
//! 手写版每一项都要单独标定阈值（`GROUP_MATCH_RATIO`、`MIN_TEXT`、`SAT`、
//! `CONTENT_LEN_REF`、`FIELD_W`），而且中文切词一改就要全部重标——实测灌 125 条 skill
//! 后召回从 11/11 掉到 10/11，就是长度归一化缺失导致的。bm25 把「长度归一」写进了
//! 公式本身（`k1`/`b` 参数），不需要随语料分布重调。
//!
//! 业务权重（证据等级 K0~K4、时效衰减、已验证偏置）属于知识层的领域语义，不是文本
//! 相关性 —— 但**本模块目前只实现了纯相关性排序**：`ranking.rs` 里没有 evidence_level
//! 项（2026-12-14 核实：全仓 `evidence_level` 只出现在 `kmeta.rs` / `governance.rs`）。
//! 想按证据等级收窄噪音，要么在 SQL 里按 `poc.verified` 过滤，要么在调用方（MCP 的
//! `redteam_poc_search` 已按 verified/K2+ 分层，K0 折进 alternatives）做，别指望引擎。
//! 这段注释以前写成「已保留在 Rust 侧」，与代码不符（doc-vs-code drift），一并改掉。

pub mod feedback;
pub mod governance;
pub mod kmeta;
pub mod ranking;
pub mod semantic;
pub mod sources;
pub mod synonyms;
pub mod tokenize;
pub mod util;

pub use governance::{list_proposals, propose, review, scan_gaps, Gap, ReviewOutcome};
pub use kmeta::{backfill, sync_k_meta, PocRow, SyncAction};
pub use ranking::{explain_groups, search_groups, RankedHit, SearchConfig};
pub use sources::{record_sync, source_freshness, stale_sources, SourceFreshness};
pub use synonyms::Synonyms;
pub use tokenize::{is_han, query_terms, segment};
pub use util::{format_iso, now_iso_ms, now_iso_secs};

use rusqlite::{Connection, Result as SqlResult};
use serde::{Deserialize, Serialize};

/// FTS5 表名。与 `poc_fts` 区分开，避免影响既有插件读取旧表。
pub const FTS_TABLE: &str = "poc_fts_v2";

/// 各字段的 bm25 列权重，列序必须与 [`FTS_COLUMNS`] 一致。
///
/// 标定依据：`title`/`cve` 是人工精炼的检索锚点，给最高档；`tags`/`description`
/// 次之；`content` 是长正文（skill 可达 18KB），给最低档——这正是早期实现缺的
/// 长度归一，bm25 的 `b` 参数会在此基础上再按实际文档长度调整。
pub const BM25_WEIGHTS: [f64; 7] = [
    3.0, // title
    3.0, // cve
    2.0, // component
    1.0, // versions
    2.0, // tags
    2.0, // description
    1.0, // content
];

/// 索引列，顺序与 [`BM25_WEIGHTS`] 严格对应。
pub const FTS_COLUMNS: [&str; 7] = [
    "title",
    "cve",
    "component",
    "versions",
    "tags",
    "description",
    "content",
];

/// 检索命中。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Hit {
    pub poc_id: i64,
    /// bm25 原始分（SQLite 返回负值，越负越相关）。
    pub bm25: f64,
    /// 归一化相关性 ∈ (0,1]，供业务层与证据等级/时效加权。
    pub relevance: f64,
}

/// 把 bm25 原始分转成 (0,1] 的单调映射。
///
/// SQLite 的 bm25 是**负的**未归一化分（越相关越负，量纲随语料变化）。直接拿它做
/// 阈值会在语料增长后失效——这也是早期实现要引入 `SAT` 常数的原因。这里用
/// `r = -b / (1 - b)`（b<0 时单调递增、值域 (0,1)）：不需要标定常数，语料变大时
/// 排序不变，只有绝对值的解释随之伸缩。
pub fn normalize_bm25(bm25: f64) -> f64 {
    if !bm25.is_finite() {
        return 0.0;
    }
    if bm25 >= 0.0 {
        return 0.0;
    }
    let x = -bm25;
    x / (1.0 + x)
}

/// 建 FTS5 表（幂等）。
pub fn ensure_fts_table(conn: &Connection) -> SqlResult<()> {
    conn.execute_batch(&format!(
        "CREATE VIRTUAL TABLE IF NOT EXISTS {FTS_TABLE} USING fts5(\
            title, cve, component, versions, tags, description, content,\
            tokenize='unicode61 remove_diacritics 2')"
    ))
}

/// 重建索引：清空后按 `poc` 表全量灌入。
///
/// 返回写入行数。调用方负责事务边界（批量导入时应在外面开事务）。
pub fn rebuild_index(conn: &Connection) -> SqlResult<usize> {
    ensure_fts_table(conn)?;
    conn.execute(&format!("DELETE FROM {FTS_TABLE}"), [])?;

    let mut select = conn.prepare(
        "SELECT id, title, cve, component, versions, tags, description, content FROM poc",
    )?;
    let mut insert = conn.prepare(&format!(
        "INSERT INTO {FTS_TABLE}(rowid, title, cve, component, versions, tags, description, content) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"
    ))?;

    let mut count = 0usize;
    let mut rows = select.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        insert.execute(rusqlite::params![
            id,
            segment(row.get::<_, Option<String>>(1)?.as_deref().unwrap_or("")),
            segment(row.get::<_, Option<String>>(2)?.as_deref().unwrap_or("")),
            segment(row.get::<_, Option<String>>(3)?.as_deref().unwrap_or("")),
            segment(row.get::<_, Option<String>>(4)?.as_deref().unwrap_or("")),
            segment(row.get::<_, Option<String>>(5)?.as_deref().unwrap_or("")),
            segment(row.get::<_, Option<String>>(6)?.as_deref().unwrap_or("")),
            segment(row.get::<_, Option<String>>(7)?.as_deref().unwrap_or("")),
        ])?;
        count += 1;
    }
    Ok(count)
}

/// 在 FTS5 索引上检索，返回按相关性降序的命中。
///
/// 查询串构造：各词元以 `OR` 连接 + 短语保护。用 `OR` 而非 `AND` 是因为中文查询
/// 里常有修饰词（「点」「能否」），`AND` 会因单个虚词把整条查询打成零召回。
/// 召回后由 bm25 排序，弱命中自然排在后面，不需要靠布尔运算做粗筛。
pub fn search_index(conn: &Connection, query: &str, limit: usize) -> SqlResult<Vec<Hit>> {
    let terms = query_terms(query);
    if terms.is_empty() {
        return Ok(Vec::new());
    }
    // 词元里的双引号会破坏 FTS5 短语语法；jieba 已滤掉纯标点，这里防御性转义。
    let expr = terms
        .iter()
        .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" OR ");

    // bm25(t) 的权重参数顺序必须与建表的列序一致。
    let weights = BM25_WEIGHTS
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
    let mut hits = Vec::new();
    while let Some(row) = rows.next()? {
        let poc_id: i64 = row.get(0)?;
        let bm25: f64 = row.get(1)?;
        hits.push(Hit {
            poc_id,
            bm25,
            relevance: normalize_bm25(bm25),
        });
    }
    Ok(hits)
}

/// 单行刷新 `poc_fts_v2`（幂等）。`rebuild_index` 的增量版本。
///
/// 为什么需要它：`rtis-kit::poc` 的 `fts_refresh` 只维护旧的 `poc_fts`，
/// 而检索走 `poc_fts_v2` —— 于是 `rt poc add` 写入的条目查不到，直到有人手工
/// `rebuild` 全量重建。用这个函数在写事务里同步 v2，就不会再出现这个背离。
///
/// 调用方负责事务边界；同 id 已存在时先删后插，避免重复行。
/// 参数与 FTS 表的列一一对应，拆成结构体只会把同一份映射写两遍。
#[allow(clippy::too_many_arguments)]
pub fn refresh_row(
    conn: &Connection,
    poc_id: i64,
    title: &str,
    cve: &str,
    component: &str,
    versions: &str,
    tags: &str,
    description: &str,
    content: &str,
) -> SqlResult<()> {
    ensure_fts_table(conn)?;
    conn.execute(
        &format!("DELETE FROM {FTS_TABLE} WHERE rowid = ?1"),
        [poc_id],
    )?;
    conn.execute(
        &format!("INSERT INTO {FTS_TABLE}(rowid, title, cve, component, versions, tags, description, content) \
                  VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"),
        rusqlite::params![
            poc_id,
            segment(title), segment(cve), segment(component), segment(versions),
            segment(tags), segment(description), segment(content),
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bm25_normalization_is_monotonic_and_bounded() {
        // 越相关（越负）→ relevance 越大；且恒在 (0,1)
        let a = normalize_bm25(-30.0);
        let b = normalize_bm25(-1.0);
        assert!(a > b, "more negative bm25 must score higher: {a} vs {b}");
        assert!(a > 0.0 && a < 1.0);
        assert!(b > 0.0 && b < 1.0);
        // 非命中 / 非法值
        assert_eq!(normalize_bm25(0.0), 0.0);
        assert_eq!(normalize_bm25(f64::NAN), 0.0);
        assert_eq!(normalize_bm25(f64::INFINITY), 0.0);
    }

    #[test]
    fn fts_roundtrip_ranks_by_field_weight() {
        let conn = Connection::open_in_memory().unwrap();
        ensure_fts_table(&conn).unwrap();
        // 同一条查询词，一处只在标题、一处只在长正文：标题该赢
        conn.execute(
            &format!("INSERT INTO {FTS_TABLE}(rowid, title, content) VALUES (1, ?, '')"),
            rusqlite::params![segment("文件上传绕过")],
        )
        .unwrap();
        conn.execute(
            &format!("INSERT INTO {FTS_TABLE}(rowid, title, content) VALUES (2, '', ?)"),
            rusqlite::params![segment(
                "无关标题。正文里顺带提到文件上传绕过这件事，篇幅较长占位占位占位"
            )],
        )
        .unwrap();

        let hits = search_index(&conn, "文件上传绕过", 10).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].poc_id, 1, "title hit must outrank content hit");
        assert!(hits[0].relevance > hits[1].relevance);
    }

    #[test]
    fn rebuild_index_populates_from_poc_table() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE poc (id INTEGER PRIMARY KEY, title TEXT, cve TEXT, component TEXT,
                               versions TEXT, tags TEXT, description TEXT, content TEXT);
             INSERT INTO poc VALUES (1,'图片上传点能否落 webshell',NULL,'upload',NULL,
                                     'file-upload,webshell','判定回读字节是否被重编码','正文');
             INSERT INTO poc VALUES (2,'业务逻辑漏洞 越权',NULL,NULL,NULL,'idor','价格篡改','正文');",
        )
        .unwrap();
        let n = rebuild_index(&conn).unwrap();
        assert_eq!(n, 2);

        let hits = search_index(&conn, "上传重编码 webshell", 10).unwrap();
        assert_eq!(hits.first().map(|h| h.poc_id), Some(1));

        let hits2 = search_index(&conn, "业务逻辑漏洞 越权", 10).unwrap();
        assert_eq!(hits2.first().map(|h| h.poc_id), Some(2));
    }

    #[test]
    fn empty_query_returns_no_hits() {
        let conn = Connection::open_in_memory().unwrap();
        ensure_fts_table(&conn).unwrap();
        assert!(search_index(&conn, "", 10).unwrap().is_empty());
        assert!(search_index(&conn, "   ", 10).unwrap().is_empty());
    }
}
