//! `rtis.py`（1667 行）的 Rust 等价实现：编排层。
//!
//! 职责边界与原实现相同 —— **只做加法**，绝不写 `knowledge.db` 的
//! `poc` / `k_meta` / `hit_count` / schema，唯一的写是 `k_event`（append-only 遥测）。
//!
//! 七个能力，逐条对应原文件的七个小节：
//!
//! | 能力 | 本模块 |
//! |---|---|
//! | 任务状态机与上下文 | [`blank_task`] / [`load_task`] / [`save_task`] / [`transition`] |
//! | 知识门禁 | [`build_queries`] / [`gate`] |
//! | 站型画像 | [`profile_set`] / [`profile_scan`] / [`profile_explain`] |
//! | 工作流路由 | [`route`] |
//! | 角色交接 | [`handoff_create`] / [`handoff_check`] |
//! | 技能/工具注册表 | [`build_skill_index`] / [`recommend_skills`] / [`build_tool_registry`] |
//! | 复盘与回归 | [`aar`] / [`run_tests`] |
//!
//! 刻意的取舍：`kb()` 仍然走 `node rtis_kb.mjs` 子进程，不在这里重写检索打分。
//! 门禁的分数必须与知识桥完全一致（同一份 `rtis-bridge.js` 的口径），
//! 换成进程内调用会让「门禁给出的分数」和「MCP 工具给出的分数」出现两套。

use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use regex::Regex;
use serde_json::{json, Map, Value};

// ── 状态机 ──────────────────────────────────────────────────────────────────

pub const STATES: [&str; 11] = [
    "CREATED",
    "AUTHORIZATION_REVIEW",
    "ENVIRONMENT_PROFILING",
    "LOCAL_KNOWLEDGE_RETRIEVAL",
    "EXTERNAL_RESEARCH",
    "WORKFLOW_PLANNING",
    "AUTHORIZED_EXECUTION",
    "VERIFICATION",
    "REPORTING",
    "POSTMORTEM",
    "COMPLETED",
];

pub const SIDE_STATES: [&str; 5] = [
    "WAITING_FOR_APPROVAL",
    "BLOCKED",
    "NEEDS_INFORMATION",
    "CANCELLED",
    "PARTIALLY_COMPLETED",
];

/// 严格线性前进（旁路态可任意跳入）。
pub fn forward(state: &str) -> Option<&'static str> {
    STATES
        .iter()
        .position(|s| *s == state)
        .and_then(|i| STATES.get(i + 1))
        .copied()
}

pub fn all_states() -> Vec<&'static str> {
    STATES.iter().chain(SIDE_STATES.iter()).copied().collect()
}

pub const DIMENSIONS: [&str; 10] = [
    "business_type",
    "delivery_architecture",
    "frontend_architecture",
    "backend_architecture",
    "api_architecture",
    "response_architecture",
    "identity_architecture",
    "storage_architecture",
    "environment_status",
    "deployment_model",
];

/// 查询扩展表：把口语/画像维度翻成知识库里真实存在的技术词。
pub fn query_expansion(key: &str) -> &'static [&'static str] {
    const TABLE: [(&str, &[&str]); 24] = [
        (
            "white-label-landing",
            &["白牌 落地页 站群", "hex2bin 页面生成", "landing 跳转 参数"],
        ),
        (
            "白牌站群",
            &["白牌 落地页 站群", "站群 跳转中枢", "favicon 反查"],
        ),
        ("营销落地页", &["落地页 生成器 参数", "hex2bin"]),
        (
            "博彩包网",
            &["包网 盘口 entrance api", "白牌 包网 加密通道"],
        ),
        ("admin-backend", &["后台 入口 枚举", "管理后台 认证绕过"]),
        ("管理后台", &["后台 入口 枚举", "后台 越权"]),
        (
            "cdn-fronted",
            &["CDN 源站 IP 发现", "CloudFront 源站", "边缘 回源"],
        ),
        (
            "reverse-proxy",
            &["反向代理 路径 归一化", "前缀 白名单 绕过"],
        ),
        ("waf-fronted", &["WAF 绕过 编码", "统一 403 差分"]),
        ("spa", &["SPA bundle 接口提取", "source map 还原"]),
        (
            "server-rendered-hex2bin",
            &["hex2bin 归一化 diff", "参数 语义 分离"],
        ),
        ("miniprogram", &["小程序 wxapkg 解包", "小程序 签名 密钥"]),
        (
            "encrypted-channel",
            &["加密通道 反推 key iv", "crypto_data 解密", "签名链 HMAC"],
        ),
        (
            "encrypted-response",
            &["响应加密 明文旁路", "加密响应 降级 重放"],
        ),
        ("binary-response", &["octet-stream 响应 处理"]),
        ("file-stream", &["导出接口 越权 下载"]),
        ("openapi-documented", &["swagger 未授权 接口"]),
        ("object-storage", &["OSS bucket 未授权 列举"]),
        ("jwt", &["JWT alg none 弱密钥 kid"]),
        ("sa-token", &["sa-token JWT 伪造"]),
        (
            "internal-reached",
            &["内网 网段 发现 gogo fscan", "域渗透 委派"],
        ),
        ("spring-boot", &["actuator 未授权 heapdump"]),
        (
            "spring-cloud-gateway",
            &["Spring Cloud Gateway CVE", "网关 路由 绕过"],
        ),
        ("", &[]),
    ];
    TABLE
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| *v)
        .unwrap_or(&[])
}

/// 六问知识遗漏检查（AAR 用）。
pub const KNOWLEDGE_GAP_QUESTIONS: [&str; 6] = [
    "本次相关知识是否已经存在于库中？",
    "如果没有被检索到，是查询构造问题还是索引缺失？",
    "如果检索到了，为什么没有被采用（rejected 理由是否成立）？",
    "如果采用了，为什么没有解决问题（是知识错还是环境不同）？",
    "是否存在已过时的旧知识被误用？",
    "是否真正存在知识缺口（需要新增记录）？",
];

// ── 路径 ────────────────────────────────────────────────────────────────────

/// `RTIS_ROOT` 优先；否则落到 kit 目录（与 `rtis.py` 的「脚本所在目录」等价）。
pub fn rtis_root() -> PathBuf {
    if let Some(v) = std::env::var_os("RTIS_ROOT") {
        let p = PathBuf::from(v);
        if !p.as_os_str().is_empty() {
            return p;
        }
    }
    crate::paths::kit_home()
}

pub fn redteam_root() -> PathBuf {
    rtis_root()
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(rtis_root)
}

/// `RTIS_KB` 优先，其次 `RT_KB`（`rt.py` 的口径），最后 `RTIS_ROOT/knowledge.db`。
pub fn kb_path() -> PathBuf {
    for key in ["RTIS_KB", "RT_KB"] {
        if let Some(v) = std::env::var_os(key) {
            let p = PathBuf::from(v);
            if !p.as_os_str().is_empty() {
                return p;
            }
        }
    }
    rtis_root().join("knowledge.db")
}

pub fn kb_bridge() -> PathBuf {
    rtis_root().join("rtis_kb.mjs")
}

pub fn skills_dir() -> PathBuf {
    match std::env::var_os("RTIS_SKILLS") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => rtis_root().join("skills"),
    }
}

pub fn engagements_dir() -> PathBuf {
    match std::env::var_os("RTIS_ENGAGEMENTS") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => rtis_root().join("engagements"),
    }
}

pub fn reg_dir() -> PathBuf {
    rtis_root().join("data/registry")
}

pub fn tasks_dir() -> PathBuf {
    rtis_root().join("data/tasks")
}

pub fn logs_dir() -> PathBuf {
    rtis_root().join("data/logs")
}

pub fn reports_dir() -> PathBuf {
    rtis_root().join("reports")
}

pub fn tests_dir() -> PathBuf {
    rtis_root().join("tests")
}

/// 原实现在 import 时就 `mkdir` 这五个目录（后续所有写都假设它们存在）。
pub fn ensure_dirs() -> std::io::Result<()> {
    for d in [
        tasks_dir(),
        logs_dir(),
        reports_dir(),
        reg_dir(),
        tests_dir(),
    ] {
        std::fs::create_dir_all(d)?;
    }
    Ok(())
}

pub fn store_core() -> PathBuf {
    match std::env::var_os("RTIS_STORE_CORE") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => rtis_root().join("store-core.js"),
    }
}

// ── 基础工具 ────────────────────────────────────────────────────────────────

/// 本地时间带偏移（`2026-12-03T11:40:01+08:00`）。
///
/// 原实现是 `datetime.now(timezone.utc).astimezone().isoformat(timespec="seconds")`，
/// 结果是**本地时间**（不是 UTC），这一点很容易被误读成 `Z` 结尾 —— 任务文件里的
/// `created_at` 就是这种形态，改口径会让新旧任务文件的时间不可比。
pub fn now_iso() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

/// `rtis-YYYYMMDD-HHMMSS-<32 hex>`。后段只需唯一，不必是 RFC 4122（原 `uuid4().hex`）。
pub fn new_id(prefix: &str) -> String {
    use rand::Rng;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let mut bytes = [0u8; 16];
    rand::thread_rng().fill(&mut bytes);
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("{prefix}-{stamp}-{hex}")
}

pub fn jload(path: &Path, default: Value) -> Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .unwrap_or(default)
}

/// 原子写（临时文件 + rename），与原实现一致：半截 JSON 会让任务直接不可读。
pub fn jdump(path: &Path, obj: &Value) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(obj)
        .map(|s| s + "\n")
        .unwrap_or_else(|_| "null\n".into());
    let tmp = path.with_extension(format!(
        "{}.tmp",
        path.extension().and_then(|e| e.to_str()).unwrap_or("")
    ));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

pub fn yload(path: &Path) -> Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_yaml_ng::from_str::<Value>(&t).ok())
        .unwrap_or(Value::Null)
}

/// 任务级审计日志（append-only jsonl）。与 `k_event` 分工：
/// `k_event` 记「知识层发生了什么」，这里记「编排层做了什么」。
pub fn log_event(task_id: &str, kind: &str, payload: Option<&Value>) {
    let dir = logs_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let mut obj = Map::new();
    obj.insert("at".into(), json!(now_iso()));
    obj.insert("kind".into(), json!(kind));
    if let Some(Value::Object(m)) = payload {
        for (k, v) in m {
            obj.insert(k.clone(), v.clone());
        }
    }
    let line = serde_json::to_string(&Value::Object(obj)).unwrap_or_default();
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(format!("{task_id}.jsonl")))
    {
        let _ = writeln!(f, "{line}");
    }
}

pub fn out(obj: &Value) {
    let text = serde_json::to_string_pretty(obj).unwrap_or_else(|_| "null".into());
    println!("{text}");
}

/// 报错也必须走 **stdout**（原实现的 `die()` 是 `sys.stdout.write`）。
/// 调用方（MCP/脚本）读的是 stdout 里的 `{"ok": false, ...}`，不是退出码。
pub fn die(msg: &str, code: i32) -> ! {
    let obj = Map::from_iter([
        ("ok".to_string(), json!(false)),
        ("error".to_string(), json!(msg)),
    ]);
    println!("{}", rtis_search::util::py_json(&Value::Object(obj)));
    std::process::exit(code)
}

// ── 知识桥（复用 rtis_kb.mjs，绝不复制检索算法）────────────────────────────

/// 调一次知识桥。`kwargs` 直接展开进请求对象。
pub fn kb(cmd: &str, kwargs: Map<String, Value>) -> Value {
    let bridge = kb_bridge();
    if !bridge.exists() {
        return json!({"ok": false, "error": format!("知识桥不存在: {}", bridge.display())});
    }
    let mut req = Map::new();
    req.insert("cmd".into(), json!(cmd));
    for (k, v) in kwargs {
        req.insert(k, v);
    }
    let payload = serde_json::to_string(&Value::Object(req)).unwrap_or_default();
    let out = crate::proc::run_with_input(
        &["node".to_string(), bridge.to_string_lossy().to_string()],
        Duration::from_secs(60),
        None,
        Some(payload),
    );
    let out = match out {
        Ok(o) => o,
        Err(e) => return json!({"ok": false, "error": format!("调用知识桥失败: {e}")}),
    };
    let raw = out.stdout.trim().to_string();
    if raw.is_empty() {
        return json!({"ok": false, "error": format!("知识桥无输出（stderr={}）", take_chars(&out.stderr, 300))});
    }
    match serde_json::from_str::<Value>(&raw) {
        Ok(v) => v,
        Err(_) => {
            json!({"ok": false, "error": format!("知识桥输出非 JSON: {}", take_chars(&raw, 300))})
        }
    }
}

pub fn take_chars(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0).unwrap_or(false),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

fn as_list(v: Option<&Value>) -> Vec<Value> {
    match v {
        Some(Value::Array(a)) => a.clone(),
        Some(Value::Null) | None => Vec::new(),
        Some(other) => vec![other.clone()],
    }
}

#[allow(dead_code)]
fn as_str_list(v: Option<&Value>) -> Vec<String> {
    as_list(v)
        .iter()
        .map(|x| match x {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        })
        .collect()
}

fn round_to(x: f64, digits: u32) -> f64 {
    let f = 10f64.powi(digits as i32);
    (x * f).round() / f
}

pub fn kb_search(q: &str, limit: usize, archetype: &str, type_: &str) -> Value {
    let mut kw = Map::new();
    kw.insert("q".into(), json!(q));
    kw.insert("limit".into(), json!(limit));
    kw.insert("archetype".into(), json!(archetype));
    kw.insert("type".into(), json!(type_));
    let r = kb("search", kw);
    if !truthy(r.get("ok")) {
        return json!({"ok": false, "error": r.get("error"), "items": [], "tokens": []});
    }
    r.get("result").cloned().unwrap_or_else(|| json!({}))
}

pub fn kb_event(run: &str, event: &str, kid: Option<i64>, payload: Option<&Value>) {
    let mut kw = Map::new();
    kw.insert("run".into(), json!(run));
    kw.insert("event".into(), json!(event));
    kw.insert("id".into(), kid.map(|k| json!(k)).unwrap_or(Value::Null));
    kw.insert(
        "payload".into(),
        payload.cloned().unwrap_or_else(|| json!({})),
    );
    let _ = kb("event", kw);
}

// ── Task ────────────────────────────────────────────────────────────────────

pub fn task_path(task_id: &str) -> PathBuf {
    tasks_dir().join(format!("{task_id}.json"))
}

pub fn load_task(task_id: &str) -> Value {
    let p = task_path(task_id);
    if !p.exists() {
        die(&format!("任务不存在: {task_id}"), 2);
    }
    jload(&p, Value::Null)
}

pub fn save_task(task: &mut Value) {
    task["updated_at"] = json!(now_iso());
    let id = task
        .get("task")
        .and_then(|t| t.get("id"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let _ = jdump(&task_path(&id), task);
}

/// 空任务骨架。字段顺序与结构决定后续所有读取路径，不能增删。
pub fn blank_task(
    objective: &str,
    target: &str,
    task_type: &str,
    authorized: &[String],
    excluded: &[String],
) -> Value {
    let task_id = new_id("rtis");
    let title = if objective.chars().count() > 60 {
        format!("{}…", take_chars(objective, 60))
    } else {
        objective.to_string()
    };
    json!({
        "task": {
            "id": task_id,
            "title": title,
            "objective": objective,
            "task_type": task_type,
            "target": target,
            "created_at": now_iso(),
            "updated_at": now_iso(),
            "status": "CREATED",
            "skipped_phases": [],
            "status_history": [{"at": now_iso(), "state": "CREATED", "reason": "任务创建"}],
        },
        "authorization": {
            "status": if authorized.is_empty() { "unconfirmed" } else { "declared" },
            "authorized_assets": authorized,
            "excluded_assets": excluded,
            "allowed_actions": [],
            "approval_required": [],
        },
        "environment": {
            "site_profile": {},
            "technologies": [],
            "architecture": {},
            "observations": [],
            "unknowns": [],
        },
        "knowledge": {
            "search_status": "not_started",
            "search_queries": [],
            "matched_entries": [],
            "selected_entries": [],
            "rejected_entries": [],
            "sufficiency": null,
            "gates": [],
        },
        "planning": {
            "selected_workflows": [],
            "excluded_workflows": [],
            "selected_roles": [],
            "selected_skills": [],
            "selected_tools": [],
            "priorities": [],
            "stop_conditions": [],
        },
        "execution": {
            "current_phase": null,
            "completed_phases": [],
            "findings": [],
            "evidence": [],
            "handoffs": [],
        },
        "final": {
            "verification_status": "not_started",
            "report_status": "not_started",
            "postmortem_status": "not_started",
        },
    })
}

/// 取嵌套字段（缺任一层都返回 Null）。
pub fn getv<'a>(v: &'a Value, path: &[&str]) -> &'a Value {
    let mut cur = v;
    for k in path {
        cur = match cur.get(*k) {
            Some(x) => x,
            None => return &Value::Null,
        };
    }
    cur
}

