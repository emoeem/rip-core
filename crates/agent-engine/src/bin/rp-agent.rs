//! rp-agent CLI（ROADMAP §8.4 验收命令基线，P7-2 定稿）：
//!
//! ~~~text
//! cargo run --offline -p agent-engine --bin rp-agent -- run <agent_id> --goal "<目标文本>" \
//!   [--input <json>] [--task-id <id>] [--agent-version <v>] [--db <path>]
//! cargo run --offline -p agent-engine --bin rp-agent -- def-add --agent-id <id> --version <v> \
//!   --name <n> [--caps "tool@ver,tool2"] [--policy <json>] [--db <path>]
//! cargo run --offline -p agent-engine --bin rp-agent -- def-show <agent_id> [--version <v>] [--db <path>]
//! cargo run --offline -p agent-engine --bin rp-agent -- run-show <run_id> [--db <path>]
//! cargo run --offline -p agent-engine --bin rp-agent -- run-steps <run_id> [--db <path>] [--out <path>]
//!   （P7-7 AgentRun/step 轨迹读取面：复用 RunStateStore::steps 读 014
//!    agent_run_step 全量轨迹，seq 升序，入参快照与信封摘要逐字段透出）
//! cargo run --offline -p agent-engine --bin rp-agent -- run-folds <run_id> [--db <path>] [--out <path>]
//!   （CB-1 折叠行回查面：TaskMemoryStore::list_by_run 读 013
//!    agent_task_memory 过滤 `transcript-fold:` 词形折叠行，memory_id/round/
//!    summary digest/lifecycle 逐字段透出）
//! cargo run --offline -p agent-engine --bin rp-agent -- trace <id> [--db <path>] [--out <path>]
//!   （P7-5 统一只读关联查询：按任一 ID（trace_id/task_id/agent_run_id/
//!    tool_run_id/artifact_id/evidence_id）关联出任务/意图/上下文/工具/
//!    证据/审计全链，agent_engine::trace::trace_query）
//! ~~~
//!
//! 默认面（仓库根运行）：--db migrations/dev-p7.db（开发库副本；生产
//! platform*.db 一律拒接，红线同 rp-knowledge-fetch guard）。run 前对本库
//! 幂等执行迁移；Broker 源接 rulepack + registry（Manifest 目录索引）+
//! artifact + plugin（SK-1..3 知识源逐插件挂载），证据固化写面随装配
//! （SK-1/P6-9）。工具驱动走真实 python_worker Adapter（argv 固定清单，
//! 不经 shell；Manifest runtime 块来自 --manifest-dirs 文件面）。
//!
//! 结束报告单行 JSON 进 stdout；run 终态 SUCCEEDED 退出 0，FAILED 退出 1。

use agent_engine::agent_loop::RunRequest;
use agent_engine::broker_link::{BrokerLink, FirstFamilyConfirmer};
use agent_engine::evidence::EvidenceRegistrar;
use agent_engine::store::AgentStore;
use agent_engine::tool_link::{PythonWorkerDriver, ToolLink};
use agent_engine::LoopConfig;
use context_broker::{
    resolve_rt_bin, ArtifactSource, Broker, BrokerCache, CuratedKnowledgeSource, IntentConfig,
    ManifestStore, PluginSource, RegistrySource, RtisSource, RulepackSource,
};
use database::{DbPath, Pool, PoolConfig};
use std::path::{Path, PathBuf};
use std::process::exit;
use std::sync::Arc;
use std::time::Duration;
use tool_engine::adapter::python_worker::{PythonWorkerAdapter, PythonWorkerConfig, RestartPolicy};
use tool_engine::Engine;

fn main() {
    exit(run());
}

fn usage_text() -> &'static str {
    "usage: rp-agent <sub> [args] [flags]\n\
     \n\
     subcommands:\n\
     \x20 run <agent_id> --goal <text> [--input <json>] [--task-id <id>] [--agent-version <v>]\n\
     \x20   [--db <path>] [--budget <n>] [--workspace <id>] [--artifacts-dir <dir>]\n\
     \x20   [--max-tool-calls <n>] [--max-confirm-rounds <n>] [--planner auto|keyword|llm] [--rulepack-dir <dir>]\n\
     \x20   [--manifest-dirs <csv>] [--migrations-dir <dir>] [--out <path>]\n\
     \x20 def-add --agent-id <id> --version <v> --name <n> [--caps \"tool@ver,tool2\"]\n\
     \x20   [--policy <json>] [--db <path>]\n\
     \x20 def-show <agent_id> [--version <v>] [--db <path>]\n\
     \x20 run-show <run_id> [--db <path>]\n\
     \x20 spend report --workspace <id>  (existing ledger, read-only)\n\
     \x20 spend settle --workspace <id> --id <receipt> --input-tokens <n> --output-tokens <n>\n\
     \x20 run-steps <run_id> [--db <path>] [--out <path>]  (AgentRun 步骤轨迹, P7-7)\n\
     \x20 run-folds <run_id> [--db <path>] [--out <path>]  (折叠行回查, CB-1; 013 memory)\n\
     \x20 trace <id> [--db <path>] [--out <path>]  (按任一关联 ID 汇全链, P7-5)\n\
     \x20 run <agent_id> 追加: [--trace-id <id>]  (自定义链路追踪 ID)\n\
     \x20   [--caller-id <id>]  (caller 归属, MA-2 预算面; 027 caller_budget 表)\n\
     \x20   [--allow-parallel]  (并行子任务开关, 需 caller 预算面齐备才生效, D3)\n\
     \x20   [--transcript-fold]  (上下文折叠开关, 默认关, CB-1 D2 显式动作位)\n\
     \x20     [--fold-growth-tokens <n>]  (增长阈值, 缺省 12000)\n\
     \x20     [--fold-min-interval-rounds <n>]  (两次折叠最小轮距, 缺省 4)\n\
     \x20     [--fold-hot-window-rounds <n>]  (最近 N 轮永不折叠热窗, 缺省 2)\n\
     \n\
     help: rp-agent --help（stdout, exit 0）"
}

