//! SLO 计算（E10 R6 的第二半：错误率 / QPS / 队列积压 / 尾延迟）。
//!
//! 为什么需要它：`METRICS-AND-ALERTS.md` §3 当时记的是「错误率/队列积压/QPS 没有
//! 来源」，所以这几条告警只能缺着。这半边的来源其实一直在库里——`tool_run` 的
//! `status`/`created_at`/`started_at`/`finished_at`/`duration_ms` 就是答案，缺的是
//! **把行数变成率**的那一步。本模块只做这一步计算，不读库（读库在 `rp-slo` 里），
//! 于是判据可以在内存里用夹具反复验证。
//!
//! 三条口径（写死在代码里、也在 `docs/operations/SLO.md` 里复述）：
//! 1. **分母只算终态**：`error_rate = (FAILED+TIMED_OUT) / 终态数`。把还在跑的算进
//!    分母，会让错误率随在办量飘；把 `CANCELLED` 算成错误，会把「人主动取消」记成
//!    故障。
//! 2. **没样本时给 `None` 而不是 0**：0% 错误率和「一条都没跑过」是两件事，前者可以
//!    触发「一切正常」，后者应该触发 `absent()`。这是本项目的老账：编出来的 0 比缺
//!    数据更危险。
//! 3. **积压要分「在跑」与「卡住」**：非终态总数会随负载正常波动，只有超过
//!    `stuck_after_secs` 还没进终态的才是需要人看的；两者都给，才不会被误读。

use chrono::{DateTime, Utc};

/// `tool_run` 里参与 SLO 计算的列（不读其他列，避免把 SLO 绑死在表结构细节上）。
#[derive(Debug, Clone, PartialEq)]
pub struct RunFact {
    pub status: String,
    pub created_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub duration_ms: Option<i64>,
}

/// 终态集合（与 `tool_run.status` 的 CHECK 一致）。
pub fn is_terminal(status: &str) -> bool {
    matches!(status, "SUCCEEDED" | "FAILED" | "TIMED_OUT" | "CANCELLED")
}

/// 「失败」集合：只算系统侧失败，不算人主动取消。
pub fn is_failure(status: &str) -> bool {
    matches!(status, "FAILED" | "TIMED_OUT")
}

#[derive(Debug, Clone, PartialEq)]
pub struct SloReport {
    /// 窗口内的**终态**行数（QPS 分子；非终态只算进积压）。
    pub total: u64,
    /// 窗口内的终态行数（错误率分母）。
    pub terminal: u64,
    pub failed: u64,
    pub cancelled: u64,
    /// `failed / terminal`；`terminal == 0` 时 `None`。
    pub error_rate: Option<f64>,
    /// `total / 窗口秒数`；窗口非正时 `None`。
    pub qps: Option<f64>,
    /// 非终态（QUEUED/WAITING_FOR_RUNNER/PREPARING/RUNNING）总数。
    pub backlog_running: u64,
    /// 非终态且 `created_at < now - stuck_after` 的行数。
    pub backlog_stuck: u64,
    /// 终态行 `duration_ms` 的 p95（nearest-rank）；无样本时 `None`。
    pub p95_ms: Option<f64>,
    /// 参与 p95 的样本数。
    pub latency_samples: usize,
    /// 解析不出时间戳的行数（说出来，而不是悄悄丢掉）。
    pub unparsable: u64,
}

