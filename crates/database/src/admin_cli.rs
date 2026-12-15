//! rp-admin 的命令行面（模式枚举 + usage + 参数解析）。
//!
//! 从 `bin/rp-admin.rs` 拆出（E9.1 大文件治理）：bin 只保留「模式 → 动作」的分发
//! 与输出格式化，参数解析作为库模块可独立单测。行为与拆分前一致：
//! 无参 = usage 到 stderr + exit 2；`--help`/`-h` = usage 到 stdout + exit 0；
//! 未知模式/缺参数 = `Err(消息)`，由 bin 转成 exit 2。

use std::path::PathBuf;

pub fn valid_key_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Backup {
        db: PathBuf,
        out: PathBuf,
        extras: Vec<PathBuf>,
    },
    Restore {
        archive: PathBuf,
        db: PathBuf,
        extras_out: Option<PathBuf>,
    },
    VerifyArchive {
        archive: PathBuf,
    },
    /// 备份恢复演练（R4/D3）：源库复制到 `work` 后做备份→破坏→恢复→完整性对账。
    DrillBackup {
        db: PathBuf,
        work: Option<PathBuf>,
        out: Option<PathBuf>,
        keep: bool,
    },
    RetenArchive {
        db: PathBuf,
        archive_out: PathBuf,
        policies: Option<PathBuf>,
    },
    /// 迁移执行（D1 升级步骤）：跑 migrations 目录里的 NNN_*.sql。
    Migrate {
        db: PathBuf,
        dir: Option<PathBuf>,
        check: bool,
    },
    // MA-1（D6）caller/key 管理面五子命令。
    CallerAdd {
        db: PathBuf,
        name: String,
        level: String,
        caller_id: Option<String>,
    },
    CallerList {
        db: PathBuf,
        include_revoked: bool,
    },
    KeyGen {
        db: PathBuf,
        caller_id: String,
        label: Option<String>,
    },
    KeyList {
        db: PathBuf,
        caller_id: Option<String>,
        include_revoked: bool,
    },
    KeyRevoke {
        db: PathBuf,
        key_hash: String,
    },
    /// R5：签发新 key，并把该 caller 现有有效 key 置上 `expires_at`。
    KeyRotate {
        db: PathBuf,
        caller_id: String,
        label: Option<String>,
        /// 旧 key 宽限小时数（0 = 立即吊销；缺省 24）。
        grace_hours: u64,
    },
    KeyUsage {
        db: PathBuf,
        caller_id: Option<String>,
        grace_hours: u64,
    },
    // MA-2（D6）caller 预算面四子命令（027 caller_budget 表唯一写入口）。
    BudgetSet {
        db: PathBuf,
        caller_id: String,
        max_parallel_subtasks: usize,
        max_concurrent_runs: usize,
        rate_window_ms: u64,
        rate_max_steps: usize,
        budget_max_steps_per_run: usize,
    },
    BudgetShow {
        db: PathBuf,
        caller_id: String,
    },
    BudgetClear {
        db: PathBuf,
        caller_id: String,
    },
    CallerRevoke {
        db: PathBuf,
        caller_id: String,
    },
}

pub fn usage() -> &'static str {
    "usage: rp-admin backup         --db PATH --out ARCHIVE.tar [--extra FILE]...
        rp-admin restore        --archive ARCHIVE.tar --db PATH [--extras-out DIR]
        rp-admin verify-archive --archive ARCHIVE.tar
        rp-admin drill-backup   --db PATH [--work DIR] [--out JSON] [--keep]
        rp-admin migrate        --db PATH [--dir DIR] [--check]
        rp-admin reten-archive  --db PATH --archive-out ARCHIVE.db [--policies-json FILE]
        rp-admin caller-add     --db PATH --name NAME --level T0|T1|T2 [--caller-id ID]
        rp-admin caller-list    --db PATH [--include-revoked]
        rp-admin key-gen        --db PATH --caller-id ID [--label LABEL]
        rp-admin key-list       --db PATH [--caller-id ID] [--include-revoked]
