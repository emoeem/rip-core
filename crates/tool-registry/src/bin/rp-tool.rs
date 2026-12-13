//! rp-tool CLI：Tool Registry 校验/注册/查询最小命令面（ROADMAP P6-9，
//! SESSION-HANDOFF §八「添加新工具 = 一条可复制路径」的登记侧载体）+
//! P9-2 run/status/cancel 对外执行子命令（ROADMAP §10.3 P9-2 判据面）。
//!
//! 子命令：
//! - `validate --manifest <path>`：七条静态校验（复用 validate_static +
//!   jsonschema_lite + schemas/tool-manifest/v1.json 冻结契约），不触库；
//! - `register --manifest <path> --db <path>`：migrate + 七条 + rule 2
//!   版本可比 + tool/tool_version 落库（tool-registry 既有 Registry 门面）；
//! - `health --manifest <path> [--db <path>]`（P1-3）：跑一次 Manifest 的
//!   `health.probe` 并输出判定；带 --db 时把结果写回 `tool.health_state`；
//! - `reconcile --db <path> [--manifest-dirs <csv>] [--apply]`（P1-3）：
//!   tool 表与 manifest 目录对账。**默认 dry-run**（只读打开、只出报告、
//!   零写入）；`--apply` 才落库：DB 有行磁盘无文件 → `install_state=
//!   'ORPHANED'` + `lifecycle='DISABLED'`，manifest 回到磁盘 → 只清
//!   `install_state`（lifecycle 留给显式 register）；
//! - `list --db <path>`：catalog::discover（tool 表全量）；
//! - `get --db <path> <tool_id>`：catalog::query（tool 行 + 版本面）；
//! - `run --db <run_db> --tool <tool_id> --input <json>`（P9-2）：经
//!   rp-mcp 的 rip.run_tool 通道执行（本子命令是最小 MCP 客户端：spawn
//!   rp-mcp 子进程、一次性 stdio NDJSON JSON-RPC 交换、不另建第二套派发
//!   逻辑；执行面 = mcp-server dispatch.rs 同一实现，与 MCP 外部 AI 面同
//!   源）。运行库默认 rip-data/tool-runs.db（可写数据面，gitignore 运行
//!   时数据）；工具须先 `register --db <run_db>` 登记；
//! - `status --db <run_db> --run <run_id>`（P9-2）：经 rip.get_run_status
//!   查询运行状态与 Artifact/Evidence 引用；
//! - `cancel --db <run_db> --run <run_id>`（P9-2）：经 rip.cancel_run 发起
//!   协作式取消（D-TC-04，RUNNING / WAITING_FOR_RUNNER 受理）。
//!
//! run/status/cancel 的 rp-mcp 定位：RP_MCP_BIN 环境变量优先，缺省
//! target/debug/rp-mcp（先例 rip_new_tool.py 的 target/debug 二进制直调）；
//! 令牌为一次性自生成（经环境变量注入子进程，禁止匿名纪律由 MCP 握手
//! 鉴权承载，token 不落盘不回显）。
//!
//! Manifest 支持 YAML 与 JSON（serde_yaml_ng 解析，JSON 是 YAML 1.2 子集）。
//! 输出统一为单行 JSON（机器可读）；exit 0 成功、1 失败、2 用法错误。

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::{json, Value};
use tool_registry::{catalog, Options, Registry};

fn die_json(code: &str, message: &str) -> ! {
    eprintln!("{}", json!({"error": {"code": code, "message": message}}));
    std::process::exit(1);
}