fn usage() -> i32 {
    // P9-3 帮助面统一口径：误用（无子命令/缺参/未知子命令）= usage 到
    // stderr + exit 2；显式 --help/-h = usage 到 stdout + exit 0（见 run()）。
    eprintln!("{}", usage_text());
    2
}

struct Flags {
    db: PathBuf,
    migrations_dir: PathBuf,
    goal: String,
    task_id: Option<String>,
    input: Option<serde_json::Value>,
    agent_version: Option<String>,
    budget: u64,
    workspace: String,
    artifacts_dir: Option<PathBuf>,
    max_tool_calls: usize,
    max_confirm_rounds: usize,
    rulepack_dir: PathBuf,
    manifest_dirs: Vec<PathBuf>,
    out: Option<PathBuf>,
    policy: String,
    caps: String,
    trace_id: Option<String>,
    caller_id: Option<String>,
    allow_parallel: bool,
    transcript_fold: bool,
    fold_growth_tokens: u64,
    fold_min_interval_rounds: usize,
    fold_hot_window_rounds: usize,
    planner: String,
}

fn parse_flags(args: &[String]) -> Flags {
    let mut flags = Flags {
        db: PathBuf::from("migrations/dev-p7.db"),
        migrations_dir: PathBuf::from("migrations"),
        goal: String::new(),
        task_id: None,
        input: None,
        agent_version: None,
        budget: 8000,
        workspace: "ws-default".to_string(),
        artifacts_dir: None,
        max_tool_calls: 4,
        max_confirm_rounds: 2,
        rulepack_dir: PathBuf::from("rulepacks/rip-rules"),
        manifest_dirs: vec![
            PathBuf::from("manifests/tools"),
            PathBuf::from("containerfiles/rip-tool-webresearch"),
            PathBuf::from("containerfiles/rip-tool-coreutils"),
        ],
        out: None,
        policy: "{}".to_string(),
        caps: String::new(),
        trace_id: None,
        caller_id: None,
        allow_parallel: false,
        // CB-1（D2）：折叠默认关（最严缺省）；三参数缺省 = FoldConfig::default
        // 词面（12000 / 4 / 2）。
        transcript_fold: false,
        fold_growth_tokens: 12_000,
        fold_min_interval_rounds: 4,
        fold_hot_window_rounds: 2,
        planner: "auto".to_string(),
    };
    let mut iter = args.iter();
    while let Some(flag) = iter.next() {
        let value = |iter: &mut std::slice::Iter<String>| iter.next().cloned().unwrap_or_default();
        match flag.as_str() {
            "--db" => flags.db = PathBuf::from(value(&mut iter)),
            "--migrations-dir" => flags.migrations_dir = PathBuf::from(value(&mut iter)),
            "--goal" => flags.goal = value(&mut iter),
            "--task-id" => flags.task_id = Some(value(&mut iter)),
            "--input" => {
                flags.input = serde_json::from_str(&value(&mut iter)).ok();
            }
            "--agent-version" => flags.agent_version = Some(value(&mut iter)),
            "--budget" => flags.budget = value(&mut iter).parse().unwrap_or(8000),
            "--workspace" => flags.workspace = value(&mut iter),
            "--artifacts-dir" => flags.artifacts_dir = Some(PathBuf::from(value(&mut iter))),
            "--max-tool-calls" => {
                flags.max_tool_calls = value(&mut iter).parse().unwrap_or(4);
            }
            "--max-confirm-rounds" => {
                flags.max_confirm_rounds = value(&mut iter).parse().unwrap_or(2);
            }
            "--rulepack-dir" => flags.rulepack_dir = PathBuf::from(value(&mut iter)),
            "--manifest-dirs" => {
                flags.manifest_dirs = value(&mut iter).split(',').map(PathBuf::from).collect();
            }
            "--out" => flags.out = Some(PathBuf::from(value(&mut iter))),
            "--policy" => flags.policy = value(&mut iter),
            "--caps" => flags.caps = value(&mut iter),
            "--trace-id" => flags.trace_id = Some(value(&mut iter)),
            "--caller-id" => flags.caller_id = Some(value(&mut iter)),
            "--allow-parallel" => flags.allow_parallel = true,
            // CB-1（D2）：--transcript-fold 唯一显式动作位（默认关）；三参数
            // 旗标为 FoldConfig 参数面透传（CLI 实测可达性——默认阈值面下
            // 短跑 run 恒不触发折叠，selftest_cb1 以收紧参数面实测真折）。
            "--transcript-fold" => flags.transcript_fold = true,
            "--fold-growth-tokens" => {
                flags.fold_growth_tokens = value(&mut iter).parse().unwrap_or(12_000);
            }
            "--fold-min-interval-rounds" => {
                flags.fold_min_interval_rounds = value(&mut iter).parse().unwrap_or(4);
            }
            "--planner" => flags.planner = value(&mut iter),
            "--fold-hot-window-rounds" => {
                flags.fold_hot_window_rounds = value(&mut iter).parse().unwrap_or(2);
            }
            _ => {}
        }
    }
    flags
}