rp-admin key-usage      --db PATH [--caller-id ID] [--grace-hours N]
        rp-admin key-revoke     --db PATH --key-hash HASH
        rp-admin key-rotate     --db PATH --caller-id ID [--label LABEL] [--grace-hours N]

backup         在线快照 + tar 归档（manifest 逐成员 sha256；源库只读零写入）
restore        解包校验（sha256/integrity_check/user_version）后原子替换目标库
verify-archive 只校验归档不替换
reten-archive  数据保留归档（默认内置策略 external_api_audit 保留 180 天）
caller-add     登记调用者身份（MA-1 D1；caller_id 缺省自动生成 caller- 前缀）
caller-list    列 caller（默认只列在用；--include-revoked 含已停用）
key-gen        生成 key：明文 rp1_<43 位 base64url> 仅在 JSON key 字段输出一次
               （库中仅存 sha256 hex，D2；先校验 caller 存在且未停用）
key-list       列 key（只列 key_hash/label/时刻，永不回明文；默认只列在用）
key-usage      按 caller 汇总 key 状态（active/grace/expired/revoked）与旧 key 最后使用时刻
key-revoke     吊销 key（幂等：重复 revoke 非致命；key-revoke 后下一请求 401）
budget-set     per-caller 预算面 upsert（MA-2 D2/D6；帽缺省 0 = 并行关/帽不限/
               沿用 LoopConfig；rate_window_ms 缺省 60000；先校验 caller 在用）
budget-show    读 caller_budget 行（JSON；无行 exit 2）
budget-clear   删 caller_budget 行（幂等：无行 already_present=false 亦 exit 0）
caller-revoke  停用 caller（幂等：重复 revoke 非致命；名下 key 与 budget 随停用失效）

exit: ok=0, 运行失败=2（error + usage 到 stderr）
help: rp-admin --help（stdout, exit 0）"
}

pub fn parse_args() -> Result<Mode, String> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    parse_from(argv)
}

