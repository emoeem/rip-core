//! rp-context CLI（设计稿 CONTEXT-BROKER-DESIGN §10 bin/rp-context；ROADMAP
//! §5.4 第 2 组命令形式）：
//!
//! ~~~text
//! cargo run --offline -p context-broker --bin rp-context -- assemble --task-id t-acceptance
//! cargo run --offline -p context-broker --bin rp-context -- expand --manifest-id <id> --item-id <id>
//! cargo run --offline -p context-broker --bin rp-context -- manifest-show --manifest-id <id>
//! cargo run --offline -p context-broker --bin rp-context -- cache-stats
//! cargo run --offline -p context-broker --bin rp-context -- load --count 200 --concurrency 8
//! ~~~
//!
//! 默认面（仓库根运行）：--db migrations/dev-p4.db（Agent 运行库副本，红线：
//! platform*.db 不接）；源接 rulepack + registry + artifact + 独立只读
//! RIP_PLUGIN_DB（默认 migrations/dev-p6.db）+ RTIS Adapter（**只在设置了
//! RIP_RTIS_DIR 时挂载，无默认路径**）；缓存挂默认目录
//! （`$RIP_DATA_DIR/runtime/broker-cache`，缺省回落临时目录）。
//!
//! 装配前对 --db 幂等执行迁移（重复执行 no-op，migrate.rs 幂等机制）；
//! 只追加写面与测试内存库同纪律。

use context_broker::{
    ArtifactSource, AssembleRequest, Broker, BrokerCache, BudgetPolicy, ContextSource,
    CuratedKnowledgeSource, IntentConfig, ManifestIndex, ManifestStore, PluginSource,
    RegistrySource, RtisSource, RulepackSource, WorkspaceId,
};
use database::{DbPath, Pool, PoolConfig};
use std::path::{Path, PathBuf};
use std::process::exit;
use std::sync::Arc;
use std::time::Duration;

#[path = "rp-context/documents.rs"]
mod documents;

fn main() {
    exit(run());
}

fn usage_text() -> &'static str {
    "usage: rp-context <sub> [flags]\n\
     \n\
     subcommands:\n\
     \x20 assemble --task-id <id> [--text <text>] [--db <path>] [--plugin-db <path>] [--knowledge-db <path>] [--budget <n>] [--migrations-dir <dir>]\n\
     \x20 assemble --documents --workspace <id> --db <path> --task-id <id> --document-id <id> [--document-id <id> ...] [--text <query>] [--budget <tokens>]\n\
     \x20 expand --manifest-id <id> --item-id <id> [--db <path>]\n\
     \x20 manifest-show --manifest-id <id> [--db <path>]\n\
     \x20 For a document manifest, add --documents --workspace <id> --db <path> to expand or manifest-show.\n\
     \x20 cache-stats [--data-dir <dir>]\n\
     \x20 load --count <n> --concurrency <c> [--task-id <prefix>] [--text <text>] [--db <path>] [--profile]\n\
     \x20 cache-attrib [--data-dir <dir>] [--policy-version <v>]  (缓存失效静态归因 JSON, CB-1)\n\
     \n\
     help: rp-context --help（stdout, exit 0）"
}

fn usage() -> i32 {
    // P9-3 帮助面统一口径：误用 = usage 到 stderr + exit 2；
    // 显式 --help/-h = usage 到 stdout + exit 0（见 run()）。
    eprintln!("{}", usage_text());
    2
}

struct Flags {
    db: PathBuf,
    explicit_db: bool,
    documents: bool,
    document_ids: Vec<String>,
    workspace: Option<String>,
    plugin_db: PathBuf,
    knowledge_db: PathBuf,
    migrations_dir: PathBuf,
    task_id: Option<String>,
    text: String,
    manifest_id: Option<String>,
    item_id: Option<String>,
    budget: u64,
    data_dir: Option<PathBuf>,
    policy_version: String,
    rulepack_dir: PathBuf,
    manifest_dirs: Vec<PathBuf>,
    /// load 子命令：请求数与并发（R8/D2 容量面）。
    load_count: usize,
    load_concurrency: usize,
    profile: bool,
}

