//! 语义检索层：本地 bge-small-zh-v1.5 向量 + 与 BM25 的 RRF 融合。
//!
//! 分工：
//! - 向量由现有 Python worker（`containerfiles/rip-embed/embed_tools.py embed`）
//!   产出一一 Rust 侧不再实现一遍模型加载与推理，只做子进程边界、存表、打分与融合。
//! - 向量落 SQLite 表 [`EMBEDDING_TABLE`]（`poc_id` 主键、f32 LE BLOB、内容哈希），
//!   14k 条 × 512 维 ≈ 30MB，暴力余弦在本地毫秒级，不引入 ANN 常驻进程。
//! - 与 BM25 的两路结果用 [`retrieval_fusion`] 的 `reciprocal_rank_fusion` 融合
//!   （与 unified-search 共用同一份 RRF 实现，不再各写一份）。
//! - 重排（可选）调用 `containerfiles/rip-rerank/rerank_tools.py rerank`。
//!
//! 模型路径解析：`RIP_REPO_ROOT` 环境变量优先，否则从当前可执行文件/工作目录/kb
//! 所在目录逐级向上找 `containerfiles/rip-embed/embed_tools.py`。

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use rusqlite::{params, Connection, Result as SqlResult};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::ranking::RankedHit;

/// 向量表名。
pub const EMBEDDING_TABLE: &str = "poc_embedding";
/// 使用的嵌入模型名（与 worker 返回的 `model` 字段一致）。
pub const EMBED_MODEL: &str = "bge-small-zh-v1.5";
/// 期望维度；实际以 worker 返回为准并校验。
pub const EMBED_DIM: usize = 512;
/// worker 单次上限（与 embed_tools.py 的 MAX_TEXTS/MAX_TEXT_BYTES 一致）。
pub const MAX_EMBED_BATCH: usize = 64;
pub const MAX_EMBED_BYTES: usize = 64 * 1024;
/// BGE 中文检索的 query 指令前缀（官方建议：query 加、doc 不加）。
pub const QUERY_INSTRUCTION: &str = "为这个句子生成表示以用于检索相关文章：";
/// 向量相似度进入语义候选的最低余弦分（低于它多半是无关条目）。
pub const DEFAULT_MIN_SEMANTIC_SCORE: f32 = 0.30;
/// 单条 POC 正文参与嵌入的字符上限（tokenizer 会截到 512 token）。
pub const MAX_POC_CHARS: usize = 1500;

/// 建嵌入表（幂等）。
pub fn ensure_embedding_table(conn: &Connection) -> SqlResult<()> {
    conn.execute_batch(&format!(
        "CREATE TABLE IF NOT EXISTS {EMBEDDING_TABLE}(\
            poc_id INTEGER PRIMARY KEY, \
            model TEXT NOT NULL, \
            dim INTEGER NOT NULL, \
            content_hash TEXT NOT NULL, \
            updated_at TEXT NOT NULL, \
            vector BLOB NOT NULL)"
    ))
}

/// 把一条 POC 的字段拼成嵌入文本。标题/描述在前，正文截前 [`MAX_POC_CHARS`] 字符。
#[allow(clippy::too_many_arguments)]
pub fn poc_embedding_text(
    title: &str,
    cve: &str,
    component: &str,
    versions: &str,
    tags: &str,
    description: &str,
    content: &str,
) -> String {
    let mut text = String::new();
    for part in [title, cve, component, versions, tags, description] {
        let part = part.trim();
        if !part.is_empty() {
            text.push_str(part);
            text.push('\n');
        }
    }
    let content = content.trim();
    if !content.is_empty() {
        let truncated: String = content.chars().take(MAX_POC_CHARS).collect();
        text.push_str(&truncated);
    }
    text
}