/// 生产库守卫（红线：platform*.db 一律不接，开发副本/临时文件才放行）。
fn guard_db_path(db: &Path) {
    let name = db
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if name.starts_with("platform") {
        eprintln!(
            "{}",
            serde_json::json!({"code": "production_db_refused",
                   "message": "--db must be a dev copy or temp file; platform*.db is forbidden (ROADMAP §13)"})
        );
        exit(1);
    }
}

fn open_pool(db: &Path, migrations_dir: &Path) -> Pool {
    guard_db_path(db);
    let pool = Pool::open(PoolConfig {
        path: DbPath::File(db.to_path_buf()),
        readonly: false,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    })
    .unwrap_or_else(|e| {
        eprintln!("open {}: {e}", db.display());
        exit(1);
    });
    database::migrate(&pool, migrations_dir).unwrap_or_else(|e| {
        eprintln!("migrate {}: {e}", migrations_dir.display());
        exit(1);
    });
    pool
}

fn build_broker_link(flags: &Flags, pool: &Pool) -> BrokerLink {
    let cache_dir = std::env::var("RIP_DATA_DIR")
        .map(|d| PathBuf::from(d).join("runtime").join("broker-cache"))
        .unwrap_or_else(|_| BrokerCache::default_dir());
    let cache = Arc::new(BrokerCache::open(cache_dir).unwrap_or_else(|e| {
        eprintln!("open cache: {e}");
        exit(1);
    }));
    let rulepack = RulepackSource::from_dir(&flags.rulepack_dir).unwrap_or_else(|e| {
        eprintln!("rulepack: {e}");
        exit(1);
    });
    let intent_config = IntentConfig::from_dir(&flags.rulepack_dir).unwrap_or_else(|e| {
        eprintln!("intent config: {e}");
        exit(1);
    });
    let index =
        context_broker::ManifestIndex::from_dirs(&flags.manifest_dirs).unwrap_or_else(|e| {
            eprintln!("manifest index: {e}");
            exit(1);
        });
    let registry_source = RegistrySource::new(tool_registry::Registry::open(pool.clone()), index)
        .with_cache(cache.clone(), "policy-1");
    // SK-1..3（011/012 迁移）：插件知识源来自独立 RIP_PLUGIN_DB，
    // 不能从 Agent 运行库（dev-p7.db）读取；只读挂载，写面仍归 rp-plugin。
    let mut sources: Vec<Box<dyn context_broker::ContextSource>> = vec![
        Box::new(rulepack),
        Box::new(registry_source),
        Box::new(ArtifactSource::new(pool.clone())),
    ];
    let plugin_db = std::env::var_os("RIP_PLUGIN_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("migrations/dev-p6.db"));
    if plugin_db.is_file() {
        match Pool::open(PoolConfig {
            path: DbPath::File(plugin_db.clone()),
            readonly: true,
            max_connections: 1,
            busy_timeout: Duration::from_secs(5),
        }) {
            Ok(plugin_pool) => {
                for plugin_source in PluginSource::mount_all(&plugin_pool) {
                    sources.push(Box::new(plugin_source));
                }
            }
            Err(error) => eprintln!(
                "[rp-agent] plugin source unavailable ({}): {error}",
                plugin_db.display()
            ),
        }
    } else {
        eprintln!(
            "[rp-agent] plugin source DB missing: {}",
            plugin_db.display()
        );
    }
    // RIP 自有知识表单独从 platform.db 只读挂载；不能把 Agent 运行库
    // （dev-p7.db）误当成知识主库。只暴露 VERIFIED + ACTIVE 条目。
    let knowledge_db = std::env::var_os("RIP_KNOWLEDGE_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("migrations/platform.db"));
    if knowledge_db.is_file() {
        match Pool::open(PoolConfig {
            path: DbPath::File(knowledge_db.clone()),
            readonly: true,
            max_connections: 1,
            busy_timeout: Duration::from_secs(5),
        }) {
            Ok(knowledge_pool) => {
                sources.push(Box::new(CuratedKnowledgeSource::new(knowledge_pool)))
            }
            Err(error) => eprintln!(
                "[rp-agent] curated knowledge unavailable ({}): {error}",
                knowledge_db.display()
            ),
        }
    } else {
        eprintln!(
            "[rp-agent] curated knowledge DB missing: {}",
            knowledge_db.display()
        );
    }
    // RTIS 只读 Adapter（`rt` 二进制）：kit 在哪是部署事实，由 RIP_RTIS_DIR
    // 给出，**没有默认路径**（F5 C-4）。没设 = domain 未安装 = 源不激活，
    // 而不是拿一个猜的目录去试。
    match context_broker::sources::rtis::kit_dir_from_env() {
        Some(rtis_dir) => {
            // 二进制可能不在 kit 目录里（部署机 kit/rt，开发机 target/），
            // 所以用同一个解析器判断「能不能用」，别只看 kit 目录。
            if resolve_rt_bin(&rtis_dir).is_some() {
                sources.push(Box::new(RtisSource::new(rtis_dir)));
            } else {
                eprintln!(
                    "[rp-agent] RIP_RTIS_DIR={} 但没有可执行的 rt，RTIS 源未挂载",
                    rtis_dir.display()
                );
            }
        }
        None => eprintln!("[rp-agent] RIP_RTIS_DIR 未设置：RTIS 只读源不激活（domain 未安装）"),
    }
    let broker = Broker::new(
        sources,
        context_broker::BudgetPolicy::default_for(flags.budget).unwrap_or_else(|e| {
            eprintln!("policy: {e}");
            exit(1);
        }),
        intent_config.clone(),
        ManifestStore::new(pool.clone()),
        Some(audit_engine::AuditEngine::new(pool.clone())),
    )
    .with_cache(cache)
    .with_evidence_store(resource_engine::sqlite::SqliteResourceRepository::new(
        pool.clone(),
    ));
    BrokerLink::new(broker).with_max_confirm_rounds(flags.max_confirm_rounds)
}

/// 解析 capability refs 文本（`tool@ver,tool2`；无 @ 即 current）。
fn parse_caps(caps: &str) -> Result<Vec<domain::CapabilityRef>, String> {
    caps.split(',')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| {
            if let Some((tool, ver)) = s.split_once('@') {
                domain::CapabilityRef::try_new(tool.trim(), Some(ver.trim().to_string()))
                    .map_err(|e| e.to_string())
            } else {
                domain::CapabilityRef::try_new(s, None).map_err(|e| e.to_string())
            }
        })
        .collect()
}

/// 按 tool id 从 Manifest 目录解析 python_worker runtime 块（文件面登记件，
/// tool 表不存 runtime 块；argv 固定清单不经 shell）。
fn resolve_python_worker(
    manifest_dirs: &[PathBuf],
    tool_id: &str,
) -> Result<PythonWorkerAdapter, String> {
    for dir in manifest_dirs {
        let entries = match std::fs::read_dir(dir) {
            Ok(e) => e,
            Err(_) => continue,
        };
        let mut paths: Vec<PathBuf> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().map(|x| x == "json").unwrap_or(false))
            .collect();
        paths.sort();
        for path in paths {
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
                continue;
            };
            if value.get("id").and_then(|v| v.as_str()) != Some(tool_id) {
                continue;
            }
            let runtime = value
                .get("runtime")
                .ok_or_else(|| format!("manifest {tool_id} has no runtime block"))?;
            let rtype = runtime.get("type").and_then(|v| v.as_str()).unwrap_or("");
            if rtype != "python_worker" {
                return Err(format!(
                    "tool {tool_id} runtime type {rtype:?} is not python_worker; rp-agent CLI 基线仅承载 python_worker（P7-2）"
                ));
            }
            let worker_name = runtime
                .get("worker_name")
                .and_then(|v| v.as_str())
                .unwrap_or("rip-cli-worker")
                .to_string();
            let command: Vec<String> = runtime
                .get("command")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            if command.is_empty() {
                return Err(format!("manifest {tool_id} runtime.command is empty"));
            }
            // repo:// 前缀落到仓库根（本 CLI 约定从仓库根运行，即 CWD）。
            let working_dir = std::env::current_dir().ok();
            // RT-2 additive：runtime.venv 声明块在场时构造 VenvConfig 注入
            // （RT-2 ADR D5 同 dispatch.rs build_python_adapter 口径）。
            let venv_config = match runtime.get("venv") {
                Some(v) if !v.is_null() => Some(
                    serde_json::from_value::<tool_engine::venv::VenvConfig>(v.clone())
                        .map_err(|e| format!("manifest {tool_id} runtime.venv invalid: {e}"))?,
                ),
                _ => None,
            };
            // D4：runtime.env 声明块 → extra_env（validator 已拒 LD_*；此前面
            // 为空实现导致 Manifest env 静默丢弃，修复对齐声明/派发面）。
            let extra_env: Vec<(String, String)> = match runtime.get("env") {
                Some(v) => v
                    .as_object()
                    .map(|o| {
                        o.iter()
                            .filter_map(|(k, val)| val.as_str().map(|s| (k.clone(), s.to_string())))
                            .collect()
                    })
                    .unwrap_or_default(),
                None => Vec::new(),
            };
            return Ok(PythonWorkerAdapter::new(PythonWorkerConfig {
                worker_name,
                command,
                working_dir,
                restart: RestartPolicy::Pooled,
                extra_env,
                inherit_environment: true,
                handshake_timeout: Duration::from_secs(10),
                venv_config,
                venv_identity: None,
            }));
        }
    }
    Err(format!(
        "manifest for {tool_id} not found in {:?}（--manifest-dirs 可覆盖）",
        manifest_dirs
    ))
}