/// BL-03 `rp-tool pin` 的单份清单结果。
///
/// 为什么回写用「按字段文本替换」而不是「解析—改值—整份重序列化」：
/// 清单是给人读的声明面，整份重排会把一次 repin 变成几百行 diff，评审时
/// 看不出「到底只改了哈希」。
fn pin_one(manifest_path: &PathBuf, write: bool) -> Value {
    let raw = match std::fs::read_to_string(manifest_path) {
        Ok(t) => t,
        Err(e) => {
            return json!({"file": manifest_path.display().to_string(), "status": "error",
                          "note": format!("read failed: {e}")})
        }
    };
    let doc: Value = match serde_yaml_ng::from_str(&raw) {
        Ok(v) => v,
        Err(e) => {
            return json!({"file": manifest_path.display().to_string(), "status": "error",
                          "note": format!("parse failed: {e}")})
        }
    };
    let runtime = doc.get("runtime").cloned().unwrap_or(Value::Null);
    let name = doc
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_else(|| manifest_path.to_str().unwrap_or(""))
        .to_string();
    if runtime.get("type").and_then(Value::as_str) != Some("native_rust") {
        return json!({"file": name, "status": "skip", "note": "runtime.type != native_rust"});
    }
    let Some(raw_binary) = runtime.get("binary").and_then(Value::as_str) else {
        return json!({"file": name, "status": "skip", "note": "no runtime.binary"});
    };
    let binary = match tool_registry::pin::resolve_binary_path(raw_binary) {
        Ok(p) => p,
        Err(e) => return json!({"file": name, "status": "error", "note": e}),
    };
    let pin_kind = match tool_registry::pin::pin_kind_of(&runtime) {
        Ok(k) => k,
        Err(e) => return json!({"file": name, "status": "error", "note": e}),
    };

    match pin_kind {
        tool_registry::pin::PinKind::Version => {
            let argv: Vec<String> = runtime
                .get("version_argv")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_else(|| vec!["--version".to_string()]);
            let out = std::process::Command::new(&binary).args(&argv).output();
            let text = match out {
                Ok(o) => format!(
                    "{}{}",
                    String::from_utf8_lossy(&o.stdout),
                    String::from_utf8_lossy(&o.stderr)
                ),
                Err(e) => {
                    return json!({"file": name, "status": "missing",
                                  "note": format!("probe {binary} failed: {e}")})
                }
            };
            // ProjectDiscovery 系工具打的是 `v1.9.0`，ptrace 系打 `9.1`；
            // 统一剥掉前导 v 再判「是不是版本号」，否则 `v1.9.0` 会被当成普通单词跳过。
            let actual = text.split_whitespace().find_map(|tok| {
                let t = tok
                    .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '-')
                    .trim_start_matches(['v', 'V']);
                let mut chars = t.chars();
                match chars.next() {
                    Some(c) if c.is_ascii_digit() && t.contains('.') => Some(t.to_string()),
                    _ => None,
                }
            });
            let before = runtime
                .get("binary_version")
                .and_then(Value::as_str)
                .map(str::to_string);
            let Some(actual) = actual else {
                return json!({"file": name, "status": "unprobeable", "pin_kind": "version",
                              "note": format!("no version token in probe output: {}",
                                              text.lines().next().unwrap_or("").trim())});
            };
            let changed = before.as_deref() != Some(actual.as_str());
            let mut wrote = false;
            if write && changed {
                wrote = rewrite_field(manifest_path, &raw, "binary_version", &actual);
            }
            json!({"file": name, "status": if changed { "drift" } else { "ok" },
                   "pin_kind": "version", "binary": binary, "before": before,
                   "after": actual, "written": wrote})
        }
        tool_registry::pin::PinKind::Sha256 => {
            let actual = match tool_registry::pin::sha256_of_file(&binary) {
                Ok(h) => h,
                Err(e) => return json!({"file": name, "status": "missing", "note": e}),
            };
            let before = runtime
                .get("binary_sha256")
                .and_then(Value::as_str)
                .map(str::to_string);
            let changed = before.as_deref() != Some(actual.as_str());
            let mut wrote = false;
            if write && changed {
                wrote = if before.is_some() {
                    rewrite_field(manifest_path, &raw, "binary_sha256", &actual)
                } else {
                    false
                };
            }
            json!({"file": name, "status": if changed { "drift" } else { "ok" },
                   "pin_kind": "sha256", "binary": binary, "before": before,
                   "after": actual, "written": wrote})
        }
    }
}

