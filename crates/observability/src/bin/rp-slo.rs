//! `rp-slo`：从 `tool_run` 算 SLO（错误率 / QPS / 积压 / p95），输出 JSON 或 Prometheus textfile。
//!
//! 用法：
//! ```text
//! rp-slo --db migrations/dev-p4.db                       # JSON 到 stdout
//! rp-slo --db … --window-secs 900 --format prometheus    # 供 node_exporter textfile
//! rp-slo --db … --format prometheus --out /var/lib/rip/metrics/slo.prom
//! ```
//!
//! 口径全部在 `observability::slo`（含单测）；这里只负责「读库 + 打印」，不重算判据。
//! 读不到库/表时**不编 0**：直接非零退出并说明原因——SLO 上报 0 比没上报危险。

use std::path::PathBuf;
use std::process::ExitCode;

use chrono::{Duration, Utc};
use observability::render::{render_textfile, Sample};
use observability::slo::{compute, RunFact};

struct Args {
    db: PathBuf,
    window_secs: i64,
    stuck_after_secs: i64,
    format: String,
    out: Option<PathBuf>,
}

fn usage() -> String {
    "用法: rp-slo --db <PATH> [--window-secs N] [--stuck-after-secs N] \
     [--format json|prometheus] [--out PATH]"
        .to_string()
}

fn parse_args() -> Result<Args, String> {
    let mut db: Option<PathBuf> = None;
    let mut window_secs: i64 = 3600;
    let mut stuck_after_secs: i64 = 600;
    let mut format = "json".to_string();
    let mut out: Option<PathBuf> = None;

    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--db" => db = Some(PathBuf::from(it.next().ok_or("--db 缺值")?)),
            "--window-secs" => {
                window_secs = it
                    .next()
                    .ok_or("--window-secs 缺值")?
                    .parse()
                    .map_err(|_| "--window-secs 不是整数")?
            }
            "--stuck-after-secs" => {
                stuck_after_secs = it
                    .next()
                    .ok_or("--stuck-after-secs 缺值")?
                    .parse()
                    .map_err(|_| "--stuck-after-secs 不是整数")?
            }
            "--format" => format = it.next().ok_or("--format 缺值")?,
            "--out" => out = Some(PathBuf::from(it.next().ok_or("--out 缺值")?)),
            "--help" | "-h" => return Err(usage()),
            other => return Err(format!("未知参数 {other}\n{}", usage())),
        }
    }
    if window_secs <= 0 {
        return Err("--window-secs 必须为正".into());
    }
    if !matches!(format.as_str(), "json" | "prometheus") {
        return Err(format!("--format 只接受 json|prometheus（收到 {format}）"));
    }
    Ok(Args {
        db: db.ok_or_else(|| format!("必须给 --db\n{}", usage()))?,
        window_secs,
        stuck_after_secs,
        format,
        out,
    })
}

fn load(db: &PathBuf) -> Result<Vec<RunFact>, String> {
    if !db.exists() {
        return Err(format!("库不存在: {}", db.display()));
    }
    // 只读打开：SLO 上报绝不能写业务库。
    let conn = rusqlite::Connection::open_with_flags(
        db,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
    )
    .map_err(|e| format!("打开 {} 失败: {e}", db.display()))?;
    let mut stmt = conn
        .prepare("SELECT status, created_at, started_at, finished_at, duration_ms FROM tool_run")
        .map_err(|e| format!("tool_run 不可查（库里有这张表吗）: {e}"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok(RunFact {
                status: r.get(0)?,
                created_at: r.get(1)?,
                started_at: r.get(2).ok(),
                finished_at: r.get(3).ok(),
                duration_ms: r.get(4).ok(),
            })
        })
        .map_err(|e| format!("查询 tool_run 失败: {e}"))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| format!("读取行失败: {e}"))?);
    }
    Ok(out)
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("{msg}");
            return ExitCode::from(2);
        }
    };
    let rows = match load(&args.db) {
        Ok(r) => r,
        Err(msg) => {
            eprintln!("[rp-slo] {msg}");
            return ExitCode::from(1);
        }
    };

    let now = Utc::now();
    let window_start = now - Duration::seconds(args.window_secs);
    let report = compute(
        &rows,
        args.window_secs as f64,
        Some(window_start),
        now,
        args.stuck_after_secs,
    );

    let body = if args.format == "json" {
        let error_rate = report.error_rate.map(|v| serde_json::json!(v));
        let qps = report.qps.map(|v| serde_json::json!(v));
        let p95 = report.p95_ms.map(|v| serde_json::json!(v));
        serde_json::json!({
            "window_secs": args.window_secs,
            "stuck_after_secs": args.stuck_after_secs,
            "total": report.total,
            "terminal": report.terminal,
            "failed": report.failed,
            "cancelled": report.cancelled,
            "error_rate": error_rate,
            "qps": qps,
            "backlog_running": report.backlog_running,
            "backlog_stuck": report.backlog_stuck,
            "p95_ms": p95,
            "latency_samples": report.latency_samples,
            "unparsable": report.unparsable,
        })
        .to_string()
    } else {
        let mut samples = vec![
            Sample::gauge("rip_slo_total", "窗口内 tool_run 行数", report.total as f64),
            Sample::gauge(
                "rip_slo_terminal",
                "窗口内终态行数（错误率分母）",
                report.terminal as f64,
            ),
            Sample::gauge(
                "rip_slo_failed",
                "窗口内 FAILED+TIMED_OUT 行数",
                report.failed as f64,
            ),
            Sample::gauge(
                "rip_slo_cancelled",
                "窗口内 CANCELLED 行数（不算故障）",
                report.cancelled as f64,
            ),
            Sample::gauge(
                "rip_slo_backlog_running",
                "非终态总行数（含正常在办）",
                report.backlog_running as f64,
            ),
            Sample::gauge(
                "rip_slo_backlog_stuck",
                "非终态且超过阈值未进终态的行数",
                report.backlog_stuck as f64,
            ),
            Sample::gauge(
                "rip_slo_latency_samples",
                "参与 p95 的样本数",
                report.latency_samples as f64,
            ),
            Sample::gauge(
                "rip_slo_unparsable",
                "created_at 解析失败而被跳过的行数",
                report.unparsable as f64,
            ),
        ];
        // 没有样本就不发样本：让 absent() 生效，而不是造一个 0。
        if let Some(v) = report.error_rate {
            samples.push(Sample::gauge(
                "rip_slo_error_rate",
                "failed / terminal（不含 CANCELLED）",
                v,
            ));
        }
        if let Some(v) = report.qps {
            samples.push(Sample::gauge("rip_slo_qps", "total / window_secs", v));
        }
        if let Some(v) = report.p95_ms {
            samples.push(Sample::gauge(
                "rip_slo_p95_ms",
                "终态行 duration_ms 的 nearest-rank p95",
                v,
            ));
        }
        render_textfile(&samples)
    };

    match args.out {
        Some(path) => {
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    if let Err(e) = std::fs::create_dir_all(parent) {
                        eprintln!("[rp-slo] 建目录 {} 失败: {e}", parent.display());
                        return ExitCode::from(1);
                    }
                }
            }
            if let Err(e) = std::fs::write(&path, format!("{body}\n")) {
                eprintln!("[rp-slo] 写 {} 失败: {e}", path.display());
                return ExitCode::from(1);
            }
            eprintln!("[rp-slo] 已写 {}", path.display());
        }
        None => println!("{body}"),
    }
    ExitCode::SUCCESS
}
