//! `rtis-search` 命令行：与 `integrations/rtis/rtis_kb.mjs` 同协议（stdin JSON → stdout JSON）。
//!
//! 存在的理由：检索核心已用 jieba + FTS5 bm25 重写，而调用方（MCP 服务、bench、
//! Python 侧）跑在别的运行时里。CLI 是跨语言唯一稳定的边界——比给 node 加 napi
//! 绑定简单，也比在每种语言里各写一遍打分可靠。
//!
//! 协议对齐 `rtis_kb.mjs`，因此可以直接换掉它而不改调用方：
//!
//! ```text
//! {"cmd":"search","q":"图片上传","limit":5}
//! {"cmd":"rebuild"}
//! {"cmd":"stats"}
//! {"cmd":"explain","q":"图片上传"}      # 只看组划分，不检索
//! {"cmd":"rebuild"}                     # 重建 poc_fts_v2（写完库/改分词后跑）
//! {"cmd":"embed"}                       # 语义层：增量嵌入 poc → poc_embedding（--force 全量）
//! {"cmd":"backfill","dry":true}         # P0-1：补 k_meta（dry 只统计）
//! {"cmd":"sync","id":900083}            # P0-1：单条同步（rt.py 写完 poc 后回调这条）
//! {"cmd":"gaps"}                        # P2-7：扫「有反知识语义但无 k_negative」的缺口
//! {"cmd":"propose","run":"run-xxx"}     # P2-7：把缺口写成 k_proposal（幂等）
//! {"cmd":"proposals","status":"pending"}# P2-7：待复核清单
//! {"cmd":"review","id":"KP-2026-900074","decision":"approve","reviewer":"架构师","note":"…"}
//! ```
//!
//! `search` 默认走**分组融合排序**（`ranking::search_groups`）；`legacy:true` 退回
//! 单条 bm25（`search_index`），仅用于对照基线——它在负样本上会返回无关条目。
//!
//! 语义检索：`poc_embedding` 表有数据时，`search` 默认把 BM25 分组结果与语义
//! top-N 用 RRF 融合（`hybrid:false` 可关）；`rerank:true` 再调重排 worker。

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use rtis_search::{rebuild_index, search_groups, search_index, SearchConfig, Synonyms, FTS_TABLE};
use rusqlite::Connection;
use serde_json::{json, Value};

