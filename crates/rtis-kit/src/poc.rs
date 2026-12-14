//! POC 知识库引擎（原 `rt.py` 的数据面）。
//!
//! 覆盖：检索（FTS5 bm25 + LIKE 并集）、单条读取、写入/合并、复用计数、
//! 知识库概览，以及 POC 正文落盘。
//!
//! # 纪律（照抄原文件，改前先读）
//!
//! 除 `add_poc` / `update_poc` / `use_poc` 三处显式写操作外全部只读，不发起任何网络请求。
//!
//! # FTS 的坑
//!
//! `poc_fts` 是普通 fts5 表（不是 external content），**自带 rowid ≠ `poc.id`**。
//! 检索必须 `WHERE id IN (SELECT poc_id FROM poc_fts WHERE poc_fts MATCH ?)`，
//! 绝不能拿 rowid 当 poc.id 用。
//!
//! # 与 Python 版的实现差异
//!
//! `_sync_k_meta` 原来是一次跨进程调用（spawn `rtis-search`，还得先 commit 才能让它
//! 看见未提交事务）。现在判定逻辑就在同一个进程里，直接调
//! [`rtis_search::kmeta::sync_k_meta`]，省掉提交次序这个坑。

use regex::Regex;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

use crate::paths;
use crate::proc;

pub const DEFAULT_LIMIT: usize = 20;
pub const MAX_LIMIT: usize = 200;

pub const POC_COLS: [&str; 25] = [
    "code",
    "title",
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
    "path",
    "verified",
    "verified_note",
    "hit_count",
    "used_on",
    "engagement_id",
    "engagement_name",
    "asset_target",
    "found_by_agent",
    "tags",
    "created_by",
];

/// 搜索返回的紧凑字段（content 太重，只在 get 里出）。
pub const SEARCH_COLS: [&str; 24] = [
    "id",
    "code",
    "title",
    "kind",
    "category",
    "cve",
    "component",
    "versions",
    "severity",
    "language",
    "source",
    "verified",
    "verified_note",
    "hit_count",
    "used_on",
    "engagement_id",
    "engagement_name",
    "asset_target",
    "found_by_agent",
    "tags",
    "path",
    "description",
    "created_at",
    "updated_at",
];

pub const LIKE_COLS: [&str; 12] = [
    "code",
    "title",
    "cve",
    "component",
    "versions",
    "tags",
    "description",
    "content",
    "usage",
    "source_url",
    "asset_target",
    "verified_note",
];

/// `category` 是 `redteam_poc_search(category=)` 的筛选键，`kind` 决定知识层类型归一，
/// 两者都必须校验 —— 否则写坏数据后「按类检索」静默查不到，且 k_meta 归类错。
pub const CATEGORIES: [&str; 28] = [
    "rce",
    "deserialization",
    "file-upload",
    "sqli",
    "unauthorized",
    "auth-bypass",
    "weak-password",
    "ssrf",
    "xxe",
    "path-traversal",
    "file-read",
    "info-leak",
    "privesc",
    "tunnel",
    "other",
    // 既有库中实际存在的历史取值（不追溯改数据，但允许继续写入）
    "xss",
    "credential",
    "ad",
    "evasion",
    "persistence",
    "websocket",
    "recon",
    "privilege-escalation",
    "nuclei",
    "poc-lookup",
    "payload-library",
    "local-lab",
    "skill",
];

/// `poc update` 的字段写入顺序。
///
/// `serde_json::Map` 是 BTreeMap（键按字母序），而 Python 的 dict 是插入序 —— 这会让
/// 返回体里的 `updated: [...]` 数组顺序与 CLI 传参顺序不一致（`["verified_note",
/// "severity"]` vs `["severity", "verified_note"]`）。`updated` 是给人看的执行回执，
/// 顺序应与"我先给了哪个参数"对应，所以这里钉一份显式顺序。
pub const UPDATE_ORDER: [&str; 13] = [
    "verified",
    "verified_note",
    "severity",
    "tags",
    "description",
    "usage",
    "content",
    "versions",
    "component",
    "cve",
    "category",
    "kind",
    "language",
];

pub const KINDS: [&str; 12] = [
    "poc", "exp", "exploit", "script", "template", "payload", "tool", "rule", "method", "case",
    "playbook", "skill",
];

pub fn filename_by_lang(lang: &str) -> &'static str {
    match lang.trim().to_lowercase().as_str() {
        "python" => "poc.py",
        "go" => "poc.go",
        "java" => "Poc.java",
        "bash" | "shell" => "poc.sh",
        "http" => "request.http",
        "nuclei" => "poc.yaml",
        "js" | "javascript" => "poc.js",
        "php" => "poc.php",
        _ => "poc.txt",
    }
}

// ────────────────────────────────────────────────────────────── 基础工具

/// Python `truthy`。
/// Python `repr(list[str])` 的引号风格（单引号）—— 错误提示要和原 CLI 一致，
/// 因为有人会 grep stderr 里的允许值列表。
fn py_list(items: &[&str]) -> String {
    let inner: Vec<String> = items.iter().map(|x| format!("'{x}'")).collect();
    format!("[{}]", inner.join(", "))
}

pub fn truthy(v: Option<&Value>) -> i64 {
    match v {
        None | Some(Value::Null) => 0,
        Some(Value::Bool(b)) => i64::from(*b),
        Some(Value::Number(n)) => i64::from(n.as_f64().unwrap_or(0.0) != 0.0),
        Some(Value::String(s)) => i64::from(matches!(
            s.trim().to_lowercase().as_str(),
            "1" | "true" | "yes" | "y" | "on"
        )),
        Some(Value::Array(a)) => i64::from(!a.is_empty()),
        Some(Value::Object(o)) => i64::from(!o.is_empty()),
    }
}

