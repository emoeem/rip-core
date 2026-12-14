//! `rt`：红队知识库引擎（原 `rt.py`），CLI 与 stdio MCP 双模。
//!
//! ```text
//! rt poc search  [--q V] [--cve V] [--component V] [--category V] [--kind V]
//!                [--verified] [--engagement V] [--asset V] [--limit N] [--json]
//! rt poc get     [--id N] [--code V] [--json]
//! rt poc add     (--json-file F | --stdin) [--engagement V] [--json]
//! rt poc use     [--id N] [--code V] --on TARGET [--json]
//! rt poc update  [--id N] [--code V] [--verified] [--unverified] [--note T]
//!                [--severity V] [--tags V] [--description V] [--usage V]
//!                [--content-file F] [--json]
//! rt poc delete  (--id N | --code V) --reason T [--json]
//! rt poc merge   (--id N | --code V) --drop ID_OR_CODE[,ID_OR_CODE...] [--note T] [--json]
//! rt poc negative [--target V] [--id N | --code V] --conclusion T
//!                [--evidence V] [--stop V] [--not-applicable V] [--json]
//! rt poc export-index [--out F] [--json]
//! rt poc dedup-scan [--threshold 0.25] [--limit 200] [--write] [--json]
//! rt poc dedup-queue [--status pending] [--limit 100] [--json]
//! rt kb stats    [--json]
//! rt skill list  [--role V] [--json]
//! rt skill get   NAME [--json]
//! rt mcp
//! ```
//!
//! stdout 在 MCP 模式下只能是协议帧；一切调试日志走 stderr。

use std::io::{BufRead, Write};
use std::process::ExitCode;

use serde_json::{json, Map, Value};

use rtis_kit::poc;
use rtis_kit::skill;
use rtis_search::util::{display_width, pad_width};

const VERSION: &str = "1.0.0";
const SERVER_NAME: &str = "rt-knowledge";
const PROTOCOL_VERSION: &str = "2024-11-05";

fn log(msg: &str) {
    eprintln!("{msg}");
}