fn main() {
    let mut args = std::env::args().skip(1);
    let kb: PathBuf = match args.next() {
        Some(p) => PathBuf::from(p),
        None => {
            eprintln!("用法: rtis-search <knowledge.db>   （请求从 stdin 读 JSON）");
            std::process::exit(2);
        }
    };
    let readonly = std::env::var("RTIS_SEARCH_READONLY").ok().as_deref() == Some("1");

    let mut buf = String::new();
    if let Err(e) = std::io::stdin().read_to_string(&mut buf) {
        emit(&json!({ "ok": false, "error": format!("读取 stdin 失败: {e}") }));
        std::process::exit(1);
    }

    let req: Value = match serde_json::from_str(buf.trim()) {
        Ok(v) => v,
        Err(e) => {
            emit(&json!({ "ok": false, "error": format!("请求不是合法 JSON: {e}") }));
            std::process::exit(1);
        }
    };

    // rebuild / embed 需要写库；其余命令只读。用错模式会让只读副本上的 rebuild 静默失败。
    let writes = matches!(
        req["cmd"].as_str(),
        Some("rebuild") | Some("embed") | Some("source-sync")
    );
    let conn = if readonly && !writes {
        Connection::open_with_flags(&kb, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
    } else {
        Connection::open(&kb)
    };
    let conn = match conn {
        Ok(c) => c,
        Err(e) => {
            emit(&json!({ "ok": false, "error": format!("打开 {} 失败: {e}", kb.display()) }));
            std::process::exit(1);
        }
    };

    let out = match req["cmd"].as_str().unwrap_or("") {
        "search" => cmd_search(&conn, &req, &kb),
        "gaps" => cmd_gaps(&conn),
        "propose" => cmd_propose(&conn, &req),
        "proposals" => cmd_proposals(&conn, &req),
        "review" => cmd_review(&conn, &req),
        "backfill" => cmd_backfill(&conn, &req),
        "sync" => cmd_sync(&conn, &req),
        "rebuild" => cmd_rebuild(&conn),
        "embed" => cmd_embed(&conn, &req, &kb),
        "stats" => cmd_stats(&conn),
        "sources" => cmd_sources(&conn, &req),
        "source-sync" => cmd_source_sync(&conn, &req),
        "explain" => {
            let q = req["q"].as_str().unwrap_or("");
            let syn = load_synonyms(&kb);
            let groups: Vec<Value> = rtis_search::explain_groups(q, &syn)
                .into_iter()
                .map(|(name, phrases)| json!({ "name": name, "phrases": phrases }))
                .collect();
            json!({
                "ok": true,
                "q": q,
                "terms": rtis_search::query_terms(q),
                "groups": groups,
            })
        }
        other => json!({ "ok": false, "error": format!("未知 cmd: {other:?}") }),
    };
    emit(&out);
}

fn cmd_search(conn: &Connection, req: &Value, kb: &Path) -> Value {
    let q = req["q"].as_str().unwrap_or("");
    // limit=0 只求分词结果（bench 与排障用），不进检索
    let limit = req["limit"].as_u64().unwrap_or(10) as usize;
    if limit == 0 {
        return json!({
            "ok": true,
            "q": q,
            "terms": rtis_search::query_terms(q),
            "total": 0,
            "items": [],
        });
    }
    if req["legacy"].as_bool().unwrap_or(false) {
        return cmd_search_legacy(conn, q, limit);
    }
    cmd_search_grouped(conn, req, q, limit, kb)
}

/// 分组融合排序（生产路径）。
fn cmd_search_grouped(conn: &Connection, req: &Value, q: &str, limit: usize, kb: &Path) -> Value {
    let syn = load_synonyms(kb);
    let cfg = SearchConfig {
        limit,
        per_group_limit: req["per_group_limit"]
            .as_u64()
            .map(|v| v as usize)
            .unwrap_or(rtis_search::ranking::DEFAULT_PER_GROUP_LIMIT),
        min_should_match: req["min_should_match"]
            .as_f64()
            .unwrap_or(rtis_search::ranking::DEFAULT_MIN_SHOULD_MATCH),
        max_weight: req["max_weight"]
            .as_f64()
            .unwrap_or(rtis_search::ranking::DEFAULT_MAX_WEIGHT),
        title_bonus: req["title_bonus"]
            .as_f64()
            .unwrap_or(rtis_search::ranking::DEFAULT_TITLE_BONUS),
    };
    let bm25_hits = match search_groups(conn, q, &syn, &cfg) {
        Ok(hits) => hits,
        Err(e) => return json!({ "ok": false, "error": format!("检索失败: {e}") }),
    };
    let terms = rtis_search::query_terms(q);
    let group_names: Vec<String> = rtis_search::explain_groups(q, &syn)
        .into_iter()
        .map(|(n, _)| n)
        .collect();

    let hybrid = req["hybrid"].as_bool().unwrap_or(true) && !q.trim().is_empty();
    let mut mode = "grouped".to_string();
    let mut items = grouped_items(&bm25_hits);
    let mut semantic_info: Value = Value::Null;

    if hybrid {
        let has_vectors = rtis_search::semantic::embedding_status(conn)
            .ok()
            .flatten()
            .map(|(count, model)| count > 0 && !model.is_empty())
            .unwrap_or(false);
        if !has_vectors {
            semantic_info = json!({ "status": "not_built" });
        } else {
            let min_score = req["min_score"]
                .as_f64()
                .map(|v| v as f32)
                .unwrap_or(rtis_search::semantic::DEFAULT_MIN_SEMANTIC_SCORE);
            let sem_limit = req["semantic_limit"]
                .as_u64()
                .map(|v| v as usize)
                .unwrap_or((limit.max(20)) * 2);
            match rtis_search::semantic::embed_query_at(Some(kb), q) {
                Ok((query_vec, meta)) => {
                    match rtis_search::semantic::semantic_scores(
                        conn,
                        &query_vec,
                        &meta.model,
                        sem_limit,
                        min_score,
                    ) {
                        Ok(sem_hits) => {
                            let mut fused =
                                rtis_search::semantic::rrf_fuse(&bm25_hits, &sem_hits, limit);
                            // P2-1：k_event 反馈在多路融合后同样乘一次（同层温和调整）。
                            let fids: Vec<i64> = fused.iter().map(|f| f.poc_id).collect();
                            if let Ok(mults) = rtis_search::feedback::event_multipliers(conn, &fids)
                            {
                                for f in fused.iter_mut() {
                                    if let Some(m) = mults.get(&f.poc_id) {
                                        f.rrf_score *= *m as f32;
                                    }
                                }
                                fused.sort_by(|a, b| {
                                    b.rrf_score
                                        .partial_cmp(&a.rrf_score)
                                        .unwrap_or(std::cmp::Ordering::Equal)
                                        .then(a.poc_id.cmp(&b.poc_id))
                                });
                                fused.truncate(limit);
                            }
                            items = fused.iter().map(hybrid_item_json).collect();
                            mode = "hybrid".to_string();
                            semantic_info = json!({
                                "model": meta.model,
                                "dim": meta.dim,
                                "backend": meta.backend,
                                "candidates": sem_hits.len(),
                            });
                        }
                        Err(e) => {
                            semantic_info = json!({ "status": "unavailable", "error": format!("语义打分失败: {e}") });
                        }
                    }
                }
                Err(e) => {
                    semantic_info = json!({ "status": "unavailable", "error": e });
                }
            }
        }
    }

    let mut rerank_info: Value = Value::Null;
    if req["rerank"].as_bool().unwrap_or(false) && !items.is_empty() {
        match rerank_items(conn, kb, q, &mut items, limit) {
            Ok(count) => {
                mode = format!("{mode}+rerank");
                rerank_info = json!({ "status": "applied", "candidates": count });
            }
            Err(e) => {
                rerank_info = json!({ "status": "unavailable", "error": e });
            }
        }
    }

    json!({
        "ok": true,
        "q": q,
        "mode": mode,
        "terms": terms,
        "groups": group_names,
        "total": items.len(),
        "items": items,
        "semantic": semantic_info,
        "rerank": rerank_info,
    })
}

fn grouped_items(hits: &[rtis_search::RankedHit]) -> Vec<Value> {
    hits.iter()
        .map(|h| {
            json!({
                "id": h.poc_id,
                "score": round(h.score, 4),
                "coverage": round(h.coverage, 2),
                "title_coverage": round(h.title_coverage, 2),
                "groups": h.matched_groups,
                "source": "bm25",
            })
        })
        .collect()
}

fn hybrid_item_json(it: &rtis_search::semantic::HybridItem) -> Value {
    let coverage = it
        .bm25
        .as_ref()
        .map(|h| round(h.coverage, 2))
        .unwrap_or(0.0);
    let title_coverage = it
        .bm25
        .as_ref()
        .map(|h| round(h.title_coverage, 2))
        .unwrap_or(0.0);
    let groups = it
        .bm25
        .as_ref()
        .map(|h| h.matched_groups.clone())
        .unwrap_or_default();
    let source = match (&it.bm25, it.semantic_score) {
        (Some(_), Some(_)) => "both",
        (Some(_), None) => "bm25",
        _ => "semantic",
    };
    let mut obj = json!({
        "id": it.poc_id,
        "score": round(it.rrf_score as f64, 4),
        "rrf_score": round(it.rrf_score as f64, 4),
        "coverage": coverage,
        "title_coverage": title_coverage,
        "groups": groups,
        "source": source,
        "bm25_rank": it.bm25_rank,
        "semantic_rank": it.semantic_rank,
        "semantic_score": it.semantic_score.map(|s| round(s as f64, 4)),
    });
    if let Some(bm25) = &it.bm25 {
        obj["bm25_score"] = json!(round(bm25.score, 4));
    }
    obj
}

/// 可选重排：取头部候选（最多 64 条）调 rerank worker，按重排分降序重排头部。
fn rerank_items(
    conn: &Connection,
    kb: &Path,
    q: &str,
    items: &mut Vec<Value>,
    limit: usize,
) -> Result<usize, String> {
    let candidate_count = items.len().min(limit.saturating_mul(2).max(20)).min(64);
    if candidate_count == 0 {
        return Ok(0);
    }
    let mut all = std::mem::take(items);
    let tail = all.split_off(candidate_count);
    let mut pairs: Vec<(String, String)> = Vec::with_capacity(all.len());
    for item in &all {
        let id = match item["id"].as_i64() {
            Some(id) => id,
            None => continue,
        };
        let text: String = conn
            .query_row(
                "SELECT COALESCE(title,'') || char(10) || COALESCE(description,'') || char(10) || \
                        COALESCE(substr(content, 1, 2000), '') FROM poc WHERE id = ?1",
                rusqlite::params![id],
                |r| r.get(0),
            )
            .unwrap_or_default();
        pairs.push((id.to_string(), text));
    }
    let scores = rtis_search::semantic::rerank_at(Some(kb), q, &pairs)?;
    if scores.is_empty() {
        *items = all;
        items.extend(tail);
        return Err("rerank worker 未返回分数".to_string());
    }
    let max_score = scores.values().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut head: Vec<(f32, usize, Value)> = all
        .into_iter()
        .enumerate()
        .map(|(idx, mut item)| {
            let key = item["id"]
                .as_i64()
                .map(|v| v.to_string())
                .unwrap_or_default();
            let score = scores.get(&key).copied().unwrap_or(max_score.min(0.0));
            item["rerank_score"] = json!(round(score as f64, 4));
            (score, idx, item)
        })
        .collect();
    head.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    *items = head.into_iter().map(|(_, _, item)| item).collect();
    items.extend(tail);
    Ok(candidate_count)
}

/// 语义层回填/更新。
fn cmd_embed(conn: &Connection, req: &Value, kb: &Path) -> Value {
    let force = req["force"].as_bool().unwrap_or(false);
    let limit = req["limit"].as_u64().map(|v| v as usize);
    match rtis_search::semantic::embed_all(conn, Some(kb), force, limit) {
        Ok(summary) => {
            let mut obj = serde_json::to_value(&summary).unwrap_or_else(|_| json!({}));
            obj["ok"] = json!(true);
            obj
        }
        Err(e) => json!({ "ok": false, "error": format!("嵌入失败: {e}") }),
    }
}

/// 单条同步（P0-1）。`rt.py` 写完/改完一条 `poc` 后调这一条，让 k_meta 跟着走。
///
/// 为什么由 Rust 做而不是 Python：两份实现必然分叉，而分叉的表现是「SQLite 里
/// 看着都对，只是某天开始新条目查不到」。Python 侧只保留调用，不再计算。
fn cmd_sync(conn: &Connection, req: &Value) -> Value {
    let id = match req["id"].as_i64() {
        Some(v) if v > 0 => v,
        _ => return json!({ "ok": false, "error": "sync 需要正整数 id" }),
    };
    rtis_search::kmeta::sync_one(conn, id)
}

/// P0-1 回填：把「应进知识层但还没 k_meta」的 poc 补齐。
///
/// 口径：只补 `kind in (rule|method|case|playbook|skill)`。nuclei 模板（14000+）
/// 与 script/poc/exp 一律不进 —— 知识层的 `type=` 过滤要能表达「这是方法论还是样本」，
/// 把样本灌进去等于把过滤条件废掉。
fn cmd_backfill(conn: &Connection, req: &Value) -> Value {
    let dry = req["dry"].as_bool().unwrap_or(false);
    match rtis_search::backfill(conn, dry) {
        Ok((total, written, skipped)) => json!({
            "ok": true,
            "dry": dry,
            "scanned": total,
            "written": written,
            "skipped": skipped,
            "next": if dry { "确认数字后去掉 dry 再跑一次才会真正写库" } else { "已写入；用 type= 过滤检索验证能被命中" },
        }),
        Err(e) => json!({ "ok": false, "error": format!("回填失败: {e}") }),
    }
}

/// 当前时间（UTC，秒级 ISO8601）。只依赖 libc 的 `date` 不引入 chrono——
/// 治理闭环只需要一个可排序的时间戳字符串，不值得为它加一个日期库。
fn now_iso() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // 用 POSIX 算法把秒数折成 Y-M-D H:M:S，避开时区数据库。
    let (mut days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    let mut year = 1970i64;
    loop {
        let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
        let yd = if leap { 366 } else { 365 };
        if days < yd {
            break;
        }
        days -= yd;
        year += 1;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let mdays = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut month = 1usize;
    for (i, d) in mdays.iter().enumerate() {
        if days < *d {
            month = i + 1;
            break;
        }
        days -= *d;
    }
    let (h, mi, se) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        year,
        month,
        days + 1,
        h,
        mi,
        se
    )
}

/// 扫缺口（只读）。`--json` 之外还给人一条可直接照做的下一步。
fn cmd_gaps(conn: &Connection) -> Value {
    match rtis_search::scan_gaps(conn) {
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
            json!({
                "ok": true,
                "gap_count": items.len(),
                "pending_proposal_count": gaps.iter().filter(|g| g.has_open_proposal).count(),
                "items": items,
                "next": if items.is_empty() { "无缺口" } else { "运行 propose 把缺口写成待复核提议" },
            })
        }
        Err(e) => json!({ "ok": false, "error": format!("扫描失败: {e}") }),
    }
}

