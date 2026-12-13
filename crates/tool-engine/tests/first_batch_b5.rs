//! P1-7d 验收（ROADMAP §2.3 P1-7d 判据原句，TOOL-CONTRACT §10.2 B5 行）：
//! rip.kb.rtis（T09）与 rip.kb.eri（T10）Adapter Manifest 指向现有入口登记，
//! rt.py 与 rtis_kb.mjs 只读调用经派发器打通（eri_adapter bridge-gate 同批实跑）；
//! RTIS 仍不作为 Tool Engine 写入口登记。经审阅的 task CLI 兼容扩展仅允许固定
//! 源码摘要，详见 TOOL-INVENTORY:161。
//! 前置：V-3（T1/T2 分界线）已裁决落盘 docs/phase1/T1-T2-BOUNDARY-RULING.md。
//! 开发库副本：migrations/dev-b5.db（*.db 已 gitignore，每次重建）。

use database::{migrate, DbPath, Pool, PoolConfig};
use domain::ToolRunStatus;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use tool_engine::adapter::{
    execute_via_engine, AdapterCall, PythonWorkerAdapter, PythonWorkerConfig, RestartPolicy,
};
use tool_engine::Engine;
use tool_registry::Registry;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn reset_dev_copy() {
    let base = repo_root().join("migrations/dev-b5.db");
    for suffix in ["", "-wal", "-shm"] {
        let mut p = base.clone().into_os_string();
        p.push(suffix);
        let p = PathBuf::from(p);
        if p.exists() {
            std::fs::remove_file(&p).unwrap_or_else(|e| panic!("remove {}: {e}", p.display()));
        }
    }
}

static ENV_SEQ: AtomicU32 = AtomicU32::new(0);

fn load_manifest(name: &str) -> Value {
    let text = std::fs::read_to_string(
        repo_root()
            .join("manifests/tools")
            .join(format!("{name}.json")),
    )
    .unwrap();
    serde_json::from_str(&text).unwrap()
}

