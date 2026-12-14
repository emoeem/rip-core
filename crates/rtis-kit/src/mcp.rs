//! RTIS 知识库 MCP 服务端（rmcp 3.10.0 实现）。
//!
//! 取代 `integrations/rtis/rtis_mcp.mjs` 的手写 JSON-RPC 循环（它回显客户端
//! `protocolVersion`、没有版本协商——与 Phase 9 `rp-mcp` 整改前同一类缺陷）。
//! 协议层交给 rmcp：initialize 生命周期、版本协商、通知静默、stdio 传输；
//! 本模块只实现 14 个 RTIS 工具的业务面，复用 `rtis-kit` / `rtis-search` 的库函数。
//!
//! 约定：
//! - 每个工具返回 `{ok: ...}`；`ok === false` → `isError: true`（与 JS 版一致）。
//! - 日志一律走 stderr；stdout 只出 MCP 协议消息。
//! - `rtis-task` 是独立 CLI：`task::dispatch` 直接打印 stdout，若在 MCP 进程内调用
//!   会污染 JSON-RPC 流；这里 spawn `rtis-task` 子进程并复用其 stdout JSON。

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use rmcp::handler::server::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorCode,
    Implementation, ListToolsResult, PaginatedRequestParams, ProtocolVersion, ServerConfig, Tool,
    ToolsCapability,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::ErrorData as McpError;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde_json::{json, Map, Value};

use crate::{poc, poc_curate, skill};

const SERVER_NAME: &str = "rt-knowledge";
const SERVER_VERSION: &str = "3.0.0";

const SERVER_SUPPORTED_PROTOCOL_VERSIONS: [ProtocolVersion; 4] = [
    ProtocolVersion::V_2024_11_05,
    ProtocolVersion::V_2025_03_26,
    ProtocolVersion::V_2025_06_18,
    ProtocolVersion::V_2025_11_25,
];

const TIER_NOTE_FLAT: &str = "include_unverified=true：未分层，按相关性平铺（K0 噪音也在里面）";

const KNOWN_TOOLS: [&str; 14] = [
    "redteam_poc_search",
    "redteam_poc_get",
    "rtis_knowledge",
    "redteam_kb_stats",
    "redteam_skill_list",
    "redteam_skill_get",
    "redteam_poc_add",
    "redteam_poc_use",
    "redteam_poc_update",
    "redteam_poc_delete",
    "redteam_poc_merge",
    "redteam_poc_add_negative",
    "rtis_governance",
    "rtis_task",
];

/// RTIS MCP 服务端。
#[derive(Clone)]
pub struct RtisMcp {
    pub root: PathBuf,
    pub db: PathBuf,
    pub run_id: String,
}

impl RtisMcp {
    /// 按环境变量装配：`RTIS_HOME`（kit 根）、`RTIS_DB`（知识库）、`RTIS_RUN_ID`。
    pub fn from_env() -> Self {
        let root = std::env::var("RTIS_HOME")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(crate::paths::kit_home);
        let db = std::env::var("RTIS_DB")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join("knowledge.db"));
        let run_id = std::env::var("RTIS_RUN_ID")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                format!(
                    "proc-{}-{}",
                    std::process::id(),
                    chrono::Utc::now().format("%Y%m%d")
                )
            });
        Self { root, db, run_id }
    }

    fn connect(&self) -> Result<Connection, String> {
        if !self.db.exists() {
            return Err(format!("知识库不存在: {}", self.db.display()));
        }
        Connection::open(&self.db).map_err(|e| format!("打开知识库失败 {}: {e}", self.db.display()))
    }

    fn log_event(&self, conn: &Connection, event: &str, kid: Option<i64>, payload: Option<Value>) {
        let at = now_iso();
        let json = payload.map(|p| {
            let s = p.to_string();
            if s.chars().count() > 4000 {
                s.chars().take(4000).collect::<String>()
            } else {
                s
            }
        });
        let _ = conn.execute(
            "INSERT INTO k_event (run_id, event, knowledge_id, at, payload_json) VALUES (?1,?2,?3,?4,?5)",
            params![self.run_id, event, kid, at, json],
        );
    }

    fn find_task_bin(&self) -> Option<PathBuf> {
        find_bin("rtis-task")
    }

    fn dispatch(&self, name: &str, a: &Map<String, Value>) -> Result<Value, String> {
        match name {
            "redteam_poc_search" => self.t_search(a),
            "redteam_poc_get" => self.t_get(a),
            "rtis_knowledge" => self.t_knowledge(a),
            "redteam_kb_stats" => self.t_stats(),
            "redteam_skill_list" => self.t_skill_list(),
            "redteam_skill_get" => self.t_skill_get(a),
            "redteam_poc_add" => self.t_add(a),
            "redteam_poc_use" => self.t_use(a),
            "redteam_poc_update" => self.t_update(a),
            "redteam_poc_delete" => self.t_delete(a),
            "redteam_poc_merge" => self.t_merge(a),
            "redteam_poc_add_negative" => self.t_add_negative(a),
            "rtis_governance" => self.t_governance(a),
            "rtis_task" => self.t_rtis_task(a),
            other => Err(format!("unknown tool: {other}")),
        }
    }
}

fn find_bin(name: &str) -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        let mut p = exe.parent().map(|x| x.to_path_buf());
        for _ in 0..8 {
            let Some(dir) = p else { break };
            for rel in ["release", "debug"] {
                let cand = dir.join("target").join(rel).join(name);
                if cand.is_file() {
                    return Some(cand);
                }
            }
            p = dir.parent().map(|x| x.to_path_buf());
        }
    }
    for rel in ["target/debug", "target/release"] {
        let cand = PathBuf::from(rel).join(name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn now_iso() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect()
    }
}

fn round4(x: f64) -> f64 {
    (x * 10000.0).round() / 10000.0
}