/// 把清单里某个字符串字段的**值**就地替换（保持其余字节不动）。
fn rewrite_field(path: &PathBuf, raw: &str, field: &str, new_value: &str) -> bool {
    let needle = format!("\"{field}\"");
    let Some(at) = raw.find(&needle) else {
        return false;
    };
    let rest = &raw[at + needle.len()..];
    let Some(colon) = rest.find(':') else {
        return false;
    };
    let after_colon = &rest[colon + 1..];
    let Some(q1_rel) = after_colon.find('"') else {
        return false;
    };
    let after_q1 = &after_colon[q1_rel + 1..];
    let Some(q2_rel) = after_q1.find('"') else {
        return false;
    };
    let value_start = at + needle.len() + colon + 1 + q1_rel + 1;
    let value_end = value_start + q2_rel;
    let mut out = String::with_capacity(raw.len() + new_value.len());
    out.push_str(&raw[..value_start]);
    out.push_str(new_value);
    out.push_str(&raw[value_end..]);
    std::fs::write(path, out).is_ok()
}

fn usage_text() -> &'static str {
    "usage: rp-tool validate --manifest <path>\n       \
     rp-tool register --manifest <path> --db <path>\n       \
     rp-tool health --manifest <path> [--db <path>]\n       \
     rp-tool pin (--manifest <path> | --manifest-dir <dir>) [--write]\n       \
     rp-tool reconcile --db <path> [--manifest-dirs <csv>] [--apply]\n       \
     rp-tool list --db <path>\n       \
     rp-tool get --db <path> <tool_id>\n       \
     rp-tool run --db <run_db> --tool <tool_id> --input '<json>' [--task <id>]\n       \
       [--authorization-ref <ref>] [--version <v>] [--workspace <id>] [--budget '<json>']\n       \
       [--db-main <main_db>] [--manifest-dirs <csv>] [--migrations-dir <dir>]\n       \
     rp-tool status --db <run_db> --run <run_id>\n       \
     rp-tool cancel --db <run_db> --run <run_id>\n\n\
     help: rp-tool --help（stdout, exit 0；run/status/cancel 经 rp-mcp 执行通道，\n\
     RP_MCP_BIN 可指路，缺省 target/debug/rp-mcp）"
}

fn usage() -> ! {
    // P9-3 帮助面统一口径：误用（无子命令/缺参/未知子命令）= usage 到
    // stderr + exit 2；显式 --help/-h = usage 到 stdout + exit 0（见 main）。
    eprintln!("{}", usage_text());
    std::process::exit(2);
}

fn positional_args(args: &[String]) -> Vec<&str> {
    let mut out = Vec::new();
    let mut skip_value = false;
    for arg in args {
        if skip_value {
            skip_value = false;
            continue;
        }
        if arg == "--db" {
            skip_value = true;
            continue;
        }
        if !arg.starts_with("--") {
            out.push(arg.as_str());
        }
    }
    out
}

fn parse_manifest(path: &str) -> Value {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|e| die_json("manifest_read_failed", &format!("read {path:?}: {e}")));
    if text.trim_start().starts_with('{') {
        // strict JSON（收尾批）：重复键拒绝，与 YAML 通道（serde_yaml_ng 原生拒绝）对齐。
        tool_registry::strict_json::from_str(&text)
            .unwrap_or_else(|e| die_json("json_syntax", &format!("parse: {e}")))
    } else {
        serde_yaml_ng::from_str(&text)
            .unwrap_or_else(|e| die_json("yaml_syntax", &format!("parse: {e}")))
    }
}

fn open_pool(db: &str) -> database::Pool {
    let pool = database::Pool::open(database::PoolConfig {
        path: database::DbPath::File(PathBuf::from(db)),
        readonly: false,
        max_connections: 2,
        busy_timeout: std::time::Duration::from_secs(5),
    })
    .unwrap_or_else(|e| die_json("db_open_failed", &format!("open {db:?}: {e}")));
    // WAL 显式开启（RIP3 P1-1，R2 §6.9）：可写运行库（tool-runs 面）高频写；
    // 生产 migrations/platform*.db 只读打开不经此路径，journal_mode 不变。
    pool.enable_wal()
        .unwrap_or_else(|e| die_json("db_open_failed", &format!("wal: {e}")));
    database::migrate(&pool, std::path::Path::new("migrations"))
        .unwrap_or_else(|e| die_json("migration_failed", &format!("migrate: {e}")));
    pool
}