pub fn clamp_limit(v: Option<&Value>) -> usize {
    let n = match v {
        None | Some(Value::Null) => DEFAULT_LIMIT as i64,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(DEFAULT_LIMIT as i64),
        Some(Value::String(s)) => s.trim().parse::<i64>().unwrap_or(DEFAULT_LIMIT as i64),
        _ => DEFAULT_LIMIT as i64,
    };
    n.clamp(1, MAX_LIMIT as i64) as usize
}

/// 打开知识库。文件不存在时报错（原 `connect()` 的 `die`）。
pub fn connect() -> Result<Connection, String> {
    let kb = paths::kb_path();
    if !kb.exists() {
        return Err(format!("知识库不存在: {}", kb.display()));
    }
    Connection::open(&kb).map_err(|e| format!("打开知识库失败 {}: {e}", kb.display()))
}

fn slug_drop() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[^0-9A-Za-z_\u{4e00}-\u{9fff}]+").unwrap())
}

fn slug_collapse() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| Regex::new(r"-{2,}").unwrap())
}

/// 和 store 的 slug 风格一致：保留 CJK + 字母数字，其余折成单个 `-`。
pub fn slugify(text: &str, maxlen: usize) -> String {
    let s = slug_drop().replace_all(text.trim(), "-");
    let s = slug_collapse().replace_all(&s, "-");
    let s = s.trim_matches('-').to_string();
    let truncated: String = s.chars().take(maxlen).collect();
    let trimmed = truncated.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "poc".to_string()
    } else {
        trimmed
    }
}

/// 把一行查询结果按列名转成 JSON 对象（等价 Python 的 `dict(row)`）。
pub fn row_to_map(row: &rusqlite::Row<'_>) -> rusqlite::Result<Map<String, Value>> {
    use rusqlite::types::ValueRef;
    let n = row.as_ref().column_count();
    let mut m = Map::new();
    for i in 0..n {
        let name = row.as_ref().column_name(i).unwrap_or("").to_string();
        let v = match row.get_ref(i)? {
            ValueRef::Null => Value::Null,
            ValueRef::Integer(i) => json!(i),
            ValueRef::Real(f) => json!(f),
            ValueRef::Text(t) => json!(String::from_utf8_lossy(t)),
            ValueRef::Blob(b) => json!(String::from_utf8_lossy(b)),
        };
        m.insert(name, v);
    }
    Ok(m)
}

// ────────────────────────────────────────────────────────────── POC 检索

/// 按 bm25 返回命中的 poc_id（越靠前越相关）。
///
/// FTS5 的查询串里 `-` `:` `(` `"` 都是语法成分：`rt-selftest` 会被当成列过滤直接抛
/// `no such column: selftest`。所以先用原串试，失败再把整串包成短语重试，
/// 两次都失败返回 `None`（调用方降级 LIKE）。
pub fn fts_ranked(conn: &Connection, q: &str, limit: usize) -> Option<Vec<i64>> {
    let quoted = format!("\"{}\"", q.replace('"', "\"\""));
    let mut last = String::new();
    for cand in [q.to_string(), quoted] {
        let res: rusqlite::Result<Vec<i64>> = (|| {
            let mut stmt = conn.prepare(
                "SELECT poc_id FROM poc_fts WHERE poc_fts MATCH ?1 \
                 ORDER BY bm25(poc_fts) LIMIT ?2",
            )?;
            // FTS5 的列值一律是 TEXT（poc_id 声明 UNINDEXED 也一样），
            // 直接 `get::<i64>` 会报 `Invalid column type Text` 然后整条检索
            // 静默降级 LIKE —— 症状是排序从 bm25 变成插入序，结果集看着"对"。
            // 原 Python 版 `r[0]` 拿到的是字符串，dict 里以字符串为键，靠
            // 「查不到就用序号」的兜底仍然保持了 bm25 顺序；这里显式解析成 i64。
            let rows = stmt.query_map(params![cand, limit as i64], |r| r.get::<_, String>(0))?;
            let mut out = Vec::new();
            for text in rows.flatten() {
                if let Ok(id) = text.trim().parse::<i64>() {
                    out.push(id);
                }
            }
            Ok(out)
        })();
        match res {
            Ok(ids) => return Some(ids),
            Err(e) => last = e.to_string(),
        }
    }
    eprintln!("[fts] 检索失败，降级 LIKE: {last}");
    None
}

fn like_clause() -> String {
    let parts: Vec<String> = LIKE_COLS.iter().map(|c| format!("{c} LIKE ?")).collect();
    format!("({})", parts.join(" OR "))
}

/// 检索参数。全部 `None` = 无过滤。
#[derive(Debug, Default, Clone)]
pub struct SearchQuery {
    pub q: Option<String>,
    pub cve: Option<String>,
    pub component: Option<String>,
    pub category: Option<String>,
    pub kind: Option<String>,
    pub verified: bool,
    pub engagement: Option<String>,
    pub asset: Option<String>,
    pub limit: Option<Value>,
    pub with_content: bool,
}

fn nonempty(s: Option<&String>) -> Option<&str> {
    s.map(|x| x.as_str()).filter(|x| !x.trim().is_empty())
}