/// `getv` 返回 `&Value`，而 `truthy`/`as_list` 收 `Option<&Value>`（沿用 poc 模块的签名，
/// 那里大量场景是「字段可能不存在」）。这两个包装只为少写一层 `Some(...)`。
fn tst(v: &Value) -> bool {
    truthy(Some(v))
}

/// 数对象的键数（Python 里 `len(dict)` 的同义）。`arr_len` 只数数组，
/// `profile_dimensions_set` 那类字段是 dict，用错会在回执里恒为 0。
fn obj_len(v: &Value, path: &[&str]) -> usize {
    match getv(v, path) {
        Value::Object(m) => m.len(),
        Value::Array(a) => a.len(),
        _ => 0,
    }
}

fn lst(v: &Value) -> Vec<Value> {
    as_list(Some(v))
}

pub fn s_or(v: &Value, path: &[&str], default: &str) -> String {
    match getv(v, path) {
        Value::String(s) => s.clone(),
        Value::Null => default.to_string(),
        other => other.to_string(),
    }
}

fn opt_str<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("")
}

fn arr_len(v: &Value, path: &[&str]) -> usize {
    match getv(v, path) {
        Value::Array(a) => a.len(),
        _ => 0,
    }
}

// ── 站型画像 ────────────────────────────────────────────────────────────────

pub fn catalog() -> Value {
    yload(&reg_dir().join("signal-catalog.yaml"))
}

pub fn profile_set(
    task: &mut Value,
    assignments: &[String],
    confidence: f64,
    status: &str,
    evidence: &str,
) -> Value {
    let mut changed: Vec<String> = Vec::new();
    for a in assignments {
        let Some((dim_raw, val)) = a.split_once('=') else {
            die(&format!("维度赋值格式应为 dim=value[,value2]: {a}"), 2);
        };
        let dim = dim_raw.trim().to_string();
        if !DIMENSIONS.contains(&dim.as_str()) {
            die(
                &format!("未知维度 {dim}；合法维度: {}", DIMENSIONS.join(", ")),
                2,
            );
        }
        let values: Vec<String> = val
            .split(',')
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .collect();
        let prof_old = getv(task, &["environment", "site_profile", &dim]).clone();
        let prev_ev = match prof_old.get("evidence") {
            Some(Value::String(s)) => vec![json!(s)],
            Some(Value::Array(a)) => a.clone(),
            _ => Vec::new(),
        };
        let mut ev: Vec<Value> = prev_ev;
        if !evidence.is_empty() {
            ev.push(json!(evidence));
        }
        let mut entry = Map::new();
        entry.insert(
            "value".into(),
            if values.len() > 1 {
                json!(values)
            } else {
                values
                    .first()
                    .cloned()
                    .map(|v| json!(v))
                    .unwrap_or(Value::Null)
            },
        );
        entry.insert("status".into(), json!(status));
        entry.insert("confidence".into(), json!(confidence));
        entry.insert("evidence".into(), json!(ev));
        entry.insert(
            "alternatives".into(),
            prof_old
                .get("alternatives")
                .cloned()
                .unwrap_or_else(|| json!([])),
        );
        entry.insert("updated_at".into(), json!(now_iso()));
        if let Some(Value::Object(m)) = task
            .get_mut("environment")
            .and_then(|e| e.get_mut("site_profile"))
        {
            m.insert(dim.clone(), Value::Object(entry));
        }
        changed.push(dim);
    }
    let prof = getv(task, &["environment", "site_profile"]).clone();
    let unknown: Vec<Value> = DIMENSIONS
        .iter()
        .filter(|d| prof.get(**d).is_none())
        .map(|d| json!(d))
        .collect();
    task["environment"]["unknowns"] = Value::Array(unknown);
    json!({"changed": changed, "profile": prof})
}

/// 按 signal-catalog 做正则匹配 → 只给候选，不定案。
pub fn profile_scan(task: &mut Value, url: &str, headers_text: &str, body_text: &str) -> Value {
    let cat = catalog();
    let signals = match cat.get("signals") {
        Some(Value::Array(a)) => a.clone(),
        _ => Vec::new(),
    };
    let mut hits: Vec<Value> = Vec::new();
    let mut contrad: Vec<Value> = Vec::new();

    for sig in &signals {
        let m = sig.get("match").cloned().unwrap_or_else(|| json!({}));
        let any_mode = m.get("any").map(|v| truthy(Some(v))).unwrap_or(true);
        let mut results: Vec<bool> = Vec::new();
        for (kind, sample) in [("header", headers_text), ("body", body_text), ("url", url)] {
            let pats = match m.get(format!("{kind}_regex")) {
                Some(Value::Array(a)) => a.clone(),
                _ => Vec::new(),
            };
            for p in pats {
                let pat = p.as_str().unwrap_or("");
                match Regex::new(pat) {
                    Ok(re) => results.push(re.is_match(sample)),
                    Err(_) => results.push(false),
                }
            }
        }
        if results.is_empty() {
            continue;
        }
        let matched = if any_mode {
            results.iter().any(|x| *x)
        } else {
            results.iter().all(|x| *x)
        };
        if !matched {
            continue;
        }
        let strength = sig.get("strength").and_then(|s| s.as_f64()).unwrap_or(0.5);
        if let Some(imp) = sig.get("implies") {
            if truthy(Some(imp)) {
                hits.push(json!({
                    "id": sig.get("id").cloned().unwrap_or(Value::Null),
                    "label": opt_str(sig, "label"),
                    "strength": strength,
                    "implies": imp,
                }));
            }
        }
        if let Some(con) = sig.get("contradicts") {
            if truthy(Some(con)) {
                contrad.push(json!({
                    "id": sig.get("id").cloned().unwrap_or(Value::Null),
                    "strength": strength,
                    "contradicts": con,
                }));
            }
        }
    }

    let mut applied: Vec<String> = Vec::new();
    let mut per_dim: Vec<(String, Vec<f64>)> = Vec::new();

    for h in &hits {
        let hid = h.get("id").cloned().unwrap_or(Value::Null);
        let strength = h.get("strength").and_then(|s| s.as_f64()).unwrap_or(0.5);
        let implies = h.get("implies").cloned().unwrap_or_else(|| json!({}));
        let pairs: Vec<(String, Value)> = match implies {
            Value::Object(m) => m.into_iter().collect(),
            _ => Vec::new(),
        };
        for (dim, val) in pairs {
            if !DIMENSIONS.contains(&dim.as_str()) {
                continue;
            }
            match per_dim.iter_mut().find(|(d, _)| *d == dim) {
                Some((_, v)) => v.push(strength),
                None => per_dim.push((dim.clone(), vec![strength])),
            }
            let cur = getv(task, &["environment", "site_profile", &dim]).clone();
            let mut vals: Vec<Value> = match cur.get("value") {
                Some(Value::Array(a)) => a.clone(),
                Some(Value::Null) | None => Vec::new(),
                Some(other) => vec![other.clone()],
            };
            let newvals: Vec<Value> = match val {
                Value::Array(a) => a,
                other => vec![other],
            };
            for v in &newvals {
                if !vals.contains(v) {
                    vals.push(v.clone());
                }
            }
            let cur_status = cur.get("status").and_then(|s| s.as_str()).unwrap_or("");
            let cur_conf = cur
                .get("confidence")
                .and_then(|c| c.as_f64())
                .unwrap_or(0.0);
            let mut ev: Vec<Value> = match cur.get("evidence") {
                Some(Value::Array(a)) => a.clone(),
                _ => Vec::new(),
            };
            ev.push(json!(format!("signal:{hid}")));
            let mut seen = HashSet::new();
            ev.retain(|x| seen.insert(x.to_string()));
            let mut entry = Map::new();
            entry.insert(
                "value".into(),
                if vals.len() > 1 {
                    json!(vals)
                } else {
                    vals.first().cloned().unwrap_or(Value::Null)
                },
            );
            entry.insert(
                "status".into(),
                json!(if cur_status == "confirmed" {
                    "confirmed"
                } else {
                    "candidate"
                }),
            );
            entry.insert("confidence".into(), json!(round_to(cur_conf, 3)));
            entry.insert("evidence".into(), json!(ev));
            entry.insert(
                "alternatives".into(),
                cur.get("alternatives")
                    .cloned()
                    .unwrap_or_else(|| json!([])),
            );
            entry.insert("updated_at".into(), json!(now_iso()));
            if let Some(Value::Object(m)) = task
                .get_mut("environment")
                .and_then(|e| e.get_mut("site_profile"))
            {
                m.insert(dim.clone(), Value::Object(entry));
            }
            let last = newvals.last().cloned().unwrap_or(Value::Null);
            applied.push(format!("{dim}={}\u{2190}{hid}", py_scalar(&last)));
        }
    }

    for (dim, strengths) in &per_dim {
        let mut c = 1.0f64;
        for s in strengths {
            c *= 1.0 - s;
        }
        let mut conf = round_to(1.0 - c, 3);
        for cn in &contrad {
            let list = cn.get("contradicts").cloned().unwrap_or_else(|| json!([]));
            let hit = match list {
                Value::Array(a) => a.iter().any(|x| x.as_str() == Some(dim.as_str())),
                Value::String(s) => s == *dim,
                _ => false,
            };
            if hit {
                let st = cn.get("strength").and_then(|s| s.as_f64()).unwrap_or(0.5);
                conf = round_to(conf * (1.0 - st), 3);
            }
        }
        let status = getv(task, &["environment", "site_profile", dim])
            .get("status")
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_string();
        if status != "confirmed" {
            if let Some(Value::Object(m)) = task
                .get_mut("environment")
                .and_then(|e| e.get_mut("site_profile"))
                .and_then(|p| p.get_mut(dim))
            {
                m.insert("confidence".into(), json!(conf));
            }
        }
    }

    let hit_ids: Vec<Value> = hits
        .iter()
        .map(|h| h.get("id").cloned().unwrap_or(Value::Null))
        .collect();
    let mut obs: Vec<Value> = match getv(task, &["environment", "observations"]) {
        Value::Array(a) => a.clone(),
        _ => Vec::new(),
    };
    obs.extend(hit_ids);
    let mut seen = HashSet::new();
    obs.retain(|x| seen.insert(x.to_string()));
    task["environment"]["observations"] = Value::Array(obs);

    let prof = getv(task, &["environment", "site_profile"]).clone();
    let unknown: Vec<Value> = DIMENSIONS
        .iter()
        .filter(|d| prof.get(**d).is_none())
        .map(|d| json!(d))
        .collect();
    task["environment"]["unknowns"] = Value::Array(unknown.clone());

    json!({
        "signals_hit": hits,
        "contradictions": contrad,
        "applied": applied,
        "unknown_dimensions": unknown,
    })
}

/// Python 风格标量渲染（`3` 而不是 `3.0`，字符串不加引号）。
pub fn py_scalar(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::String(s) => s.clone(),
        Value::Number(n) => match n.as_i64() {
            Some(i) => i.to_string(),
            None => match n.as_f64() {
                Some(f) if f.fract() == 0.0 => format!("{f:.1}"),
                Some(f) => format!("{f}"),
                None => n.to_string(),
            },
        },
        other => other.to_string(),
    }
}

pub fn profile_explain(task: &Value) -> Value {
    let prof = getv(task, &["environment", "site_profile"]);
    let mut dims = Map::new();
    for d in DIMENSIONS {
        match prof.get(d) {
            None | Some(Value::Null) => {
                dims.insert(
                    d.into(),
                    json!({"status": "unknown", "value": null, "confidence": 0.0}),
                );
            }
            Some(e) => {
                dims.insert(
                    d.into(),
                    json!({
                        "value": e.get("value").cloned().unwrap_or(Value::Null),
                        "status": e.get("status").cloned().unwrap_or(Value::Null),
                        "confidence": e.get("confidence").cloned().unwrap_or(Value::Null),
                        "evidence": e.get("evidence").cloned().unwrap_or_else(|| json!([])),
                        "alternatives": e.get("alternatives").cloned().unwrap_or_else(|| json!([])),
                    }),
                );
            }
        }
    }
    let unknown: Vec<Value> = DIMENSIONS
        .iter()
        .filter(|d| !truthy(prof.get(**d)))
        .map(|d| json!(d))
        .collect();
    json!({
        "dimensions": dims,
        "unknown_dimensions": unknown,
        "observations": getv(task, &["environment", "observations"]).clone(),
        "summary": profile_summary(prof),
    })
}

pub fn profile_summary(prof: &Value) -> String {
    let mut parts: Vec<String> = Vec::new();
    for d in DIMENSIONS {
        let Some(e) = prof.get(d) else { continue };
        if !truthy(Some(e)) {
            continue;
        }
        let v = match e.get("value") {
            Some(Value::Array(a)) => a.iter().map(py_scalar).collect::<Vec<_>>().join(","),
            Some(other) => py_scalar(other),
            None => "None".into(),
        };
        let c = e.get("confidence").and_then(|x| x.as_f64()).unwrap_or(0.0);
        parts.push(format!("{d}={v}({c:.2})"));
    }
    if parts.is_empty() {
        "（尚无任何维度判定）".into()
    } else {
        parts.join(" | ")
    }
}

// ── 知识门禁 ────────────────────────────────────────────────────────────────

/// 从任务 + 画像 + 信号 + 已选工作流生成查询组，每条自带来源便于复盘归因。
pub fn build_queries(task: &Value, extra: &[String]) -> Vec<Value> {
    let mut qs: Vec<Value> = Vec::new();
    let push = |qs: &mut Vec<Value>, q: &str, origin: &str| {
        let q = q.trim();
        if q.is_empty() || qs.iter().any(|x| opt_str(x, "q") == q) {
            return;
        }
        qs.push(json!({"q": q, "origin": origin}));
    };

    push(
        &mut qs,
        s_or(task, &["task", "objective"], "").as_str(),
        "objective",
    );
    push(
        &mut qs,
        s_or(task, &["task", "target"], "").as_str(),
        "target",
    );

    if let Some(Value::Object(prof)) = task.get("environment").and_then(|e| e.get("site_profile")) {
        for (d, e) in prof {
            let vals: Vec<Value> = match e.get("value") {
                Some(Value::Array(a)) => a.clone(),
                Some(Value::Null) | None => Vec::new(),
                Some(other) => vec![other.clone()],
            };
            for one in vals {
                let s = py_scalar(&one);
                if s.is_empty() {
                    continue;
                }
                push(&mut qs, &s, &format!("dimension:{d}"));
                for exp in query_expansion(&s) {
                    push(&mut qs, exp, &format!("expand:{d}"));
                }
            }
        }
    }

    if let Some(Value::Array(obs)) = task.get("environment").and_then(|e| e.get("observations")) {
        for sig in obs.clone() {
            let s = py_scalar(&sig);
            push(&mut qs, &s, &format!("signal:{s}"));
        }
    }

    if let Some(Value::Array(wfs)) = task
        .get("planning")
        .and_then(|p| p.get("selected_workflows"))
    {
        for wf in wfs.clone() {
            let wid = py_scalar(wf.get("id").unwrap_or(&Value::Null));
            if let Some(Value::Array(kqs)) = wf.get("knowledge_queries") {
                for q in kqs.clone() {
                    let s = py_scalar(&q);
                    push(&mut qs, &s, &format!("workflow:{wid}"));
                }
            }
        }
    }

    for q in extra {
        push(&mut qs, q, "manual");
    }
    qs
}

/// 长句回退：整句被组覆盖率门禁拦掉时切成更短的词组重查一次。
///
/// 为什么需要：门禁要求词组 token 命中 ≥40%，一句 20 词的口语化 objective 几乎必然
/// 0 命中，而它里面的技术词元往往正是检索入口。这是「检索不到就收紧查询」，不是放宽门禁。
/// 中文按 4 字滑窗切（2-gram 会让整句退化成噪声），英文/标识符整体保留。
pub fn compact_query(q: &str, n: usize) -> String {
    let re = Regex::new(r"[A-Za-z0-9_./+\-]{2,}|[\u{4e00}-\u{9fff}]+").unwrap();
    let cjk_only = Regex::new(r"^[\u{4e00}-\u{9fff}]+$").unwrap();
    let mut toks: Vec<String> = Vec::new();
    for m in re.find_iter(q) {
        let s = m.as_str();
        if cjk_only.is_match(s) && s.chars().count() > 6 {
            let chars: Vec<char> = s.chars().collect();
            let cap = chars.len().min(20);
            let mut i = 0;
            while i + 4 <= cap {
                toks.push(chars[i..i + 4].iter().collect());
                i += 4;
            }
        } else {
            toks.push(s.to_string());
        }
    }
    toks.truncate(n);
    toks.join(" ")
}