fn emit_json(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

/// 等宽（含 CJK 双宽）表格；`caps` 给每列最大宽度。
fn table(headers: &[&str], rows: &[Vec<String>], caps: &[usize]) -> String {
    let ncol = headers.len();
    let mut widths: Vec<usize> = Vec::with_capacity(ncol);
    for i in 0..ncol {
        let mut w = display_width(headers[i]);
        for r in rows {
            if i < r.len() {
                w = w.max(display_width(&r[i]).min(caps[i]));
            }
        }
        widths.push(w.max(display_width(headers[i])).min(caps[i]));
    }
    let head: Vec<String> = headers
        .iter()
        .enumerate()
        .map(|(i, h)| pad_width(h, widths[i]))
        .collect();
    let mut out = vec![head.join("  ")];
    out.push(
        widths
            .iter()
            .map(|w| "-".repeat(*w))
            .collect::<Vec<_>>()
            .join("  "),
    );
    for r in rows {
        let line: Vec<String> = (0..ncol)
            .map(|i| pad_width(r.get(i).map(|s| s.as_str()).unwrap_or(""), widths[i]))
            .collect();
        out.push(line.join("  "));
    }
    out.join("\n")
}

fn s_of(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

/// `Map` 版：`search_pocs` 返回的是裸行 Map，不是 `Value`。
fn ms_of(m: &Map<String, Value>, k: &str) -> String {
    match m.get(k) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

// ─────────────────────────────────────────────────────────── 参数解析

struct Args {
    pos: Vec<String>,
    flags: Vec<String>,
    vals: std::collections::HashMap<String, String>,
}

impl Args {
    fn parse(argv: &[String]) -> Args {
        let mut a = Args {
            pos: Vec::new(),
            flags: Vec::new(),
            vals: Default::default(),
        };
        let mut i = 0;
        while i < argv.len() {
            let t = &argv[i];
            if let Some(name) = t.strip_prefix("--") {
                if let Some((k, v)) = name.split_once('=') {
                    a.vals.insert(k.to_string(), v.to_string());
                } else if i + 1 < argv.len() && !argv[i + 1].starts_with("--") {
                    // 只在确实还有值可吃时吃下一个词
                    a.vals.insert(name.to_string(), argv[i + 1].clone());
                    i += 1;
                } else {
                    a.flags.push(name.to_string());
                }
            } else if let Some(name) = t.strip_prefix("-") {
                if name == "V" {
                    a.flags.push("version".into());
                } else {
                    a.flags.push(name.to_string());
                }
            } else {
                a.pos.push(t.clone());
            }
            i += 1;
        }
        a
    }
    fn has(&self, f: &str) -> bool {
        self.flags.iter().any(|x| x == f)
    }
    fn get(&self, k: &str) -> Option<String> {
        self.vals.get(k).cloned()
    }
    fn int(&self, k: &str) -> Option<i64> {
        self.get(k).and_then(|v| v.trim().parse().ok())
    }
}

// ─────────────────────────────────────────────────────────── 子命令

fn cmd_poc_search(a: &Args) -> Result<(), String> {
    let sq = poc::SearchQuery {
        q: a.get("q"),
        cve: a.get("cve"),
        component: a.get("component"),
        category: a.get("category"),
        kind: a.get("kind"),
        verified: a.has("verified"),
        engagement: a.get("engagement"),
        asset: a.get("asset"),
        limit: a.get("limit").map(|v| json!(v)),
        with_content: false,
    };
    let rows = poc::search_pocs(&sq)?;
    if a.has("json") {
        emit_json(&json!({
            "count": rows.len(),
            "limit": poc::clamp_limit(sq.limit.as_ref()),
            "results": rows,
        }));
        return Ok(());
    }
    if rows.is_empty() {
        println!("（无命中）");
        return Ok(());
    }
    let data: Vec<Vec<String>> = rows
        .iter()
        .map(|r| {
            vec![
                ms_of(r, "id"),
                ms_of(r, "code"),
                ms_of(r, "title"),
                ms_of(r, "kind"),
                ms_of(r, "severity"),
                if r.get("verified")
                    .map(|v| poc::truthy(Some(v)) == 1)
                    .unwrap_or(false)
                {
                    "★".to_string()
                } else {
                    String::new()
                },
                ms_of(r, "hit_count"),
            ]
        })
        .collect();
    println!(
        "{}",
        table(
            &["id", "code", "title", "kind", "sev", "V", "hit"],
            &data,
            &[6, 44, 46, 10, 9, 1, 4]
        )
    );
    println!(
        "\n共 {} 条（limit={}，上限 {}）",
        rows.len(),
        poc::clamp_limit(sq.limit.as_ref()),
        poc::MAX_LIMIT
    );
    Ok(())
}

fn cmd_poc_get(a: &Args) -> Result<(), String> {
    let d = poc::get_poc(a.int("id"), a.get("code").as_deref())?;
    if d.is_empty() {
        return Err("未找到该 POC".into());
    }
    let v = Value::Object(d.clone());
    if a.has("json") {
        emit_json(&v);
        return Ok(());
    }
    println!("# {}", s_of(&v, "title"));
    println!("id={}  code={}", s_of(&v, "id"), s_of(&v, "code"));
    println!(
        "kind={}  category={}  severity={}  language={}  verified={}  hit_count={}",
        dash(&s_of(&v, "kind")),
        dash(&s_of(&v, "category")),
        dash(&s_of(&v, "severity")),
        dash(&s_of(&v, "language")),
        if v.get("verified")
            .map(|x| poc::truthy(Some(x)) == 1)
            .unwrap_or(false)
        {
            "YES"
        } else {
            "no"
        },
        dash(&s_of(&v, "hit_count")),
    );
    if !s_of(&v, "component").is_empty()
        || !s_of(&v, "versions").is_empty()
        || !s_of(&v, "cve").is_empty()
    {
        println!(
            "component={}  versions={}  cve={}",
            dash(&s_of(&v, "component")),
            dash(&s_of(&v, "versions")),
            dash(&s_of(&v, "cve"))
        );
    }
    if !s_of(&v, "source").is_empty() || !s_of(&v, "source_url").is_empty() {
        println!(
            "source={}  url={}",
            dash(&s_of(&v, "source")),
            dash(&s_of(&v, "source_url"))
        );
    }
    if !s_of(&v, "engagement_name").is_empty() || !s_of(&v, "asset_target").is_empty() {
        let eng = if s_of(&v, "engagement_name").is_empty() {
            s_of(&v, "engagement_id")
        } else {
            s_of(&v, "engagement_name")
        };
        println!(
            "engagement={}  asset={}",
            dash(&eng),
            dash(&s_of(&v, "asset_target"))
        );
    }
    if !s_of(&v, "tags").is_empty() {
        println!("tags={}", s_of(&v, "tags"));
    }
    if !s_of(&v, "path").is_empty() {
        println!("path={}", s_of(&v, "path"));
    }
    if !s_of(&v, "verified_note").is_empty() {
        println!("verified_note={}", s_of(&v, "verified_note"));
    }
    if !s_of(&v, "description").is_empty() {
        println!("\n--- description ---\n{}", s_of(&v, "description"));
    }
    if !s_of(&v, "usage").is_empty() {
        println!("\n--- usage ---\n{}", s_of(&v, "usage"));
    }
    println!("\n--- content ({} chars) ---", s_of(&v, "content_chars"));
    let c = s_of(&v, "content");
    println!(
        "{}",
        if c.is_empty() {
            "（空）".to_string()
        } else {
            c
        }
    );
    Ok(())
}

fn dash(s: &str) -> String {
    if s.is_empty() {
        "-".to_string()
    } else {
        s.to_string()
    }
}

fn cmd_poc_add(a: &Args) -> Result<(), String> {
    let raw = if a.has("stdin") {
        let mut buf = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut buf)
            .map_err(|e| e.to_string())?;
        buf
    } else {
        let f = a
            .get("json-file")
            .ok_or("poc add 需要 --json-file 或 --stdin")?;
        std::fs::read_to_string(&f).map_err(|e| format!("读不了 {f}: {e}"))?
    };
    let data: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("--json-file/--stdin 不是合法 JSON: {e}"))?;
    let Value::Object(mut map) = data else {
        return Err("JSON 顶层必须是对象".into());
    };
    if let Some(eng) = a.get("engagement") {
        map.entry("engagement".to_string()).or_insert(json!(eng));
    }
    if a.has("force") {
        map.insert("force".to_string(), json!(true));
    }
    let res = poc::add_poc(&map)?;
    if res
        .get("needs_confirm")
        .and_then(|x| x.as_bool())
        .unwrap_or(false)
    {
        // 查重命中：没有写库。JSON 模式下把候选原样交回（MCP 侧据此提示、
        // 需要时带 force 重写）；人读模式把候选摆出来。
        let v = Value::Object(res.clone());
        if a.has("json") {
            emit_json(&v);
        } else {
            let sim = res
                .get("similar")
                .and_then(|x| x.as_array())
                .cloned()
                .unwrap_or_default();
            println!("未写入：查重命中 {} 条疑似重复", sim.len());
            for c in &sim {
                println!(
                    "  id={} score={} code={} title={}",
                    c.get("id").and_then(|x| x.as_i64()).unwrap_or(0),
                    c.get("score").and_then(|x| x.as_f64()).unwrap_or(0.0),
                    c.get("code").and_then(|x| x.as_str()).unwrap_or(""),
                    c.get("title").and_then(|x| x.as_str()).unwrap_or("")
                );
            }
            println!("hint: {}", s_of(&v, "hint"));
        }
        return Ok(());
    }
    let v = Value::Object(res.clone());
    if a.has("json") {
        emit_json(&v);
    } else {
        println!(
            "{} id={} code={}",
            if res
                .get("created")
                .and_then(|x| x.as_bool())
                .unwrap_or(false)
            {
                "已新增"
            } else {
                "已更新"
            },
            s_of(&v, "id"),
            s_of(&v, "code")
        );
        if !s_of(&v, "path").is_empty() {
            println!("path={}", s_of(&v, "path"));
        }
    }
    Ok(())
}

fn cmd_poc_use(a: &Args) -> Result<(), String> {
    let on = a.get("on").ok_or("poc use 需要 --on <目标/靶标>")?;
    let res = poc::use_poc(a.int("id"), a.get("code").as_deref(), &on)?;
    if res.is_empty() {
        return Err("未找到该 POC".into());
    }
    let v = Value::Object(res);
    if a.has("json") {
        emit_json(&v);
    } else {
        println!(
            "复用已记录：{} → {}（hit_count={}）",
            s_of(&v, "code"),
            s_of(&v, "used_on"),
            s_of(&v, "hit_count")
        );
    }
    Ok(())
}

fn cmd_poc_update(a: &Args) -> Result<(), String> {
    let mut fields = Map::new();
    if a.has("verified") {
        fields.insert("verified".into(), json!(1));
    }
    if a.has("unverified") {
        fields.insert("verified".into(), json!(0));
    }
    if let Some(v) = a.get("note") {
        fields.insert("verified_note".into(), json!(v));
    }
    for k in ["severity", "tags", "description", "usage"] {
        if let Some(v) = a.get(k) {
            let key = match k {
                "severity" => "severity",
                "tags" => "tags",
                "description" => "description",
                _ => "usage",
            };
            fields.insert(key.into(), json!(v));
        }
    }
    if let Some(f) = a.get("content-file") {
        let c = std::fs::read_to_string(&f).map_err(|e| format!("读不了 {f}: {e}"))?;
        fields.insert("content".into(), json!(c));
    }
    let res = poc::update_poc(a.int("id"), a.get("code").as_deref(), &fields)?;
    if res.is_empty() {
        return Err("未找到该 POC".into());
    }
    let v = Value::Object(res.clone());
    if a.has("json") {
        emit_json(&v);
    } else {
        let updated = res
            .get("updated")
            .and_then(|x| x.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        println!(
            "已更新 id={} code={}：{}",
            s_of(&v, "id"),
            s_of(&v, "code"),
            updated
        );
    }
    Ok(())
}

/// 导出中性检索投影：把「检索需要什么」写成一份与 domain 表结构无关的 JSON。
///
/// 内核（`search-engine`）只认这份文件的字段名，不再直读 `poc` / `k_meta`。
/// 正文（`content` / `usage` / `verified_note`）不进导出，这是既有安全口径。
fn cmd_poc_delete(a: &Args) -> Result<(), String> {
    let reason = a.get("reason").unwrap_or_else(|| "manual".to_string());
    let res = rtis_kit::poc_curate::delete_poc(a.int("id"), a.get("code").as_deref(), &reason)?;
    let v = Value::Object(res.clone());
    if a.has("json") {
        emit_json(&v);
        return Ok(());
    }
    println!(
        "已删除 id={} code={}  title={}",
        s_of(&v, "deleted"),
        s_of(&v, "code"),
        s_of(&v, "title")
    );
    if let Some(removed) = res.get("removed").and_then(|x| x.as_object()) {
        let pairs: Vec<String> = removed
            .iter()
            .map(|(k, val)| format!("{k}={}", val.as_i64().unwrap_or(0)))
            .collect();
        println!("连带清理: {}", pairs.join(" "));
    }
    if let Some(f) = res.get("left_file").and_then(|x| x.as_str()) {
        println!("正文文件未删（自行处置）: {f}");
    }
    Ok(())
}

/// `--drop` 用逗号分隔 id 或 code：`900496,900542` / `a,b`。
fn parse_drops(raw: &str) -> Vec<(Option<i64>, Option<String>)> {
    raw.split(',')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| match s.parse::<i64>() {
            Ok(n) => (Some(n), None),
            Err(_) => (None, Some(s.to_string())),
        })
        .collect()
}

fn cmd_poc_merge(a: &Args) -> Result<(), String> {
    let raw = a
        .get("drop")
        .ok_or("poc merge 需要 --drop ID_OR_CODE[,ID_OR_CODE...]")?;
    let drops = parse_drops(&raw);
    let note = a.get("note").unwrap_or_else(|| "manual merge".to_string());
    let res =
        rtis_kit::poc_curate::merge_pocs(a.int("id"), a.get("code").as_deref(), &drops, &note)?;
    let v = Value::Object(res.clone());
    if a.has("json") {
        emit_json(&v);
        return Ok(());
    }
    let kept = res.get("kept").cloned().unwrap_or(Value::Null);
    println!(
        "已合并：keep id={} code={}",
        kept.get("id").and_then(|x| x.as_i64()).unwrap_or(0),
        kept.get("code").and_then(|x| x.as_str()).unwrap_or("")
    );
    if let Some(list) = res.get("merged").and_then(|x| x.as_array()) {
        for c in list {
            println!(
                "  <- 已并掉 id={} code={}",
                c.get("id").and_then(|x| x.as_i64()).unwrap_or(0),
                c.get("code").and_then(|x| x.as_str()).unwrap_or("")
            );
        }
    }
    Ok(())
}

fn cmd_poc_negative(a: &Args) -> Result<(), String> {
    let conclusion = a
        .get("conclusion")
        .ok_or("poc negative 需要 --conclusion（结论：别这么判）")?;
    let target = a.get("target").unwrap_or_default();
    let res = rtis_kit::poc_curate::add_negative(rtis_kit::poc_curate::NegativeInput {
        target: &target,
        conclusion: &conclusion,
        evidence: a.get("evidence").as_deref().unwrap_or(""),
        stop_conditions: a.get("stop").as_deref().unwrap_or(""),
        not_applicable_when: a.get("not-applicable").as_deref().unwrap_or(""),
        id: a.int("id"),
        code: a.get("code").as_deref(),
        force: a.has("force"),
    })?;
    let v = Value::Object(res.clone());
    if a.has("json") {
        emit_json(&v);
        return Ok(());
    }
    println!(
        "{}negative_id={} -> poc id={} code={}",
        if res
            .get("duplicated")
            .and_then(|x| x.as_bool())
            .unwrap_or(false)
        {
            "已存在，未重复写："
        } else {
            "已写入："
        },
        s_of(&v, "negative_id"),
        s_of(&v, "poc_id"),
        s_of(&v, "code")
    );
    if res
        .get("created_holder")
        .and_then(|x| x.as_bool())
        .unwrap_or(false)
    {
        println!("（新建了容器条目：{}）", s_of(&v, "title"));
    }
    Ok(())
}

/// 存量重复扫描（P1-3）：默认只读扫描，`--write` 才把结果写进审查队列；不自动合并。
fn cmd_poc_dedup_scan(a: &Args) -> Result<(), String> {
    let db = rtis_kit::paths::kb_path();
    let conn = if a.has("write") {
        rusqlite::Connection::open(&db).map_err(|e| format!("打开 {} 失败: {e}", db.display()))?
    } else {
        rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| format!("打开 {} 失败: {e}", db.display()))?
    };
    let threshold = a
        .get("threshold")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(rtis_kit::poc_curate::SIMILAR_MIN_SCORE);
    let limit = a
        .get("limit")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(200);
    let pairs = rtis_kit::poc_curate::scan_duplicates(&conn, threshold, limit)?;
    let queued = if a.has("write") {
        let run_id = format!("dedup-scan-{}", rtis_search::util::now_iso_ms());
        rtis_kit::poc_curate::enqueue_duplicates(&conn, &pairs, &run_id)?
    } else {
        0
    };
    let out = json!({
        "ok": true,
        "threshold": threshold,
        "count": pairs.len(),
        "queued": queued,
        "merged": 0,
        "pairs": pairs.iter().map(|p| p.to_json()).collect::<Vec<_>>(),
    });
    if a.has("json") {
        emit_json(&out);
        return Ok(());
    }
    println!(
        "存量重复候选 {} 对（阈值 {:.2}，仅审查、不自动合并）",
        pairs.len(),
        threshold
    );
    for p in pairs.iter().take(50) {
        let shared = if p.shared_tokens.is_empty() {
            String::new()
        } else {
            format!(" 共享词元: {}", p.shared_tokens.join(","))
        };
        println!(
            "  [{:.2}] {} {}  <->  {} {}{}",
            p.score, p.a_id, p.a_title, p.b_id, p.b_title, shared
        );
    }
    if pairs.len() > 50 {
        println!("  …其余 {} 对用 --json 查看", pairs.len() - 50);
    }
    if queued > 0 {
        println!("新入审查队列 {queued} 条（rt poc dedup-queue 查看）");
    }
    Ok(())
}