/// 参数解析的可测入口：`parse_args()` 只是"从 env::args 取一份再交给这里"。
/// 拆出来是为了让 migrate 面（以及后续子命令）能在单测里断言 flag 形状，
/// 不必真的起一个进程。
pub fn parse_from(argv: Vec<String>) -> Result<Mode, String> {
    if argv.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", usage());
        std::process::exit(0);
    }
    if argv.is_empty() {
        eprintln!("{}", usage());
        std::process::exit(2);
    }
    let mode = argv[0].as_str();
    if !matches!(
        mode,
        "backup"
            | "restore"
            | "verify-archive"
            | "drill-backup"
            | "migrate"
            | "reten-archive"
            | "caller-add"
            | "caller-list"
            | "key-gen"
            | "key-list"
            | "key-usage"
            | "key-revoke"
            | "key-rotate"
            | "budget-set"
            | "budget-show"
            | "budget-clear"
            | "caller-revoke"
    ) {
        return Err(format!(
            "unknown mode {mode}: expected backup|restore|verify-archive|drill-backup|migrate|reten-archive|caller-add|caller-list|key-gen|key-list|key-usage|key-revoke|key-rotate|budget-set|budget-show|budget-clear|caller-revoke"
        ));
    }
    let mut db: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut archive: Option<PathBuf> = None;
    let mut extras: Vec<PathBuf> = Vec::new();
    let mut extras_out: Option<PathBuf> = None;
    let mut archive_out: Option<PathBuf> = None;
    let mut policies: Option<PathBuf> = None;
    // MA-1 caller/key 面参数。
    let mut name: Option<String> = None;
    let mut level: Option<String> = None;
    let mut caller_id: Option<String> = None;
    let mut label: Option<String> = None;
    let mut key_hash: Option<String> = None;
    let mut include_revoked = false;
    let mut grace_hours: Option<u64> = None;
    let mut work: Option<PathBuf> = None;
    let mut keep = false;
    // migrate 面（D1）：--dir 指定迁移目录，--check 只报待执行不落盘。
    let mut dir: Option<PathBuf> = None;
    let mut check = false;
    // MA-2 budget 面参数（缺省 0 = 并行关/帽不限/沿用 LoopConfig，D2）。
    let mut max_parallel_subtasks: Option<usize> = None;
    let mut max_concurrent_runs: Option<usize> = None;
    let mut rate_window_ms: Option<u64> = None;
    let mut rate_max_steps: Option<usize> = None;
    let mut budget_max_steps_per_run: Option<usize> = None;
    let need_value = |argv: &[String], i: &mut usize, flag: &str| -> Result<String, String> {
        *i += 1;
        argv.get(*i)
            .cloned()
            .ok_or_else(|| format!("{flag} requires a value"))
    };
    // argv[0] 是 mode，flag 从 1 开始（parse_args 已 skip 掉程序名）。
    let mut i = 1;
    while i < argv.len() {
        match argv[i].as_str() {
            "--db" => db = Some(PathBuf::from(need_value(&argv, &mut i, "--db")?)),
            "--out" => out = Some(PathBuf::from(need_value(&argv, &mut i, "--out")?)),
            "--archive" => archive = Some(PathBuf::from(need_value(&argv, &mut i, "--archive")?)),
            "--extra" => extras.push(PathBuf::from(need_value(&argv, &mut i, "--extra")?)),
            "--extras-out" => {
                extras_out = Some(PathBuf::from(need_value(&argv, &mut i, "--extras-out")?))
            }
            "--archive-out" => {
                archive_out = Some(PathBuf::from(need_value(&argv, &mut i, "--archive-out")?))
            }
            "--policies-json" => {
                policies = Some(PathBuf::from(need_value(&argv, &mut i, "--policies-json")?))
            }
            "--name" => name = Some(need_value(&argv, &mut i, "--name")?),
            "--level" => {
                let value = need_value(&argv, &mut i, "--level")?;
                if !matches!(value.as_str(), "T0" | "T1" | "T2") {
                    return Err(format!(
                        "--level must be T0|T1|T2（D8 词表，001:289 同源），got {value}"
                    ));
                }
                level = Some(value);
            }
            "--caller-id" => caller_id = Some(need_value(&argv, &mut i, "--caller-id")?),
            "--label" => label = Some(need_value(&argv, &mut i, "--label")?),
            "--key-hash" => key_hash = Some(need_value(&argv, &mut i, "--key-hash")?),
            "--include-revoked" => include_revoked = true,
            "--grace-hours" => {
                let value = need_value(&argv, &mut i, "--grace-hours")?;
                let hours: u64 = value
                    .parse()
                    .map_err(|_| format!("--grace-hours must be u64 >= 0, got {value}"))?;
                if hours > 24 * 30 {
                    return Err(format!(
                        "--grace-hours 上限 720（30 天），got {hours}（宽限期越长，泄漏的旧 key 活得越久）"
                    ));
                }
                grace_hours = Some(hours);
            }
            "--work" => work = Some(PathBuf::from(need_value(&argv, &mut i, "--work")?)),
            "--dir" => dir = Some(PathBuf::from(need_value(&argv, &mut i, "--dir")?)),
            "--check" => check = true,
            "--keep" => keep = true,
            "--max-parallel-subtasks" => {
                let value = need_value(&argv, &mut i, "--max-parallel-subtasks")?;
                max_parallel_subtasks = Some(value.parse().map_err(|_| {
                    format!("--max-parallel-subtasks must be usize >= 0, got {value}")
                })?);
            }
            "--max-concurrent-runs" => {
                let value = need_value(&argv, &mut i, "--max-concurrent-runs")?;
                max_concurrent_runs = Some(value.parse().map_err(|_| {
                    format!("--max-concurrent-runs must be usize >= 0, got {value}")
                })?);
            }
            "--rate-window-ms" => {
                let value = need_value(&argv, &mut i, "--rate-window-ms")?;
                rate_window_ms = Some(
                    value
                        .parse()
                        .map_err(|_| format!("--rate-window-ms must be u64 > 0, got {value}"))?,
                );
            }
            "--rate-max-steps" => {
                let value = need_value(&argv, &mut i, "--rate-max-steps")?;
                rate_max_steps =
                    Some(value.parse().map_err(|_| {
                        format!("--rate-max-steps must be usize >= 0, got {value}")
                    })?);
            }
            "--budget-max-steps-per-run" => {
                let value = need_value(&argv, &mut i, "--budget-max-steps-per-run")?;
                budget_max_steps_per_run = Some(value.parse().map_err(|_| {
                    format!("--budget-max-steps-per-run must be usize >= 0, got {value}")
                })?);
            }
            other => return Err(format!("unknown flag {other}")),
        }
        i += 1;
    }
    match mode {
        "backup" => {
            let db = db.ok_or("backup requires --db")?;
            let out = out.ok_or("backup requires --out")?;
            Ok(Mode::Backup { db, out, extras })
        }
        "restore" => {
            let archive = archive.ok_or("restore requires --archive")?;
            let db = db.ok_or("restore requires --db")?;
            Ok(Mode::Restore {
                archive,
                db,
                extras_out,
            })
        }
        "verify-archive" => {
            let archive = archive.ok_or("verify-archive requires --archive")?;
            Ok(Mode::VerifyArchive { archive })
        }
        "drill-backup" => {
            let db = db.ok_or("drill-backup requires --db")?;
            Ok(Mode::DrillBackup {
                db,
                work,
                out,
                keep,
            })
        }
        "migrate" => {
            let db = db.ok_or("migrate requires --db")?;
            Ok(Mode::Migrate { db, dir, check })
        }
        "caller-add" => {
            let db = db.ok_or("caller-add requires --db")?;
            let name = name.ok_or("caller-add requires --name")?;
            let level = level.ok_or("caller-add requires --level T0|T1|T2")?;
            if let Some(id) = &caller_id {
                if !id.starts_with("caller-") {
                    return Err(format!(
                        "--caller-id must start with 'caller-'（026 CHECK），got {id}"
                    ));
                }
            }
            Ok(Mode::CallerAdd {
                db,
                name,
                level,
                caller_id,
            })
        }
        "caller-list" => {
            let db = db.ok_or("caller-list requires --db")?;
            Ok(Mode::CallerList {
                db,
                include_revoked,
            })
        }
        "key-gen" => {
            let db = db.ok_or("key-gen requires --db")?;
            let caller_id = caller_id.ok_or("key-gen requires --caller-id")?;
            Ok(Mode::KeyGen {
                db,
                caller_id,
                label,
            })
        }
        "key-usage" => {
            let db = db.ok_or("key-usage requires --db")?;
            Ok(Mode::KeyUsage {
                db,
                caller_id,
                grace_hours: grace_hours.unwrap_or(24),
            })
        }
        "key-list" => {
            let db = db.ok_or("key-list requires --db")?;
            Ok(Mode::KeyList {
                db,
                caller_id,
                include_revoked,
            })
        }
        "key-revoke" => {
            let db = db.ok_or("key-revoke requires --db")?;
            let key_hash = key_hash.ok_or("key-revoke requires --key-hash（key-list 输出）")?;
            if !valid_key_hash(&key_hash) {
                return Err("key-hash 须为 64 位小写 hex（sha256，key-list 输出形状）".into());
            }
            Ok(Mode::KeyRevoke { db, key_hash })
        }
        "key-rotate" => {
            let db = db.ok_or("key-rotate requires --db")?;
            let caller_id = caller_id.ok_or("key-rotate requires --caller-id")?;
            if !caller_id.starts_with("caller-") {
                return Err(format!(
                    "--caller-id must start with 'caller-'（026 CHECK），got {caller_id}"
                ));
            }
            Ok(Mode::KeyRotate {
                db,
                caller_id,
                label,
                grace_hours: grace_hours.unwrap_or(24),
            })
        }
        "budget-set" => {
            let db = db.ok_or("budget-set requires --db")?;
            let caller_id = caller_id.ok_or("budget-set requires --caller-id")?;
            if !caller_id.starts_with("caller-") {
                return Err(format!(
                    "--caller-id must start with 'caller-'（026 CHECK），got {caller_id}"
                ));
            }
            let rate_window_ms = rate_window_ms.unwrap_or(60_000);
            if rate_window_ms == 0 {
                return Err("--rate-window-ms must be > 0（D2 口径，缺省 60000）".into());
            }
            Ok(Mode::BudgetSet {
                db,
                caller_id,
                max_parallel_subtasks: max_parallel_subtasks.unwrap_or(0),
                max_concurrent_runs: max_concurrent_runs.unwrap_or(0),
                rate_window_ms,
                rate_max_steps: rate_max_steps.unwrap_or(0),
                budget_max_steps_per_run: budget_max_steps_per_run.unwrap_or(0),
            })
        }
        "budget-show" => {
            let db = db.ok_or("budget-show requires --db")?;
            let caller_id = caller_id.ok_or("budget-show requires --caller-id")?;
            Ok(Mode::BudgetShow { db, caller_id })
        }
        "budget-clear" => {
            let db = db.ok_or("budget-clear requires --db")?;
            let caller_id = caller_id.ok_or("budget-clear requires --caller-id")?;
            Ok(Mode::BudgetClear { db, caller_id })
        }
        "caller-revoke" => {
            let db = db.ok_or("caller-revoke requires --db")?;
            let caller_id = caller_id.ok_or("caller-revoke requires --caller-id")?;
            Ok(Mode::CallerRevoke { db, caller_id })
        }
        _ => {
            let db = db.ok_or("reten-archive requires --db")?;
            let archive_out = archive_out.ok_or("reten-archive requires --archive-out")?;
            Ok(Mode::RetenArchive {
                db,
                archive_out,
                policies,
            })
        }
    }
}