fn s_arg(a: &Map<String, Value>, key: &str) -> String {
    match a.get(key) {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn opt_arg(a: &Map<String, Value>, key: &str) -> Option<String> {
    let s = s_arg(a, key);
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn f_arg(a: &Map<String, Value>, key: &str, default: f64) -> f64 {
    match a.get(key) {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(default),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(default),
        _ => default,
    }
}

fn b_arg(a: &Map<String, Value>, key: &str) -> bool {
    match a.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s.eq_ignore_ascii_case("true"),
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        _ => false,
    }
}

fn resolve_ref(a: &Map<String, Value>) -> (Option<i64>, Option<String>) {
    if let Some(v) = a.get("id") {
        let id = match v {
            Value::Number(n) => n.as_i64(),
            Value::String(s) => s.trim().parse::<i64>().ok(),
            _ => None,
        };
        if let Some(i) = id {
            if i > 0 {
                return (Some(i), None);
            }
        }
    }
    let code = opt_arg(a, "code");
    (None, code)
}

fn string_list(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|x| match x {
                Value::String(s) => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
            .collect(),
        Some(Value::String(s)) if !s.is_empty() => s
            .split(',')
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

fn load_synonyms(root: &Path, db: &Path) -> rtis_search::Synonyms {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(v) = std::env::var("RTIS_SYNONYMS") {
        if !v.trim().is_empty() {
            candidates.push(PathBuf::from(v));
        }
    }
    candidates.push(root.join("synonyms.json"));
    if let Some(d) = db.parent() {
        candidates.push(d.join("synonyms.json"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            candidates.push(d.join("synonyms.json"));
        }
    }
    candidates.push(PathBuf::from("integrations/rtis/synonyms.json"));
    for c in candidates {
        if c.is_file() {
            return rtis_search::Synonyms::load(&c);
        }
    }
    eprintln!("rtis-mcp: 未找到 synonyms.json，概念合并关闭");
    rtis_search::Synonyms::default()
}

fn parse_json_list(s: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(s).unwrap_or_default()
}

struct MetaRow {
    ty: String,
    level: String,
    lifecycle: String,
    archetypes: Vec<String>,
    tech: Vec<String>,
    method: Vec<String>,
    basis: String,
}

fn meta_row(conn: &Connection, kid: i64) -> Option<MetaRow> {
    conn.query_row(
        "SELECT COALESCE(normalized_type,''), COALESCE(evidence_level,''), COALESCE(lifecycle,''), \
                COALESCE(archetypes,'[]'), COALESCE(technology_tags,'[]'), COALESCE(method_tags,'[]'), \
                COALESCE(verification_basis,'') \
         FROM k_meta WHERE knowledge_id = ?1",
        params![kid],
        |r| {
            let ty: String = r.get(0)?;
            let level: String = r.get(1)?;
            let lifecycle: String = r.get(2)?;
            let arch: String = r.get(3)?;
            let tech: String = r.get(4)?;
            let method: String = r.get(5)?;
            let basis: String = r.get(6)?;
            Ok(MetaRow {
                ty,
                level,
                lifecycle,
                archetypes: parse_json_list(&arch),
                tech: parse_json_list(&tech),
                method: parse_json_list(&method),
                basis,
            })
        },
    )
    .optional()
    .ok()
    .flatten()
}

fn meta_json(conn: &Connection, kid: i64, neg_ids: &HashSet<i64>) -> Value {
    match meta_row(conn, kid) {
        None => json!({"known": false}),
        Some(m) => json!({
            "known": true,
            "type": m.ty,
            "evidence_level": m.level,
            "lifecycle": m.lifecycle,
            "archetypes": m.archetypes,
            "technology_tags": m.tech,
            "method_tags": m.method,
            "basis": m.basis,
            "has_negative": neg_ids.contains(&kid),
        }),
    }
}

fn negative_ids(conn: &Connection) -> HashSet<i64> {
    let mut out = HashSet::new();
    if let Ok(mut stmt) =
        conn.prepare("SELECT DISTINCT knowledge_id FROM k_negative WHERE knowledge_id IS NOT NULL")
    {
        if let Ok(rows) = stmt.query_map([], |r| r.get::<_, i64>(0)) {
            for r in rows.flatten() {
                out.insert(r);
            }
        }
    }
    out
}

fn load_rows(conn: &Connection, ids: &[i64]) -> HashMap<i64, Map<String, Value>> {
    let mut out = HashMap::new();
    if ids.is_empty() {
        return out;
    }
    let ph = ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
    let sql = format!("SELECT * FROM poc WHERE id IN ({ph})");
    if let Ok(mut stmt) = conn.prepare(&sql) {
        if let Ok(rows) = stmt.query_map(params_from_iter(ids.iter()), poc::row_to_map) {
            for row in rows.flatten() {
                if let Some(id) = row.get("id").and_then(|v| v.as_i64()) {
                    out.insert(id, row);
                }
            }
        }
    }
    out
}

fn compact_item(
    conn: &Connection,
    row: &Map<String, Value>,
    score: f64,
    neg_ids: &HashSet<i64>,
) -> Value {
    let id = row.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
    let verified = row.get("verified").and_then(|v| v.as_i64()).unwrap_or(0) == 1;
    let desc = row
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let mut o = Map::new();
    o.insert("id".into(), json!(id));
    for k in [
        "code",
        "title",
        "kind",
        "category",
        "cve",
        "component",
        "versions",
        "severity",
    ] {
        o.insert(k.into(), row.get(k).cloned().unwrap_or(Value::Null));
    }
    o.insert("verified".into(), json!(verified));
    o.insert(
        "hit_count".into(),
        row.get("hit_count").cloned().unwrap_or(json!(0)),
    );
    o.insert(
        "tags".into(),
        row.get("tags").cloned().unwrap_or(Value::Null),
    );
    o.insert("score".into(), json!(round4(score)));
    let m = meta_json(conn, id, neg_ids);
    if m.get("known").and_then(|v| v.as_bool()) == Some(true) {
        o.insert("rtis".into(), m);
    }
    o.insert("description".into(), json!(truncate_chars(desc, 240)));
    Value::Object(o)
}

fn collect_maps(conn: &Connection, sql: &str, p: &[&dyn rusqlite::ToSql]) -> Vec<Value> {
    let mut out = Vec::new();
    if let Ok(mut stmt) = conn.prepare(sql) {
        if let Ok(rows) = stmt.query_map(p, poc::row_to_map) {
            for r in rows.flatten() {
                out.push(Value::Object(r));
            }
        }
    }
    out
}

fn query_edges(conn: &Connection, key: &str) -> Value {
    let mut out = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT src, dst, type, confidence, note FROM k_relation WHERE src = ?1 OR dst = ?1 ORDER BY confidence DESC",
    ) {
        if let Ok(rows) = stmt.query_map(params![key], |r| {
            Ok(json!({
                "src": r.get::<_, String>(0)?,
                "dst": r.get::<_, String>(1)?,
                "type": r.get::<_, String>(2)?,
                "confidence": r.get::<_, Option<f64>>(3)?,
                "note": r.get::<_, Option<String>>(4)?,
            }))
        }) {
            for r in rows.flatten() {
                out.push(r);
            }
        }
    }
    Value::Array(out)
}

fn query_negatives(conn: &Connection, key: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut id_opt: Option<i64> = conn
        .query_row("SELECT id FROM poc WHERE code = ?1", params![key], |r| {
            r.get::<_, i64>(0)
        })
        .optional()
        .ok()
        .flatten();
    if id_opt.is_none() {
        if let Ok(n) = key.parse::<i64>() {
            id_opt = Some(n);
        }
    }
    if let Some(id) = id_opt {
        out.extend(collect_maps(
            conn,
            "SELECT * FROM k_negative WHERE knowledge_id = ?1",
            &[&id],
        ));
    }
    if out.is_empty() {
        let pat = format!("%{key}%");
        out.extend(collect_maps(
            conn,
            "SELECT * FROM k_negative WHERE knowledge_id IN (SELECT knowledge_id FROM k_meta WHERE method_tags LIKE ?1 OR technology_tags LIKE ?1)",
            &[&pat],
        ));
    }
    out
}

fn kv_rows(conn: &Connection, sql: &str) -> Value {
    let mut out = Vec::new();
    if let Ok(mut stmt) = conn.prepare(sql) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, i64>(1)?))
        }) {
            for r in rows.flatten() {
                out.push(json!({"k": r.0.unwrap_or_default(), "n": r.1}));
            }
        }
    }
    Value::Array(out)
}

fn count_obj(conn: &Connection, sql: &str) -> Value {
    let n: i64 = conn.query_row(sql, [], |r| r.get(0)).unwrap_or(0);
    json!({"n": n})
}

fn stats_obj(conn: &Connection, db: &Path, ok: bool) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("ok".into(), json!(ok));
    m.insert("available".into(), json!(true));
    m.insert("path".into(), json!(db.to_string_lossy()));
    m.insert(
        "by_type".into(),
        kv_rows(
            conn,
            "SELECT normalized_type AS k, COUNT(*) AS n FROM k_meta GROUP BY 1 ORDER BY n DESC",
        ),
    );
    m.insert(
        "by_level".into(),
        kv_rows(
            conn,
            "SELECT evidence_level AS k, COUNT(*) AS n FROM k_meta GROUP BY 1 ORDER BY 1",
        ),
    );
    m.insert(
        "by_lifecycle".into(),
        kv_rows(
            conn,
            "SELECT lifecycle AS k, COUNT(*) AS n FROM k_meta GROUP BY 1 ORDER BY n DESC",
        ),
    );
    m.insert(
        "negatives".into(),
        count_obj(conn, "SELECT COUNT(*) AS n FROM k_negative"),
    );
    m.insert(
        "relations".into(),
        kv_rows(
            conn,
            "SELECT type AS k, COUNT(*) AS n FROM k_relation GROUP BY 1 ORDER BY n DESC",
        ),
    );
    m.insert(
        "events".into(),
        kv_rows(
            conn,
            "SELECT event AS k, COUNT(*) AS n FROM k_event GROUP BY 1 ORDER BY n DESC",
        ),
    );
    m.insert(
        "proposals".into(),
        kv_rows(
            conn,
            "SELECT status AS k, COUNT(*) AS n FROM k_proposal GROUP BY 1",
        ),
    );
    m.insert(
        "orphans".into(),
        count_obj(
            conn,
            "SELECT COUNT(*) AS n FROM k_meta m LEFT JOIN poc p ON p.id = m.knowledge_id WHERE p.id IS NULL",
        ),
    );
    m
}

fn trace_obj(conn: &Connection, run: &str, limit: usize) -> Value {
    let mut items = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT id, run_id, event, knowledge_id, at, payload_json FROM k_event WHERE run_id = ?1 ORDER BY id ASC LIMIT ?2",
    ) {
        if let Ok(rows) = stmt.query_map(params![run, limit as i64], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "run_id": r.get::<_, String>(1)?,
                "event": r.get::<_, String>(2)?,
                "knowledge_id": r.get::<_, Option<i64>>(3)?,
                "at": r.get::<_, Option<String>>(4)?,
                "payload_json": r.get::<_, Option<String>>(5)?,
            }))
        }) {
            for r in rows.flatten() {
                items.push(r);
            }
        }
    }
    let mut counts = Map::new();
    for it in &items {
        if let Some(ev) = it.get("event").and_then(|v| v.as_str()) {
            let cur = counts.get(ev).and_then(|v| v.as_i64()).unwrap_or(0) + 1;
            counts.insert(ev.to_string(), json!(cur));
        }
    }
    json!({"ok": true, "run_id": run, "counts": counts, "items": items})
}

fn first_para(text: &str) -> String {
    let body = {
        let t = text.trim_start();
        if t.starts_with("---") {
            let mut rest = t.lines();
            rest.next();
            let mut out = String::new();
            let mut closed = false;
            for line in rest {
                if line.trim() == "---" {
                    closed = true;
                    continue;
                }
                if closed {
                    out.push_str(line);
                    out.push('\n');
                }
            }
            out
        } else {
            t.to_string()
        }
    };
    for line in body.lines() {
        let s = line.trim();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        return truncate_chars(s, 200);
    }
    String::new()
}