pub fn search_pocs(sq: &SearchQuery) -> Result<Vec<Map<String, Value>>, String> {
    let limit = clamp_limit(sq.limit.as_ref());
    let conn = connect()?;
    let mut where_: Vec<String> = Vec::new();
    let mut pv: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
    let mut rank_map: Option<std::collections::HashMap<i64, usize>> = None;

    if let Some(q) = nonempty(sq.q.as_ref()) {
        let ranked = fts_ranked(&conn, q, 450).unwrap_or_default();

        // LIKE 并集：FTS5 的 unicode61 把连续 CJK 当一个 token，
        // 「反序列化」搜不到「反序列化漏洞」—— 中文必须补 LIKE，否则召回丢一半。
        let clause = like_clause();
        let sql = format!(
            "SELECT id FROM poc WHERE {clause} \
             ORDER BY verified DESC, COALESCE(hit_count,0) DESC, id DESC LIMIT 450"
        );
        let like_ids: Vec<i64> = {
            let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
            let pat = format!("%{q}%");
            let mut binds: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
            for _ in 0..LIKE_COLS.len() {
                binds.push(Box::new(pat.clone()));
            }
            let refs: Vec<&dyn rusqlite::ToSql> = binds.iter().map(|b| b.as_ref()).collect();
            let rows = stmt
                .query_map(refs.as_slice(), |r| r.get::<_, i64>(0))
                .map_err(|e| e.to_string())?;
            rows.collect::<rusqlite::Result<Vec<i64>>>()
                .map_err(|e| e.to_string())?
        };

        let mut cand: Vec<i64> = Vec::new();
        let mut seen: std::collections::HashSet<i64> = std::collections::HashSet::new();
        let mut rm: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();
        for pid in &ranked {
            if seen.insert(*pid) {
                cand.push(*pid);
                rm.insert(*pid, rm.len());
            }
        }
        for (i, pid) in like_ids.iter().enumerate() {
            if seen.insert(*pid) {
                cand.push(*pid);
                rm.insert(*pid, 1_000_000 + i);
            }
        }
        rank_map = Some(rm);

        if cand.is_empty() {
            where_.push("0 = 1".to_string());
        } else {
            let marks = vec!["?"; cand.len()].join(",");
            where_.push(format!("id IN ({marks})"));
            for pid in cand {
                pv.push(Box::new(pid));
            }
        }
    }

    if let Some(v) = nonempty(sq.cve.as_ref()) {
        where_.push("cve LIKE ?".into());
        pv.push(Box::new(format!("%{v}%")));
    }
    if let Some(v) = nonempty(sq.component.as_ref()) {
        where_.push("component LIKE ?".into());
        pv.push(Box::new(format!("%{v}%")));
    }
    if let Some(v) = nonempty(sq.category.as_ref()) {
        where_.push("lower(COALESCE(category,'')) = lower(?)".into());
        pv.push(Box::new(v.to_string()));
    }
    if let Some(v) = nonempty(sq.kind.as_ref()) {
        where_.push("lower(COALESCE(kind,'')) = lower(?)".into());
        pv.push(Box::new(v.to_string()));
    }
    if sq.verified {
        where_.push("verified = 1".into());
    }
    if let Some(v) = nonempty(sq.engagement.as_ref()) {
        where_.push("(engagement_id LIKE ? OR engagement_name LIKE ?)".into());
        pv.push(Box::new(format!("%{v}%")));
        pv.push(Box::new(format!("%{v}%")));
    }
    if let Some(v) = nonempty(sq.asset.as_ref()) {
        where_.push("asset_target LIKE ?".into());
        pv.push(Box::new(format!("%{v}%")));
    }

    let mut cols = SEARCH_COLS.join(", ");
    if sq.with_content {
        cols.push_str(", content");
    }
    let mut sql = format!("SELECT {cols}, length(content) AS content_chars FROM poc");
    if !where_.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&where_.join(" AND "));
    }

    let refs: Vec<&dyn rusqlite::ToSql> = pv.iter().map(|b| b.as_ref()).collect();
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows: Vec<Map<String, Value>> = stmt
        .query_map(refs.as_slice(), row_to_map)
        .map_err(|e| e.to_string())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())?;

    // 排序：已验证优先 → 手工条目优先于 nuclei 模板 → 相关度 → 复用次数 → 新条目
    //
    // 为什么把 nuclei 降一档：库里有 14,111 条自动导入的 nuclei 模板，纯按关键词
    // 它们会淹没手工编写的高信息量条目；而 nuclei 模板本身就是 `nuclei -t <path>`
    // 一句话可跑，不需要排在前面给人读。
    let ql = sq.q.as_deref().unwrap_or("").trim().to_lowercase();

    let mut items: Vec<Map<String, Value>> = rows;
    items.sort_by(|a, b| {
        let keyf = |r: &Map<String, Value>| -> (i64, i64, i64, i64, i64) {
            let verified = r.get("verified").map(|v| truthy(Some(v))).unwrap_or(0);
            let tier = match r.get("source").and_then(|v| v.as_str()) {
                Some("nuclei") => 1,
                _ => 0,
            };
            let rel = match &rank_map {
                Some(rm) => {
                    let id = r.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                    *rm.get(&id).unwrap_or(&1_000_000) as i64
                }
                None if ql.is_empty() => 0,
                None => {
                    let g = |k: &str| {
                        r.get(k)
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_lowercase()
                    };
                    if g("title").contains(&ql) {
                        0
                    } else if g("code").contains(&ql) || g("component").contains(&ql) {
                        1
                    } else if g("tags").contains(&ql) {
                        2
                    } else {
                        3
                    }
                }
            };
            let hit = r.get("hit_count").and_then(|v| v.as_i64()).unwrap_or(0);
            let id = r.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
            let not_verified = if verified == 1 { 0 } else { 1 };
            (not_verified, tier, rel, -hit, -id)
        };
        keyf(a).cmp(&keyf(b))
    });
    items.truncate(limit);
    Ok(items)
}

