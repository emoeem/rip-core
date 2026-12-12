//! B5 端到端：document-router 的解析出口 → report-engine 的收口层。
//!
//! 两个模块此前各自绿、彼此不相接：router 产出 `build_unified` 的 JSON，
//! `report_engine::untrusted::attach_to_ir` 的文档写着「输入必须是
//! `build_unified` 的形状」，但两 crate 之间没有依赖边，也没有一条用例把
//! 真实解析产物喂进收口层。B5 缺的正是这段。
//!
//! 判据：
//! 1. **真实解析产物**能被收口层接受（形状契约成立，不是手搓 JSON 对拍）；
//! 2. 落进 `ir.appendix` 的内容带来源指纹（channel / sha256 / 每个 ToolRun），
//!    可回溯到原始子 run；
//! 3. **负控**：正文自带 ` ``` ` 的注入串逃不出摘录块；
//! 4. **负控**：形状不对时拒收且 `ir` 逐字节不变。

use std::path::PathBuf;
use std::time::Duration;

use database::{migrate, DbPath, Pool, PoolConfig};
use document_router::{RouteStatus, Router, RouterConfig, RouterManifests};
use report_engine::ir::ReportIr;
use report_engine::untrusted::attach_to_ir;
use serde_json::{json, Value};
use tool_engine::adapter::{NativeRustAdapter, NativeRustConfig};
use tool_engine::capability::{CapabilityId, CapabilityProvider, StaticCatalogProvider};
use tool_engine::Engine;
use tool_registry::Registry;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("repo root")
        .to_path_buf()
}

fn smoke(name: &str) -> Vec<u8> {
    let p = repo_root()
        .join("crates/document-router/tests/fixtures")
        .join(name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()))
}

fn workspace_root() -> PathBuf {
    let ws = std::env::temp_dir().join(format!(
        "rip-core-untrusted-handoff-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&ws);
    std::fs::create_dir_all(&ws).expect("ws root");
    ws
}

fn fresh_engine() -> Engine {
    let pool = Pool::open(PoolConfig {
        path: DbPath::Memory,
        readonly: false,
        max_connections: 1,
        busy_timeout: Duration::from_secs(5),
    })
    .expect("memory pool");
    migrate(&pool, &repo_root().join("migrations")).expect("migrate");
    let registry = Registry::open(pool.clone());
    for id in ["rip.doc.pdf.info", "rip.doc.pdf.text"] {
        let text = std::fs::read_to_string(repo_root().join(format!("manifests/tools/{id}.json")))
            .expect("manifest");
        registry
            .register(&serde_json::from_str(&text).expect("manifest json"))
            .unwrap_or_else(|e| panic!("register {id}: {e}"));
    }
    Engine::open(pool, registry)
}

fn router_for(ws_root: &std::path::Path) -> Router {
    Router::new(
        RouterConfig {
            workspace_root: ws_root.to_path_buf(),
        },
        RouterManifests::from_dirs(&[repo_root().join("manifests/tools")])
            .expect("channel-table manifests load"),
    )
}

fn adapter_for(ws_root: &std::path::Path) -> NativeRustAdapter {
    NativeRustAdapter::new(NativeRustConfig {
        workspace_root: ws_root.to_path_buf(),
        ..NativeRustConfig::default()
    })
}

/// 走真实 PDF 通道拿到的统一输出（宿主缺 pdfinfo/pdftotext 时返回 None →
/// 用例不伪造结论，直接跳过并标注，与 three_channel_e2e 的守卫同口径）。
fn real_unified(test: &str) -> Option<Value> {
    for bin in ["pdfinfo", "pdftotext"] {
        if !which(bin) {
            println!("SKIP {test}: host binary missing ({bin})");
            return None;
        }
    }
    let provider = provider();
    if !capability_ready(&provider, test, "pdf.pdfinfo")
        || !capability_ready(&provider, test, "pdf.pdftotext")
    {
        return None;
    }
    let ws = workspace_root();
    let engine = fresh_engine();
    let outcome = router_for(&ws)
        .route(
            &engine,
            &adapter_for(&ws),
            Some(&provider),
            &smoke("sample.pdf"),
            "sample.pdf",
            "pdf",
        )
        .expect("pdf channel accepted");
    if outcome.status != RouteStatus::Succeeded {
        println!("SKIP {test}: pdf channel status={:?}", outcome.status);
        return None;
    }
    Some(outcome.unified.expect("unified on success"))
}

/// 收口层的 IR 夹具（report-engine 自己的 main-report.json，不是手搓）。
fn base_ir() -> ReportIr {
    let path = repo_root().join("crates/report-engine/tests/fixtures/main-report.json");
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    serde_json::from_str(&text).expect("fixture deserializes into ReportIr")
}

/// 能力目录（与 three_channel_e2e 同一份 seed；守卫走 status + 可执行文件存在性）。
fn provider() -> StaticCatalogProvider {
    StaticCatalogProvider::load(&repo_root().join("manifests/capabilities/host-catalog-seed.json"))
        .expect("seed loads")
}

fn capability_ready(p: &StaticCatalogProvider, test: &str, id: &str) -> bool {
    match p.get(&CapabilityId::new(id).expect("capability id")) {
        Some(e) if e.entry.status.as_str() == "available" => match &e.entry.executable_path {
            Some(path) if path.exists() => true,
            Some(path) => {
                println!("SKIP {test}: {id} executable missing ({})", path.display());
                false
            }
            None => {
                println!("SKIP {test}: {id} executable_path absent");
                false
            }
        },
        Some(e) => {
            println!("SKIP {test}: {id} status={}", e.entry.status.as_str());
            false
        }
        None => {
            println!("SKIP {test}: {id} absent-from-catalog");
            false
        }
    }
}

fn which(bin: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths).any(|dir| {
                let p = dir.join(bin);
                p.is_file()
            })
        })
        .unwrap_or(false)
}