/// skill → 推荐 POC code 的反查表（来自 k_relation；dst 存 poc.code）。
fn skill_relations(conn: &Connection) -> HashMap<String, Vec<Value>> {
    let mut map: HashMap<String, Vec<Value>> = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT r.src AS src, r.dst AS dst, COALESCE(p.title, '') AS title \
           FROM k_relation r LEFT JOIN poc p ON p.code = r.dst \
          WHERE r.type = 'recommends' AND r.src LIKE 'skill:%'",
    ) {
        if let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        }) {
            for (src, dst, title) in rows.flatten() {
                let name = src.trim_start_matches("skill:").to_string();
                let list = map.entry(name).or_default();
                let exists = list
                    .iter()
                    .any(|x| x.get("code").and_then(|v| v.as_str()) == Some(dst.as_str()));
                if !exists {
                    list.push(json!({"code": dst, "title": truncate_chars(&title, 80)}));
                }
            }
        }
    }
    map
}

fn tool(name: &str, description: &str, schema: Value) -> Tool {
    let mut t = Tool::default();
    t.name = name.to_string().into();
    t.description = Some(description.to_string().into());
    t.input_schema = Arc::new(schema.as_object().cloned().unwrap_or_default());
    t
}

fn p_str(desc: &str) -> Value {
    json!({"type": "string", "description": desc})
}
fn p_num(desc: &str) -> Value {
    json!({"type": "number", "description": desc})
}
fn p_bool(desc: &str) -> Value {
    json!({"type": "boolean", "description": desc})
}
fn obj_schema(props: Value, required: Option<&[&str]>) -> Value {
    let mut m = Map::new();
    m.insert("type".into(), json!("object"));
    if let Value::Object(p) = props {
        m.insert("properties".into(), Value::Object(p));
    }
    if let Some(req) = required {
        m.insert("required".into(), json!(req));
    }
    Value::Object(m)
}

fn all_tools() -> Vec<Tool> {
    vec![
        tool(
            "redteam_poc_search",
            "【动手前第一步】用 RTIS 引擎检索本地知识库（14k+ POC / nuclei 模板 / 方法论 Case）。支持中文多词（2-gram 分词 + 概念组覆盖率门禁），按相关性 × 证据等级 K0–K4 排序，返回 score 与 rtis 元数据（类型/证据等级/站型/反知识标记）。命中后立刻用 redteam_poc_get 取全文照做。",
            obj_schema(
                json!({
                    "q": p_str("检索词：组件+版本、漏洞名、CVE 编号、正文特征串；中文可整句"),
                    "component": p_str("组件/产品名过滤，如 Weblogic / 泛微OA / Nacos"),
                    "cve": p_str("CVE / CNVD 编号"),
                    "category": p_str("rce|deserialization|file-upload|sqli|unauthorized|auth-bypass|weak-password|ssrf|xxe|path-traversal|info-leak|privesc|tunnel|other"),
                    "type": p_str("知识类型过滤：Method|Rule|Case|Playbook|Principle|Tool"),
                    "archetype": p_str("站型过滤，如 white-label-landing / cdn-fronted / encrypted-api / spa-api / openapi-exposed"),
                    "verified": p_bool("只要实测验证过的"),
                    "include_unverified": p_bool("关掉分层：K0/未验证条目也平铺进主榜（默认 false，未验证的折进 alternatives）"),
                    "mode": p_str("检索模式：grouped（纯 BM25 分组）| hybrid（BM25 + 语义 RRF，默认在嵌入可用时自动混合）"),
                    "limit": p_num("条数，默认 20，上限 200"),
                }),
                Some(&["q"]),
            ),
        ),
        tool(
            "redteam_poc_get",
            "取一条 POC/EXP 全文（正文 + 用法 + 验证记录 + RTIS 元数据）。用 id 或 code。",
            obj_schema(
                json!({
                    "id": p_num("知识库 id"),
                    "code": p_str("稳定 code，如 rule-file-stream-bypass"),
                    "q": p_str("可选：记录这次打开的查询上下文"),
                }),
                None,
            ),
        ),
        tool(
            "rtis_knowledge",
            "RTIS 知识层视图：search(相关性检索) / get(取全文) / related(关系边) / negative(反知识) / archetype(按站型取应看的方法与案例) / stats(体检) / trace(某 run 的检索事件链)。",
            obj_schema(
                json!({
                    "action": {"type": "string", "enum": ["search", "get", "related", "negative", "archetype", "stats", "trace"], "description": "动作"},
                    "q": p_str("search 的查询串"),
                    "key": p_str("related / negative 的目标：code 或 id"),
                    "code": p_str("get 的 code"),
                    "id": p_num("get 的 id"),
                    "archetype": p_str("archetype 的站型标签"),
                    "run_id": p_str("trace 的 run id"),
                    "type": p_str("search 时按知识类型过滤"),
                    "limit": p_num("返回条数上限"),
                }),
                Some(&["action"]),
            ),
        ),
        tool(
            "redteam_kb_stats",
            "知识库体检：POC 总数/已验证数、知识层类型与证据等级分布、反知识数、事件数、孤儿条目。",
            obj_schema(json!({}), None),
        ),
        tool(
            "redteam_skill_list",
            "列出全部本地红队 skill（名称 + 描述），需要方法论时先看这个。",
            obj_schema(json!({}), None),
        ),
        tool(
            "redteam_skill_get",
            "读某个 skill 的完整正文（Markdown）。",
            obj_schema(json!({"name": p_str("skill 名，如 hunt-sqli")}), Some(&["name"])),
        ),
        tool(
            "redteam_poc_add",
            "把在目标上实测有效的 POC/EXP 回填知识库（写入走 rt poc add，按 code 幂等合并；先查重，命中相似条目返回 needs_confirm 且不写库，确认是新知识才 force=true）。",
            obj_schema(
                json!({
                    "title": p_str("标题：组件 + 漏洞名/编号"),
                    "code": p_str("稳定 code，省略则按标题生成"),
                    "kind": p_str("poc|exp|script|template|payload"),
                    "category": p_str("归类"),
                    "cve": p_str("CVE/CNVD"),
                    "component": p_str("组件名"),
                    "versions": p_str("影响版本"),
                    "severity": p_str("critical|high|medium|low"),
                    "language": p_str("python|go|java|bash|http|nuclei|js|php"),
                    "source": p_str("web|self|manual|nuclei-template"),
                    "source_url": p_str("来源链接"),
                    "description": p_str("原理与前提"),
                    "usage": p_str("完整命令行示例"),
                    "content": p_str("正文：脚本/请求包/模板"),
                    "tags": p_str("逗号分隔"),
                    "engagement": p_str("来源靶标"),
                    "asset_target": p_str("验证成功的具体资产"),
                    "verified": p_bool("是否实测验证"),
                    "verified_note": p_str("验证证据"),
                    "force": p_bool("查重命中且确认是新知识时置 true 才真正写入"),
                }),
                Some(&["title"]),
            ),
        ),
        tool(
            "redteam_poc_delete",
            "删除一条写错的/过期的知识（连带清 k_negative/k_relation/k_meta/两个 FTS 索引，写 k_version 墓碑）。正文文件不删。",
            obj_schema(
                json!({
                    "id": p_num("知识库 id"),
                    "code": p_str("稳定 code"),
                    "reason": p_str("为什么删（写进事件链与墓碑，供事后审计）"),
                }),
                None,
            ),
        ),
        tool(
            "redteam_poc_merge",
            "把重复条目并进保留条目：k_negative/k_version/k_event 改挂到 keep，k_relation 用 code 复制过去，drop 的 poc/FTS/k_meta 删除，keep 侧合并 hit_count、verified 取或、tags 取并集并重建索引。",
            obj_schema(
                json!({
                    "id": p_num("保留条目的 id"),
                    "code": p_str("保留条目的 code"),
                    "drop": {"type": "array", "items": {"type": "string"}, "description": "要并掉的 id 或 code 列表"},
                    "note": p_str("合并说明（写进事件链）"),
                }),
                Some(&["drop"]),
            ),
        ),
        tool(
            "redteam_poc_add_negative",
            "写一条反知识（这条不能得出什么结论 / 已知误判 / 停止条件）。给 target 时找不到同类容器会自动建一个 `反知识：<target>` 容器。近义结论会被拦下并要求确认（返回 needs_confirm + similar）。",
            obj_schema(
                json!({
                    "target": p_str("目标/攻击面描述，如「付费墙 drama/ 前缀目录」"),
                    "id": p_num("挂到这条知识上"),
                    "code": p_str("挂到这条 code 上"),
                    "conclusion": p_str("别这么判：一句话结论（do_not_conclude）"),
                    "evidence": p_str("实测回显（落 known_failures，是这条负知识的证据）"),
                    "stop": p_str("停止条件：什么信号出现就该放弃这条路"),
                    "not_applicable": p_str("不适用场景"),
                    "force": p_bool("确认是新结论时置 true（跳过近义拦截）"),
                }),
                Some(&["conclusion"]),
            ),
        ),
        tool(
            "redteam_poc_use",
            "记一次知识库 POC 复用（用在哪个靶标/目标）。记的是漏斗终点 applied。",
            obj_schema(
                json!({
                    "id": p_num("id"),
                    "code": p_str("code"),
                    "used_on": p_str("用在哪：靶标 / IP / URL"),
                }),
                Some(&["used_on"]),
            ),
        ),
        tool(
            "redteam_poc_update",
            "更新知识库条目：补验证结论（verified + verified_note）、修版本、补用法/正文、改标签。",
            obj_schema(
                json!({
                    "id": p_num("id"),
                    "code": p_str("code"),
                    "verified": p_bool("置为已验证/未验证"),
                    "verified_note": p_str("验证证据"),
                    "severity": p_str("严重级"),
                    "tags": p_str("标签"),
                    "description": p_str("描述"),
                    "usage": p_str("用法"),
                }),
                None,
            ),
        ),
        tool(
            "rtis_governance",
            "知识治理闭环（P2-7）：扫描「写了反知识语义但没有对应 k_negative」的缺口，写成待复核提议，复核后落库。action=gaps 只读扫描 / propose 落 k_proposal / proposals 看清单 / review 复核。",
            obj_schema(
                json!({
                    "action": {"type": "string", "enum": ["gaps", "propose", "proposals", "review"], "description": "动作"},
                    "run": p_str("propose：来源 run 标识，便于追溯是哪次扫描提出的"),
                    "id": p_str("review：k_proposal.id（如 KP-2026-900079）"),
                    "decision": p_str("review：approve | reject"),
                    "reviewer": p_str("review：复核人"),
                    "note": p_str("review：复核意见（会原样留痕）"),
                    "status": p_str("proposals：pending | approved | rejected，默认 pending"),
                    "limit": p_num("proposals：条数"),
                }),
                Some(&["action"]),
            ),
        ),
        tool(
            "rtis_task",
            "红队任务编排：任务状态机 / 站型画像 / 强制知识门禁 / 工作流路由 / 结构化交接 / 复盘。顺序：new → transition → profile_scan → gate → select|reject → route → 执行 → handoff → aar。",
            obj_schema(
                json!({
                    "action": p_str("new|list|show|status|outstanding|transition|profile_scan|profile_set|profile|gate|select|reject|apply|route|handoff|handoff_check|aar|skills|tools|test"),
                    "task_id": p_str("任务 id"),
                    "objective": p_str("new：任务目标"),
                    "target": p_str("new：目标域名/IP/URL"),
                    "task_type": p_str("new：recon|vuln|exploit|internal|full"),
                    "authorized": p_str("new：授权资产，逗号分隔"),
                    "state": p_str("transition：目标状态"),
                    "reason": p_str("跳阶段理由 / select-reject-apply 说明（reject 必填）"),
                    "ids": p_str("select/reject/apply：知识 id，逗号分隔"),
                    "assignments": p_str("profile_set：dim=value[;dim2=v1,v2]"),
                    "url": p_str("profile_scan：观察的 URL"),
                    "headers": p_str("profile_scan：响应头原文"),
                    "body": p_str("profile_scan：响应体"),
                    "role": p_str("handoff：recon|assess|vuln-scan|exploit|internal|plan"),
                    "handoff_status": p_str("handoff：completed|partial|blocked|failed"),
                    "summary": p_str("handoff：一句话"),
                    "findings": {"type": "array", "items": {"type": "string"}, "description": "handoff：结论清单"},
                    "evidence": {"type": "array", "items": {"type": "string"}, "description": "handoff：证据"},
                    "next": p_str("handoff：下一步建议"),
                    "limit": p_num("gate/skills 条数"),
                }),
                Some(&["action"]),
            ),
        ),
    ]
}