fn cmd_poc_dedup_queue(a: &Args) -> Result<(), String> {
    let db = rtis_kit::paths::kb_path();
    let conn =
        rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| format!("打开 {} 失败: {e}", db.display()))?;
    let status = a.get("status").unwrap_or_else(|| "pending".to_string());
    let limit = a
        .get("limit")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(100);
    let items = rtis_kit::poc_curate::list_dedup_queue(&conn, &status, limit)?;
    let out = json!({ "ok": true, "status": status, "count": items.len(), "items": items });
    if a.has("json") {
        emit_json(&out);
        return Ok(());
    }
    println!("去重审查队列 status={} 共 {} 条", status, items.len());
    for it in &items {
        println!("  {}", it);
    }
    Ok(())
}

fn cmd_poc_export_index(a: &Args) -> Result<(), String> {
    let conn = poc::connect()?;
    match a.get("out") {
        Some(out) => {
            let path = std::path::PathBuf::from(out);
            let doc = rtis_kit::export::export_index_to_path(&conn, &path)?;
            if a.has("json") {
                emit_json(&doc);
            } else {
                println!(
                    "已导出 {} 行 -> {}",
                    doc.get("row_count")
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "?".to_string()),
                    path.display()
                );
            }
        }
        None => {
            let doc = rtis_kit::export::export_index(&conn)?;
            emit_json(&doc);
        }
    }
    Ok(())
}

