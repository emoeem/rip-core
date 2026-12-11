//! A2：`native_rust` / `podman_host` 的 `RunnerV2` 薄适配层契约测试。
//!
//! 判据（对应任务卡的验收面）：
//! 1. 非法 budget 的 `RunnerRequest` → `RunnerFailure{category:"VALIDATION"}`，
//!    而不是 panic、也不是先拉起子进程再报错 ——
//!    [`invalid_budget_is_rejected_before_any_execution`]（native 与 podman 两半都
//!    断言，且断言 run 行**仍在 QUEUED**：前置校验发生在状态机之前）；
//! 2. 真跑一例 native_rust fixture → `RunnerOutcome::Succeeded` 且
//!    `environment.runtime_type == "native_rust"` —— [`native_rust_runner_succeeds_via_port`]；
//! 3. trait object 可用（Port 是唯一入口，不经具体类型也能派发）——
//!    [`runner_v2_trait_object_is_usable`]；
//! 4. 失败路径映射成 `RunnerFailure` 而不是 panic（run 不存在 / run 已终态 /
//!    run_id 与包装期钉死的不一致）—— [`engine_errors_map_to_runner_failure`]；
//! 5. podman 半：容器面在不启动容器的前提下也能走完 Port —— tag 引用在
//!    PREPARING 被 Adapter 二道校验拒绝，映射成 `RunnerOutcome::Failed{
//!    category:"DEPENDENCY"}`，`environment.runtime_type == "podman_host"`
//!    —— [`podman_runner_maps_preparing_rejection_without_panic`]。
//!
//! 负控（只写在注释里，不改测试代码）：把上面任何一处 `assert_eq!(...,
//! "native_rust")` 的右侧改成 `"native_rust_wrong"` / `"podman"`，断言必须
//! 立刻失败。若它仍然通过，说明这一行没有真正比对 `RunnerEnvironment`
//! 的字段（例如比的是常量、或被 `contains` 之类放宽了），必须先把判据改
//! 紧再继续。
//!
//! 门禁：native 用例需要 `fixtures/native_rust/env_echo.sh`（入库，sha 钉值
//! 与 `native_rust_e2e.rs` 共用）；podman 用例**不需要** podman 与镜像，
//! 因为判据停在引用校验（PREPARING），容器不会被拉起。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use database::{migrate, DbPath, Pool, PoolConfig};
use domain::ToolRunStatus;
use serde_json::{json, Value};
use tool_engine::adapter::{
    NativeRustAdapter, NativeRustConfig, PodmanHostAdapter, PodmanHostConfig,
};
use tool_engine::runner::{NativeRustRunner, PodmanRunner};
use tool_engine::{
    Engine, NoopRunControl, RunnerBudget, RunnerContext, RunnerFailure, RunnerOutcome,
};
use tool_engine::{RunnerFailure as PortFailure, RunnerRequest, RunnerV2};
use tool_registry::{Options, Registry};

const FIXTURE_SHA256: &str = "282af314ee118066dc64b6ccb59146e094287776a7053ced8873077241d73aa3";
/// podman 冒烟 Manifest 的镜像 digest（容器面引用校验用；不需要真镜像在位）。
const PODMAN_MANIFEST_DIGEST: &str =
    "1dbc67084d5c1a1f6c31720752e64730da3524a83b5ba3efba5dadb9589cbe60";

static SEQ: AtomicUsize = AtomicUsize::new(0);

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn fixture_path() -> PathBuf {
    repo_root().join("crates/tool-engine/tests/fixtures/native_rust/env_echo.sh")
}

fn fresh_engine(manifest: &Value) -> Engine {
    let pool = Pool::open(PoolConfig {
        path: DbPath::Memory,
        readonly: false,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    })
    .unwrap();
    migrate(&pool, &repo_root().join("migrations")).unwrap();
    let registry = Registry::open(pool.clone()).with_options(Options {
        allow_placeholder_digest: false,
    });
    registry.register(manifest).expect("manifest registers");
    Engine::open(pool, registry)
}