pub struct GateOpts {
    pub limit: usize,
    pub record_events: bool,
}

pub fn gate(task: &mut Value, extra: &[String], opts: &GateOpts) -> Value {
    let task_id = s_or(task, &["task", "id"], "");
    let queries = build_queries(task, extra);
    let mut merged: BTreeMap<i64, Value> = BTreeMap::new();
    let mut per_query: Vec<Value> = Vec::new();

    for q in &queries {
        let qs = opt_str(q, "q").to_string();
        let origin = opt_str(q, "origin").to_string();
        let mut r = kb_search(&qs, 8, "", "");
        let mut fallback = false;
        if truthy(r.get("ok")) && arr_len(&r, &["items"]) == 0 {
            for k in [8usize, 4] {
                let cq = compact_query(&qs, k);
                if cq.is_empty() || cq == qs {
                    continue;
                }
                let r2 = kb_search(&cq, 8, "", "");
                let items2: Vec<Value> = as_list(r2.get("items"))
                    .into_iter()
                    .filter(|i| i.get("score").and_then(|s| s.as_f64()).unwrap_or(0.0) >= 0.55)
                    .collect();
                if !items2.is_empty() {
                    let mut r3 = r2.clone();
                    r3["items"] = json!(items2);
                    r = r3;
                    fallback = true;
                    break;
                }
            }
        }
        if !truthy(r.get("ok")) {
            per_query.push(json!({
                "q": qs, "origin": origin, "ok": false,
                "error": r.get("error").cloned().unwrap_or(Value::Null),
            }));
            continue;
        }
        let items = as_list(r.get("items"));
        let top: Vec<Value> = items
            .iter()
            .take(3)
            .map(|i| {
                json!({
                    "id": i.get("id").cloned().unwrap_or(Value::Null),
                    "score": round_to(i.get("score").and_then(|s| s.as_f64()).unwrap_or(0.0), 4),
                    "title": take_chars(opt_str(i, "title"), 80),
                })
            })
            .collect();
        per_query.push(json!({
            "q": qs,
            "origin": origin,
            "ok": true,
            "fallback": fallback,
            "tokens": r.get("tokens").cloned().unwrap_or_else(|| json!([])),
            "candidates": r.get("total_candidates").cloned().unwrap_or_else(|| json!(0)),
            "returned": items.len(),
            "top": top,
        }));
        if opts.record_events {
            kb_event(
                &task_id,
                "search",
                None,
                Some(&json!({"q": qs, "origin": origin})),
            );
            if !items.is_empty() {
                let ids: Vec<Value> = items
                    .iter()
                    .take(20)
                    .map(|i| i.get("id").cloned().unwrap_or(Value::Null))
                    .collect();
                kb_event(
                    &task_id,
                    "returned",
                    None,
                    Some(&json!({"q": qs, "ids": ids})),
                );
            }
        }
        for i in items {
            let Some(kid) = i.get("id").and_then(|x| x.as_i64()) else {
                continue;
            };
            let score = i.get("score").and_then(|s| s.as_f64()).unwrap_or(0.0);
            let prev_matched: Vec<Value> = merged
                .get(&kid)
                .map(|p| as_list(p.get("matched_by")))
                .unwrap_or_default();
            let better = match merged.get(&kid) {
                None => true,
                Some(p) => score > p.get("score").and_then(|s| s.as_f64()).unwrap_or(0.0),
            };
            if !better {
                continue;
            }
            let mut matched_by: Vec<Value> = vec![json!(origin)];
            for m in prev_matched {
                if m.as_str() != Some(origin.as_str()) {
                    matched_by.push(m);
                }
            }
            merged.insert(
                kid,
                json!({
                    "id": kid,
                    "code": i.get("code").cloned().unwrap_or(Value::Null),
                    "title": i.get("title").cloned().unwrap_or(Value::Null),
                    "kind": i.get("kind").cloned().unwrap_or(Value::Null),
                    "category": i.get("category").cloned().unwrap_or(Value::Null),
                    "component": i.get("component").cloned().unwrap_or(Value::Null),
                    "verified": truthy(i.get("verified")),
                    "score": score,
                    "rtis": i.get("rtis").cloned().filter(|x| truthy(Some(x))).unwrap_or_else(|| json!({})),
                    "matched_by": matched_by,
                }),
            );
        }
    }

    // 站型直连补分之后还要重排一次，所以第一次排序的结果不参与输出。
    let mut ranked: Vec<Value>;

    // 站型直连检索（补「检索偏 CVE/组件、缺站型」的缺口）：
    // 全文索引只覆盖 title/content，k_meta.archetypes 是结构化字段，必须单独查。
    // 命中给固定基准分 0.62，verified 再 +0.08 —— 不与全文分混排比较，只做补充候选。
    let mut archetype_hits: Vec<Value> = Vec::new();
    // archetype_hits 只用于下面按站型补候选，不进 gate_rec —— 原实现同样没把它写进回执。
    let prof = getv(task, &["environment", "site_profile"]).clone();
    let mut seen_arch: HashSet<String> = HashSet::new();
    if let Value::Object(m) = &prof {
        for (_, entry) in m {
            let vals: Vec<Value> = match entry.get("value") {
                Some(Value::Array(a)) => a.clone(),
                Some(Value::Null) | None => Vec::new(),
                Some(other) => vec![other.clone()],
            };
            for v in vals {
                let s = py_scalar(&v);
                if s.is_empty() || s == "unknown" || !seen_arch.insert(s.clone()) {
                    continue;
                }
                let mut kw = Map::new();
                kw.insert("archetype".into(), json!(s));
                kw.insert("limit".into(), json!(20));
                let r = kb("archetype", kw);
                if !truthy(r.get("ok")) {
                    continue;
                }
                let res = r.get("result").cloned().unwrap_or_else(|| json!({}));
                let items = as_list(res.get("items"));
                if !items.is_empty() {
                    archetype_hits.push(json!({"archetype": s, "count": items.len()}));
                }
                for it in items {
                    let Some(kid) = it.get("id").and_then(|x| x.as_i64()) else {
                        continue;
                    };
                    let sc = 0.62
                        + if truthy(it.get("verified")) {
                            0.08
                        } else {
                            0.0
                        };
                    match merged.get_mut(&kid) {
                        None => {
                            merged.insert(
                                kid,
                                json!({
                                    "id": kid,
                                    "code": it.get("code").cloned().unwrap_or(Value::Null),
                                    "title": it.get("title").cloned().unwrap_or(Value::Null),
                                    "kind": it.get("kind").cloned().unwrap_or(Value::Null),
                                    "category": it.get("category").cloned().unwrap_or(Value::Null),
                                    "component": it.get("component").cloned().unwrap_or(Value::Null),
                                    "verified": truthy(it.get("verified")),
                                    "score": sc,
                                    "rtis": {"archetypes": [s]},
                                    "matched_by": [format!("archetype:{s}")],
                                }),
                            );
                        }
                        Some(cur) => {
                            let mut mb = as_list(cur.get("matched_by"));
                            mb.push(json!(format!("archetype:{s}")));
                            let mut seen = HashSet::new();
                            mb.retain(|x| seen.insert(x.to_string()));
                            cur["matched_by"] = json!(mb);
                        }
                    }
                }
            }
        }
    }

    ranked = rank_merged(&merged, opts.limit);

    // 反知识检查：只对前 5 条做，避免无谓开销。
    for item in ranked.iter_mut().take(5) {
        let code = opt_str(item, "code").to_string();
        let mut kw = Map::new();
        kw.insert("key".into(), json!(code));
        let neg = kb("negatives", kw);
        if truthy(neg.get("ok")) {
            let res = neg.get("result").cloned().unwrap_or_else(|| json!({}));
            let items = if truthy(res.get("items")) {
                as_list(res.get("items"))
            } else {
                as_list(res.get("negatives"))
            };
            item["negatives"] = json!(items);
        }
    }

    let top_score = ranked
        .first()
        .and_then(|x| x.get("score").and_then(|s| s.as_f64()))
        .unwrap_or(0.0);
    let suff = if ranked.len() >= 5 && top_score >= 0.45 {
        "sufficient"
    } else if !ranked.is_empty() {
        "partial"
    } else {
        "insufficient"
    };

    let mut arche: BTreeMap<String, i64> = BTreeMap::new();
    for it in &ranked {
        if let Some(Value::Array(a)) = it.get("rtis").and_then(|r| r.get("archetypes")) {
            for x in a {
                let k = py_scalar(x);
                *arche.entry(k).or_insert(0) += 1;
            }
        }
    }
    let arche_json: Map<String, Value> = arche.iter().map(|(k, v)| (k.clone(), json!(v))).collect();

    let mut gate_rec = Map::new();
    gate_rec.insert("at".into(), json!(now_iso()));
    gate_rec.insert(
        "queries".into(),
        json!(queries.iter().map(|q| opt_str(q, "q")).collect::<Vec<_>>()),
    );
    gate_rec.insert("query_count".into(), json!(queries.len()));
    gate_rec.insert("hits".into(), json!(ranked.len()));
    gate_rec.insert("top_score".into(), json!(round_to(top_score, 4)));
    gate_rec.insert("sufficiency".into(), json!(suff));
    gate_rec.insert("archetypes".into(), Value::Object(arche_json.clone()));
    gate_rec.insert(
        "external_research_needed".into(),
        json!(suff != "sufficient"),
    );
    gate_rec.insert("per_query".into(), json!(per_query));

    task["knowledge"]["search_status"] = json!("done");
    task["knowledge"]["search_queries"] =
        json!(queries.iter().map(|q| opt_str(q, "q")).collect::<Vec<_>>());
    let matched: Vec<Value> = ranked
        .iter()
        .map(|it| {
            json!({
                "id": it.get("id").cloned().unwrap_or(Value::Null),
                "code": it.get("code").cloned().unwrap_or_else(|| json!("")),
                "title": it.get("title").cloned().unwrap_or_else(|| json!("")),
                "kind": it.get("kind").cloned().unwrap_or_else(|| json!("")),
                "category": it.get("category").cloned().unwrap_or_else(|| json!("")),
                "verified": it.get("verified").cloned().unwrap_or(json!(false)),
                "score": it.get("score").cloned().unwrap_or_else(|| json!(0)),
                "matched_by": it.get("matched_by").cloned().unwrap_or_else(|| json!([])),
            })
        })
        .collect();
    task["knowledge"]["matched_entries"] = json!(matched);
    task["knowledge"]["sufficiency"] = json!(suff);
    task["knowledge"]["dossier"] = json!({
        "generated_at": now_iso(),
        "top": ranked,
        "archetypes": arche_json,
        "sufficiency": suff,
    });

    if let Some(eri) = eri_external_review(task) {
        task["external_resource_review"] = eri.clone();
        gate_rec.insert(
            "external_resource_review".into(),
            json!({
                "status": eri.get("status").cloned().unwrap_or(Value::Null),
                "query_id": eri.get("query_id").cloned().unwrap_or(Value::Null),
                "candidate_count": eri.get("candidate_count").cloned().unwrap_or(Value::Null),
                "detailed_research_required": eri.get("detailed_research_required").cloned().unwrap_or(Value::Null),
            }),
        );
    }
    // 原实现里 gate_rec 是同一个 dict 对象，先 append 进 gates 再补
    // external_resource_review，所以 gates 里那条也带这个字段。这里等效地
    // 最后再 push，避免依赖「引用同一对象」这个隐含前提。
    if let Some(Value::Array(g)) = task.get_mut("knowledge").and_then(|k| k.get_mut("gates")) {
        g.push(Value::Object(gate_rec.clone()));
    }
    log_event(
        &task_id,
        "knowledge_gate",
        Some(&json!({"queries": queries.len(), "hits": ranked.len(), "sufficiency": suff})),
    );
    json!({"ok": true, "gate": gate_rec, "dossier": ranked})
}

fn rank_merged(merged: &BTreeMap<i64, Value>, limit: usize) -> Vec<Value> {
    let mut v: Vec<Value> = merged.values().cloned().collect();
    v.sort_by(|a, b| {
        let sa = a.get("score").and_then(|s| s.as_f64()).unwrap_or(0.0);
        let sb = b.get("score").and_then(|s| s.as_f64()).unwrap_or(0.0);
        let va = truthy(a.get("verified"));
        let vb = truthy(b.get("verified"));
        sb.partial_cmp(&sa)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| va.cmp(&vb))
    });
    v.truncate(limit);
    v
}

/// ERI P2 外部资源复查（可选增强）。ERI 侧不可用/超时/`RTIS_ERI=off` 时静默返回 None。
///
/// 原实现是「写临时 JSON + spawn python 子进程」；这里直接同进程调 [`crate::eri::bridge_gate`]，
/// 输入输出结构与原实现一致（同一个 payload 形状、同一个 review 字段）。
pub fn eri_external_review(task: &Value) -> Option<Value> {
    let flag = std::env::var("RTIS_ERI").unwrap_or_else(|_| "on".into());
    if matches!(flag.to_lowercase().as_str(), "0" | "off" | "false") {
        return None;
    }
    let mut mode = std::env::var("RTIS_RESOLVER_MODE")
        .unwrap_or_else(|_| "rp".into())
        .trim()
        .to_lowercase();
    if !matches!(mode.as_str(), "rp" | "legacy" | "off") {
        mode = "legacy".into();
    }
    if mode == "off" {
        return None;
    }
    // 开关语义（与原实现一致）：**没有可用的 resolver 就返回 None**，不让门禁因为
    // 缺 ERI 而带上一条 error 信封。原实现的判据是「adapter 文件存在」：
    //   mode=rp    → RTIS_ERI_ADAPTER 或 RTIS_ROOT/eri_adapter.py 存在才启用；
    //                否则退到 legacy resolver（RTIS_ERI_RESOLVER 或 eri_p2.py）。
    //   mode=legacy→ 只认 legacy resolver。
    // 移植后 adapter 就是 rtis-kit 自身，所以「显式指定 RTIS_ERI_ADAPTER=já」才启用；
    // 默认（文件已删）与 Python 版默认完全一致：返回 None。
    let adapter = std::env::var("RTIS_ERI_ADAPTER")
        .ok()
        .map(PathBuf::from)
        .or_else(|| Some(rtis_root().join("eri_adapter.py")));
    let legacy = std::env::var("RTIS_ERI_RESOLVER")
        .ok()
        .map(PathBuf::from)
        .unwrap_or_else(crate::eri::eri_p2_default);
    let usable = if mode == "rp" {
        adapter.map(|p| p.is_file()).unwrap_or(false) || legacy.is_file()
    } else {
        legacy.is_file()
    };
    if !usable {
        return None;
    }
    let prof = task.get("profile").cloned().unwrap_or_else(|| json!({}));
    let payload = json!({
        "task_id": task.get("task_id").cloned()
            .or_else(|| task.get("id").cloned())
            .unwrap_or(Value::Null),
        "objective": s_or(task, &["task", "objective"], ""),
        "keywords": as_list(task.get("keywords")).into_iter().take(8).collect::<Vec<_>>(),
        "profile": {
            "dims": prof.get("dims").cloned()
                .or_else(|| prof.get("dimensions").cloned())
                .unwrap_or_else(|| json!({})),
            "archetypes": prof.get("archetypes").cloned().unwrap_or_else(|| json!([])),
        },
        "skills": as_list(task.get("skills")).into_iter().take(8).collect::<Vec<_>>(),
        "workflows": as_list(task.get("workflows")).into_iter().take(8).collect::<Vec<_>>(),
    });
    let out = crate::eri::bridge_gate(&payload, &mode);
    out.get("external_resource_review").cloned()
}

pub fn knowledge_select(task: &mut Value, ids: &[i64], reason: &str) -> Value {
    let tid = s_or(task, &["task", "id"], "");
    let entries: Vec<Value> = ids
        .iter()
        .map(|i| json!({"id": i, "at": now_iso(), "reason": reason}))
        .collect();
    task["knowledge"]["selected_entries"] = json!(entries);
    for i in ids {
        kb_event(
            &tid,
            "selected",
            Some(*i),
            Some(&json!({"via": "rtis.gate.select"})),
        );
    }
    log_event(
        &tid,
        "knowledge_select",
        Some(&json!({"ids": ids, "reason": reason})),
    );
    json!({"selected": ids})
}