fn cmd_kb_stats(a: &Args) -> Result<(), String> {
    let st = poc::kb_stats()?;
    if a.has("json") {
        emit_json(&st);
        return Ok(());
    }
    let bytes = st.get("db_bytes").and_then(|v| v.as_f64()).unwrap_or(0.0);
    println!("知识库: {}  ({:.1} MB)", s_of(&st, "db"), bytes / 1048576.0);
    let chars = st
        .get("content_chars")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    println!(
        "总数 {}  POC —— 已验证 {}，未验证 {}，正文 {:.1} M 字符，有落盘文件 {}",
        s_of(&st, "total"),
        s_of(&st, "verified"),
        s_of(&st, "unverified"),
        chars / 1048576.0,
        s_of(&st, "with_file")
    );
    println!("最近更新: {}", s_of(&st, "last_updated"));
    for (title, key) in [
        ("category", "by_category"),
        ("kind", "by_kind"),
        ("source", "by_source"),
        ("severity", "by_severity"),
    ] {
        let mut parts = Vec::new();
        if let Some(Value::Object(m)) = st.get(key) {
            for (k, v) in m {
                parts.push(format!("{k}={v}"));
            }
        }
        println!("\n[{title}] {}", parts.join("  "));
    }
    if let Some(Value::Array(engs)) = st.get("engagements") {
        if !engs.is_empty() {
            println!(
                "\n[靶标] {} 个（资产/漏洞/链路/得分在各自 assets.db）",
                engs.len()
            );
            let rows: Vec<Vec<String>> = engs
                .iter()
                .map(|e| {
                    vec![
                        s_of(e, "slug"),
                        dash(&s_of(e, "assets")),
                        dash(&s_of(e, "vulns")),
                        dash(&s_of(e, "steps")),
                        dash(&s_of(e, "hits")),
                        dash(&s_of(e, "score")),
                    ]
                })
                .collect();
            println!(
                "{}",
                table(
                    &["slug", "资产", "漏洞", "步骤", "得分命中", "得分"],
                    &rows,
                    &[58, 6, 6, 6, 8, 8]
                )
            );
        }
    }
    println!(
        "\n[skill] {} 个  {}",
        st.get("skills")
            .map(|s| s_of(s, "count"))
            .unwrap_or_default(),
        st.get("skills").map(|s| s_of(s, "dir")).unwrap_or_default()
    );
    Ok(())
}