pub fn get_poc(poc_id: Option<i64>, code: Option<&str>) -> Result<Map<String, Value>, String> {
    if poc_id.is_none() && code.map(|c| c.trim().is_empty()).unwrap_or(true) {
        return Err("poc get 需要 --id 或 --code".into());
    }
    let conn = connect()?;
    let row: Option<Map<String, Value>> = match poc_id {
        Some(id) => {
            let mut stmt = conn
                .prepare("SELECT * FROM poc WHERE id = ?1")
                .map_err(|e| e.to_string())?;
            stmt.query_row(params![id], row_to_map)
                .optional()
                .map_err(|e| e.to_string())?
        }
        None => {
            let mut c = code.unwrap().trim().to_string();
            if c.ends_with(".md") {
                c.truncate(c.len() - 3);
            }
            let mut stmt = conn
                .prepare("SELECT * FROM poc WHERE code = ?1")
                .map_err(|e| e.to_string())?;
            stmt.query_row(params![c], row_to_map)
                .optional()
                .map_err(|e| e.to_string())?
        }
    };
    let mut d = row.unwrap_or_default();
    if d.is_empty() {
        return Ok(d);
    }
    let chars = d
        .get("content")
        .and_then(|v| v.as_str())
        .map(|s| s.chars().count())
        .unwrap_or(0);
    d.insert("content_chars".into(), json!(chars));
    Ok(d)
}

/// 同步 `poc_fts_v2`（检索实际使用的索引）。
///
/// 旧 `fts_refresh` 只写 `poc_fts`，而 `rtis-search` 的检索走 `poc_fts_v2`。
/// 少了这一步，`rt poc add` 写进去的条目要等下一次全量 `rebuild` 才能被搜到 ——
/// 实战里就是「刚沉淀的经验检索不到」。
fn fts_refresh_v2(conn: &Connection, poc_id: i64, row: &Map<String, Value>) -> Result<(), String> {
    let get = |k: &str| -> String {
        match row.get(k) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => String::new(),
            Some(v) => v.to_string(),
        }
    };
    let content = {
        let mut text = get("content");
        if text.trim().is_empty() {
            let p = get("path");
            if !p.is_empty() {
                if let Ok(s) = std::fs::read_to_string(&p) {
                    text = s;
                }
            }
        }
        text
    };
    rtis_search::refresh_row(
        conn,
        poc_id,
        &get("title"),
        &get("cve"),
        &get("component"),
        &get("versions"),
        &get("tags"),
        &get("description"),
        &content,
    )
    .map_err(|e| e.to_string())
}