impl RtisMcp {
    fn t_search(&self, a: &Map<String, Value>) -> Result<Value, String> {
        let q = {
            let q1 = s_arg(a, "q");
            if !q1.is_empty() {
                q1
            } else {
                s_arg(a, "query")
            }
        };
        let limit = {
            let l = f_arg(a, "limit", 20.0);
            let l = if l <= 0.0 { 20 } else { l as usize };
            l.clamp(1, 200)
        };
        let component = opt_arg(a, "component");
        let cve = opt_arg(a, "cve");
        if q.is_empty() && component.is_none() && cve.is_none() {
            return Ok(json!({"ok": false, "error": "q 为空（或给 component / cve）"}));
        }
        let text = if !q.is_empty() {
            q.clone()
        } else {
            format!(
                "{} {}",
                component.clone().unwrap_or_default(),
                cve.clone().unwrap_or_default()
            )
            .trim()
            .to_string()
        };
        let arch = opt_arg(a, "archetype").unwrap_or_default().to_lowercase();
        let twin = opt_arg(a, "type").unwrap_or_default().to_lowercase();
        let filtered = !arch.is_empty() || !twin.is_empty();
        let ask_limit = if filtered {
            (limit * 8).min(200)
        } else {
            (limit * 4).min(200)
        };
        let want_verified = a.get("verified").and_then(|v| v.as_bool()).unwrap_or(false)
            || s_arg(a, "verified").eq_ignore_ascii_case("true");
        let flat = b_arg(a, "include_unverified");
        let mode_req = opt_arg(a, "mode").unwrap_or_default().to_lowercase();
        if !mode_req.is_empty() && mode_req != "grouped" && mode_req != "hybrid" {
            return Ok(
                json!({"ok": false, "error": format!("未知 mode: {mode_req}（grouped|hybrid）")}),
            );
        }
        let conn = self.connect()?;
        let neg_ids = negative_ids(&conn);
        self.log_event(
            &conn,
            "search",
            None,
            Some(json!({
                "q": text, "limit": limit, "archetype": arch, "type": twin, "mode": mode_req
            })),
        );

        let syn = load_synonyms(&self.root, &self.db);
        let tokens = rtis_search::query_terms(&text);
        let groups: Vec<Value> = rtis_search::explain_groups(&text, &syn)
            .into_iter()
            .map(|(name, phrases)| json!({"name": name, "phrases": phrases}))
            .collect();

        let cfg = rtis_search::SearchConfig {
            limit: ask_limit,
            ..Default::default()
        };
        let bm25 = rtis_search::search_groups(&conn, &text, &syn, &cfg)
            .map_err(|e| format!("检索失败: {e}"))?;

        let mut engine_ids: Vec<(i64, f64, f64)> = Vec::new();
        let mut engine_name = "rtis-search".to_string();
        let mut mode = "grouped".to_string();
        let mut semantic_info = Value::Null;

        let want_hybrid = mode_req == "hybrid" || (mode_req.is_empty() && !q.is_empty());
        let mut hybrid_done = false;
        if want_hybrid {
            if let Ok(Some((cnt, model))) = rtis_search::semantic::embedding_status(&conn) {
                if cnt > 0 && model == rtis_search::semantic::EMBED_MODEL {
                    match rtis_search::semantic::embed_query_at(Some(&self.db), &q) {
                        Ok((qvec, em)) => {
                            let sem_limit = (ask_limit.max(20) * 2).min(400);
                            match rtis_search::semantic::semantic_scores(
                                &conn,
                                &qvec,
                                &em.model,
                                sem_limit,
                                rtis_search::semantic::DEFAULT_MIN_SEMANTIC_SCORE,
                            ) {
                                Ok(sem_hits) => {
                                    let mut fused = rtis_search::semantic::rrf_fuse(
                                        &bm25, &sem_hits, ask_limit,
                                    );
                                    let fids: Vec<i64> = fused.iter().map(|f| f.poc_id).collect();
                                    if let Ok(mults) =
                                        rtis_search::feedback::event_multipliers(&conn, &fids)
                                    {
                                        for f in fused.iter_mut() {
                                            if let Some(m) = mults.get(&f.poc_id) {
                                                f.rrf_score *= *m as f32;
                                            }
                                        }
                                        fused.sort_by(|x, y| {
                                            y.rrf_score
                                                .partial_cmp(&x.rrf_score)
                                                .unwrap_or(std::cmp::Ordering::Equal)
                                                .then(x.poc_id.cmp(&y.poc_id))
                                        });
                                        fused.truncate(ask_limit);
                                    }
                                    engine_ids = fused
                                        .iter()
                                        .map(|f| (f.poc_id, f.rrf_score as f64, 0.0005_f64))
                                        .collect();
                                    engine_name = "rtis-search+semantic".to_string();
                                    mode = "hybrid".to_string();
                                    semantic_info = json!({
                                        "model": em.model,
                                        "dim": em.dim,
                                        "backend": em.backend,
                                        "candidates": sem_hits.len(),
                                    });
                                    hybrid_done = true;
                                }
                                Err(e) => {
                                    semantic_info = json!({"status": "unavailable", "error": format!("语义打分失败: {e}")});
                                }
                            }
                        }
                        Err(e) => {
                            semantic_info = json!({"status": "unavailable", "error": e});
                        }
                    }
                }
            }
        }
        if !hybrid_done {
            engine_ids = bm25.iter().map(|h| (h.poc_id, h.score, 0.02_f64)).collect();
        }

        let ids: Vec<i64> = engine_ids.iter().map(|(id, _, _)| *id).collect();
        let rows = load_rows(&conn, &ids);
        let total_candidates = engine_ids.len();

        struct Cand {
            id: i64,
            score: f64,
            bonus: f64,
            hit_count: i64,
            verified: bool,
            level: String,
            row: Map<String, Value>,
        }
        let mut cands: Vec<Cand> = Vec::new();
        for (id, score, bonus) in &engine_ids {
            let Some(row) = rows.get(id) else { continue };
            let meta = meta_row(&conn, *id);
            if !arch.is_empty() {
                let hay = meta
                    .as_ref()
                    .map(|m| m.archetypes.join(" ").to_lowercase())
                    .unwrap_or_default();
                if !hay.contains(&arch) {
                    continue;
                }
            }
            if !twin.is_empty() {
                let ty = meta
                    .as_ref()
                    .map(|m| m.ty.to_lowercase())
                    .unwrap_or_default();
                if ty != twin {
                    continue;
                }
            }
            let verified = row.get("verified").and_then(|v| v.as_i64()).unwrap_or(0) == 1;
            if want_verified && !verified {
                continue;
            }
            if let Some(cat) = opt_arg(a, "category") {
                let v = row
                    .get("category")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_lowercase();
                if v != cat.to_lowercase() {
                    continue;
                }
            }
            if let Some(comp) = &component {
                let v = row
                    .get("component")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_lowercase();
                if !v.contains(&comp.to_lowercase()) {
                    continue;
                }
            }
            if let Some(cv) = &cve {
                let v = row
                    .get("cve")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_lowercase();
                if !v.contains(&cv.to_lowercase()) {
                    continue;
                }
            }
            let level = meta.as_ref().map(|m| m.level.clone()).unwrap_or_default();
            let hit_count = row.get("hit_count").and_then(|v| v.as_i64()).unwrap_or(0);
            cands.push(Cand {
                id: *id,
                score: *score,
                bonus: *bonus,
                hit_count,
                verified,
                level,
                row: row.clone(),
            });
        }
        cands.sort_by(|a, b| {
            let ka = a.score + a.bonus * ((1 + a.hit_count) as f64).ln();
            let kb = b.score + b.bonus * ((1 + b.hit_count) as f64).ln();
            kb.partial_cmp(&ka)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.id.cmp(&b.id))
        });
        let is_solid = |c: &Cand| c.verified || matches!(c.level.as_str(), "K2" | "K3" | "K4");
        let solid: Vec<&Cand> = if flat {
            Vec::new()
        } else {
            cands.iter().filter(|c| is_solid(c)).collect()
        };
        let weak: Vec<&Cand> = if flat {
            Vec::new()
        } else {
            cands.iter().filter(|c| !is_solid(c)).collect()
        };
        let head: Vec<&Cand> = if flat {
            cands.iter().take(limit).collect()
        } else if !solid.is_empty() {
            solid.iter().take(limit).copied().collect()
        } else {
            weak.iter().take(limit).copied().collect()
        };
        let tail: Vec<&Cand> = if flat {
            Vec::new()
        } else if !solid.is_empty() {
            weak.iter().take(5).copied().collect()
        } else {
            Vec::new()
        };
        let tier = if flat {
            "flat"
        } else if !solid.is_empty() {
            "verified-first"
        } else {
            "unverified-only"
        };
        let tier_note = if flat {
            TIER_NOTE_FLAT.to_string()
        } else if !solid.is_empty() {
            format!(
                "主榜 {} 条已验证/K2+，另有 {} 条未验证备选在 alternatives",
                solid.len(),
                weak.len()
            )
        } else {
            format!(
                "库里没有已验证命中，主榜退为未验证结果（{} 条，按相关性排序，别当已确认结论用）",
                weak.len()
            )
        };
        let head_ids: Vec<i64> = head.iter().map(|c| c.id).collect();
        self.log_event(
            &conn,
            "returned",
            None,
            Some(json!({
                "q": text, "candidates": total_candidates, "scored": total_candidates, "ids": head_ids
            })),
        );
        let head_json: Vec<Value> = head
            .iter()
            .map(|c| compact_item(&conn, &c.row, c.score, &neg_ids))
            .collect();
        let tail_json: Vec<Value> = tail
            .iter()
            .map(|c| compact_item(&conn, &c.row, c.score, &neg_ids))
            .collect();
        // P1-2：把过期上游来源暴露在检索结果上，调用方能看见「这批结果的新鲜度」。
        let stale_sources = rtis_search::sources::stale_sources(&conn, None, 0).unwrap_or_default();
        let mut out = json!({
            "ok": true,
            "tier": tier,
            "tier_note": tier_note,
            "engine": engine_name,
            "mode": mode,
            "semantic": semantic_info,
            "stale_sources": stale_sources,
            "db": self.db.to_string_lossy(),
            "tokens": tokens,
            "groups": groups,
            "total_candidates": total_candidates,
            "count": head_json.len(),
            "items": head_json,
        });
        if !flat {
            out["alternatives"] = json!(tail_json);
            out["alternatives_count"] = json!(weak.len());
        }
        Ok(out)
    }

    fn t_get(&self, a: &Map<String, Value>) -> Result<Value, String> {
        let conn = self.connect()?;
        let (id, code) = resolve_ref(a);
        if id.is_none() && code.as_deref().map(|c| c.trim().is_empty()).unwrap_or(true) {
            return Ok(json!({"ok": false, "error": "get 需要 id 或 code"}));
        }
        let mut row: Map<String, Value> = match id {
            Some(i) => conn
                .query_row(
                    "SELECT * FROM poc WHERE id = ?1",
                    params![i],
                    poc::row_to_map,
                )
                .optional()
                .map_err(|e| e.to_string())?
                .unwrap_or_default(),
            None => {
                let mut c = code.unwrap_or_default();
                if c.ends_with(".md") {
                    c.truncate(c.len() - 3);
                }
                conn.query_row(
                    "SELECT * FROM poc WHERE code = ?1",
                    params![c],
                    poc::row_to_map,
                )
                .optional()
                .map_err(|e| e.to_string())?
                .unwrap_or_default()
            }
        };
        if row.is_empty() {
            return Ok(json!({"ok": false, "error": "未找到该 POC"}));
        }
        let neg_ids = negative_ids(&conn);
        let kid = row.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        let m = meta_json(&conn, kid, &neg_ids);
        let has_meta = m.get("known").and_then(|v| v.as_bool()) == Some(true);
        let kind = row.get("kind").cloned().unwrap_or(Value::Null);
        if has_meta {
            row.insert("rtis".into(), m);
        }
        self.log_event(
            &conn,
            "opened",
            Some(kid),
            Some(json!({"q": s_arg(a, "q"), "kind": kind})),
        );
        let content = row.get("content").and_then(|v| v.as_str()).unwrap_or("");
        let content = if content.chars().count() > 30000 {
            format!(
                "{}\n…[截断，全文见 path 或 rtis_knowledge action=get]",
                content.chars().take(30000).collect::<String>()
            )
        } else {
            content.to_string()
        };
        let verified = row.get("verified").and_then(|v| v.as_i64()).unwrap_or(0) == 1;
        let mut out = Map::new();
        out.insert("ok".into(), json!(true));
        for k in [
            "id",
            "code",
            "title",
            "kind",
            "category",
            "cve",
            "component",
            "versions",
            "severity",
            "verified_note",
            "tags",
            "description",
            "usage",
            "path",
        ] {
            out.insert(k.into(), row.get(k).cloned().unwrap_or(Value::Null));
        }
        out.insert("verified".into(), json!(verified));
        out.insert(
            "rtis".into(),
            row.get("rtis").cloned().unwrap_or(Value::Null),
        );
        out.insert("content".into(), json!(content));
        Ok(Value::Object(out))
    }

    fn t_knowledge(&self, a: &Map<String, Value>) -> Result<Value, String> {
        let action = {
            let s = s_arg(a, "action");
            if s.is_empty() {
                "search".to_string()
            } else {
                s
            }
        };
        match action.as_str() {
            "search" => self.t_search(a),
            "get" => self.t_get(a),
            "related" => {
                let key = opt_arg(a, "key")
                    .or_else(|| opt_arg(a, "code"))
                    .unwrap_or_default();
                let conn = self.connect()?;
                let edges = query_edges(&conn, &key);
                Ok(json!({"ok": true, "key": key, "edges": edges}))
            }
            "negative" => {
                let key = opt_arg(a, "key")
                    .or_else(|| opt_arg(a, "code"))
                    .unwrap_or_default();
                let conn = self.connect()?;
                let items = query_negatives(&conn, &key);
                Ok(json!({"ok": true, "key": key, "items": items}))
            }
            "archetype" => {
                let name = opt_arg(a, "archetype")
                    .or_else(|| opt_arg(a, "key"))
                    .unwrap_or_default();
                let limit = f_arg(a, "limit", 30.0).clamp(1.0, 200.0) as usize;
                self.by_archetype(&name, limit)
            }
            "stats" => {
                let conn = self.connect()?;
                let mut st = stats_obj(&conn, &self.db, true);
                let total: i64 = conn
                    .query_row("SELECT COUNT(*) FROM poc", [], |r| r.get(0))
                    .unwrap_or(0);
                st.insert("poc_total".into(), json!(total));
                Ok(Value::Object(st))
            }
            "trace" => {
                let run = s_arg(a, "run_id");
                if run.is_empty() {
                    return Ok(json!({"ok": false, "error": "trace 需要 run_id"}));
                }
                let limit = f_arg(a, "limit", 200.0).clamp(1.0, 500.0) as usize;
                let conn = self.connect()?;
                Ok(trace_obj(&conn, &run, limit))
            }
            other => Ok(json!({"ok": false, "error": format!("未知 action: {other}")})),
        }
    }

    fn by_archetype(&self, name: &str, limit: usize) -> Result<Value, String> {
        let want = name.trim().to_lowercase();
        if want.is_empty() {
            return Ok(json!({"ok": false, "error": "archetype 为空", "items": []}));
        }
        let conn = self.connect()?;
        let neg_ids = negative_ids(&conn);
        let mut ids: Vec<i64> = Vec::new();
        if let Ok(mut stmt) = conn.prepare("SELECT knowledge_id, archetypes FROM k_meta") {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?))
            }) {
                for (id, arch) in rows.flatten() {
                    let list = parse_json_list(arch.as_deref().unwrap_or(""));
                    if list.join(" ").to_lowercase().contains(&want) {
                        ids.push(id);
                    }
                }
            }
        }
        let mut out = Vec::new();
        for id in &ids {
            let row: Option<Map<String, Value>> = conn
                .query_row(
                    "SELECT id, code, title, kind, category, component, verified, verified_note, hit_count, tags FROM poc WHERE id = ?1",
                    params![id],
                    poc::row_to_map,
                )
                .optional()
                .ok()
                .flatten();
            if let Some(mut r) = row {
                let m = meta_json(&conn, *id, &neg_ids);
                if m.get("known").and_then(|v| v.as_bool()) == Some(true) {
                    r.insert("rtis".into(), m);
                }
                out.push(Value::Object(r));
            }
        }
        out.sort_by(|a, b| {
            let la = a
                .get("rtis")
                .and_then(|m| m.get("evidence_level"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let lb = b
                .get("rtis")
                .and_then(|m| m.get("evidence_level"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            lb.cmp(la).then(
                b.get("hit_count")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0)
                    .cmp(&a.get("hit_count").and_then(|v| v.as_i64()).unwrap_or(0)),
            )
        });
        let count = out.len();
        out.truncate(limit);
        Ok(json!({"ok": true, "archetype": want, "count": count, "items": out}))
    }

    fn t_stats(&self) -> Result<Value, String> {
        let conn = self.connect()?;
        let mut st = stats_obj(&conn, &self.db, true);
        let total: i64 = conn
            .query_row("SELECT COUNT(*) FROM poc", [], |r| r.get(0))
            .unwrap_or(0);
        let verified: i64 = conn
            .query_row("SELECT COUNT(*) FROM poc WHERE verified = 1", [], |r| {
                r.get(0)
            })
            .unwrap_or(0);
        st.insert("engine".into(), json!("rtis-mcp"));
        st.insert("db".into(), json!(self.db.to_string_lossy()));
        st.insert("poc_total".into(), json!(total));
        st.insert("poc_verified".into(), json!(verified));
        st.insert("skills".into(), json!(self.skill_index(&conn).len()));
        let sources = rtis_search::sources::source_freshness(&conn, None, 0).unwrap_or_default();
        let stale_count = sources.iter().filter(|s| s.stale).count();
        st.insert("sources".into(), json!(sources));
        st.insert("stale_source_count".into(), json!(stale_count));
        Ok(Value::Object(st))
    }

    fn skill_index(&self, conn: &Connection) -> Vec<Value> {
        let skills_dir = self.root.join("skills");
        let rel = skill_relations(conn);
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(&skills_dir) else {
            return out;
        };
        let mut names: Vec<String> = rd
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        names.sort();
        for n in names {
            if n.starts_with('.') || !n.ends_with(".md") {
                continue;
            }
            let f = skills_dir.join(&n);
            if !f.is_file() {
                continue;
            }
            let text = std::fs::read_to_string(&f).unwrap_or_default();
            let head: String = text.chars().take(1200).collect();
            let (meta, _body) = skill::parse_front_matter(&text);
            let mut desc = meta
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if desc.is_empty() {
                desc = first_para(&head);
            } else {
                desc = truncate_chars(&desc, 160);
            }
            let nm = n.trim_end_matches(".md").to_string();
            out.push(json!({
                "name": nm,
                "description": desc,
                "related_pocs": rel.get(&nm).cloned().unwrap_or_default(),
            }));
        }
        out
    }

    fn t_skill_list(&self) -> Result<Value, String> {
        let conn = self.connect()?;
        let idx = self.skill_index(&conn);
        Ok(json!({"ok": true, "count": idx.len(), "items": idx}))
    }

    fn t_skill_get(&self, a: &Map<String, Value>) -> Result<Value, String> {
        let name = s_arg(a, "name");
        if name.is_empty() {
            return Ok(json!({"ok": false, "error": "name 为空"}));
        }
        let file = if name.ends_with(".md") {
            name.clone()
        } else {
            format!("{name}.md")
        };
        let f = self.root.join("skills").join(&file);
        if !f.is_file() {
            return Ok(json!({"ok": false, "error": format!("没有这个 skill: {name}")}));
        }
        let text = std::fs::read_to_string(&f).unwrap_or_default();
        let content = if text.chars().count() > 40000 {
            format!("{}\n…[截断]", text.chars().take(40000).collect::<String>())
        } else {
            text
        };
        Ok(json!({"ok": true, "name": name, "path": f.to_string_lossy(), "content": content}))
    }

    fn t_add(&self, a: &Map<String, Value>) -> Result<Value, String> {
        let mut payload = Map::new();
        for k in [
            "title",
            "code",
            "kind",
            "category",
            "cve",
            "component",
            "versions",
            "severity",
            "language",
            "source",
            "source_url",
            "description",
            "usage",
            "content",
            "tags",
            "engagement",
            "asset_target",
            "found_by_agent",
            "created_by",
        ] {
            if let Some(v) = a.get(k) {
                if !v.is_null() && !(v.is_string() && v.as_str().unwrap_or("").is_empty()) {
                    payload.insert(k.to_string(), v.clone());
                }
            }
        }
        if let Some(v) = a.get("verified") {
            payload.insert("verified".into(), v.clone());
        }
        if let Some(v) = a.get("verified_note") {
            payload.insert("verified_note".into(), v.clone());
        }
        if payload
            .get("title")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().is_empty())
            .unwrap_or(true)
        {
            return Ok(json!({"ok": false, "error": "add 需要 title"}));
        }
        if b_arg(a, "force") {
            payload.insert("force".into(), json!(true));
        }
        let data = poc::add_poc(&payload)?;
        let needs_confirm = data.get("needs_confirm").and_then(|v| v.as_bool()) == Some(true);
        let mut out = Map::new();
        out.insert("ok".into(), json!(true));
        out.insert("written".into(), json!(!needs_confirm));
        for (k, v) in data {
            out.insert(k, v);
        }
        Ok(Value::Object(out))
    }

    fn t_delete(&self, a: &Map<String, Value>) -> Result<Value, String> {
        let (id, code) = resolve_ref(a);
        if id.is_none() && code.as_deref().map(|c| c.trim().is_empty()).unwrap_or(true) {
            return Ok(json!({"ok": false, "error": "delete 需要 id 或 code"}));
        }
        let reason = s_arg(a, "reason");
        let data = poc_curate::delete_poc(id, code.as_deref(), &reason)?;
        if let Ok(conn) = self.connect() {
            let kid = id.or_else(|| data.get("id").and_then(|v| v.as_i64()));
            self.log_event(
                &conn,
                "outcome",
                kid,
                Some(json!({"op": "delete", "code": data.get("code"), "reason": reason})),
            );
        }
        let mut out = Map::new();
        out.insert("ok".into(), json!(true));
        for (k, v) in data {
            out.insert(k, v);
        }
        Ok(Value::Object(out))
    }

    fn t_merge(&self, a: &Map<String, Value>) -> Result<Value, String> {
        let drops_raw: Vec<String> = match a.get("drop") {
            Some(Value::Array(arr)) => arr
                .iter()
                .filter_map(|v| match v {
                    Value::String(s) => Some(s.clone()),
                    Value::Number(n) => Some(n.to_string()),
                    _ => None,
                })
                .collect(),
            Some(Value::String(s)) => s
                .split(',')
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .collect(),
            _ => Vec::new(),
        };
        if drops_raw.is_empty() {
            return Ok(
                json!({"ok": false, "error": "merge 需要 drop（要并掉的 id 或 code，逗号分隔）"}),
            );
        }
        let (id, code) = resolve_ref(a);
        if id.is_none() && code.as_deref().map(|c| c.trim().is_empty()).unwrap_or(true) {
            return Ok(json!({"ok": false, "error": "merge 需要 keep 侧的 id 或 code"}));
        }
        let drops: Vec<(Option<i64>, Option<String>)> = drops_raw
            .iter()
            .map(|x| match x.parse::<i64>() {
                Ok(n) => (Some(n), None),
                Err(_) => (None, Some(x.clone())),
            })
            .collect();
        let data = poc_curate::merge_pocs(id, code.as_deref(), &drops, &s_arg(a, "note"))?;
        let mut out = Map::new();
        out.insert("ok".into(), json!(true));
        for (k, v) in data {
            out.insert(k, v);
        }
        Ok(Value::Object(out))
    }

    fn t_add_negative(&self, a: &Map<String, Value>) -> Result<Value, String> {
        let conclusion = {
            let c = s_arg(a, "conclusion");
            if c.is_empty() {
                s_arg(a, "do_not_conclude")
            } else {
                c
            }
        };
        if conclusion.is_empty() {
            return Ok(
                json!({"ok": false, "error": "add_negative 需要 conclusion（别这么判的那句话）"}),
            );
        }
        let (id, code) = resolve_ref(a);
        let target = s_arg(a, "target");
        if id.is_none()
            && code.as_deref().map(|c| c.trim().is_empty()).unwrap_or(true)
            && target.is_empty()
        {
            return Ok(json!({"ok": false, "error": "add_negative 需要 target 或 id/code"}));
        }
        let inp = poc_curate::NegativeInput {
            target: &target,
            conclusion: &conclusion,
            evidence: &s_arg(a, "evidence"),
            stop_conditions: &s_arg(a, "stop"),
            not_applicable_when: &s_arg(a, "not_applicable"),
            id,
            code: code.as_deref(),
            force: b_arg(a, "force"),
        };
        let data = poc_curate::add_negative(inp)?;
        let needs_confirm = data.get("needs_confirm").and_then(|v| v.as_bool()) == Some(true);
        let duplicated = data.get("duplicated").and_then(|v| v.as_bool()) == Some(true);
        let mut out = Map::new();
        out.insert("ok".into(), json!(true));
        out.insert(
            "written".into(),
            json!(if needs_confirm { false } else { !duplicated }),
        );
        for (k, v) in data {
            out.insert(k, v);
        }
        Ok(Value::Object(out))
    }

    fn t_use(&self, a: &Map<String, Value>) -> Result<Value, String> {
        let used_on = {
            let x = s_arg(a, "used_on");
            if !x.is_empty() {
                x
            } else {
                let y = s_arg(a, "on");
                if !y.is_empty() {
                    y
                } else {
                    s_arg(a, "target")
                }
            }
        };
        if used_on.is_empty() {
            return Ok(json!({"ok": false, "error": "use 需要 used_on（用在哪）"}));
        }
        let (id, code) = resolve_ref(a);
        if id.is_none() && code.as_deref().map(|c| c.trim().is_empty()).unwrap_or(true) {
            return Ok(json!({"ok": false, "error": "use 需要 id 或 code"}));
        }
        let data = poc::use_poc(id, code.as_deref(), &used_on)?;
        if let Ok(conn) = self.connect() {
            let kid = id.or_else(|| data.get("id").and_then(|v| v.as_i64()));
            self.log_event(
                &conn,
                "applied",
                kid,
                Some(json!({"used_on": used_on, "code": data.get("code")})),
            );
        }
        let mut out = Map::new();
        out.insert("ok".into(), json!(true));
        for (k, v) in data {
            out.insert(k, v);
        }
        Ok(Value::Object(out))
    }

    fn t_update(&self, a: &Map<String, Value>) -> Result<Value, String> {
        let (id, code) = resolve_ref(a);
        if id.is_none() && code.as_deref().map(|c| c.trim().is_empty()).unwrap_or(true) {
            return Ok(json!({"ok": false, "error": "update 需要 id 或 code"}));
        }
        let mut fields = Map::new();
        if let Some(v) = a.get("verified") {
            if let Some(b) = v.as_bool() {
                fields.insert("verified".into(), json!(if b { 1 } else { 0 }));
            }
        }
        if let Some(v) = a.get("verified_note").and_then(|x| x.as_str()) {
            if !v.is_empty() {
                fields.insert("verified_note".into(), json!(v));
            }
        }
        for k in ["severity", "tags", "description", "usage"] {
            if let Some(v) = a.get(k).and_then(|x| x.as_str()) {
                if !v.is_empty() {
                    fields.insert(k.into(), json!(v));
                }
            }
        }
        let data = poc::update_poc(id, code.as_deref(), &fields)?;
        if data.is_empty() {
            return Ok(json!({"ok": false, "error": "未找到该 POC"}));
        }
        if let Ok(conn) = self.connect() {
            let kid = id.or_else(|| data.get("id").and_then(|v| v.as_i64()));
            self.log_event(
                &conn,
                "applied",
                kid,
                Some(json!({"used_on": s_arg(a, "used_on"), "code": data.get("code")})),
            );
        }
        let mut out = Map::new();
        out.insert("ok".into(), json!(true));
        for (k, v) in data {
            out.insert(k, v);
        }
        Ok(Value::Object(out))
    }

    fn t_governance(&self, a: &Map<String, Value>) -> Result<Value, String> {
        let action = s_arg(a, "action");
        let conn = self.connect()?;
        match action.as_str() {
            "gaps" => match rtis_search::scan_gaps(&conn) {
                Ok(gaps) => {
                    let items: Vec<Value> = gaps
                        .iter()
                        .map(|g| {
                            json!({
                                "poc_id": g.poc_id,
                                "code": g.code,
                                "title": g.title,
                                "signal": g.signal,
                                "do_not_conclude": g.do_not_conclude,
                                "has_open_proposal": g.has_open_proposal,
                            })
                        })
                        .collect();
                    Ok(json!({
                        "ok": true,
                        "gap_count": items.len(),
                        "pending_proposal_count": gaps.iter().filter(|g| g.has_open_proposal).count(),
                        "items": items,
                        "next": if items.is_empty() { "无缺口" } else { "运行 propose 把缺口写成待复核提议" },
                    }))
                }
                Err(e) => Ok(json!({"ok": false, "error": format!("扫描失败: {e}")})),
            },
            "propose" => {
                let run = {
                    let r = s_arg(a, "run");
                    if r.is_empty() {
                        "governance-scan".to_string()
                    } else {
                        r
                    }
                };
                let now = now_iso();
                match rtis_search::propose(&conn, &run, &now) {
                    Ok((created, skipped)) => Ok(json!({
                        "ok": true,
                        "run": run,
                        "created": created,
                        "skipped": skipped,
                        "at": now,
                        "next": "用 proposals status=pending 复核；review 时 decision=approve 才会落 k_negative",
                    })),
                    Err(e) => Ok(json!({"ok": false, "error": format!("写入提议失败: {e}")})),
                }
            }
            "proposals" => {
                let status = {
                    let s = s_arg(a, "status");
                    if s.is_empty() {
                        "pending".to_string()
                    } else {
                        s
                    }
                };
                let limit = f_arg(a, "limit", 50.0).clamp(1.0, 500.0) as usize;
                match rtis_search::list_proposals(&conn, &status, limit) {
                    Ok(items) => Ok(json!({
                        "ok": true,
                        "status": status,
                        "count": items.len(),
                        "items": items,
                    })),
                    Err(e) => Ok(json!({"ok": false, "error": format!("读取提议失败: {e}")})),
                }
            }
            "review" => {
                let id = s_arg(a, "id");
                if id.is_empty() {
                    return Ok(
                        json!({"ok": false, "error": "review 需要 id（k_proposal.id，如 KP-2026-900079）"}),
                    );
                }
                let decision = s_arg(a, "decision");
                if decision.is_empty() {
                    return Ok(
                        json!({"ok": false, "error": "review 需要 decision（approve | reject）"}),
                    );
                }
                let reviewer = {
                    let r = s_arg(a, "reviewer");
                    if r.is_empty() {
                        "agent".to_string()
                    } else {
                        r
                    }
                };
                let note = s_arg(a, "note");
                let now = now_iso();
                match rtis_search::review(&conn, &id, &decision, &reviewer, &note, &now) {
                    Ok(o) => Ok(json!({
                        "ok": true,
                        "id": o.id,
                        "status": o.status,
                        "negative_written": o.negative_written,
                        "knowledge_id": o.knowledge_id,
                        "at": now,
                    })),
                    Err(e) => Ok(json!({"ok": false, "error": format!("复核失败: {e}")})),
                }
            }
            other => Ok(
                json!({"ok": false, "error": format!("未知识别 action: {other}（gaps|propose|proposals|review）")}),
            ),
        }
    }

    fn t_rtis_task(&self, a: &Map<String, Value>) -> Result<Value, String> {
        let action = {
            let s = s_arg(a, "action");
            if s.is_empty() {
                "status".to_string()
            } else {
                s
            }
        };
        let need = |what: &str| -> Result<String, String> {
            let t = s_arg(a, "task_id");
            if t.is_empty() {
                Err(format!("{what} 需要 task_id（先 action=new）"))
            } else {
                Ok(t)
            }
        };
        let mut argv: Vec<String>;
        let limit_of = |default: f64| -> String {
            let l = f_arg(a, "limit", default);
            format!("{}", if l <= 0.0 { default as i64 } else { l as i64 })
        };
        match action.as_str() {
            "new" => {
                argv = vec!["task".into(), "new".into()];
                let objective = {
                    let o = s_arg(a, "objective");
                    if o.is_empty() {
                        "未命名任务".to_string()
                    } else {
                        o
                    }
                };
                push_opt(&mut argv, "--objective", objective);
                push_opt(&mut argv, "--target", s_arg(a, "target"));
                let ty = {
                    let t = s_arg(a, "task_type");
                    if t.is_empty() {
                        "recon".to_string()
                    } else {
                        t
                    }
                };
                push_opt(&mut argv, "--type", ty);
                push_opt(&mut argv, "--authorized", s_arg(a, "authorized"));
            }
            "list" => argv = vec!["task".into(), "list".into()],
            "show" => {
                let t = need("show")?;
                argv = vec!["task".into(), "show".into(), t];
            }
            "status" | "outstanding" => {
                let t = need(&action)?;
                argv = vec!["outstanding".into(), t];
            }
            "transition" => {
                let t = need("transition")?;
                argv = vec!["task".into(), "transition".into(), t, s_arg(a, "state")];
                push_opt(&mut argv, "--reason", s_arg(a, "reason"));
            }
            "profile_scan" => {
                let t = need("profile_scan")?;
                argv = vec!["profile".into(), "scan".into(), t];
                push_opt(&mut argv, "--url", s_arg(a, "url"));
                push_opt(&mut argv, "--headers-text", s_arg(a, "headers"));
                push_opt(&mut argv, "--body-text", s_arg(a, "body"));
            }
            "profile_set" => {
                let t = need("profile_set")?;
                let parts: Vec<String> = s_arg(a, "assignments")
                    .split(';')
                    .map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty())
                    .collect();
                if parts.is_empty() {
                    return Ok(
                        json!({"ok": false, "error": "profile_set 需要 assignments，如 business_type=white-label-landing;api_architecture=encrypted-channel"}),
                    );
                }
                argv = vec!["profile".into(), "set".into(), t];
                argv.extend(parts);
                push_opt(&mut argv, "--evidence", s_arg(a, "reason"));
            }
            "profile" => {
                let t = need("profile")?;
                argv = vec!["profile".into(), "show".into(), t];
            }
            "gate" => {
                let t = need("gate")?;
                argv = vec!["gate".into(), t, "--limit".into(), limit_of(12.0)];
            }
            "select" | "reject" | "apply" => {
                let t = need(&action)?;
                argv = vec!["knowledge".into(), action.clone(), t];
                push_opt(&mut argv, "--ids", s_arg(a, "ids"));
                push_opt(&mut argv, "--reason", s_arg(a, "reason"));
            }
            "route" => {
                let t = need("route")?;
                argv = vec!["route".into(), t];
            }
            "handoff" => {
                let t = need("handoff")?;
                let role = s_arg(a, "role");
                let hs = s_arg(a, "handoff_status");
                if role.is_empty() || hs.is_empty() {
                    return Ok(
                        json!({"ok": false, "error": "handoff 需要 role 与 handoff_status"}),
                    );
                }
                argv = vec![
                    "handoff".into(),
                    "new".into(),
                    t,
                    "--role".into(),
                    role,
                    "--status".into(),
                    hs,
                ];
                push_opt(&mut argv, "--summary", s_arg(a, "summary"));
                push_opt(&mut argv, "--next", s_arg(a, "next"));
                let findings = string_list(a.get("findings"));
                if !findings.is_empty() {
                    argv.push("--findings".into());
                    argv.extend(findings);
                }
                let evidence = string_list(a.get("evidence"));
                if !evidence.is_empty() {
                    argv.push("--evidence".into());
                    argv.extend(evidence);
                }
            }
            "handoff_check" => {
                let t = need("handoff_check")?;
                argv = vec!["handoff".into(), "check".into(), t];
            }
            "aar" => {
                let t = need("aar")?;
                argv = vec!["aar".into(), t];
            }
            "skills" => {
                let t = need("skills")?;
                argv = vec![
                    "skills".into(),
                    "recommend".into(),
                    t,
                    "--limit".into(),
                    limit_of(12.0),
                ];
            }
            "tools" => argv = vec!["tools".into(), "check".into()],
            "test" => argv = vec!["test".into()],
            other => return Ok(json!({"ok": false, "error": format!("未知 action: {other}")})),
        }
        self.run_rtis_task(&argv)
    }

    fn run_rtis_task(&self, argv: &[String]) -> Result<Value, String> {
        let Some(bin) = self.find_task_bin() else {
            return Ok(
                json!({"ok": false, "error": "未找到 rtis-task 二进制；先 cargo build --offline -p rtis-kit --bin rtis-task"}),
            );
        };
        let out = Command::new(&bin)
            .args(argv)
            .env("RT_KB", &self.db)
            .env("RT_HOME", &self.root)
            .env("RTIS_HOME", &self.root)
            .output()
            .map_err(|e| format!("rtis-task 启动失败: {e}"))?;
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        match serde_json::from_str::<Value>(stdout.trim()) {
            Ok(v) => Ok(v),
            Err(_) => {
                if !out.status.success() {
                    Ok(
                        json!({"ok": false, "error": format!("rtis-task 失败: {}", stderr.trim()), "stdout": stdout}),
                    )
                } else {
                    Ok(json!({"ok": true, "raw": stdout}))
                }
            }
        }
    }
}

