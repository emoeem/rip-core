//! rp-report：研究报告生成与台账读面（rip_platform PG）。
//!
//! 存在理由：`intel-db::report_repo` 的 `load_report` / `list_reports_by_task`
//! 此前只被测试与 maintenance 调用，**没有任何 CLI 或 API 能把一份已存的
//! 报告读回来**。报告是 P6 研究链路的终点产物（task → 计划 → 执行 → 证据
//! → 报告），落库了却看不见，等于链路在最后一跳断掉。
//!
//! `generate` 只投影已完成的 P5 计划和原始 Evidence，不重跑 Provider，也不
//! 把验证项伪装成 Finding。Artifact 由 Tool Engine 登记；Report IR v1 由
//! report-engine 校验后再写入 PG。读面仍按需取正文，列表不携带全量 IR。
//!
//! 运行配置 RP_PG_DSN。exit: ok=0，运行失败=1，用法错误=2。

use intel_db::report_repo::{list_reports_by_task, load_report};
use intel_db::{open_pool, PgConfig};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::time::Duration;
use verification_engine::report::{build_plan_report, EvidenceArtifactRef};
use verification_engine::store::PlanStore;

fn usage_text() -> &'static str {
    "usage: rp-report <command> [flags]

commands:
  list [--task TASK_ID] [--limit N] [--workspace WS]
       列出报告台账（不 task 时按创建时间倒序跨任务；不携带 report_ir）。
  show --report REPORT_ID
       读单份报告（含 report_ir 与 format_exports 导出台账）。
  evaluate --report REPORT_ID
       自动检查 Report IR 完整性；无独立真值或校准来源评估时保持 INCOMPLETE。
  tasks [--limit N]
       列研究任务台账（report_count / latest_report_id / workspace）。
  generate --plan PLAN_ID
       将已完成的 P5 计划和 Evidence 投影为 Report IR v1 并落库。

报告生成同时要求 RP_DB_PATH、RP_EVIDENCE_ARTIFACTS_DIR（可选）和 RP_PG_DSN；
缺省 Artifact 根为仓库 rip-data/artifacts。不会猜测数据库地址。

exit: success=0, operational failure=1, usage error=2
help: rp-report --help"
}

fn usage() -> ! {
    eprintln!("{}", usage_text());
    std::process::exit(2);
}

fn help_only() -> ! {
    println!("{}", usage_text());
    std::process::exit(0);
}

struct Args {
    command: String,
    flags: std::collections::HashMap<String, String>,
}

fn parse_args() -> Args {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.iter().any(|arg| arg == "--help" || arg == "-h") {
        help_only();
    }
    let Some(command) = argv.first() else { usage() };
    let mut flags = std::collections::HashMap::new();
    let mut i = 1;
    while i < argv.len() {
        let flag = argv[i].as_str();
        if !flag.starts_with("--") {
            usage();
        }
        let Some(value) = argv.get(i + 1) else {
            usage()
        };
        if value.starts_with("--") {
            usage();
        }
        if flags.insert(flag.to_string(), value.to_string()).is_some() {
            usage();
        }
        i += 2;
    }
    Args {
        command: command.clone(),
        flags,
    }
}

fn die(code: &str, message: &str) -> ! {
    println!("{}", json!({"ok": false, "code": code, "message": message}));
    std::process::exit(1);
}

fn opt(args: &Args, name: &str) -> Option<String> {
    args.flags.get(name).cloned()
}

/// 分页上限：报告台账是运维读面，500 足够覆盖一次审计；超出截断并如实回报。
fn limit_of(args: &Args, default: u32) -> u32 {
    match opt(args, "--limit") {
        None => default,
        Some(raw) => match raw.trim().parse::<u32>() {
            Ok(value) if (1..=500).contains(&value) => value,
            _ => die(
                "bad_limit",
                &format!("--limit must be an integer in 1..=500, got {raw:?}"),
            ),
        },
    }
}

/// 台账摘要：只挑审阅需要的字段，不把 report_ir 塞进列表。
fn summary(report: &intel_db::report_repo::StoredReport) -> Value {
    let ir = &report.report_ir;
    let findings = ir
        .get("findings")
        .and_then(Value::as_array)
        .map(|items| items.len() as u64);
    json!({
        "report_id": report.report_id,
        "task_id": report.task_id,
        "created_at": report.created_at,
        "title": ir.get("title").cloned().unwrap_or(Value::Null),
        "tag": ir.get("tag").cloned().unwrap_or(Value::Null),
        "schema": ir.get("schema").cloned().unwrap_or(Value::Null),
        "finding_count": findings,
        "format_exports": report.format_exports.as_object().map(|map| map.keys().cloned().collect::<Vec<_>>()).unwrap_or_default(),
    })
}