/// 重建单行 FTS 索引。
///
/// `poc.content` 可能为空、真实正文在 `path` 指向的文件里（nuclei 之外的 path 型条目
/// 全是这个形态）。旧实现直接取 `content`，导致「正文型条目搜不到自己的正文」——
/// 打分鼓励 content、召回与索引却看不见它。
pub fn fts_refresh(conn: &Connection, poc_id: i64, row: &Map<String, Value>) -> Result<(), String> {
    let mut content = row
        .get("content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if content.is_empty() {
        if let Some(p) = row
            .get("path")
            .and_then(|v| v.as_str())
            .filter(|p| !p.is_empty())
        {
            let path = Path::new(p);
            if path.is_file() {
                match std::fs::read(path) {
                    Ok(bytes) => content = String::from_utf8_lossy(&bytes).to_string(),
                    Err(e) => eprintln!("[fts] 读正文失败 {p}: {e}"),
                }
            }
        }
    }
    // 列值一律转 Option<String>：FTS5 表里 NULL 与空串语义不同（NULL 不占位），
    // 直接喂 serde_json::Value 也实现不了 ToSql。
    let s = |k: &str| row.get(k).and_then(|v| v.as_str()).map(|x| x.to_string());
    conn.execute("DELETE FROM poc_fts WHERE poc_id = ?1", params![poc_id])
        .map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO poc_fts (poc_id,title,cve,component,versions,tags,description,content) \
         VALUES (?,?,?,?,?,?,?,?)",
        params![
            poc_id,
            s("title"),
            s("cve"),
            s("component"),
            s("versions"),
            s("tags"),
            s("description"),
            if content.is_empty() {
                None
            } else {
                Some(content.clone())
            }
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// content 有、path 没有 → 写 `pocs/<code>/<filename>` 并回填 path。
///
/// 已有文件不覆盖（写操作不修改既有落盘内容），只在 stderr 提示。
///
/// `code` 是稳定检索键，允许出现 `:`（`skill:<name>` 这种命名空间形态），但它同时被
/// 当作目录名，冒号在 Windows / 部分打包器 / git archive 里都麻烦 —— 所以目录名
/// 走一次安全化，`code` 本身原样保留。
pub fn materialize_content(code: &str, merged: &mut Map<String, Value>) -> Option<PathBuf> {
    let content = merged
        .get("content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let has_path = merged
        .get("path")
        .and_then(|v| v.as_str())
        .map(|p| !p.is_empty())
        .unwrap_or(false);
    if content.is_empty() || has_path {
        return merged
            .get("path")
            .and_then(|v| v.as_str())
            .filter(|p| !p.is_empty())
            .map(PathBuf::from);
    }
    let lang = merged
        .get("language")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let fname = filename_by_lang(&lang);
    let safe: String = code
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let dir = paths::pocs_dir().join(safe);
    let file = dir.join(fname);
    let mk = std::fs::create_dir_all(&dir);
    if let Err(e) = mk {
        eprintln!("[add] 落盘失败（path 不回填）: {e}");
        return None;
    }
    if file.exists() {
        eprintln!("[add] 落盘文件已存在，保留原内容: {}", file.display());
        return Some(file);
    }
    let body = if content.ends_with('\n') {
        content.clone()
    } else {
        format!("{content}\n")
    };
    if let Err(e) = std::fs::write(&file, body) {
        eprintln!("[add] 落盘失败（path 不回填）: {e}");
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if fname.ends_with(".sh") || fname.ends_with(".py") {
            0o755
        } else {
            0o644
        };
        let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode));
    }
    eprintln!("[add] 正文已落盘: {}", file.display());
    Some(file)
}

/// 把写完的 poc 行投影进 `k_meta`（知识层）。
///
/// 没有这一步，新知识永远进不了知识层：bridge 的 archetype/type 过滤会对无 k_meta 的
/// 行直接 `continue`，静默丢弃，不报错也不提示。
///
/// 失败不阻塞主写入（知识层是投影，内容层才是事实），但要显式报出来。
pub fn sync_k_meta(conn: &Connection, poc_id: i64) -> Value {
    // 回执体只有一份实现（`rtis_search::kmeta::sync_one`），这里只按 CLI 协议去掉 `ok`
    let mut v = rtis_search::kmeta::sync_one(conn, poc_id);
    if let Some(m) = v.as_object_mut() {
        m.remove("ok");
    }
    if v.get("action").and_then(|x| x.as_str()) == Some("error") {
        eprintln!(
            "[k_meta] 同步失败: {}",
            v.get("error").map(|e| e.to_string()).unwrap_or_default()
        );
    }
    v
}

/// 新增/合并写入。同名 `code` 刷新。
pub fn add_poc(data: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let title = data
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if title.is_empty() {
        return Err("poc add 需要 title".into());
    }

    // 写入口校验：category 决定 category= 筛选能否命中，
    // kind 决定 k_meta 的 normalized_type（type= 筛选能否命中）。
    let mut data = data.clone();
    let cat = data
        .get("category")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if !cat.is_empty() && !CATEGORIES.contains(&cat.as_str()) {
        let mut allowed = CATEGORIES.to_vec();
        allowed.sort_unstable();
        return Err(format!(
            "category '{cat}' 不合法，允许：{}",
            py_list(&allowed)
        ));
    }
    if cat.is_empty() {
        data.insert("category".into(), json!("other"));
        eprintln!("[add] category 未提供，已归为 other");
    }
    let kind = data
        .get("kind")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if !kind.is_empty() && !KINDS.contains(&kind.as_str()) {
        let mut allowed = KINDS.to_vec();
        allowed.sort_unstable();
        return Err(format!("kind '{kind}' 不合法，允许：{}", py_list(&allowed)));
    }

    let code = data
        .get("code")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| slugify(&title, 80));

    let mut conn = connect()?;
    let existing: Option<Map<String, Value>> = {
        let mut stmt = conn
            .prepare("SELECT * FROM poc WHERE code = ?1")
            .map_err(|e| e.to_string())?;
        stmt.query_row(params![code], row_to_map)
            .optional()
            .map_err(|e| e.to_string())?
    };
    // 写入前查重：`poc` 表只有 `UNIQUE(code)`，而 code 缺省是 slugify(title) ——
    // 同一知识换个标题就是新行（实测 900487/900498/900540 是同一套 X-Enc-Key 协议三条）。
    // 命中相似条目时**不写库**，把候选交回调用方确认；确认是新知识再带 force=true。
    // 已存在同 code 的更新路径不拦：那是显式改同一条。
    if existing.is_none() && truthy(data.get("force")) == 0 {
        let comp = data.get("component").and_then(|v| v.as_str()).unwrap_or("");
        let tags = {
            let v = data.get("tags");
            match v {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Array(a)) => a
                    .iter()
                    .filter_map(|x| x.as_str())
                    .collect::<Vec<_>>()
                    .join(","),
                _ => String::new(),
            }
        };
        let similar = crate::poc_curate::find_similar(&conn, &title, comp, &tags, None, 3);
        if !similar.is_empty() {
            let mut out = Map::new();
            out.insert("needs_confirm".into(), json!(true));
            out.insert("warning".into(), json!("similar_existing"));
            out.insert("code".into(), json!(code));
            out.insert("title".into(), json!(title));
            out.insert(
                "similar".into(),
                json!(similar.iter().map(|c| c.to_json()).collect::<Vec<_>>()),
            );
            out.insert(
                "hint".into(),
                json!(
                    "确认是新知识：带 force=true 重写；是重复：用 `rt poc merge --id <keep> --drop <id>` 并掉"
                ),
            );
            return Ok(out);
        }
    }

    let mut merged = existing.clone().unwrap_or_default();
    for k in POC_COLS {
        if let Some(v) = data.get(k) {
            if !v.is_null() {
                merged.insert(k.to_string(), v.clone());
            }
        }
    }
    merged.insert("code".into(), json!(code));
    merged.insert("title".into(), json!(title));
    merged.insert("verified".into(), json!(truthy(merged.get("verified"))));
    let hc = merged
        .get("hit_count")
        .map(|v| truthy(Some(v)))
        .unwrap_or(0);
    merged.insert("hit_count".into(), json!(hc));

    if let Some(p) = materialize_content(&code, &mut merged) {
        merged.insert("path".into(), json!(p.to_string_lossy()));
    }

    let now = rtis_search::util::now_iso_ms();
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let (poc_id, created) = match &existing {
        Some(row) => {
            let id = row.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
            let sets: Vec<String> = POC_COLS
                .iter()
                .filter(|c| **c != "code")
                .map(|c| format!("{c} = ?"))
                .collect();
            let sql = format!(
                "UPDATE poc SET {}, updated_at = ? WHERE id = ?",
                sets.join(", ")
            );
            let mut pv: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
            for c in POC_COLS.iter().filter(|c| **c != "code") {
                pv.push(json_to_sql(merged.get(*c)));
            }
            pv.push(Box::new(now.clone()));
            pv.push(Box::new(id));
            let refs: Vec<&dyn rusqlite::ToSql> = pv.iter().map(|b| b.as_ref()).collect();
            tx.execute(&sql, refs.as_slice())
                .map_err(|e| e.to_string())?;
            (id, false)
        }
        None => {
            let mut cols: Vec<String> = POC_COLS.iter().map(|c| c.to_string()).collect();
            cols.push("created_at".into());
            cols.push("updated_at".into());
            let marks = vec!["?"; cols.len()].join(",");
            let sql = format!("INSERT INTO poc ({}) VALUES ({marks})", cols.join(", "));
            let mut pv: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
            for c in POC_COLS {
                pv.push(json_to_sql(merged.get(c)));
            }
            pv.push(Box::new(now.clone()));
            pv.push(Box::new(now.clone()));
            let refs: Vec<&dyn rusqlite::ToSql> = pv.iter().map(|b| b.as_ref()).collect();
            tx.execute(&sql, refs.as_slice())
                .map_err(|e| e.to_string())?;
            (tx.last_insert_rowid(), true)
        }
    };

    let row: Map<String, Value> = {
        let mut stmt = tx
            .prepare("SELECT * FROM poc WHERE id = ?1")
            .map_err(|e| e.to_string())?;
        stmt.query_row(params![poc_id], row_to_map)
            .map_err(|e| e.to_string())?
    };
    fts_refresh(&tx, poc_id, &row)?;
    fts_refresh_v2(&tx, poc_id, &row)?;
    let kmeta = sync_k_meta(&tx, poc_id);
    tx.commit().map_err(|e| e.to_string())?;

    let mut out = Map::new();
    out.insert("id".into(), json!(poc_id));
    out.insert("code".into(), json!(code));
    out.insert(
        "path".into(),
        merged.get("path").cloned().unwrap_or(Value::Null),
    );
    out.insert("created".into(), json!(created));
    out.insert(
        "verified".into(),
        json!(merged.get("verified").cloned().unwrap_or(json!(0))),
    );
    out.insert("k_meta".into(), kmeta);
    Ok(out)
}

