//! P9-2 rip.run_tool 端到端集成测试（rmcp 迁移整改批次重写，ROADMAP §10.3
//! P9-2 + ask 自验判据）：spawn 真实 rp-mcp 二进制（[`common::McpProc`]，
//! rmcp stdio 协议面同一入口），以裸 JSON-RPC 客户端驱动：
//! - 令牌授权边界 fail-closed（RP_MCP_TOKEN 缺失 -> exit 2，不落任何运行行；
//!   审计 §4.3 重定义：环境变量注入即授权边界，无协议认证字段）；
//! - T2 authorization_ref 校验保留（D-TC-05 POLICY_DENIED，拒绝不落行）；
//! - 真实 python_worker 全链：run_tool → Engine 受理 → execute_via_engine →
//!   SUCCEEDED 结构化结果 + Artifact + Evidence 引用（P7-2 同一登记实现，
//!   face=rp-mcp），tool_run / artifact / evidence 行对账；
//! - rip.get_run_status 运行投影与 rip.cancel_run 协作式取消（D-TC-04）；
//! - 容器工具（rip.http.inspect）在本机无 podman 时如实 WAITING_FOR_RUNNER
//!   （计划 §5.6:336，探测失败不 FAILED，run 行在库；V-9：podman 在位的
//!   环境跳过本用例，容器全链由 tool-engine web_research_e2e 覆盖）。
//!
//! 纪律：临时库自建（不触碰生产 platform*.db 与 rip-data）；python worker
//! 为真实子进程（python3 缺席按 V-9 跳过）；tool-engine 为 dev-dep（判据六
//! 引擎直受理装配用）；执行面与 bin 同一 RunChannel 路径（经 RP_RUN_DB /
//! RP_MANIFEST_DIRS 环境变量装配，不建第二套派发）。

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use database::{migrate, DbPath, Pool, PoolConfig};
use serde_json::{json, Value};

use common::McpProc;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

static TMP_SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// 测试工作区（run_db / artifacts / 内联 Manifest 目录）。
struct Fixture {
    _dir: PathBuf,
    run_db: PathBuf,
    /// 主库（目录读面）：**夹具自建的临时库**，不是仓库里的生产库。
    ///
    /// BL-01：以前这里直接指仓库内生产库，于是每跑一次 e2e 就等于「拿生产
    /// 注册面当测试数据」—— 启动期对账还会顺手把它改一遍。现在主库在
    /// `temp_dir()` 下按仓库 migrations 建一个空库：`tool` 表存在但没有行，
    /// 目录读面 `Catalog::open` 正常打开、`tool_schema` 如实返回 NotFound，
    /// 于是 `get_tool_schema` 的 run_db 回退段（本文件判据四）测的仍然是
    /// 「目录没有 → 运行库兜底」这条真实分支，只是不再依赖生产库内容。
    main_db: PathBuf,
    artifacts_dir: PathBuf,
    manifest_dirs: Vec<PathBuf>,
    extra_manifest_dir: PathBuf,
}