/// 只读池（BL-01：`reconcile` 默认 dry-run 走这条）。
///
/// 与 [`open_pool`] 的差别不只是 `readonly: true` —— 这里**不做 migrate、
/// 不开 WAL**。dry-run 要能被安全地指向生产库：跑一次 migrate 就可能写
/// `schema_version`，开 WAL 会改库文件头（journal_mode 持久化在头里），
/// 两者都算「看一眼就把库动了」。库不存在则如实报错，不建空库。
fn open_readonly_pool(db: &str) -> database::Pool {
    let path = PathBuf::from(db);
    if !path.is_file() {
        die_json(
            "db_missing",
            &format!("open {db:?}: 文件不存在（dry-run 不建库；要落库请加 --apply）"),
        );
    }
    database::Pool::open(database::PoolConfig {
        path: database::DbPath::File(path),
        readonly: true,
        max_connections: 2,
        busy_timeout: std::time::Duration::from_secs(5),
    })
    .unwrap_or_else(|e| die_json("db_open_failed", &format!("open {db:?}: {e}")))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", usage_text());
        std::process::exit(0);
    }
    let Some(command) = args.first() else { usage() };
    let rest = &args[1..];

    let flag_value = |flag: &str| -> Option<String> {
        rest.iter()
            .position(|a| a == flag)
            .and_then(|i| rest.get(i + 1))
            .cloned()
    };

    match command.as_str() {
        "validate" => {
            let Some(manifest_path) = flag_value("--manifest") else {
                usage()
            };
            let manifest = parse_manifest(&manifest_path);
            let vm = tool_registry::validate::validate_static(&manifest, &Options::default())
                .unwrap_or_else(|e| die_json("validation_failed", &format!("{e}")));
            // P1-3：`--health` 时静态校验过了还不够 —— 真跑一次探针，探针不成立
            // 就不许登记（`/tmp/bad.json` 那种「二进制根本不存在」正是被静态面放过
            // 的典型：它只查 argv/权限/schema 形状，不看目标在不在）。
            let mut health = Value::Null;
            if rest.iter().any(|a| a == "--health") {
                let outcome = tool_registry::health::probe_manifest(&manifest);
                let state = outcome.state;
                let detail = outcome.detail.clone();
                health = json!({"state": state, "detail": detail});
                if !outcome.is_usable() && state != tool_registry::health::UNKNOWN {
                    println!(
                        "{}",
                        json!({
                            "ok": false,
                            "command": "validate",
                            "tool_id": vm.id,
                            "version": vm.version,
                            "content_hash": vm.content_hash,
                            "health": health,
                        })
                    );
                    std::process::exit(1);
                }
            }
            println!(
                "{}",
                json!({
                    "ok": true,
                    "command": "validate",
                    "tool_id": vm.id,
                    "version": vm.version,
                    "content_hash": vm.content_hash,
                    "health": health,
                })
            );
        }
        "register" => {
            let Some(manifest_path) = flag_value("--manifest") else {
                usage()
            };
            let Some(db) = flag_value("--db") else {
                usage()
            };
            let manifest = parse_manifest(&manifest_path);
            let pool = open_pool(&db);
            let registry = Registry::open(pool).with_options(Options::default());
            let registered = registry
                .register(&manifest)
                .unwrap_or_else(|e| die_json("registration_failed", &format!("{e}")));
            // P1-3：注册已跑过探针并写回 health_state，这里回读一次给它出口径。
            // ToolRow（store.rs 十二列投影）不含 health_state，直接读列。
            let (health_state, lifecycle) = registry
                .pool()
                .with_conn(|c| {
                    c.query_row(
                        "SELECT COALESCE(health_state,'unknown'), COALESCE(lifecycle,'VALIDATED')
                         FROM tool WHERE tool_id = ?1",
                        [&registered.tool_id],
                        |r| {
                            Ok::<(String, String), database::rusqlite::Error>((
                                r.get(0)?,
                                r.get(1)?,
                            ))
                        },
                    )
                })
                .unwrap_or_else(|_| ("unknown".to_string(), "VALIDATED".to_string()));
            println!(
                "{}",
                json!({
                    "ok": true,
                    "command": "register",
                    "tool_id": registered.tool_id,
                    "version": registered.version,
                    "content_hash": registered.content_hash,
                    "superseded_previous": registered.superseded_previous,
                    "health_state": health_state,
                    "lifecycle": lifecycle,
                })
            );
        }
        "health" => {
            let Some(manifest_path) = flag_value("--manifest") else {
                usage()
            };
            let manifest = parse_manifest(&manifest_path);
            match flag_value("--db") {
                Some(db) => {
                    let pool = open_pool(&db);
                    let registry = Registry::open(pool).with_options(Options::default());
                    let outcome = registry
                        .probe_health(&manifest)
                        .unwrap_or_else(|e| die_json("probe_failed", &format!("{e}")));
                    println!(
                        "{}",
                        json!({
                            "ok": true,
                            "command": "health",
                            "persisted": true,
                            "state": outcome.state,
                            "detail": outcome.detail,
                        })
                    );
                    exit_for_health(&outcome);
                }
                None => {
                    let outcome = tool_registry::health::probe_manifest(&manifest);
                    println!(
                        "{}",
                        json!({
                            "ok": true,
                            "command": "health",
                            "persisted": false,
                            "state": outcome.state,
                            "detail": outcome.detail,
                        })
                    );
                    exit_for_health(&outcome);
                }
            }
        }
        "reconcile" => {
            let Some(db) = flag_value("--db") else {
                usage()
            };
            // BL-01：**默认 dry-run**。写动作必须显式 `--apply` —— 对账以前
            // 一跑就写，启动期与 e2e 都会顺手改生产 `tool` 表。现在「看一眼
            // 差多少」与「真的改」是两条命令，前者只读打开（连 WAL 都不碰）。
            let apply = rest.iter().any(|a| a == "--apply");
            let pool = if apply {
                open_pool(&db)
            } else {
                open_readonly_pool(&db)
            };
            let dirs: Vec<std::path::PathBuf> = flag_value("--manifest-dirs")
                .unwrap_or_else(|| "manifests/tools".to_string())
                .split(',')
                .map(|s| std::path::PathBuf::from(s.trim()))
                .filter(|p| !p.as_os_str().is_empty())
                .collect();
            let report = tool_registry::store::reconcile_manifests(&pool, &dirs, apply)
                .unwrap_or_else(|e| die_json("reconcile_failed", &format!("{e}")));
            for id in &report.unregistered {
                eprintln!("warn: manifest {id} 在磁盘上但 tool 表无行（未自动注册）");
            }
            let orphaned = report.orphaned;
            let restored = report.restored;
            let unregistered = report.unregistered;
            println!(
                "{}",
                json!({
                    "ok": true,
                    "command": "reconcile",
                    // applied=false 时下面三个列表是「如果 --apply 会动这些行」；
                    // applied=true 时是「这次真的动了这些行」。
                    "applied": report.applied,
                    "manifest_dirs": dirs.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
                    // 孤儿行连 lifecycle 一起禁：目录里的 lifecycle 是「可运行面」
                    // 的唯一呈现，只标 ORPHANED 会让「manifest 已删」的工具继续
                    // 以 VALIDATED 挂在 tools/list 上。
                    "orphaned": orphaned,
                    "orphaned_count": orphaned.len(),
                    // 旧键名保留（audit-f1 的 V-07 判据原文按 `disabled` /
                    // `unregistered_count` 记录输出；改名会让那份基线失去可复跑性）。
                    "disabled": orphaned,
                    "disabled_count": orphaned.len(),
                    // manifest 回到磁盘的行（只清 install_state）。
                    "restored": restored,
                    "restored_count": restored.len(),
                    "unregistered": unregistered,
                    "unregistered_count": unregistered.len(),
                })
            );
        }
        "list" => {
            let Some(db) = flag_value("--db") else {
                usage()
            };
            let pool = open_pool(&db);
            let tools = catalog::discover(&pool)
                .unwrap_or_else(|e| die_json("discover_failed", &format!("{e}")));
            println!(
                "{}",
                json!({
                    "ok": true,
                    "command": "list",
                    "total": tools.len(),
                    "items": tools,
                })
            );
        }
        "pin" => {
            // BL-03：把清单里的钉值重新对齐到磁盘上的真实二进制。
            // 默认只报不写；`--write` 才按字段就地回写（diff 只有那一行）。
            let write = rest.iter().any(|a| a == "--write");
            let targets: Vec<PathBuf> = if let Some(dir) = flag_value("--manifest-dir") {
                let mut out: Vec<PathBuf> = std::fs::read_dir(&dir)
                    .unwrap_or_else(|e| die_json("read_dir_failed", &format!("{dir}: {e}")))
                    .filter_map(|e| e.ok())
                    .map(|e| e.path())
                    .filter(|p| {
                        matches!(
                            p.extension().and_then(|s| s.to_str()),
                            Some("json") | Some("yaml") | Some("yml")
                        )
                    })
                    .collect();
                out.sort();
                out
            } else if let Some(m) = flag_value("--manifest") {
                vec![PathBuf::from(m)]
            } else {
                usage()
            };
            let results: Vec<Value> = targets.iter().map(|p| pin_one(p, write)).collect();
            let count = |s: &str| results.iter().filter(|r| r["status"] == s).count();
            let (drift, missing, errors) = (count("drift"), count("missing"), count("error"));
            let ok = drift == 0 && missing == 0 && errors == 0;
            println!(
                "{}",
                json!({
                    "ok": ok,
                    "command": "pin",
                    "write": write,
                    "total": results.len(),
                    "drift": drift,
                    "missing": missing,
                    "errors": errors,
                    "items": results,
                })
            );
            std::process::exit(if ok { 0 } else { 1 });
        }
        "get" => {
            let Some(db) = flag_value("--db") else {
                usage()
            };
            let Some(tool_id) = positional_args(rest).first().copied() else {
                usage()
            };
            let pool = open_pool(&db);
            let detail = catalog::query(&pool, tool_id)
                .unwrap_or_else(|e| die_json("query_failed", &format!("{e}")));
            println!(
                "{}",
                json!({
                    "ok": true,
                    "command": "get",
                    "detail": detail,
                })
            );
        }
        "run" | "status" | "cancel" => run_via_mcp(command.as_str(), &flag_value),
        other => {
            eprintln!("unknown command: {other:?}");
            usage();
        }
    }
}