fn open() -> intel_db::PgPool {
    // 无隐式默认：缺 DSN 就停，避免把「这台机器 5432 上的某个库」当成正式库读。
    if std::env::var("RP_PG_DSN")
        .map(|value| value.trim().is_empty())
        .unwrap_or(true)
    {
        die(
            "pg_dsn_missing",
            "RP_PG_DSN is required: reports live in an explicitly named graph database",
        );
    }
    open_pool(&PgConfig::default()).unwrap_or_else(|error| {
        die(
            "pg_connect_failed",
            &format!("cannot open the report database: {error}"),
        )
    })
}

fn valid_plan_id(value: &str) -> bool {
    value.strip_prefix("vp-").is_some_and(|tail| {
        !tail.is_empty()
            && tail.len() <= 128
            && tail
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    })
}

fn valid_report_id(value: &str) -> bool {
    value.strip_prefix("rep-").is_some_and(|tail| {
        !tail.is_empty()
            && tail.len() <= 120
            && tail
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._:-".contains(&byte))
    })
}

fn open_research_store() -> (database::Pool, PlanStore) {
    let path = std::env::var("RP_DB_PATH")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| {
            die(
                "db_path_missing",
                "RP_DB_PATH is required: report generation must read the explicit P5 operations database",
            )
        });
    let db_path = PathBuf::from(&path);
    if !db_path.is_file() {
        die(
            "db_path_unavailable",
            &format!("RP_DB_PATH is not an existing database file: {path}"),
        );
    }
    let pool = database::Pool::open(database::PoolConfig {
        path: database::DbPath::File(db_path),
        readonly: false,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    })
    .unwrap_or_else(|error| die("research_db_open_failed", &error.to_string()));
    let migrations = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
    database::migrate(&pool, &migrations)
        .unwrap_or_else(|error| die("research_db_migrate_failed", &error.to_string()));
    let store = PlanStore::new(pool.clone());
    (pool, store)
}

fn generated_report_id(
    plan_id: &str,
    items: &[verification_engine::store::PlanItemRecord],
    evidence: &[verification_engine::store::EvidenceRecord],
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(plan_id.as_bytes());
    for item in items {
        hasher.update([0]);
        hasher.update(item.item_id.as_bytes());
        hasher.update([0]);
        hasher.update(
            item.result_status
                .as_deref()
                .unwrap_or("NOT_TESTED")
                .as_bytes(),
        );
        hasher.update([0]);
        hasher.update(item.result_reason.as_deref().unwrap_or_default().as_bytes());
    }
    for record in evidence {
        hasher.update([0]);
        hasher.update(record.evidence_id.as_bytes());
        hasher.update([0]);
        hasher.update(record.content_hash.as_bytes());
    }
    let digest = format!("{:x}", hasher.finalize());
    format!("rep-{}", &digest[..40])
}