fn parse_flags(args: &[String]) -> Result<Flags, &'static str> {
    let mut flags = Flags {
        db: PathBuf::from("migrations/dev-p4.db"),
        explicit_db: false,
        documents: false,
        document_ids: Vec::new(),
        workspace: None,
        plugin_db: std::env::var_os("RIP_PLUGIN_DB")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("migrations/dev-p6.db")),
        knowledge_db: std::env::var_os("RIP_KNOWLEDGE_DB")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("migrations/platform.db")),
        migrations_dir: PathBuf::from("migrations"),
        task_id: None,
        text: String::new(),
        manifest_id: None,
        item_id: None,
        budget: 8000,
        data_dir: None,
        policy_version: "policy-1".to_string(),
        rulepack_dir: PathBuf::from("rulepacks/rip-rules"),
        manifest_dirs: vec![
            PathBuf::from("manifests/tools"),
            PathBuf::from("containerfiles/rip-tool-webresearch"),
            PathBuf::from("containerfiles/rip-tool-coreutils"),
        ],
        load_count: 50,
        load_concurrency: 4,
        profile: false,
    };
    let mut text = None;
    let mut iter = args.iter();
    while let Some(flag) = iter.next() {
        let value = |iter: &mut std::slice::Iter<String>| iter.next().cloned().unwrap_or_default();
        match flag.as_str() {
            "--db" => {
                flags.db = PathBuf::from(value(&mut iter));
                flags.explicit_db = true;
            }
            "--documents" => flags.documents = true,
            "--document-id" => flags.document_ids.push(value(&mut iter)),
            "--workspace" => flags.workspace = Some(value(&mut iter)),
            "--plugin-db" => flags.plugin_db = PathBuf::from(value(&mut iter)),
            "--knowledge-db" => flags.knowledge_db = PathBuf::from(value(&mut iter)),
            "--migrations-dir" => flags.migrations_dir = PathBuf::from(value(&mut iter)),
            "--task-id" => flags.task_id = Some(value(&mut iter)),
            "--text" => text = Some(value(&mut iter)),
            "--manifest-id" => flags.manifest_id = Some(value(&mut iter)),
            "--item-id" => flags.item_id = Some(value(&mut iter)),
            "--budget" => {
                flags.budget = value(&mut iter)
                    .parse::<u64>()
                    .ok()
                    .filter(|limit| *limit > 0)
                    .ok_or("--budget requires a positive integer")?;
            }
            "--data-dir" => flags.data_dir = Some(PathBuf::from(value(&mut iter))),
            "--policy-version" => flags.policy_version = value(&mut iter),
            "--rulepack-dir" => flags.rulepack_dir = PathBuf::from(value(&mut iter)),
            "--profile" => {
                flags.profile = true;
                continue;
            }
            "--count" => flags.load_count = value(&mut iter).parse().unwrap_or(50),
            "--concurrency" => flags.load_concurrency = value(&mut iter).parse().unwrap_or(4),
            "--manifest-dirs" => {
                flags.manifest_dirs = value(&mut iter).split(',').map(PathBuf::from).collect();
            }
            _ => {}
        }
    }
    flags.text = text.unwrap_or_else(|| {
        if flags.documents {
            "Summarize the selected documents".to_owned()
        } else {
            "kingdee HTTP 检查".to_owned()
        }
    });
    Ok(flags)
}

fn open_pool(path: &Path) -> Pool {
    Pool::open(PoolConfig {
        path: DbPath::File(path.to_path_buf()),
        readonly: false,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    })
    .unwrap_or_else(|e| {
        eprintln!("open {}: {e}", path.display());
        exit(1);
    })
}

fn open_run_db(flags: &Flags) -> Pool {
    let pool = open_pool(&flags.db);
    if let Err(e) = database::migrate(&pool, &flags.migrations_dir) {
        eprintln!("migrate {}: {e}", flags.db.display());
        exit(1);
    }
    pool
}