fn spend_command(args: &[String]) -> i32 {
    use agent_engine::spend::{Meter, Usage};
    let Some((action, flags)) = args.split_first() else {
        return usage();
    };
    let required: &[&str] = match action.as_str() {
        "report" => &["--workspace"],
        "settle" => &["--workspace", "--id", "--input-tokens", "--output-tokens"],
        _ => return usage(),
    };
    let mut fields = std::collections::HashMap::new();
    for pair in flags.chunks(2) {
        let [name, value] = pair else { return usage() };
        if !required.contains(&name.as_str())
            || value.trim().is_empty()
            || value.starts_with("--")
            || fields.insert(name.as_str(), value.as_str()).is_some()
        {
            return usage();
        }
    }
    if fields.len() != required.len() {
        return usage();
    }
    let workspace = fields["--workspace"];
    let result = if action == "report" {
        Meter::existing_from_env(true).and_then(|meter| {
            serde_json::to_value(meter.statement(workspace)?).map_err(|e| e.to_string())
        })
    } else {
        let id = fields["--id"];
        let (Ok(input), Ok(output)) = (
            fields["--input-tokens"].parse(),
            fields["--output-tokens"].parse(),
        ) else {
            return usage();
        };
        Meter::existing_from_env(false).and_then(|meter| {
            let cost = meter.settle(workspace, id, Usage { input, output })?;
            Ok(serde_json::json!({"workspace": workspace, "id": id, "charged_micros": cost}))
        })
    };
    match result {
        Ok(value) => {
            println!("{value}");
            0
        }
        Err(error) => {
            eprintln!("spend: {error}");
            1
        }
    }
}