// ---------------------------------------------------------------------------
// P9-2 run/status/cancel：最小 MCP 客户端（spawn rp-mcp 一次性 stdio 交换）
// ---------------------------------------------------------------------------

/// run/status/cancel 共用：装配 tools/call arguments 后经 rp-mcp 的
/// rip.run_tool / rip.get_run_status / rip.cancel_run 通道执行（与外部 AI
/// MCP 面同一实现，不另建派发逻辑）。isError=true 时 exit 1。
fn run_via_mcp(command: &str, flag_value: &dyn Fn(&str) -> Option<String>) -> ! {
    let capability = match command {
        "run" => "rip.run_tool",
        "status" => "rip.get_run_status",
        _ => "rip.cancel_run",
    };
    let Some(db) = flag_value("--db") else {
        usage()
    };
    let arguments = match command {
        "run" => {
            let Some(tool_id) = flag_value("--tool") else {
                usage()
            };
            let input_raw = flag_value("--input").unwrap_or_else(|| "{}".to_string());
            let input: Value = serde_json::from_str(&input_raw)
                .unwrap_or_else(|e| die_json("input_json_invalid", &format!("--input parse: {e}")));
            if input.as_object().is_none() {
                die_json("input_json_invalid", "--input must be a JSON object");
            }
            let mut arguments = json!({
                "tool_id": tool_id,
                "input": input,
            });
            if let Some(obj) = arguments.as_object_mut() {
                if let Some(v) = flag_value("--task") {
                    obj.insert("task_id".to_string(), json!(v));
                }
                if let Some(v) = flag_value("--authorization-ref") {
                    obj.insert("authorization_ref".to_string(), json!(v));
                }
                if let Some(v) = flag_value("--version") {
                    obj.insert("tool_version".to_string(), json!(v));
                }
                if let Some(v) = flag_value("--workspace") {
                    obj.insert("workspace_id".to_string(), json!(v));
                }
                if let Some(v) = flag_value("--budget") {
                    let budget: Value = serde_json::from_str(&v).unwrap_or_else(|e| {
                        die_json("budget_json_invalid", &format!("--budget parse: {e}"))
                    });
                    obj.insert("budget".to_string(), budget);
                }
            }
            arguments
        }
        _ => {
            let Some(run_id) = flag_value("--run") else {
                usage()
            };
            json!({ "run_id": run_id })
        }
    };

    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": { "name": capability, "arguments": arguments },
    });

    // rp-mcp 定位：RP_MCP_BIN 优先，缺省 target/debug/rp-mcp（rip_new_tool.py
    // 的 target/debug 直调先例）。
    let mcp_bin = std::env::var("RP_MCP_BIN")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "target/debug/rp-mcp".to_string());
    if !std::path::Path::new(&mcp_bin).exists() {
        die_json(
            "mcp_bin_missing",
            &format!(
                "rp-mcp 不在 {mcp_bin:?}；先 cargo build --offline -p mcp-server --bin rp-mcp（或用 RP_MCP_BIN 指路）"
            ),
        );
    }

    // 握手令牌（禁止匿名纪律由 MCP 握手鉴权承载；token 只经环境变量进子进程，
    // 不落盘不回显）。
    //
    // MA-4（D5② 归属链修补 2026-12-01）：`RP_TOOL_CALLER_TOKEN` 在场时直接透传
    // 宿主已鉴权的 bearer key —— rp-mcp 用同一令牌 `sha256 → api_key JOIN
    // caller` 解析出真实 caller（rp_server.py `_rp_tool_run_json` 早已注入该
    // 变量，此前无消费者，rp-mcp 只能看到本进程现造的一次性令牌 → 解析必空 →
    // tool_run.caller_id 恒 NULL）。缺失时回退一次性令牌：直调 rp-tool 的
    // CLI 场景无归属可署名，行内 caller_id 维持 NULL 是诚实值，不伪造。
    let token = std::env::var("RP_TOOL_CALLER_TOKEN")
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(ephemeral_token);
    let mut cmd = Command::new(&mcp_bin);
    cmd.env("RP_MCP_TOKEN", token)
        .env("RP_RUN_DB", &db)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(main_db) = flag_value("--db-main") {
        cmd.env("RP_DB_PATH", main_db);
    }
    if let Some(dirs) = flag_value("--manifest-dirs") {
        cmd.env("RP_MANIFEST_DIRS", dirs);
    }
    if let Some(dir) = flag_value("--migrations-dir") {
        cmd.env("RP_MIGRATIONS_DIR", dir);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => die_json("mcp_spawn_failed", &format!("spawn {mcp_bin:?}: {e}")),
    };
    let Some(mut stdin) = child.stdin.take() else {
        die_json("mcp_spawn_failed", "rp-mcp stdin unavailable");
    };
    // rmcp 迁移批次（2026-11-14）：rp-mcp 协议层改由 rmcp SDK 承载，其
    // initialize 握手状态机要求首条请求必须为 initialize（否则连接以
    // ExpectedInitializeRequest 断开），P9-2 原「无状态直呼 tools/call」形态
    // 随手写协议层退役。本客户端补齐标准握手：initialize（id=0，响应被下方
    // id=1 读取器自动跳过）→ notifications/initialized（通知无响应）→ 业务
    // 请求（id=1）。CLI 输出形状不变（仍取 id=1 的 tools/call / 状态响应）。
    let handshake = json!({
        "jsonrpc": "2.0",
        "id": 0,
        "method": "initialize",
        "params": {
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": { "name": "rp-tool", "version": env!("CARGO_PKG_VERSION") }
        }
    });
    let initialized = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    if let Err(e) = writeln!(stdin, "{handshake}") {
        die_json("mcp_write_failed", &format!("write initialize: {e}"));
    }
    if let Err(e) = writeln!(stdin, "{initialized}") {
        die_json(
            "mcp_write_failed",
            &format!("write notifications/initialized: {e}"),
        );
    }
    if let Err(e) = writeln!(stdin, "{request}") {
        die_json("mcp_write_failed", &format!("write request: {e}"));
    }
    // stdin 必须在**收到响应之后**才关：rmcp transport 读到 stdin EOF 即收尾
    // 服务循环（实测 `[rp-mcp] service closed: Closed`），此前的写法在写完
    // 请求就 drop(stdin)，只有秒回的元数据调用（list_tools 等）能侥幸拿到
    // 响应；任何真跑几十秒的 `rip.run_tool`（nuclei/sqlmap/httpx）都会以
    // `mcp_no_reply` 失败而实际执行已经在后台跑完 —— 这是把「慢」误报成
    // 「无响应」。改为：保留 stdin 句柄，边读边等，读线程 + 墙钟上限。
    let Some(stdout) = child.stdout.take() else {
        die_json("mcp_spawn_failed", "rp-mcp stdout unavailable");
    };
    let (tx, rx) = std::sync::mpsc::channel::<Value>();
    let reader = std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if tx.send(msg).is_err() {
                break;
            }
        }
    });
    // 墙钟上限：`RP_MCP_WAIT_SECS`（秒，缺省 900）。工具自身预算由
    // tool_run.budget_json 承载并在 Adapter 侧强制；这里是客户端兜底，只为
    // 避免「服务端逻辑挂死 → CLI 永久阻塞」。
    let wait_secs: u64 = std::env::var("RP_MCP_WAIT_SECS")
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .filter(|n: &u64| *n > 0)
        .unwrap_or(900);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(wait_secs);
    let mut reply: Option<Value> = None;
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            break;
        }
        match rx.recv_timeout(left) {
            Ok(msg) => {
                if msg.get("id").and_then(Value::as_i64) == Some(1) {
                    reply = Some(msg);
                    break;
                }
                // id=0 的握手响应与 notifications/* 无 id 的通知照常跳过。
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => break,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    // 拿到响应（或超时）后再关 stdin，让服务端按正常 EOF 收尾退出 0。
    drop(stdin);
    let _ = reader.join();
    let _ = child.wait();
    let Some(reply) = reply else {
        die_json(
            "mcp_no_reply",
            &format!(
                "rp-mcp 在 {wait_secs}s 内未回 id=1 响应（已保留 stdin 直到超时；可用 RP_MCP_BIN 直跑观测，或用 RP_MCP_WAIT_SECS 放大上限）"
            ),
        );
    };
    if let Some(err) = reply.get("error") {
        eprintln!("{}", json!({"error": err}));
        std::process::exit(1);
    }
    let result = reply.get("result").cloned().unwrap_or(json!({}));
    let is_error = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let text = result
        .get("content")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("text"))
        .and_then(Value::as_str)
        .unwrap_or("{}")
        .to_string();
    println!("{text}");
    if is_error {
        std::process::exit(1);
    }
    std::process::exit(0);
}