pub fn knowledge_reject(task: &mut Value, ids: &[i64], reason: &str) -> Value {
    if reason.is_empty() {
        die(
            "拒绝知识必须写理由（目标架构不匹配/版本不同/证据不足/已过期/超授权/不需要）",
            2,
        );
    }
    let tid = s_or(task, &["task", "id"], "");
    let mut cur = lst(getv(task, &["knowledge", "rejected_entries"]));
    for i in ids {
        cur.push(json!({"id": i, "reason": reason, "at": now_iso()}));
    }
    task["knowledge"]["rejected_entries"] = json!(cur);
    for i in ids {
        kb_event(&tid, "rejected", Some(*i), Some(&json!({"reason": reason})));
    }
    log_event(
        &tid,
        "knowledge_reject",
        Some(&json!({"ids": ids, "reason": reason})),
    );
    json!({"rejected": ids, "reason": reason})
}

pub fn knowledge_apply(task: &mut Value, ids: &[i64], note: &str) -> Value {
    let tid = s_or(task, &["task", "id"], "");
    for i in ids {
        kb_event(&tid, "applied", Some(*i), Some(&json!({"note": note})));
    }
    log_event(
        &tid,
        "knowledge_apply",
        Some(&json!({"ids": ids, "note": note})),
    );
    json!({"applied": ids})
}

// ── 工作流路由 ──────────────────────────────────────────────────────────────

pub fn registry() -> Value {
    yload(&reg_dir().join("workflows.yaml"))
}

pub fn route(task: &mut Value) -> Value {
    let reg = registry();
    let wfs = match reg.get("workflows") {
        Some(Value::Array(a)) => a.clone(),
        _ => Vec::new(),
    };
    let prof = getv(task, &["environment", "site_profile"]).clone();
    let obs: HashSet<String> = lst(getv(task, &["environment", "observations"]))
        .iter()
        .map(py_scalar)
        .collect();
    let text_probe = format!(
        "{} {} {}",
        s_or(task, &["task", "objective"], ""),
        s_or(task, &["task", "target"], ""),
        profile_summary(&prof)
    )
    .to_lowercase();

    // (workflow, score, why)
    let mut selected: Vec<(Value, i64, Vec<String>)> = Vec::new();
    let mut partial: Vec<Value> = Vec::new();
    let mut excluded: Vec<Value> = Vec::new();

    for wf in &wfs {
        let trig = wf.get("trigger").cloned().unwrap_or_else(|| json!({}));
        if truthy(trig.get("always")) {
            selected.push((wf.clone(), 999, vec!["always".into()]));
            continue;
        }
        let mut score: i64 = 0;
        let mut why: Vec<String> = Vec::new();
        if let Some(Value::Object(dims)) = trig.get("dimensions") {
            for (dim, vals) in dims {
                let want: HashSet<String> = match vals {
                    Value::Array(a) => a.iter().map(py_scalar).collect(),
                    other => [py_scalar(other)].into_iter().collect(),
                };
                let Some(entry) = prof.get(dim) else { continue };
                let have: HashSet<String> = match entry.get("value") {
                    Some(Value::Array(a)) => a.iter().map(py_scalar).collect(),
                    Some(Value::Null) | None => HashSet::new(),
                    Some(other) => [py_scalar(other)].into_iter().collect(),
                };
                if have.intersection(&want).next().is_some() {
                    score += 3;
                    why.push(format!("dim:{dim}"));
                }
            }
        }
        for sig in as_list(trig.get("signals")) {
            let s = py_scalar(&sig);
            if obs.contains(&s) {
                score += 2;
                why.push(format!("signal:{s}"));
            }
        }
        for word in as_list(trig.get("business")) {
            let w = py_scalar(&word);
            if !w.is_empty() && text_probe.contains(&w.to_lowercase()) {
                score += 1;
                why.push(format!("kw:{w}"));
            }
        }

        let missing: Vec<Value> = as_list(wf.get("requires"))
            .into_iter()
            .map(|x| py_scalar(&x))
            .filter(|d| !truthy(prof.get(d)))
            .map(|d| json!(d))
            .collect();
        let id = wf.get("id").cloned().unwrap_or(Value::Null);
        if score == 0 {
            excluded.push(json!({
                "id": id,
                "name": opt_str(wf, "name"),
                "reason": "无任何触发证据",
            }));
        } else if !missing.is_empty() {
            partial.push(json!({
                "id": id,
                "name": opt_str(wf, "name"),
                "score": score,
                "why": why,
                "missing_dimensions": missing,
                "reason": "有触发证据但关键维度未知，需先补信息",
            }));
        } else {
            selected.push((wf.clone(), score, why));
        }
    }

    selected.sort_by_key(|x| std::cmp::Reverse(x.1));
    let sel: Vec<Value> = selected
        .iter()
        .map(|(wf, score, why)| {
            json!({
                "id": wf.get("id").cloned().unwrap_or(Value::Null),
                "name": opt_str(wf, "name"),
                "score": if *score == 999 { Value::Null } else { json!(score) },
                "why": why,
                "phases": wf.get("phases").cloned().unwrap_or_else(|| json!([])),
                "knowledge_queries": wf.get("knowledge_queries").cloned().unwrap_or_else(|| json!([])),
                "related_skills": wf.get("related_skills").cloned().unwrap_or_else(|| json!([])),
                "stop_conditions": wf.get("stop_conditions").cloned().unwrap_or_else(|| json!([])),
                "excluded_activities": wf.get("excluded_activities").cloned().unwrap_or_else(|| json!([])),
            })
        })
        .collect();

    let mut roles: Vec<Value> = Vec::new();
    let mut skills: Vec<Value> = Vec::new();
    let mut stops: Vec<Value> = Vec::new();
    for wf in &sel {
        for ph in as_list(wf.get("phases")) {
            if let Some(r) = ph.get("role") {
                if truthy(Some(r)) && !roles.contains(r) {
                    roles.push(r.clone());
                }
            }
        }
        for s in as_list(wf.get("related_skills")) {
            if !skills.contains(&s) {
                skills.push(s);
            }
        }
        for s in as_list(wf.get("stop_conditions")) {
            if !stops.contains(&s) {
                stops.push(s);
            }
        }
    }

    task["planning"]["selected_workflows"] = json!(sel);
    task["planning"]["excluded_workflows"] = json!(excluded);
    task["planning"]["partial_workflows"] = json!(partial);
    task["planning"]["selected_roles"] = json!(roles);
    task["planning"]["selected_skills"] = json!(skills);
    task["planning"]["stop_conditions"] = json!(stops);
    let tid = s_or(task, &["task", "id"], "");
    log_event(
        &tid,
        "route",
        Some(&json!({
            "selected": sel.iter().map(|s| s.get("id").cloned().unwrap_or(Value::Null)).collect::<Vec<_>>(),
            "excluded": excluded.len(),
            "partial": partial.len(),
        })),
    );

    json!({
        "ok": true,
        "selected": sel.iter().map(|s| json!({
            "id": s.get("id").cloned().unwrap_or(Value::Null),
            "name": s.get("name").cloned().unwrap_or_else(|| json!("")),
            "why": s.get("why").cloned().unwrap_or_else(|| json!([])),
        })).collect::<Vec<_>>(),
        "partial": partial,
        "excluded": excluded,
        "roles": roles,
        "skills": skills,
        "stop_conditions": stops,
        "profile_summary": profile_summary(&prof),
    })
}

// ── 交接协议 ────────────────────────────────────────────────────────────────

pub const HANDOFF_FIELDS: [&str; 14] = [
    "task_id",
    "role",
    "status",
    "input_summary",
    "environment_profile",
    "knowledge_consulted",
    "related_skills",
    "actions_completed",
    "evidence",
    "findings",
    "assumptions",
    "limitations",
    "unresolved_questions",
    "next_recommendation",
];

pub struct HandoffInput {
    pub role: String,
    pub status: String,
    pub summary: String,
    pub findings: Vec<String>,
    pub evidence: Vec<String>,
    pub next_rec: String,
    pub limitations: Vec<String>,
    pub assumptions: Vec<String>,
    pub unresolved: Vec<String>,
}

pub fn handoff_create(task: &mut Value, input: &HandoffInput) -> Value {
    let task_id = s_or(task, &["task", "id"], "");
    let seq = arr_len(task, &["execution", "handoffs"]) + 1;
    let rec = json!({
        "handoff_seq": seq,
        "at": now_iso(),
        "task_id": task_id,
        "role": input.role,
        "status": input.status,
        "input_summary": input.summary,
        "environment_profile": profile_summary(getv(task, &["environment", "site_profile"])),
        "knowledge_consulted": lst(getv(task, &["knowledge", "selected_entries"]))
            .iter().map(|e| e.get("id").cloned().unwrap_or(Value::Null)).collect::<Vec<_>>(),
        "related_skills": getv(task, &["planning", "selected_skills"]).clone(),
        "actions_completed": lst(getv(task, &["execution", "completed_phases"]))
            .iter().map(|p| p.get("phase").cloned().unwrap_or(Value::Null)).collect::<Vec<_>>(),
        "evidence": input.evidence,
        "findings": input.findings,
        "assumptions": input.assumptions,
        "limitations": input.limitations,
        "unresolved_questions": input.unresolved,
        "next_recommendation": input.next_rec,
    });

    let dir = tasks_dir().join(&task_id).join("handoffs");
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join(format!("{:02}-{}.yaml", seq, input.role));
    // `yaml.safe_dump(..., sort_keys=False)` 的等价：结构体字段顺序 = 声明顺序。
    let yaml_text = dump_handoff_yaml(&rec);
    let _ = std::fs::write(&file, yaml_text);

    if let Some(Value::Array(h)) = task
        .get_mut("execution")
        .and_then(|e| e.get_mut("handoffs"))
    {
        h.push(json!({"seq": seq, "role": input.role, "status": input.status, "path": file.to_string_lossy()}));
    }
    for fnd in &input.findings {
        if let Some(Value::Array(v)) = task
            .get_mut("execution")
            .and_then(|e| e.get_mut("findings"))
        {
            v.push(json!({"at": now_iso(), "role": input.role, "finding": fnd}));
        }
    }
    log_event(
        &task_id,
        "handoff",
        Some(&json!({"seq": seq, "role": input.role, "status": input.status})),
    );
    json!({"ok": true, "handoff": rec, "path": file.to_string_lossy()})
}

/// handoff YAML 的写入顺序（`yaml.safe_dump(sort_keys=False)` 的等价物）。
///
/// 与 [`HANDOFF_FIELDS`] 是两件事：后者是「必填校验」的字段集（14 项），
/// 这里多出 `handoff_seq` 与 `at` —— 它们是回执自带的自描述字段，不是交接口径。
/// 早先错用 HANDOFF_FIELDS 拼 YAML，症状是文件少了序号与时间戳，
/// 下游 `outstanding` 读 `at` 恒为 null。
const HANDOFF_WRITE_ORDER: [&str; 16] = [
    "handoff_seq",
    "at",
    "task_id",
    "role",
    "status",
    "input_summary",
    "environment_profile",
    "knowledge_consulted",
    "related_skills",
    "actions_completed",
    "evidence",
    "findings",
    "assumptions",
    "limitations",
    "unresolved_questions",
    "next_recommendation",
];

fn dump_handoff_yaml(rec: &Value) -> String {
    let mut lines: Vec<String> = Vec::new();
    for key in HANDOFF_WRITE_ORDER {
        let v = rec.get(key).cloned().unwrap_or(Value::Null);
        match v {
            Value::Array(a) => {
                if a.is_empty() {
                    lines.push(format!("{key}: []"));
                } else {
                    lines.push(format!("{key}:"));
                    for item in a {
                        lines.push(format!("- {}", yaml_scalar(&item)));
                    }
                }
            }
            other => lines.push(format!("{key}: {}", yaml_scalar(&other))),
        }
    }
    lines.join("\n") + "\n"
}

fn yaml_scalar(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => if *b { "true" } else { "false" }.into(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => {
            // 需要引号时用单引号（YAML 里最安全），否则裸写。
            let needs = s.is_empty()
                || s.starts_with(|c: char| {
                    c.is_ascii_digit() || "-?:,[]{}#&*!|>'\"%@`".contains(c)
                })
                || s.contains(": ")
                || s.contains('\n')
                || s.trim() != s;
            if needs {
                format!("'{}'", s.replace('\'', "''"))
            } else {
                s.clone()
            }
        }
        other => other.to_string(),
    }
}

pub fn handoff_check(task: &Value) -> Value {
    let hs = lst(getv(task, &["execution", "handoffs"]));
    let mut problems: Vec<String> = Vec::new();
    let mut acts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for h in &hs {
        let path = PathBuf::from(opt_str(h, "path"));
        if !path.exists() {
            problems.push(format!("交接文件丢失: {}", path.display()));
            continue;
        }
        let data = yload(&path);
        let miss: Vec<&str> = HANDOFF_FIELDS
            .iter()
            .copied()
            .filter(|k| !matches!(data.get(*k), Some(v) if !v.is_null()))
            .collect();
        if !miss.is_empty() {
            problems.push(format!(
                "#{} {} 缺字段: {}",
                py_scalar(h.get("seq").unwrap_or(&Value::Null)),
                opt_str(h, "role"),
                miss.join(", ")
            ));
        }
        let status = opt_str(&data, "status");
        if !truthy(data.get("evidence")) && matches!(status, "completed" | "partial") {
            problems.push(format!(
                "#{} {} 声称 {status} 但无 evidence",
                py_scalar(h.get("seq").unwrap_or(&Value::Null)),
                opt_str(h, "role")
            ));
        }
        let role = opt_str(h, "role").to_string();
        for a in as_list(data.get("actions_completed")) {
            acts.entry(py_scalar(&a)).or_default().push(role.clone());
        }
    }
    let dup: Map<String, Value> = acts
        .iter()
        .filter(|(_, r)| r.len() > 1)
        .map(|(a, r)| (a.clone(), json!(r)))
        .collect();
    json!({
        "handoffs": hs.len(),
        "problems": problems,
        "duplicated_actions": dup,
        "ok": problems.is_empty(),
    })
}

// ── 技能索引 / 推荐 ─────────────────────────────────────────────────────────

pub fn build_skill_index() -> Value {
    let mut items: Vec<Value> = Vec::new();
    let mut files: Vec<PathBuf> = std::fs::read_dir(skills_dir())
        .map(|d| {
            d.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("md"))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    for f in files {
        let Ok(txt) = std::fs::read_to_string(&f) else {
            continue;
        };
        let mut meta = Map::new();
        if let Some(rest) = txt.strip_prefix("---") {
            if let Some(end) = rest.find("\n---") {
                if let Ok(Value::Object(m)) = serde_yaml_ng::from_str::<Value>(&rest[..end]) {
                    meta = m;
                }
            }
        }
        let stem = f
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        items.push(json!({
            "skill_id": meta.get("name").map(py_scalar).filter(|s| !s.is_empty() && s != "None")
                .unwrap_or(stem),
            "file": f.to_string_lossy(),
            "role": meta.get("role").map(py_scalar).filter(|s| s != "None").unwrap_or_default(),
            "enabled": meta.get("enabled").cloned().unwrap_or(json!(true)),
            "description": meta.get("description").map(py_scalar).unwrap_or_default().trim().to_string(),
            "when_to_use": meta.get("whenToUse").map(py_scalar).unwrap_or_default().trim().to_string(),
            "generator": meta.get("generator").map(py_scalar).filter(|s| s != "None").unwrap_or_default(),
        }));
    }
    let idx = json!({"generated_at": now_iso(), "count": items.len(), "skills": items});
    let _ = jdump(&reg_dir().join("skills-index.json"), &idx);
    idx
}

/// 任务特征词：英文/标识符整体保留，中文按 2-gram + 4 字滑窗切（两种粒度都试）。
pub fn probe_tokens(text: &str) -> Vec<String> {
    let re = Regex::new(r"[A-Za-z0-9_./+\-]{3,}|[\u{4e00}-\u{9fff}]+").unwrap();
    let cjk_only = Regex::new(r"^[\u{4e00}-\u{9fff}]+$").unwrap();
    let mut toks: Vec<String> = Vec::new();
    for m in re.find_iter(text) {
        let s = m.as_str();
        if cjk_only.is_match(s) {
            let chars: Vec<char> = s.chars().collect();
            if chars.len() <= 4 {
                toks.push(s.to_string());
            } else {
                let mut i = 0;
                while i + 2 <= chars.len() {
                    toks.push(chars[i..i + 2].iter().collect());
                    i += 1;
                }
                let mut i = 0;
                while i + 4 <= chars.len() {
                    toks.push(chars[i..i + 4].iter().collect());
                    i += 2;
                }
            }
        } else {
            toks.push(s.to_lowercase());
        }
    }
    let mut seen = HashSet::new();
    toks.retain(|t| !t.is_empty() && seen.insert(t.clone()));
    toks
}

pub fn recommend_skills(task: &Value, limit: usize) -> Value {
    let mut idx = jload(&reg_dir().join("skills-index.json"), Value::Null);
    if !truthy(Some(&idx)) {
        idx = build_skill_index();
    }
    let prof = getv(task, &["environment", "site_profile"]).clone();
    let probe = format!(
        "{} {} {} {}",
        s_or(task, &["task", "objective"], ""),
        s_or(task, &["task", "target"], ""),
        profile_summary(&prof),
        lst(getv(task, &["environment", "observations"]))
            .iter()
            .map(py_scalar)
            .collect::<Vec<_>>()
            .join(" ")
    )
    .to_lowercase();

    let wf_skills: HashSet<String> = lst(getv(task, &["planning", "selected_skills"]))
        .iter()
        .map(py_scalar)
        .collect();
    let sel_roles: HashSet<String> = lst(getv(task, &["planning", "selected_roles"]))
        .iter()
        .map(py_scalar)
        .collect();
    let toks = probe_tokens(&probe);

    let mut scored: Vec<Value> = Vec::new();
    for s in as_list(idx.get("skills")) {
        if s.get("enabled") == Some(&json!(false)) {
            continue;
        }
        let mut score = 0.0f64;
        let mut why: Vec<String> = Vec::new();
        let skill_id = opt_str(&s, "skill_id").to_string();
        if wf_skills.contains(&skill_id) {
            score += 5.0;
            why.push("workflow".into());
        }
        let hay = format!(
            "{} {} {}",
            opt_str(&s, "description"),
            opt_str(&s, "when_to_use"),
            skill_id
        )
        .to_lowercase();
        for tok in &toks {
            if !tok.is_empty() && hay.contains(tok.as_str()) {
                score += 0.6;
                why.push(format!("kw:{tok}"));
            }
        }
        let role = opt_str(&s, "role");
        if !role.is_empty()
            && matches!(role, "recon" | "vuln-scan" | "exploit" | "internal")
            && sel_roles.contains(role)
        {
            score += 1.5;
            why.push(format!("role:{role}"));
        }
        if score > 0.0 {
            let mut uniq: Vec<String> = why.clone();
            uniq.sort();
            uniq.dedup();
            uniq.truncate(6);
            scored.push(json!({
                "skill_id": skill_id,
                "role": role,
                "score": round_to(score, 2),
                "why": uniq,
                "skill_md": opt_str(&s, "file"),
            }));
        }
    }
    scored.sort_by(|a, b| {
        let sb = b.get("score").and_then(|x| x.as_f64()).unwrap_or(0.0);
        let sa = a.get("score").and_then(|x| x.as_f64()).unwrap_or(0.0);
        sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal)
    });
    let count = scored.len();
    scored.truncate(limit);
    json!({
        "ok": true,
        "count": count,
        "items": scored,
        "index_size": idx.get("count").cloned().unwrap_or(Value::Null),
    })
}

