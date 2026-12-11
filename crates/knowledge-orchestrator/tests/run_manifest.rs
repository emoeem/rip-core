//! P5 可复现面集成测试（RP_TEST_PG_DSN 门控，与 publication_replay 同口径）。
//!
//! 覆盖的不是「函数能不能跑」，而是三件可复现性断言本身是否诚实：
//!
//! 1. **采集只报告数据库能证明的事实**：没有 report / 没有带哈希的 Evidence
//!    时，Manifest 对应字段留空并进 `missing_fields`，不得凭空补值。
//! 2. **封存以内容定身份**：同内容重复封存幂等（`inserted=false`），内容一变
//!    就是新行，旧行不被改写。缺字段的 Manifest 也能封存——不完整是事实，不是
//!    错误。
//! 3. **计划不等于重放**：`plan_replay` 永远 `NOT_EXECUTED`；只有
//!    `record_replay` 落下的行带真实 outcome；空口 `IDENTICAL` 被拒。
//!
//! 反模式（本测试刻意断言其不存在）：把「有没有引用」当「内容对不对」。这里
//! 比对的是摘要，不是语义正确性；`result_comparison` 只回答产物是否逐字节一致。

use intel_db::{open_pool, run_migrations, PgConfig};
use knowledge_orchestrator::run_manifest::{
    capture_manifest, load_manifest, output_diff, plan_replay, record_replay, seal_manifest,
    CaptureIdentity, ReplayAttempt, RunEnvironment,
};

fn pool() -> Option<intel_db::PgPool> {
    let dsn = match std::env::var("RP_TEST_PG_DSN") {
        Ok(value) => value,
        Err(_) if std::env::var_os("RP_REQUIRE_PG_TESTS").is_some() => {
            panic!("RP_TEST_PG_DSN is required when RP_REQUIRE_PG_TESTS=1")
        }
        Err(_) => {
            eprintln!("SKIP: RP_TEST_PG_DSN not configured (local-only PG integration)");
            return None;
        }
    };
    let pool = match open_pool(&PgConfig {
        dsn,
        max_connections: 4,
    }) {
        Ok(pool) => pool,
        Err(error) if std::env::var_os("RP_REQUIRE_PG_TESTS").is_some() => {
            panic!("PostgreSQL test pool unavailable with RP_REQUIRE_PG_TESTS=1: {error}")
        }
        Err(_) => return None,
    };
    let mut conn = match pool.get() {
        Ok(conn) => conn,
        Err(error) if std::env::var_os("RP_REQUIRE_PG_TESTS").is_some() => {
            panic!("PostgreSQL test connection unavailable with RP_REQUIRE_PG_TESTS=1: {error}")
        }
        Err(_) => return None,
    };
    if let Err(error) = run_migrations(&mut conn) {
        if std::env::var_os("RP_REQUIRE_PG_TESTS").is_some() {
            panic!("PostgreSQL migration failed with RP_REQUIRE_PG_TESTS=1: {error}");
        }
        return None;
    }
    Some(pool)
}

fn suffix() -> String {
    format!(
        "{}{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )
}

fn sha_of(seed: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(seed.as_bytes()))
}