fn parse_ts(raw: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

/// nearest-rank p95：`idx = ceil(0.95 * n) - 1`（1-based 排名 → 0-based 下标）。
pub fn percentile_nearest_rank(values: &[f64], p: f64) -> Option<f64> {
    if values.is_empty() || !(0.0..=1.0).contains(&p) {
        return None;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = sorted.len();
    let rank = ((p * n as f64).ceil() as usize).max(1).min(n);
    Some(sorted[rank - 1])
}

/// 计算一份 SLO 报告。
///
/// - `window_secs`：窗口长度（秒），用于把「行数」变成 QPS。
/// - `window_start`：窗口起点；`created_at < window_start` 的行不参与（由调用方过滤
///   更省事，但这里也兜一层，避免调用方忘了过滤导致 QPS 虚高）。
/// - `now`：算积压的参照时刻（显式传入，测试才能钉死时间）。
/// - `stuck_after_secs`：非终态超过多久算「卡住」。
pub fn compute(
    rows: &[RunFact],
    window_secs: f64,
    window_start: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    stuck_after_secs: i64,
) -> SloReport {
    let mut report = SloReport {
        total: 0,
        terminal: 0,
        failed: 0,
        cancelled: 0,
        error_rate: None,
        qps: None,
        backlog_running: 0,
        backlog_stuck: 0,
        p95_ms: None,
        latency_samples: 0,
        unparsable: 0,
    };
    let mut durations: Vec<f64> = Vec::new();

    for row in rows {
        let created = match parse_ts(&row.created_at) {
            Some(t) => t,
            None => {
                report.unparsable += 1;
                continue;
            }
        };

        // 积压**不受窗口约束**：一个在 1 小时窗口里卡了 2 小时的任务，必须报出来。
        // 这正是 SLO 与「窗口内统计」的区别——窗口是给"率"用的，积压是"当前状态"。
        if !is_terminal(&row.status) {
            report.backlog_running += 1;
            let age = now.signed_duration_since(created).num_seconds();
            if age > stuck_after_secs {
                report.backlog_stuck += 1;
            }
            continue;
        }

        if let Some(start) = window_start {
            if created < start {
                continue;
            }
        }
        report.total += 1;
        report.terminal += 1;
        if is_failure(&row.status) {
            report.failed += 1;
        }
        if row.status == "CANCELLED" {
            report.cancelled += 1;
        }
        if let Some(ms) = row.duration_ms {
            if ms >= 0 {
                durations.push(ms as f64);
                report.latency_samples += 1;
            }
        }
    }

    if report.terminal > 0 {
        report.error_rate = Some(report.failed as f64 / report.terminal as f64);
    }
    if window_secs > 0.0 {
        report.qps = Some(report.total as f64 / window_secs);
    }
    report.p95_ms = percentile_nearest_rank(&durations, 0.95);
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn t(s: &str) -> DateTime<Utc> {
        parse_ts(s).expect("夹具时间必须可解析")
    }

    fn row(status: &str, created: &str, duration_ms: Option<i64>) -> RunFact {
        RunFact {
            status: status.to_string(),
            created_at: created.to_string(),
            started_at: None,
            finished_at: None,
            duration_ms,
        }
    }

    #[test]
    fn terminal_and_failure_sets_follow_status_check() {
        for s in ["SUCCEEDED", "FAILED", "TIMED_OUT", "CANCELLED"] {
            assert!(is_terminal(s), "{s} 应为终态");
        }
        for s in ["QUEUED", "WAITING_FOR_RUNNER", "PREPARING", "RUNNING"] {
            assert!(!is_terminal(s), "{s} 不应为终态");
        }
        assert!(is_failure("FAILED") && is_failure("TIMED_OUT"));
        assert!(!is_failure("CANCELLED"), "人主动取消不算故障");
        assert!(!is_failure("SUCCEEDED"));
    }

    #[test]
    fn error_rate_excludes_cancelled_and_non_terminal() {
        let now = t("2026-12-11T00:00:00Z");
        let rows = vec![
            row("SUCCEEDED", "2026-12-10T23:00:00Z", Some(10)),
            row("FAILED", "2026-12-10T23:01:00Z", Some(20)),
            row("CANCELLED", "2026-12-10T23:02:00Z", Some(30)),
            row("RUNNING", "2026-12-10T23:59:00Z", None),
        ];
        let r = compute(&rows, 3600.0, None, now, 600);
        // total 只数窗口内终态（非终态只进积压），与 QPS 的分子同一口径。
        assert_eq!(r.total, 3);
        assert_eq!(r.terminal, 3);
        assert_eq!(r.failed, 1);
        assert_eq!(r.cancelled, 1);
        assert!((r.error_rate.unwrap() - 1.0 / 3.0).abs() < 1e-12);
        assert_eq!(r.backlog_running, 1);
    }

    #[test]
    fn empty_terminal_set_yields_none_not_zero() {
        let now = t("2026-12-11T00:00:00Z");
        let rows = vec![row("RUNNING", "2026-12-10T23:59:30Z", None)];
        let r = compute(&rows, 60.0, None, now, 600);
        assert_eq!(r.error_rate, None, "没有终态时不能报 0% 错误率");
        assert_eq!(r.p95_ms, None);
        assert_eq!(r.latency_samples, 0);
        assert!(r.qps.is_some());
    }

    #[test]
    fn backlog_separates_running_from_stuck() {
        let now = t("2026-12-11T00:00:00Z");
        let rows = vec![
            row("RUNNING", "2026-12-10T23:59:00Z", None), // 60s，不算卡住
            row("QUEUED", "2026-12-10T22:00:00Z", None),  // 2h，卡住
            row("PREPARING", "2026-12-10T23:30:00Z", None), // 30min，卡住
        ];
        let r = compute(&rows, 3600.0, None, now, 600);
        assert_eq!(r.backlog_running, 3);
        assert_eq!(r.backlog_stuck, 2);
    }

    #[test]
    fn window_start_filters_old_rows_and_qps_uses_window() {
        let now = t("2026-12-11T00:00:00Z");
        let start = t("2026-12-10T23:00:00Z");
        let rows = vec![
            row("SUCCEEDED", "2026-12-10T22:00:00Z", Some(1)), // 窗口外
            row("SUCCEEDED", "2026-12-10T23:10:00Z", Some(2)),
            row("SUCCEEDED", "2026-12-10T23:50:00Z", Some(3)),
        ];
        let r = compute(&rows, 600.0, Some(start), now, 600);
        assert_eq!(r.total, 2);
        assert!((r.qps.unwrap() - 2.0 / 600.0).abs() < 1e-12);

        // 积压不受窗口约束：窗口外创建、但仍未终态的行必须仍然计进积压。
        let rows2 = vec![row("QUEUED", "2026-12-10T20:00:00Z", None)];
        let r2 = compute(&rows2, 600.0, Some(start), now, 600);
        assert_eq!(r2.total, 0);
        assert_eq!(r2.backlog_running, 1);
        assert_eq!(r2.backlog_stuck, 1);
    }

    #[test]
    fn p95_is_nearest_rank_and_ignores_missing_duration() {
        let now = t("2026-12-11T00:00:00Z");
        let mut rows: Vec<RunFact> = (1..=20)
            .map(|i| {
                row(
                    "SUCCEEDED",
                    "2026-12-10T23:00:00Z",
                    Some(i as i64), // 1..=20
                )
            })
            .collect();
        rows.push(row("SUCCEEDED", "2026-12-10T23:00:00Z", None)); // 无耗时，不参与
        let r = compute(&rows, 3600.0, None, now, 600);
        assert_eq!(r.latency_samples, 20);
        // nearest-rank p95, n=20 → rank=19 → 值 19
        assert_eq!(r.p95_ms, Some(19.0));
    }

    #[test]
    fn unparsable_timestamps_are_counted_not_silently_dropped() {
        let now = t("2026-12-11T00:00:00Z");
        let rows = vec![
            row("SUCCEEDED", "not-a-timestamp", Some(1)),
            row("SUCCEEDED", "2026-12-10T23:00:00Z", Some(2)),
        ];
        let r = compute(&rows, 3600.0, None, now, 600);
        assert_eq!(r.unparsable, 1);
        assert_eq!(r.total, 1);
        assert_eq!(r.terminal, 1);
    }

    #[test]
    fn percentile_edge_cases() {
        assert_eq!(percentile_nearest_rank(&[], 0.95), None);
        assert_eq!(percentile_nearest_rank(&[5.0], 0.95), Some(5.0));
        assert_eq!(percentile_nearest_rank(&[1.0, 2.0], 0.5), Some(1.0));
        assert_eq!(percentile_nearest_rank(&[1.0, 2.0], 1.0), Some(2.0));
        assert_eq!(percentile_nearest_rank(&[1.0], 1.5), None);
    }

    #[test]
    fn fixture_time_helper_is_utc() {
        // 防夹具写成非 UTC 后静默偏移（naive 时间 parse_from_rfc3339 会失败）。
        assert_eq!(
            t("2026-12-11T00:00:00Z"),
            Utc.with_ymd_and_hms(2026, 12, 11, 0, 0, 0).unwrap()
        );
    }
}