fn cmd_skill_list(a: &Args) -> Result<(), String> {
    let role = a.get("role");
    let items = skill::list_skills(role.as_deref());
    if a.has("json") {
        emit_json(&json!({
            "count": items.len(),
            "role": role.clone().unwrap_or_else(|| "*".into()),
            "skills": items,
        }));
        return Ok(());
    }
    let rows: Vec<Vec<String>> = items
        .iter()
        .map(|s| {
            vec![
                s_of(s, "name"),
                dash(&s_of(s, "role")),
                if s.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false) {
                    "on".into()
                } else {
                    "off".into()
                },
                s_of(s, "description"),
            ]
        })
        .collect();
    println!(
        "{}",
        table(
            &["name", "role", "en", "description"],
            &rows,
            &[34, 12, 3, 76]
        )
    );
    let suffix = match &role {
        Some(r) if !r.is_empty() => format!("（role={r}）"),
        _ => String::new(),
    };
    println!("\n共 {} 个 skill{}", items.len(), suffix);
    Ok(())
}

fn cmd_skill_get(a: &Args) -> Result<(), String> {
    // pos 是 ["skill","get",NAME]，第三个才是名字
    let name = a.pos.get(2).ok_or("skill get 需要 NAME")?.clone();
    let d = skill::get_skill(&name).ok_or_else(|| format!("未找到 skill: {name}"))?;
    if a.has("json") {
        emit_json(&d);
        return Ok(());
    }
    println!(
        "# {}  (role={}, {}B)",
        s_of(&d, "name"),
        dash(&s_of(&d, "role")),
        s_of(&d, "bytes")
    );
    println!("path={}", s_of(&d, "path"));
    println!("\n{}", s_of(&d, "body"));
    Ok(())
}

