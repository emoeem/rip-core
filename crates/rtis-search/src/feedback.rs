//! `k_event` 轻量反馈（P2-1）：把检索漏斗里的复用/拒绝信号折算成排序乘数。
//!
//! 数据基础很小（`k_event` 里 `applied`/`selected`/`rejected` 加起来不到 60 条），
//! 所以它是 tiebreaker 级别的温和信号，不覆盖相关性排序：
//! 乘数限制在 `[0.8, 1.2]`，没有事件的条目完全不参与（乘数 1.0）。
//!
//! 表缺失（旧库 / 测试 fixture）时返回空 map，不把反馈缺失变成检索失败。

use std::collections::HashMap;

use rusqlite::{params_from_iter, Connection, OptionalExtension, Result as SqlResult};

pub const APPLIED_W: f64 = 0.08;
pub const SELECTED_W: f64 = 0.04;
pub const OPENED_W: f64 = 0.01;
pub const REJECTED_W: f64 = 0.06;
pub const MIN_MULTIPLIER: f64 = 0.8;
pub const MAX_MULTIPLIER: f64 = 1.2;

/// 由四类事件计数算乘数：`1 + Σ w·ln(1+n)`（拒绝为负），clamp 到 `[0.8, 1.2]`。
pub fn multiplier(applied: i64, selected: i64, opened: i64, rejected: i64) -> f64 {
    let raw = 1.0
        + APPLIED_W * ((1 + applied.max(0)) as f64).ln()
        + SELECTED_W * ((1 + selected.max(0)) as f64).ln()
        + OPENED_W * ((1 + opened.max(0)) as f64).ln()
        - REJECTED_W * ((1 + rejected.max(0)) as f64).ln();
    raw.clamp(MIN_MULTIPLIER, MAX_MULTIPLIER)
}

/// 查询给定 poc id 的事件乘数；没有事件的条目不在 map 里（调用方按 1.0 处理）。
/// `k_event` 表不存在时返回空 map。
pub fn event_multipliers(conn: &Connection, ids: &[i64]) -> SqlResult<HashMap<i64, f64>> {
    let mut out = HashMap::new();
    if ids.is_empty() {
        return Ok(out);
    }
    let has_table: bool = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='k_event'",
            [],
            |_| Ok(true),
        )
        .optional()?
        .unwrap_or(false);
    if !has_table {
        return Ok(out);
    }
    let placeholders = ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
    let sql = format!(
        "SELECT knowledge_id, \
                SUM(CASE WHEN event='applied' THEN 1 ELSE 0 END), \
                SUM(CASE WHEN event='selected' THEN 1 ELSE 0 END), \
                SUM(CASE WHEN event='opened' THEN 1 ELSE 0 END), \
                SUM(CASE WHEN event='rejected' THEN 1 ELSE 0 END) \
         FROM k_event \
         WHERE knowledge_id IN ({placeholders}) \
         GROUP BY knowledge_id"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(ids.iter()), |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, i64>(4)?,
        ))
    })?;
    for row in rows {
        let (id, applied, selected, opened, rejected) = row?;
        out.insert(id, multiplier(applied, selected, opened, rejected));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiplier_is_neutral_without_events() {
        let m = multiplier(0, 0, 0, 0);
        // ln(1)=0 → 期望恰好 1.000，但浮点累加有 1e-16 级误差
        assert!((m - 1.0).abs() < 1e-12, "m={m}");
    }

    #[test]
    fn applied_beats_rejected_and_both_clamped() {
        assert!(multiplier(10, 0, 0, 0) > 1.0);
        assert!(multiplier(0, 0, 0, 10) < 1.0);
        assert!(multiplier(100000, 100000, 100000, 0) <= MAX_MULTIPLIER);
        assert!(multiplier(0, 0, 0, 100000) >= MIN_MULTIPLIER);
        assert_eq!(multiplier(100000, 0, 0, 0), MAX_MULTIPLIER);
        assert_eq!(multiplier(0, 0, 0, 100000), MIN_MULTIPLIER);
    }

    #[test]
    fn missing_table_is_empty_not_error() {
        let conn = Connection::open_in_memory().unwrap();
        let m = event_multipliers(&conn, &[1, 2, 3]).unwrap();
        assert!(m.is_empty());
    }

    #[test]
    fn counts_events_per_knowledge_id() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE k_event (id INTEGER PRIMARY KEY, knowledge_id INTEGER, event TEXT);",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO k_event (knowledge_id,event) VALUES (7,'applied'),(7,'applied'),(7,'opened'),(8,'rejected')",
            [],
        )
        .unwrap();
        let m = event_multipliers(&conn, &[7, 8, 9]).unwrap();
        assert!(m.get(&7).copied().unwrap() > 1.0);
        assert!(m.get(&8).copied().unwrap() < 1.0);
        assert!(!m.contains_key(&9));
        assert_eq!(m.len(), 2);
    }
}
