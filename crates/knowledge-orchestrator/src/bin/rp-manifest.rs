//! rp-manifest：研究运行 Manifest 的采集 / 封存 / 重放计划 / 重放记录 CLI。
//!
//! 存在理由：`research_engine::reproducibility` 只有契约与评估，Manifest 此前
//! 只能由调用方塞进 Evaluator 请求体，没有任何东西采集或持久化它。本 CLI 是
//! 采集与落库的唯一受治理入口（JSON stdout，rp-* 家族惯例）。
//!
//! 运行配置 RP_PG_DSN（intel-db lib.rs 缺省口径，指向 config 的图库）。
//! exit: ok=0，运行失败=1，用法错误=2。

use intel_db::{open_pool, PgConfig};
use knowledge_orchestrator::run_manifest::{
    capture_manifest, load_manifest, output_diff, plan_replay, record_replay, seal_manifest,
    CaptureIdentity, ReplayAttempt, RunEnvironment,
};
use serde_json::json;
use std::collections::{BTreeMap, HashMap};

fn usage() -> ! {
    eprintln!("{}", usage_text());
    std::process::exit(2);
}

fn usage_text() -> String {
    String::from(
        "usage: rp-manifest <sub> [args]\n\
\n\
subcommands:\n\
  pin --run-id R --mode host|container|mixed --by WHO --tool-digest T=SHA
      [--task-input-sha256 H] [--normalized-input-sha256 H] [--research-plan-sha256 H]
      [--planner-version V] [--prompt-bundle-sha256 H] [--model-provider P]
      [--model-id M] [--model-params-sha256 H] [--tool-manifest-digest H]
      [--runtime-digest V] [--container-digest D] [--retrieval-index-version V]
      [--knowledge-snapshot-digest H] [--workflow-version V] [--trace-sha256 H]
      [--env-sha256 H] [--nondeterministic A,B]
    记录一次运行的**执行期钉定**（写入即冻结；同 run 重复记录产生新版本）。
    container/mixed 必须带 --container-digest；至少一个 --tool-digest。
  pin-show --run-id R              读该 run 最新钉定
  capture --run-id R --captured-at TS --mode host|container|mixed --task T\n\
          [--seal] [--task-input-sha256 H] [--normalized-input-sha256 H]\n\
          [--research-plan-sha256 H] [--planner-version V] [--prompt-bundle-sha256 H]\n\
          [--model-provider P] [--model-id M] [--model-params-sha256 H]\n\
          [--tool-manifest-digest H] [--tool-digest TOOL=SHA,PATH=SHA]\n\
          [--runtime-digest V] [--container-digest D] [--retrieval-index-version V]\n\
          [--knowledge-snapshot-digest H] [--workflow-version V]\n\
          [--trace-sha256 H] [--env-sha256 H] [--nondeterministic A,B]\n\
    从 PG 报告/Evidence 采集 Manifest；缺的字段如实留空进 missing_fields。\n\
    --seal 采集后立即落库（同内容幂等）。\n\
  seal --manifest-file F            从 JSON 文件封存一份已完成 Manifest\n\
  show --sha SHA                    读回已封存 Manifest（body + 记录时评估）\n\
  evaluate --sha SHA --subject-kind synthesis|finding --subject-id ID
           --evidence EV1,EV2 [--citations EV1] [--thread]
           [--run-id R] [--trace-id T]
    用**已封存**的 Manifest 装配 research.evaluator 信封并执行（Manifest 从库里
    取，不从命令行塞）；verdict 默认仍是 INCOMPLETE，因为 Accuracy/Source
    Quality 无权威面。本子命令不重跑研究，只评估已记录的事实。
  plan --sha SHA                    生成重放计划（execution_state 恒 NOT_EXECUTED）\n\
  record --sha SHA --by WHO --mode tool-reinvocation|recorded-only\n\
         --outcome IDENTICAL|DIFFERENT|NOT_REPLAYABLE|FAILED --note TEXT\n\
         [--output-sha256 H] [--diff-json J]\n\
    追加重放事件；IDENTICAL 必须带本次 output_sha256\n\
  diff --baseline SHA --candidate SHA   摘要层面对比（不评价内容质量）\n\
\n\
env: RP_PG_DSN（缺省 postgres://postgres:postgres@127.0.0.1:5432/postgres）\n\
help: rp-manifest --help（stdout, exit 0）",
    )
}

fn help_only() -> ! {
    println!("rp-manifest：研究运行 Manifest 采集/封存/重放/评估 CLI");
    println!();
    // 与 usage() 同一份文本走 stdout（--help 是正常路径，不该打 stderr）。
    println!("{}", usage_text());
    std::process::exit(0);
}

struct Args {
    flags: HashMap<String, String>,
    subs: Vec<String>,
}