fn generate_report(args: &Args) {
    let plan_id = opt(args, "--plan").unwrap_or_else(|| usage());
    if !valid_plan_id(&plan_id) {
        die("bad_plan_id", &format!("invalid P5 plan ID: {plan_id:?}"));
    }
    if std::env::var("RP_PG_DSN")
        .map(|value| value.trim().is_empty())
        .unwrap_or(true)
    {
        die(
            "pg_dsn_missing",
            "RP_PG_DSN is required to persist the generated report",
        );
    }
    let (ops_pool, store) = open_research_store();
    let plan = match store.get_plan(&plan_id) {
        Ok(Some(plan)) => plan,
        Ok(None) => die("plan_not_found", &plan_id),
        Err(error) => die("plan_read_failed", &error.to_string()),
    };
    if plan.status != "completed" {
        die(
            "plan_not_completed",
            &format!(
                "plan {plan_id} has status {}; report generation requires completed",
                plan.status
            ),
        );
    }
    let task_id = plan
        .task_ref
        .as_deref()
        .filter(|task| !task.trim().is_empty())
        .unwrap_or_else(|| die("task_ref_missing", "completed plan has no task_ref"));
    let items = store
        .list_items(&plan_id)
        .unwrap_or_else(|error| die("plan_items_read_failed", &error.to_string()));
    let evidence = store
        .list_evidence_by_plan(&plan_id)
        .unwrap_or_else(|error| die("evidence_read_failed", &error.to_string()));
    if items.is_empty() || evidence.is_empty() {
        die(
            "report_inputs_incomplete",
            "report generation requires at least one plan item and one P5 Evidence record",
        );
    }
    for record in &evidence {
        if record.tool_run_id.is_none() || record.trace_id.is_none() {
            die(
                "evidence_provenance_missing",
                &format!(
                    "Evidence {} lacks a ToolRun or Trace ID and cannot satisfy Report IR v1",
                    record.evidence_id
                ),
            );
        }
        if serde_json::from_str::<Value>(&record.payload_json).is_err() {
            die(
                "evidence_payload_invalid",
                &format!("Evidence {} payload is not valid JSON", record.evidence_id),
            );
        }
    }

    let pg_pool = open();
    let mut pg_conn = pg_pool
        .get()
        .unwrap_or_else(|error| die("task_workspace_check_failed", &error.to_string()));
    let existing_workspace: Option<String> = pg_conn
        .query_opt(
            "SELECT workspace_id FROM research_tasks WHERE task_id = $1",
            &[&task_id],
        )
        .unwrap_or_else(|error| die("task_workspace_check_failed", &error.to_string()))
        .map(|row| row.get(0));
    if let Some(workspace) = existing_workspace.as_deref() {
        if workspace != plan.workspace_id {
            die(
                "task_workspace_conflict",
                &format!(
                    "task {task_id} belongs to workspace {workspace}, not {}",
                    plan.workspace_id
                ),
            );
        }
    }

    let artifacts_root = std::env::var_os("RP_EVIDENCE_ARTIFACTS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../rip-data/artifacts")
        });
    let mut artifact_refs = Vec::with_capacity(evidence.len());
    for record in &evidence {
        let run_id = record
            .tool_run_id
            .as_deref()
            .unwrap_or_else(|| die("evidence_provenance_missing", &record.evidence_id));
        let trace_id = record
            .trace_id
            .as_deref()
            .unwrap_or_else(|| die("evidence_provenance_missing", &record.evidence_id));
        let artifact = tool_engine::derived_artifact::register_evidence_snapshot(
            &ops_pool,
            &artifacts_root,
            run_id,
            trace_id,
            &record.evidence_id,
            record.payload_json.as_bytes(),
            &record.content_hash,
        )
        .unwrap_or_else(|error| die("artifact_registration_failed", &error));
        artifact_refs.push(EvidenceArtifactRef {
            evidence_id: record.evidence_id.clone(),
            artifact_id: artifact.artifact_id,
            tool_run_id: run_id.to_owned(),
            trace_id: trace_id.to_owned(),
            uri: artifact.uri,
            content_hash: artifact.sha256,
            evidence_type: record.evidence_type.clone(),
            item_id: record.item_id.clone(),
        });
    }

    let report_id = generated_report_id(&plan_id, &items, &evidence);
    let report_ir = build_plan_report(
        &report_id,
        &plan.updated_at,
        task_id,
        &plan,
        &items,
        &evidence,
        &artifact_refs,
    )
    .unwrap_or_else(|error| die("report_build_failed", &error));
    report_engine::validate_ir(&report_ir).unwrap_or_else(|error| die("report_ir_invalid", &error));
    let stored = intel_db::report_repo::store_report(
        &pg_pool,
        &intel_db::report_repo::StoreReportInput {
            task_id: task_id.to_owned(),
            report_ir,
        },
    )
    .unwrap_or_else(|error| die("report_store_failed", &error.to_string()));
    let ingestion =
        intel_db::maintenance::ingest_report(&pg_pool, &stored.report_id, &plan.workspace_id)
            .unwrap_or_else(|error| die("report_task_link_failed", &error.to_string()));
    println!(
        "{}",
        json!({
            "ok": true,
            "command": "generate",
            "report_id": stored.report_id,
            "task_id": stored.task_id,
            "plan_id": plan_id,
            "created_at": stored.created_at,
            "evidence_count": artifact_refs.len(),
            "task_linked": true,
            "findings": ingestion.findings_seen,
            "evaluation_status": "INCOMPLETE",
        })
    );
}