/// 内容哈希（sha256 小写 hex），用于增量跳过未变化的条目。
pub fn content_hash(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// 向量编码/解码（f32 小端）。
pub fn encode_vector(vector: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vector.len() * 4);
    for v in vector {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// 从 BLOB 解码 f32 向量；长度不是 4 的倍数时返回空（视为损坏行跳过）。
pub fn decode_vector(bytes: &[u8]) -> Vec<f32> {
    if !bytes.len().is_multiple_of(4) {
        return Vec::new();
    }
    let (chunks, _) = bytes.as_chunks::<4>();
    chunks.iter().map(|c| f32::from_le_bytes(*c)).collect()
}

/// 余弦相似度；维度不一致或零向量返回 0。
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for (x, y) in a.iter().zip(b.iter()) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        return 0.0;
    }
    dot / (na.sqrt() * nb.sqrt())
}

/// worker 路径与解释器解析结果。
#[derive(Debug, Clone)]
pub struct WorkerPaths {
    pub repo_root: PathBuf,
    pub embed_script: PathBuf,
    pub rerank_script: PathBuf,
    pub python: String,
}

fn has_embed_script(dir: &Path) -> bool {
    dir.join("containerfiles/rip-embed/embed_tools.py")
        .is_file()
}

/// 解析仓库根：`RIP_REPO_ROOT` → 可执行文件祖先 → 工作目录祖先 → kb 祖先。
pub fn resolve_repo_root(kb: Option<&Path>) -> Option<PathBuf> {
    if let Ok(p) = std::env::var("RIP_REPO_ROOT") {
        let p = PathBuf::from(p);
        if has_embed_script(&p) {
            return Some(p);
        }
    }
    let mut starts: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            starts.push(dir.to_path_buf());
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(cwd);
    }
    if let Some(kb) = kb {
        if let Some(dir) = kb.parent() {
            starts.push(dir.to_path_buf());
        }
    }
    for start in starts {
        let mut cur: Option<&Path> = Some(start.as_path());
        for _ in 0..12 {
            let Some(dir) = cur else { break };
            if has_embed_script(dir) {
                return Some(dir.to_path_buf());
            }
            cur = dir.parent();
        }
    }
    None
}

/// 定位 worker 脚本与 Python 解释器。
pub fn worker_paths(kb: Option<&Path>) -> Result<WorkerPaths, String> {
    let root = resolve_repo_root(kb).ok_or_else(|| {
        "找不到 containerfiles/rip-embed/embed_tools.py（设置 RIP_REPO_ROOT 指向仓库根）"
            .to_string()
    })?;
    let python = std::env::var("RTIS_WORKER_PYTHON")
        .or_else(|_| std::env::var("EMBEDDING_PYTHON"))
        .unwrap_or_else(|_| "python3".to_string());
    Ok(WorkerPaths {
        embed_script: root.join("containerfiles/rip-embed/embed_tools.py"),
        rerank_script: root.join("containerfiles/rip-rerank/rerank_tools.py"),
        repo_root: root,
        python,
    })
}