/// 把缺口写成 k_proposal（pending）。幂等：重复跑只会补新的缺口。
fn cmd_propose(conn: &Connection, req: &Value) -> Value {
    let run = req["run"].as_str().unwrap_or("governance-scan").to_string();
    let now = now_iso();
    match rtis_search::propose(conn, &run, &now) {
        Ok((created, skipped)) => json!({
            "ok": true,
            "run": run,
            "created": created,
            "skipped": skipped,
            "at": now,
            "next": "用 proposals status=pending 复核；review 时 decision=approve 才会落 k_negative",
        }),
        Err(e) => json!({ "ok": false, "error": format!("写入提议失败: {e}") }),
    }
}

fn cmd_proposals(conn: &Connection, req: &Value) -> Value {
    let status = req["status"].as_str().unwrap_or("pending");
    let limit = req["limit"].as_u64().unwrap_or(50) as usize;
    match rtis_search::list_proposals(conn, status, limit) {
        Ok(items) => json!({
            "ok": true,
            "status": status,
            "count": items.len(),
            "items": items,
        }),
        Err(e) => json!({ "ok": false, "error": format!("读取提议失败: {e}") }),
    }
}

/// 复核一条提议。`decision` 拼错会走 Err 而不是静默改状态——
/// 「批了但没落库」必须表现成失败，不能表现成成功。
fn cmd_review(conn: &Connection, req: &Value) -> Value {
    let id = req["id"].as_str().unwrap_or("");
    if id.is_empty() {
        return json!({ "ok": false, "error": "review 需要 id（k_proposal.id）" });
    }
    let decision = req["decision"].as_str().unwrap_or("");
    let reviewer = req["reviewer"].as_str().unwrap_or("未署名");
    let note = req["note"].as_str().unwrap_or("");
    let now = now_iso();
    match rtis_search::review(conn, id, decision, reviewer, note, &now) {
        Ok(o) => json!({
            "ok": true,
            "id": o.id,
            "status": o.status,
            "negative_written": o.negative_written,
            "knowledge_id": o.knowledge_id,
            "at": now,
        }),
        Err(e) => json!({ "ok": false, "error": format!("复核失败: {e}") }),
    }
}

