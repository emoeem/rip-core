//! 知识库策展面：写入前查重、删除、合并、反知识落库。
//!
//! # 为什么单独一个模块
//!
//! `poc.rs` 是数据面（检索/读写/落盘），本模块是「库会越用越脏」的三条治理动作。
//! 它们都碰同一批表（poc / poc_fts / poc_fts_v2 / k_meta / k_negative / k_relation /
//! k_version / k_event），但语义完全不同：写入前拦、写错了删、写重了并、打死了记负知识。
//!
//! # 去重键为什么不能只有 `code`
//!
//! `poc` 表只有 `UNIQUE(code)`，而 `code` 缺省是 `slugify(title)`。同一协议换个角度
//! 起标题（「Frame App 前端 ECDH 闸门」「应用层加密闸门逆向：ECDH P-256」）就是三个
//! 不同 code —— 实测库里 900487 / 900498 / 900540 是同一套 X-Enc-Key 协议的三条。
//! 所以查重必须在 `code` 之外再看标题词元、component、tags 的相似度。
//!
//! # 已知盲区（写在这里，不假装没有）
//!
//! 词面相似度抓不住「说法完全不同但语义重复」的一对：900496「登录限速键识别：判定桶键是
//! IP 还是 username」 与 900542「登录限速模型审计四步法（区分 per-IP / per-username /
//! 双键 / 全局桶）」标题只重合「登录限速」，词面分约 0.2，抓不到。这类只能靠人写完后
//! 用 `poc merge` 并掉，或者靠 component/tags 对齐后的人工复核。查重是**拦一道**，
//! 不是**保证不重复**。

use std::collections::BTreeSet;

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};

use crate::poc::{self, row_to_map, slugify, sync_k_meta};

/// 疑似重复的下限。
///
/// 故意压低到 0.25：这道闸门是**警告**不是**拒绝**，误报的代价是调用方多带一次
/// `force=true`，漏报的代价是库里永久多一条同义条目（实测已经发生过三次）。
/// 宁可多问一句。
pub const SIMILAR_MIN_SCORE: f64 = 0.25;

/// 一条疑似重复候选。
#[derive(Debug, Clone)]
pub struct Candidate {
    pub id: i64,
    pub code: String,
    pub title: String,
    pub component: String,
    pub verified: i64,
    pub score: f64,
    pub title_sim: f64,
    pub component_match: bool,
    pub tag_sim: f64,
}

impl Candidate {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "code": self.code,
            "title": self.title,
            "component": self.component,
            "verified": self.verified,
            "score": round2(self.score),
            "title_sim": round2(self.title_sim),
            "component_match": self.component_match,
            "tag_sim": round2(self.tag_sim),
        })
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF)
}

/// 词元集合：CJK 取 bigram（单字串退化为该单字），拉丁/数字取长度 ≥ 2 的词。
///
/// 为什么 CJK 要 bigram 而不是整句：中文没有空格，`unicode61` 会把整句当一个 token，
/// 「登录限速键识别」与「登录限速模型审计」就永远不相等；bigram 让「登录」「限速」这类
/// 稳定词组自然对齐，同时避免单字（的/含/是）把相似度抬虚。
pub fn title_tokens(text: &str) -> BTreeSet<String> {
    const STOP: [&str; 24] = [
        "the", "and", "for", "with", "from", "that", "this", "into", "via", "was", "are", "is",
        "of", "to", "in", "on", "a", "an", "含", "的", "与", "和", "及", "用",
    ];
    let mut out: BTreeSet<String> = BTreeSet::new();
    let mut latin = String::new();

    fn flush(latin: &mut String, out: &mut BTreeSet<String>) {
        if latin.chars().count() >= 2 {
            out.insert(latin.clone());
        }
        latin.clear();
    }

    let chars: Vec<char> = text.to_lowercase().chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_alphanumeric() {
            latin.push(c);
            i += 1;
            continue;
        }
        flush(&mut latin, &mut out);
        if is_cjk(c) {
            // 收集连续 CJK 串，逐 pair 出 bigram
            let start = i;
            while i < chars.len() && is_cjk(chars[i]) {
                i += 1;
            }
            let run = &chars[start..i];
            if run.len() == 1 {
                out.insert(run[0].to_string());
            } else {
                for w in run.windows(2) {
                    let bg: String = w.iter().collect();
                    if !STOP.contains(&bg.as_str()) {
                        out.insert(bg);
                    }
                }
            }
            continue;
        }
        i += 1;
    }
    flush(&mut latin, &mut out);
    out.retain(|t| !STOP.contains(&t.as_str()));
    out
}

/// Jaccard 相似度（空集为 0，不把「两边都没词」当成像）。
pub fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let inter = a.intersection(b).count() as f64;
    let union = a.union(b).count() as f64;
    if union <= 0.0 {
        0.0
    } else {
        inter / union
    }
}

