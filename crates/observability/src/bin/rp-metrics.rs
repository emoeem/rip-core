//! `rp-metrics`：把已量到的性能数字渲染成 Prometheus textfile（E10 R6）。
//!
//! ```text
//! rp-metrics                                   # 用仓库内缺省路径，输出到 stdout
//! rp-metrics --out /var/lib/node_exporter/textfile/rip.prom
//! rp-metrics --check                           # 有回归 → exit 3（给 cron/CI 用）
//! rp-metrics --ledger P --percentiles P --soak P
//! ```
//!
//! 退出码：0 = 正常导出；2 = 参数/IO 错；3 = 越过不回归门（仅在 `--check` 时）。

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use observability::ledger::LedgerSnapshot;
use observability::markdown::{Percentiles, SoakSnapshot};
use observability::{
    compose, render_textfile, ASSEMBLE_REGRESSION_LIMIT_MS, DISPATCH_REGRESSION_LIMIT_MS,
};

const USAGE: &str = "\
usage: rp-metrics [--ledger PATH] [--percentiles PATH] [--soak PATH]
                  [--out PATH] [--assemble-limit MS] [--dispatch-limit MS] [--check]

--ledger         perf 账本 jsonl（缺省 docs/phase10/perf-baseline/log.jsonl）
--percentiles    百分位文档（缺省 docs/phase10/PERF-PERCENTILES.md）
--soak           soak 证据文档（缺省 docs/phase10/SOAK-EVIDENCE.md）
--out            写到文件；缺省 stdout
--assemble-limit 装配中位不回归门（缺省 2.879 ms，见 METRICS-AND-ALERTS §2）
--dispatch-limit 派发中位不回归门（缺省 0.569 ms）
--check          命中回归时 exit 3（缺省只把 rip_perf_regression 置 1）

三个来源都缺省从仓库根解析；文件不存在不是错误（少几条样本）。
exit: ok=0, 参数/IO=2, 回归(--check)=3
";

struct Args {
    ledger: Option<String>,
    percentiles: Option<String>,
    soak: Option<String>,
    out: Option<String>,
    assemble_limit: f64,
    dispatch_limit: f64,
    check: bool,
}

fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut args = Args {
        ledger: None,
        percentiles: None,
        soak: None,
        out: None,
        assemble_limit: ASSEMBLE_REGRESSION_LIMIT_MS,
        dispatch_limit: DISPATCH_REGRESSION_LIMIT_MS,
        check: false,
    };
    let mut idx = 0;
    while idx < argv.len() {
        let take = |idx: &mut usize| -> Result<String, String> {
            *idx += 1;
            argv.get(*idx)
                .cloned()
                .ok_or_else(|| format!("{} 缺少取值", argv[*idx - 1]))
        };
        match argv[idx].as_str() {
            "--ledger" => args.ledger = Some(take(&mut idx)?),
            "--percentiles" => args.percentiles = Some(take(&mut idx)?),
            "--soak" => args.soak = Some(take(&mut idx)?),
            "--out" => args.out = Some(take(&mut idx)?),
            "--assemble-limit" => {
                let raw = take(&mut idx)?;
                args.assemble_limit = raw
                    .parse()
                    .map_err(|_| format!("--assemble-limit 不是数字: {raw}"))?;
            }
            "--dispatch-limit" => {
                let raw = take(&mut idx)?;
                args.dispatch_limit = raw
                    .parse()
                    .map_err(|_| format!("--dispatch-limit 不是数字: {raw}"))?;
            }
            "--check" => args.check = true,
            other => return Err(format!("未知参数: {other}")),
        }
        idx += 1;
    }
    Ok(args)
}

fn repo_root() -> PathBuf {
    let mut cur = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    loop {
        if cur.join("Cargo.toml").exists() && cur.join("docs/phase10").exists() {
            return cur;
        }
        if !cur.pop() {
            return std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        }
    }
}

fn resolve(root: &Path, explicit: Option<&str>, fallback: &str) -> PathBuf {
    match explicit {
        Some(raw) => {
            let candidate = Path::new(raw);
            if candidate.is_absolute() {
                candidate.to_path_buf()
            } else {
                root.join(candidate)
            }
        }
        None => root.join(fallback),
    }
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.first().map(|a| a.as_str()) == Some("-h")
        || argv.first().map(|a| a.as_str()) == Some("--help")
    {
        print!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let args = match parse_args(&argv) {
        Ok(args) => args,
        Err(err) => {
            eprintln!("{err}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };

    let root = repo_root();
    let ledger_path = resolve(
        &root,
        args.ledger.as_deref(),
        "docs/phase10/perf-baseline/log.jsonl",
    );
    let percentiles_path = resolve(
        &root,
        args.percentiles.as_deref(),
        "docs/phase10/PERF-PERCENTILES.md",
    );
    let soak_path = resolve(&root, args.soak.as_deref(), "docs/phase10/SOAK-EVIDENCE.md");

    let ledger = match LedgerSnapshot::load(&ledger_path) {
        Ok(v) => v,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::from(2);
        }
    };
    let percentiles = match Percentiles::load(&percentiles_path) {
        Ok(v) => v,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::from(2);
        }
    };
    let soak = match SoakSnapshot::load(&soak_path) {
        Ok(v) => v,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::from(2);
        }
    };

    if ledger.is_none() && percentiles.is_none() && soak.is_none() {
        eprintln!(
            "三个来源都不存在：{} / {} / {}",
            ledger_path.display(),
            percentiles_path.display(),
            soak_path.display()
        );
        return ExitCode::from(2);
    }

    let export = compose(
        ledger.as_ref(),
        percentiles.as_ref(),
        soak.as_ref(),
        args.assemble_limit,
        args.dispatch_limit,
    );
    let text = render_textfile(&export.samples);

    match args.out.as_deref() {
        Some(path) => {
            let target = Path::new(path);
            if let Some(parent) = target.parent() {
                if !parent.as_os_str().is_empty() {
                    if let Err(err) = std::fs::create_dir_all(parent) {
                        eprintln!("create {}: {err}", parent.display());
                        return ExitCode::from(2);
                    }
                }
            }
            // 先写临时文件再 rename：textfile collector 可能随时读，读到半截文件
            // 会被判成格式错误并丢掉**整份**样本。
            let tmp = target.with_extension("prom.tmp");
            if let Err(err) = std::fs::write(&tmp, &text) {
                eprintln!("write {}: {err}", tmp.display());
                return ExitCode::from(2);
            }
            if let Err(err) = std::fs::rename(&tmp, target) {
                eprintln!("rename {}: {err}", target.display());
                return ExitCode::from(2);
            }
            eprintln!(
                "wrote {} ({} samples)",
                target.display(),
                export.samples.len()
            );
        }
        None => print!("{text}"),
    }

    if !export.regressions.is_empty() {
        for line in &export.regressions {
            eprintln!("REGRESSION: {line}");
        }
        if args.check {
            return ExitCode::from(3);
        }
    }
    ExitCode::SUCCESS
}