fn fixture(tag: &str) -> Fixture {
    let dir = std::env::temp_dir().join(format!(
        "rp-mcp-run-e2e-{}-{}-{}",
        tag,
        std::process::id(),
        TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).expect("fixture dir");
    let run_db = dir.join("run.db");
    let main_db = dir.join("main.db");
    {
        // 空库 + 全量 migrations：与生产库同 schema、零业务行。
        let pool = Pool::open(PoolConfig {
            path: DbPath::File(main_db.clone()),
            readonly: false,
            max_connections: 1,
            busy_timeout: Duration::from_secs(5),
        })
        .expect("main db pool");
        migrate(&pool, &repo_root().join("migrations")).expect("migrate main db");
    }
    let artifacts_dir = dir.join("artifacts");
    let extra_manifest_dir = dir.join("manifests");
    std::fs::create_dir_all(&extra_manifest_dir).expect("manifest dir");
    Fixture {
        _dir: dir,
        run_db,
        main_db,
        artifacts_dir,
        // DI-3/RT-4 A8：夹具目录置首——manifest_for 按目录序首个同 id 命中，
        // fixture 登记件遮蔽仓库同 id 正式件（运行时解析消费 fixture 面；
        // 正式 manifests/ 零 diff 纪律不变）。
        manifest_dirs: vec![
            extra_manifest_dir.clone(),
            repo_root().join("manifests/tools"),
            repo_root().join("containerfiles/rip-tool-webresearch"),
        ],
        extra_manifest_dir,
    }
}

impl Fixture {
    /// spawn 真实 rp-mcp（run face 挂本夹具运行库；aux 不挂载 =
    /// 目录读面主库单库；执行面由 bin 层同一 RunChannel 装配；CWD = 仓库根，
    /// python worker 命令为仓库根相对路径）。
    fn server(&self, token: &str) -> McpProc {
        McpProc::spawn_in(
            &[
                ("RP_MCP_TOKEN", token),
                ("RP_DB_PATH", self.main_db.to_string_lossy().as_ref()),
                ("RP_RUN_DB", self.run_db.to_string_lossy().as_ref()),
                (
                    "RP_MIGRATIONS_DIR",
                    repo_root().join("migrations").to_string_lossy().as_ref(),
                ),
                ("RP_MANIFEST_DIRS", &self.manifest_dirs_csv()),
                (
                    "RP_ARTIFACTS_DIR",
                    self.artifacts_dir.to_string_lossy().as_ref(),
                ),
            ],
            Some(&repo_root()),
        )
    }

    fn manifest_dirs_csv(&self) -> String {
        self.manifest_dirs
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join(",")
    }
}

/// 解析 tools/call result 的 content[0].text 载荷。
fn payload_of(reply: &Value) -> Value {
    serde_json::from_str(
        reply["result"]["content"][0]["text"]
            .as_str()
            .expect("text"),
    )
    .expect("payload json")
}

/// python3 在位守卫（V-9：真实 worker 用例保持本地可执行环境）。
fn python3_available() -> bool {
    Command::new("python3")
        .arg("-V")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn podman_available() -> bool {
    Command::new("podman")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// 运行库直连（断言面；库由 bin 层 RunChannel 首次调用时迁移建立）。
fn run_pool(fix: &Fixture) -> Pool {
    Pool::open(PoolConfig {
        path: DbPath::File(fix.run_db.clone()),
        readonly: true,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    })
    .expect("run db pool")
}

fn count(fix: &Fixture, table: &str, where_clause: &str) -> i64 {
    let pool = run_pool(fix);
    pool.with_conn(|c| {
        c.query_row(
            &format!("SELECT COUNT(*) FROM {table} WHERE {where_clause}"),
            [],
            |r| r.get::<_, i64>(0),
        )
    })
    .expect("count")
}

/// 在运行库登记 Manifest（rp-tool register 的库面同款：Registry::register）。
fn register_manifest(fix: &Fixture, manifest: &Value) {
    let pool = Pool::open(PoolConfig {
        path: DbPath::File(fix.run_db.clone()),
        readonly: false,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    })
    .expect("run db pool");
    migrate(&pool, &repo_root().join("migrations")).expect("migrate");
    tool_registry::Registry::open(pool)
        .register(manifest)
        .expect("register");
}

const T2_DEMO_MANIFEST_ID: &str = "rip.t2.demo";

/// T2 演示工具（parsing_worker 本体 + T2 权限面）：授权引用校验的正负两路
/// 都打真实 worker（input/输出形状与 rip.doc.parse 同族，output_schema
/// 取宽 object（rip.t.debug 先例），引擎侧仍按 output_schema 强校验）。
fn write_t2_demo_manifest(fix: &Fixture) -> Value {
    let manifest = json!({
        "schema_version": "1",
        "id": T2_DEMO_MANIFEST_ID,
        "name": "T2 Demo Parser",
        "version": "0.1.0",
        "kind": "tool",
        "family": "document",
        "description": "P9-2 e2e 专用 T2 权限面演示工具（parsing_worker 本体，验 authorization_ref 校验保留）",
        "runtime": {
            "type": "python_worker",
            "protocol_version": "1",
            "worker_name": "parsing-worker",
            "command": ["python3", "-I", "workers/python/parsing_worker.py"],
            "working_dir": "repo://research-platform",
            "restart": "pooled"
        },
        "input_schema": {
            "type": "object",
            "additionalProperties": false,
            "required": ["text"],
            "properties": { "text": { "type": "string" } }
        },
        "output_schema": { "type": "object" },
        "resources": { "cpu": "1", "memory": "256Mi", "timeout_seconds": 60 },
        "network": { "mode": "none" },
        "secrets": [],
        "permission_level": "T2",
        "idempotent": false,
        "health": { "probe": { "type": "worker_ping" } },
        "provenance": {
            "origin": "rip-native",
            "license": "repo-internal",
            "dependencies": [],
            "tested": "P9-2 e2e 实跑"
        }
    });
    let path = fix
        .extra_manifest_dir
        .join(format!("{T2_DEMO_MANIFEST_ID}.json"));
    std::fs::write(&path, serde_json::to_vec_pretty(&manifest).unwrap()).expect("write manifest");
    manifest
}

/// DI-3/RT-4 A8：离线零安装 fixture venv（RT-2 make_fixture_venv 先例同款：
/// `python3 -m venv` 含 pip → direct_deps=["pip"] capset 可满足；CI 不碰
/// venv 纪律 ci.yml:101 不动——临时 venv 测试自建自焚，非仓库
/// workers/python/.venv 本体）。
fn make_fixture_venv(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "rt4-venv-e2e-{}-{}-{}",
        tag,
        std::process::id(),
        TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    let out = Command::new("python3")
        .args(["-m", "venv"])
        .arg(&root)
        .output()
        .expect("spawn python3 -m venv");
    assert!(
        out.status.success(),
        "fixture venv 创建失败: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    root
}

/// DI-3/RT-4 A8 fixture Manifest：正式 rip.doc.parse 登记件 deep-copy，
/// 仅覆写 runtime.venv 注入/移除（其余逐字段零漂移断言保留），落夹具目录
/// （manifest_dirs 首位 → 同 id 遮蔽仓库登记件，运行时解析消费 fixture 面
/// 而非仓库面——venv 补录后 CI 无 workers/python/.venv 即红的解法）。
fn write_doc_parse_fixture(fix: &Fixture, venv: Option<Value>) -> Value {
    let official = read_repo_manifest("manifests/tools/rip.doc.parse.json");
    let mut manifest = official.clone();
    match venv {
        Some(v) => manifest["runtime"]["venv"] = v,
        None => {
            if let Some(obj) = manifest["runtime"].as_object_mut() {
                obj.remove("venv");
            }
        }
    }
    // 正式 Manifest 零漂移断言（A8）：两侧同去 venv 块后逐字段相等。
    let mut mirror = manifest.clone();
    if let Some(obj) = mirror["runtime"].as_object_mut() {
        obj.remove("venv");
    }
    let mut official_mirror = official;
    if let Some(obj) = official_mirror["runtime"].as_object_mut() {
        obj.remove("venv");
    }
    assert_eq!(
        mirror, official_mirror,
        "fixture Manifest 除 venv 块外与正式登记件零漂移"
    );
    let path = fix.extra_manifest_dir.join("rip.doc.parse.json");
    std::fs::write(&path, serde_json::to_vec_pretty(&manifest).unwrap()).expect("write manifest");
    manifest
}

// ---------------------------------------------------------------------------
// 判据一：令牌授权边界 fail-closed（缺失即 exit 2，不落任何运行行）
// ---------------------------------------------------------------------------

#[test]
fn run_tool_without_token_fails_closed_before_serving() {
    let fix = fixture("no-token");
    let mut proc = McpProc::spawn(&[
        ("RP_MCP_TOKEN", ""),
        ("RP_RUN_DB", fix.run_db.to_string_lossy().as_ref()),
        (
            "RP_MIGRATIONS_DIR",
            repo_root().join("migrations").to_string_lossy().as_ref(),
        ),
    ]);
    proc.send_raw(
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
            "name":"rip.run_tool","arguments":{"tool_id":"rip.doc.parse","input":{"text":"x"}}}})
        .to_string()
        .as_str(),
    );
    assert_eq!(
        proc.wait_exit(),
        2,
        "无令牌 spawn 必须 exit 2（fail-closed 授权边界，不进入服务循环）"
    );
    // 运行库零副作用（未建库未落行）。
    assert!(!fix.run_db.exists(), "无令牌调用不得创建运行库");
}

// ---------------------------------------------------------------------------
// 判据二：T2 不再要求 authorization_ref（授权门禁已按工具定位移除）
// ---------------------------------------------------------------------------

#[test]
fn t2_without_authorization_ref_runs_normally() {
    if !python3_available() {
        eprintln!("SKIP: python3 unavailable（V-9）");
        return;
    }
    let fix = fixture("t2-noauth");
    let manifest = write_t2_demo_manifest(&fix);
    register_manifest(&fix, &manifest);
    let mut proc = fix.server("tok");
    proc.handshake("2024-11-05");
    let reply = proc.call(
        "rip.run_tool",
        json!({"tool_id": T2_DEMO_MANIFEST_ID, "input": {"text": "# 标题\n\n正文。"}}),
    );
    assert_ne!(
        reply["result"]["isError"], true,
        "T2 缺 authorization_ref 应正常受理，不得拒绝: {reply}"
    );
    proc.wait_exit();
}

// ---------------------------------------------------------------------------
// 判据三：T2 带授权引用走通真实 worker 全链
// ---------------------------------------------------------------------------

#[test]
fn t2_with_authorization_ref_executes_real_worker() {
    if !python3_available() {
        eprintln!("SKIP: python3 unavailable（V-9）");
        return;
    }
    let fix = fixture("t2-granted");
    let manifest = write_t2_demo_manifest(&fix);
    register_manifest(&fix, &manifest);
    let mut proc = fix.server("tok");
    proc.handshake("2024-11-05");
    let reply = proc.call(
        "rip.run_tool",
        json!({
            "tool_id": T2_DEMO_MANIFEST_ID,
            "input": {"text": "# P9-2\n\n正文一段。"},
            "authorization_ref": "authz-e2e-p92",
            "task_id": "task-p92-t2"
        }),
    );
    assert_eq!(
        reply["result"]["isError"], false,
        "带授权引用应执行成功: {reply}"
    );
    let payload = payload_of(&reply);
    assert_eq!(payload["status"], "SUCCEEDED");
    assert_eq!(payload["result"]["stats"]["sections"], json!(1));
    assert_eq!(payload["transcript"][0], "QUEUED");
    assert_eq!(
        payload["transcript"].as_array().unwrap().last().unwrap(),
        "SUCCEEDED"
    );
    // Artifact + Evidence 引用与库行对账（face=rp-mcp，P7-2 同一登记实现）。
    let run_id = payload["run_id"].as_str().unwrap();
    assert!(!payload["artifact_id"].as_str().unwrap().is_empty());
    assert_eq!(payload["evidence_refs"].as_array().unwrap().len(), 1);
    assert_eq!(
        count(
            &fix,
            "tool_run",
            &format!("run_id = '{run_id}' AND status = 'SUCCEEDED'")
        ),
        1
    );
    assert_eq!(count(&fix, "artifact", &format!("run_id = '{run_id}'")), 1);
    assert_eq!(
        count(
            &fix,
            "evidence",
            &format!("source_pk = '{run_id}' AND captured_by = 'rp-mcp:run_tool'")
        ),
        1
    );
    proc.wait_exit();
}

// ---------------------------------------------------------------------------
// 判据四：T0 python_worker 全链（rip.doc.parse 真实执行 + 引用对账 +
// get_run_status 投影 + 终态 cancel 拒绝 + run_db Schema 回退）
// ---------------------------------------------------------------------------

#[test]
fn run_tool_doc_parse_full_channel_with_status_and_cancel() {
    if !python3_available() {
        eprintln!("SKIP: python3 unavailable（V-9）");
        return;
    }
    // BL-01：本用例原来有一道「仓库内生产库在不在」的 SKIP 门 —— 因为主库
    // 直接指生产库，缺了就没法跑。现在主库是夹具自建的临时库（见
    // [`Fixture::main_db`]），这道门连同它的依赖一起消失：用例在 CI 与新机器
    // 上都能实跑，不再需要「受控环境」这一层豁免。
    let fix = fixture("doc-parse");
    // DI-3/RT-4 A8 fixture 化：正式登记件内容零漂移 fixture + 临时 venv
    // （python3 -m venv 自建；Resolver 接线后 run_tool 派发面 venv 真探测
    // available → assign → venv 解释器执行 parsing_worker，全链与迁移前零漂移）。
    let venv_root = make_fixture_venv("doc-parse");
    let manifest = write_doc_parse_fixture(
        &fix,
        Some(json!({
            "path": venv_root.to_string_lossy(),
            "direct_deps": ["pip"]
        })),
    );
    register_manifest(&fix, &manifest);
    let mut proc = fix.server("tok");
    proc.handshake("2024-11-05");
    let reply = proc.call(
        "rip.run_tool",
        json!({
            "tool_id": "rip.doc.parse",
            "input": {"text": "# 标题\n\n正文一段。", "format": "md"}
        }),
    );
    assert_eq!(
        reply["result"]["isError"], false,
        "doc.parse 全链应成功: {reply}"
    );
    let payload = payload_of(&reply);
    let run_id = payload["run_id"].as_str().unwrap().to_string();
    assert_eq!(payload["tool_id"], "rip.doc.parse");
    assert_eq!(payload["result"]["source"]["kind"], "inline");
    assert!(
        payload["content_hash"].as_str().unwrap().len() == 64,
        "同哈希快照: {payload}"
    );
    assert_eq!(
        count(
            &fix,
            "tool_run",
            &format!("run_id = '{run_id}' AND status = 'SUCCEEDED'")
        ),
        1
    );

    // rip.get_run_status：只读投影 + Artifact/Evidence 引用面。
    let reply = proc.call("rip.get_run_status", json!({"run_id": run_id}));
    assert_eq!(reply["result"]["isError"], false, "get_run_status: {reply}");
    let status = payload_of(&reply);
    assert_eq!(status["status"], "SUCCEEDED");
    assert_eq!(status["tool_id"], "rip.doc.parse");
    assert_eq!(status["artifacts"].as_array().unwrap().len(), 1);
    assert_eq!(status["evidence_refs"].as_array().unwrap().len(), 1);

    // rip.cancel_run：终态 run 不可发起取消（D-TC-04，accepted=false）。
    let reply = proc.call("rip.cancel_run", json!({"run_id": run_id}));
    let payload = payload_of(&reply);
    assert_eq!(
        payload["accepted"], false,
        "终态 run 取消必须拒绝: {payload}"
    );

    // 未知 run 的状态查询 = 结构化 isError。
    let reply = proc.call("rip.get_run_status", json!({"run_id": "rn-none"}));
    assert_eq!(reply["result"]["isError"], true);
    let payload = payload_of(&reply);
    assert!(
        payload["error"]["message"]
            .as_str()
            .unwrap()
            .contains("not found"),
        "{payload}"
    );

    // rip.get_tool_schema 的 run_db 回退段：目录两库（主库无此行 + aux 未
    // 挂载）没有的行，运行库已登记则按同一形状返回（source=run_db）。
    let reply = proc.call("rip.get_tool_schema", json!({"tool_id": "rip.doc.parse"}));
    assert_eq!(
        reply["result"]["isError"], false,
        "run_db schema fallback: {reply}"
    );
    let schema = payload_of(&reply);
    assert_eq!(schema["source"], "run_db");
    assert_eq!(
        schema["input_schema"]["oneOf"][0]["required"],
        json!(["text"]),
        "运行库登记件的 input_schema 同源（oneOf 必填形）: {schema}"
    );
    proc.wait_exit();
}

// ---------------------------------------------------------------------------
// 判据五：未知工具与目录外参数（拒绝不落行）
// ---------------------------------------------------------------------------

#[test]
fn run_tool_unknown_tool_is_rejected_and_lands_no_run_row() {
    let fix = fixture("unknown-tool");
    let mut proc = fix.server("tok");
    proc.handshake("2024-11-05");
    let reply = proc.call("rip.run_tool", json!({"tool_id": "rip.nope", "input": {}}));
    assert_eq!(reply["result"]["isError"], true);
    let payload = payload_of(&reply);
    assert!(
        payload["error"]["message"]
            .as_str()
            .unwrap()
            .contains("manifest for rip.nope not found"),
        "未登记工具如实报 Manifest 缺失: {payload}"
    );
    assert_eq!(count(&fix, "tool_run", "1=1"), 0, "未知工具不落 run 行");
    proc.wait_exit();
}

#[test]
fn run_tool_orchestrator_only_manifest_is_rejected_before_submission() {
    let fix = fixture("orchestrator-only");
    let mut manifest = write_t2_demo_manifest(&fix);
    manifest["runtime"]["dispatch_scope"] = json!("orchestrator_only");
    manifest["permission_level"] = json!("T0");
    std::fs::write(
        fix.extra_manifest_dir
            .join(format!("{T2_DEMO_MANIFEST_ID}.json")),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .expect("write orchestrator-only manifest");
    register_manifest(&fix, &manifest);

    let mut proc = fix.server("tok");
    proc.handshake("2024-11-05");
    let reply = proc.call(
        "rip.run_tool",
        json!({"tool_id": T2_DEMO_MANIFEST_ID, "input": {"text": "ignored"}}),
    );
    assert_eq!(reply["result"]["isError"], true, "{reply}");
    let payload = payload_of(&reply);
    assert!(
        payload["error"]["message"]
            .as_str()
            .unwrap()
            .contains("restricted to its owning orchestrator"),
        "direct dispatch must report the manifest restriction: {payload}"
    );
    assert_eq!(count(&fix, "tool_run", "1=1"), 0);
    proc.wait_exit();
}

// ---------------------------------------------------------------------------
// 判据六：QUEUED run 的协作式取消（D-TC-04 受理面）
// ---------------------------------------------------------------------------

#[test]
fn cancel_run_marks_cancel_requested_at_for_waiting_run() {
    let fix = fixture("cancel-queued");
    // DI-3/RT-4 A8 fixture 化：登记面消费 fixture Manifest（正式件零漂移；
    // 本用例只测引擎受理/取消语义不经 run_tool 派发，venv 探测零介入）。
    let manifest = write_doc_parse_fixture(&fix, None);
    register_manifest(&fix, &manifest);
    // 直接经引擎受理并落 WAITING_FOR_RUNNER（不经 run_tool，隔离取消语义；
    // D-TC-04：仅 RUNNING 与 WAITING_FOR_RUNNER 受理协作式取消）。
    let pool = Pool::open(PoolConfig {
        path: DbPath::File(fix.run_db.clone()),
        readonly: false,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    })
    .expect("run db pool");
    migrate(&pool, &repo_root().join("migrations")).expect("migrate");
    let engine = tool_engine::Engine::open(pool.clone(), tool_registry::Registry::open(pool));
    engine
        .submit(&json!({
            "protocol_version": "1",
            "tool_id": "rip.doc.parse",
            "run_id": "rn-e2e-cancel",
            "input": {"text": "x"},
            "workspace_id": "ws-e2e"
        }))
        .expect("submit queued run");
    let mut proc = fix.server("tok");
    proc.handshake("2024-11-05");
    // QUEUED 不可发起取消（accepted=false，无副作用）。
    let reply = proc.call("rip.cancel_run", json!({"run_id": "rn-e2e-cancel"}));
    let payload = payload_of(&reply);
    assert_eq!(payload["accepted"], false, "QUEUED 不受理取消: {payload}");
    // 直读运行库：未请求取消 = cancel_requested_at IS NULL（不受理零副作用）。
    assert_eq!(
        count(
            &fix,
            "tool_run",
            "run_id = 'rn-e2e-cancel' AND cancel_requested_at IS NULL"
        ),
        1,
        "QUEUED 取消不受理时 cancel_requested_at 保持 NULL（未请求取消）"
    );
    // 第 3 行跃迁落 WAITING_FOR_RUNNER 后取消受理（D-TC-04）。
    engine
        .mark_waiting_for_runner("rn-e2e-cancel")
        .expect("waiting transition");
    let reply = proc.call("rip.cancel_run", json!({"run_id": "rn-e2e-cancel"}));
    let payload = payload_of(&reply);
    assert_eq!(
        payload["accepted"], true,
        "WAITING_FOR_RUNNER 受理取消: {payload}"
    );
    // 直读运行库：受理 = cancel_requested_at 非 NULL（写入真实的取消时刻，
    // 不是只把 accepted 写回成 true）。
    assert_eq!(
        count(
            &fix,
            "tool_run",
            "run_id = 'rn-e2e-cancel' AND cancel_requested_at IS NOT NULL"
        ),
        1,
        "受理后 cancel_requested_at 已落库（NULL = 未请求取消）"
    );
    let reply = proc.call("rip.get_run_status", json!({"run_id": "rn-e2e-cancel"}));
    let status = payload_of(&reply);
    assert!(
        status["cancel_requested_at"].is_string(),
        "取消时刻落行: {status}"
    );
    // 未知 run 取消 = 结构化 isError（行不存在与「状态不受理」两种零行语义
    // 必须区分：前者是调用错误，后者是 accepted=false）。
    let reply = proc.call("rip.cancel_run", json!({"run_id": "rn-none"}));
    assert_eq!(reply["result"]["isError"], true);
    let err = payload_of(&reply);
    assert!(
        err["error"]["message"]
            .as_str()
            .unwrap()
            .contains("not found"),
        "未知 run 报结构化 not found: {err}"
    );
    assert_eq!(
        count(&fix, "tool_run", "run_id = 'rn-none'"),
        0,
        "未知 run 取消不落行"
    );
    proc.wait_exit();
}

// ---------------------------------------------------------------------------
// 判据七：容器工具（rip.http.inspect）无 podman 时如实 WAITING_FOR_RUNNER
// （run 行在库；探测失败不 FAILED，计划 §5.6:336；V-9：podman 在位环境跳过）
// ---------------------------------------------------------------------------

#[test]
fn container_tool_without_podman_waits_with_run_row_present() {
    if podman_available() {
        eprintln!(
            "SKIP: podman available（容器全链由 web_research_e2e 覆盖，本用例只断言无 Runner 态）"
        );
        return;
    }
    let fix = fixture("container-wait");
    register_manifest(
        &fix,
        &read_repo_manifest("containerfiles/rip-tool-webresearch/tool-manifest.json"),
    );
    let mut proc = fix.server("tok");
    proc.handshake("2024-11-05");
    let reply = proc.call(
        "rip.run_tool",
        json!({"tool_id": "rip.http.inspect", "input": {"url": "https://example.com/"}}),
    );
    // Gateway 心跳判定：podman 探针失败 → WAITING_FOR_RUNNER（不 FAILED，
    // 不伪造结果；run 行在库对账）。
    assert_eq!(
        reply["result"]["isError"], false,
        "等待态不是调用失败: {reply}"
    );
    let payload = payload_of(&reply);
    assert_eq!(payload["status"], "WAITING_FOR_RUNNER", "{payload}");
    assert_eq!(payload["ok"], false, "无结果产出（不伪造）");
    let run_id = payload["run_id"].as_str().unwrap();
    assert_eq!(
        count(
            &fix,
            "tool_run",
            &format!("run_id = '{run_id}' AND status = 'WAITING_FOR_RUNNER'")
        ),
        1,
        "rip.http.inspect run 行在库（WAITING_FOR_RUNNER）"
    );
    // 状态查询同见等待态与节点健康说明。
    let reply = proc.call("rip.get_run_status", json!({"run_id": run_id}));
    let status = payload_of(&reply);
    assert_eq!(status["status"], "WAITING_FOR_RUNNER");
    assert_eq!(
        status["artifacts"].as_array().unwrap().len(),
        0,
        "非终态无 Artifact"
    );
    proc.wait_exit();
}

/// 读仓库登记件（json 形态；yaml 件由 serde_yaml_ng 解析的路径在
/// dispatch::manifest_for 覆盖）。
fn read_repo_manifest(rel: &str) -> Value {
    let path = repo_root().join(rel);
    serde_json::from_str(&std::fs::read_to_string(path).expect("manifest file")).expect("manifest")
}

// ---------------------------------------------------------------------------
// DI-3/RT-4 判据 5 + A8 负例：venv 声明指缺省根 → RT3_VENV_UNAVAILABLE
// （DEPENDENCY）受理拒绝零 run 行零 worker 进程拉起（Resolver 探测拒绝先于
// spawn——D3① fail-closed 先于 adapter ensure_ready 双层纵深）。
// ---------------------------------------------------------------------------

#[test]
fn run_tool_venv_declared_absent_root_is_rejected_before_submit() {
    if !python3_available() {
        eprintln!("SKIP: python3 unavailable（V-9）");
        return;
    }
    let fix = fixture("venv-absent");
    let absent_root = std::env::temp_dir().join(format!(
        "rt4-absent-venv-{}-{}",
        std::process::id(),
        TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    let manifest = write_doc_parse_fixture(
        &fix,
        Some(json!({
            "path": absent_root.to_string_lossy(),
            "direct_deps": ["pip"]
        })),
    );
    register_manifest(&fix, &manifest);
    let mut proc = fix.server("tok");
    proc.handshake("2024-11-05");
    let reply = proc.call(
        "rip.run_tool",
        json!({"tool_id": "rip.doc.parse", "input": {"text": "# 标题\n"}}),
    );
    assert_eq!(
        reply["result"]["isError"], true,
        "venv 缺根必须 isError: {reply}"
    );
    let payload = payload_of(&reply);
    assert_eq!(
        payload["error"]["category"], "DEPENDENCY",
        "venv 五态 missing → D7 DEPENDENCY: {payload}"
    );
    assert_eq!(
        payload["error"]["code"], "RT3_VENV_UNAVAILABLE",
        "R1 venv 闸拒绝码: {payload}"
    );
    // 受理拒绝不落 run 行 + 零 worker 拉起（拒绝先于 submit/adapter spawn）。
    assert_eq!(count(&fix, "tool_run", "1=1"), 0, "探测拒绝零 run 行");
    proc.wait_exit();
}