// ─────────────────────────────────────────────────────────── MCP

fn schema(props: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": props,
        "required": required,
        "additionalProperties": false,
    })
}

fn tools() -> Value {
    let p_str = json!({"type": "string"});
    let p_int = json!({"type": "integer"});
    let p_bool = json!({"type": "boolean"});
    let mut t = Vec::new();

    t.push(json!({
        "name": "redteam_poc_search",
        "description": "【渗透任务的第一步：动手前必须调用】检索本地 POC 知识库 —— 14,649 条 POC/EXP + 14,133 个 nuclei 模板的全文索引，其中 84 条已在真实目标上验证通过。凡涉及：Nday/1day 利用、组件漏洞（Shiro/Weblogic/Spring/泛微/致远/Nacos/Struts2…）、Web 打点、SQLi、未授权访问、文件上传、反序列化、提权、内网横向、隧道、免杀 —— 先按组件名、CVE 号或漏洞类别搜一次。命中就用 redteam_poc_get 取全文照着做；禁止不看库就手写 POC，禁止凭印象说某版本存在某个 CVE。返回空才转去互联网搜索。",
        "inputSchema": schema(json!({
            "q": {"type": "string", "description": "关键词：组件+版本、漏洞名、正文特征串"},
            "cve": {"type": "string", "description": "CVE / CNVD 编号"},
            "component": {"type": "string", "description": "组件/产品名，如 Shiro、Weblogic"},
            "category": {"type": "string", "description": "rce|deserialization|file-upload|sqli|unauthorized|auth-bypass|weak-password|ssrf|xxe|path-traversal|info-leak|privesc|tunnel|other"},
            "kind": {"type": "string", "description": "poc|exp|script|template|payload"},
            "verified": {"type": "boolean", "description": "只看实测验证过的"},
            "engagement": {"type": "string", "description": "按来源靶标过滤"},
            "asset": {"type": "string", "description": "按发现资产过滤（IP/域名/URL 片段）"},
            "limit": {"type": "integer", "description": "返回条数，默认 20，上限 200"}
        }), &[]),
    }));

    t.push(json!({
        "name": "redteam_poc_get",
        "description": "【search 命中后必须紧接着调用】取一条 POC/EXP 的完整正文、用法命令、验证记录与落盘路径。只看到 search 结果里的标题就去手写脚本，等于没用上知识库 —— 正文里通常写着该目标需要的参数、绕过细节和坑。",
        "inputSchema": schema(json!({
            "id": {"type": "integer", "description": "知识库条目 id"},
            "code": {"type": "string", "description": "稳定标识 code（与 id 二选一）"}
        }), &[]),
    }));

    t.push(json!({
        "name": "redteam_poc_add",
        "description": "【在目标上打出效果后回填】把通用可复用的 POC/EXP 写入知识库（同名 code 合并刷新）。必须填 engagement（哪个靶标）+ asset_target（哪台资产）+ verified/verified_note（什么回显证明了它有效）。没打通的、只是试过的脚本不要写进来。正文落盘到 pocs/<code>/<filename> 并自动回填 path。",
        "inputSchema": schema(json!({
            "title": {"type": "string", "description": "标题（必填）"},
            "code": {"type": "string", "description": "稳定标识，缺省由 title 生成"},
            "kind": {"type": "string", "description": "poc|exp|script|template|payload"},
            "category": {"type": "string", "description": "归类"},
            "cve": {"type": "string"}, "component": {"type": "string"},
            "versions": {"type": "string"}, "severity": {"type": "string"},
            "language": {"type": "string", "description": "python|go|java|bash|http|nuclei|js|php"},
            "source": {"type": "string", "description": "web|self|manual|nuclei-template"},
            "source_url": {"type": "string"}, "description": {"type": "string"},
            "usage": {"type": "string"}, "content": {"type": "string"},
            "path": {"type": "string"}, "verified": {"type": "boolean"},
            "verified_note": {"type": "string"},
            "engagement": {"type": "string", "description": "来源靶标（id 或名称）"},
            "asset_target": {"type": "string"}, "tags": {"type": "string"},
            "found_by_agent": {"type": "string"}, "created_by": {"type": "string"}
        }), &["title"]),
    }));

    t.push(json!({
        "name": "redteam_poc_use",
        "description": "【用库里的 POC 打了目标就记一次】hit_count+1 并记录用在哪个目标，复用次数高的条目会被排到前面，供后续任务优先选用。",
        "inputSchema": schema(json!({
            "id": p_int.clone(), "code": p_str.clone(),
            "used_on": {"type": "string", "description": "用在哪：靶标名 / 目标 IP / URL"}
        }), &["used_on"]),
    }));

    t.push(json!({
        "name": "redteam_poc_update",
        "description": "【验证通过后必须回来置 verified=true】更新知识库条目：补验证结论与证据、修正影响版本/严重级/标签、补正文。没置 verified 的条目后续不会被优先复用。",
        "inputSchema": schema(json!({
            "id": p_int.clone(), "code": p_str.clone(),
            "verified": p_bool.clone(),
            "verified_note": {"type": "string", "description": "验证证据：哪台目标、什么回显"},
            "severity": p_str.clone(), "tags": p_str.clone(), "description": p_str.clone(),
            "usage": p_str.clone(), "content": p_str.clone(),
            "versions": p_str.clone(), "component": p_str.clone(), "cve": p_str.clone()
        }), &[]),
    }));

    t.push(json!({
        "name": "redteam_kb_stats",
        "description": "知识库概览：总数、已验证数、按 category/kind/source 分布、各靶标事实库规模。不确定库里有什么可先看一眼，再决定搜什么。",
        "inputSchema": schema(json!({}), &[]),
    }));

    t.push(json!({
        "name": "redteam_skill_list",
        "description": "列出本机 skill 库（125 个），可按角色过滤。",
        "inputSchema": schema(json!({
            "role": {"type": "string", "description": "plan|recon|assess|vuln-scan|exploit|internal"}
        }), &[]),
    }));

    Value::Array(t)
}