fn run_worker_json(
    paths: &WorkerPaths,
    script: &Path,
    op: &str,
    payload: &serde_json::Value,
    extra_env: &[(&str, String)],
) -> Result<serde_json::Value, String> {
    let mut cmd = Command::new(&paths.python);
    cmd.arg(script).arg(op);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut pythonpath = paths
        .repo_root
        .join("workers/python")
        .to_string_lossy()
        .to_string();
    if let Ok(existing) = std::env::var("PYTHONPATH") {
        if !existing.is_empty() {
            pythonpath = format!("{pythonpath}:{existing}");
        }
    }
    cmd.env("PYTHONPATH", pythonpath);
    for (key, value) in extra_env {
        cmd.env(key, value);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("启动 worker ({}) 失败: {e}", paths.python))?;
    let stdin = child
        .stdin
        .as_mut()
        .ok_or_else(|| "worker stdin 不可用".to_string())?;
    let line = serde_json::to_string(payload).map_err(|e| format!("序列化请求失败: {e}"))?;
    if let Err(e) = stdin
        .write_all(line.as_bytes())
        .and_then(|_| stdin.write_all(b"\n"))
    {
        let _ = child.kill();
        return Err(format!("写入 worker stdin 失败: {e}"));
    }
    drop(child.stdin.take());
    let output = child
        .wait_with_output()
        .map_err(|e| format!("等待 worker 失败: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let first_line = stdout.lines().next().ok_or_else(|| {
        format!(
            "worker 无 stdout 输出 (stderr: {})",
            String::from_utf8_lossy(&output.stderr).trim()
        )
    })?;
    let parsed: serde_json::Value = serde_json::from_str(first_line).map_err(|e| {
        format!(
            "worker 输出不是 JSON: {e}: {}",
            first_line.chars().take(200).collect::<String>()
        )
    })?;
    if parsed["status"] == "error" {
        let message = parsed["error"]["message"]
            .as_str()
            .unwrap_or("worker 返回 error");
        return Err(format!("worker 失败: {message}"));
    }
    if parsed["status"] != "result" {
        return Err(format!(
            "worker 返回未知状态: {}",
            parsed["status"].as_str().unwrap_or("<missing>")
        ));
    }
    Ok(parsed["data"].clone())
}

/// 一次嵌入调用的元信息。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbedMeta {
    pub model: String,
    pub dim: usize,
    pub backend: String,
    #[serde(default)]
    pub onnxruntime: Option<String>,
}

/// 嵌入响应（向量 + 元信息）。
#[derive(Debug, Clone)]
pub struct EmbedResult {
    pub vectors: Vec<Vec<f32>>,
    pub meta: EmbedMeta,
}

/// 调 embed worker 批量算向量（内部按 64 条切批）。
pub fn embed_texts_at(kb: Option<&Path>, texts: &[String]) -> Result<EmbedResult, String> {
    if texts.is_empty() {
        return Ok(EmbedResult {
            vectors: Vec::new(),
            meta: EmbedMeta {
                model: EMBED_MODEL.to_string(),
                dim: EMBED_DIM,
                backend: String::new(),
                onnxruntime: None,
            },
        });
    }
    let paths = worker_paths(kb)?;
    let model_dir = std::env::var("EMBEDDING_MODEL_DIR").unwrap_or_else(|_| {
        paths
            .repo_root
            .join("models/bge-small-zh-v1.5")
            .to_string_lossy()
            .to_string()
    });
    let mut vectors = Vec::with_capacity(texts.len());
    let mut meta: Option<EmbedMeta> = None;
    for batch in texts.chunks(MAX_EMBED_BATCH) {
        let cleaned: Vec<String> = batch
            .iter()
            .map(|t| {
                if t.len() > MAX_EMBED_BYTES {
                    let mut s = String::new();
                    for ch in t.chars() {
                        if s.len() + ch.len_utf8() > MAX_EMBED_BYTES {
                            break;
                        }
                        s.push(ch);
                    }
                    s
                } else {
                    t.clone()
                }
            })
            .collect();
        let data = run_worker_json(
            &paths,
            &paths.embed_script,
            "embed",
            &serde_json::json!({ "input": { "texts": cleaned } }),
            &[("EMBEDDING_MODEL_DIR", model_dir.clone())],
        )?;
        let data: serde_json::Value = data;
        let raw_vectors: Vec<Vec<f32>> = serde_json::from_value(data["vectors"].clone())
            .map_err(|e| format!("解析 vectors 失败: {e}"))?;
        let dim = data["dim"].as_u64().unwrap_or(0) as usize;
        let model = data["model"].as_str().unwrap_or(EMBED_MODEL).to_string();
        let backend = data["backend"].as_str().unwrap_or("onnx").to_string();
        let onnxruntime = data["onnxruntime"].as_str().map(|s| s.to_string());
        if raw_vectors.len() != batch.len() {
            return Err(format!(
                "worker 返回 {} 条向量，期望 {} 条",
                raw_vectors.len(),
                batch.len()
            ));
        }
        for vec in &raw_vectors {
            if vec.len() != dim || (dim != 0 && dim != EMBED_DIM) {
                return Err(format!("向量维度异常: got {} expected {dim}", vec.len()));
            }
        }
        vectors.extend(raw_vectors);
        if meta.is_none() {
            meta = Some(EmbedMeta {
                model,
                dim,
                backend,
                onnxruntime,
            });
        }
    }
    Ok(EmbedResult {
        vectors,
        meta: meta.unwrap_or(EmbedMeta {
            model: EMBED_MODEL.to_string(),
            dim: EMBED_DIM,
            backend: String::new(),
            onnxruntime: None,
        }),
    })
}

