//! `rp-api`：公共 API 面工具（E8.1 inventory / E8.2 baseline），Rust 版。
//!
//! ```text
//! rp-api inventory                                  # 人读表格
//! rp-api inventory --json docs/api/api-inventory.json --markdown docs/api/API-INVENTORY.md
//! rp-api snapshot                                   # 只报声明行数
//! rp-api snapshot --write docs/api/public-api-baseline.txt
//! rp-api snapshot --check docs/api/public-api-baseline.txt   # 漂移 exit 1，基线缺失 exit 2
//! rp-api snapshot --all                             # 基线覆盖全仓 crate
//! ```
//!
//! 退出码：0 = 一致/写入成功；1 = 公共面漂移；2 = 基线缺失或参数错误。

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use api_inventory::snapshot::{declaration_lines, DEFAULT_CRATES};
use api_inventory::{build, check, collect, render_json, render_markdown, render_table};

const USAGE: &str = "\
usage: rp-api inventory [--json PATH] [--markdown PATH] [--root DIR]
       rp-api inventory [--json PATH] [--markdown PATH] [--require-license]
       rp-api snapshot  [--write PATH | --check PATH] [--all] [--root DIR]

inventory  逐 crate 公共面清单（public items / features / 依赖 / MSRV / stability）
snapshot   公共 API 签名基线：把每个 pub 声明折成一行后比对
           --write 写基线；--check 比对（漂移 exit 1）；--all 覆盖全仓 crate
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
    let inv = collect(&root);

    match args[0].as_str() {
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