fn parse_args(iter: impl Iterator<Item = String>) -> Args {
    const BOOL_FLAGS: [&str; 2] = ["seal", "thread"];
    let mut flags = HashMap::new();
    let mut subs = Vec::new();
    let mut i = iter.peekable();
    while let Some(arg) = i.next() {
        if let Some(name) = arg.strip_prefix("--") {
            if BOOL_FLAGS.contains(&name) {
                flags.insert(name.to_string(), "true".to_string());
            } else {
                let value = i.next().unwrap_or_else(|| usage());
                flags.insert(name.to_string(), value);
            }
        } else {
            subs.push(arg);
        }
    }
    Args { flags, subs }
}

fn require(args: &Args, name: &str) -> String {
    args.flags.get(name).cloned().unwrap_or_else(|| usage())
}

fn opt(args: &Args, name: &str) -> Option<String> {
    args.flags.get(name).cloned()
}

fn die(code: &str, message: &str) -> ! {
    let payload = json!({"ok": false, "code": code, "message": message});
    println!("{payload}");
    std::process::exit(1);
}

/// 取 `--sha` 并在**连库之前**校验摘要形状。
///
/// 顺序很重要：畸形参数是操作者自身失误且无副作用，不该先付一次连接超时
/// 的代价（实测未前置时 `show --sha not-a-digest` 会先卡 30s 连接超时）。
fn require_sha(args: &Args, name: &str) -> String {
    let value = require(args, name);
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        die(
            "manifest_sha256_invalid",
            &format!("{name} must be 64 lowercase hex characters, got {value:?}"),
        );
    }
    value
}

fn open() -> intel_db::PgPool {
    // 无隐式默认：缺 RP_PG_DSN 就停，避免把 Manifest 静默写进 127.0.0.1:5432。
    if std::env::var("RP_PG_DSN")
        .map(|value| value.trim().is_empty())
        .unwrap_or(true)
    {
        die(
            "pg_dsn_missing",
            "RP_PG_DSN is required: manifests must be sealed into an explicitly named graph database",
        );
    }
    open_pool(&PgConfig::default()).unwrap_or_else(|error| {
        die(
            "pg_connect_failed",
            &format!("cannot open the graph database: {error}"),
        )
    })
}