/// 同义词表：`RTIS_SYNONYMS` 指定，缺省取二进制同目录 / 仓库内 `integrations/rtis/synonyms.json`。
/// 同义词表定位。顺序：环境变量 → 知识库同目录 → 二进制同目录 → 仓库相对路径。
///
/// 「知识库同目录」排第二是有原因的：这个二进制被多处调用（bridge 的 execFileSync、
/// bench、手工 CLI），**各自 cwd 不同**；只有 knowledge.db 的路径是每次调用都必然正确的
/// 锚点。第一版只试了 `integrations/rtis/synonyms.json` 这个相对路径，在 bench 从
/// integrations/rtis/ 下运行时解析成 `integrations/rtis/integrations/rtis/...`，
/// 于是概念合并静默关闭、`文件上传绕过 getshell` 这条直接 miss —— 排查了半天才发现
/// 是路径而不是算法。
fn load_synonyms(kb: &Path) -> Synonyms {
    let candidates = [
        std::env::var("RTIS_SYNONYMS").ok().map(PathBuf::from),
        kb.parent().map(|d| d.join("synonyms.json")),
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("synonyms.json"))),
        Some(PathBuf::from("integrations/rtis/synonyms.json")),
    ];
    for c in candidates.into_iter().flatten() {
        if c.is_file() {
            return Synonyms::load(&c);
        }
    }
    // 词表缺失不阻断检索：退化为每个词元自成一组
    eprintln!("rtis-search: 未找到 synonyms.json，概念合并关闭");
    Synonyms::default()
}