fn json_to_sql(v: Option<&Value>) -> Box<dyn rusqlite::ToSql> {
    match v {
        None | Some(Value::Null) => Box::new(Option::<String>::None),
        Some(Value::Bool(b)) => Box::new(i64::from(*b)),
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                Box::new(i)
            } else {
                Box::new(n.as_f64().unwrap_or(0.0))
            }
        }
        Some(Value::String(s)) => Box::new(s.clone()),
        Some(other) => Box::new(other.to_string()),
    }
}

/// 按 id 或 code 更新若干字段。
pub fn update_poc(
    poc_id: Option<i64>,
    code: Option<&str>,
    fields: &Map<String, Value>,
) -> Result<Map<String, Value>, String> {
    let fields: Map<String, Value> = fields
        .iter()
        .filter(|(_, v)| !v.is_null())
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if fields.is_empty() {
        return Err("poc update 没有给出任何要改的字段".into());
    }
    let mut conn = connect()?;
    let row: Option<Map<String, Value>> = match poc_id {
        Some(id) => {
            let mut stmt = conn
                .prepare("SELECT * FROM poc WHERE id = ?1")
                .map_err(|e| e.to_string())?;
            stmt.query_row(params![id], row_to_map)
                .optional()
                .map_err(|e| e.to_string())?
        }
        None => {
            let c = code.unwrap_or("").trim().to_string();
            let mut stmt = conn
                .prepare("SELECT * FROM poc WHERE code = ?1")
                .map_err(|e| e.to_string())?;
            stmt.query_row(params![c], row_to_map)
                .optional()
                .map_err(|e| e.to_string())?
        }
    };
    let Some(row) = row else {
        return Ok(Map::new());
    };
    let pid = row.get("id").and_then(|v| v.as_i64()).unwrap_or(0);

    let mut sets: Vec<String> = Vec::new();
    let mut pv: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
    let mut updated: Vec<String> = Vec::new();
    // 按 UPDATE_ORDER 迭代（Python dict 是插入序，BTreeMap 会按字母序打乱 `updated`）
    let mut ordered: Vec<&String> = UPDATE_ORDER
        .iter()
        .filter(|k| fields.contains_key(**k))
        .filter_map(|k| fields.get_key_value(*k).map(|(kk, _)| kk))
        .collect();
    let mut rest: Vec<&String> = fields
        .keys()
        .filter(|k| !UPDATE_ORDER.contains(&k.as_str()))
        .collect();
    rest.sort();
    ordered.extend(rest);
    for k in ordered {
        let v = &fields[k];
        if !POC_COLS.contains(&k.as_str()) {
            eprintln!("[update] 忽略未知字段: {k}");
            continue;
        }
        sets.push(format!("{k} = ?"));
        if k == "verified" {
            pv.push(Box::new(truthy(Some(v))));
        } else {
            pv.push(json_to_sql(Some(v)));
        }
        updated.push(k.clone());
    }
    if sets.is_empty() {
        return Err("poc update 没有可写字段".into());
    }
    pv.push(Box::new(rtis_search::util::now_iso_ms()));
    pv.push(Box::new(pid));

    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let sql = format!(
        "UPDATE poc SET {}, updated_at = ? WHERE id = ?",
        sets.join(", ")
    );
    {
        let refs: Vec<&dyn rusqlite::ToSql> = pv.iter().map(|b| b.as_ref()).collect();
        tx.execute(&sql, refs.as_slice())
            .map_err(|e| e.to_string())?;
    }
    let new_row: Map<String, Value> = {
        let mut stmt = tx
            .prepare("SELECT * FROM poc WHERE id = ?1")
            .map_err(|e| e.to_string())?;
        stmt.query_row(params![pid], row_to_map)
            .map_err(|e| e.to_string())?
    };
    fts_refresh(&tx, pid, &new_row)?;
    let kmeta = sync_k_meta(&tx, pid);
    tx.commit().map_err(|e| e.to_string())?;

    let mut out = Map::new();
    out.insert("id".into(), json!(pid));
    out.insert(
        "code".into(),
        new_row.get("code").cloned().unwrap_or(Value::Null),
    );
    out.insert("updated".into(), json!(updated));
    out.insert("k_meta".into(), kmeta);
    Ok(out)
}

