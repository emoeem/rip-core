//! `rp-rollout`：探新旧两侧 → 出结论 → 落一条记录。**不自己切流量。**
//!
//! 用法：
//! ```text
//! rp-rollout --old 127.0.0.1:7800 --new 127.0.0.1:7801 --path /api/overview \
//!            --json-out /var/lib/rip/rollout/last.json
//! ```
//!
//! 退出码（供 shell 编排直接判）：
//!   0 = promote / advance（可以切）
//!   3 = rollback（新版不健康，切回旧版）
//!   4 = abort（两侧都不健康，人来看）
//!   1 = 参数/写盘错误（与判定无关，别当成"可以切"）

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use rollout::{decide, http_probe, Action, ProbeOutcome};

struct Args {
    old: String,
    new: String,
    path: String,
    auth: Option<String>,
    timeout_ms: u64,
    json_out: Option<PathBuf>,
}

fn usage() -> String {
    "用法: rp-rollout --old HOST:PORT --new HOST:PORT [--path /api/overview]\n\
     \x20               [--auth TOKEN] [--timeout-ms 1500] [--json-out FILE]\n\
     \n\
     退出码: 0=可切 3=回退 4=两侧都不健康 1=参数错误"
        .to_string()
}

fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut old = None;
    let mut new = None;
    let mut path = "/api/overview".to_string();
    let mut auth = None;
    let mut timeout_ms = 1500u64;
    let mut json_out = None;
    let mut it = argv.iter();
    while let Some(flag) = it.next() {
        let mut take = |name: &str| it.next().cloned().ok_or_else(|| format!("{name} 缺少取值"));
        match flag.as_str() {
            "--old" => old = Some(take("--old")?),
            "--new" => new = Some(take("--new")?),
            "--path" => path = take("--path")?,
            "--auth" => auth = Some(take("--auth")?),
            "--timeout-ms" => {
                let raw = take("--timeout-ms")?;
                timeout_ms = raw
                    .parse()
                    .map_err(|_| format!("--timeout-ms 要正整数，拿到 {raw:?}"))?;
                if timeout_ms == 0 || timeout_ms > 60_000 {
                    return Err("--timeout-ms 取值区间 1..=60000".to_string());
                }
            }
            "--json-out" => json_out = Some(PathBuf::from(take("--json-out")?)),
            "-h" | "--help" => return Err(usage()),
            other => return Err(format!("未知参数 {other}\n{}", usage())),
        }
    }
    Ok(Args {
        old: old.ok_or("缺 --old")?,
        new: new.ok_or("缺 --new")?,
        path,
        auth,
        timeout_ms,
        json_out,
    })
}

fn describe(outcome: &ProbeOutcome) -> serde_json::Value {
    serde_json::json!({
        "healthy": outcome.is_healthy(),
        "status": outcome.status(),
        "detail": outcome.detail(),
    })
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let args = match parse_args(&argv) {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("{msg}");
            return ExitCode::from(1);
        }
    };
    let timeout = Duration::from_millis(args.timeout_ms);
    let old = http_probe(&args.old, &args.path, args.auth.as_deref(), timeout);
    let new = http_probe(&args.new, &args.path, args.auth.as_deref(), timeout);
    let verdict = decide(old.is_healthy(), new.is_healthy());

    println!("OLD {} → {}", args.old, old.detail());
    println!("NEW {} → {}", args.new, new.detail());
    println!("ACTION {} — {}", verdict.action.as_str(), verdict.reason);

    let record = serde_json::json!({
        "ts_unix": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        "probe_path": args.path,
        "probe_timeout_ms": args.timeout_ms,
        "old": describe(&old),
        "new": describe(&new),
        "action": verdict.action.as_str(),
        "reason": verdict.reason,
        "needs_human": verdict.action.needs_human(),
    });

    if let Some(path) = args.json_out.as_deref() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // `.tmp` + rename：读的人只会看到完整记录，不会看到半截 JSON。
        let tmp = path.with_extension("json.tmp");
        let write = || -> std::io::Result<()> {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(
                serde_json::to_string_pretty(&record)
                    .unwrap_or_default()
                    .as_bytes(),
            )?;
            f.write_all(b"\n")?;
            f.sync_all()?;
            std::fs::rename(&tmp, path)
        };
        if let Err(e) = write() {
            eprintln!("写记录到 {} 失败: {e}", path.display());
            return ExitCode::from(1);
        }
        println!("RECORD {}", path.display());
    }

    match verdict.action {
        Action::Promote | Action::Advance => ExitCode::from(0),
        Action::Rollback => ExitCode::from(3),
        Action::Abort => ExitCode::from(4),
    }
}