// ── 工具注册表 ──────────────────────────────────────────────────────────────

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let cand = dir.join(name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

pub fn build_tool_registry() -> Value {
    let cli_tools: [(&str, &str, &[&str]); 16] = [
        ("nmap", "端口/服务扫描", &["nmap", "-h"]),
        ("nuclei", "模板化漏洞扫描", &["nuclei", "-version"]),
        ("fscan", "内网综合扫描", &["fscan", "-h"]),
        ("gogo", "内网测绘", &["gogo", "-h"]),
        ("suo5", "WebShell SOCKS5 隧道", &["suo5", "-h"]),
        ("frpc", "frp 客户端", &["frpc", "-v"]),
        ("chisel", "HTTP 隧道", &["chisel", "--version"]),
        ("ffuf", "目录/参数爆破", &["ffuf", "-V"]),
        ("sqlmap", "SQL 注入", &["sqlmap", "--version"]),
        ("hashcat", "离线破解", &["hashcat", "--version"]),
        ("subfinder", "子域枚举", &["subfinder", "-version"]),
        ("pd-httpx", "HTTP 探活/指纹", &["pd-httpx", "-version"]),
        ("frida", "动态 Hook", &["frida", "--version"]),
        ("jadx", "APK 反编译", &["jadx", "--version"]),
        ("node", "JS 运行时（知识桥/前端复现）", &["node", "-v"]),
        ("python3", "脚本运行时", &["python3", "-V"]),
    ];
    let mut items: Vec<Value> = Vec::new();
    for (name, purpose, probe) in cli_tools {
        let exists = which(name).is_some();
        let mut version = String::new();
        if exists {
            let argv: Vec<String> = probe.iter().map(|s| s.to_string()).collect();
            match crate::proc::run(&argv, Duration::from_secs(8), None) {
                Ok(o) => {
                    let raw = if !o.stdout.trim().is_empty() {
                        o.stdout
                    } else {
                        o.stderr
                    };
                    version = raw
                        .trim()
                        .lines()
                        .next()
                        .unwrap_or("")
                        .chars()
                        .take(80)
                        .collect();
                }
                Err(_) => version = "(probe failed)".into(),
            }
        }
        items.push(json!({
            "name": name, "kind": "cli", "purpose": purpose, "installed": exists,
            "version": version, "readonly": true, "external": true,
        }));
    }
    items.push(json!({
        "name": "rtis_kb（node 桥）", "kind": "mcp", "purpose": "知识检索/关系/反知识/事件",
        "installed": kb_bridge().exists(), "version": "", "readonly": false, "external": false,
    }));
    items.push(json!({
        "name": "rtis-task（Rust）", "kind": "cli", "purpose": "编排/画像/路由/复盘",
        "installed": true, "version": "1", "readonly": false, "external": false,
    }));
    items.push(json!({
        "name": "knowledge.db", "kind": "datastore", "purpose": "POC 知识库（只读访问，事件 append）",
        "installed": kb_path().exists(), "version": "", "readonly": true, "external": false,
    }));
    items.push(json!({
        "name": "rtis_mcp.mjs", "kind": "mcp", "purpose": "zcode MCP 入口（含 RTIS 工具）",
        "installed": redteam_root().join("scripts/rtis_mcp.mjs").exists(), "version": "",
        "readonly": false, "external": false,
    }));
    let reg = json!({"generated_at": now_iso(), "items": items});
    let _ = jdump(&reg_dir().join("tools.json"), &reg);
    reg
}

// ── 复盘 ────────────────────────────────────────────────────────────────────

pub fn aar(task: &mut Value) -> Value {
    let tid = s_or(task, &["task", "id"], "");
    let prof = getv(task, &["environment", "site_profile"]).clone();
    let hs = lst(getv(task, &["execution", "handoffs"]));
    let k = getv(task, &["knowledge"]).clone();

    let mut kw = Map::new();
    kw.insert("run".into(), json!(tid));
    kw.insert("limit".into(), json!(500));
    let tr = kb("trace", kw);
    let events = if truthy(tr.get("ok")) {
        as_list(tr.get("result").and_then(|r| r.get("items")))
    } else {
        Vec::new()
    };
    let mut cnt: BTreeMap<String, i64> = BTreeMap::new();
    for e in &events {
        let key = e
            .get("event")
            .map(py_scalar)
            .filter(|s| !s.is_empty() && s != "None")
            .unwrap_or_else(|| "?".into());
        *cnt.entry(key).or_insert(0) += 1;
    }

    let planned: Vec<Value> = lst(getv(task, &["planning", "selected_workflows"]))
        .iter()
        .flat_map(|wf| as_list(wf.get("phases")))
        .map(|p| p.get("phase").cloned().unwrap_or(Value::Null))
        .collect();
    let done: Vec<Value> = lst(getv(task, &["execution", "completed_phases"]))
        .iter()
        .map(|p| p.get("phase").cloned().unwrap_or(Value::Null))
        .collect();
    let phase_gap: Vec<Value> = planned
        .iter()
        .filter(|p| !done.contains(p))
        .cloned()
        .collect();

    let rec = json!({
        "task_id": tid,
        "generated_at": now_iso(),
        "status": s_or(task, &["task", "status"], ""),
        "site_profile": prof,
        "selected_workflows": lst(getv(task, &["planning", "selected_workflows"]))
            .iter().map(|w| w.get("id").cloned().unwrap_or(Value::Null)).collect::<Vec<_>>(),
        "planned_phases": planned,
        "actual_phases": done,
        "phase_gap": phase_gap,
        "knowledge": {
            "search_status": k.get("search_status").cloned().unwrap_or(Value::Null),
            "sufficiency": k.get("sufficiency").cloned().unwrap_or(Value::Null),
            "queries": arr_len(&k, &["search_queries"]),
            "matched": arr_len(&k, &["matched_entries"]),
            "selected": arr_len(&k, &["selected_entries"]),
            "rejected": arr_len(&k, &["rejected_entries"]),
            "events": cnt,
            "telemetry_ok": !events.is_empty(),
        },
        "handoffs": hs.len(),
        "findings": arr_len(task, &["execution", "findings"]),
        "gap_questions": KNOWLEDGE_GAP_QUESTIONS,
        "knowledge_miss_hypothesis": gap_hypothesis(&k, &events),
        "improvement_candidates": improvements(task, &planned, &done),
        "regression_candidates": [format!("复现 {tid} 的画像→门禁→路由链")],
    });
    task["final"]["postmortem_status"] = json!("done");
    let d = reports_dir().join(&tid);
    let _ = std::fs::create_dir_all(&d);
    let _ = jdump(&d.join("aar.json"), &rec);
    let _ = std::fs::write(d.join("aar.md"), aar_markdown(&rec));
    log_event(
        &tid,
        "aar",
        Some(&json!({"phases_gap": arr_len(&rec, &["phase_gap"])})),
    );
    rec
}

pub fn gap_hypothesis(k: &Value, events: &[Value]) -> &'static str {
    if k.get("search_status").and_then(|s| s.as_str()) != Some("done") {
        return "未执行检索（流程缺陷：门禁未跑）";
    }
    if !truthy(k.get("matched_entries")) {
        return "检索执行了但零命中 ⇒ 可能真缺知识，或查询词与索引词表不匹配（先扩同义词再判断）";
    }
    if !truthy(k.get("selected_entries")) {
        return "命中但未选择 ⇒ 相关性够但未采用，需复核打分与人工判读";
    }
    if !events
        .iter()
        .any(|e| e.get("event").and_then(|x| x.as_str()) == Some("applied"))
    {
        return "已选择但无 applied 事件 ⇒ 知识被打开却没落到动作（复用断裂）";
    }
    "知识链完整（retrieved→opened→selected→applied）"
}

pub fn improvements(task: &Value, planned: &[Value], done: &[Value]) -> Vec<String> {
    let mut out_: Vec<String> = Vec::new();
    if getv(task, &["knowledge", "sufficiency"]).as_str() == Some("insufficient") {
        out_.push("该站型知识不足：候选新增 Case，但需用户授权后才写库".into());
    }
    let miss: Vec<String> = planned
        .iter()
        .filter(|p| !done.contains(p))
        .map(py_scalar)
        .collect();
    if !miss.is_empty() {
        out_.push(format!("计划阶段未完成: {}", miss.join(", ")));
    }
    if !tst(getv(task, &["execution", "handoffs"])) {
        out_.push("无结构化交接：执行结果无法被下一个角色直接消费".into());
    }
    out_
}

pub fn aar_markdown(rec: &Value) -> String {
    let join_or = |v: &Value, sep: &str| -> String {
        let items: Vec<String> = as_list(Some(v)).iter().map(py_scalar).collect();
        if items.is_empty() {
            "无".to_string()
        } else {
            items.join(sep)
        }
    };
    let mut lines: Vec<String> = vec![
        format!("# AAR · {}", s_or(rec, &["task_id"], "")),
        String::new(),
        format!("- 状态：{}", s_or(rec, &["status"], "")),
        format!(
            "- 站型画像：{}",
            profile_summary(
                &rec.get("site_profile")
                    .cloned()
                    .unwrap_or_else(|| json!({}))
            )
        ),
        format!(
            "- 工作流：{}",
            join_or(rec.get("selected_workflows").unwrap_or(&Value::Null), ", ")
        ),
        String::new(),
        "## 阶段".into(),
        String::new(),
    ];
    lines.push(format!(
        "- 计划：{}",
        join_or(rec.get("planned_phases").unwrap_or(&Value::Null), ", ")
    ));
    lines.push(format!(
        "- 实际：{}",
        join_or(rec.get("actual_phases").unwrap_or(&Value::Null), ", ")
    ));
    lines.push(format!(
        "- 缺口：{}",
        join_or(rec.get("phase_gap").unwrap_or(&Value::Null), ", ")
    ));
    lines.push(String::new());
    lines.push("## 知识调用".into());
    lines.push(String::new());
    lines.push(format!(
        "```json\n{}\n```",
        serde_json::to_string_pretty(rec.get("knowledge").unwrap_or(&Value::Null))
            .unwrap_or_default()
    ));
    lines.push(String::new());
    lines.push(format!(
        "**遗漏假设**：{}",
        s_or(rec, &["knowledge_miss_hypothesis"], "")
    ));
    lines.push(String::new());
    lines.push("## 改进候选".into());
    lines.push(String::new());
    let imps = as_list(rec.get("improvement_candidates"));
    if imps.is_empty() {
        lines.push("- 无".into());
    } else {
        for x in imps {
            lines.push(format!("- {}", py_scalar(&x)));
        }
    }
    lines.push(String::new());
    lines.push("## 六问（逐条回答后才允许提出新增知识）".into());
    lines.push(String::new());
    for (i, q) in KNOWLEDGE_GAP_QUESTIONS.iter().enumerate() {
        lines.push(format!("{}. {}", i + 1, q));
    }
    lines.join("\n") + "\n"
}

// ── 回归测试 ────────────────────────────────────────────────────────────────

fn record(results: &mut Vec<Value>, name: &str, ok: bool, detail: Value, expect: &str) {
    results.push(json!({"name": name, "ok": ok, "detail": detail, "expect": expect}));
}

fn read_trim(path: &Path, limit: usize) -> String {
    std::fs::read_to_string(path)
        .map(|s| s.chars().take(limit).collect())
        .unwrap_or_default()
}

fn self_exe() -> Vec<String> {
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| "rtis-task".into());
    vec![exe]
}

