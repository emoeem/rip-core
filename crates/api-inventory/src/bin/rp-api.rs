//! `rp-api`：公共 API 面工具（E8.1 inventory / E8.2 baseline），Rust 版。
//!
//! ```text
//! rp-api inventory                                  # 人读表格
//! rp-api inventory --json docs/api/api-inventory.json --markdown docs/api/API-INVENTORY.md
//! rp-api snapshot                                   # 只报声明行数
//! rp-api snapshot --write docs/api/public-api-baseline.txt
//! rp-api snapshot --check docs/api/public-api-baseline.txt   # 漂移 exit 1，基线缺失 exit 2
//! rp-api snapshot --all                             # 基线覆盖全仓 crate
//! rp-api platform                                   # 打印平台矩阵表
//! rp-api platform --markdown docs/api/PLATFORM-MATRIX.md
//! rp-api platform --write docs/api/platform-matrix.json      # 重写基线（需评审）
//! rp-api platform --check docs/api/platform-matrix.json      # 漂移 exit 1
//! rp-api api-breaks --baseline docs/api/public-api-baseline.txt          # 语义级破坏 exit 1
//! rp-api api-breaks --baseline B.txt --current C.txt --json              # 机器可读
//! ```
//!
//! 退出码：0 = 一致/写入成功；1 = 公共面漂移或语义级破坏；2 = 基线缺失或参数错误。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use api_inventory::platform;
use api_inventory::snapshot::{declaration_lines, DEFAULT_CRATES};
use api_inventory::{api_break, BreakScope};
use api_inventory::{build, check, collect, render_json, render_markdown, render_table};

const USAGE: &str = "\
usage: rp-api inventory [--json PATH] [--markdown PATH] [--root DIR]
       rp-api inventory [--json PATH] [--markdown PATH] [--require-license]
       rp-api snapshot  [--write PATH | --check PATH] [--all] [--root DIR]
       rp-api platform  [--write PATH | --check PATH] [--markdown PATH] [--root DIR]
       rp-api api-breaks --baseline PATH [--current PATH] [--json] [--all-crates] [--root DIR]

inventory  逐 crate 公共面清单（public items / features / 依赖 / MSRV / stability）
stability   A3 稳定性分级：声明 beta/stable 必须有签名基线覆盖（--check 判红）
snapshot   公共 API 签名基线：把每个 pub 声明折成一行后比对
           --write 写基线；--check 比对（漂移 exit 1）；--all 覆盖全仓 crate