/// 分数保留 3 位（只用于展示）。
fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// 词元分两族：技术标识符（纯 ASCII、长度 ≥ 3）与 CJK bigram。
///
/// 为什么分开算：中文标题是意译重灾区（「加密闸门绕过」vs「加密闸门逆向」），
/// 而技术标识符（ecdh / aes-gcm / x-enc-key）几乎不会换说法 —— 后者才是「同一知识」
/// 的强信号，前者只能给出弱证据。混在一个 Jaccard 里会让长中文标题把分母撑爆
/// （实测 a↔b 纯 Jaccard 只有 0.156）。
fn split_tokens(text: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let all = title_tokens(text);
    let mut tech: BTreeSet<String> = BTreeSet::new();
    let mut cjk: BTreeSet<String> = BTreeSet::new();
    for t in all {
        if t.chars().all(|c| c.is_ascii_alphanumeric()) {
            if t.chars().count() >= 3 {
                tech.insert(t);
            }
        } else if t.chars().any(is_cjk) {
            cjk.insert(t);
        }
    }
    (tech, cjk)
}

/// 组合分：技术标识 Jaccard 0.55 + CJK 重叠系数 0.30 + component 全等 0.15
/// + 共享 ≥2 个技术标识 0.10（上限 1.0）。
///
/// CJK 用重叠系数（inter / min）而不是 Jaccard：一句话把另一句说完（长短悬殊）时，
/// Jaccard 会被长句的独有词元拉低，而「短句的每个词组都出现在长句里」本身就是重复证据。
pub fn similarity(
    title_a: &str,
    comp_a: &str,
    tags_a: &str,
    title_b: &str,
    comp_b: &str,
    tags_b: &str,
) -> (f64, f64, bool, f64) {
    let (tech_a, cjk_a) = split_tokens(title_a);
    let (tech_b, cjk_b) = split_tokens(title_b);
    let tech_sim = jaccard(&tech_a, &tech_b);
    // 共享 ≥2 个技术标识（ecdh + aes + gcm）几乎只可能出自同一份知识：
    // 中文标题可以整句改写，协议名不会。独立加成一档，避免被长句分母稀释。
    let tech_shared = tech_a.intersection(&tech_b).count();
    let cjk_overlap = if cjk_a.is_empty() || cjk_b.is_empty() {
        0.0
    } else {
        let inter = cjk_a.intersection(&cjk_b).count() as f64;
        let min = cjk_a.len().min(cjk_b.len()) as f64;
        if min > 0.0 {
            inter / min
        } else {
            0.0
        }
    };
    let comp_match = {
        let a = comp_a.trim().to_lowercase();
        let b = comp_b.trim().to_lowercase();
        !a.is_empty() && a == b
    };
    let tag_sim = jaccard(&title_tokens(tags_a), &title_tokens(tags_b));
    let score = (tech_sim * 0.55
        + cjk_overlap * 0.30
        + if comp_match { 0.15 } else { 0.0 }
        + if tech_shared >= 2 { 0.10 } else { 0.0 })
    .min(1.0);
    (score, tech_sim.max(cjk_overlap), comp_match, tag_sim)
}

/// 查重：返回按分数降序的疑似条目。
///
/// 候选集**逐词元分别查**（每个词元一条 `title/tags/component LIKE` 查询，各取 60 条），
/// 再按 id 去重合并 —— 不能把所有词元 OR 成一条查询：像 `app` 这类高频词会把候选池
/// 一次占满 `LIMIT`，真正重复的那条（id 靠后）根本没进池子（实测过，这就是第一次
/// 端到端测试查重"没反应"的原因）。粗筛只保证「有共同词的不漏」，语义重复仍靠 merge。
pub fn find_similar(
    conn: &Connection,
    title: &str,
    component: &str,
    tags: &str,
    exclude_id: Option<i64>,
    limit: usize,
) -> Vec<Candidate> {
    let toks = title_tokens(title);
    if toks.is_empty() {
        return Vec::new();
    }
    let (tech, cjk) = split_tokens(title);
    // 词元优先级：技术标识全取（强信号、不会换说法），CJK bigram 只取前 4 个（补召回）。
    let mut picked: Vec<String> = tech.into_iter().collect();
    picked.extend(cjk.into_iter().take(4));
    if picked.is_empty() {
        let mut ranked: Vec<&String> = toks.iter().collect();
        ranked.sort_by_key(|t| std::cmp::Reverse(t.chars().count()));
        picked = ranked.into_iter().take(6).cloned().collect();
    }

    const PER_TOKEN: usize = 60;
    let mut seen: std::collections::HashSet<i64> = std::collections::HashSet::new();
    let mut rows: Vec<(i64, String, String, String, String, i64)> = Vec::new();
    let sql = format!(
        "SELECT id, code, title, COALESCE(component,''), COALESCE(tags,''), COALESCE(verified,0) \
         FROM poc WHERE title LIKE ?1 OR tags LIKE ?1 OR component LIKE ?1 \
         ORDER BY COALESCE(verified,0) DESC, COALESCE(hit_count,0) DESC LIMIT {PER_TOKEN}"
    );
    for t in &picked {
        let pat = format!("%{t}%");
        let mut stmt = match conn.prepare(&sql) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("[dedup] 候选查询失败，跳过查重: {e}");
                return Vec::new();
            }
        };
        let it = stmt.query_map(params![pat], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, i64>(5)?,
            ))
        });
        match it {
            Ok(rows_it) => {
                for row in rows_it.flatten() {
                    if seen.insert(row.0) {
                        rows.push(row);
                    }
                }
            }
            Err(e) => eprintln!("[dedup] 候选读取失败（跳过该词元）: {e}"),
        }
    }
    let mut out: Vec<Candidate> = Vec::new();
    for (id, code, t, comp, tg, verified) in rows {
        if exclude_id == Some(id) {
            continue;
        }
        let (score, title_sim, comp_match, tag_sim) =
            similarity(title, component, tags, &t, &comp, &tg);
        if score < SIMILAR_MIN_SCORE {
            continue;
        }
        out.push(Candidate {
            id,
            code,
            title: t,
            component: comp,
            verified,
            score,
            title_sim,
            component_match: comp_match,
            tag_sim,
        });
    }
    out.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out.truncate(limit.max(1));
    out
}