/// 回归用例：全部离线（本地样本 + 知识库），不访问任何目标。
pub fn run_tests(case: &str) -> Value {
    let mut results: Vec<Value> = Vec::new();
    let sample_dir = PathBuf::from("/home/emo/code/pensting/openredir-landing/raw");
    let sample = sample_dir.join("T1_final.html");
    let sample_exists = sample.exists();
    let sample_body = if sample_exists {
        read_trim(&sample, 200_000)
    } else {
        String::new()
    };

    // T1 站型识别：真实样本
    if sample_exists {
        let mut t = blank_task(
            "白牌站群落地页 hex2bin 参数分析",
            "https://example-landing.test/",
            "recon",
            &["example-landing.test".to_string()],
            &[],
        );
        let r = profile_scan(
            &mut t,
            "https://example-landing.test/?_s=1",
            "",
            &sample_body,
        );
        let values: Vec<String> = as_list(r.get("applied")).iter().map(py_scalar).collect();
        let has_gen = values.iter().any(|v| v.contains("hex2bin-page"));
        let has_biz = values.iter().any(|v| v.contains("business_type="));
        record(
            &mut results,
            "T1 站型识别（真实样本）",
            has_gen && has_biz,
            json!({
                "applied": values.iter().take(8).collect::<Vec<_>>(),
                "signals": as_list(r.get("signals_hit")).iter()
                    .map(|h| h.get("id").cloned().unwrap_or(Value::Null)).collect::<Vec<_>>(),
            }),
            "命中 hex2bin-page 并给出 business_type 候选",
        );
        let conf = getv(
            &t,
            &["environment", "site_profile", "business_type", "confidence"],
        )
        .as_f64()
        .unwrap_or(0.0);
        record(
            &mut results,
            "T1b 置信度不是 1.0（不允许单信号定案）",
            conf < 1.0,
            json!({"confidence": conf}),
            "< 1.0",
        );
    } else {
        record(
            &mut results,
            "T1 站型识别（真实样本）",
            false,
            json!(format!("样本缺失: {}", sample.display())),
            "样本存在",
        );
    }

    // T2 知识优先检索
    let queries = [
        "hex2bin 落地页 参数 归一化",
        "_tpl_ 模板 语义",
        "站群跳转中枢",
        "CloudFront 源站 IP",
        "响应加密 明文旁路",
        "文件流 导出 越权",
        "swagger 未授权",
    ];
    let mut hits = Map::new();
    for q in queries {
        let r = kb_search(q, 5, "", "");
        let v: Vec<Value> = as_list(r.get("items"))
            .iter()
            .map(|i| {
                json!({
                    "id": i.get("id").cloned().unwrap_or(Value::Null),
                    "score": round_to(i.get("score").and_then(|s| s.as_f64()).unwrap_or(0.0), 3),
                })
            })
            .collect();
        hits.insert(q.to_string(), json!(v));
    }
    let covered = hits.values().filter(|v| truthy(Some(v))).count();
    record(
        &mut results,
        "T2 知识优先检索（7 组特征查询）",
        covered >= 5,
        json!({"covered": covered, "total": queries.len(), "hits": hits}),
        "≥5 组有命中",
    );

    // T3 路由
    if sample_exists {
        let mut t2 = blank_task(
            "白牌站群落地页",
            "https://example-landing.test/",
            "recon",
            &[],
            &[],
        );
        profile_scan(
            &mut t2,
            "https://example-landing.test/?_s=1",
            "",
            &sample_body,
        );
        let r2 = route(&mut t2);
        let ids: Vec<String> = as_list(r2.get("selected"))
            .iter()
            .map(|s| py_scalar(s.get("id").unwrap_or(&Value::Null)))
            .collect();
        record(
            &mut results,
            "T3 工作流路由（白牌 → WF-01）",
            ids.iter().any(|i| i == "WF-01"),
            json!({"selected": ids, "why": as_list(r2.get("selected")).iter().take(3).cloned().collect::<Vec<_>>()}),
            "含 WF-01",
        );
        record(
            &mut results,
            "T3b 未把内网工作流误选",
            !ids.iter().any(|i| i == "WF-12"),
            json!({"selected": ids}),
            "不含 WF-12",
        );
        record(
            &mut results,
            "T3c 有排除项与理由",
            arr_len(&r2, &["excluded"]) > 0,
            json!({"excluded": arr_len(&r2, &["excluded"])}),
            ">0",
        );
    }

    // T4 知识调用审计
    let mut t3 = blank_task("审计事件链验证", "kb-audit-test", "recon", &[], &[]);
    let g = gate(
        &mut t3,
        &["hex2bin 参数 diff".to_string()],
        &GateOpts {
            limit: 5,
            record_events: true,
        },
    );
    let mut kw = Map::new();
    kw.insert("run".into(), json!(s_or(&t3, &["task", "id"], "")));
    kw.insert("limit".into(), json!(200));
    let tr = kb("trace", kw);
    let ev = if truthy(tr.get("ok")) {
        as_list(tr.get("result").and_then(|r| r.get("items")))
    } else {
        Vec::new()
    };
    let kinds: Vec<String> = {
        let mut v: Vec<String> = ev
            .iter()
            .map(|e| py_scalar(e.get("event").unwrap_or(&Value::Null)))
            .collect();
        v.sort();
        v.dedup();
        v
    };
    record(
        &mut results,
        "T4 知识调用审计（search/returned 落事件）",
        kinds.iter().any(|k| k == "search") && kinds.iter().any(|k| k == "returned"),
        json!({"events": kinds, "count": ev.len(), "hits": g.get("gate").and_then(|x| x.get("hits")).cloned().unwrap_or(Value::Null)}),
        "含 search 与 returned",
    );

    // T5 复盘
    let a = aar(&mut t3);
    record(
        &mut results,
        "T5 复盘生成（含六问与遗漏假设）",
        truthy(a.get("gap_questions")) && truthy(a.get("knowledge_miss_hypothesis")),
        json!({"hypothesis": s_or(&a, &["knowledge_miss_hypothesis"], ""),
               "events": a.get("knowledge").and_then(|k| k.get("events")).cloned().unwrap_or(Value::Null)}),
        "六问非空",
    );

    // T6 交接协议
    let mut t4 = blank_task("交接测试", "x", "recon", &[], &[]);
    let h = handoff_create(
        &mut t4,
        &HandoffInput {
            role: "recon".into(),
            status: "completed".into(),
            summary: "收集完成".into(),
            findings: vec!["资产 3 个".into()],
            evidence: vec!["asset#1".into()],
            next_rec: "进 vuln-scan".into(),
            limitations: vec![],
            assumptions: vec![],
            unresolved: vec![],
        },
    );
    let chk = handoff_check(&t4);
    record(
        &mut results,
        "T6 交接协议完整性",
        truthy(chk.get("ok")),
        json!({"problems": chk.get("problems").cloned().unwrap_or(Value::Null), "handoffs": chk.get("handoffs").cloned().unwrap_or(Value::Null), "path": h.get("path").cloned().unwrap_or(Value::Null)}),
        "无缺字段",
    );

    // T7 技能索引
    let idx = build_skill_index();
    let idx_count = idx.get("count").and_then(|c| c.as_i64()).unwrap_or(0);
    record(
        &mut results,
        "T7 技能索引",
        idx_count >= 120,
        json!({"count": idx_count}),
        "≥120",
    );

    // T8 工具注册表
    let tr2 = build_tool_registry();
    let installed: Vec<String> = as_list(tr2.get("items"))
        .iter()
        .filter(|i| truthy(i.get("installed")))
        .map(|i| py_scalar(i.get("name").unwrap_or(&Value::Null)))
        .collect();
    record(
        &mut results,
        "T8 工具注册表探测",
        installed.len() >= 3,
        json!({"installed": installed.iter().take(10).collect::<Vec<_>>()}),
        "≥3 个可用",
    );

    // T9 状态机：跳阶段必须写理由
    let mut t9 = blank_task("状态机测试", "x", "recon", &[], &[]);
    save_task(&mut t9);
    let tid9 = s_or(&t9, &["task", "id"], "");
    let mut no_reason = self_exe();
    no_reason.extend(["task", "transition", &tid9, "WORKFLOW_PLANNING"].map(String::from));
    let r_no = crate::proc::run(&no_reason, Duration::from_secs(60), None)
        .map(|o| o.stdout)
        .unwrap_or_default();
    let ok_reject = r_no.contains("\"ok\": false");
    let mut with_reason = self_exe();
    with_reason.extend(
        [
            "task",
            "transition",
            &tid9,
            "WORKFLOW_PLANNING",
            "--reason",
            "回归测试：直接进入规划",
        ]
        .map(String::from),
    );
    let _ = crate::proc::run(&with_reason, Duration::from_secs(60), None);
    let t9b = load_task(&tid9);
    let skipped: Vec<String> = lst(getv(&t9b, &["task", "skipped_phases"]))
        .iter()
        .map(|x| py_scalar(x.get("state").unwrap_or(&Value::Null)))
        .collect();
    record(
        &mut results,
        "T9 跳阶段门禁（无理由拒绝 / 有理由记录 skipped）",
        ok_reject && skipped.len() >= 3,
        json!({"rejected_without_reason": ok_reject, "skipped": skipped}),
        "拒绝无理由跳级且记录 skipped",
    );

    // T10 拒绝知识必须写理由
    let mut t10 = blank_task("拒绝理由测试", "x", "recon", &[], &[]);
    let tid10 = s_or(&t10, &["task", "id"], "");
    save_task(&mut t10);
    let mut bad = self_exe();
    bad.extend(["knowledge", "reject", &tid10, "--ids", "73"].map(String::from));
    let r_bad = crate::proc::run(&bad, Duration::from_secs(60), None)
        .map(|o| o.stdout)
        .unwrap_or_default();
    let ok_reject2 = r_bad.contains("\"ok\": false");
    knowledge_reject(&mut t10, &[73], "版本不同");
    let rej_len = arr_len(&t10, &["knowledge", "rejected_entries"]);
    record(
        &mut results,
        "T10 知识拒绝必须带理由",
        ok_reject2 && rej_len == 1,
        json!({"rejected_without_reason": ok_reject2,
               "entries": getv(&t10, &["knowledge", "rejected_entries"]).clone()}),
        "无理由被拒 + 有理由入库",
    );

    // T11 角色稿 RTIS 段覆盖
    let (mut total, mut with_block) = (0usize, 0usize);
    if let Ok(eng) = std::fs::read_dir(engagements_dir()) {
        for e in eng.flatten() {
            let agents = e.path().join("agents");
            let Ok(rd) = std::fs::read_dir(agents) else {
                continue;
            };
            for f in rd.flatten() {
                let p = f.path();
                if p.extension().and_then(|x| x.to_str()) != Some("md") {
                    continue;
                }
                total += 1;
                if read_trim(&p, usize::MAX).contains(ROLE_MARK_BEGIN) {
                    with_block += 1;
                }
            }
        }
    }
    record(
        &mut results,
        "T11 角色稿 RTIS 段覆盖",
        total > 0 && with_block == total,
        json!({"files": total, "with_block": with_block}),
        "全部角色稿含 rtis 段",
    );

    // T12 工作流注册表结构完整性
    let reg = registry();
    let wfs = as_list(reg.get("workflows"));
    let required = [
        "id",
        "name",
        "description",
        "trigger",
        "phases",
        "related_skills",
        "stop_conditions",
        "excluded_activities",
    ];
    let mut bad_wf: Vec<Value> = Vec::new();
    for wf in &wfs {
        let miss: Vec<&str> = required
            .iter()
            .copied()
            .filter(|k| !truthy(wf.get(*k)))
            .collect();
        if !miss.is_empty() {
            bad_wf
                .push(json!({"id": wf.get("id").cloned().unwrap_or(Value::Null), "missing": miss}));
        }
    }
    let core = ["WF-00", "WF-01", "WF-02", "WF-03"];
    let have: HashSet<String> = wfs
        .iter()
        .map(|w| py_scalar(w.get("id").unwrap_or(&Value::Null)))
        .collect();
    let core_present: Vec<&str> = core.iter().copied().filter(|c| have.contains(*c)).collect();
    record(
        &mut results,
        "T12 工作流注册表（结构完整 + 四个核心工作流）",
        wfs.len() >= 10 && bad_wf.is_empty() && core_present.len() == 4,
        json!({"workflows": wfs.len(), "structural_problems": bad_wf, "core_present": core_present}),
        "≥10 条、无缺字段、含 WF-00/01/02/03",
    );

    // T13 全链路（离线）
    let mut t13 = blank_task("全链路回归", "example.test", "recon", &[], &[]);
    save_task(&mut t13);
    profile_scan(
        &mut t13,
        "https://example.test/?_s=1",
        "",
        r#"document.write(hex2bin("3c"))"#,
    );
    let g13 = gate(
        &mut t13,
        &[],
        &GateOpts {
            limit: 5,
            record_events: true,
        },
    );
    let r13 = route(&mut t13);
    let h13 = handoff_create(
        &mut t13,
        &HandoffInput {
            role: "recon".into(),
            status: "completed".into(),
            summary: "全链路".into(),
            findings: vec!["画像+门禁+路由完成".into()],
            evidence: vec!["gate#1".into()],
            next_rec: "进 vuln-scan".into(),
            limitations: vec![],
            assumptions: vec![],
            unresolved: vec![],
        },
    );
    let a13 = aar(&mut t13);
    let gate_hits = g13
        .get("gate")
        .and_then(|x| x.get("hits"))
        .and_then(|x| x.as_i64())
        .unwrap_or(0);
    let chain_ok = gate_hits > 0
        && truthy(r13.get("selected"))
        && truthy(h13.get("ok"))
        && a13.get("task_id").and_then(|x| x.as_str()) == Some(tid13_of(&t13).as_str());
    record(
        &mut results,
        "T13 全链路（画像→门禁→路由→交接→复盘）",
        chain_ok,
        json!({
            "gate_hits": gate_hits,
            "workflows": as_list(r13.get("selected")).iter()
                .map(|x| x.get("id").cloned().unwrap_or(Value::Null)).collect::<Vec<_>>(),
            "handoff": truthy(h13.get("ok")),
            "aar": a13.get("task_id").cloned().unwrap_or(Value::Null),
        }),
        "五段全部产出",
    );

    // T14 技能推荐
    let rec = recommend_skills(&t13, 8);
    let top: Vec<String> = as_list(rec.get("items"))
        .iter()
        .map(|x| py_scalar(x.get("skill_id").unwrap_or(&Value::Null)))
        .collect();
    let wf_linked = as_list(rec.get("items"))
        .iter()
        .filter(|x| {
            as_list(x.get("why"))
                .iter()
                .any(|w| w.as_str() == Some("workflow"))
        })
        .count();
    record(
        &mut results,
        "T14 技能推荐（按任务打分）",
        top.len() >= 3 && wf_linked >= 1,
        json!({"top": top.iter().take(6).collect::<Vec<_>>(), "workflow_linked": wf_linked}),
        "≥3 条且至少 1 条来自工作流关联",
    );

    if !case.is_empty() {
        results.retain(|r| s_or(r, &["name"], "").contains(case));
    }
    let passed = results.iter().filter(|r| truthy(r.get("ok"))).count();
    let report = json!({
        "at": now_iso(),
        "total": results.len(),
        "passed": passed,
        "failed": results.len() - passed,
        "results": results,
    });
    let _ = jdump(&reports_dir().join("test-report.json"), &report);
    report
}

fn tid13_of(t: &Value) -> String {
    s_or(t, &["task", "id"], "")
}

// ── 角色稿同步 ──────────────────────────────────────────────────────────────

pub const ROLE_MARK_BEGIN: &str = "<!-- rtis:begin（由 rtis.py sync-roles 维护，手改会被覆盖）-->";
pub const ROLE_MARK_END: &str = "<!-- rtis:end -->";

/// 从 store-core.js 的模板字面量里取出 RTIS 段落（单一来源，避免两份文本漂移）。
///
/// 结束边界必须用「反引号+逗号+换行」（JS 模板字面量的收尾），不能用「换行+反引号」——
/// 模板内部每行都以 `\`` 转义反引号开头，会一路吃到下一个模板，
/// 实测那样会把 plan.md 写成 316KB（已发生过一次，靠 .bak-rtis 回滚）。
pub fn extract_role_block(heading: &str) -> String {
    let Ok(txt) = std::fs::read_to_string(store_core()) else {
        return String::new();
    };
    let Some(i) = txt.find(heading) else {
        return String::new();
    };
    let ends: Vec<usize> = ["`,\n", "`;\n", "`\n\n", "`\nconst"]
        .iter()
        .filter_map(|pat| txt[i..].find(pat).map(|k| i + k))
        .collect();
    let Some(end) = ends.iter().min().copied() else {
        return String::new();
    };
    let block = txt[i..end].trim_end();
    if block.chars().count() > 3000 {
        // 提取跑偏的硬保护：宁可不同步，也不能写坏角色稿。
        return String::new();
    }
    block.replace("\\`", "`")
}

pub fn sync_roles(apply: bool) -> Value {
    let exec_block = extract_role_block("## RTIS 强制流程（编排层，不是建议）");
    let lead_block = extract_role_block("## RTIS 编排（你的第一职责，先建任务再派活）");
    if exec_block.is_empty() && lead_block.is_empty() {
        return json!({"ok": false, "error": format!("未能从 {} 提取 RTIS 段", store_core().display())});
    }
    let mut changed: Vec<String> = Vec::new();
    let mut unchanged: Vec<String> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();

    let mut dirs: Vec<PathBuf> = std::fs::read_dir(engagements_dir())
        .map(|d| {
            d.filter_map(|e| e.ok())
                .map(|e| e.path().join("agents"))
                .filter(|p| p.is_dir())
                .collect()
        })
        .unwrap_or_default();
    dirs.sort();

    for agents in dirs {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&agents)
            .map(|d| {
                d.filter_map(|e| e.ok())
                    .map(|e| e.path())
                    .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("md"))
                    .collect()
            })
            .unwrap_or_default();
        files.sort();
        for f in files {
            let role = f
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let block = if role == "plan" {
                &lead_block
            } else {
                &exec_block
            };
            if block.is_empty() {
                skipped.push(f.to_string_lossy().to_string());
                continue;
            }
            let Ok(txt) = std::fs::read_to_string(&f) else {
                skipped.push(f.to_string_lossy().to_string());
                continue;
            };
            let payload = format!("{ROLE_MARK_BEGIN}\n{block}\n{ROLE_MARK_END}\n");
            let new = if txt.contains(ROLE_MARK_BEGIN) && txt.contains(ROLE_MARK_END) {
                let head = txt.split(ROLE_MARK_BEGIN).next().unwrap_or("");
                let rest = &txt[txt.find(ROLE_MARK_BEGIN).unwrap() + ROLE_MARK_BEGIN.len()..];
                let tail = rest
                    .find(ROLE_MARK_END)
                    .map(|k| &rest[k + ROLE_MARK_END.len()..])
                    .unwrap_or("");
                format!("{head}{payload}{}", tail.trim_start_matches('\n'))
            } else {
                format!("{}\n\n{payload}", txt.trim_end_matches('\n'))
            };
            if new == txt {
                unchanged.push(f.to_string_lossy().to_string());
                continue;
            }
            if apply {
                let mut bak = f.clone().into_os_string();
                bak.push(".bak-rtis");
                let bak = PathBuf::from(bak);
                if !bak.exists() {
                    let _ = std::fs::write(&bak, &txt);
                }
                let _ = std::fs::write(&f, &new);
            }
            changed.push(f.to_string_lossy().to_string());
        }
    }
    json!({
        "ok": true,
        "applied": apply,
        "changed": changed.len(),
        "unchanged": unchanged.len(),
        "skipped": skipped.len(),
        "files": changed.iter().take(5).collect::<Vec<_>>(),
        "block_chars": exec_block.chars().count(),
    })
}