stability   A3 稳定性分级：--markdown 出人读表、--check 判红（exit 1）
platform   A3 平台矩阵：扫 crates/*/{src,tests} 的 cfg 平台条件，--write 写基线、--check 比对
           --markdown 出人读表、--json 出机器可读（含行号）
api-breaks A3 语义级 API 破坏：比对两份基线，分六类判红（删除/改签名/加变体/
           加字段/加 trait 方法/可见性收窄）。--current 缺省 = 现场重新 snapshot。
           只对声明 beta/stable 的 crate 报；--all-crates 看全集。exit 1 = 有破坏
--require-license inventory 时缺 license 的 crate 即红（A3 门禁）
--root DIR 仓库根（缺省为当前目录向上找带 [workspace] 的 Cargo.toml）

exit: ok=0, 漂移=1, 基线缺失/参数错误=2
";

/// 相对路径按仓库根解析，绝对路径原样返回。
fn resolve(root: &Path, path: &str) -> PathBuf {
    let candidate = Path::new(path);
    if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        root.join(candidate)
    }
}

fn repo_root(explicit: Option<&str>) -> PathBuf {
    if let Some(dir) = explicit {
        return PathBuf::from(dir);
    }
    let mut cur = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    loop {
        let manifest = cur.join("Cargo.toml");
        if let Ok(text) = std::fs::read_to_string(&manifest) {
            if text.contains("[workspace]") {
                return cur;
            }
        }
        if !cur.pop() {
            return std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "--help" || args[0] == "-h" {
        print!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    // `api-breaks` 有自己的旗标语义（这里的 `--json` 是布尔开关，不是输出路径），
    // 所以单独解析，不进下面那张共享的「PATH 型旗标」表。
    if args[0] == "api-breaks" {
        return run_api_breaks(&args[1..]);
    }
    let mut root_arg: Option<String> = None;
    let mut json_out: Option<String> = None;
    let mut md_out: Option<String> = None;
    let mut write: Option<String> = None;
    let mut check_path: Option<String> = None;
    let mut all = false;
    let mut require_license = false;
    let mut idx = 1;
    while idx < args.len() {
        match args[idx].as_str() {
            "--root" => {
                idx += 1;
                root_arg = args.get(idx).cloned();
            }
            "--json" => {
                idx += 1;
                json_out = args.get(idx).cloned();
            }
            "--markdown" => {
                idx += 1;
                md_out = args.get(idx).cloned();
            }
            "--write" => {
                idx += 1;
                write = args.get(idx).cloned();
            }
            "--check" => {
                idx += 1;
                check_path = args.get(idx).cloned();
            }
            "--all" => all = true,
            "--require-license" => require_license = true,
            other => {
                eprintln!("error: unknown argument {other:?}");
                eprint!("{USAGE}");
                return ExitCode::from(2);
            }
        }
        idx += 1;
    }
    let root = repo_root(root_arg.as_deref());

    // `platform` 只扫 `cfg` 行，不需要 inventory（40 crate 全量解析要 ~20s）。
    // 之前无条件 `collect` 会让 `rp-api platform` 在 CI 里白等半分钟。
    if args[0] == "platform" {
        return run_platform(
            &root,
            md_out.as_deref(),
            json_out.as_deref(),
            write.as_deref(),
            check_path.as_deref(),
        );
    }
    let inv = collect(&root);

    match args[0].as_str() {
        "stability" => {
            // A3：分级是承诺，不是备注。`beta`/`stable` 必须背面有签名基线绊线。
            let text = api_inventory::stability::render_markdown(&inv);
            if let Some(ref path) = md_out {
                let target = resolve(&root, path);
                if let Some(parent) = target.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if std::fs::write(&target, &text).is_err() {
                    eprintln!("error: cannot write {path}");
                    return ExitCode::from(2);
                }
                println!("wrote {path}");
            } else if check_path.is_none() {
                print!("{text}");
            }
            if let Some(ref path) = check_path {
                // `--check PATH` 同时管两件事：①分级声明自洽；②已提交的
                // 文档与本次生成逐字节一致（同源守卫）。后者让「手改
                // Markdown 不重跑生成器」在本地就能红，不必等 CI 的 diff。
                let target = resolve(&root, path);
                if target.is_file() {
                    match std::fs::read(&target) {
                        Ok(bytes) => {
                            let on_disk = String::from_utf8_lossy(&bytes).into_owned();
                            if on_disk != text {
                                eprintln!(
                                    "error: {path} 与生成器输出不一致（文档在撒谎，重跑 --markdown 覆盖）"
                                );
                                return ExitCode::from(1);
                            }
                        }
                        Err(e) => {
                            eprintln!("error: cannot read {path}: {e}");
                            return ExitCode::from(2);
                        }
                    }
                }
                let findings = api_inventory::stability::audit(&inv);
                if findings.is_empty() {
                    println!(
                        "stability OK（{} 个 crate 声明自洽）",
                        inv.crates
                            .iter()
                            .filter(|c| c.stability != "experimental")
                            .count()
                    );
                    return ExitCode::SUCCESS;
                }
                for f in &findings {
                    eprintln!("{} {}: {}", f.code, f.crate_name, f.message);
                }
                eprintln!(
                    "error: {} 条分级问题（beta/stable 必须有签名基线覆盖；stable 须 major>=1）",
                    findings.len()
                );
                return ExitCode::from(1);
            }
            ExitCode::SUCCESS
        }
        "inventory" => {
            if let Some(ref path) = json_out {
                let target = resolve(&root, path);
                if let Some(parent) = target.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if std::fs::write(&target, render_json(&inv)).is_err() {
                    eprintln!("error: cannot write {path}");
                    return ExitCode::from(2);
                }
                println!("wrote {path}");
            }
            if let Some(ref path) = md_out {
                let target = resolve(&root, path);
                if let Some(parent) = target.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if std::fs::write(&target, render_markdown(&inv)).is_err() {
                    eprintln!("error: cannot write {path}");
                    return ExitCode::from(2);
                }
                println!("wrote {path}");
            }
            if json_out.is_none() && md_out.is_none() {
                print!("{}", render_table(&inv));
            }
            if require_license {
                // A3：许可证是**门禁**，不是清单里一列装饰。缺 license 的 crate 会让
                // 「这是内部专有」这句话无法被机器核对，所以直接红。
                let missing: Vec<&str> = inv
                    .crates
                    .iter()
                    .filter(|c| c.license.as_deref().map(str::trim).unwrap_or("").is_empty())
                    .map(|c| c.name.as_str())
                    .collect();
                if !missing.is_empty() {
                    eprintln!(
                        "error: {} 个 crate 没有 license 声明（{}）",
                        missing.len(),
                        missing.join(", ")
                    );
                    return ExitCode::from(1);
                }
                println!("license 声明齐备（{} 个 crate）", inv.crates.len());
            }
            ExitCode::SUCCESS
        }
        "snapshot" => {
            let wanted: Vec<&str> = if all {
                inv.crates.iter().map(|c| c.name.as_str()).collect()
            } else {
                DEFAULT_CRATES.to_vec()
            };
            if !all {
                let missing: Vec<&str> = DEFAULT_CRATES
                    .iter()
                    .copied()
                    .filter(|name| !inv.crates.iter().any(|c| c.name == *name))
                    .collect();
                if !missing.is_empty() {
                    eprintln!("error: requested packages not found: {missing:?}");
                    return ExitCode::from(2);
                }
            }
            let text = build(&root, &inv, &wanted);
            if let Some(path) = write {
                let target = resolve(&root, &path);
                if let Some(parent) = target.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if std::fs::write(&target, &text).is_err() {
                    eprintln!("error: cannot write {path}");
                    return ExitCode::from(2);
                }
                println!(
                    "wrote {path} ({} declaration lines, {} crates)",
                    declaration_lines(&text),
                    wanted.len()
                );
                return ExitCode::SUCCESS;
            }
            if let Some(path) = check_path {
                // 相对路径按 --root 解析（脚本原版是按 CWD），这样从任意目录调用都一致。
                let resolved = resolve(&root, &path);
                return match check(&root, &inv, &wanted, &resolved) {
                    api_inventory::CheckOutcome::Clean => {
                        println!("public API baseline OK ({} crates)", wanted.len());
                        ExitCode::SUCCESS
                    }
                    api_inventory::CheckOutcome::Drift(report) => {
                        print!("{report}");
                        ExitCode::from(1)
                    }
                    api_inventory::CheckOutcome::Missing(msg) => {
                        eprintln!("{msg}");
                        ExitCode::from(2)
                    }
                };
            }
            println!(
                "{} declaration lines across {} crates",
                declaration_lines(&text),
                wanted.len()
            );
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("error: unknown subcommand {other:?}");
            eprint!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// `platform` 子命令：A3 平台矩阵。单独成函数是因为它**不需要 inventory**
/// （全量 inventory 要遍历 40 个 crate、约 20 秒；平台矩阵只扫 `cfg` 行）。
fn run_api_breaks(args: &[String]) -> ExitCode {
    let mut baseline: Option<String> = None;
    let mut current: Option<String> = None;
    let mut root_arg: Option<String> = None;
    let mut json = false;
    let mut all_crates = false;
    let mut idx = 0;
    while idx < args.len() {
        match args[idx].as_str() {
            "--baseline" => {
                idx += 1;
                match args.get(idx) {
                    Some(v) => baseline = Some(v.clone()),
                    None => {
                        eprintln!("error: --baseline requires a path");
                        return ExitCode::from(2);
                    }
                }
            }
            "--current" => {
                idx += 1;
                match args.get(idx) {
                    Some(v) => current = Some(v.clone()),
                    None => {
                        eprintln!("error: --current requires a path");
                        return ExitCode::from(2);
                    }
                }
            }
            "--root" => {
                idx += 1;
                root_arg = args.get(idx).cloned();
            }
            "--json" => json = true,
            "--all-crates" => all_crates = true,
            other => {
                eprintln!("error: unknown argument {other:?}");
                eprint!("{USAGE}");
                return ExitCode::from(2);
            }
        }
        idx += 1;
    }
    let Some(baseline_path) = baseline else {
        eprintln!("error: api-breaks requires --baseline PATH");
        eprint!("{USAGE}");
        return ExitCode::from(2);
    };
    let root = repo_root(root_arg.as_deref());
    let baseline_text = match std::fs::read_to_string(resolve(&root, &baseline_path)) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("error: baseline {baseline_path} missing or unreadable: {e}");
            return ExitCode::from(2);
        }
    };
    // 现场分级的权威来源是 Cargo.toml，不是基线头：基线可能是分级功能上线
    // 前生成的（没有 stability= 键），只看头会把 beta 包当实验性放过。
    let inv = collect(&root);
    let stability: BTreeMap<String, String> = inv
        .crates
        .iter()
        .map(|c| (c.name.clone(), c.stability.clone()))
        .collect();
    // `--current` 缺省时复用 `snapshot` 的同一个 build()，不重造一遍扫描。
    let (current_text, source) = match current {
        Some(ref path) => match std::fs::read_to_string(resolve(&root, path)) {
            Ok(t) => (t, path.clone()),
            Err(e) => {
                eprintln!("error: current {path} missing or unreadable: {e}");
                return ExitCode::from(2);
            }
        },
        None => {
            let wanted: Vec<&str> = inv.crates.iter().map(|c| c.name.as_str()).collect();
            let covered: Vec<&str> = api_inventory::DEFAULT_CRATES
                .iter()
                .copied()
                .filter(|n| wanted.contains(n))
                .collect();
            (build(&root, &inv, &covered), "live snapshot".to_string())
        }
    };
    let scope = if all_crates {
        BreakScope::AllCrates
    } else {
        BreakScope::FrozenOnly
    };
    let findings =
        api_break::detect_breaks_scoped(&baseline_text, &current_text, scope, Some(&stability));
    if json {
        let breaks: Vec<serde_json::Value> = findings
            .iter()
            .map(|f| {
                serde_json::json!({
                    "code": f.kind.code(),
                    "kind": format!("{:?}", f.kind),
                    "crate": f.crate_name,
                    "item": f.item,
                    "detail": f.detail,
                })
            })
            .collect();
        let payload = serde_json::json!({ "breaks": breaks, "count": findings.len() });
        match serde_json::to_string_pretty(&payload) {
            Ok(text) => println!("{text}"),
            Err(e) => {
                eprintln!("error: cannot serialize breaks: {e}");
                return ExitCode::from(2);
            }
        }
    } else if findings.is_empty() {
        println!(
            "api-breaks OK（{} 个冻结 crate 无破坏，current = {source}）",
            inv.crates
                .iter()
                .filter(|c| matches!(c.stability.as_str(), "beta" | "stable"))
                .count()
        );
    } else {
        for f in &findings {
            println!("{} {} — {}", f.kind.code(), f.item, f.detail);
        }
    }
    if findings.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn run_platform(
    root: &Path,
    md_out: Option<&str>,
    json_out: Option<&str>,
    write: Option<&str>,
    check_path: Option<&str>,
) -> ExitCode {
    let report = platform::scan(root);
    if let Some(path) = json_out {
        let target = resolve(root, path);
        if let Some(parent) = target.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match serde_json::to_string_pretty(&report) {
            Ok(text) => {
                if std::fs::write(&target, text + "\n").is_err() {
                    eprintln!("error: cannot write {path}");
                    return ExitCode::from(2);
                }
                println!("wrote {path}");
            }
            Err(err) => {
                eprintln!("error: cannot serialize report: {err}");
                return ExitCode::from(2);
            }
        }
    }
    if let Some(path) = md_out {
        let target = resolve(root, path);
        if let Some(parent) = target.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::write(&target, platform::render_markdown(&report)).is_err() {
            eprintln!("error: cannot write {path}");
            return ExitCode::from(2);
        }
        println!("wrote {path}");
    }
    if let Some(path) = write {
        let target = resolve(root, path);
        if let Some(parent) = target.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let baseline = platform::Baseline::from_report(&report);
        let text = match serde_json::to_string_pretty(&baseline) {
            Ok(text) => text + "\n",
            Err(err) => {
                eprintln!("error: cannot serialize baseline: {err}");
                return ExitCode::from(2);
            }
        };
        if std::fs::write(&target, text).is_err() {
            eprintln!("error: cannot write {path}");
            return ExitCode::from(2);
        }
        println!(
            "wrote {path} ({} crates, {} platform hits)",
            report.matrix.len(),
            report.hits.len()
        );
        return ExitCode::SUCCESS;
    }
    if let Some(path) = check_path {
        let resolved = resolve(root, path);
        let baseline = match platform::Baseline::load(&resolved) {
            Ok(b) => b,
            Err(msg) => {
                eprintln!("{msg}");
                return ExitCode::from(2);
            }
        };
        let drift = platform::diff(report, &baseline);
        if drift.is_clean() {
            println!(
                "platform matrix OK ({} crates, {} hits)",
                drift.report.matrix.len(),
                drift.report.hits.len()
            );
            return ExitCode::SUCCESS;
        }
        for (krate, axis) in &drift.added {
            println!("PLATFORM-NEW   {krate}  {axis}");
        }
        for (krate, axis) in &drift.removed {
            println!("PLATFORM-STALE {krate}  {axis}");
        }
        println!(
            "platform matrix drift: {} new, {} stale ({} crates scanned)",
            drift.added.len(),
            drift.removed.len(),
            drift.report.scanned_crates
        );
        return ExitCode::from(1);
    }
    // 无参数：打一张人读表（stdout，便于 CI 日志里直接看）。
    // 已经用 `--json` / `--markdown` 落盘时不再往 stdout 喷一遍表格，
    // 免得脚本化调用要额外剥掉十几行 Markdown。
    if json_out.is_none() && md_out.is_none() {
        print!("{}", platform::render_markdown(&report));
    }
    ExitCode::SUCCESS
}