fn tool_call(name: &str, argv: &Map<String, Value>) -> Result<Value, String> {
    let g = |k: &str| argv.get(k).cloned();
    match name {
        "redteam_poc_search" => {
            let sq = poc::SearchQuery {
                q: g("q").and_then(|v| v.as_str().map(|s| s.to_string())),
                cve: g("cve").and_then(|v| v.as_str().map(|s| s.to_string())),
                component: g("component").and_then(|v| v.as_str().map(|s| s.to_string())),
                category: g("category").and_then(|v| v.as_str().map(|s| s.to_string())),
                kind: g("kind").and_then(|v| v.as_str().map(|s| s.to_string())),
                verified: g("verified")
                    .map(|v| poc::truthy(Some(&v)) == 1)
                    .unwrap_or(false),
                engagement: g("engagement").and_then(|v| v.as_str().map(|s| s.to_string())),
                asset: g("asset").and_then(|v| v.as_str().map(|s| s.to_string())),
                limit: g("limit"),
                with_content: false,
            };
            let rows = poc::search_pocs(&sq)?;
            Ok(json!({"count": rows.len(), "results": rows}))
        }
        "redteam_poc_get" => {
            let d = poc::get_poc(
                g("id").and_then(|v| v.as_i64()),
                g("code")
                    .and_then(|v| v.as_str().map(|s| s.to_string()))
                    .as_deref(),
            )?;
            if d.is_empty() {
                return Err("未找到该 POC".into());
            }
            Ok(Value::Object(d))
        }
        "redteam_poc_add" => {
            let mut data = argv.clone();
            if data.contains_key("engagement") {
                let eng = data.remove("engagement");
                let (eid, ename) = poc::split_engagement(eng.as_ref());
                if let Some(v) = eid {
                    data.insert("engagement_id".into(), json!(v));
                }
                if let Some(v) = ename {
                    data.insert("engagement_name".into(), json!(v));
                }
            }
            Ok(Value::Object(poc::add_poc(&data)?))
        }
        "redteam_poc_use" => {
            let used_on = g("used_on")
                .and_then(|v| v.as_str().map(|s| s.to_string()))
                .unwrap_or_default();
            let res = poc::use_poc(
                g("id").and_then(|v| v.as_i64()),
                g("code")
                    .and_then(|v| v.as_str().map(|s| s.to_string()))
                    .as_deref(),
                &used_on,
            )?;
            if res.is_empty() {
                return Err("未找到该 POC".into());
            }
            Ok(Value::Object(res))
        }
        "redteam_poc_update" => {
            let mut fields = Map::new();
            for k in [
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
            ] {
                if let Some(v) = argv.get(k) {
                    fields.insert(k.to_string(), v.clone());
                }
            }
            let res = poc::update_poc(
                g("id").and_then(|v| v.as_i64()),
                g("code")
                    .and_then(|v| v.as_str().map(|s| s.to_string()))
                    .as_deref(),
                &fields,
            )?;
            if res.is_empty() {
                return Err("未找到该 POC".into());
            }
            Ok(Value::Object(res))
        }
        "redteam_kb_stats" => poc::kb_stats(),
        "redteam_skill_list" => {
            let role = g("role").and_then(|v| v.as_str().map(|s| s.to_string()));
            let items = skill::list_skills(role.as_deref());
            Ok(json!({
                "count": items.len(),
                "role": role.unwrap_or_else(|| "*".into()),
                "skills": items,
            }))
        }
        other => Err(format!("未知工具: {other}")),
    }
}

fn send(v: &Value) {
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{}", serde_json::to_string(v).unwrap_or_default());
    let _ = out.flush();
}

fn ok(mid: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": mid, "result": result})
}

fn err(mid: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": mid, "error": {"code": code, "message": message}})
}