fn main() {
    let args = parse_args();
    match args.command.as_str() {
        "list" => {
            let limit = limit_of(&args, 50);
            let pool = open();
            let mut conn = match pool.get() {
                Ok(conn) => conn,
                Err(error) => die("pg_connect_failed", &error.to_string()),
            };
            match opt(&args, "--task") {
                Some(task_id) => {
                    let rows = match list_reports_by_task(&pool, &task_id) {
                        Ok(rows) => rows,
                        Err(error) => die("report_list_failed", &error.to_string()),
                    };
                    let total = rows.len();
                    let items: Vec<Value> = rows.iter().take(limit as usize).map(summary).collect();
                    println!(
                        "{}",
                        json!({"ok": true, "command": "list", "task_id": task_id,
                               "total": total, "returned": items.len(), "limit": limit,
                               "items": items})
                    );
                }
                None => {
                    let workspace = opt(&args, "--workspace");
                    // 跨任务列表走一条聚合查询：report_repo 只有按 task 的读面，
                    // 运维要的是「最近落了哪些报告」，先知道 task 才能读等于不会用。
                    // 摘要只在 SQL 侧取，不把 report_ir 整块拉进内存。
                    match conn.query(
                        "SELECT r.report_id, r.task_id, r.created_at::text, \
                                r.report_ir->>'title', r.report_ir->>'tag', r.report_ir->>'schema', \
                                jsonb_array_length(COALESCE(r.report_ir->'findings', '[]'::jsonb)), \
                                COALESCE((SELECT array_agg(k ORDER BY k) \
                                          FROM jsonb_object_keys(r.format_exports) AS k), '{}') \
                         FROM reports r \
                         WHERE ($1::text IS NULL OR EXISTS ( \
                                 SELECT 1 FROM research_tasks t \
                                 WHERE t.task_id = r.task_id AND t.workspace_id = $1)) \
                         ORDER BY r.created_at DESC, r.report_id DESC LIMIT $2",
                        &[&workspace, &(limit as i64)],
                    ) {
                        Ok(rows) => {
                            let items: Vec<Value> = rows
                                .iter()
                                .map(|row| {
                                    json!({
                                        "report_id": row.get::<_, String>(0),
                                        "task_id": row.get::<_, String>(1),
                                        "created_at": row.get::<_, String>(2),
                                        "title": row.get::<_, Option<String>>(3),
                                        "tag": row.get::<_, Option<String>>(4),
                                        "schema": row.get::<_, Option<String>>(5),
                                        "finding_count": row.get::<_, Option<i32>>(6),
                                        "format_exports": row
                                            .get::<_, Option<Vec<String>>>(7)
                                            .unwrap_or_default(),
                                    })
                                })
                                .collect();
                            println!(
                                "{}",
                                json!({"ok": true, "command": "list",
                                       "workspace_id": workspace,
                                       "returned": items.len(), "limit": limit,
                                       "items": items})
                            );
                        }
                        Err(error) => die("report_list_failed", &error.to_string()),
                    }
                }
            }
        }
        "show" => {
            let report_id = opt(&args, "--report").unwrap_or_else(|| usage());
            if !valid_report_id(&report_id) {
                die(
                    "bad_report_id",
                    &format!("invalid report ID: {report_id:?}"),
                );
            }
            let pool = open();
            match load_report(&pool, &report_id) {
                Ok(Some(report)) => {
                    println!(
                        "{}",
                        json!({"ok": true, "command": "show",
                               "report_id": report.report_id,
                               "task_id": report.task_id,
                               "created_at": report.created_at,
                               "format_exports": report.format_exports,
                               "report_ir": report.report_ir})
                    );
                }
                Ok(None) => die("report_not_found", &report_id),
                Err(error) => die("report_read_failed", &error.to_string()),
            }
        }
        "evaluate" => {
            let report_id = opt(&args, "--report").unwrap_or_else(|| usage());
            if !valid_report_id(&report_id) {
                die(
                    "bad_report_id",
                    &format!("invalid report ID: {report_id:?}"),
                );
            }
            let pool = open();
            match load_report(&pool, &report_id) {
                Ok(Some(report)) => {
                    let assessment = report_engine::evaluation::assess_report_ir(
                        &report.report_id,
                        &report.report_ir,
                    );
                    println!(
                        "{}",
                        json!({
                            "ok": true,
                            "command": "evaluate",
                            "report_id": report.report_id,
                            "task_id": report.task_id,
                            "evaluation_status": assessment["overall_status"],
                            "assessment": assessment
                        })
                    );
                }
                Ok(None) => die("report_not_found", &report_id),
                Err(error) => die("report_evaluation_failed", &error.to_string()),
            }
        }
        "tasks" => {
            let limit = limit_of(&args, 50);
            let pool = open();
            let mut conn = match pool.get() {
                Ok(conn) => conn,
                Err(error) => die("pg_connect_failed", &error.to_string()),
            };
            match conn.query(
                "SELECT task_id, workspace_id, report_count, latest_report_id, \
                        first_seen_at::text, last_seen_at::text \
                 FROM research_tasks ORDER BY last_seen_at DESC, task_id DESC LIMIT $1",
                &[&(limit as i64)],
            ) {
                Ok(rows) => {
                    let items: Vec<Value> = rows
                        .iter()
                        .map(|row| {
                            json!({
                                "task_id": row.get::<_, String>(0),
                                "workspace_id": row.get::<_, String>(1),
                                "report_count": row.get::<_, i64>(2),
                                "latest_report_id": row.get::<_, Option<String>>(3),
                                "first_seen_at": row.get::<_, String>(4),
                                "last_seen_at": row.get::<_, String>(5),
                            })
                        })
                        .collect();
                    println!(
                        "{}",
                        json!({"ok": true, "command": "tasks", "returned": items.len(),
                               "limit": limit, "items": items})
                    );
                }
                Err(error) => die("task_list_failed", &error.to_string()),
            }
        }
        "generate" => generate_report(&args),
        other => {
            eprintln!("unknown command {other:?}");
            usage();
        }
    }
}