fn build_broker(flags: &Flags) -> Broker {
    let pool = open_run_db(flags);
    let cache_dir = flags
        .data_dir
        .clone()
        .map(|d| d.join("runtime").join("broker-cache"))
        .unwrap_or_else(BrokerCache::default_dir);
    let cache = Arc::new(BrokerCache::open(cache_dir).unwrap_or_else(|e| {
        eprintln!("open cache: {e}");
        exit(1);
    }));
    let registry = tool_registry::Registry::open(pool.clone());
    let index = ManifestIndex::from_dirs(&flags.manifest_dirs).unwrap_or_else(|e| {
        eprintln!("manifest index: {e}");
        exit(1);
    });
    let registry_source =
        RegistrySource::new(registry, index).with_cache(cache.clone(), "policy-1");
    let rulepack = RulepackSource::from_dir(&flags.rulepack_dir).unwrap_or_else(|e| {
        eprintln!("rulepack: {e}");
        exit(1);
    });
    let intent_config = IntentConfig::from_dir(&flags.rulepack_dir).unwrap_or_else(|e| {
        eprintln!("intent config: {e}");
        exit(1);
    });
    let policy = BudgetPolicy::default_for(flags.budget).unwrap_or_else(|e| {
        eprintln!("policy: {e}");
        exit(1);
    });
    // 插件知识源单独挂载 RIP_PLUGIN_DB（只读），Agent 主运行库与插件数据面
    // 分离；未审核条目仍由 PluginSource 的 APPROVED 闸挡住。
    let mut sources: Vec<Box<dyn context_broker::ContextSource>> = vec![
        Box::new(rulepack),
        Box::new(registry_source),
        Box::new(ArtifactSource::new(pool.clone())),
    ];
    if flags.plugin_db.is_file() {
        // R8：插件库是**只读**消费面。原来 max_connections 写死 1，导致 c≥4 时
        // 四个线程在连接池里排队，吞吐饱和在 ~1.9 req/s（实测 c=1 与 c=4 同为
        // 1.9，加并发完全不涨）。只读连接之间没有写冲突，SQLite 允许多个
        // SHARED 锁并存，因此这里放开到 4（与 load 默认并发同量级）。
        match Pool::open(PoolConfig {
            path: DbPath::File(flags.plugin_db.clone()),
            readonly: true,
            max_connections: 4,
            busy_timeout: Duration::from_secs(5),
        }) {
            Ok(plugin_pool) => {
                for plugin_source in PluginSource::mount_all(&plugin_pool) {
                    sources.push(Box::new(plugin_source));
                }
            }
            Err(error) => eprintln!(
                "[rp-context] plugin source unavailable ({}): {error}",
                flags.plugin_db.display()
            ),
        }
    } else {
        eprintln!(
            "[rp-context] plugin source DB missing: {}",
            flags.plugin_db.display()
        );
    }
    // RIP 自有知识库是独立只读库；只暴露 VERIFIED + ACTIVE 条目。
    if flags.knowledge_db.is_file() {
        match Pool::open(PoolConfig {
            path: DbPath::File(flags.knowledge_db.clone()),
            readonly: true,
            max_connections: 1,
            busy_timeout: Duration::from_secs(5),
        }) {
            Ok(knowledge_pool) => {
                sources.push(Box::new(CuratedKnowledgeSource::new(knowledge_pool)))
            }
            Err(error) => eprintln!(
                "[rp-context] curated knowledge unavailable ({}): {error}",
                flags.knowledge_db.display()
            ),
        }
    } else {
        eprintln!(
            "[rp-context] curated knowledge DB missing: {}",
            flags.knowledge_db.display()
        );
    }
    // kit 在哪由 RIP_RTIS_DIR 给出，无默认路径（F5 C-4）：未设即不激活。
    match context_broker::sources::rtis::kit_dir_from_env() {
        Some(rtis_dir) => {
            // 二进制可能不在 kit 目录里（部署机 kit/rt，开发机 target/）。
            if context_broker::sources::rtis::resolve_rt_bin(&rtis_dir).is_some() {
                sources.push(Box::new(RtisSource::new(rtis_dir)));
            } else {
                eprintln!(
                    "[rp-context] RIP_RTIS_DIR={} 但没有可执行的 rt，RTIS 源未挂载",
                    rtis_dir.display()
                );
            }
        }
        None => eprintln!("[rp-context] RIP_RTIS_DIR 未设置：RTIS 只读源不激活"),
    }
    Broker::new(
        sources,
        policy,
        intent_config,
        ManifestStore::new(pool.clone()),
        None,
    )
    .with_cache(cache)
    // SK-1（P6-9 第 7 步）：引用证据固化写面（011 context_citation_evidence，
    // resource-engine 受控写面；装配 L2 装入与 L3 expand 即固化）。
    .with_evidence_store(resource_engine::sqlite::SqliteResourceRepository::new(
        pool.clone(),
    ))
}