/// 记一次复用：`hit_count+1` 并记录用在哪个目标。
pub fn use_poc(
    poc_id: Option<i64>,
    code: Option<&str>,
    used_on: &str,
) -> Result<Map<String, Value>, String> {
    if used_on.trim().is_empty() {
        return Err("poc use 需要 --on <目标/靶标>".into());
    }
    let conn = connect()?;
    let row: Option<Map<String, Value>> = match poc_id {
        Some(id) => {
            let mut stmt = conn
                .prepare("SELECT * FROM poc WHERE id = ?1")
                .map_err(|e| e.to_string())?;
            stmt.query_row(params![id], row_to_map)
                .optional()
                .map_err(|e| e.to_string())?
        }
        None => {
            let c = code.unwrap_or("").trim().to_string();
            let mut stmt = conn
                .prepare("SELECT * FROM poc WHERE code = ?1")
                .map_err(|e| e.to_string())?;
            stmt.query_row(params![c], row_to_map)
                .optional()
                .map_err(|e| e.to_string())?
        }
    };
    let Some(row) = row else {
        return Ok(Map::new());
    };
    let pid = row.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
    let hits = row.get("hit_count").and_then(|v| v.as_i64()).unwrap_or(0);
    conn.execute(
        "UPDATE poc SET hit_count = COALESCE(hit_count,0) + 1, used_on = ?, updated_at = ? WHERE id = ?",
        params![used_on, rtis_search::util::now_iso_ms(), pid],
    )
    .map_err(|e| e.to_string())?;
    let mut out = Map::new();
    out.insert("id".into(), json!(pid));
    out.insert(
        "code".into(),
        row.get("code").cloned().unwrap_or(Value::Null),
    );
    out.insert("hit_count".into(), json!(hits + 1));
    out.insert("used_on".into(), json!(used_on));
    Ok(out)
}

fn open_ro(p: &Path) -> rusqlite::Result<Connection> {
    use rusqlite::OpenFlags;
    Connection::open_with_flags(
        p,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
}

/// 每个靶标 `assets.db` 的事实量（只读；资产/漏洞/链路/得分都在这里）。
pub fn engagement_overview() -> Vec<Value> {
    let mut out = Vec::new();
    let dir = paths::engagements_dir();
    if !dir.is_dir() {
        return out;
    }
    let mut entries: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).collect())
        .unwrap_or_default();
    entries.sort();
    for d in entries {
        if !d.is_dir() {
            continue;
        }
        let mut item = Map::new();
        item.insert(
            "slug".into(),
            json!(d
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default()),
        );
        let db = d.join("assets.db");
        item.insert("assets_db".into(), json!(db.exists()));
        let yml = d.join("engagement.yaml");
        if yml.exists() {
            if let Ok(text) = std::fs::read_to_string(&yml) {
                for line in text.lines() {
                    if let Some(rest) = line.strip_prefix("target_name:") {
                        item.insert("target_name".into(), json!(rest.trim()));
                    } else if let Some(rest) = line.strip_prefix("status:") {
                        item.insert("status".into(), json!(rest.trim()));
                    }
                }
            }
        }
        if db.exists() {
            match open_ro(&db) {
                Ok(c) => {
                    for (key, sql) in [
                        ("assets", "SELECT COUNT(*) FROM asset"),
                        ("vulns", "SELECT COUNT(*) FROM vuln"),
                        ("steps", "SELECT COUNT(*) FROM attack_step"),
                        ("hits", "SELECT COUNT(*) FROM score_hit"),
                        ("webshells", "SELECT COUNT(*) FROM webshell"),
                        ("tunnels", "SELECT COUNT(*) FROM tunnel"),
                    ] {
                        let n: Option<i64> =
                            c.query_row(sql, [], |r| r.get(0)).optional().ok().flatten();
                        item.insert(key.into(), n.map(|v| json!(v)).unwrap_or(Value::Null));
                    }
                    let score: Option<f64> = c
                        .query_row(
                            "SELECT COALESCE(SUM(COALESCE(h.points, p.points) * COALESCE(h.multiplier,1)),0) \
                             FROM score_hit h JOIN score_point p ON p.id = h.point_id \
                             WHERE COALESCE(h.self_created,0) = 0",
                            [],
                            |r| r.get(0),
                        )
                        .optional()
                        .ok()
                        .flatten();
                    item.insert(
                        "score".into(),
                        score.map(|v| json!(v)).unwrap_or(Value::Null),
                    );
                }
                Err(e) => {
                    item.insert("error".into(), json!(e.to_string()));
                }
            }
        }
        out.push(Value::Object(item));
    }
    out
}