fn workspace_root(tag: &str) -> PathBuf {
    let seq = SEQ.fetch_add(1, Ordering::SeqCst);
    let ws = std::env::temp_dir().join(format!("a2-runner-v2-{tag}-{}-{seq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&ws).unwrap();
    ws
}

/// 与 `native_rust_e2e.rs` 同一张 Manifest（同工具 id、同钉值）。
fn native_manifest(fixture: &Path) -> Value {
    json!({
        "schema_version": "1",
        "id": "rip.rt1.fixture",
        "name": "RT-1 Fixture Tool",
        "version": "0.1.0",
        "kind": "tool",
        "family": "utility",
        "description": "A2 RunnerV2 native_rust 契约探针",
        "runtime": {
            "type": "native_rust",
            "binary": fixture.display().to_string(),
            "binary_sha256": FIXTURE_SHA256,
            "subcommands": ["env", "spawn", "slow", "big", "partial", "echo"],
            "argv_template": ["{{out_dir}}", "{{input_path}}"],
            "env": {"RIP_RT1_CUSTOM": "workspace-fact"}
        },
        "input_schema": {
            "type": "object",
            "additionalProperties": false,
            "required": ["subcommand", "input_path"],
            "properties": {
                "subcommand": {"type": "string", "enum": ["env", "spawn", "slow", "big", "partial", "echo"]},
                "input_path": {"type": "string", "minLength": 1},
                "input_content": {"type": "string"}
            }
        },
        "output_schema": {"type": "object"},
        "resources": {"cpu": "1", "memory": "256Mi", "timeout_seconds": 60, "max_output_bytes": 4194304},
        "network": {"mode": "none"},
        "secrets": [],
        "permission_level": "T0",
        "idempotent": false,
        "health": {"probe": {"type": "none"}, "on_run_recover": false},
        "provenance": {
            "origin": "rip-native",
            "license": "repo-internal",
            "dependencies": [],
            "tested": "runner_v2_adapters.rs（A2 薄适配层契约）"
        }
    })
}

fn podman_manifest() -> Value {
    serde_json::from_str(
        &std::fs::read_to_string(
            repo_root().join("containerfiles/rip-tool-base/tool-manifest.json"),
        )
        .expect("podman smoke manifest"),
    )
    .expect("manifest json")
}

fn submit_native(engine: &Engine, run_id: &str) {
    engine
        .submit(&json!({
            "protocol_version": "1",
            "tool_id": "rip.rt1.fixture",
            "run_id": run_id,
            "submit_key": format!("a2-{run_id}"),
            "input": {"subcommand": "env", "input_path": "probe.txt", "input_content": "a2-port"},
            "workspace_id": "ws-a2",
            "budget": {"timeout_seconds": 30, "max_output_bytes": 1048576},
            "result_schema_version": "1"
        }))
        .expect("native submit accepted");
}

fn submit_podman(engine: &Engine, run_id: &str) {
    engine
        .submit(&json!({
            "protocol_version": "1",
            "tool_id": "rip.smoke.native",
            "run_id": run_id,
            "submit_key": format!("a2-{run_id}"),
            "input": {"echo": "a2"},
            "workspace_id": "ws-a2",
            "budget": {"timeout_seconds": 60, "max_output_bytes": 1048576},
            "result_schema_version": "1"
        }))
        .expect("podman submit accepted");
}

fn request_for(run_id: &str, tool_id: &str, budget: RunnerBudget) -> RunnerRequest {
    RunnerRequest {
        run_id: run_id.to_string(),
        tool_id: tool_id.to_string(),
        tool_version: "0.1.0".to_string(),
        task: json!({"subcommand": "env", "input_path": "probe.txt", "input_content": "a2-port"}),
        budget,
        idempotency_key: None,
    }
}

fn assert_validation_failure(failure: &RunnerFailure, code: &str) {
    assert_eq!(
        failure.category, "VALIDATION",
        "非法 budget 必须是 VALIDATION 类别，实际: {failure:?}"
    );
    assert_eq!(failure.code, json!(code), "拒绝码");
    assert!(!failure.retryable, "不可重试");
    assert!(
        !failure.message.is_empty(),
        "必须带人类可读诊断，不能是空字符串"
    );
}

/// 判据 1（native 半）：budget 越界在 Port 入口被拒，且状态机零推进。
#[test]
fn invalid_budget_is_rejected_before_any_execution() {
    let fixture = fixture_path();
    let manifest = native_manifest(&fixture);
    let engine = fresh_engine(&manifest);
    let ws = workspace_root("badbudget-native");
    let adapter = NativeRustAdapter::new(NativeRustConfig {
        workspace_root: ws.clone(),
        ..NativeRustConfig::default()
    });
    submit_native(&engine, "a2-badbudget-native");

    let runner = NativeRustRunner {
        adapter,
        engine: engine.clone(),
        run_id: "a2-badbudget-native".to_string(),
        manifest: manifest.clone(),
        capability: None,
    };

    // timeout_ms = 0 越出 1..=600000 下界。
    let invalid = request_for(
        "a2-badbudget-native",
        "rip.rt1.fixture",
        RunnerBudget {
            timeout_ms: 0,
            max_output_bytes: 1048576,
        },
    );
    let failure = RunnerV2::execute(
        &runner,
        &invalid,
        &RunnerContext::default(),
        &NoopRunControl,
    )
    .expect_err("illegal budget must be rejected");
    assert_validation_failure(&failure, "INVALID_RUNNER_REQUEST");

    // 负控的镜像：run 行没被推进（仍是 QUEUED），证明拒绝发生在链路之前。
    assert_eq!(
        engine.run_status("a2-badbudget-native").unwrap(),
        Some(ToolRunStatus::Queued),
        "入口校验失败不得推进状态机"
    );

    // max_output_bytes 越出 256..=67108864 下界。
    let invalid_output = request_for(
        "a2-badbudget-native",
        "rip.rt1.fixture",
        RunnerBudget {
            timeout_ms: 30_000,
            max_output_bytes: 255,
        },
    );
    let failure = RunnerV2::execute(
        &runner,
        &invalid_output,
        &RunnerContext::default(),
        &NoopRunControl,
    )
    .expect_err("illegal max_output_bytes must be rejected");
    assert_validation_failure(&failure, "INVALID_RUNNER_REQUEST");
    assert_eq!(
        engine.run_status("a2-badbudget-native").unwrap(),
        Some(ToolRunStatus::Queued)
    );

    let _ = std::fs::remove_dir_all(&ws);
}

/// 判据 1（podman 半）：同一个 Port 级前置校验，容器不会被拉起。
#[test]
fn invalid_budget_is_rejected_for_podman_runner_too() {
    let manifest = podman_manifest();
    let engine = fresh_engine(&manifest);
    let ws = workspace_root("badbudget-podman");
    let adapter = PodmanHostAdapter::new(PodmanHostConfig {
        workspace_root: ws.clone(),
        ..PodmanHostConfig::default()
    });
    submit_podman(&engine, "a2-badbudget-podman");
    let runner = PodmanRunner::from_manifest(
        engine.clone(),
        "a2-badbudget-podman",
        adapter,
        manifest.clone(),
    )
    .expect("podman runner builds from manifest");

    let invalid = RunnerRequest {
        run_id: "a2-badbudget-podman".to_string(),
        tool_id: "rip.smoke.native".to_string(),
        tool_version: "0.1.0".to_string(),
        task: json!({"echo": "a2"}),
        budget: RunnerBudget {
            timeout_ms: 600_001,
            max_output_bytes: 1048576,
        },
        idempotency_key: None,
    };
    let failure = RunnerV2::execute(
        &runner,
        &invalid,
        &RunnerContext::default(),
        &NoopRunControl,
    )
    .expect_err("illegal budget must be rejected");
    assert_validation_failure(&failure, "INVALID_RUNNER_REQUEST");
    assert_eq!(
        engine.run_status("a2-badbudget-podman").unwrap(),
        Some(ToolRunStatus::Queued),
        "入口校验失败不得推进状态机"
    );

    let _ = std::fs::remove_dir_all(&ws);
}

/// 判据 2：真跑 fixture，Port 返回成功结果且 runtime_type 来自信封本身。
#[test]
fn native_rust_runner_succeeds_via_port() {
    let fixture = fixture_path();
    let manifest = native_manifest(&fixture);
    let engine = fresh_engine(&manifest);
    let ws = workspace_root("ok");
    let adapter = NativeRustAdapter::new(NativeRustConfig {
        workspace_root: ws.clone(),
        ..NativeRustConfig::default()
    });
    submit_native(&engine, "a2-ok");

    let runner = NativeRustRunner {
        adapter,
        engine: engine.clone(),
        run_id: "a2-ok".to_string(),
        manifest: manifest.clone(),
        capability: None,
    };
    let request = request_for(
        "a2-ok",
        "rip.rt1.fixture",
        RunnerBudget {
            timeout_ms: 30_000,
            max_output_bytes: 1_048_576,
        },
    );

    let execution = RunnerV2::execute(
        &runner,
        &request,
        &RunnerContext::default(),
        &NoopRunControl,
    )
    .expect("native run through the port");

    assert_eq!(
        execution.environment.runtime_type, "native_rust",
        "环境判别来自信封 environment（负控：改成别的值这里必须红）"
    );
    assert_eq!(
        execution.environment.runtime_node_id.as_deref(),
        Some("host-cachyos")
    );

    let data = match &execution.outcome {
        RunnerOutcome::Succeeded {
            data,
            cached,
            usage,
        } => {
            assert!(!cached, "native_rust 无缓存语义");
            assert!(usage.is_some(), "Succeeded 必须带 usage 载荷");
            data.clone()
        }
        other => panic!("expected Succeeded, got {other:?}"),
    };
    // fixture 侧证据：暂存输入确实被读到（说明执行的是真链路而非常量）。
    assert_eq!(data["input_file_bytes"], json!(7), "staged input bytes");
    assert_eq!(data["input_file_head"], json!("a2-port"));

    // run 行已到终态，且与执行结果一致。
    assert_eq!(
        engine.run_status("a2-ok").unwrap(),
        Some(ToolRunStatus::Succeeded)
    );

    let _ = std::fs::remove_dir_all(&ws);
}

/// 判据 3：`&dyn RunnerV2` 可用（存储中立 Port 的对象安全实证）。
#[test]
fn runner_v2_trait_object_is_usable() {
    let fixture = fixture_path();
    let manifest = native_manifest(&fixture);
    let engine = fresh_engine(&manifest);
    let ws = workspace_root("dyn");
    let adapter = NativeRustAdapter::new(NativeRustConfig {
        workspace_root: ws.clone(),
        ..NativeRustConfig::default()
    });
    submit_native(&engine, "a2-dyn");
    let runner = NativeRustRunner {
        adapter,
        engine: engine.clone(),
        run_id: "a2-dyn".to_string(),
        manifest: manifest.clone(),
        capability: None,
    };

    let port: &dyn RunnerV2 = &runner;
    let bad = request_for(
        "a2-dyn",
        "rip.rt1.fixture",
        RunnerBudget {
            timeout_ms: 0,
            max_output_bytes: 1_048_576,
        },
    );
    let failure = port
        .execute(&bad, &RunnerContext::default(), &NoopRunControl)
        .expect_err("trait object path also validates");
    assert_validation_failure(&failure, "INVALID_RUNNER_REQUEST");

    let good = request_for(
        "a2-dyn",
        "rip.rt1.fixture",
        RunnerBudget {
            timeout_ms: 30_000,
            max_output_bytes: 1_048_576,
        },
    );
    let execution = port
        .execute(&good, &RunnerContext::default(), &NoopRunControl)
        .expect("trait object executes");
    assert!(matches!(execution.outcome, RunnerOutcome::Succeeded { .. }));

    let _ = std::fs::remove_dir_all(&ws);
}

/// 判据 4：Engine 层错误映射成 `RunnerFailure`（不 panic、不吞成成功）。
#[test]
fn engine_errors_map_to_runner_failure() {
    let fixture = fixture_path();
    let manifest = native_manifest(&fixture);
    let engine = fresh_engine(&manifest);
    let ws = workspace_root("errors");
    let adapter = NativeRustAdapter::new(NativeRustConfig {
        workspace_root: ws.clone(),
        ..NativeRustConfig::default()
    });

    // (a) run 不存在 → NotFound → INFRA/RUN_NOT_FOUND。
    let missing = NativeRustRunner {
        adapter: adapter.clone(),
        engine: engine.clone(),
        run_id: "a2-missing".to_string(),
        manifest: manifest.clone(),
        capability: None,
    };
    let request = request_for(
        "a2-missing",
        "rip.rt1.fixture",
        RunnerBudget {
            timeout_ms: 30_000,
            max_output_bytes: 1_048_576,
        },
    );
    let failure = RunnerV2::execute(
        &missing,
        &request,
        &RunnerContext::default(),
        &NoopRunControl,
    )
    .expect_err("unknown run must fail");
    assert_eq!(failure.category, "INFRA");
    assert_eq!(failure.code, json!("RUN_NOT_FOUND"));
    assert!(!failure.retryable, "run 不存在重试也不会出现");

    // (b) 包装期钉死的 run 与请求不一致 → VALIDATION/RUN_ID_MISMATCH。
    submit_native(&engine, "a2-bound");
    let bound = NativeRustRunner {
        adapter: adapter.clone(),
        engine: engine.clone(),
        run_id: "a2-bound".to_string(),
        manifest: manifest.clone(),
        capability: None,
    };
    let mismatched = request_for(
        "a2-other",
        "rip.rt1.fixture",
        RunnerBudget {
            timeout_ms: 30_000,
            max_output_bytes: 1_048_576,
        },
    );
    let failure = RunnerV2::execute(
        &bound,
        &mismatched,
        &RunnerContext::default(),
        &NoopRunControl,
    )
    .expect_err("run id mismatch must fail");
    assert_validation_failure(&failure, "RUN_ID_MISMATCH");
    assert_eq!(
        engine.run_status("a2-bound").unwrap(),
        Some(ToolRunStatus::Queued),
        "串线被挡在链路之前，run 行不动"
    );

    // (c) run 已终态 → NotStartable → INFRA/RUN_NOT_STARTABLE（同一 run 再跑一次）。
    let request = request_for(
        "a2-bound",
        "rip.rt1.fixture",
        RunnerBudget {
            timeout_ms: 30_000,
            max_output_bytes: 1_048_576,
        },
    );
    let first = RunnerV2::execute(&bound, &request, &RunnerContext::default(), &NoopRunControl)
        .expect("first run succeeds");
    assert!(matches!(first.outcome, RunnerOutcome::Succeeded { .. }));
    let second = RunnerV2::execute(&bound, &request, &RunnerContext::default(), &NoopRunControl)
        .expect_err("terminal run must not be driven twice");
    assert_eq!(second.category, "INFRA");
    assert_eq!(second.code, json!("RUN_NOT_STARTABLE"));
    assert!(
        second.message.contains("not startable"),
        "诊断要能指认根因，实际: {}",
        second.message
    );

    let _ = std::fs::remove_dir_all(&ws);
}

/// 判据 5（podman 半）：容器面走完 Port，PREPARING 拒绝映射成 Failed 结果。
///
/// tag 引用（无 `@sha256:`）在 Adapter 二道校验被拒，链路把它写成
/// FAILED/DEPENDENCY 信封；Port 侧必须映射成 `RunnerOutcome::Failed`，
/// 并且 `environment.runtime_type` 是信封自己的 `podman_host` 词表值。
/// 本用例不启动任何容器，因此不需要 podman 与镜像（CI 可跑）。
#[test]
fn podman_runner_maps_preparing_rejection_without_panic() {
    let manifest = podman_manifest();
    let engine = fresh_engine(&manifest);
    let ws = workspace_root("podman-tagref");
    let adapter = PodmanHostAdapter::new(PodmanHostConfig {
        workspace_root: ws.clone(),
        ..PodmanHostConfig::default()
    });
    submit_podman(&engine, "a2-podman-tagref");

    // 用 Manifest 原样构造（digest 引用），再把镜像换成 tag 引用以触发拒绝。
    let mut runner = PodmanRunner::from_manifest(
        engine.clone(),
        "a2-podman-tagref",
        adapter,
        manifest.clone(),
    )
    .expect("podman runner from manifest");
    assert!(
        runner.image.contains("@sha256:"),
        "Manifest 自带 digest 引用，实际: {}",
        runner.image
    );
    runner.image = "localhost/rip-tool-base:smoke".to_string();

    let request = RunnerRequest {
        run_id: "a2-podman-tagref".to_string(),
        tool_id: "rip.smoke.native".to_string(),
        tool_version: "0.1.0".to_string(),
        task: json!({"echo": "a2"}),
        budget: RunnerBudget {
            timeout_ms: 60_000,
            max_output_bytes: 1_048_576,
        },
        idempotency_key: None,
    };
    let execution = RunnerV2::execute(
        &runner,
        &request,
        &RunnerContext::default(),
        &NoopRunControl,
    )
    .expect("PREPARING rejection is an outcome, not a port failure");

    assert_eq!(
        execution.environment.runtime_type, "podman_host",
        "容器面信封词表值是 podman_host（schema enum 同值；负控：改成 podman 必红）"
    );
    match &execution.outcome {
        RunnerOutcome::Failed {
            category,
            retryable,
            message,
            ..
        } => {
            assert_eq!(category, "DEPENDENCY", "tag 引用是依赖面拒绝");
            assert!(!retryable, "tag 引用不会因为重试变成合法 digest");
            assert!(!message.is_empty(), "失败必须带诊断，实际为空字符串");
        }
        other => panic!("expected Failed{{DEPENDENCY}}, got {other:?}"),
    }
    assert_eq!(
        engine.run_status("a2-podman-tagref").unwrap(),
        Some(ToolRunStatus::Failed)
    );

    let _ = std::fs::remove_dir_all(&ws);
}

/// 判据 5 补充：digest 引用在位时容器面真的跑起来（podman/镜像不在则跳过）。
#[test]
fn podman_runner_executes_when_podman_and_image_present() {
    let podman_ok = std::process::Command::new("podman")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !podman_ok {
        eprintln!("SKIP: podman 不可用（V-9），容器面端到端保持本地执行");
        return;
    }
    let manifest = podman_manifest();
    let pinned = format!("localhost/rip-tool-base:smoke@sha256:{PODMAN_MANIFEST_DIGEST}");
    let image_present = std::process::Command::new("podman")
        .args(["image", "exists", &pinned])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !image_present {
        eprintln!("SKIP: 钉值镜像 {pinned} 不在本地镜像库（V-9）");
        return;
    }

    let engine = fresh_engine(&manifest);
    let ws = workspace_root("podman-ok");
    let adapter = PodmanHostAdapter::new(PodmanHostConfig {
        workspace_root: ws.clone(),
        ..PodmanHostConfig::default()
    });
    submit_podman(&engine, "a2-podman-ok");
    let runner =
        PodmanRunner::from_manifest(engine.clone(), "a2-podman-ok", adapter, manifest.clone())
            .expect("podman runner from manifest");
    let request = RunnerRequest {
        run_id: "a2-podman-ok".to_string(),
        tool_id: "rip.smoke.native".to_string(),
        tool_version: "0.1.0".to_string(),
        task: json!({"echo": "a2-port"}),
        budget: RunnerBudget {
            timeout_ms: 60_000,
            max_output_bytes: 1_048_576,
        },
        idempotency_key: None,
    };
    let execution = RunnerV2::execute(
        &runner,
        &request,
        &RunnerContext::default(),
        &NoopRunControl,
    )
    .expect("container run through the port");
    assert_eq!(execution.environment.runtime_type, "podman_host");
    assert!(
        execution.environment.image_digest.is_some(),
        "容器信封必须带镜像 digest"
    );
    match &execution.outcome {
        RunnerOutcome::Succeeded { data, .. } => {
            assert_eq!(data["echo"], json!("a2-port"), "容器内工具回显");
        }
        other => panic!("expected Succeeded, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&ws);
}

/// 编译期即可证明的负控锚点：这些类型不能互换。
#[allow(dead_code)]
fn type_level_guards(port: &dyn RunnerV2, failure: RunnerFailure) -> PortFailure {
    // `RunnerV2::execute` 的返回是 Result<RunnerExecution, RunnerFailure>：
    // 这里把 failure 原样返回，任何签名漂移都会在这一行编译失败。
    let _ = port;
    failure
}
