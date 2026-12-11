//! `rp-canary`：给一批 key 算灰度归属，并打印每批的覆盖率。**不切流量。**
//!
//! 用法：
//! ```text
//! rp-canary --plan 5,25,100 --keys-file keys.txt
//! rp-canary --staircase 5 --steps 4 --keys u-1,u-2,u-3
//! rp-canary --plan 5,25,100 --check-monotone --n 1000
//! ```
//!
//! 为什么要有 CLI：判定逻辑在 `rollout::canary` 里是纯函数，但"这批到底放了
//! 多少人"必须能被 shell 编排、被 CI、被人复核。把数算在同一个函数上，
//! 统计口径和实际路由就不会分叉。
//!
//! 退出码：
//!   0 = 正常（`--check-monotone` 时表示单调性成立）
//!   3 = `--check-monotone` 发现来回跳
//!   1 = 参数/输入错误

use std::process::ExitCode;

use rollout::canary::{side_for, Plan, Side};

fn usage() -> String {
    "用法: rp-canary [--plan 5,25,100 | --staircase PEAK --steps N]\n\
     \x20               [--keys k1,k2,...] [--keys-file FILE]\n\
     \x20               [--at PERCENT] [--show-per-key]\n\
     \x20               [--check-monotone --n 1000]\n\
     \n\
     退出码: 0=正常 3=单调性被破坏 1=参数错误"
        .to_string()
}

fn parse_plan(raw: &str) -> Result<Plan, String> {
    let mut out = Vec::new();
    for part in raw.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        out.push(
            part.parse::<u32>()
                .map_err(|_| format!("--plan 里 {part:?} 不是整数"))?,
        );
    }
    Plan::explicit(&out).map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut plan_raw: Option<String> = None;
    let mut staircase: Option<(u32, usize)> = None;
    let mut keys: Vec<String> = Vec::new();
    let mut keys_file: Option<String> = None;
    let mut monotone = false;
    let mut n: usize = 1000;
    let mut show_per_key = false;
    let mut at: Option<u32> = None;

    let mut it = argv.iter();
    while let Some(flag) = it.next() {
        let mut take = |name: &str| it.next().cloned().ok_or_else(|| format!("{name} 缺少取值"));
        let got: Result<(), String> = (|| {
            match flag.as_str() {
                "--plan" => plan_raw = Some(take("--plan")?),
                "--staircase" => {
                    let peak: u32 = take("--staircase")?
                        .parse()
                        .map_err(|_| "--staircase 要整数".to_string())?;
                    // 缺省 4 批；紧跟着的 --steps 会覆盖它。
                    staircase = Some((peak, 4));
                }
                "--steps" => {
                    let s: usize = take("--steps")?
                        .parse()
                        .map_err(|_| "--steps 要整数".to_string())?;
                    match staircase.as_mut() {
                        Some((_, slot)) => *slot = s,
                        None => return Err("--steps 必须跟在 --staircase 后面".to_string()),
                    }
                }
                "--keys" => {
                    for k in take("--keys")?.split(',') {
                        if !k.is_empty() {
                            keys.push(k.to_string());
                        }
                    }
                }
                "--keys-file" => keys_file = Some(take("--keys-file")?),
                "--check-monotone" => monotone = true,
                "--n" => n = take("--n")?.parse().map_err(|_| "--n 要整数".to_string())?,
                "--show-per-key" => show_per_key = true,
                "--at" => {
                    let raw = take("--at")?;
                    let v: u32 = raw
                        .parse()
                        .map_err(|_| "--at 要 0..=100 的整数".to_string())?;
                    if v > 100 {
                        return Err("--at 取值区间 0..=100".to_string());
                    }
                    at = Some(v);
                }
                "-h" | "--help" => return Err(usage()),
                other => return Err(format!("未知参数 {other}\n{}", usage())),
            }
            Ok(())
        })();
        if let Err(msg) = got {
            eprintln!("{msg}");
            return ExitCode::from(1);
        }
    }

    let plan = match (plan_raw, staircase) {
        // `--check-monotone` 不需要计划：它自己扫 1..=100 全档。
        (None, None) if monotone => match Plan::explicit(&[100]) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("内部错误: {e}");
                return ExitCode::from(1);
            }
        },
        (Some(raw), None) => match parse_plan(&raw) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("--plan 不合法: {e}");
                return ExitCode::from(1);
            }
        },
        (None, Some((peak, steps))) => match Plan::staircase(peak, steps) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("--staircase 不合法: {e}");
                return ExitCode::from(1);
            }
        },
        (None, None) => {
            eprintln!("{}", usage());
            return ExitCode::from(1);
        }
        (Some(_), Some(_)) => {
            eprintln!("--plan 与 --staircase 只能给一个");
            return ExitCode::from(1);
        }
    };

    if let Some(path) = keys_file.as_deref() {
        match std::fs::read_to_string(path) {
            Ok(body) => {
                for line in body.lines() {
                    let line = line.trim();
                    if !line.is_empty() {
                        keys.push(line.to_string());
                    }
                }
            }
            Err(e) => {
                eprintln!("读 {path} 失败: {e}");
                return ExitCode::from(1);
            }
        }
    }

    if monotone {
        // 单调性：同一 key 随百分比增长只能 Old → New 一次。
        let mut flips = 0usize;
        for i in 0..n {
            let key = format!("canary-key-{i}");
            let mut prev = Side::Old;
            for p in 1..=100u32 {
                let cur = side_for(&key, p);
                if prev == Side::New && cur == Side::Old {
                    flips += 1;
                }
                prev = cur;
            }
        }
        println!("MONOTONE keys={n} flips={flips}");
        if flips == 0 {
            println!("PASS 无来回跳");
            return ExitCode::from(0);
        }
        println!("FAIL {flips} 次 Old→New→Old");
        return ExitCode::from(3);
    }

    if keys.is_empty() {
        eprintln!("没有 key：给 --keys 或 --keys-file（或用 --check-monotone）");
        return ExitCode::from(1);
    }

    let refs: Vec<&str> = keys.iter().map(String::as_str).collect();
    println!("计划批次: {:?}", plan.batches());
    println!("key 总数: {}", refs.len());
    for (i, pct) in plan.batches().iter().enumerate() {
        let count = plan.count_new(&refs, i).unwrap_or(0);
        let permille = (count * 1000) / refs.len().max(1);
        println!(
            "batch[{i}] {pct:>3}% → new={count} ({}.{}%)",
            permille / 10,
            permille % 10
        );
    }

    if show_per_key {
        // 默认按末批（100%）打印；给 --at 就按指定百分比打印。
        // 没有 --at 时"粘性"这类性质根本测不出来——100% 下所有 key 都是 new。
        let pct = at.unwrap_or_else(|| *plan.batches().last().unwrap_or(&0));
        println!("\nkey,bucket,side_at_{pct}");
        for key in &keys {
            println!(
                "{key},{},{}",
                rollout::canary::bucket(key),
                side_for(key, pct).as_str()
            );
        }
    }
    ExitCode::from(0)
}