// ── 还剩什么没做 ────────────────────────────────────────────────────────────

pub fn outstanding(task: &Value) -> Value {
    let tid = s_or(task, &["task", "id"], "");
    let hs = lst(getv(task, &["execution", "handoffs"]));
    let mut last_by_role = Map::new();
    for h in &hs {
        let data = yload(&PathBuf::from(opt_str(h, "path")));
        let role = opt_str(h, "role").to_string();
        last_by_role.insert(
            role,
            json!({
                "seq": h.get("seq").cloned().unwrap_or(Value::Null),
                "status": data.get("status").cloned().unwrap_or(Value::Null),
                "at": data.get("at").cloned().unwrap_or(Value::Null),
                "findings": arr_len(&data, &["findings"]),
                "next": opt_str(&data, "next_recommendation"),
            }),
        );
    }
    let mut planned: Vec<Value> = Vec::new();
    for wf in lst(getv(task, &["planning", "selected_workflows"])) {
        for ph in as_list(wf.get("phases")) {
            planned.push(json!({
                "workflow": wf.get("id").cloned().unwrap_or(Value::Null),
                "phase": ph.get("phase").cloned().unwrap_or(Value::Null),
                "role": ph.get("role").cloned().unwrap_or(Value::Null),
            }));
        }
    }
    let done_phases: HashSet<String> = lst(getv(task, &["execution", "completed_phases"]))
        .iter()
        .map(|p| py_scalar(p.get("phase").unwrap_or(&Value::Null)))
        .collect();
    let remaining: Vec<Value> = planned
        .iter()
        .filter(|p| !done_phases.contains(&py_scalar(p.get("phase").unwrap_or(&Value::Null))))
        .cloned()
        .collect();
    let gates = lst(getv(task, &["knowledge", "gates"]));
    let chk = handoff_check(task);
    json!({
        "task_id": tid,
        "status": s_or(task, &["task", "status"], ""),
        "knowledge_gate": {
            "done": getv(task, &["knowledge", "search_status"]).as_str() == Some("done"),
            "sufficiency": getv(task, &["knowledge", "sufficiency"]).clone(),
            "gates": gates.len(),
            "selected": arr_len(task, &["knowledge", "selected_entries"]),
            "rejected": arr_len(task, &["knowledge", "rejected_entries"]),
        },
        "profile_dimensions_set": obj_len(task, &["environment", "site_profile"]),
        "workflows": lst(getv(task, &["planning", "selected_workflows"]))
            .iter().map(|w| w.get("id").cloned().unwrap_or(Value::Null)).collect::<Vec<_>>(),
        "roles_done": last_by_role,
        "phases_remaining": remaining.iter().take(20).cloned().collect::<Vec<_>>(),
        "handoff_problems": chk.get("problems").cloned().unwrap_or_else(|| json!([])),
        "duplicated_actions": chk.get("duplicated_actions").cloned().unwrap_or_else(|| json!({})),
        "next_suggestion": next_suggestion(task, &remaining),
    })
}

pub fn next_suggestion(task: &Value, remaining: &[Value]) -> String {
    if getv(task, &["knowledge", "search_status"]).as_str() != Some("done") {
        return "先跑 gate（知识门禁未执行）".into();
    }
    if !tst(getv(task, &["planning", "selected_workflows"])) {
        return "跑 route（还没有工作流计划）".into();
    }
    if let Some(first) = remaining.first() {
        return format!(
            "下一步：{} 执行 {}/{}",
            py_scalar(first.get("role").unwrap_or(&Value::Null)),
            py_scalar(first.get("workflow").unwrap_or(&Value::Null)),
            py_scalar(first.get("phase").unwrap_or(&Value::Null))
        );
    }
    "阶段已走完，跑 aar 收尾".into()
}

// ── CLI ─────────────────────────────────────────────────────────────────────

/// 手写参数解析（vendor 里没有 clap，且这里只需要 argparse 的一个很小子集）。
///
/// 语义对齐 argparse 的关键点：`--k v` 与 `--k=v` 都收；`--extra` / `--findings` /
/// `--evidence` 是 nargs（吃后续所有非 `--` 开头的 token）；`--no-events` / `--dry-run`
/// 是 store_true（不吃值）；其余 `--k` 只取第一个值。位置参数就是没被吃掉的 token。
pub struct Args {
    pub pos: Vec<String>,
    pub flags: BTreeMap<String, Vec<String>>,
}

const BOOL_FLAGS: [&str; 2] = ["no-events", "dry-run"];

impl Args {
    pub fn parse(argv: &[String]) -> Result<Args, String> {
        let mut pos: Vec<String> = Vec::new();
        let mut flags: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut i = 0;
        while i < argv.len() {
            let tok = &argv[i];
            if let Some(rest) = tok.strip_prefix("--") {
                let (name, inline) = match rest.split_once('=') {
                    Some((n, v)) => (n.to_string(), Some(v.to_string())),
                    None => (rest.to_string(), None),
                };
                if let Some(v) = inline {
                    flags.insert(name, vec![v]);
                    i += 1;
                    continue;
                }
                if BOOL_FLAGS.contains(&name.as_str()) {
                    flags.insert(name, Vec::new());
                    i += 1;
                    continue;
                }
                let mut vals: Vec<String> = Vec::new();
                let mut j = i + 1;
                while j < argv.len() && !argv[j].starts_with("--") {
                    vals.push(argv[j].clone());
                    j += 1;
                }
                flags.insert(name, vals);
                i = j;
                continue;
            }
            pos.push(tok.clone());
            i += 1;
        }
        Ok(Args { pos, flags })
    }

    pub fn one(&self, name: &str) -> Option<String> {
        self.flags.get(name).and_then(|v| v.first().cloned())
    }

    pub fn one_or(&self, name: &str, default: &str) -> String {
        self.one(name).unwrap_or_else(|| default.to_string())
    }

    pub fn many(&self, name: &str) -> Vec<String> {
        self.flags.get(name).cloned().unwrap_or_default()
    }

    pub fn has(&self, name: &str) -> bool {
        self.flags.contains_key(name)
    }

    pub fn req(&self, idx: usize, what: &str) -> Result<String, String> {
        self.pos
            .get(idx)
            .cloned()
            .ok_or_else(|| format!("缺少参数 {what}"))
    }
}

fn parse_limit(s: Option<String>, default: usize) -> Result<usize, String> {
    match s {
        None => Ok(default),
        Some(v) => v
            .trim()
            .parse::<usize>()
            .map_err(|_| format!("argument --limit: invalid int value: '{v}'")),
    }
}

fn parse_ids(s: Option<String>) -> Vec<i64> {
    s.unwrap_or_default()
        .split(',')
        .filter(|x| !x.trim().is_empty())
        .filter_map(|x| x.trim().parse::<i64>().ok())
        .collect()
}

fn split_csv(s: &str) -> Vec<String> {
    s.split(',')
        .map(|x| x.to_string())
        .filter(|x| !x.is_empty())
        .collect()
}

fn emit(v: &Value) {
    out(v);
}