/// 便捷版本：不靠 kb 找仓库根。
pub fn embed_texts(texts: &[String]) -> Result<EmbedResult, String> {
    embed_texts_at(None, texts)
}

/// 对查询串求向量（自动加 BGE 中文 query 指令前缀）。
pub fn embed_query_at(kb: Option<&Path>, query: &str) -> Result<(Vec<f32>, EmbedMeta), String> {
    let text = format!("{QUERY_INSTRUCTION}{query}");
    let mut result = embed_texts_at(kb, std::slice::from_ref(&text))?;
    let vector = result
        .vectors
        .pop()
        .ok_or_else(|| "worker 未返回查询向量".to_string())?;
    Ok((vector, result.meta))
}

/// POC 行（嵌入构建所需字段）。
pub struct PocTextRow {
    pub id: i64,
    pub text: String,
    pub hash: String,
}

/// 读取所有 poc 的嵌入文本与哈希。
pub fn load_poc_texts(conn: &Connection) -> SqlResult<Vec<PocTextRow>> {
    let mut stmt = conn.prepare(
        "SELECT id, COALESCE(title,''), COALESCE(cve,''), COALESCE(component,''), \
                COALESCE(versions,''), COALESCE(tags,''), COALESCE(description,''), \
                COALESCE(content,'') FROM poc ORDER BY id",
    )?;
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let title: String = row.get(1)?;
        let cve: String = row.get(2)?;
        let component: String = row.get(3)?;
        let versions: String = row.get(4)?;
        let tags: String = row.get(5)?;
        let description: String = row.get(6)?;
        let content: String = row.get(7)?;
        let text = poc_embedding_text(
            &title,
            &cve,
            &component,
            &versions,
            &tags,
            &description,
            &content,
        );
        let hash = content_hash(&text);
        out.push(PocTextRow { id, text, hash });
    }
    Ok(out)
}

/// 嵌入汇总。
#[derive(Debug, Clone, Serialize)]
pub struct EmbedSummary {
    pub scanned: usize,
    pub pending: usize,
    pub embedded: usize,
    pub skipped: usize,
    pub model: String,
    pub dim: usize,
    pub backend: String,
    pub onnxruntime: Option<String>,
    pub updated_at: String,
}