fn adapter_for(manifest: &Value, cache_dir: &Path) -> PythonWorkerAdapter {
    let command: Vec<String> = manifest["runtime"]["command"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    let worker_name = manifest["runtime"]["worker_name"]
        .as_str()
        .unwrap()
        .to_string();
    PythonWorkerAdapter::new(PythonWorkerConfig {
        worker_name,
        command,
        working_dir: Some(repo_root()),
        restart: RestartPolicy::Pooled,
        extra_env: vec![(
            "WORKER_CACHE_DIR".to_string(),
            cache_dir.to_string_lossy().to_string(),
        )],
        inherit_environment: true,
        handshake_timeout: Duration::from_secs(10),
        // RT-2 additive 字段（未声明 venv 走现状路径零改动）。
        venv_config: None,
        venv_identity: None,
    })
}

/// B5 两件是本机 RTIS sidecar 的只读集成面：rt.py 依赖 kit 目录下的
/// knowledge.db（gitignore 运行时数据），eri_adapter 依赖 kit data/ 与
/// migrations/platform.db（同为 gitignore 运行时数据）。CI 与新机器上
/// 这些运行时数据不在，按 V-9 跳过；受控环境（本地验收）实跑。
fn rtis_runtime_ready() -> bool {
    let kit = repo_root().join("integrations/rtis");
    kit.join("knowledge.db").exists()
        && kit.join("data").exists()
        && repo_root().join("migrations/platform.db").exists()
}

#[test]
fn b5_rtis_and_eri_readonly_dispatch_end_to_end() {
    if !rtis_runtime_ready() {
        eprintln!(
            "SKIP: RTIS sidecar 运行时数据不在本地（integrations/rtis/knowledge.db、integrations/rtis/data、migrations/platform.db 均为 gitignore 运行时数据），B5 只读集成面无法实测（V-9，受控环境端到端）"
        );
        return;
    }
    reset_dev_copy();
    let pool = Pool::open(PoolConfig {
        path: DbPath::File(repo_root().join("migrations/dev-b5.db")),
        readonly: false,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    })
    .expect("open dev copy pool");
    migrate(&pool, &repo_root().join("migrations")).expect("migrations 001..005");
    let registry = Registry::open(pool.clone());
    // 生产语义直登 B5 两件（T0 只读面，V-3 裁决见 docs/phase1/）。
    registry.register(&load_manifest("rip.kb.rtis")).unwrap();
    registry.register(&load_manifest("rip.kb.eri")).unwrap();
    let engine = Engine::open(pool, registry);
    let cache_dir = std::env::temp_dir().join(format!(
        "rip-b5-cache-{}-{}",
        std::process::id(),
        ENV_SEQ.fetch_add(1, Ordering::SeqCst)
    ));

    // 判据原句 1/2：rt.py 只读调用经派发器打通（op=cli）。
    {
        let manifest = load_manifest("rip.kb.rtis");
        let adapter = adapter_for(&manifest, &cache_dir);
        engine
            .submit(&json!({
                "protocol_version": "1",
                "tool_id": "rip.kb.rtis",
                "run_id": "rn-b5-rt-py",
                "input": {"surface": "cli", "q": "kingdee", "limit": 2},
                "workspace_id": "ws-default"
            }))
            .unwrap();
        let out = execute_via_engine(AdapterCall {
            engine: &engine,
            run_id: "rn-b5-rt-py",
            adapter: &adapter,
            cancel_after: None,
        })
        .unwrap();
        let env = &out.envelope;
        assert_eq!(env.status, ToolRunStatus::Succeeded, "{:?}", env.error);
        let result = env.result.as_ref().unwrap();
        assert_eq!(result["exit_code"], 0);
        let stdout = result["stdout"].as_str().unwrap();
        assert!(
            stdout.contains("900008") || stdout.contains("kingdee"),
            "rt.py output: {stdout}"
        );
        adapter.shutdown();
    }

    // 判据原句 2/2：rtis_kb.mjs 只读调用经派发器打通（op=engine，stdin JSON）。
    {
        let manifest = load_manifest("rip.kb.rtis");
        let adapter = adapter_for(&manifest, &cache_dir);
        engine
            .submit(&json!({
                "protocol_version": "1",
                "tool_id": "rip.kb.rtis",
                "run_id": "rn-b5-kb-mjs",
                "input": {"surface": "engine", "q": "kingdee", "limit": 2},
                "workspace_id": "ws-default"
            }))
            .unwrap();
        let out = execute_via_engine(AdapterCall {
            engine: &engine,
            run_id: "rn-b5-kb-mjs",
            adapter: &adapter,
            cancel_after: None,
        })
        .unwrap();
        let env = &out.envelope;
        assert_eq!(env.status, ToolRunStatus::Succeeded, "{:?}", env.error);
        let result = env.result.as_ref().unwrap();
        assert_eq!(result["exit_code"], 0);
        let stdout = result["stdout"].as_str().unwrap();
        let parsed: Value = serde_json::from_str(stdout)
            .unwrap_or_else(|e| panic!("mjs stdout must be JSON ({e}): {stdout}"));
        assert_eq!(parsed["ok"], true, "mjs payload: {parsed}");
        assert!(
            parsed["result"]["items"].is_array(),
            "mjs payload: {parsed}"
        );
        adapter.shutdown();
    }

    // T10：eri_adapter bridge-gate 只读复查经派发器打通（task_file 物化）。
    {
        let manifest = load_manifest("rip.kb.eri");
        let adapter = adapter_for(&manifest, &cache_dir);
        engine
            .submit(&json!({
                "protocol_version": "1",
                "tool_id": "rip.kb.eri",
                "run_id": "rn-b5-eri",
                "input": {"task_json": "{\"task_id\":\"rip-b5-eri-probe\",\"objective\":\"read path probe\",\"keywords\":[\"nmap\"]}"},
                "workspace_id": "ws-default"
            }))
            .unwrap();
        let out = execute_via_engine(AdapterCall {
            engine: &engine,
            run_id: "rn-b5-eri",
            adapter: &adapter,
            cancel_after: None,
        })
        .unwrap();
        let env = &out.envelope;
        assert_eq!(env.status, ToolRunStatus::Succeeded, "{:?}", env.error);
        let result = env.result.as_ref().unwrap();
        assert_eq!(result["exit_code"], 0);
        let stdout = result["stdout"].as_str().unwrap();
        let parsed: Value = serde_json::from_str(stdout)
            .unwrap_or_else(|e| panic!("eri stdout must be JSON ({e}): {stdout}"));
        assert!(
            parsed["external_resource_review"].is_object(),
            "eri payload: {parsed}"
        );
        assert!(
            parsed["adapter"]["resolver_used"].is_string(),
            "eri adapter metadata: {parsed}"
        );
        adapter.shutdown();
    }
}

/// RTIS 生产代码默认受保护；已审阅的移植批以固定摘要作为唯一例外。
///
/// 2026-12-03 起 RTIS 的 Python 面（rt.py / rtis.py / eri_adapter.py /
/// shadow_compare.py / curation/*.py / tests/*.py）已整体移植到
/// `crates/rtis-kit`，所以这里的例外从「python 脚本的摘要」改成
/// 「Rust 实现的摘要 + 原脚本必须已删除」。判据没变：动这些文件就要重审。
#[test]
fn b5_rtis_task_cli_exception_is_pinned_and_other_assets_stay_untouched() {
    let output = Command::new("git")
        .args([
            "status",
            "--porcelain",
            "--",
            "integrations/rtis/",
            ":(exclude)integrations/rtis/curation/",
        ])
        .current_dir(repo_root())
        .output()
        .unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    // 已审阅的例外：2026-12-02 知识层七缺陷修复批（检索与遥测接线）+ 2026-12-03
    // Python→Rust 移植批（rt.py/rtis.py/eri_adapter.py/shadow_compare.py 删除、
    // rtis_mcp.mjs 改调二进制）。写的仍是 RTIS 的检索与投影面，不是登记面。
    let allowed_paths = [
        "integrations/rtis/rtis.py",
        "integrations/rtis/rt.py",
        "integrations/rtis/eri_adapter.py",
        "integrations/rtis/shadow_compare.py",
        "integrations/rtis/tests/test_task_ids.py",
        "integrations/rtis/tests/test_eri_adapter.py",
        "integrations/rtis/tests/test_rtis_regression.py",
        "integrations/rtis/rtis-bridge.js",
        "integrations/rtis/rtis_mcp.mjs",
        "integrations/rtis/synonyms.json",
        "integrations/rtis/bench_search.mjs",
        "integrations/rtis/bench_v2.mjs",
        "integrations/rtis/lexicon.json",
        "integrations/rtis/build_lexicon.mjs",
        // 2026-12-05：F5 C-1 把内核侧的 RTIS 命令行协议抽成 kit 自有的描述文件，
        // core 不再含子命令/参数名/结果键字面量。新增而非修改，正文被下面钉死。
        "integrations/rtis/adapter.json",
        // 运行期副产物：跑 eri/shadow 就会把这些文件重写一遍，不是源码改动。
        "integrations/rtis/README.md",
        "integrations/rtis/adapter_audit.jsonl",
        "integrations/rtis/shadow_report.json",
    ];
    // 技能文档（`integrations/rtis/skills/`）自 2026-12-13 起按**目录**放行。
    //
    // 为什么单独放：这条守卫的用途是「RTIS 的 CLI 协议面与登记面被私下改动时有人
    // 被拦下」——那部分由下面的 pinned_assets 固定摘要守住。而 skills/ 是**知识
    // 内容**（playbook 正文），本来就该持续增补与纠错：本轮就新增了 13 条技能、
    // 修正了 18 个技能里的失效工具路径。若把每条技能都塞进 allowed_paths 白名单，
    // 白名单会长到没人读，守卫也就失去意义。放行目录、继续钉代码，两者不冲突。
    // 反向保障：`curation/` 仍在 exclude 之外受保护，`crates/rtis-kit/*` 仍按摘要钉死。
    let is_skill_doc = |line: &str| line.contains("integrations/rtis/skills/");
    let unexpected: Vec<&str> = stdout
        .lines()
        .filter(|line| !is_skill_doc(line))
        .filter(|line| !allowed_paths.iter().any(|path| line.ends_with(path)))
        .collect();
    assert!(
        unexpected.is_empty(),
        "unexpected RTIS production asset changes outside the reviewed exception: {unexpected:?}"
    );

    // 例外的内容也被钉死：路径放行不等于内容放行，改了正文必须重新审阅并改这里的摘要。
    let pinned_assets: [(&str, &str); 5] = [
        (
            // 2026-12-10 重钉：保留 46d81c33 引入的 fts_refresh_v2 语义；
            // 本轮仅由 cargo fmt 规范化该函数的换行与参数布局，无逻辑变化。
            // 与原摘要的 token 级差异已人工复核，功能回归由 rtis-kit / rtis-search 测试覆盖。
            "crates/rtis-kit/src/poc.rs",
            "86e3eb4b59f3b32d961a30f5ce8930be405bfe3fba3a0e82dcea5332f7dfc1ab",
        ),
        (
            // 2026-12-10 重钉：cargo fmt 仅规范化静态词汇表、路径链与参数布局；
            // 数据值、分支与返回结构均未变化，逐 diff 审阅为格式变更。
            "crates/rtis-kit/src/task.rs",
            "4df212ad6c82242d0ede178fb74e8580e4e203da3cdb7e9c235cbd9c8f805d2e",
        ),
        (
            // 2026-12-05 重钉：仓库更名 research-platform → rip-core，eri.rs 的
            // rt_platform() 兜底路径随之改；仅路径字符串变更，无语义改动。
            "crates/rtis-kit/src/eri.rs",
            "6bb2a32e063aefe7d6afb9d901ecc9865f17b096bd0cac11480ff41e5a8e0a40",
        ),
        (
            // 2026-12-10 重钉：同一提交 46d81c33 把 skillRelations 的
            // `new DatabaseSync` 改为走 bridge().db()（库文件被替换后能重开句柄），
            // 缓存从进程内永久改为 60s TTL；协议面方法名与返回结构未变。
            "integrations/rtis/rtis_mcp.mjs",
            "692214673960ad6dc2967ee729504d15793eb73b650d2e4fa0f6d776dde16821",
        ),
        (
            // 2026-12-05 新增：kit 对内核暴露的只读协议（F5 C-1）。改这份文件
            // 等于改内核与 RTIS 之间的契约，必须重审并更新摘要。
            "integrations/rtis/adapter.json",
            "f90367e3aa9608683cdf62767bd5b7a3fe0530d4b0f09074ee086c4a2481e582",
        ),
    ];
    for (path, expect) in pinned_assets {
        let actual = tool_registry::hash::sha256_hex(
            &std::fs::read(repo_root().join(path)).unwrap_or_else(|e| panic!("read {path}: {e}")),
        );
        assert_eq!(
            actual, expect,
            "reviewed RTIS asset {path} drifted; re-review and pin the new source digest"
        );
    }

    // 移植后的判据 1/3：Python 面必须已从 RTIS kit 消失（残留即回退的证据）。
    for gone in [
        "integrations/rtis/rt.py",
        "integrations/rtis/rtis.py",
        "integrations/rtis/eri_adapter.py",
        "integrations/rtis/shadow_compare.py",
        "integrations/rtis/tests/test_task_ids.py",
    ] {
        assert!(
            !repo_root().join(gone).exists(),
            "ported python surface must be gone: {gone}"
        );
    }
    // 移植后的判据 2/3：Rust 实现与只读引擎在位（防测试空转）。
    for p in [
        "crates/rtis-kit/src/poc.rs",
        "crates/rtis-kit/src/task.rs",
        "crates/rtis-kit/src/eri.rs",
        "crates/rtis-kit/src/shadow.rs",
        "crates/rtis-kit/src/curation.rs",
        "integrations/rtis/rtis_kb.mjs",
    ] {
        assert!(repo_root().join(p).is_file(), "missing: {p}");
    }
    // 移植后的判据 3/3：tool manifest 不再指向 .py 入口（写路径与只读入口都算）。
    let found = std::fs::read_dir(repo_root().join("manifests/tools")).unwrap();
    for entry in found.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        assert!(
            !name.contains("rtis.py") && !name.contains("rt.py"),
            "write-path entrypoints must not be registered: {name}"
        );
        if !name.starts_with("rip.kb.") || !name.ends_with(".json") {
            continue;
        }
        let body = std::fs::read_to_string(entry.path()).unwrap();
        assert!(
            !body.contains("integrations/rtis/rt.py")
                && !body.contains("integrations/rtis/eri_adapter.py")
                && !body.contains("integrations/rtis/rtis.py"),
            "{name} still points at a deleted python entrypoint"
        );
    }
    // V-3 裁决文档已落盘（登记前定稿的判据）。
    assert!(
        repo_root()
            .join("docs/phase1/T1-T2-BOUNDARY-RULING.md")
            .is_file(),
        "V-3 ruling must exist before B5 registration"
    );
}