fn command_broker(flags: &Flags, workspace: &WorkspaceId, action: &str) -> Broker {
    if !flags.documents {
        return build_broker(flags);
    }
    let policy = BudgetPolicy::default_for(flags.budget).unwrap_or_else(|e| {
        eprintln!("policy: {e}");
        exit(1);
    });
    let sources: Vec<Box<dyn ContextSource>> = if action == "manifest-show" {
        Vec::new()
    } else {
        let source = documents::DocumentSource::open(workspace, &flags.document_ids)
            .unwrap_or_else(|e| {
                eprintln!("{e}");
                exit(1);
            });
        vec![Box::new(source)]
    };
    let pool = open_run_db(flags);
    // Selected documents require neither the tool registry nor intent-family rules.
    let intent = IntentConfig {
        config_id: "document-context".into(),
        config_version: "1".into(),
        families: Vec::new(),
        knowledge_intents: Vec::new(),
        task_verbs: Vec::new(),
    };
    Broker::new(
        sources,
        policy,
        intent,
        ManifestStore::new(pool.clone()),
        None,
    )
    .with_evidence_store(resource_engine::sqlite::SqliteResourceRepository::new(pool))
}

fn run() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", usage_text());
        return 0;
    }
    let Some(sub) = args.first() else {
        return usage();
    };
    let flags = match parse_flags(&args[1..]) {
        Ok(flags) => flags,
        Err(error) => {
            eprintln!("{error}");
            return usage();
        }
    };
    let workspace = if flags.documents {
        let valid_ids = match sub.as_str() {
            "assemble" => (1..=documents::MAX_DOCUMENTS).contains(&flags.document_ids.len()),
            "expand" | "manifest-show" => flags.document_ids.is_empty(),
            _ => false,
        };
        let Some(id) = flags.workspace.as_deref() else {
            eprintln!("--documents requires --workspace");
            return usage();
        };
        if !valid_ids || !flags.explicit_db || flags.db.as_os_str().is_empty() {
            eprintln!(
                "document mode requires --db, and assemble requires 1..=64 --document-id flags"
            );
            return usage();
        }
        match WorkspaceId::new(id) {
            Ok(workspace) => workspace,
            Err(e) => {
                eprintln!("{e}");
                return 2;
            }
        }
    } else {
        if !flags.document_ids.is_empty() || flags.workspace.is_some() {
            eprintln!("--document-id and --workspace require --documents");
            return usage();
        }
        WorkspaceId::legacy_default()
    };
    match sub.as_str() {
        "assemble" => {
            let Some(task_id) = flags.task_id.clone() else {
                eprintln!("assemble requires --task-id");
                return usage();
            };
            let broker = command_broker(&flags, &workspace, sub);
            let context = broker.assemble_in(
                &workspace,
                &AssembleRequest {
                    task_id,
                    text: flags.text.clone(),
                    correlation_id: format!("cli-{}", flags.task_id.clone().unwrap_or_default()),
                    trace_id: None,
                    actor: "rp-context".to_string(),
                },
            );
            match context {
                Ok(context) => println!(
                    "{}",
                    serde_json::to_string_pretty(&context).unwrap_or_default()
                ),
                Err(e) => {
                    eprintln!("assemble failed: {e}");
                    return 1;
                }
            }
        }
        "expand" => {
            let (Some(manifest_id), Some(item_id)) =
                (flags.manifest_id.clone(), flags.item_id.clone())
            else {
                eprintln!("expand requires --manifest-id and --item-id");
                return usage();
            };
            let broker = command_broker(&flags, &workspace, sub);
            match broker.expand_in(&workspace, &manifest_id, &item_id) {
                Ok(expanded) => println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "manifest_id": expanded.manifest_id,
                        "item_id": expanded.item_id,
                        "granted_tokens": expanded.granted_tokens,
                        "remaining_l3": expanded.remaining_l3,
                        "body": expanded.content.body,
                    }))
                    .unwrap_or_default()
                ),
                Err(e) => {
                    eprintln!("expand failed: {e}");
                    return 1;
                }
            }
        }
        "manifest-show" => {
            let Some(manifest_id) = flags.manifest_id.clone() else {
                eprintln!("manifest-show requires --manifest-id");
                return usage();
            };
            let broker = command_broker(&flags, &workspace, sub);
            match broker.manifest_in(&workspace, &manifest_id) {
                Ok(view) => println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "manifest": {
                            "manifest_id": view.manifest.manifest_id,
                            "task_id": view.manifest.task_id,
                            "intent_status": view.manifest.intent_status.as_str(),
                            "policy_version": view.manifest.policy_version,
                            "broker_version": view.manifest.broker_version,
                            "selection_hash": view.manifest.selection_hash,
                            "created_at": view.manifest.created_at,
                        },
                        "items": view.items.iter().map(|i| serde_json::json!({
                            "item_id": i.item_id,
                            "layer": i.layer.as_str(),
                            "kind": i.kind.as_str(),
                            "source": i.source,
                            "ref_id": i.ref_id,
                            "ref_version": i.ref_version,
                            "included": i.included.as_str(),
                            "est_tokens": i.est_tokens,
                            "reason": i.reason,
                        })).collect::<Vec<_>>(),
                        "ref_events": view.ref_events.iter().map(|e| serde_json::json!({
                            "log_id": e.log_id,
                            "item_id": e.item_id,
                            "event": e.event.as_str(),
                            "created_at": e.created_at,
                        })).collect::<Vec<_>>(),
                    }))
                    .unwrap_or_default()
                ),
                Err(e) => {
                    eprintln!("manifest-show failed: {e}");
                    return 1;
                }
            }
        }
        "load" => {
            let broker = build_broker(&flags);
            let count = flags.load_count.max(1);
            let concurrency = flags.load_concurrency.clamp(1, 64).min(count);
            let prefix = flags.task_id.clone().unwrap_or_else(|| "load".to_string());
            let text = flags.text.clone();
            let latencies: std::sync::Mutex<Vec<u128>> = std::sync::Mutex::new(Vec::new());
            let errors = std::sync::atomic::AtomicUsize::new(0);
            // R8：--profile 时清零累加器并打开分相位计时（默认关，装配热路径只多一次
            // Relaxed 读）。计时只累加，不参与任何判定，也不进 AssembleRequest。
            if flags.profile {
                context_broker::profile::reset();
                context_broker::profile::set_enabled(true);
            }
            let started = std::time::Instant::now();
            std::thread::scope(|scope| {
                for worker in 0..concurrency {
                    let broker = &broker;
                    let latencies = &latencies;
                    let errors = &errors;
                    let prefix = prefix.as_str();
                    let text = text.as_str();
                    scope.spawn(move || {
                        let mut i = worker;
                        while i < count {
                            let began = std::time::Instant::now();
                            let outcome = broker.assemble(&AssembleRequest {
                                task_id: format!("{prefix}-{i}"),
                                text: text.to_string(),
                                correlation_id: format!("load-{prefix}-{i}"),
                                trace_id: None,
                                actor: "rp-context-load".to_string(),
                            });
                            latencies.lock().unwrap().push(began.elapsed().as_micros());
                            if outcome.is_err() {
                                errors.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            }
                            i += concurrency;
                        }
                    });
                }
            });
            let wall_ms = started.elapsed().as_millis() as u64;
            let mut values = latencies.into_inner().unwrap();
            values.sort_unstable();
            let pct = |q: f64| -> f64 {
                if values.is_empty() {
                    return 0.0;
                }
                let rank = ((values.len() as f64 - 1.0) * q).round() as usize;
                values[rank] as f64 / 1000.0
            };
            let error_count = errors.load(std::sync::atomic::Ordering::Relaxed);
            let phases: Vec<serde_json::Value> = if flags.profile {
                context_broker::profile::set_enabled(false);
                let mut rows: Vec<serde_json::Value> = context_broker::profile::snapshot()
                    .into_iter()
                    .map(|s| {
                        let total = s.total_ms as f64;
                        serde_json::json!({
                            "phase": s.phase.name(),
                            "total_ms": s.total_ms,
                            "per_call_ms": if count == 0 { 0.0 } else { total / count as f64 },
                            // 占比以**被计到的总耗时**为分母，而不是墙钟：墙钟还含线程调度
                            // 与测试框架开销，混进来会让"未计到"那段说不清。
                            "share": if context_broker::profile::total_ms() == 0 {
                                0.0
                            } else {
                                total / context_broker::profile::total_ms() as f64
                            },
                        })
                    })
                    .collect();
                let sources: Vec<serde_json::Value> = context_broker::profile::snapshot_sources()
                    .into_iter()
                    .map(|(id, ms, calls)| {
                        serde_json::json!({
                            "source": id,
                            "total_ms": ms,
                            "calls": calls,
                            "per_call_ms": if calls == 0 { 0.0 } else { ms as f64 / calls as f64 },
                        })
                    })
                    .collect();
                rows.push(serde_json::json!({
                    "phase": "accounted_total",
                    "total_ms": context_broker::profile::total_ms(),
                    "per_call_ms": if count == 0 { 0.0 } else { context_broker::profile::total_ms() as f64 / count as f64 },
                    "share": 1.0,
                }));
                rows.push(serde_json::json!({ "phase": "sources", "detail": sources }));
                rows
            } else {
                Vec::new()
            };
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "count": count,
                    "concurrency": concurrency,
                    "wall_ms": wall_ms,
                    "throughput_per_s": if wall_ms == 0 { 0.0 } else { (count as f64) * 1000.0 / (wall_ms as f64) },
                    "p50_ms": pct(0.50),
                    "p95_ms": pct(0.95),
                    "p99_ms": pct(0.99),
                    "max_ms": values.last().map(|v| *v as f64 / 1000.0).unwrap_or(0.0),
                    "errors": error_count,
                    "error_rate": error_count as f64 / count as f64,
                    "profile": phases,
                }))
                .unwrap_or_default()
            );
            return 0;
        }
        "cache-stats" => {
            let cache_dir = flags
                .data_dir
                .clone()
                .map(|d| d.join("runtime").join("broker-cache"))
                .unwrap_or_else(BrokerCache::default_dir);
            let cache = BrokerCache::open(cache_dir).unwrap_or_else(|e| {
                eprintln!("open cache: {e}");
                exit(1);
            });
            match cache.stats() {
                Ok(stats) => println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "dir": stats.dir.display().to_string(),
                        "entries": stats.entries,
                        "bytes": stats.bytes,
                    }))
                    .unwrap_or_default()
                ),
                Err(e) => {
                    eprintln!("cache-stats failed: {e}");
                    return 1;
                }
            }
        }
        // CB-1（D5②）缓存失效静态归因报告：目录级扫描（entries / 按 TTL 类
        // 过期计数 / policy_version 不匹配计数），JSON 输出，cache-stats 邻位。
        "cache-attrib" => {
            let cache_dir = flags
                .data_dir
                .clone()
                .map(|d| d.join("runtime").join("broker-cache"))
                .unwrap_or_else(BrokerCache::default_dir);
            let cache = BrokerCache::open(cache_dir).unwrap_or_else(|e| {
                eprintln!("open cache: {e}");
                exit(1);
            });
            match cache.attribution_report(&flags.policy_version) {
                Ok(report) => println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "dir": report.dir.display().to_string(),
                        "entries": report.entries,
                        "expired": {
                            "catalog": report.expired.catalog,
                            "knowledge": report.expired.knowledge,
                            "schema": report.expired.schema,
                            "rtis": report.expired.rtis,
                        },
                        "policy_mismatch": report.policy_mismatch,
                        "policy_version": flags.policy_version,
                    }))
                    .unwrap_or_default()
                ),
                Err(e) => {
                    eprintln!("cache-attrib failed: {e}");
                    return 1;
                }
            }
        }
        _ => return usage(),
    }
    0
}