/// 增量（或 `force` 全量）嵌入，写 [`EMBEDDING_TABLE`]。每批 64 条一次事务提交，
/// 中途失败时已提交的批次保留，重跑只会补剩余条目。
pub fn embed_all(
    conn: &Connection,
    kb: Option<&Path>,
    force: bool,
    limit: Option<usize>,
) -> Result<EmbedSummary, String> {
    ensure_embedding_table(conn).map_err(|e| format!("建 {EMBEDDING_TABLE} 失败: {e}"))?;
    let rows = load_poc_texts(conn).map_err(|e| format!("读取 poc 失败: {e}"))?;
    let scanned = rows.len();

    let mut existing: HashMap<i64, (String, String, i64)> = HashMap::new();
    {
        let mut stmt = conn
            .prepare(&format!(
                "SELECT poc_id, model, content_hash, dim FROM {EMBEDDING_TABLE}"
            ))
            .map_err(|e| e.to_string())?;
        let mut q = stmt.query([]).map_err(|e| e.to_string())?;
        while let Some(r) = q.next().map_err(|e| e.to_string())? {
            let id: i64 = r.get(0).map_err(|e| e.to_string())?;
            let model: String = r.get(1).map_err(|e| e.to_string())?;
            let hash: String = r.get(2).map_err(|e| e.to_string())?;
            let dim: i64 = r.get(3).map_err(|e| e.to_string())?;
            existing.insert(id, (model, hash, dim));
        }
    }

    let mut pending: Vec<&PocTextRow> = Vec::new();
    let mut skipped = 0usize;
    for row in &rows {
        let up_to_date = existing
            .get(&row.id)
            .map(|(model, hash, dim)| {
                model == EMBED_MODEL && hash == &row.hash && *dim == EMBED_DIM as i64
            })
            .unwrap_or(false);
        if !force && up_to_date {
            skipped += 1;
        } else {
            pending.push(row);
        }
    }
    if let Some(limit) = limit {
        pending.truncate(limit);
    }
    let pending_count = pending.len();
    let mut embedded = 0usize;
    let mut model = EMBED_MODEL.to_string();
    let mut dim = EMBED_DIM;
    let mut backend = String::new();
    let mut onnxruntime: Option<String> = None;

    for chunk in pending.chunks(MAX_EMBED_BATCH) {
        let texts: Vec<String> = chunk.iter().map(|r| r.text.clone()).collect();
        let result = embed_texts_at(kb, &texts)?;
        model = result.meta.model.clone();
        dim = result.meta.dim;
        backend = result.meta.backend.clone();
        onnxruntime = result.meta.onnxruntime.clone();
        let tx = conn
            .unchecked_transaction()
            .map_err(|e| format!("开启事务失败: {e}"))?;
        let updated_at = crate::util::now_iso_secs();
        for (row, vector) in chunk.iter().zip(result.vectors.iter()) {
            let blob = encode_vector(vector);
            tx.execute(
                &format!(
                    "INSERT INTO {EMBEDDING_TABLE}(poc_id, model, dim, content_hash, updated_at, vector) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
                     ON CONFLICT(poc_id) DO UPDATE SET model=excluded.model, dim=excluded.dim, \
                        content_hash=excluded.content_hash, updated_at=excluded.updated_at, \
                        vector=excluded.vector"
                ),
                params![
                    row.id,
                    result.meta.model,
                    result.meta.dim as i64,
                    row.hash,
                    updated_at,
                    blob
                ],
            )
            .map_err(|e| format!("写入 {} 失败: {e}", row.id))?;
            embedded += 1;
        }
        tx.commit().map_err(|e| format!("提交事务失败: {e}"))?;
    }
    Ok(EmbedSummary {
        scanned,
        pending: pending_count,
        embedded,
        skipped,
        model,
        dim,
        backend,
        onnxruntime,
        updated_at: crate::util::now_iso_secs(),
    })
}

/// 语义命中。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SemanticHit {
    pub poc_id: i64,
    pub score: f32,
}

/// 嵌入表状态（供 stats 展示）。
pub fn embedding_status(conn: &Connection) -> SqlResult<Option<(i64, String)>> {
    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
            params![EMBEDDING_TABLE],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if exists == 0 {
        return Ok(None);
    }
    conn.query_row(
        &format!("SELECT COUNT(*), COALESCE(MAX(model), '') FROM {EMBEDDING_TABLE}"),
        [],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
    )
    .map(Some)
}