/// 解析 id / code 到 (id, code, title)。
fn resolve(
    conn: &Connection,
    id: Option<i64>,
    code: Option<&str>,
) -> Result<(i64, String, String), String> {
    if id.is_none() && code.map(|c| c.trim().is_empty()).unwrap_or(true) {
        return Err("需要 --id 或 --code".into());
    }
    let row: Option<(i64, String, String)> = match id {
        Some(i) => conn
            .query_row(
                "SELECT id, code, title FROM poc WHERE id = ?1",
                params![i],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional(),
        None => conn
            .query_row(
                "SELECT id, code, title FROM poc WHERE code = ?1",
                params![code.unwrap_or_default()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional(),
    }
    .map_err(|e| e.to_string())?;
    row.ok_or_else(|| "未找到该 POC".to_string())
}

fn insert_event(
    conn: &Connection,
    event: &str,
    knowledge_id: Option<i64>,
    payload: Value,
) -> Result<(), String> {
    conn.execute(
        "INSERT INTO k_event (run_id, event, knowledge_id, at, payload_json) \
         VALUES ('curation', ?1, ?2, ?3, ?4)",
        params![
            event,
            knowledge_id,
            rtis_search::util::now_iso_ms(),
            payload.to_string()
        ],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// 硬删除一条 POC 及其索引/知识层引用。
///
/// 正文文件（`path` 指向的 `pocs/<code>/*`）**不删**：那是人写的交付物，工具不替人
/// 清盘。返回体里带 `left_file` 让人自己决定。
pub fn delete_poc(
    id: Option<i64>,
    code: Option<&str>,
    reason: &str,
) -> Result<Map<String, Value>, String> {
    let mut conn = poc::connect()?;
    let (pid, pcode, ptitle) = resolve(&conn, id, code)?;
    let path: Option<String> = conn
        .query_row("SELECT path FROM poc WHERE id = ?1", params![pid], |r| {
            r.get::<_, Option<String>>(0)
        })
        .optional()
        .map_err(|e| e.to_string())?
        .flatten();

    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let mut removed: Map<String, Value> = Map::new();
    removed.insert(
        "negative".into(),
        json!(tx
            .execute(
                "DELETE FROM k_negative WHERE knowledge_id = ?1",
                params![pid]
            )
            .map_err(|e| e.to_string())?),
    );
    removed.insert(
        "relation".into(),
        json!(tx
            .execute(
                "DELETE FROM k_relation WHERE src = ?1 OR dst = ?1",
                params![pcode]
            )
            .map_err(|e| e.to_string())?),
    );
    removed.insert(
        "meta".into(),
        json!(tx
            .execute("DELETE FROM k_meta WHERE knowledge_id = ?1", params![pid])
            .map_err(|e| e.to_string())?),
    );
    removed.insert(
        "fts".into(),
        json!(tx
            .execute("DELETE FROM poc_fts WHERE poc_id = ?1", params![pid])
            .map_err(|e| e.to_string())?),
    );
    // k_version 保留为墓碑：删了就再也查不到「这条曾经存在过、为什么删」。
    tx.execute(
        "INSERT INTO k_version (knowledge_id, version, changed_at, changed_by, change_type, review_ref) \
         VALUES (?1, 0, ?2, 'rt poc delete', 'deleted', ?3)",
        params![pid, rtis_search::util::now_iso_ms(), reason],
    )
    .map_err(|e| e.to_string())?;
    let n = tx
        .execute("DELETE FROM poc WHERE id = ?1", params![pid])
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Err("未找到该 POC".into());
    }
    // v2 FTS 的 rowid 就是 poc id
    let fts2 = tx
        .execute("DELETE FROM poc_fts_v2 WHERE rowid = ?1", params![pid])
        .map_err(|e| e.to_string())?;
    removed.insert("fts_v2".into(), json!(fts2));
    insert_event(
        &tx,
        "outcome",
        None,
        json!({"op": "delete", "id": pid, "code": pcode, "title": ptitle, "reason": reason}),
    )?;
    tx.commit().map_err(|e| e.to_string())?;

    let mut out = Map::new();
    out.insert("deleted".into(), json!(pid));
    out.insert("code".into(), json!(pcode));
    out.insert("title".into(), json!(ptitle));
    out.insert("removed".into(), Value::Object(removed));
    if let Some(p) = path {
        if !p.trim().is_empty() {
            out.insert("left_file".into(), json!(p));
        }
    }
    out.insert(
        "note".into(),
        json!("k_version 写入墓碑行；正文文件未删（left_file 自行处置）"),
    );
    Ok(out)
}

/// 把若干条并入一条：引用迁移 → 字段补齐 → 删被并条目。
///
/// 只做「不可逆的最小动作」：keep 的正文/标题不覆盖（人指定谁是权威），
/// 只在 keep 缺字段时补 drop 的值；hit_count 相加、verified 取或、tags 取并集。
pub fn merge_pocs(
    keep_id: Option<i64>,
    keep_code: Option<&str>,
    drops: &[(Option<i64>, Option<String>)],
    note: &str,
) -> Result<Map<String, Value>, String> {
    if drops.is_empty() {
        return Err("merge 需要至少一个 --drop（id 或 code）".into());
    }
    let mut conn = poc::connect()?;
    let (kid, kcode, ktitle) = resolve(&conn, keep_id, keep_code)?;
    let mut targets: Vec<(i64, String, String)> = Vec::new();
    for (id, code) in drops {
        let (did, dcode, dtitle) = resolve(&conn, *id, code.as_deref())?;
        if did == kid {
            return Err(format!("keep 与 drop 是同一行（id={kid}）"));
        }
        if targets.iter().any(|(i, _, _)| *i == did) {
            continue;
        }
        targets.push((did, dcode, dtitle));
    }

    let mut moved: Map<String, Value> = Map::new();
    let mut hit_total: i64 = 0;
    let mut verified_any = false;
    let mut tag_union: BTreeSet<String> = BTreeSet::new();
    for t in conn
        .prepare("SELECT COALESCE(tags,'') FROM poc WHERE id = ?1")
        .map_err(|e| e.to_string())?
        .query_map(params![kid], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?
        .flatten()
    {
        for tag in t.split([',', '|', ';', ' ']) {
            if !tag.trim().is_empty() {
                tag_union.insert(tag.trim().to_string());
            }
        }
    }

    let tx = conn.transaction().map_err(|e| e.to_string())?;
    for (did, dcode, _dtitle) in &targets {
        // 计数/标记先累加，再迁移引用
        let (dhit, dver) = tx
            .query_row(
                "SELECT COALESCE(hit_count,0), COALESCE(verified,0) FROM poc WHERE id = ?1",
                params![did],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
            )
            .map_err(|e| e.to_string())?;
        hit_total += dhit;
        verified_any = verified_any || dver != 0;
        if let Ok(tags) = tx.query_row(
            "SELECT COALESCE(tags,'') FROM poc WHERE id = ?1",
            params![did],
            |r| r.get::<_, String>(0),
        ) {
            for tag in tags.split([',', '|', ';', ' ']) {
                if !tag.trim().is_empty() {
                    tag_union.insert(tag.trim().to_string());
                }
            }
        }

        for table in ["k_negative", "k_version", "k_event"] {
            let n = tx
                .execute(
                    &format!("UPDATE {table} SET knowledge_id = ?1 WHERE knowledge_id = ?2"),
                    params![kid, did],
                )
                .map_err(|e| e.to_string())?;
            moved.insert(format!("{table}:{did}"), json!(n));
        }
        // 关系表用 code 做端点：先把 drop 的边复制到 keep（自环与外键冲突都吞掉），再删旧边
        tx.execute(
            "INSERT OR IGNORE INTO k_relation (src, dst, type, confidence, note) \
             SELECT ?1, dst, type, confidence, note FROM k_relation WHERE src = ?2 AND dst <> ?1",
            params![kcode, dcode],
        )
        .map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT OR IGNORE INTO k_relation (src, dst, type, confidence, note) \
             SELECT src, ?1, type, confidence, note FROM k_relation WHERE dst = ?2 AND src <> ?1",
            params![kcode, dcode],
        )
        .map_err(|e| e.to_string())?;
        let rel = tx
            .execute(
                "DELETE FROM k_relation WHERE src = ?1 OR dst = ?1",
                params![dcode],
            )
            .map_err(|e| e.to_string())?;
        moved.insert(format!("k_relation:{did}"), json!(rel));

        tx.execute("DELETE FROM poc_fts WHERE poc_id = ?1", params![did])
            .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM poc_fts_v2 WHERE rowid = ?1", params![did])
            .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM k_meta WHERE knowledge_id = ?1", params![did])
            .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM poc WHERE id = ?1", params![did])
            .map_err(|e| e.to_string())?;
    }

    // keep 侧补齐：只在 keep 为空时取 drop 的值
    if hit_total > 0 {
        tx.execute(
            "UPDATE poc SET hit_count = COALESCE(hit_count,0) + ?1 WHERE id = ?2",
            params![hit_total, kid],
        )
        .map_err(|e| e.to_string())?;
    }
    if verified_any {
        tx.execute("UPDATE poc SET verified = 1 WHERE id = ?1", params![kid])
            .map_err(|e| e.to_string())?;
    }
    if !tag_union.is_empty() {
        let joined: Vec<String> = tag_union.into_iter().collect();
        tx.execute(
            "UPDATE poc SET tags = ?1 WHERE id = ?2",
            params![joined.join(","), kid],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.execute(
        "UPDATE poc SET updated_at = ?1 WHERE id = ?2",
        params![rtis_search::util::now_iso_ms(), kid],
    )
    .map_err(|e| e.to_string())?;
    let payload = json!({
        "op": "merge",
        "keep": {"id": kid, "code": kcode},
        "dropped": targets.iter().map(|(i, c, t)| json!({"id": i, "code": c, "title": t})).collect::<Vec<_>>(),
        "note": note,
    });
    insert_event(&tx, "outcome", Some(kid), payload)?;
    tx.commit().map_err(|e| e.to_string())?;

    // 重建 keep 的索引与知识层（字段动了）
    let row: Map<String, Value> = {
        let mut stmt = conn
            .prepare("SELECT * FROM poc WHERE id = ?1")
            .map_err(|e| e.to_string())?;
        stmt.query_row(params![kid], row_to_map)
            .map_err(|e| e.to_string())?
    };
    poc::fts_refresh(&conn, kid, &row)?;
    let meta = sync_k_meta(&conn, kid);

    let mut out = Map::new();
    out.insert(
        "kept".into(),
        json!({"id": kid, "code": kcode, "title": ktitle}),
    );
    out.insert(
        "merged".into(),
        json!(targets
            .iter()
            .map(|(i, c, t)| json!({"id": i, "code": c, "title": t}))
            .collect::<Vec<_>>()),
    );
    out.insert("moved".into(), Value::Object(moved));
    out.insert("k_meta".into(), meta);
    Ok(out)
}

/// 反知识落库：目标 + 结论 + 实测回显。
///
/// 有现成 POC（`--id` / `--code`）就挂上去；没有就建一个 `反知识：<目标>` 容器条目
/// —— 库里的既有约定就是这样（900485「反知识：Discuz! 7.2 …」），容器条目本身可被
/// 检索到，k_negative 行承载「别这么判」的结论。容器创建走 [`poc::add_poc`]，
/// 所以同样受查重拦截（同一目标的第二个反知识不会再建第二个容器）。
pub struct NegativeInput<'a> {
    /// 目标/攻击面（没有 id/code 时用它找或建容器）。
    pub target: &'a str,
    /// 别这么判的那句话（do_not_conclude）。
    pub conclusion: &'a str,
    /// 实测回显（落 known_failures）。
    pub evidence: &'a str,
    /// 停止条件。
    pub stop_conditions: &'a str,
    /// 不适用场景。
    pub not_applicable_when: &'a str,
    pub id: Option<i64>,
    pub code: Option<&'a str>,
    /// 跳过近义拦截。
    pub force: bool,
}

pub fn add_negative(inp: NegativeInput<'_>) -> Result<Map<String, Value>, String> {
    let NegativeInput {
        target,
        conclusion,
        evidence,
        stop_conditions,
        not_applicable_when,
        id,
        code,
        force,
    } = inp;
    let conclusion = conclusion.trim();
    if conclusion.is_empty() {
        return Err("add_negative 需要结论（do_not_conclude）".into());
    }
    let target = target.trim();
    if target.is_empty() && id.is_none() && code.map(|c| c.trim().is_empty()).unwrap_or(true) {
        return Err("add_negative 需要 --target 或 --id/--code".into());
    }

    let mut conn = poc::connect()?;
    let mut created_holder = false;
    let (pid, pcode, ptitle): (i64, String, String) =
        if id.is_some() || code.map(|c| !c.trim().is_empty()).unwrap_or(false) {
            resolve(&conn, id, code)?
        } else {
            // 先看有没有同名容器（标题词元足够接近就直接复用）
            let want = format!("反知识：{target}");
            let hit = find_similar(&conn, &want, "", "反知识,negative", None, 1)
                .into_iter()
                .next();
            if let Some(c) = hit {
                (c.id, c.code, c.title)
            } else {
                let mut payload: Map<String, Value> = Map::new();
                payload.insert("title".into(), json!(want));
                payload.insert("code".into(), json!(format!("neg:{}", slugify(target, 60))));
                payload.insert("kind".into(), json!("method"));
                payload.insert("category".into(), json!("other"));
                payload.insert("description".into(), json!(format!("反知识容器：{target}")));
                payload.insert("tags".into(), json!("negative,反知识"));
                payload.insert("verified".into(), json!(false));
                let res = poc::add_poc(&payload)?;
                if res
                    .get("needs_confirm")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    // 查重命中：直接挂到最像的那条上，不再建容器
                    let sim = res
                        .get("similar")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    let first = sim.first().cloned().unwrap_or(Value::Null);
                    let fid = first.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                    let fcode = first
                        .get("code")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let ftitle = first
                        .get("title")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    (fid, fcode, ftitle)
                } else {
                    created_holder = true;
                    (
                        res.get("id").and_then(|v| v.as_i64()).unwrap_or(0),
                        res.get("code")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        res.get("title")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                    )
                }
            }
        };
    if pid == 0 {
        return Err("未能解析到目标 POC（查重结果异常）".into());
    }

    // 同一目标上同一条结论只写一次；换句说法的同一条结论要先确认。
    //
    // 为什么近义也要拦：k_negative 也会重复 —— 实测 900496 上原本已有「打满后换名仍 429
    // 不能推出桶键是 IP」，我换个说法又写了一条，靠人工 merge 是追不上的。
    let norm = conclusion.to_lowercase();
    let mut dup: Option<i64> = None;
    let mut similar: Vec<Map<String, Value>> = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT id, COALESCE(do_not_conclude,'') FROM k_negative WHERE knowledge_id = ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![pid], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?;
        for row in rows.flatten() {
            let text = row.1.trim().to_string();
            if text.to_lowercase() == norm {
                dup = Some(row.0);
                break;
            }
            let (score, _, _, _) = similarity(conclusion, "", "", &text, "", "");
            if score >= SIMILAR_MIN_SCORE {
                let mut m = Map::new();
                m.insert("id".into(), json!(row.0));
                m.insert("score".into(), json!(round3(score)));
                m.insert("do_not_conclude".into(), json!(text));
                similar.push(m);
            }
        }
    }
    similar.sort_by(|a, b| {
        let g = |m: &Map<String, Value>| m.get("score").and_then(|v| v.as_f64()).unwrap_or(0.0);
        g(b).partial_cmp(&g(a)).unwrap_or(std::cmp::Ordering::Equal)
    });
    if dup.is_none() && !similar.is_empty() && !force {
        let mut out = Map::new();
        out.insert("needs_confirm".into(), json!(true));
        out.insert("warning".into(), json!("similar_negative"));
        out.insert("poc_id".into(), json!(pid));
        out.insert("code".into(), json!(pcode));
        out.insert("title".into(), json!(ptitle));
        out.insert("similar".into(), json!(similar));
        out.insert(
            "hint".into(),
            json!("同一条反知识：直接复用上面的 negative 条目；确实是新结论：带 force=true 重写"),
        );
        return Ok(out);
    }
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let (neg_id, duplicated) = match dup {
        Some(existing) => (existing, true),
        None => {
            tx.execute(
                "INSERT INTO k_negative (knowledge_id, do_not_conclude, false_positive_cases, \
                 known_failures, stop_conditions, not_applicable_when) VALUES (?1,?2,?3,?4,?5,?6)",
                params![
                    pid,
                    conclusion,
                    "",
                    evidence,
                    stop_conditions,
                    not_applicable_when
                ],
            )
            .map_err(|e| e.to_string())?;
            (tx.last_insert_rowid(), false)
        }
    };
    insert_event(
        &tx,
        "outcome",
        Some(pid),
        json!({"op": "negative", "conclusion": conclusion, "duplicated": duplicated}),
    )?;
    tx.commit().map_err(|e| e.to_string())?;
    // k_meta 里记一个「有反知识」的标记（negative 列），供治理面统计
    let meta = sync_k_meta(&conn, pid);

    let mut out = Map::new();
    out.insert("poc_id".into(), json!(pid));
    out.insert("code".into(), json!(pcode));
    out.insert("title".into(), json!(ptitle));
    out.insert("negative_id".into(), json!(neg_id));
    out.insert("created_holder".into(), json!(created_holder));
    out.insert("duplicated".into(), json!(duplicated));
    out.insert("k_meta".into(), meta);
    if duplicated {
        out.insert("note".into(), json!("同目标已有同结论的反知识，未重复写入"));
    }
    Ok(out)
}

/// 存量重复候选（P1-3）。只进审查队列，**绝不自动合并**。
#[derive(Debug, Clone)]
pub struct DuplicatePair {
    pub a_id: i64,
    pub a_code: String,
    pub a_title: String,
    pub b_id: i64,
    pub b_code: String,
    pub b_title: String,
    pub score: f64,
    pub title_sim: f64,
    pub component_match: bool,
    pub tag_sim: f64,
    pub shared_tokens: Vec<String>,
}

impl DuplicatePair {
    pub fn to_json(&self) -> Value {
        json!({
            "a": { "id": self.a_id, "code": self.a_code, "title": self.a_title },
            "b": { "id": self.b_id, "code": self.b_code, "title": self.b_title },
            "score": round3(self.score),
            "title_sim": round3(self.title_sim),
            "component_match": self.component_match,
            "tag_sim": round3(self.tag_sim),
            "shared_tokens": self.shared_tokens,
        })
    }
}

/// 存量重复扫描：按词元倒排做候选阻塞，再用 [`similarity`] 复核。
///
/// 全库两两比较是 1.1 亿对；倒排阻塞后只比较「共享至少一个标题词元」或
/// 「component 相同」的对。高频词元（出现 > 80 次）跳过：它们给不出区分度，
/// 还会把候选集合撑爆。结果按分数降序截断到 `limit`。
pub fn scan_duplicates(
    conn: &Connection,
    threshold: f64,
    limit: usize,
) -> Result<Vec<DuplicatePair>, String> {
    let th = if threshold <= 0.0 {
        SIMILAR_MIN_SCORE
    } else {
        threshold
    };
    let mut stmt = conn
        .prepare(
            "SELECT id, code, title, COALESCE(component,''), COALESCE(tags,''), COALESCE(verified,0) \
             FROM poc ORDER BY id",
        )
        .map_err(|e| format!("扫描准备失败: {e}"))?;
    let rows: Vec<(i64, String, String, String, String, i64)> = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, i64>(5)?,
            ))
        })
        .map_err(|e| format!("扫描读取失败: {e}"))?
        .flatten()
        .collect();

    use std::collections::{HashMap, HashSet};
    const MAX_DF: usize = 80;
    const MAX_PAIRS: usize = 200_000;

    let mut postings: HashMap<String, Vec<usize>> = HashMap::new();
    let mut comp_groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, (_, _, title, comp, _, _)) in rows.iter().enumerate() {
        for t in title_tokens(title) {
            postings.entry(t).or_default().push(i);
        }
        let c = comp.trim().to_lowercase();
        if !c.is_empty() {
            comp_groups.entry(c).or_default().push(i);
        }
    }
    let mut pairs: HashSet<(usize, usize)> = HashSet::new();
    let mut overflow = false;
    let add_pairs = |list: &[usize], pairs: &mut HashSet<(usize, usize)>| {
        for x in 0..list.len() {
            for y in (x + 1)..list.len() {
                let (a, b) = if list[x] < list[y] {
                    (list[x], list[y])
                } else {
                    (list[y], list[x])
                };
                pairs.insert((a, b));
                if pairs.len() >= MAX_PAIRS {
                    return true;
                }
            }
        }
        false
    };
    for list in postings.values() {
        if list.len() < 2 || list.len() > MAX_DF {
            continue;
        }
        if add_pairs(list, &mut pairs) {
            overflow = true;
            break;
        }
    }
    if !overflow {
        for list in comp_groups.values() {
            if list.len() < 2 || list.len() > MAX_DF {
                continue;
            }
            if add_pairs(list, &mut pairs) {
                break;
            }
        }
    }

    let mut out: Vec<DuplicatePair> = Vec::new();
    for (ia, ib) in pairs {
        let (ida, ca, ta, compa, taga, _) = &rows[ia];
        let (idb, cb, tb, compb, tagb, _) = &rows[ib];
        let (score, title_sim, component_match, tag_sim) =
            similarity(ta, compa, taga, tb, compb, tagb);
        if score < th {
            continue;
        }
        let shared: Vec<String> = title_tokens(ta)
            .intersection(&title_tokens(tb))
            .cloned()
            .collect();
        let mut shared = shared;
        shared.sort();
        shared.truncate(12);
        out.push(DuplicatePair {
            a_id: *ida,
            a_code: ca.clone(),
            a_title: ta.clone(),
            b_id: *idb,
            b_code: cb.clone(),
            b_title: tb.clone(),
            score,
            title_sim,
            component_match,
            tag_sim,
            shared_tokens: shared,
        });
    }
    out.sort_by(|x, y| {
        y.score
            .partial_cmp(&x.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    if limit > 0 && out.len() > limit {
        out.truncate(limit);
    }
    Ok(out)
}

/// 去重审查队列表（P1-3）：扫描结果落这里，等人/agent 复核，不自动合并。
pub const DEDUP_QUEUE_TABLE: &str = "k_dedup_queue";

pub fn ensure_dedup_queue_table(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS k_dedup_queue (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            a_id        INTEGER NOT NULL,
            b_id        INTEGER NOT NULL,
            score       REAL NOT NULL,
            status      TEXT NOT NULL DEFAULT 'pending'
                        CHECK (status IN ('pending','merged','rejected','distinct')),
            run_id      TEXT,
            created_at  TEXT NOT NULL,
            reviewed_at TEXT,
            note        TEXT,
            UNIQUE(a_id, b_id)
        );",
    )
    .map_err(|e| format!("创建去重审查队列失败: {e}"))
}

/// 把扫描结果写入审查队列（幂等：同一条对只记一次）。返回新入队条数。
pub fn enqueue_duplicates(
    conn: &Connection,
    pairs: &[DuplicatePair],
    run_id: &str,
) -> Result<usize, String> {
    ensure_dedup_queue_table(conn)?;
    let now = rtis_search::util::now_iso_ms();
    let mut inserted = 0usize;
    for p in pairs {
        let changed = conn
            .execute(
                "INSERT OR IGNORE INTO k_dedup_queue (a_id, b_id, score, status, run_id, created_at) \
                 VALUES (?1, ?2, ?3, 'pending', ?4, ?5)",
                params![p.a_id, p.b_id, round3(p.score), run_id, now],
            )
            .map_err(|e| format!("写入去重审查队列失败: {e}"))?;
        inserted += changed;
    }
    Ok(inserted)
}

/// 读审查队列（默认 pending）。
pub fn list_dedup_queue(
    conn: &Connection,
    status: &str,
    limit: usize,
) -> Result<Vec<Value>, String> {
    let lim = if limit == 0 { 100 } else { limit };
    let mut stmt = conn
        .prepare(
            "SELECT id, a_id, b_id, score, status, run_id, created_at, reviewed_at, note \
             FROM k_dedup_queue WHERE status = ?1 ORDER BY score DESC, id DESC LIMIT ?2",
        )
        .map_err(|e| format!("读取去重审查队列失败（可能尚未扫描）: {e}"))?;
    let iter = stmt
        .query_map(params![status, lim as i64], |r| {
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "a_id": r.get::<_, i64>(1)?,
                "b_id": r.get::<_, i64>(2)?,
                "score": r.get::<_, f64>(3)?,
                "status": r.get::<_, String>(4)?,
                "run_id": r.get::<_, Option<String>>(5)?,
                "created_at": r.get::<_, String>(6)?,
                "reviewed_at": r.get::<_, Option<String>>(7)?,
                "note": r.get::<_, Option<String>>(8)?,
            }))
        })
        .map_err(|e| format!("读取去重审查队列失败: {e}"))?;
    Ok(iter.flatten().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sim(a: &str, b: &str) -> f64 {
        similarity(a, "", "", b, "", "").0
    }

    #[test]
    fn cjk_bigrams_align_on_stable_phrases() {
        let a = title_tokens("登录限速键识别：判定桶键是 IP 还是 username");
        assert!(a.contains("登录"));
        assert!(a.contains("限速"));
        assert!(a.contains("username"));
        // 单字停用词不该进集合
        assert!(!a.contains("的"));
    }

    #[test]
    fn xenc_trio_is_flagged_as_similar() {
        // 库里 900487 / 900498 / 900540 是同一套 X-Enc-Key 协议的三条
        let a = "Frame App 前端 ECDH+AES-GCM 加密闸门绕过客户端（通用）";
        let b = "应用层加密闸门逆向：ECDH P-256 + HKDF + AES-GCM（X-Enc-Key 协议）通用解法";
        let c = "前端响应加密 API 逆向：X-Enc-Key(ECDH P-256)+HKDF+AES-GCM 会话类";
        let ab = sim(a, b);
        let bc = sim(b, c);
        let ac = sim(a, c);
        assert!(ab > SIMILAR_MIN_SCORE, "a↔b 应被标记，实得 {ab}");
        assert!(bc > SIMILAR_MIN_SCORE, "b↔c 应被标记，实得 {bc}");
        assert!(ac > SIMILAR_MIN_SCORE, "a↔c 应被标记，实得 {ac}");
    }

    #[test]
    fn semantic_paraphrase_still_surfaces_as_candidate() {
        // 900496 / 900542 这一对词面差异很大（「键识别/判定桶键」vs「模型审计四步法」），
        // 纯 Jaccard 只有约 0.2；靠 CJK 重叠系数 + username 这一技术标识，它仍然能进入
        // 候选（只是分数不高）。闸门是警告，能进入候选就够了。
        let a = "登录限速键识别：判定桶键是 IP 还是 username（含三个必踩的假象）";
        let b = "登录限速模型审计四步法（区分 per-IP / per-username / 双键 / 全局桶）";
        let s = sim(a, b);
        assert!(s > SIMILAR_MIN_SCORE, "应进入候选，实得 {s}");
        assert!(s < 0.6, "但它明显不是近重复，不该顶到最高档，实得 {s}");
    }

    #[test]
    fn unrelated_titles_are_not_similar() {
        let s = sim("Apache 目录列举实证判据", "SSH 口令喷洒 MaxStartups 退避");
        assert!(s < 0.1, "无关标题不该误报，实得 {s}");
    }

    #[test]
    fn component_match_raises_score() {
        let (with_comp, _, matched, _) =
            similarity("限速判定", "x-app", "", "限速审计", "x-app", "");
        let (without, _, _, _) = similarity("限速判定", "x-app", "", "限速审计", "y-app", "");
        assert!(matched);
        assert!(with_comp > without);
    }

    #[test]
    fn jaccard_edge_cases() {
        let empty = BTreeSet::new();
        assert_eq!(jaccard(&empty, &empty), 0.0);
        let a: BTreeSet<String> = ["登录", "限速"].iter().map(|s| s.to_string()).collect();
        assert_eq!(jaccard(&a, &a), 1.0);
    }

    #[test]
    fn scan_duplicates_finds_known_pair_and_queues_without_merging() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE poc (id INTEGER PRIMARY KEY, code TEXT, title TEXT, component TEXT, tags TEXT, verified INTEGER);
             INSERT INTO poc VALUES (1, 'a', 'Frame App 前端 ECDH+AES-GCM 加密闸门绕过客户端（通用）', '', '', 0);
             INSERT INTO poc VALUES (2, 'b', '应用层加密闸门逆向：ECDH P-256 + HKDF + AES-GCM（X-Enc-Key 协议）通用解法', '', '', 0);
             INSERT INTO poc VALUES (3, 'c', 'SSH 口令喷洒 MaxStartups 退避', '', '', 0);",
        )
        .unwrap();
        let pairs = scan_duplicates(&conn, 0.25, 50).unwrap();
        assert_eq!(pairs.len(), 1, "应且只应命中 a↔b 一对");
        assert_eq!((pairs[0].a_id, pairs[0].b_id), (1, 2));
        assert!(pairs[0].score > 0.25);

        let inserted = enqueue_duplicates(&conn, &pairs, "run-test").unwrap();
        assert_eq!(inserted, 1);
        assert_eq!(
            enqueue_duplicates(&conn, &pairs, "run-test").unwrap(),
            0,
            "重复入队应幂等"
        );
        let q = list_dedup_queue(&conn, "pending", 10).unwrap();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0]["a_id"], 1);
        assert_eq!(q[0]["status"], "pending");
        // 不自动合并：两条都还在
        let n: i64 = conn
            .query_row("SELECT COUNT(*) FROM poc", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 3);
    }
}