/// 单条 bm25，仅作对照基线。
fn cmd_search_legacy(conn: &Connection, q: &str, limit: usize) -> Value {
    match search_index(conn, q, limit) {
        Ok(hits) => {
            let items: Vec<Value> = hits
                .iter()
                .map(|h| {
                    json!({
                        "id": h.poc_id,
                        "bm25": round(h.bm25, 4),
                        "relevance": round(h.relevance, 4),
                    })
                })
                .collect();
            json!({
                "ok": true,
                "q": q,
                "mode": "legacy",
                "terms": rtis_search::query_terms(q),
                "total": items.len(),
                "items": items,
            })
        }
        Err(e) => json!({ "ok": false, "error": format!("检索失败: {e}") }),
    }
}

fn cmd_rebuild(conn: &Connection) -> Value {
    match rebuild_index(conn) {
        Ok(n) => json!({ "ok": true, "indexed": n }),
        Err(e) => json!({ "ok": false, "error": format!("重建索引失败: {e}") }),
    }
}

fn cmd_stats(conn: &Connection) -> Value {
    let poc_total: i64 = conn
        .query_row("SELECT count(*) FROM poc", [], |r| r.get(0))
        .unwrap_or(-1);
    // 索引表可能还不存在：用 -1 区分「空表(0)」与「没有表」，否则建索引前后看起来一样
    let indexed: i64 = conn
        .query_row(&format!("SELECT count(*) FROM {FTS_TABLE}"), [], |r| {
            r.get(0)
        })
        .unwrap_or(-1);
    let embedding = match rtis_search::semantic::embedding_status(conn) {
        Ok(Some((count, model))) => json!({ "count": count, "model": model }),
        Ok(None) => json!({ "count": -1, "note": "poc_embedding 表不存在" }),
        Err(e) => json!({ "error": e.to_string() }),
    };
    let stale_sources: Vec<Value> = rtis_search::sources::stale_sources(conn, None, 0)
        .unwrap_or_default()
        .into_iter()
        .map(|s| {
            json!({
                "source": s.source,
                "last_synced": s.last_synced,
                "age_days": s.age_days,
            })
        })
        .collect();
    json!({
        "ok": true,
        "poc_total": poc_total,
        "indexed": indexed,
        "table": FTS_TABLE,
        "embedding": embedding,
        "stale_sources": stale_sources,
    })
}