/// `--tool-digest TOOL=SHA,PATH=SHA` 形状解析（逗号分多对，空串忽略）。
fn parse_tool_digests(raw: Option<String>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(raw) = raw else { return out };
    for pair in raw.split(',') {
        let pair = pair.trim();
        if pair.is_empty() {
            continue;
        }
        let Some((tool, digest)) = pair.split_once('=') else {
            die(
                "bad_tool_digest",
                &format!("--tool-digest entry must be TOOL=SHA256, got {pair:?}"),
            );
        };
        out.insert(tool.trim().to_string(), digest.trim().to_string());
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        help_only();
    }
    if args.is_empty() {
        usage();
    }
    let parsed = parse_args(args.into_iter());
    let sub = parsed.subs.first().cloned().unwrap_or_else(|| usage());

    match sub.as_str() {
        "pin" => {
            let run_id = require(&parsed, "run-id");
            let recorded_by = require(&parsed, "by");
            let pins = intel_db::run_pins::RunPins {
                task_input_sha256: opt(&parsed, "task-input-sha256"),
                normalized_input_sha256: opt(&parsed, "normalized-input-sha256"),
                research_plan_sha256: opt(&parsed, "research-plan-sha256"),
                planner_version: opt(&parsed, "planner-version"),
                prompt_bundle_sha256: opt(&parsed, "prompt-bundle-sha256"),
                model_provider: opt(&parsed, "model-provider"),
                model_id: opt(&parsed, "model-id"),
                model_parameters_sha256: opt(&parsed, "model-params-sha256"),
                tool_manifest_digest: opt(&parsed, "tool-manifest-digest"),
                tool_binary_digests: parse_tool_digests(opt(&parsed, "tool-digest")),
                execution_mode: require(&parsed, "mode"),
                runtime_digest: opt(&parsed, "runtime-digest"),
                container_digest: opt(&parsed, "container-digest"),
                retrieval_index_version: opt(&parsed, "retrieval-index-version"),
                knowledge_snapshot_digest: opt(&parsed, "knowledge-snapshot-digest"),
                workflow_definition_version: opt(&parsed, "workflow-version"),
                execution_trace_sha256: opt(&parsed, "trace-sha256"),
                environment_metadata_sha256: opt(&parsed, "env-sha256"),
                nondeterministic_components: opt(&parsed, "nondeterministic")
                    .map(|raw| {
                        raw.split(',')
                            .map(str::trim)
                            .filter(|item| !item.is_empty())
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
            };
            let pool = open();
            let recorded = intel_db::run_pins::record_pins(&pool, &run_id, &pins, &recorded_by)
                .unwrap_or_else(|error| die("pin_failed", &error.to_string()));
            println!(
                "{}",
                json!({
                    "ok": true,
                    "pin_id": recorded.pin_id,
                    "run_id": recorded.run_id,
                    "pin_version": recorded.pin_version,
                })
            );
        }
        "pin-show" => {
            let run_id = require(&parsed, "run-id");
            let pool = open();
            match intel_db::run_pins::latest_pins(&pool, &run_id)
                .unwrap_or_else(|error| die("pin_load_failed", &error.to_string()))
            {
                Some(pins) => println!("{}", json!({"ok": true, "run_id": run_id, "pins": pins})),
                None => die(
                    "pins_not_found",
                    &format!("no pins recorded for run {run_id}"),
                ),
            }
        }
        "capture" => {
            let identity = CaptureIdentity {
                run_id: require(&parsed, "run-id"),
                captured_at: require(&parsed, "captured-at"),
                execution_mode: require(&parsed, "mode"),
                task_id: require(&parsed, "task"),
            };
            let environment = RunEnvironment {
                task_input_sha256: opt(&parsed, "task-input-sha256"),
                normalized_input_sha256: opt(&parsed, "normalized-input-sha256"),
                research_plan_sha256: opt(&parsed, "research-plan-sha256"),
                planner_version: opt(&parsed, "planner-version"),
                prompt_bundle_sha256: opt(&parsed, "prompt-bundle-sha256"),
                model_provider: opt(&parsed, "model-provider"),
                model_id: opt(&parsed, "model-id"),
                model_parameters_sha256: opt(&parsed, "model-params-sha256"),
                tool_manifest_digest: opt(&parsed, "tool-manifest-digest"),
                tool_binary_digests: parse_tool_digests(opt(&parsed, "tool-digest")),
                runtime_digest: opt(&parsed, "runtime-digest"),
                container_digest: opt(&parsed, "container-digest"),
                retrieval_index_version: opt(&parsed, "retrieval-index-version"),
                knowledge_snapshot_digest: opt(&parsed, "knowledge-snapshot-digest"),
                workflow_definition_version: opt(&parsed, "workflow-version"),
                execution_trace_sha256: opt(&parsed, "trace-sha256"),
                environment_metadata_sha256: opt(&parsed, "env-sha256"),
                nondeterministic_components: opt(&parsed, "nondeterministic")
                    .map(|raw| {
                        raw.split(',')
                            .map(str::trim)
                            .filter(|item| !item.is_empty())
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
            };
            let pool = open();
            let outcome = capture_manifest(&pool, &identity, &environment)
                .unwrap_or_else(|error| die("capture_failed", &error.to_string()));
            let sealed = if parsed.flags.contains_key("seal") {
                let sealed = seal_manifest(&pool, &outcome.manifest)
                    .unwrap_or_else(|error| die("seal_failed", &error.to_string()));
                Some(json!({
                    "manifest_sha256": sealed.manifest_sha256,
                    "inserted": sealed.inserted,
                }))
            } else {
                None
            };
            let payload = json!({
                "ok": true,
                "manifest": outcome.manifest,
                "assessment": outcome.assessment,
                "facts": {
                    "report_id": outcome.facts.report_id,
                    "final_report_sha256": outcome.facts.final_report_sha256,
                    "evidence_count": outcome.facts.source_evidence_hashes.len(),
                    "retrieved_documents": outcome.facts.retrieved_documents.len(),
                },
                "pins_present": outcome.pins.is_some(),
                "field_sources": outcome.field_sources,
                "sealed": sealed,
            });
            println!("{payload}");
        }
        "seal" => {
            let path = require(&parsed, "manifest-file");
            let raw = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| die("manifest_file_unreadable", &error.to_string()));
            let manifest: research_engine::reproducibility::ResearchRunManifest =
                serde_json::from_str(&raw)
                    .unwrap_or_else(|error| die("manifest_invalid", &error.to_string()));
            let pool = open();
            let sealed = seal_manifest(&pool, &manifest)
                .unwrap_or_else(|error| die("seal_failed", &error.to_string()));
            println!(
                "{}",
                json!({
                    "ok": true,
                    "manifest_sha256": sealed.manifest_sha256,
                    "inserted": sealed.inserted,
                    "assessment": sealed.assessment,
                })
            );
        }
        "show" => {
            let sha = require_sha(&parsed, "sha");
            let pool = open();
            match load_manifest(&pool, &sha)
                .unwrap_or_else(|error| die("load_failed", &error.to_string()))
            {
                Some(stored) => println!(
                    "{}",
                    json!({
                        "ok": true,
                        "manifest_sha256": stored.manifest_sha256,
                        "body": stored.body,
                        "audit_reconstruction": stored.audit_reconstruction,
                        "execution_replay": stored.execution_replay,
                        "result_comparison": stored.result_comparison,
                        "missing_fields": stored.missing_fields,
                        "contains_nondeterminism": stored.contains_nondeterminism,
                        "replay_note": stored.replay_note,
                        "recorded_at": stored.recorded_at,
                    })
                ),
                None => die("manifest_not_found", &format!("no manifest {sha}")),
            }
        }
        "evaluate" => {
            let sha = require_sha(&parsed, "sha");
            let subject_kind = require(&parsed, "subject-kind");
            let subject_id = require(&parsed, "subject-id");
            let evidence_raw = require(&parsed, "evidence");
            let evidence_refs: Vec<String> = evidence_raw
                .split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_string)
                .collect();
            let citation_refs: Option<Vec<String>> = opt(&parsed, "citations").map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .map(str::to_string)
                    .collect()
            });
            let pool = open();
            let stored = match load_manifest(&pool, &sha)
                .unwrap_or_else(|error| die("load_failed", &error.to_string()))
            {
                Some(stored) => stored,
                None => die("manifest_not_found", &format!("no manifest {sha}")),
            };
            // 已封存 body 反序列化回 typed Manifest；解不出就是库里的东西坏了。
            let manifest: research_engine::reproducibility::ResearchRunManifest =
                serde_json::from_value(stored.body.clone())
                    .unwrap_or_else(|error| die("stored_manifest_invalid", &error.to_string()));

            let mut checks: Vec<&str> =
                vec!["completeness", "evidence_coverage", "citation_integrity"];
            if parsed.flags.contains_key("thread") {
                checks.push("provenance_coverage");
                checks.push("consistency");
            }
            let mut input = json!({
                "subject": {"kind": subject_kind, "id": subject_id},
                "evidence_refs": evidence_refs,
                "checks": checks,
                "reproducibility_manifest": manifest,
            });
            if let Some(citations) = citation_refs {
                input["citation_refs"] = json!(citations);
            }
            let run_id = opt(&parsed, "run-id")
                .unwrap_or_else(|| format!("rn-eval-{}", &sha[..16.min(sha.len())]));
            let trace_id = opt(&parsed, "trace-id")
                .unwrap_or_else(|| format!("tr-eval-{}", &sha[..16.min(sha.len())]));
            let request = json!({
                "protocol_version": research_engine::contract::PROTOCOL_VERSION,
                "capability_id": "research.evaluator",
                "capability_version": research_engine::contract::CAPABILITY_VERSION,
                "correlation": {"run_id": run_id, "trace_id": trace_id},
                "input": input,
            });
            let envelope = research_engine::contract::execute_request(
                research_engine::contract::CapabilityId::Evaluator,
                &request,
            )
            .unwrap_or_else(|error| die("evaluator_failed", &error.to_string()));
            println!(
                "{}",
                json!({
                    "ok": true,
                    "manifest_sha256": stored.manifest_sha256,
                    "envelope": envelope,
                })
            );
        }
        "plan" => {
            let sha = require_sha(&parsed, "sha");
            let pool = open();
            match plan_replay(&pool, &sha)
                .unwrap_or_else(|error| die("plan_failed", &error.to_string()))
            {
                Some(plan) => println!(
                    "{}",
                    serde_json::to_value(&plan).unwrap_or_else(|_| json!({"ok": false}))
                ),
                None => die("manifest_not_found", &format!("no manifest {sha}")),
            }
        }
        "record" => {
            let attempt = ReplayAttempt {
                manifest_sha256: require_sha(&parsed, "sha"),
                replayed_by: require(&parsed, "by"),
                replay_mode: require(&parsed, "mode"),
                outcome: require(&parsed, "outcome"),
                output_sha256: opt(&parsed, "output-sha256"),
                output_diff: opt(&parsed, "diff-json").map(|raw| {
                    serde_json::from_str(&raw)
                        .unwrap_or_else(|error| die("diff_json_invalid", &error.to_string()))
                }),
                note: require(&parsed, "note"),
            };
            let pool = open();
            let recorded = record_replay(&pool, &attempt)
                .unwrap_or_else(|error| die("record_failed", &error.to_string()));
            println!(
                "{}",
                json!({
                    "ok": true,
                    "replay_id": recorded.replay_id,
                    "manifest_sha256": recorded.manifest_sha256,
                    "outcome": recorded.outcome,
                })
            );
        }
        "diff" => {
            let baseline = require(&parsed, "baseline");
            let candidate = require(&parsed, "candidate");
            println!(
                "{}",
                json!({
                    "ok": true,
                    "diff": output_diff(Some(&baseline), Some(&candidate)),
                })
            );
        }
        other => {
            die(
                "usage",
                &format!("unknown subcommand {other:?}; see rp-manifest --help"),
            );
        }
    }
}