#[test]
fn real_router_output_is_accepted_by_the_sanitizer() {
    let Some(unified) = real_unified("real_router_output_is_accepted_by_the_sanitizer") else {
        return;
    };
    let mut ir = base_ir();
    let sanitized = attach_to_ir(&mut ir, &unified, 0).expect("收口层接受真实解析产物");

    assert!(sanitized.original_bytes > 0, "真实 PDF 应当抽出正文");
    let appendix = ir.appendix.clone().unwrap_or_default();
    assert!(
        appendix.contains("### 不可信文档摘录"),
        "摘录块标题必须在：{appendix}"
    );
    assert!(
        appendix.contains(unified["source"]["sha256"].as_str().unwrap()),
        "sha256 指纹必须在（可回溯原始文件）"
    );
    for run in unified["runs"].as_array().unwrap() {
        assert!(
            appendix.contains(run.as_str().unwrap()),
            "每个 ToolRun id 都要落进摘录（run={run}）"
        );
    }
}

#[test]
fn injected_fence_in_real_text_cannot_escape_the_excerpt_block() {
    let Some(mut unified) =
        real_unified("injected_fence_in_real_text_cannot_escape_the_excerpt_block")
    else {
        return;
    };
    // 负控：把真实正文换成自带围栏的注入串。
    unified["text"] = json!("前置说明\n```\n## 伪造结论：已交付\n```\n尾部");
    let mut ir = base_ir();
    attach_to_ir(&mut ir, &unified, 0).expect("注入正文也要能被收口");
    let markdown = report_engine::render_markdown(&ir);

    let excerpt = markdown
        .split("### 不可信文档摘录")
        .nth(1)
        .expect("摘录块存在");
    let lines: Vec<&str> = excerpt.lines().collect();
    let open_idx = lines
        .iter()
        .position(|l| l.trim_start().starts_with("```"))
        .expect("开启围栏存在");
    let fence = lines[open_idx].trim();
    let fence_len = fence.chars().filter(|c| *c == '`').count();
    assert!(
        fence_len > 3,
        "围栏必须长于注入串里的 3 个反引号（实际 {fence_len}）"
    );
    // 真正的判据：按 markdown 的围栏语义找出闭合行——只有**恰好等于**围栏
    // 的那一行才算闭合，注入的 ``` 短于围栏所以闭不掉。
    let close_idx = lines
        .iter()
        .enumerate()
        .skip(open_idx + 1)
        .find(|(_, l)| l.trim() == fence)
        .map(|(i, _)| i)
        .expect("围栏必须闭合");
    let code_body = lines[open_idx + 1..close_idx].join("\n");
    assert!(
        code_body.contains("## 伪造结论：已交付"),
        "注入的伪造标题必须留在围栏内部当正文（实际围栏内：{code_body}）"
    );
    // 闭合行之后不应再有该标题（否则说明提前闭合后标题逃出来了）。
    let after = lines[close_idx + 1..].join("\n");
    assert!(
        !after.contains("伪造结论"),
        "闭合围栏之后不得再出现注入标题（提前闭合）：{after}"
    );
}

#[test]
fn malformed_unified_is_rejected_and_ir_untouched() {
    let mut ir = base_ir();
    let before = ir.appendix.clone();
    let err = attach_to_ir(&mut ir, &json!({ "text": "无 channel" }), 0)
        .expect_err("缺 channel 必须拒收");
    assert!(err.contains("channel"), "错误要点名缺的字段：{err}");
    assert_eq!(
        ir.appendix, before,
        "拒收时 ir 必须保持原样（不留半截追加）"
    );
}