/// health 子命令退出码口径：不成立 = 非 0（脚本里可 `|| echo bad`）。
/// `unknown` 不算失败 —— 判不了 ≠ 坏了；`not_applicable` 也不算失败
/// （元数据条目本来就不该被探活）。
fn exit_for_health(outcome: &tool_registry::health::ProbeOutcome) {
    if outcome.is_usable()
        || outcome.state == tool_registry::health::UNKNOWN
        || outcome.state == tool_registry::health::NOT_APPLICABLE
    {
        return;
    }
    std::process::exit(1);
}

/// 一次性令牌（nanos + pid 经 sha256 折叠；tool-registry 既有 hash 面）。
fn ephemeral_token() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let material = format!(
        "rp-tool:{}:{}:{}",
        nanos,
        std::process::id(),
        "rp-mcp-ephemeral"
    );
    tool_registry::hash::sha256_hex(material.as_bytes())
}

#[cfg(test)]
mod cli_tests {
    use super::positional_args;

    #[test]
    fn get_skips_database_flag_value_before_tool_id() {
        let args = vec![
            "--db".to_string(),
            "migrations/dev-p7.db".to_string(),
            "rip.kb.unified_search".to_string(),
        ];
        assert_eq!(positional_args(&args), vec!["rip.kb.unified_search"]);
    }
}