fn push_opt(argv: &mut Vec<String>, flag: &str, val: String) {
    if !val.is_empty() {
        argv.push(flag.to_string());
        argv.push(val);
    }
}

impl ServerHandler for RtisMcp {
    fn get_info(&self) -> ServerConfig {
        let mut capabilities = rmcp::model::ServerCapabilities::builder()
            .enable_tools()
            .build();
        let mut tools = ToolsCapability::default();
        tools.list_changed = Some(false);
        capabilities.tools = Some(tools);
        let mut info = ServerConfig::new(capabilities);
        info.protocol_version = ProtocolVersion::V_2025_11_25;
        info.server_info = Implementation::new(SERVER_NAME, SERVER_VERSION);
        info.instructions = Some(
            "本地红队知识库。动任何目标之前先 redteam_poc_search；命中就 redteam_poc_get 取全文照做；拿不准时 rtis_knowledge action=negative 看反知识与停止条件。打完回填 redteam_poc_add。"
                .to_string(),
        );
        info
    }

    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        Cow::Borrowed(&SERVER_SUPPORTED_PROTOCOL_VERSIONS)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(all_tools()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let name = request.name.to_string();
        if !KNOWN_TOOLS.contains(&name.as_str()) {
            return Err(McpError::new(
                ErrorCode::METHOD_NOT_FOUND,
                format!("unknown tool: {name}"),
                None,
            ));
        }
        let args = request.arguments.unwrap_or_default();
        let this = self.clone();
        let name2 = name.clone();
        let res = tokio::task::spawn_blocking(move || this.dispatch(&name2, &args)).await;
        let (text, is_error) = match res {
            Ok(Ok(v)) => {
                let is_err = v.get("ok").and_then(|x| x.as_bool()) == Some(false);
                let text = serde_json::to_string_pretty(&v)
                    .unwrap_or_else(|e| format!("{{\"ok\":false,\"error\":\"序列化失败: {e}\"}}"));
                (text, is_err)
            }
            Ok(Err(msg)) => (
                serde_json::to_string(&json!({"ok": false, "error": msg})).unwrap_or_default(),
                true,
            ),
            Err(e) => (
                serde_json::to_string(&json!({"ok": false, "error": format!("任务执行失败: {e}")}))
                    .unwrap_or_default(),
                true,
            ),
        };
        let content = vec![ContentBlock::text(text)];
        let result = if is_error {
            CallToolResult::error(content)
        } else {
            CallToolResult::success(content)
        };
        Ok(result.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_tools_expose_name_and_schema() {
        let tools = all_tools();
        assert_eq!(tools.len(), 14);
        for t in &tools {
            assert!(!t.name.is_empty());
            assert_eq!(
                t.input_schema.get("type").and_then(|v| v.as_str()),
                Some("object"),
                "tool {} schema 缺 type=object",
                t.name
            );
            assert!(KNOWN_TOOLS.contains(&t.name.as_ref()));
        }
    }

    #[test]
    fn resolve_ref_prefers_positive_id() {
        let mut a = Map::new();
        a.insert("id".into(), json!(7));
        a.insert("code".into(), json!("abc"));
        assert_eq!(resolve_ref(&a), (Some(7), None));
        let mut b = Map::new();
        b.insert("id".into(), json!(0));
        b.insert("code".into(), json!("abc"));
        assert_eq!(resolve_ref(&b), (None, Some("abc".to_string())));
    }

    #[test]
    fn truncate_counts_chars_not_bytes() {
        assert_eq!(truncate_chars("中文测试", 2), "中文");
        assert_eq!(truncate_chars("abc", 5), "abc");
    }
}