/// 返回进程退出码。参数错误返回 Err，由 [`main`] 打到 stderr 并以 2 退出（对齐 argparse）。
/// argparse 的 `invalid choice` 文案：`(choose from 'a', 'b')`。
/// 逐字对齐不是为了好看 —— 运维与 CI 里有按这段文本判「参数写错」的脚本。
fn quoted_choices(items: &[&str]) -> String {
    items
        .iter()
        .map(|s| format!("'{s}'"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn invalid_choice(arg: &str, value: &str, choices: &[&str]) -> String {
    format!(
        "argument {arg}: invalid choice: '{value}' (choose from {})",
        quoted_choices(choices)
    )
}

pub fn dispatch(argv: &[String]) -> Result<i32, String> {
    let _ = ensure_dirs();
    let a = Args::parse(argv)?;
    let cmd = a
        .pos
        .first()
        .cloned()
        .ok_or_else(|| "the following arguments are required: cmd".to_string())?;
    match cmd.as_str() {
        "task" => cmd_task(&a),
        "profile" => cmd_profile(&a),
        "gate" => cmd_gate(&a),
        "knowledge" => cmd_knowledge(&a),
        "route" => cmd_route(&a),
        "handoff" => cmd_handoff(&a),
        "skills" => cmd_skills(&a),
        "tools" => cmd_tools(&a),
        "aar" => cmd_aar(&a),
        "outstanding" => cmd_outstanding(&a),
        "sync-roles" => cmd_sync_roles(&a),
        "test" => cmd_test(&a),
        "status" => cmd_status(&a),
        other => Err(invalid_choice(
            "cmd",
            other,
            &[
                "task",
                "profile",
                "gate",
                "knowledge",
                "route",
                "handoff",
                "skills",
                "tools",
                "aar",
                "outstanding",
                "sync-roles",
                "test",
                "status",
            ],
        )),
    }
}

fn cmd_task(a: &Args) -> Result<i32, String> {
    let sub = a
        .pos
        .get(1)
        .cloned()
        .ok_or_else(|| "task: 缺少子命令".to_string())?;
    match sub.as_str() {
        "new" => {
            let objective = a
                .one("objective")
                .ok_or_else(|| "the following arguments are required: --objective".to_string())?;
            let target = a.one_or("target", "");
            let task_type = a.one_or("type", "recon");
            if !matches!(
                task_type.as_str(),
                "recon" | "vuln" | "exploit" | "internal" | "full"
            ) {
                return Err(format!(
                    "argument --type: invalid choice: '{task_type}' (choose from 'recon', 'vuln', 'exploit', 'internal', 'full')"
                ));
            }
            let authorized = split_csv(&a.one_or("authorized", ""));
            let excluded = split_csv(&a.one_or("excluded", ""));
            let mut t = blank_task(&objective, &target, &task_type, &authorized, &excluded);
            save_task(&mut t);
            let tid = s_or(&t, &["task", "id"], "");
            log_event(&tid, "task_new", Some(&json!({"objective": objective})));
            emit(&json!({
                "ok": true, "task_id": tid, "status": "CREATED",
                "task": t,
                "next": "rtis-task task transition <id> AUTHORIZATION_REVIEW → profile scan → gate",
            }));
        }
        "list" => {
            let limit = parse_limit(a.one("limit"), 50)?;
            if !(1..=1000).contains(&limit) {
                die("limit must be between 1 and 1000", 2);
            }
            let mut files: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
            if let Ok(rd) = std::fs::read_dir(tasks_dir()) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.extension().and_then(|x| x.to_str()) != Some("json") {
                        continue;
                    }
                    let mt = e
                        .metadata()
                        .and_then(|m| m.modified())
                        .unwrap_or(std::time::UNIX_EPOCH);
                    files.push((p, mt));
                }
            }
            files.sort_by_key(|x| std::cmp::Reverse(x.1));
            let mut rows: Vec<Value> = Vec::new();
            for (p, _) in &files {
                let t = jload(p, json!({}));
                let task = t.get("task").cloned().unwrap_or_else(|| json!({}));
                rows.push(json!({
                    "task_id": task.get("id").cloned().unwrap_or(Value::Null),
                    "title": task.get("title").cloned().unwrap_or(Value::Null),
                    "status": task.get("status").cloned().unwrap_or(Value::Null),
                    "target": task.get("target").cloned().unwrap_or(Value::Null),
                    "task_type": task.get("task_type").cloned().unwrap_or(Value::Null),
                    "objective": opt_str(&task, "objective"),
                    "status_history": task.get("status_history").cloned().unwrap_or_else(|| json!([])),
                    "created_at": task.get("created_at").cloned().unwrap_or(Value::Null),
                    "updated_at": task.get("updated_at").cloned().unwrap_or(Value::Null),
                    "sufficiency": t.get("knowledge").and_then(|k| k.get("sufficiency")).cloned().unwrap_or(Value::Null),
                    "workflows": as_list(t.get("planning").and_then(|x| x.get("selected_workflows")))
                        .iter().map(|w| w.get("id").cloned().unwrap_or(Value::Null)).collect::<Vec<_>>(),
                }));
            }
            let total = rows.len();
            rows.truncate(limit);
            emit(&json!({"ok": true, "count": total, "returned": total.min(limit), "tasks": rows}));
        }
        "show" => {
            let tid = a.req(2, "task_id")?;
            let t = load_task(&tid);
            emit(&json!({"ok": true, "task": t}));
        }
        "transition" => {
            let tid = a.req(2, "task_id")?;
            let target = a.req(3, "state")?.to_uppercase();
            let reason = a.one_or("reason", "");
            let mut t = load_task(&tid);
            let cur = s_or(&t, &["task", "status"], "");
            if !all_states().contains(&target.as_str()) {
                die(
                    &format!("未知状态 {target}；合法状态: {}", all_states().join(", ")),
                    2,
                );
            }
            let mut skipped: Vec<String> = Vec::new();
            if SIDE_STATES.contains(&target.as_str()) {
                // 旁路状态直接放行
            } else if forward(&cur) == Some(target.as_str()) {
                // 相邻前进
            } else {
                if reason.is_empty() {
                    die(
                        &format!("从 {cur} 到 {target} 不是相邻前进，必须用 --reason 说明理由"),
                        2,
                    );
                }
                let (Some(i), Some(j)) = (
                    STATES.iter().position(|s| *s == cur),
                    STATES.iter().position(|s| *s == target),
                ) else {
                    die(
                        &format!("状态 {cur} 不在主链上，先回到主链再前进（用 --reason）"),
                        2,
                    );
                };
                if j < i {
                    die(
                        &format!("不允许回退 {cur} → {target}（需要重开任务或记录为 BLOCKED）"),
                        2,
                    );
                }
                skipped = STATES[i + 1..j].iter().map(|s| s.to_string()).collect();
            }
            t["task"]["status"] = json!(target);
            if let Some(Value::Array(h)) =
                t.get_mut("task").and_then(|x| x.get_mut("status_history"))
            {
                h.push(
                    json!({"at": now_iso(), "state": target, "reason": reason, "skipped": skipped}),
                );
            }
            if !skipped.is_empty() {
                if let Some(Value::Array(sp)) =
                    t.get_mut("task").and_then(|x| x.get_mut("skipped_phases"))
                {
                    for s in &skipped {
                        sp.push(json!({"state": s, "reason": reason, "at": now_iso()}));
                    }
                }
            }
            save_task(&mut t);
            log_event(
                &tid,
                "transition",
                Some(&json!({"from": cur, "to": target, "skipped": skipped})),
            );
            emit(&json!({"ok": true, "from": cur, "to": target, "skipped": skipped}));
        }
        other => {
            return Err(invalid_choice(
                "task_cmd",
                other,
                &["new", "list", "show", "transition"],
            ))
        }
    }
    Ok(0)
}

fn cmd_profile(a: &Args) -> Result<i32, String> {
    let sub = a
        .pos
        .get(1)
        .cloned()
        .ok_or_else(|| "profile: 缺少子命令".to_string())?;
    let tid = a.req(2, "task_id")?;
    let mut t = load_task(&tid);
    match sub.as_str() {
        "set" => {
            let assignments: Vec<String> = a.pos.iter().skip(3).cloned().collect();
            if assignments.is_empty() {
                return Err("the following arguments are required: assignments".into());
            }
            let confidence = a
                .one("confidence")
                .map(|v| {
                    v.parse::<f64>()
                        .map_err(|_| format!("argument --confidence: invalid float value: '{v}'"))
                })
                .transpose()?
                .unwrap_or(1.0);
            let status = a.one_or("status", "confirmed");
            if !matches!(status.as_str(), "confirmed" | "candidate") {
                return Err(format!("argument --status: invalid choice: '{status}'"));
            }
            let evidence = a.one_or("evidence", "");
            let r = profile_set(&mut t, &assignments, confidence, &status, &evidence);
            save_task(&mut t);
            log_event(
                &tid,
                "profile_set",
                Some(&json!({"changed": r.get("changed")})),
            );
            emit(
                &json!({"ok": true, "changed": r.get("changed").cloned().unwrap_or_else(|| json!([])),
                         "profile": profile_explain(&t)}),
            );
        }
        "scan" => {
            let mut headers = a
                .one("headers")
                .map(|p| read_trim(&PathBuf::from(p), usize::MAX))
                .unwrap_or_default();
            let mut body = a
                .one("body")
                .map(|p| read_trim(&PathBuf::from(p), usize::MAX))
                .unwrap_or_default();
            if headers.is_empty() {
                headers = a.one_or("headers-text", "");
            }
            if body.is_empty() {
                body = a.one_or("body-text", "");
            }
            let url = a.one_or("url", "");
            let r = profile_scan(&mut t, &url, &headers, &body);
            save_task(&mut t);
            let sig_ids: Vec<Value> = as_list(r.get("signals_hit"))
                .iter()
                .map(|h| h.get("id").cloned().unwrap_or(Value::Null))
                .collect();
            log_event(&tid, "profile_scan", Some(&json!({"signals": sig_ids})));
            let mut v = Map::new();
            v.insert("ok".into(), json!(true));
            if let Value::Object(m) = &r {
                for (k, val) in m {
                    v.insert(k.clone(), val.clone());
                }
            }
            v.insert("profile".into(), profile_explain(&t));
            emit(&Value::Object(v));
        }
        "show" => {
            let mut v = Map::new();
            v.insert("ok".into(), json!(true));
            if let Value::Object(m) = profile_explain(&t) {
                for (k, val) in m {
                    v.insert(k, val);
                }
            }
            emit(&Value::Object(v));
        }
        other => {
            return Err(invalid_choice(
                "profile_cmd",
                other,
                &["set", "scan", "show"],
            ))
        }
    }
    Ok(0)
}

fn cmd_gate(a: &Args) -> Result<i32, String> {
    let tid = a.req(1, "task_id")?;
    let limit = parse_limit(a.one("limit"), 12)?;
    let extra = a.many("extra");
    let mut t = load_task(&tid);
    let r = gate(
        &mut t,
        &extra,
        &GateOpts {
            limit,
            record_events: !a.has("no-events"),
        },
    );
    save_task(&mut t);
    let top: Vec<Value> = as_list(r.get("dossier"))
        .iter()
        .map(|it| {
            json!({
                "id": it.get("id").cloned().unwrap_or(Value::Null),
                "title": it.get("title").cloned().unwrap_or(Value::Null),
                "score": it.get("score").cloned().unwrap_or(Value::Null),
                "verified": it.get("verified").cloned().unwrap_or(Value::Null),
                "category": it.get("category").cloned().unwrap_or(Value::Null),
            })
        })
        .collect();
    emit(&json!({
        "ok": true,
        "gate": r.get("gate").cloned().unwrap_or(Value::Null),
        "top": top,
        "next": "rtis-task knowledge select/reject → route",
    }));
    Ok(0)
}

fn cmd_knowledge(a: &Args) -> Result<i32, String> {
    let sub = a
        .pos
        .get(1)
        .cloned()
        .ok_or_else(|| "knowledge: 缺少子命令".to_string())?;
    let tid = a.req(2, "task_id")?;
    let ids = parse_ids(a.one("ids"));
    if a.one("ids").is_none() {
        return Err("the following arguments are required: --ids".into());
    }
    let reason = a.one_or("reason", "");
    let mut t = load_task(&tid);
    let r = match sub.as_str() {
        "select" => knowledge_select(&mut t, &ids, &reason),
        "reject" => knowledge_reject(&mut t, &ids, &reason),
        "apply" => knowledge_apply(&mut t, &ids, &reason),
        other => {
            return Err(invalid_choice(
                "knowledge_cmd",
                other,
                &["select", "reject", "apply"],
            ))
        }
    };
    let mut v = Map::new();
    v.insert("ok".into(), json!(true));
    if let Value::Object(m) = r {
        for (k, val) in m {
            v.insert(k, val);
        }
    }
    save_task(&mut t);
    emit(&Value::Object(v));
    Ok(0)
}

fn cmd_route(a: &Args) -> Result<i32, String> {
    let tid = a.req(1, "task_id")?;
    let mut t = load_task(&tid);
    let r = route(&mut t);
    save_task(&mut t);
    emit(&r);
    Ok(0)
}

fn cmd_handoff(a: &Args) -> Result<i32, String> {
    let sub = a
        .pos
        .get(1)
        .cloned()
        .ok_or_else(|| "handoff: 缺少子命令".to_string())?;
    let tid = a.req(2, "task_id")?;
    let mut t = load_task(&tid);
    let r = match sub.as_str() {
        "new" => {
            let role = a
                .one("role")
                .ok_or_else(|| "the following arguments are required: --role".to_string())?;
            if !matches!(
                role.as_str(),
                "recon" | "assess" | "vuln-scan" | "exploit" | "internal" | "plan"
            ) {
                return Err(format!("argument --role: invalid choice: '{role}'"));
            }
            let status = a
                .one("status")
                .ok_or_else(|| "the following arguments are required: --status".to_string())?;
            if !matches!(
                status.as_str(),
                "completed" | "partial" | "blocked" | "failed"
            ) {
                return Err(format!("argument --status: invalid choice: '{status}'"));
            }
            handoff_create(
                &mut t,
                &HandoffInput {
                    role,
                    status,
                    summary: a.one_or("summary", ""),
                    findings: a.many("findings"),
                    evidence: a.many("evidence"),
                    next_rec: a.one_or("next", ""),
                    limitations: Vec::new(),
                    assumptions: Vec::new(),
                    unresolved: Vec::new(),
                },
            )
        }
        "check" => handoff_check(&t),
        other => return Err(invalid_choice("handoff_cmd", other, &["new", "check"])),
    };
    save_task(&mut t);
    let mut v = Map::new();
    v.insert("ok".into(), json!(true));
    if let Value::Object(m) = r {
        for (k, val) in m {
            v.insert(k, val);
        }
    }
    emit(&Value::Object(v));
    Ok(0)
}

fn cmd_skills(a: &Args) -> Result<i32, String> {
    let sub = a
        .pos
        .get(1)
        .cloned()
        .ok_or_else(|| "skills: 缺少子命令".to_string())?;
    match sub.as_str() {
        "index" => {
            let idx = build_skill_index();
            emit(&json!({
                "ok": true,
                "count": idx.get("count").cloned().unwrap_or(Value::Null),
                "generated_at": idx.get("generated_at").cloned().unwrap_or(Value::Null),
            }));
        }
        "recommend" => {
            let tid = a.req(2, "task_id")?;
            let limit = parse_limit(a.one("limit"), 12)?;
            let t = load_task(&tid);
            emit(&recommend_skills(&t, limit));
        }
        other => return Err(invalid_choice("skills_cmd", other, &["index", "recommend"])),
    }
    Ok(0)
}

fn cmd_tools(a: &Args) -> Result<i32, String> {
    let sub = a
        .pos
        .get(1)
        .cloned()
        .ok_or_else(|| "tools: 缺少子命令".to_string())?;
    let reg = match sub.as_str() {
        "check" => build_tool_registry(),
        "list" => {
            let cached = jload(&reg_dir().join("tools.json"), Value::Null);
            if truthy(Some(&cached)) {
                cached
            } else {
                build_tool_registry()
            }
        }
        other => return Err(invalid_choice("tools_cmd", other, &["check", "list"])),
    };
    let mut v = Map::new();
    v.insert("ok".into(), json!(true));
    if let Value::Object(m) = reg {
        for (k, val) in m {
            v.insert(k, val);
        }
    }
    emit(&Value::Object(v));
    Ok(0)
}

fn cmd_aar(a: &Args) -> Result<i32, String> {
    let tid = a.req(1, "task_id")?;
    let mut t = load_task(&tid);
    let r = aar(&mut t);
    save_task(&mut t);
    let mut v = Map::new();
    v.insert("ok".into(), json!(true));
    if let Value::Object(m) = r {
        for (k, val) in m {
            v.insert(k, val);
        }
    }
    emit(&Value::Object(v));
    Ok(0)
}

fn cmd_outstanding(a: &Args) -> Result<i32, String> {
    let tid = a.req(1, "task_id")?;
    let t = load_task(&tid);
    let r = outstanding(&t);
    let mut v = Map::new();
    v.insert("ok".into(), json!(true));
    if let Value::Object(m) = r {
        for (k, val) in m {
            v.insert(k, val);
        }
    }
    emit(&Value::Object(v));
    Ok(0)
}

fn cmd_sync_roles(a: &Args) -> Result<i32, String> {
    emit(&sync_roles(!a.has("dry-run")));
    Ok(0)
}

fn cmd_test(a: &Args) -> Result<i32, String> {
    let case = a.one_or("case", "");
    let r = run_tests(&case);
    let failed = r.get("failed").and_then(|x| x.as_i64()).unwrap_or(1);
    let mut v = Map::new();
    v.insert("ok".into(), json!(failed == 0));
    if let Value::Object(m) = r {
        for (k, val) in m {
            v.insert(k, val);
        }
    }
    emit(&Value::Object(v));
    Ok(0)
}

fn cmd_status(_a: &Args) -> Result<i32, String> {
    let tasks = std::fs::read_dir(tasks_dir())
        .map(|d| {
            d.flatten()
                .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("json"))
                .count()
        })
        .unwrap_or(0);
    let kbstat = kb("stats", Map::new());
    let k = if truthy(kbstat.get("ok")) {
        kbstat.get("result").cloned().unwrap_or_else(|| json!({}))
    } else {
        json!({"error": kbstat.get("error").cloned().unwrap_or(Value::Null)})
    };
    let knowledge = if truthy(kbstat.get("ok")) {
        json!({
            "available": k.get("available").cloned().unwrap_or(Value::Null),
            "by_type": k.get("by_type").cloned().unwrap_or(Value::Null),
            "by_level": k.get("by_level").cloned().unwrap_or(Value::Null),
            "by_lifecycle": k.get("by_lifecycle").cloned().unwrap_or(Value::Null),
            "negatives": k.get("negatives").cloned().unwrap_or(Value::Null),
            "relations": k.get("relations").cloned().unwrap_or(Value::Null),
            "events": k.get("events").cloned().unwrap_or(Value::Null),
            "orphans": k.get("orphans").cloned().unwrap_or(Value::Null),
        })
    } else {
        k
    };
    emit(&json!({
        "ok": true,
        "rtis_root": rtis_root().to_string_lossy(),
        "tasks": tasks,
        "knowledge": knowledge,
        "registry": {
            "workflows": arr_len(&registry(), &["workflows"]),
            "signals": arr_len(&catalog(), &["signals"]),
            "skills_index": jload(&reg_dir().join("skills-index.json"), json!({}))
                .get("count").cloned().unwrap_or(Value::Null),
            "tools": arr_len(&jload(&reg_dir().join("tools.json"), json!({})), &["items"]),
        },
    }));
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Args {
        Args::parse(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap()
    }

    #[test]
    fn forward_walks_the_linear_chain_and_stops_at_the_end() {
        assert_eq!(forward("CREATED"), Some("AUTHORIZATION_REVIEW"));
        assert_eq!(forward("REPORTING"), Some("POSTMORTEM"));
        assert_eq!(forward("POSTMORTEM"), Some("COMPLETED"));
        assert_eq!(forward("COMPLETED"), None);
        // 旁路状态不在主链上，前进表必须给 None（否则 transition 会放行一串非法跳转）
        assert_eq!(forward("BLOCKED"), None);
        assert_eq!(all_states().len(), STATES.len() + SIDE_STATES.len());
    }

    #[test]
    fn query_expansion_covers_the_documented_archetypes() {
        // 表里的条目本身是「短语」（空格分隔的多词），不是单词
        assert!(query_expansion("white-label-landing")
            .iter()
            .any(|q| q.contains("白牌")));
        assert!(query_expansion("no-such-archetype").is_empty());
    }

    #[test]
    fn compact_query_keeps_ascii_whole_and_windows_cjk_by_four() {
        // 只对 >6 字的中文段做 4 字分块（步长 4，不是逐字滑窗）：
        // 7 字 → range(0, 4, 4) = [0] → 只出 "白牌站群"。这是原实现的真实行为，
        // 不要「顺手改成滑窗」—— 那会让门禁拿到更多碎片查询、分数口径漂移。
        let got = compact_query("白牌站群落地页", 8);
        assert_eq!(got, "白牌站群");
        // 8 字以上才出两块
        let got = compact_query("白牌站群落地页跳转", 8);
        assert_eq!(got, "白牌站群 落地页跳");
        // 再短的中文段不切（≤4 字整段保留），否则短语会被切碎
        let got = compact_query("越权", 8);
        assert_eq!(got, "越权");
        // ASCII 标识符整体保留，不切片（切片会切断 hex2bin / CVE 号）
        let got = compact_query("hex2bin", 8);
        assert_eq!(got, "hex2bin");
    }

    #[test]
    fn probe_tokens_takes_ascii_from_three_chars_and_cjk_as_words_or_bigrams() {
        let t = probe_tokens("ssrf 白牌站群");
        assert!(t.contains(&"ssrf".to_string()), "{t:?}");
        // 四字以内整段成词
        assert!(t.contains(&"白牌站群".to_string()), "{t:?}");
        // 超过四字转 2-gram + 4 字滑窗，保证仍能命中
        let t = probe_tokens("白牌站群落地页");
        assert!(t.contains(&"白牌".to_string()), "{t:?}");
        assert!(t.contains(&"落地".to_string()), "{t:?}");
    }

    #[test]
    fn quoted_choices_matches_argparse_rendering() {
        assert_eq!(quoted_choices(&["new", "list"]), "'new', 'list'");
        assert_eq!(
            invalid_choice("task_cmd", "nope", &["new", "list"]),
            "argument task_cmd: invalid choice: 'nope' (choose from 'new', 'list')"
        );
    }

    #[test]
    fn obj_len_counts_object_keys_not_just_arrays() {
        let t = json!({"environment": {"site_profile": {"a": 1, "b": 2}}});
        assert_eq!(obj_len(&t, &["environment", "site_profile"]), 2);
        // 缺路径必须是 0，不能 panic
        assert_eq!(obj_len(&t, &["environment", "missing"]), 0);
    }

    #[test]
    fn handoff_write_order_covers_every_required_field_and_leads_with_sequence() {
        assert_eq!(HANDOFF_WRITE_ORDER[0], "handoff_seq");
        assert_eq!(HANDOFF_WRITE_ORDER[1], "at");
        for f in HANDOFF_FIELDS {
            assert!(
                HANDOFF_WRITE_ORDER.contains(&f),
                "写入顺序漏了必填字段 {f}（症状是 YAML 少一列，校验却通过）"
            );
        }
    }

    #[test]
    fn args_accept_space_form_inline_form_nargs_and_bool_flags() {
        let a = args(&[
            "gate",
            "t1",
            "--limit",
            "5",
            "--extra",
            "a",
            "b",
            "--no-events",
        ]);
        assert_eq!(a.pos, vec!["gate".to_string(), "t1".to_string()]);
        assert_eq!(a.one("limit").unwrap(), "5");
        assert_eq!(a.many("extra"), vec!["a".to_string(), "b".to_string()]);
        assert!(a.has("no-events") && a.flags["no-events"].is_empty());

        let a = args(&["poc", "search", "--q=上传 绕过", "--limit=3"]);
        assert_eq!(a.one("q").unwrap(), "上传 绕过");
        assert_eq!(a.one("limit").unwrap(), "3");
        // nargs 型之后紧跟的 flag 不能被吞进去
        let a = args(&["handoff", "new", "t", "--findings", "x", "--evidence", "y"]);
        assert_eq!(a.many("findings"), vec!["x".to_string()]);
        assert_eq!(a.many("evidence"), vec!["y".to_string()]);
    }

    #[test]
    fn split_csv_drops_empty_segments() {
        assert_eq!(split_csv("a.test,b.test"), vec!["a.test", "b.test"]);
        assert_eq!(split_csv("a,,b"), vec!["a", "b"]);
        assert!(split_csv("").is_empty());
    }

    #[test]
    fn yaml_scalar_quotes_only_when_it_must() {
        assert_eq!(
            yaml_scalar(&json!("white-label-landing")),
            "white-label-landing"
        );
        assert_eq!(
            yaml_scalar(&json!("2026-12-03T11:00:00+08:00")),
            "'2026-12-03T11:00:00+08:00'"
        );
        assert_eq!(yaml_scalar(&json!("有: 冒号")), "'有: 冒号'");
        assert_eq!(yaml_scalar(&json!("")), "''");
        assert_eq!(yaml_scalar(&json!([])), "[]");
    }

    #[test]
    fn parse_limit_rejects_non_numeric_and_keeps_default() {
        assert_eq!(parse_limit(None, 12).unwrap(), 12);
        assert_eq!(parse_limit(Some("5".into()), 12).unwrap(), 5);
        assert!(parse_limit(Some("x".into()), 12).is_err());
    }
}
