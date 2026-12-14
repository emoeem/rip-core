//! 上游数据源新鲜度（P1-2）：`k_source_sync` 账本 + 按 `poc.updated_at` 回退推断。
//!
//! # 为什么需要这张表
//!
//! 实测知识库里 `nuclei` 14,111 条的最后更新时间停在 2026-11-02、`web` 451 条停在
//! 2026-11-04，距 2026-12-14 已经过期 6 周；但检索面从来不告诉调用方「这批结果来自
//! 六周前的快照」。同步靠一次性导入脚本，没有「上一次成功同步是什么时候」的记录。
//!
//! 这里不替调用方下载上游（下载/构建由 `scripts/rtis_source_refresh.py` 负责），
//! 只维护一份可读的同步账本，并把「最新数据是什么时候的、是否过期」暴露给统计与检索。
//!
//! 账本行优先于 `MAX(poc.updated_at)`：因为一次同步可能产出 0 条新记录（上游没变），
//! 只看 `poc.updated_at` 会把这种情况误报成「从未同步」。

use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use rusqlite::{params, Connection, Result as SqlResult};
use serde::{Deserialize, Serialize};

/// 同步账本表名。
pub const SYNC_TABLE: &str = "k_source_sync";

/// 默认的过期阈值：30 天没有成功同步即视为 stale。
pub const DEFAULT_STALE_AFTER_DAYS: i64 = 30;

/// 单个数据源的新鲜度。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceFreshness {
    pub source: String,
    pub last_synced: Option<String>,
    pub age_days: Option<f64>,
    pub stale: bool,
    /// true = 来自 k_source_sync 账本；false = 从 `poc.updated_at` 推断。
    pub recorded: bool,
    pub source_url: Option<String>,
    pub pinned_ref: Option<String>,
    pub note: Option<String>,
    pub row_count: i64,
}

/// 建表（幂等）。只在写入路径调用；只读连接拿不到写锁时由调用方决定是否忽略。
pub fn ensure_sync_table(conn: &Connection) -> SqlResult<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS k_source_sync (
            source       TEXT PRIMARY KEY,
            last_synced  TEXT NOT NULL,
            source_url   TEXT,
            pinned_ref   TEXT,
            note         TEXT
        );",
    )
}

/// 记录一次成功同步。
pub fn record_sync(
    conn: &Connection,
    source: &str,
    last_synced: &str,
    source_url: Option<&str>,
    pinned_ref: Option<&str>,
    note: Option<&str>,
) -> SqlResult<()> {
    ensure_sync_table(conn)?;
    conn.execute(
        "INSERT INTO k_source_sync (source, last_synced, source_url, pinned_ref, note) \
         VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT(source) DO UPDATE SET last_synced = excluded.last_synced, \
            source_url = COALESCE(excluded.source_url, k_source_sync.source_url), \
            pinned_ref = COALESCE(excluded.pinned_ref, k_source_sync.pinned_ref), \
            note = COALESCE(excluded.note, k_source_sync.note)",
        params![source, last_synced, source_url, pinned_ref, note],
    )?;
    Ok(())
}

/// 解析时间戳：RFC3339（含 `Z` / 小数秒）或 SQLite 风格的 `YYYY-MM-DD HH:MM:SS`。
pub fn parse_ts(s: &str) -> Option<DateTime<Utc>> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(d) = DateTime::parse_from_rfc3339(s) {
        return Some(d.with_timezone(&Utc));
    }
    for fmt in [
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%dT%H:%M:%S%.fZ",
        "%Y-%m-%d",
    ] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(Utc.from_utc_datetime(&naive));
        }
        if let Ok(d) = chrono::NaiveDate::parse_from_str(s, fmt) {
            return Some(Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0)?));
        }
    }
    None
}