/// 造一个带 report + 带哈希 evidence 的任务，返回 task_id / evidence_id。
fn seed_task(pool: &intel_db::PgPool, tag: &str) -> (String, String) {
    let mut conn = pool.get().unwrap();
    let task_id = format!("task-p5-{tag}");
    let report_id = format!("rep-p5-{tag}");
    let evidence_id = format!("ev-p5-{tag}");
    let report_ir = serde_json::json!({
        "title": format!("P5 采集夹具 {tag}"),
        "scope": {"assets": ["http://fixture.invalid/"], "authorization": "fixture"},
        "findings": [{
            "finding_id": "f-1",
            "title": "fixture finding",
            "severity": "LOW",
            "evidence": [{
                "evidence_id": evidence_id,
                "uri": "ripartifact://fixture/artifact-1",
                "content_hash": sha_of(tag),
            }],
        }],
    });
    conn.execute(
        "INSERT INTO reports (report_id, task_id, report_ir) VALUES ($1,$2,$3)",
        &[&report_id, &task_id, &report_ir],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO research_tasks (task_id, latest_report_id) VALUES ($1,$2)",
        &[&task_id, &report_id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO findings (task_id, finding_id, title, severity, result_state, \
         finding_snapshot, evidence_refs) VALUES ($1,'f-1','fixture','LOW','CONFIRMED',$2,$3)",
        &[
            &task_id,
            &serde_json::json!({"fixture": true}),
            &serde_json::json!([{"evidence_id": evidence_id}]),
        ],
    )
    .unwrap();
    // provenance 的 candidate_id 有 FK 到 knowledge_feedback_candidates，
    // 采集夹具必须带一条真实候选，否则 Evidence 行插不进去。
    let candidate_id = format!("kfc-p5-{tag}");
    conn.execute(
        "INSERT INTO knowledge_feedback_candidates (candidate_id, report_id, task_id, \
         finding_id, candidate_hash, candidate_snapshot, evidence_refs) \
         VALUES ($1,$2,$3,'f-1',$4,$5,$6)",
        &[
            &candidate_id,
            &report_id,
            &task_id,
            &sha_of(tag),
            &serde_json::json!({"fixture": true}),
            &serde_json::json!([{"evidence_id": evidence_id}]),
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO knowledge_evidence_provenance (provenance_id, candidate_id, report_id, \
         task_id, finding_id, evidence_id, artifact_id, tool_run_id, trace_id, evidence_uri, \
         content_hash, evidence_type) \
         VALUES ($1,$2,$3,$4,'f-1',$5,'artifact-1','run-1','trace-1', \
                 'ripartifact://fixture/artifact-1',$6,'provider_result')",
        &[
            &format!("prov-p5-{tag}"),
            &candidate_id,
            &report_id,
            &task_id,
            &evidence_id,
            &sha_of(tag),
        ],
    )
    .unwrap();
    (task_id, evidence_id)
}

fn identity(tag: &str) -> CaptureIdentity {
    CaptureIdentity {
        run_id: format!("run-p5-{tag}"),
        captured_at: "2026-12-01T18:00:00Z".to_string(),
        execution_mode: "host".to_string(),
        task_id: format!("task-p5-{tag}"),
    }
}

#[test]
fn capture_reports_only_what_the_database_can_prove() {
    let Some(pool) = pool() else { return };
    let tag = suffix();
    let (task_id, evidence_id) = seed_task(&pool, &tag);

    let empty_env = RunEnvironment::default();
    let outcome = capture_manifest(&pool, &identity(&tag), &empty_env).unwrap();

    // 数据库能证明的：报告摘要、Evidence 摘要与秩。
    assert!(
        outcome.facts.final_report_sha256.is_some(),
        "有报告就必须采到摘要"
    );
    assert_eq!(outcome.facts.source_evidence_hashes.len(), 1);
    assert_eq!(
        outcome.facts.source_evidence_hashes.get(&evidence_id),
        Some(&sha_of(&tag)),
        "Evidence 摘要必须来自 knowledge_evidence_provenance"
    );
    assert_eq!(outcome.facts.retrieved_documents.len(), 1);
    assert_eq!(outcome.facts.retrieved_documents[0].rank, 1);

    // 数据库不能证明的：全部缺失，且明确列进 missing_fields。
    assert!(outcome.manifest.model_id.is_none());
    assert!(outcome.manifest.model_provider.is_none());
    for field in [
        "model_id",
        "model_provider",
        "task_input_sha256",
        "planner_version",
        "tool_binary_digests",
    ] {
        assert!(
            outcome
                .assessment
                .missing_fields
                .iter()
                .any(|missing| missing == field),
            "缺失字段 {field} 必须被如实报告，missing={:?}",
            outcome.assessment.missing_fields
        );
    }
    assert!(
        !outcome.assessment.is_complete(),
        "只有报告摘要不能算可复现完备"
    );
    assert!(
        outcome.manifest.task_input_sha256.is_none(),
        "采集器不得凭空补任务输入摘要"
    );

    // 清理：任务行删除（reports/findings/provenance 依次）。
    let mut conn = pool.get().unwrap();
    conn.execute(
        "DELETE FROM knowledge_evidence_provenance WHERE task_id=$1",
        &[&task_id],
    )
    .unwrap();
    conn.execute(
        "DELETE FROM knowledge_feedback_candidates WHERE task_id=$1",
        &[&task_id],
    )
    .unwrap();
    conn.execute("DELETE FROM findings WHERE task_id=$1", &[&task_id])
        .unwrap();
    conn.execute("DELETE FROM research_tasks WHERE task_id=$1", &[&task_id])
        .unwrap();
    conn.execute("DELETE FROM reports WHERE task_id=$1", &[&task_id])
        .unwrap();
}

#[test]
fn capture_without_report_does_not_invent_one() {
    let Some(pool) = pool() else { return };
    let tag = suffix();
    let identity = CaptureIdentity {
        run_id: format!("run-p5-noreport-{tag}"),
        captured_at: "2026-12-01T18:00:00Z".to_string(),
        execution_mode: "host".to_string(),
        task_id: format!("task-p5-absent-{tag}"),
    };
    let outcome = capture_manifest(&pool, &identity, &RunEnvironment::default()).unwrap();
    assert!(outcome.facts.final_report_sha256.is_none());
    assert!(outcome.facts.report_id.is_none());
    assert!(outcome.facts.source_evidence_hashes.is_empty());
    assert!(outcome.manifest.retrieved_documents.is_empty());
    assert!(outcome.manifest.final_report_sha256.is_none());
    assert!(outcome
        .assessment
        .missing_fields
        .iter()
        .any(|field| field == "final_report_sha256"));
}

#[test]
fn seal_is_content_addressed_and_idempotent() {
    let Some(pool) = pool() else { return };
    let tag = suffix();
    let (task_id, _) = seed_task(&pool, &tag);
    let outcome = capture_manifest(&pool, &identity(&tag), &RunEnvironment::default()).unwrap();

    let first = seal_manifest(&pool, &outcome.manifest).unwrap();
    assert!(first.inserted, "首次封存必须真的插入");
    let second = seal_manifest(&pool, &outcome.manifest).unwrap();
    assert!(!second.inserted, "同内容重复封存必须幂等");
    assert_eq!(
        first.manifest_sha256, second.manifest_sha256,
        "内容定身份：同内容同主键"
    );

    // 改一个字节就是新身份，旧行不被覆盖。
    let mut changed = outcome.manifest.clone();
    changed.run_id = format!("run-p5-{tag}-mutated");
    let third = seal_manifest(&pool, &changed).unwrap();
    assert!(third.inserted);
    assert_ne!(third.manifest_sha256, first.manifest_sha256);
    let original = load_manifest(&pool, &first.manifest_sha256).unwrap();
    assert!(original.is_some(), "旧行必须仍然可读");

    let mut conn = pool.get().unwrap();
    for sha in [&first.manifest_sha256, &third.manifest_sha256] {
        let mut tx = conn.transaction().unwrap();
        assert!(
            tx.execute(
                "UPDATE research_run_manifests SET replay_note='mutated' WHERE manifest_sha256=$1",
                &[sha],
            )
            .is_err(),
            "sealed manifests must reject UPDATE"
        );
        tx.rollback().unwrap();

        let mut tx = conn.transaction().unwrap();
        assert!(
            tx.execute(
                "DELETE FROM research_run_manifests WHERE manifest_sha256=$1",
                &[sha],
            )
            .is_err(),
            "sealed manifests must reject DELETE"
        );
        tx.rollback().unwrap();
    }
    conn.execute(
        "DELETE FROM knowledge_evidence_provenance WHERE task_id=$1",
        &[&task_id],
    )
    .unwrap();
    conn.execute(
        "DELETE FROM knowledge_feedback_candidates WHERE task_id=$1",
        &[&task_id],
    )
    .unwrap();
    conn.execute("DELETE FROM findings WHERE task_id=$1", &[&task_id])
        .unwrap();
    conn.execute("DELETE FROM research_tasks WHERE task_id=$1", &[&task_id])
        .unwrap();
    conn.execute("DELETE FROM reports WHERE task_id=$1", &[&task_id])
        .unwrap();
}

#[test]
fn a_plan_is_never_evidence_of_a_replay() {
    let Some(pool) = pool() else { return };
    let tag = suffix();
    let (task_id, _) = seed_task(&pool, &tag);
    let outcome = capture_manifest(&pool, &identity(&tag), &RunEnvironment::default()).unwrap();
    let sealed = seal_manifest(&pool, &outcome.manifest).unwrap();

    let plan = plan_replay(&pool, &sealed.manifest_sha256)
        .unwrap()
        .expect("已封存就应能出计划");
    assert_eq!(plan.execution_state, "NOT_EXECUTED", "计划绝不声称已执行");
    assert_eq!(
        plan.readiness, "blocked",
        "缺关键输入时不得声称可重放，缺={:?}",
        plan.blocking_fields
    );
    assert!(!plan.blocking_fields.is_empty());
    assert_eq!(
        plan.baseline_output_sha256, outcome.facts.final_report_sha256,
        "基线摘要必须来自报告 IR"
    );
    assert!(
        plan.note.contains("不构成重放证据")
            || plan.note.contains("不能重放")
            || plan.note.contains("只能审计重建")
    );

    let mut conn = pool.get().unwrap();
    conn.execute(
        "DELETE FROM research_run_replays WHERE manifest_sha256=$1",
        &[&sealed.manifest_sha256],
    )
    .unwrap();
    conn.execute(
        "DELETE FROM knowledge_evidence_provenance WHERE task_id=$1",
        &[&task_id],
    )
    .unwrap();
    conn.execute(
        "DELETE FROM knowledge_feedback_candidates WHERE task_id=$1",
        &[&task_id],
    )
    .unwrap();
    conn.execute("DELETE FROM findings WHERE task_id=$1", &[&task_id])
        .unwrap();
    conn.execute("DELETE FROM research_tasks WHERE task_id=$1", &[&task_id])
        .unwrap();
    conn.execute("DELETE FROM reports WHERE task_id=$1", &[&task_id])
        .unwrap();
}

#[test]
fn replay_recording_refuses_unfounded_claims() {
    let Some(pool) = pool() else { return };
    let tag = suffix();
    let (task_id, _) = seed_task(&pool, &tag);
    let outcome = capture_manifest(&pool, &identity(&tag), &RunEnvironment::default()).unwrap();
    let sealed = seal_manifest(&pool, &outcome.manifest).unwrap();
    let baseline = outcome.facts.final_report_sha256.clone().unwrap();

    // 1. 空口 IDENTICAL：无本次输出摘要，拒绝。
    let unfounded = ReplayAttempt {
        manifest_sha256: sealed.manifest_sha256.clone(),
        replayed_by: "user:test".to_string(),
        replay_mode: "recorded-only".to_string(),
        outcome: "IDENTICAL".to_string(),
        output_sha256: None,
        output_diff: None,
        note: "声称一致但没重跑".to_string(),
    };
    let error = record_replay(&pool, &unfounded).unwrap_err().to_string();
    assert!(
        error.contains("IDENTICAL requires"),
        "错误应点明缺输出：{error}"
    );

    // 2. 空 replayed_by / 空 note / 非法 mode / 非法 outcome 全部拒绝。
    for (by, note, mode, outcome_name) in [
        ("  ", "note", "recorded-only", "DIFFERENT"),
        ("user:test", "   ", "recorded-only", "DIFFERENT"),
        ("user:test", "note", "guess", "DIFFERENT"),
        ("user:test", "note", "recorded-only", "MAYBE"),
    ] {
        let attempt = ReplayAttempt {
            manifest_sha256: sealed.manifest_sha256.clone(),
            replayed_by: by.to_string(),
            replay_mode: mode.to_string(),
            outcome: outcome_name.to_string(),
            output_sha256: Some("c".repeat(64)),
            output_diff: None,
            note: note.to_string(),
        };
        assert!(
            record_replay(&pool, &attempt).is_err(),
            "必须拒绝 by={by:?} note={note:?} mode={mode:?} outcome={outcome_name:?}"
        );
    }

    // 3. 未知 manifest 拒绝。
    let unknown = ReplayAttempt {
        manifest_sha256: "e".repeat(64),
        replayed_by: "user:test".to_string(),
        replay_mode: "recorded-only".to_string(),
        outcome: "DIFFERENT".to_string(),
        output_sha256: Some("c".repeat(64)),
        output_diff: None,
        note: "未知 manifest".to_string(),
    };
    assert!(record_replay(&pool, &unknown).is_err());

    // 4. 有凭据的 DIFFERENT 被接受，且落库可回读。
    let candidate = "d".repeat(64);
    let honest = ReplayAttempt {
        manifest_sha256: sealed.manifest_sha256.clone(),
        replayed_by: "user:test".to_string(),
        replay_mode: "tool-reinvocation".to_string(),
        outcome: "DIFFERENT".to_string(),
        output_sha256: Some(candidate.clone()),
        output_diff: Some(output_diff(Some(&baseline), Some(&candidate))),
        note: "重跑产物摘要与基线不同".to_string(),
    };
    let recorded = record_replay(&pool, &honest).unwrap();
    assert_eq!(recorded.outcome, "DIFFERENT");
    let mut conn = pool.get().unwrap();
    let row = conn
        .query_one(
            "SELECT outcome, replay_mode, output_sha256 FROM research_run_replays WHERE replay_id=$1",
            &[&recorded.replay_id],
        )
        .unwrap();
    assert_eq!(row.get::<_, String>(0), "DIFFERENT");
    assert_eq!(row.get::<_, String>(1), "tool-reinvocation");
    assert_eq!(row.get::<_, String>(2), candidate);

    conn.execute(
        "DELETE FROM research_run_replays WHERE manifest_sha256=$1",
        &[&sealed.manifest_sha256],
    )
    .unwrap();
    conn.execute(
        "DELETE FROM knowledge_evidence_provenance WHERE task_id=$1",
        &[&task_id],
    )
    .unwrap();
    conn.execute(
        "DELETE FROM knowledge_feedback_candidates WHERE task_id=$1",
        &[&task_id],
    )
    .unwrap();
    conn.execute("DELETE FROM findings WHERE task_id=$1", &[&task_id])
        .unwrap();
    conn.execute("DELETE FROM research_tasks WHERE task_id=$1", &[&task_id])
        .unwrap();
    conn.execute("DELETE FROM reports WHERE task_id=$1", &[&task_id])
        .unwrap();
}

#[test]
fn a_complete_manifest_is_replayable_and_comparison_is_byte_level() {
    let Some(pool) = pool() else { return };
    let tag = suffix();
    let (task_id, _) = seed_task(&pool, &tag);
    let digest = |seed: &str| sha_of(seed);
    let env = RunEnvironment {
        task_input_sha256: Some(digest("task-input")),
        normalized_input_sha256: Some(digest("normalized")),
        research_plan_sha256: Some(digest("plan")),
        planner_version: Some("rip-planner/1.0.0".to_string()),
        prompt_bundle_sha256: Some(digest("prompts")),
        model_provider: Some("local".to_string()),
        model_id: Some("qwen-local".to_string()),
        model_parameters_sha256: Some(digest("params")),
        tool_manifest_digest: Some(digest("tool-manifest")),
        tool_binary_digests: [("rip.kb.keyword_search".to_string(), digest("binary"))]
            .into_iter()
            .collect(),
        runtime_digest: Some("rip-runtime/1".to_string()),
        retrieval_index_version: Some("idx-7".to_string()),
        knowledge_snapshot_digest: Some(digest("snapshot")),
        workflow_definition_version: Some("wf-3".to_string()),
        execution_trace_sha256: Some(digest("trace")),
        environment_metadata_sha256: Some(digest("env")),
        ..RunEnvironment::default()
    };

    let outcome = capture_manifest(&pool, &identity(&tag), &env).unwrap();
    assert!(
        outcome.assessment.is_complete(),
        "输入齐备且无容器依赖时判定应为 COMPLETE，missing={:?}",
        outcome.assessment.missing_fields
    );
    let sealed = seal_manifest(&pool, &outcome.manifest).unwrap();
    let plan = plan_replay(&pool, &sealed.manifest_sha256)
        .unwrap()
        .unwrap();
    assert_eq!(plan.readiness, "replayable");
    assert!(plan.blocking_fields.is_empty());
    assert_eq!(plan.execution_state, "NOT_EXECUTED");
    assert_eq!(plan.tools_to_reinvoke.len(), 1);

    // 摘要一致 -> IDENTICAL 成立；不一致必须 DIFFERENT，不得四舍五入成一致。
    let baseline = outcome.facts.final_report_sha256.clone().unwrap();
    let identical = output_diff(Some(&baseline), Some(&baseline));
    assert_eq!(identical["identical"], serde_json::Value::Bool(true));
    let differs = output_diff(Some(&baseline), Some(&"d".repeat(64)));
    assert_eq!(differs["identical"], serde_json::Value::Bool(false));

    let mut conn = pool.get().unwrap();
    conn.execute(
        "DELETE FROM research_run_replays WHERE manifest_sha256=$1",
        &[&sealed.manifest_sha256],
    )
    .unwrap();
    conn.execute(
        "DELETE FROM knowledge_evidence_provenance WHERE task_id=$1",
        &[&task_id],
    )
    .unwrap();
    conn.execute(
        "DELETE FROM knowledge_feedback_candidates WHERE task_id=$1",
        &[&task_id],
    )
    .unwrap();
    conn.execute("DELETE FROM findings WHERE task_id=$1", &[&task_id])
        .unwrap();
    conn.execute("DELETE FROM research_tasks WHERE task_id=$1", &[&task_id])
        .unwrap();
    conn.execute("DELETE FROM reports WHERE task_id=$1", &[&task_id])
        .unwrap();
}

#[test]
fn container_mode_without_a_pinned_image_is_not_complete() {
    let Some(pool) = pool() else { return };
    let tag = suffix();
    let (task_id, _) = seed_task(&pool, &tag);
    let digest = |seed: &str| sha_of(seed);
    let env = RunEnvironment {
        task_input_sha256: Some(digest("task-input")),
        model_provider: Some("local".to_string()),
        model_id: Some("qwen-local".to_string()),
        tool_binary_digests: [("rip.kb.keyword_search".to_string(), digest("binary"))]
            .into_iter()
            .collect(),
        ..RunEnvironment::default()
    };
    // container 模式但 container_digest 为空 —— 必须不完整且被列为阻塞。
    let identity = CaptureIdentity {
        run_id: format!("run-p5-container-{tag}"),
        captured_at: "2026-12-01T18:00:00Z".to_string(),
        execution_mode: "container".to_string(),
        task_id: format!("task-p5-{tag}"),
    };
    let outcome = capture_manifest(&pool, &identity, &env).unwrap();
    assert!(!outcome.assessment.is_complete());
    assert!(
        outcome
            .assessment
            .missing_fields
            .iter()
            .any(|field| field == "container_digest"),
        "容器执行缺镜像摘要必须报缺失，missing={:?}",
        outcome.assessment.missing_fields
    );
    let sealed = seal_manifest(&pool, &outcome.manifest).unwrap();
    let plan = plan_replay(&pool, &sealed.manifest_sha256)
        .unwrap()
        .unwrap();
    assert_eq!(plan.readiness, "blocked");
    assert!(plan.blocking_fields.iter().any(|f| f == "container_digest"));

    let mut conn = pool.get().unwrap();
    conn.execute(
        "DELETE FROM research_run_replays WHERE manifest_sha256=$1",
        &[&sealed.manifest_sha256],
    )
    .unwrap();
    conn.execute(
        "DELETE FROM knowledge_evidence_provenance WHERE task_id=$1",
        &[&task_id],
    )
    .unwrap();
    conn.execute(
        "DELETE FROM knowledge_feedback_candidates WHERE task_id=$1",
        &[&task_id],
    )
    .unwrap();
    conn.execute("DELETE FROM findings WHERE task_id=$1", &[&task_id])
        .unwrap();
    conn.execute("DELETE FROM research_tasks WHERE task_id=$1", &[&task_id])
        .unwrap();
    conn.execute("DELETE FROM reports WHERE task_id=$1", &[&task_id])
        .unwrap();
}

#[test]
fn load_rejects_a_malformed_digest_before_touching_the_database() {
    let Some(pool) = pool() else { return };
    for bad in ["", "short", &"A".repeat(64)] {
        assert!(
            load_manifest(&pool, bad).is_err(),
            "畸形摘要 {bad:?} 必须在查询前被拒"
        );
    }
    // 合法但不存在：Ok(None)，不是错误也不是空壳记录。
    assert!(load_manifest(&pool, &"a".repeat(64)).unwrap().is_none());
}

// ── 执行期钉定（V0024）────────────────────────────────────────────────────
//
// 这组测试守的是「钉定字段必须由执行期记录提供，且记录不可改写」这条线。
// 关键断言是增量合并：pin v2 只补一个字段时，v1 记下的字段不得被清空——
// 只取最新一行是最容易犯的错，而它会让先前的钉定凭空消失。

use intel_db::run_pins::{self, RunPins};

fn pins_fixture(tag: &str) -> RunPins {
    let digest = |seed: &str| sha_of(seed);
    RunPins {
        task_input_sha256: Some(digest(&format!("task-input-{tag}"))),
        normalized_input_sha256: Some(digest(&format!("normalized-{tag}"))),
        research_plan_sha256: Some(digest(&format!("plan-{tag}"))),
        planner_version: Some("rip-planner/1.0.0".to_string()),
        prompt_bundle_sha256: Some(digest(&format!("prompts-{tag}"))),
        model_provider: Some("local".to_string()),
        model_id: Some("qwen-local".to_string()),
        model_parameters_sha256: Some(digest(&format!("params-{tag}"))),
        tool_manifest_digest: Some(digest(&format!("tools-{tag}"))),
        tool_binary_digests: [(
            "rip.kb.keyword_search".to_string(),
            digest(&format!("bin-{tag}")),
        )]
        .into_iter()
        .collect(),
        execution_mode: "host".to_string(),
        runtime_digest: Some("rip-runtime/1".to_string()),
        container_digest: None,
        retrieval_index_version: Some("idx-1".to_string()),
        knowledge_snapshot_digest: Some(digest(&format!("snapshot-{tag}"))),
        workflow_definition_version: Some("WF-00@1".to_string()),
        execution_trace_sha256: Some(digest(&format!("trace-{tag}"))),
        environment_metadata_sha256: Some(digest(&format!("env-{tag}"))),
        nondeterministic_components: vec![],
    }
}

#[test]
fn pins_are_append_only_and_merge_across_versions() {
    let Some(pool) = pool() else { return };
    let tag = suffix();
    let run_id = format!("run-pins-merge-{tag}");
    let full = pins_fixture(&tag);

    let first = run_pins::record_pins(&pool, &run_id, &full, "user:test").unwrap();
    assert_eq!(first.pin_version, 1);

    // v2 只补一个字段：先用默认值构造「几乎没有内容的」增量。
    let increment = RunPins {
        retrieval_index_version: Some("idx-2".to_string()),
        execution_mode: "host".to_string(),
        ..RunPins::default()
    };
    let second = run_pins::record_pins(&pool, &run_id, &increment, "user:test").unwrap();
    assert_eq!(second.pin_version, 2, "同 run 的 pin 版本必须递增");

    let merged = run_pins::latest_pins(&pool, &run_id)
        .unwrap()
        .expect("必然有钉定");
    assert_eq!(
        merged.retrieval_index_version.as_deref(),
        Some("idx-2"),
        "后写覆盖同名字段"
    );
    assert_eq!(
        merged.task_input_sha256, full.task_input_sha256,
        "增量补记不得清空先前记下的任务输入摘要"
    );
    assert_eq!(merged.model_id.as_deref(), Some("qwen-local"));
    assert_eq!(merged.tool_binary_digests, full.tool_binary_digests);

    // 不可改写：UPDATE / DELETE 必须被触发器拒。
    let mut conn = pool.get().unwrap();
    let update = conn.execute(
        "UPDATE research_run_pins SET model_id='tampered' WHERE run_id=$1",
        &[&run_id],
    );
    assert!(update.is_err(), "钉子写入后不得被 UPDATE");
    let delete = conn.execute("DELETE FROM research_run_pins WHERE run_id=$1", &[&run_id]);
    assert!(delete.is_err(), "钉子写入后不得被 DELETE");
}

#[test]
fn pins_refuse_unreplayable_shapes() {
    let Some(pool) = pool() else { return };
    let tag = suffix();

    // container/mixed 缺镜像摘要：不可重放，必须拒。
    let mut container = pins_fixture(&tag);
    container.execution_mode = "container".to_string();
    container.container_digest = None;
    let error = run_pins::record_pins(&pool, &format!("run-c-{tag}"), &container, "user:test")
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("container_digest"),
        "container 模式缺镜像摘要必须拒，错误={error}"
    );

    // 大写/畸形摘要：拒。
    let mut bad = pins_fixture(&tag);
    bad.task_input_sha256 = Some("A".repeat(64));
    assert!(run_pins::record_pins(&pool, &format!("run-b-{tag}"), &bad, "user:test").is_err());

    // 空 recorded_by：拒。
    assert!(
        run_pins::record_pins(&pool, &format!("run-d-{tag}"), &pins_fixture(&tag), "  ").is_err()
    );

    // 空串字段被归一为「未记录」，不是「记录了一个空值」。
    let mut blank = pins_fixture(&tag);
    blank.planner_version = Some("   ".to_string());
    let run_id = format!("run-blank-{tag}");
    run_pins::record_pins(&pool, &run_id, &blank, "user:test").unwrap();
    let stored = run_pins::latest_pins(&pool, &run_id).unwrap().unwrap();
    assert!(stored.planner_version.is_none(), "空白不得被当成有值");
}

#[test]
fn a_pinned_run_reaches_complete_and_becomes_replayable() {
    let Some(pool) = pool() else { return };
    let tag = suffix();
    let (task_id, _) = seed_task(&pool, &tag);
    let run_id = format!("run-p5-{tag}");

    // 无 pins 时：不完整、不可重放。
    let bare = capture_manifest(&pool, &identity(&tag), &RunEnvironment::default()).unwrap();
    assert!(!bare.assessment.is_complete(), "无钉定时不得声称完备");
    assert_eq!(
        bare.field_sources.get("task_input_sha256").copied(),
        Some("absent")
    );

    // 记录钉定后：采集应把来源标成 pin，且三个状态齐备。
    run_pins::record_pins(&pool, &run_id, &pins_fixture(&tag), "user:test").unwrap();
    let pinned = capture_manifest(&pool, &identity(&tag), &RunEnvironment::default()).unwrap();
    assert!(pinned.pins.is_some(), "采集必须看到钉定");
    assert_eq!(
        pinned.field_sources.get("task_input_sha256").copied(),
        Some("pin")
    );
    assert!(
        pinned.assessment.is_complete(),
        "钉定齐备后必须完备，missing={:?}",
        pinned.assessment.missing_fields
    );

    let sealed = seal_manifest(&pool, &pinned.manifest).unwrap();
    let plan = plan_replay(&pool, &sealed.manifest_sha256)
        .unwrap()
        .unwrap();
    assert_eq!(plan.readiness, "replayable");
    assert!(plan.blocking_fields.is_empty());
    assert_eq!(plan.execution_state, "NOT_EXECUTED", "可重放不等于已重放");

    // 调用方参数不能压过执行期钉定：命令行写什么都不能覆盖真实记录。
    let lying = RunEnvironment {
        task_input_sha256: Some("f".repeat(64)),
        ..RunEnvironment::default()
    };
    let from_args = capture_manifest(&pool, &identity(&tag), &lying).unwrap();
    assert_eq!(
        from_args.field_sources.get("task_input_sha256").copied(),
        Some("pin"),
        "有钉定时参数不得夺权"
    );
    assert_eq!(
        from_args.manifest.task_input_sha256, pinned.manifest.task_input_sha256,
        "采集结果必须是钉定值而不是命令行值"
    );

    let mut conn = pool.get().unwrap();
    conn.execute(
        "DELETE FROM knowledge_evidence_provenance WHERE task_id=$1",
        &[&task_id],
    )
    .unwrap();
    conn.execute(
        "DELETE FROM knowledge_feedback_candidates WHERE task_id=$1",
        &[&task_id],
    )
    .unwrap();
    conn.execute("DELETE FROM findings WHERE task_id=$1", &[&task_id])
        .unwrap();
    conn.execute("DELETE FROM research_tasks WHERE task_id=$1", &[&task_id])
        .unwrap();
    conn.execute("DELETE FROM reports WHERE task_id=$1", &[&task_id])
        .unwrap();
    // pins 不可删（触发器），测试行留在库里可接受：它们是 append-only 审计面。
}

#[test]
fn knowledge_snapshot_digest_is_derived_and_stable() {
    let Some(pool) = pool() else { return };
    // 确定性只能在**同一快照**内断言：跨调用读到并发写入的中间态不是函数不
    // 确定，而是语料在变。所以两次取值都在一个 REPEATABLE READ 事务里做。
    let mut conn = pool.get().unwrap();
    let mut tx = conn.transaction().unwrap();
    tx.execute("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ", &[])
        .unwrap();
    let first = run_pins::corpus_fingerprint(&mut tx).unwrap();
    let second = run_pins::corpus_fingerprint(&mut tx).unwrap();
    tx.rollback().unwrap();
    assert_eq!(first, second, "同快照内语料指纹必须稳定");
    assert!(!first.is_empty(), "语料指纹不得为空");

    let digest = run_pins::compute_knowledge_snapshot_digest(&pool).unwrap();
    assert_eq!(digest.len(), 64, "必须是 sha256 hex");
    assert!(
        digest
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
        "必须小写 hex"
    );

    let tag = suffix();
    let mut conn = pool.get().unwrap();
    let mut tx = conn.transaction().unwrap();
    tx.execute(
        "INSERT INTO knowledge_cards (knowledge_id, knowledge_type, title)
         VALUES ($1,'security_technique','pin fixture'), ($2,'security_technique','pin fixture')",
        &[&format!("kc-pin-src-{tag}"), &format!("kc-pin-dst-{tag}")],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO knowledge_entity_refs (entity_ref_id, entity_type, canonical_key)
         VALUES ($1,'knowledge_card',$1), ($2,'knowledge_card',$2)",
        &[&format!("kc-pin-src-{tag}"), &format!("kc-pin-dst-{tag}")],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO knowledge_relations
         (relation_id, src_id, dst_id, relation_type, relation_source, review_status)
         VALUES ($1,$2,$3,'RELATED_TO','run_pins_test','CANDIDATE')",
        &[
            &format!("krel-pin-{tag}"),
            &format!("kc-pin-src-{tag}"),
            &format!("kc-pin-dst-{tag}"),
        ],
    )
    .unwrap();
    let candidate = run_pins::corpus_fingerprint(&mut tx).unwrap();
    tx.execute(
        "UPDATE knowledge_relations SET review_status='APPROVED' WHERE relation_id=$1",
        &[&format!("krel-pin-{tag}")],
    )
    .unwrap();
    let approved = run_pins::corpus_fingerprint(&mut tx).unwrap();
    assert_ne!(
        candidate, approved,
        "reviewing a relation must change the knowledge snapshot fingerprint"
    );
    tx.rollback().unwrap();
}