/// 语义检索：对查询向量与表内所有向量暴力余弦，按分降序（同分按 poc_id 升序）。
pub fn semantic_scores(
    conn: &Connection,
    query_vec: &[f32],
    model: &str,
    limit: usize,
    min_score: f32,
) -> SqlResult<Vec<SemanticHit>> {
    if query_vec.is_empty() || limit == 0 {
        return Ok(Vec::new());
    }
    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
            params![EMBEDDING_TABLE],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if exists == 0 {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(&format!(
        "SELECT poc_id, dim, vector FROM {EMBEDDING_TABLE} WHERE model = ?1"
    ))?;
    let mut rows = stmt.query(params![model])?;
    let mut hits: Vec<SemanticHit> = Vec::new();
    while let Some(row) = rows.next()? {
        let poc_id: i64 = row.get(0)?;
        let dim: i64 = row.get(1)?;
        let blob: Vec<u8> = row.get(2)?;
        if dim as usize != query_vec.len() {
            continue;
        }
        let vec = decode_vector(&blob);
        if vec.len() != query_vec.len() {
            continue;
        }
        let score = cosine(query_vec, &vec);
        if score.is_finite() && score >= min_score {
            hits.push(SemanticHit { poc_id, score });
        }
    }
    hits.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.poc_id.cmp(&b.poc_id))
    });
    hits.truncate(limit);
    Ok(hits)
}

/// 混合检索结果项：BM25 命中（可选）+ 语义命中（可选）+ RRF 融合分。
#[derive(Debug, Clone)]
pub struct HybridItem {
    pub poc_id: i64,
    pub rrf_score: f32,
    pub bm25: Option<RankedHit>,
    pub semantic_score: Option<f32>,
    pub bm25_rank: Option<usize>,
    pub semantic_rank: Option<usize>,
}

#[derive(Clone)]
struct FuseRow {
    id: String,
    score: f32,
}

impl retrieval_fusion::FusionHit for FuseRow {
    fn fusion_id(&self) -> &str {
        &self.id
    }
    fn fusion_score(&self) -> f32 {
        self.score
    }
    fn set_fusion_score(&mut self, score: f32) {
        self.score = score;
    }
    fn set_fusion_source(&mut self) {}
    fn fusion_text(&self) -> &str {
        ""
    }
}

/// 两路 RRF 融合（BM25 分组排序 + 语义 top-N）。采用 [`retrieval_fusion::reciprocal_rank_fusion`]，
/// k=60；同分按融合 id（poc_id 数字串）升序，即 poc_id 升序（确定性）。
pub fn rrf_fuse(bm25: &[RankedHit], semantic: &[SemanticHit], limit: usize) -> Vec<HybridItem> {
    if limit == 0 {
        return Vec::new();
    }
    let bm25_map: HashMap<i64, &RankedHit> = bm25.iter().map(|h| (h.poc_id, h)).collect();
    let mut bm25_rank_map: HashMap<i64, usize> = HashMap::new();
    for (i, h) in bm25.iter().enumerate() {
        bm25_rank_map.entry(h.poc_id).or_insert(i + 1);
    }
    let sem_map: HashMap<i64, f32> = semantic.iter().map(|h| (h.poc_id, h.score)).collect();
    let mut sem_rank_map: HashMap<i64, usize> = HashMap::new();
    for (i, h) in semantic.iter().enumerate() {
        sem_rank_map.entry(h.poc_id).or_insert(i + 1);
    }
    let bm25_channel: Vec<FuseRow> = bm25
        .iter()
        .map(|h| FuseRow {
            id: h.poc_id.to_string(),
            score: h.score as f32,
        })
        .collect();
    let sem_channel: Vec<FuseRow> = semantic
        .iter()
        .map(|h| FuseRow {
            id: h.poc_id.to_string(),
            score: h.score,
        })
        .collect();
    let channels = [bm25_channel, sem_channel];
    retrieval_fusion::reciprocal_rank_fusion(&channels, limit, retrieval_fusion::DEFAULT_RRF_K)
        .into_iter()
        .filter_map(|row| {
            let poc_id: i64 = row.id.parse().ok()?;
            Some(HybridItem {
                poc_id,
                rrf_score: row.score,
                bm25: bm25_map.get(&poc_id).map(|h| (*h).clone()),
                semantic_score: sem_map.get(&poc_id).copied(),
                bm25_rank: bm25_rank_map.get(&poc_id).copied(),
                semantic_rank: sem_rank_map.get(&poc_id).copied(),
            })
        })
        .collect()
}