fn run() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{}", usage_text());
        return 0;
    }
    let Some(sub) = args.first().cloned() else {
        return usage();
    };
    if sub == "spend" {
        return spend_command(&args[1..]);
    }
    let flags = parse_flags(&args[1..]);
    match sub.as_str() {
        "def-add" => {
            let Some(agent_id) = flag_value(&args[1..], "--agent-id") else {
                eprintln!("def-add requires --agent-id");
                return usage();
            };
            let Some(version) = flag_value(&args[1..], "--version") else {
                eprintln!("def-add requires --version");
                return usage();
            };
            let Some(name) = flag_value(&args[1..], "--name") else {
                eprintln!("def-add requires --name");
                return usage();
            };
            let pool = open_pool(&flags.db, &flags.migrations_dir);
            let store = AgentStore::open(pool.clone(), tool_registry::Registry::open(pool));
            let refs = match parse_caps(&flags.caps) {
                Ok(refs) => refs,
                Err(e) => {
                    eprintln!("caps parse: {e}");
                    return 1;
                }
            };
            let agent_id_newtype = match domain::AgentId::try_new(agent_id.clone()) {
                Ok(id) => id,
                Err(e) => {
                    eprintln!("agent id invalid: {e}");
                    return 1;
                }
            };
            let definition = match domain::AgentDefinition::try_new(
                agent_id_newtype,
                version.clone(),
                flags.policy.clone(),
                refs,
            ) {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("definition invalid: {e}");
                    return 1;
                }
            };
            match store.register_definition(&definition, &name) {
                Ok(()) => {
                    println!(
                        "{}",
                        serde_json::json!({
                            "command": "def-add",
                            "agent_id": agent_id,
                            "version": version,
                            "name": name,
                            "capability_refs": flags.caps,
                            "db": flags.db.display().to_string(),
                        })
                    );
                    0
                }
                Err(e) => {
                    eprintln!("def-add rejected: {e}");
                    1
                }
            }
        }
        "def-show" => {
            let agent_id = args.iter().skip(1).find(|a| !a.starts_with("--")).cloned();
            let Some(agent_id) = agent_id else {
                eprintln!("def-show requires <agent_id>");
                return usage();
            };
            let pool = open_pool(&flags.db, &flags.migrations_dir);
            let store = AgentStore::open(pool.clone(), tool_registry::Registry::open(pool));
            let stored = match flag_value(&args[1..], "--version") {
                Some(v) => store.definition(&agent_id, &v),
                None => store.latest_definition(&agent_id),
            };
            match stored {
                Ok(Some(s)) => {
                    println!(
                        "{}",
                        serde_json::json!({
                            "agent_id": s.definition.agent_id().as_str(),
                            "version": s.definition.version(),
                            "name": s.name,
                            "context_policy": s.definition.context_policy(),
                            "capability_refs": s.definition.capability_refs().iter().map(|r| {
                                serde_json::json!({"tool_id": r.tool_id(), "version": r.version()})
                            }).collect::<Vec<_>>(),
                            "created_at": s.created_at,
                            "updated_at": s.updated_at,
                        })
                    );
                    0
                }
                Ok(None) => {
                    eprintln!("definition {agent_id} not found");
                    1
                }
                Err(e) => {
                    eprintln!("def-show failed: {e}");
                    1
                }
            }
        }
        "run-show" => {
            let run_id = args.iter().skip(1).find(|a| !a.starts_with("--")).cloned();
            let Some(run_id) = run_id else {
                eprintln!("run-show requires <run_id>");
                return usage();
            };
            let pool = open_pool(&flags.db, &flags.migrations_dir);
            let store = AgentStore::open(pool.clone(), tool_registry::Registry::open(pool));
            match store.run(&run_id) {
                Ok(Some(s)) => {
                    println!(
                        "{}",
                        serde_json::json!({
                            "run_id": s.run.run_id().as_str(),
                            "task_id": s.run.task_id(),
                            "agent_id": s.run.agent_id().as_str(),
                            "agent_version": s.run.agent_version(),
                            "state": s.run.state().as_str(),
                            "trace_id": s.trace_id,
                            "memory_refs": s.run.memory_refs(),
                            "created_at": s.created_at,
                            "started_at": s.started_at,
                            "finished_at": s.finished_at,
                        })
                    );
                    0
                }
                Ok(None) => {
                    eprintln!("run {run_id} not found");
                    1
                }
                Err(e) => {
                    eprintln!("run-show failed: {e}");
                    1
                }
            }
        }
        // P7-7 AgentRun/step 轨迹读取面：复用 RunStateStore::steps（014
        // agent_run_step 持久化轨迹权威面）输出全量步骤 JSON（seq 升序，
        // 含入参快照与登记三 ID），CLI 与 HTTP（/api/agent-runs?id=）同一
        // 读取面口径；run 不存在 exit 1，零步骤 run 如实输出空数组。
        "run-steps" => {
            let run_id = args.iter().skip(1).find(|a| !a.starts_with("--")).cloned();
            let Some(run_id) = run_id else {
                eprintln!("run-steps requires <run_id>");
                return usage();
            };
            let pool = open_pool(&flags.db, &flags.migrations_dir);
            let state_store = agent_engine::state::RunStateStore::new(pool.clone());
            match state_store.run_state(&run_id) {
                Ok(Some(_)) => {}
                Ok(None) => {
                    eprintln!(
                        "{}",
                        serde_json::json!({"code": "run_not_found", "message": format!("run {run_id} not found")})
                    );
                    return 1;
                }
                Err(e) => {
                    eprintln!("run-steps failed: {e}");
                    return 1;
                }
            }
            let steps = state_store.steps(&run_id).unwrap_or_else(|e| {
                eprintln!("run-steps failed: {e}");
                exit(1);
            });
            let payload = serde_json::json!({
                "command": "run-steps",
                "run_id": run_id,
                "steps_count": steps.len(),
                "steps": steps
                    .iter()
                    .map(|s| {
                        serde_json::json!({
                            "seq": s.seq,
                            "round": s.round,
                            "tool_id": s.record.tool_id,
                            "tool_version": s.record.tool_version,
                            "tool_run_id": s.record.tool_run_id,
                            "status": s.record.status,
                            "artifact_id": s.record.artifact_id,
                            "evidence_id": s.record.evidence_id,
                            "content_hash": s.record.content_hash,
                            "summary": s.record.summary,
                            "error": s.record.error,
                            "elapsed_ms": s.record.elapsed_ms,
                            "input": s.input_json,
                        })
                    })
                    .collect::<Vec<_>>(),
                "db": flags.db.display().to_string(),
            });
            let text = payload.to_string();
            println!("{text}");
            if let Some(out) = &flags.out {
                if let Err(e) = std::fs::write(out, &text) {
                    eprintln!("write steps {}: {e}", out.display());
                }
            }
            0
        }
        // P7-5 统一只读关联查询：按任一关联 ID 汇任务/意图/上下文/工具/
        // 证据/审计全链（agent_engine::trace::trace_query，只读 SELECT）。
        "trace" => {
            let query_id = args.iter().skip(1).find(|a| !a.starts_with("--")).cloned();
            let Some(query_id) = query_id else {
                eprintln!(
                    "trace requires <id>（六 ID 之一：trace_id/task_id/agent_run_id/tool_run_id/artifact_id/evidence_id）"
                );
                return usage();
            };
            let pool = open_pool(&flags.db, &flags.migrations_dir);
            match agent_engine::trace::trace_query(
                &pool,
                &query_id,
                agent_engine::trace::DEFAULT_SECTION_LIMIT,
            ) {
                Ok(chain) => {
                    if chain.trace_ids.is_empty() {
                        eprintln!(
                            "{}",
                            serde_json::json!({"code": "trace_not_found",
                                   "message": format!("{query_id} 未解析到任何 trace_id（六 ID 方向均未命中；015 之前落库行 trace_id 为 NULL 不参与关联）")})
                        );
                        return 1;
                    }
                    let text = agent_engine::trace::chain_to_json(&chain).to_string();
                    println!("{text}");
                    if let Some(out) = &flags.out {
                        if let Err(e) = std::fs::write(out, &text) {
                            eprintln!("write chain {}: {e}", out.display());
                        }
                    }
                    0
                }
                Err(e) => {
                    eprintln!("trace query failed: {e}");
                    1
                }
            }
        }
        // CB-1（D1）折叠行回查面：TaskMemoryStore::list_by_run 读 013
        // agent_task_memory，过滤 `transcript-fold:` 词形折叠行（确定性摘要
        // 自别词形），memory_id/round/summary digest/lifecycle 逐字段透出。
        // run 不存在 exit 1；零折叠 run 如实输出空数组（run-steps 先例口径）。
        "run-folds" => {
            let run_id = args.iter().skip(1).find(|a| !a.starts_with("--")).cloned();
            let Some(run_id) = run_id else {
                eprintln!("run-folds requires <run_id>");
                return usage();
            };
            let pool = open_pool(&flags.db, &flags.migrations_dir);
            let state_store = agent_engine::state::RunStateStore::new(pool.clone());
            match state_store.run_state(&run_id) {
                Ok(Some(_)) => {}
                Ok(None) => {
                    eprintln!(
                        "{}",
                        serde_json::json!({"code": "run_not_found", "message": format!("run {run_id} not found")})
                    );
                    return 1;
                }
                Err(e) => {
                    eprintln!("run-folds failed: {e}");
                    return 1;
                }
            }
            let task_memory = agent_engine::memory::TaskMemoryStore::new(pool.clone());
            let rows = task_memory.list_by_run(&run_id).unwrap_or_else(|e| {
                eprintln!("run-folds failed: {e}");
                exit(1);
            });
            let folds = rows
                .iter()
                .filter(|r| r.entry.summary().starts_with(agent_engine::agent_loop::FOLD_SUMMARY_PREFIX))
                .map(|r| {
                    let payload: serde_json::Value =
                        serde_json::from_str(r.entry.content_json()).unwrap_or(serde_json::Value::Null);
                    serde_json::json!({
                        "memory_id": r.entry.memory_id(),
                        "round": r.entry.round(),
                        "rounds": payload.get("rounds").cloned().unwrap_or(serde_json::Value::Null),
                        "steps_folded": payload.get("steps_folded").cloned().unwrap_or(serde_json::Value::Null),
                        "est_before": payload.get("est_before").cloned().unwrap_or(serde_json::Value::Null),
                        "est_after": payload.get("est_after").cloned().unwrap_or(serde_json::Value::Null),
                        "digest": payload.get("digest").cloned().unwrap_or(serde_json::Value::Null),
                        "summary": r.entry.summary(),
                        "lifecycle": r.entry.lifecycle().as_str(),
                        "created_at": r.created_at,
                    })
                })
                .collect::<Vec<_>>();
            let payload = serde_json::json!({
                "command": "run-folds",
                "run_id": run_id,
                "folds_count": folds.len(),
                "folds": folds,
                "db": flags.db.display().to_string(),
            });
            let text = payload.to_string();
            println!("{text}");
            if let Some(out) = &flags.out {
                if let Err(e) = std::fs::write(out, &text) {
                    eprintln!("write folds {}: {e}", out.display());
                }
            }
            0
        }
        "run" => {
            let agent_id = args.iter().skip(1).find(|a| !a.starts_with("--")).cloned();
            let Some(agent_id) = agent_id else {
                eprintln!("run requires <agent_id>");
                return usage();
            };
            if flags.goal.trim().is_empty() {
                eprintln!("run requires --goal");
                return usage();
            }
            let pool = open_pool(&flags.db, &flags.migrations_dir);
            let registry = tool_registry::Registry::open(pool.clone());
            let store = AgentStore::open(pool.clone(), registry.clone());
            // 先解析定义，确定目标工具清单（驱动面按绑定首工具组装）。
            let stored = match &flags.agent_version {
                Some(v) => store.definition(&agent_id, v),
                None => store.latest_definition(&agent_id),
            }
            .unwrap_or_else(|e| {
                eprintln!("definition lookup: {e}");
                exit(1);
            })
            .unwrap_or_else(|| {
                eprintln!("definition {agent_id} not found");
                exit(1);
            });
            let Some(first_tool) = stored
                .definition
                .capability_refs()
                .first()
                .map(|r| r.tool_id().to_string())
            else {
                eprintln!("definition {agent_id} has empty capability_refs");
                return 1;
            };
            let adapter =
                resolve_python_worker(&flags.manifest_dirs, &first_tool).unwrap_or_else(|e| {
                    eprintln!("python worker resolve: {e}");
                    exit(1);
                });
            let engine = Engine::open(pool.clone(), registry);
            let tool_link = ToolLink::new(engine, Box::new(PythonWorkerDriver { adapter }));
            let broker_link = build_broker_link(&flags, &pool);
            let evidence = match &flags.artifacts_dir {
                Some(dir) => EvidenceRegistrar::new(pool.clone()).with_artifacts_dir(dir.clone()),
                None => EvidenceRegistrar::new(pool.clone()),
            };
            let audit = Some(audit_engine::AuditEngine::new(pool.clone()));
            // MA-2（D7）帽值解析点：caller_budget 表启动一次性读入内存映射
            // （引擎不直查配置表）。读取失败降级串行并记一次 warn
            // （rp_server.py:236-239 降级告警先例同源），不炸 run。
            let caller_budgets = match agent_engine::control::load_caller_budgets(&pool) {
                Ok(map) => map,
                Err(e) => {
                    eprintln!(
                        "{}",
                        serde_json::json!({"warning": "caller_budget load failed; parallel disabled (serial fallback)",
                                           "error": e.to_string()})
                    );
                    std::collections::HashMap::new()
                }
            };
            let loop_ = agent_engine::agent_loop::AgentLoop::new(
                store,
                broker_link,
                tool_link,
                evidence,
                audit,
                LoopConfig {
                    workspace_id: flags.workspace.clone(),
                    max_tool_calls: flags.max_tool_calls,
                    // P5 钉定：规划器身份取「真正装配的实现名/用户选的模式」，
                    // 不是把 CLI 参数原样抄一遍——两者一起才说明这次是谁在规划。
                    planner_identity: format!(
                        "{}/{}",
                        planner_impl_name(&flags.planner),
                        flags.planner
                    ),
                    execution_mode: "host".to_string(),
                    runtime_identity: Some(format!(
                        "rip-agent/{} rustc-{}",
                        env!("CARGO_PKG_VERSION"),
                        option_env!("RUSTC_VERSION").unwrap_or("unknown")
                    )),
                    ..LoopConfig::default()
                },
            )
            .with_control(agent_engine::control::RunControlConfig {
                allow_parallel_subtasks: flags.allow_parallel,
                // CB-1（D2）：折叠参数面（enabled 随 --transcript-fold；缺省
                // 全关 = 既有 run 行为零变化）。折叠行落库面仅在显式开启时
                // 挂接（不隐式开启步骤三类记忆，with_memory 语义隔离）。
                fold: agent_engine::control::FoldConfig {
                    enabled: flags.transcript_fold,
                    fold_growth_tokens: flags.fold_growth_tokens,
                    fold_min_interval_rounds: flags.fold_min_interval_rounds,
                    fold_hot_window_rounds: flags.fold_hot_window_rounds,
                },
                caller_budgets,
                ..agent_engine::control::RunControlConfig::default()
            });
            // CB-1（D1/S5）：--transcript-fold 开启时挂折叠行落库面（013
            // agent_task_memory）；落库失败降级 warning 不炸 run（引擎内
            // 降级先例同款）。默认关路径零挂接 = 既有 CLI 行为零变化。
            let loop_ = if flags.transcript_fold {
                loop_.with_fold_memory(agent_engine::memory::TaskMemoryStore::new(pool.clone()))
            } else {
                loop_
            };
            let confirmer = FirstFamilyConfirmer::new(
                context_broker::IntentConfig::from_dir(&flags.rulepack_dir).unwrap_or_else(|e| {
                    eprintln!("intent config: {e}");
                    exit(1);
                }),
            );
            let planner: Box<dyn agent_engine::Planner> =
                match agent_engine::build_planner(&flags.planner) {
                    Ok(planner) => planner,
                    Err(error) => {
                        eprintln!("planner configuration failed: {error}");
                        return 2;
                    }
                };
            let mut request = RunRequest {
                agent_id,
                agent_version: flags.agent_version.clone(),
                goal: flags.goal.clone(),
                task_id: flags.task_id.clone(),
                trace_id: flags.trace_id.clone(),
                run_id: None,
                input: flags.input.clone(),
                caller_id: flags.caller_id.clone(),
                planner,
                confirmer: Box::new(confirmer),
            };
            match loop_.run(&mut request) {
                Ok(report) => {
                    let text = serde_json::to_string(&report).unwrap_or_default();
                    println!("{text}");
                    if let Some(out) = &flags.out {
                        if let Err(e) = std::fs::write(out, &text) {
                            eprintln!("write report {}: {e}", out.display());
                        }
                    }
                    if report.state == "SUCCEEDED" {
                        0
                    } else {
                        1
                    }
                }
                Err(e) => {
                    eprintln!("run failed: {e}");
                    1
                }
            }
        }
        _ => usage(),
    }
}

/// 规划器实现名（P5 钉定面：身份必须指向真实跑起来的实现，而不是 CLI 词）。
fn planner_impl_name(mode: &str) -> &'static str {
    match mode {
        // auto 在装配阶段解析成 llm 或 keyword；这里只标注 auto 模式本身，
        // 具体实现由 loop 侧按实际装配填写（本函数只处理显式模式）。
        "llm" => "LlmPlanner",
        "keyword" => "KeywordSearchPlanner",
        _ => "AutoPlanner",
    }
}

fn flag_value(raw: &[String], flag: &str) -> Option<String> {
    raw.iter()
        .position(|a| a == flag)
        .and_then(|i| raw.get(i + 1))
        .cloned()
}

#[cfg(test)]
mod planner_flag_tests {
    use super::parse_flags;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn planner_defaults_to_auto_for_backward_compatibility() {
        let flags = parse_flags(&args(&[]));
        assert_eq!(flags.planner, "auto");
    }

    #[test]
    fn planner_mode_is_explicitly_selectable() {
        for mode in ["auto", "keyword", "llm"] {
            let flags = parse_flags(&args(&["--planner", mode]));
            assert_eq!(flags.planner, mode);
        }
    }
}