/// 上游数据源新鲜度（P1-2）：读 k_source_sync 账本 + 回退 `poc.updated_at`。
fn cmd_sources(conn: &Connection, req: &Value) -> Value {
    let stale_after = req["stale_after_days"]
        .as_i64()
        .unwrap_or(rtis_search::sources::DEFAULT_STALE_AFTER_DAYS);
    match rtis_search::sources::source_freshness(conn, req["now"].as_str(), stale_after) {
        Ok(items) => {
            let stale_count = items.iter().filter(|s| s.stale).count();
            json!({
                "ok": true,
                "stale_after_days": stale_after,
                "count": items.len(),
                "stale_count": stale_count,
                "items": items,
            })
        }
        Err(e) => json!({ "ok": false, "error": format!("读取源新鲜度失败: {e}") }),
    }
}

/// 记录一次成功同步（由 `scripts/rtis_source_refresh.py` 或人工在同步成功后调用）。
fn cmd_source_sync(conn: &Connection, req: &Value) -> Value {
    let source = req["source"].as_str().unwrap_or("").trim();
    if source.is_empty() {
        return json!({ "ok": false, "error": "source-sync 需要 source" });
    }
    let last_synced = req["last_synced"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(now_iso);
    match rtis_search::sources::record_sync(
        conn,
        source,
        &last_synced,
        req["source_url"].as_str(),
        req["pinned_ref"].as_str(),
        req["note"].as_str(),
    ) {
        Ok(()) => json!({ "ok": true, "source": source, "last_synced": last_synced }),
        Err(e) => json!({ "ok": false, "error": format!("写入同步账本失败: {e}") }),
    }
}

fn round(v: f64, digits: u32) -> f64 {
    let f = 10f64.powi(digits as i32);
    (v * f).round() / f
}

fn emit(v: &Value) {
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}