/// 每个来源的最新数据时间：账本优先，缺账本行时回退到 `MAX(poc.updated_at)`。
///
/// `now` 传 `None` 用当前 UTC 时间；`stale_after_days <= 0` 用默认 30 天。
pub fn source_freshness(
    conn: &Connection,
    now: Option<&str>,
    stale_after_days: i64,
) -> SqlResult<Vec<SourceFreshness>> {
    let threshold = if stale_after_days > 0 {
        stale_after_days
    } else {
        DEFAULT_STALE_AFTER_DAYS
    };
    let now_dt = match now {
        Some(s) => parse_ts(s).unwrap_or_else(Utc::now),
        None => Utc::now(),
    };

    // 1) poc 表按来源聚合行数与最新 updated_at
    let mut rows: Vec<(String, i64, Option<String>)> = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT COALESCE(source, ''), COUNT(*), MAX(updated_at) FROM poc GROUP BY COALESCE(source, '')",
        )?;
        let iter = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })?;
        for row in iter {
            rows.push(row?);
        }
    }

    // 2) k_source_sync 账本（表可能不存在：不存在就按空账本处理）
    type LedgerRow = (
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let mut ledger: Vec<LedgerRow> = Vec::new();
    if let Ok(mut stmt) =
        conn.prepare("SELECT source, last_synced, source_url, pinned_ref, note FROM k_source_sync")
    {
        if let Ok(iter) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
            ))
        }) {
            for item in iter.flatten() {
                ledger.push(item);
            }
        }
    }

    // 3) 合并：来源 = poc 聚合 ∪ 账本行
    let mut sources: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for (s, _, _) in &rows {
        sources.insert(s.clone());
    }
    for (s, _, _, _, _) in &ledger {
        sources.insert(s.clone());
    }

    let mut out: Vec<SourceFreshness> = Vec::new();
    for source in sources {
        let row = rows.iter().find(|(s, _, _)| *s == source);
        let led = ledger.iter().find(|(s, _, _, _, _)| *s == source);
        let (row_count, inferred_at) = match row {
            Some((_, count, at)) => (*count, at.clone().filter(|s| !s.trim().is_empty())),
            None => (0, None),
        };
        let (last_synced, recorded) = match led {
            Some((_, at, _, _, _)) => (Some(at.clone()), true),
            None => (inferred_at, false),
        };
        let age_days = last_synced
            .as_deref()
            .and_then(parse_ts)
            .map(|dt| ((now_dt - dt).num_seconds() as f64 / 86400.0 * 10.0).round() / 10.0)
            .map(|v| v.max(0.0));
        let stale = match age_days {
            Some(a) => a > threshold as f64,
            None => true,
        };
        let (source_url, pinned_ref, note) = match led {
            Some((_, _, url, pref, note)) => (url.clone(), pref.clone(), note.clone()),
            None => (None, None, None),
        };
        out.push(SourceFreshness {
            source,
            last_synced,
            age_days,
            stale,
            recorded,
            source_url,
            pinned_ref,
            note,
            row_count,
        });
    }

    // 过期在前，其次按年龄降序，再按来源名
    out.sort_by(|a, b| {
        b.stale
            .cmp(&a.stale)
            .then_with(|| {
                b.age_days
                    .unwrap_or(f64::MAX)
                    .partial_cmp(&a.age_days.unwrap_or(f64::MAX))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| a.source.cmp(&b.source))
    });
    Ok(out)
}

/// 只返回已过期的来源（检索面展示用）。
pub fn stale_sources(
    conn: &Connection,
    now: Option<&str>,
    stale_after_days: i64,
) -> SqlResult<Vec<SourceFreshness>> {
    Ok(source_freshness(conn, now, stale_after_days)?
        .into_iter()
        .filter(|s| s.stale)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE poc (id INTEGER PRIMARY KEY, title TEXT, source TEXT, source_url TEXT, updated_at TEXT);",
        )
        .unwrap();
        conn
    }

    #[test]
    fn ledger_overrides_inferred_time_and_flags_stale() {
        let conn = db();
        conn.execute(
            "INSERT INTO poc VALUES (1, 'a', 'nuclei', 'https://x', '2026-11-02T16:40:31.690Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO poc VALUES (2, 'b', 'self', 'https://x', '2026-12-14T00:00:00Z')",
            [],
        )
        .unwrap();

        let f = source_freshness(&conn, Some("2026-12-14T00:00:00Z"), 30).unwrap();
        let nuclei = f.iter().find(|s| s.source == "nuclei").unwrap();
        assert!(nuclei.stale);
        assert!(!nuclei.recorded);
        assert!(nuclei.age_days.unwrap() > 41.0);
        let self_ = f.iter().find(|s| s.source == "self").unwrap();
        assert!(!self_.stale);
        assert_eq!(self_.row_count, 1);
        assert_eq!(f.first().unwrap().source, "nuclei", "stale first");

        record_sync(
            &conn,
            "nuclei",
            "2026-12-13T00:00:00Z",
            Some("https://github.com/projectdiscovery/nuclei-templates"),
            Some("abc123"),
            Some("manual test"),
        )
        .unwrap();
        let f2 = source_freshness(&conn, Some("2026-12-14T00:00:00Z"), 30).unwrap();
        let n2 = f2.iter().find(|s| s.source == "nuclei").unwrap();
        assert!(n2.recorded);
        assert!(!n2.stale);
        assert_eq!(n2.pinned_ref.as_deref(), Some("abc123"));
        assert_eq!(n2.row_count, 1);
    }

    #[test]
    fn source_without_any_timestamp_is_stale() {
        let conn = db();
        conn.execute("INSERT INTO poc VALUES (1, 'x', 'manual', '', '')", [])
            .unwrap();
        let f = stale_sources(&conn, Some("2026-12-14T00:00:00Z"), 30).unwrap();
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].source, "manual");
        assert!(f[0].last_synced.is_none());
    }

    #[test]
    fn parse_ts_handles_z_and_space_forms() {
        assert!(parse_ts("2026-11-02T16:40:31.690Z").is_some());
        assert!(parse_ts("2026-12-13 03:42:29").is_some());
        assert!(parse_ts("2026-12-13").is_some());
        assert!(parse_ts("not a time").is_none());
    }
}