#[cfg(test)]
mod migrate_cli_tests {
    use super::*;

    /// `parse_from` 收的是**去掉 argv[0] 之后**的参数（`parse_args` 已经 skip(1)）。
    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn migrate_flag_shape_is_parsed() {
        let argv = args(&[
            "migrate",
            "--db",
            "/tmp/x.db",
            "--dir",
            "migrations",
            "--check",
        ]);
        match parse_from(argv.clone()).expect("parse") {
            Mode::Migrate { db, dir, check } => {
                assert_eq!(db.to_string_lossy(), "/tmp/x.db");
                assert_eq!(dir.expect("dir").to_string_lossy(), "migrations");
                assert!(check, "--check 必须落到 check=true");
            }
            other => panic!("want Migrate, got {other:?}"),
        }
    }

    #[test]
    fn migrate_defaults_are_apply_mode_without_dir() {
        // 不给 --dir / --check 时必须仍是「执行」而不是「检查」——这一条防的是
        // 「默认变成 dry-run 导致 CI 里升级其实没跑」这类静默失效。
        let argv = args(&["migrate", "--db", "/tmp/x.db"]);
        match parse_from(argv.clone()).expect("parse") {
            Mode::Migrate { dir, check, .. } => {
                assert!(dir.is_none());
                assert!(!check);
            }
            other => panic!("want Migrate, got {other:?}"),
        }
    }

    #[test]
    fn migrate_requires_db() {
        let argv = args(&["migrate", "--check"]);
        assert!(parse_from(argv).is_err());
    }
}