/// 可选重排：调 rerank worker 对 `texts`（id → text）打分，返回 id → score。
pub fn rerank_at(
    kb: Option<&Path>,
    query: &str,
    texts: &[(String, String)],
) -> Result<HashMap<String, f32>, String> {
    if texts.is_empty() {
        return Ok(HashMap::new());
    }
    let paths = worker_paths(kb)?;
    let model_dir = std::env::var("RERANK_MODEL_DIR").unwrap_or_else(|_| {
        paths
            .repo_root
            .join("models/bge-reranker-base-onnx")
            .to_string_lossy()
            .to_string()
    });
    let mut scores = HashMap::new();
    for batch in texts.chunks(64) {
        let items: Vec<serde_json::Value> = batch
            .iter()
            .map(|(id, text)| {
                let mut s = String::new();
                for ch in text.chars() {
                    if s.len() + ch.len_utf8() > 8 * 1024 {
                        break;
                    }
                    s.push(ch);
                }
                serde_json::json!({ "id": id, "text": s })
            })
            .collect();
        let data = run_worker_json(
            &paths,
            &paths.rerank_script,
            "rerank",
            &serde_json::json!({ "input": { "query": query, "texts": items } }),
            &[("RERANK_MODEL_DIR", model_dir.clone())],
        )?;
        let arr = data["scores"]
            .as_array()
            .ok_or_else(|| "rerank worker 未返回 scores".to_string())?;
        for item in arr {
            let id = item["id"].as_str().unwrap_or("").to_string();
            let score = item["score"].as_f64().unwrap_or(0.0) as f32;
            if !id.is_empty() {
                scores.insert(id, score);
            }
        }
    }
    Ok(scores)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranked(id: i64, score: f64) -> RankedHit {
        RankedHit {
            poc_id: id,
            score,
            coverage_score: 1.0,
            coverage: 1.0,
            title_coverage: 0.0,
            matched_groups: vec!["g".into()],
        }
    }

    #[test]
    fn vector_roundtrip_and_cosine() {
        let v = vec![0.6_f32, 0.8, 0.0];
        let blob = encode_vector(&v);
        assert_eq!(blob.len(), 12);
        assert_eq!(decode_vector(&blob), v);
        assert!((cosine(&v, &v) - 1.0).abs() < 1e-6);
        assert!((cosine(&v, &[0.6, 0.8, 0.0]) - 1.0).abs() < 1e-6);
        assert!(cosine(&v, &[0.0, 0.0, 0.0]).abs() < 1e-6);
        assert_eq!(cosine(&v, &[1.0]), 0.0);
        assert!(decode_vector(&[1, 2, 3]).is_empty());
    }

    #[test]
    fn content_hash_is_hex_and_stable() {
        let a = content_hash("abc");
        let b = content_hash("abc");
        let c = content_hash("abd");
        assert_eq!(a.len(), 64);
        assert!(a.chars().all(|ch| ch.is_ascii_hexdigit()));
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn embedding_text_puts_title_first_and_truncates_content() {
        let long_content = "字".repeat(MAX_POC_CHARS + 50);
        let text = poc_embedding_text("标题", "CVE-1", " comp ", "", "", "描述", &long_content);
        assert!(text.starts_with("标题\nCVE-1\ncomp\n描述\n"));
        let chars = text.chars().count();
        assert!(chars < MAX_POC_CHARS + 40, "{chars}");
    }

    #[test]
    fn embedding_table_and_status() {
        let conn = Connection::open_in_memory().unwrap();
        assert!(embedding_status(&conn).unwrap().is_none());
        ensure_embedding_table(&conn).unwrap();
        ensure_embedding_table(&conn).unwrap();
        let (count, model) = embedding_status(&conn).unwrap().unwrap();
        assert_eq!((count, model), (0, String::new()));
    }

    #[test]
    fn embedding_status_after_insert_and_semantic_scores() {
        let conn = Connection::open_in_memory().unwrap();
        ensure_embedding_table(&conn).unwrap();
        conn.execute(
            "INSERT INTO poc_embedding(poc_id,model,dim,content_hash,updated_at,vector) VALUES (?1,?2,?3,?4,?5,?6)",
            params![1_i64, EMBED_MODEL, 4_i64, "h", "t", encode_vector(&[1.0, 0.0, 0.0, 0.0])],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO poc_embedding(poc_id,model,dim,content_hash,updated_at,vector) VALUES (?1,?2,?3,?4,?5,?6)",
            params![2_i64, EMBED_MODEL, 4_i64, "h", "t", encode_vector(&[0.9, 0.1, 0.0, 0.0])],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO poc_embedding(poc_id,model,dim,content_hash,updated_at,vector) VALUES (?1,?2,?3,?4,?5,?6)",
            params![3_i64, EMBED_MODEL, 4_i64, "h", "t", encode_vector(&[0.0, 1.0, 0.0, 0.0])],
        )
        .unwrap();
        let hits = semantic_scores(&conn, &[1.0, 0.0, 0.0, 0.0], EMBED_MODEL, 10, 0.5).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].poc_id, 1);
        assert_eq!(hits[1].poc_id, 2);
        assert!(hits[0].score > hits[1].score);
        let none = semantic_scores(&conn, &[1.0, 0.0, 0.0, 0.0], "other-model", 10, 0.0).unwrap();
        assert!(none.is_empty());
    }

    #[test]
    fn rrf_fuse_merges_ids_and_orders_by_rrf() {
        let bm25 = vec![ranked(1, 3.0), ranked(2, 2.0), ranked(3, 1.0)];
        let sem = vec![
            SemanticHit {
                poc_id: 2,
                score: 0.9,
            },
            SemanticHit {
                poc_id: 4,
                score: 0.8,
            },
        ];
        let out = rrf_fuse(&bm25, &sem, 10);
        assert_eq!(out.len(), 4);
        // id=2 两路都有，RRF 分最高
        assert_eq!(out[0].poc_id, 2);
        assert_eq!(out[0].bm25_rank, Some(2));
        assert_eq!(out[0].semantic_rank, Some(1));
        assert!(out[0].rrf_score > out[1].rrf_score);
        // id=4 只来自语义
        let only_sem = out.iter().find(|h| h.poc_id == 4).unwrap();
        assert!(only_sem.bm25.is_none());
        assert_eq!(only_sem.semantic_rank, Some(2));
        // limit 截断
        let limited = rrf_fuse(&bm25, &sem, 2);
        assert_eq!(limited.len(), 2);
        assert_eq!(limited[0].poc_id, 2);
    }

    #[test]
    fn rrf_fuse_is_deterministic_on_tie() {
        let bm25 = vec![ranked(7, 1.0)];
        let sem = vec![SemanticHit {
            poc_id: 5,
            score: 0.5,
        }];
        let a = rrf_fuse(&bm25, &sem, 10);
        let b = rrf_fuse(&bm25, &sem, 10);
        assert_eq!(
            a.iter().map(|h| h.poc_id).collect::<Vec<_>>(),
            b.iter().map(|h| h.poc_id).collect::<Vec<_>>()
        );
        // 同分时 id 升序
        assert_eq!(a[0].poc_id, 5);
        assert_eq!(a[1].poc_id, 7);
    }
}