/// 知识库概览。
pub fn kb_stats() -> Result<Value, String> {
    let conn = connect()?;
    let total: i64 = conn
        .query_row("SELECT COUNT(*) FROM poc", [], |r| r.get(0))
        .map_err(|e| e.to_string())?;
    let verified: i64 = conn
        .query_row("SELECT COUNT(*) FROM poc WHERE verified = 1", [], |r| {
            r.get(0)
        })
        .map_err(|e| e.to_string())?;

    let dist = |col: &str| -> Result<Map<String, Value>, String> {
        let sql = format!(
            "SELECT COALESCE(NULLIF({col},''),'(空)') k, COUNT(*) c FROM poc GROUP BY k ORDER BY c DESC"
        );
        let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
            .map_err(|e| e.to_string())?;
        let mut m = Map::new();
        for row in rows {
            let (k, c) = row.map_err(|e| e.to_string())?;
            m.insert(k, json!(c));
        }
        Ok(m)
    };

    let last: Option<String> = conn
        .query_row("SELECT MAX(updated_at) FROM poc", [], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    let content_chars: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(length(content)),0) FROM poc",
            [],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    let with_file: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM poc WHERE COALESCE(path,'') <> ''",
            [],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;

    let kb = paths::kb_path();
    let mut out = Map::new();
    out.insert("db".into(), json!(kb.to_string_lossy()));
    out.insert(
        "db_bytes".into(),
        json!(std::fs::metadata(&kb).map(|m| m.len()).unwrap_or(0)),
    );
    out.insert("total".into(), json!(total));
    out.insert("verified".into(), json!(verified));
    out.insert("unverified".into(), json!(total - verified));
    out.insert("content_chars".into(), json!(content_chars));
    out.insert("with_file".into(), json!(with_file));
    out.insert(
        "last_updated".into(),
        last.map(|v| json!(v)).unwrap_or(Value::Null),
    );
    out.insert("by_category".into(), Value::Object(dist("category")?));
    out.insert("by_kind".into(), Value::Object(dist("kind")?));
    out.insert("by_source".into(), Value::Object(dist("source")?));
    out.insert("by_severity".into(), Value::Object(dist("severity")?));
    out.insert("engagements".into(), json!(engagement_overview()));
    out.insert(
        "skills".into(),
        json!({
            "dir": paths::skills_dir().to_string_lossy(),
            "count": crate::skill::list_skills(None).len(),
        }),
    );
    Ok(Value::Object(out))
}

/// `engagement` 参数：纯数字 → `engagement_id`，否则 → `engagement_name`。
pub fn split_engagement(val: Option<&Value>) -> (Option<String>, Option<String>) {
    let Some(v) = val else { return (None, None) };
    let s = match v {
        Value::String(s) => s.clone(),
        Value::Null => return (None, None),
        other => other.to_string(),
    };
    let s = s.trim().to_string();
    if s.is_empty() {
        return (None, None);
    }
    if s.chars().all(|c| c.is_ascii_digit()) {
        (Some(s), None)
    } else {
        (None, Some(s))
    }
}

/// 便于 CLI/测试共用：直接把 SQL 跑成行数组。
pub fn rows_json(conn: &Connection, sql: &str) -> Result<Vec<Map<String, Value>>, String> {
    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    let rows = stmt.query_map([], row_to_map).map_err(|e| e.to_string())?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|e| e.to_string())
}

/// 保留给 CLI：`proc` 未使用时避免 dead_code 告警（CLI 侧会用到）。
#[allow(dead_code)]
pub fn _keep_proc() {
    let _ = proc::run(
        &["true".to_string()],
        std::time::Duration::from_secs(1),
        None,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truthy_matches_python_semantics() {
        assert_eq!(truthy(None), 0);
        assert_eq!(truthy(Some(&json!(true))), 1);
        assert_eq!(truthy(Some(&json!(false))), 0);
        assert_eq!(truthy(Some(&json!(1))), 1);
        assert_eq!(truthy(Some(&json!("yes"))), 1);
        assert_eq!(truthy(Some(&json!(" no "))), 0);
        assert_eq!(truthy(Some(&json!("random"))), 0);
    }

    #[test]
    fn clamp_limit_bounds_and_fallbacks() {
        assert_eq!(clamp_limit(None), 20);
        assert_eq!(clamp_limit(Some(&json!(0))), 1);
        assert_eq!(clamp_limit(Some(&json!(999))), 200);
        assert_eq!(clamp_limit(Some(&json!(7))), 7);
        assert_eq!(clamp_limit(Some(&json!("bad"))), 20);
    }

    #[test]
    fn slugify_keeps_cjk_and_collapses_runs() {
        // Python: _SLUG_DROP 把 `.` 与 `!` 一并折成 `-`，且**不转小写**
        assert_eq!(slugify("ThinkPHP 5.0.x RCE!!", 80), "ThinkPHP-5-0-x-RCE");
        assert_eq!(slugify("图片上传/重编码", 80), "图片上传-重编码");
        assert_eq!(slugify("   ", 80), "poc");
        assert_eq!(slugify("---", 80), "poc");
    }

    #[test]
    fn slugify_truncates_then_trims_dash() {
        let s = slugify("aaaaaaaaa bbbbbbbbb", 10);
        assert_eq!(s.chars().count(), 9);
        assert!(!s.ends_with('-'));
    }

    #[test]
    fn filename_by_lang_covers_the_documented_set() {
        assert_eq!(filename_by_lang("python"), "poc.py");
        assert_eq!(filename_by_lang("BASH"), "poc.sh");
        assert_eq!(filename_by_lang("nuclei"), "poc.yaml");
        assert_eq!(filename_by_lang("markdown"), "poc.txt");
        assert_eq!(filename_by_lang(""), "poc.txt");
    }

    #[test]
    fn categories_and_kinds_contain_the_documented_entries() {
        assert!(CATEGORIES.contains(&"deserialization"));
        assert!(CATEGORIES.contains(&"poc-lookup"));
        assert_eq!(CATEGORIES.len(), 28);
        assert!(KINDS.contains(&"skill"));
        assert_eq!(KINDS.len(), 12);
    }

    #[test]
    fn split_engagement_routes_digits_to_id() {
        assert_eq!(
            split_engagement(Some(&json!("42"))),
            (Some("42".into()), None)
        );
        assert_eq!(
            split_engagement(Some(&json!(" src-x "))),
            (None, Some("src-x".into()))
        );
        assert_eq!(split_engagement(Some(&json!(""))), (None, None));
        assert_eq!(split_engagement(None), (None, None));
        assert_eq!(split_engagement(Some(&json!(7))), (Some("7".into()), None));
    }

    #[test]
    fn like_clause_lists_every_column() {
        let c = like_clause();
        assert_eq!(c.matches(" LIKE ?").count(), LIKE_COLS.len());
        assert!(c.starts_with('(') && c.ends_with(')'));
    }
}