/// stdio MCP：NDJSON，一行一帧；stdin EOF 退出；stdout 只有协议帧。
fn cmd_mcp() -> Result<(), String> {
    log(&format!(
        "rt mcp: {SERVER_NAME} v{VERSION} ready (kb={})",
        rtis_kit::paths::kb_path().display()
    ));
    let stdin = std::io::stdin();
    for raw in stdin.lock().lines() {
        let Ok(line) = raw else { break };
        let line = line.trim().to_string();
        if line.is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                send(&err(&Value::Null, -32700, &format!("Parse error: {e}")));
                continue;
            }
        };
        if !msg.is_object() {
            send(&err(&Value::Null, -32600, "Invalid Request"));
            continue;
        }
        let mid = msg.get("id").cloned().unwrap_or(Value::Null);
        let method = msg
            .get("method")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let params = msg.get("params").cloned().unwrap_or(json!({}));

        if mid.is_null() && method.starts_with("notifications/") {
            continue;
        }
        if method == "notifications/initialized" {
            continue;
        }

        match method.as_str() {
            "initialize" => send(&ok(
                &mid,
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": SERVER_NAME, "version": VERSION},
                }),
            )),
            "tools/list" => send(&ok(&mid, json!({"tools": tools()}))),
            "tools/call" => {
                let tname = params
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let targs: Map<String, Value> = params
                    .get("arguments")
                    .and_then(|v| v.as_object())
                    .cloned()
                    .unwrap_or_default();
                match tool_call(&tname, &targs) {
                    Ok(payload) => send(&ok(
                        &mid,
                        json!({
                            "content": [{"type": "text", "text": rtis_search::util::py_json(&payload)}],
                            "isError": false,
                        }),
                    )),
                    Err(e) => send(&ok(
                        &mid,
                        json!({
                            "content": [{"type": "text", "text": format!("ERROR: {e}")}],
                            "isError": true,
                        }),
                    )),
                }
            }
            "ping" => send(&ok(&mid, json!({}))),
            "resources/list" => send(&ok(&mid, json!({"resources": []}))),
            "prompts/list" => send(&ok(&mid, json!({"prompts": []}))),
            other => {
                if !mid.is_null() {
                    send(&err(&mid, -32601, &format!("Method not found: {other}")));
                }
            }
        }
    }
    log("rt mcp: stdin closed, bye");
    Ok(())
}

fn usage() -> String {
    "rt：红队知识库引擎（CLI 与 stdio MCP 双模）

用法:
  rt poc search  [--q V] [--cve V] [--component V] [--category V] [--kind V]
                 [--verified] [--engagement V] [--asset V] [--limit N] [--json]
  rt poc get     [--id N] [--code V] [--json]
  rt poc add     (--json-file F | --stdin) [--engagement V] [--json]
  rt poc use     [--id N] [--code V] --on TARGET [--json]
  rt poc update  [--id N] [--code V] [--verified] [--unverified] [--note T]
                 [--severity V] [--tags V] [--description V] [--usage V]
                 [--content-file F] [--json]
  rt poc delete  (--id N | --code V) --reason T [--json]
                 硬删除一条（连带 fts/v2/k_meta/k_negative/k_relation；正文文件不删）
  rt poc merge   (--id N | --code V) --drop ID_OR_CODE[,ID_OR_CODE...] [--note T] [--json]
                 把 --drop 指定的条目并入 keep，迁移引用后删除被并行
  rt poc negative [--target V] [--id N | --code V] --conclusion T
                 [--evidence V] [--stop V] [--not-applicable V] [--json]
                 写一条反知识（目标+结论+实测回显），没有现成条目时建「反知识：<target>」容器
  rt poc dedup-scan [--threshold 0.25] [--limit 200] [--write] [--json]
                 存量重复扫描：只出候选清单/审查队列，不自动合并（--write 才入队）
  rt poc dedup-queue [--status pending] [--limit 100] [--json]
                 查看去重审查队列（k_dedup_queue）
  rt poc export-index [--out F] [--json]
                 导出中性检索投影（元数据 only，不含正文），供内核构建索引
  rt kb stats    [--json]
  rt skill list  [--role V] [--json]
  rt skill get   NAME [--json]
  rt mcp"
        .to_string()
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let a = Args::parse(&argv);

    if a.has("version") || argv.iter().any(|x| x == "--version") {
        println!("rt {VERSION}");
        return ExitCode::SUCCESS;
    }
    if argv.is_empty() {
        println!("{}", usage());
        return ExitCode::SUCCESS;
    }

    let pos: Vec<String> = a.pos.clone();
    let head = pos.first().cloned().unwrap_or_default();
    let sub = pos.get(1).cloned().unwrap_or_default();

    let result: Result<(), String> = match (head.as_str(), sub.as_str()) {
        ("poc", "search") => cmd_poc_search(&a),
        ("poc", "get") => cmd_poc_get(&a),
        ("poc", "add") => cmd_poc_add(&a),
        ("poc", "use") => cmd_poc_use(&a),
        ("poc", "update") => cmd_poc_update(&a),
        ("poc", "delete") => cmd_poc_delete(&a),
        ("poc", "merge") => cmd_poc_merge(&a),
        ("poc", "negative") => cmd_poc_negative(&a),
        ("poc", "dedup-scan") => cmd_poc_dedup_scan(&a),
        ("poc", "dedup-queue") => cmd_poc_dedup_queue(&a),
        ("poc", "export-index") => cmd_poc_export_index(&a),
        ("kb", "stats") => cmd_kb_stats(&a),
        ("skill", "list") => cmd_skill_list(&a),
        ("skill", "get") => cmd_skill_get(&a),
        ("mcp", _) => cmd_mcp(),
        _ => {
            println!("{}", usage());
            return ExitCode::SUCCESS;
        }
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            // 原 `die()`：走 stderr + exit 2
            eprintln!("rt: {msg}");
            ExitCode::from(2)
        }
    }
}
