//! rtis 只读源（子进程 Adapter；设计稿 §4.3 候选第二类红队面 + §12 复用
//! 对照 + 工具盘点:161 Adapter 纪律）。
//!
//! 红线：RTIS 本体零改动，只经 `rt` 二进制（crates/rtis-kit，`RT_HOME` = kit 目录）
//! 只读调用。**子命令、参数名、结果键、字段名一律来自 kit 目录下的
//! `adapter.json`**，本文件不含任何 RTIS 侧的字面量 —— 协议变更只改那份描述
//! 文件，内核不用跟着改、也不用重新编译（F5 C-1）。
//!
//! 2026-12-03 之前这里是 `python3 -I rt.py`；载体换过两次，协议面一直由
//! 描述文件承担。超时与失败语义按设计稿 §13.6 对齐
//! eri_adapter.py 先例：单次超时默认 5s、失败（超时/非零退出/坏 JSON）单次
//! 重试（每路最多 2 次尝试），两次失败即为「不可用」态，candidates 返回
//! 空集（设计稿 §9.2 第 4 条空结果合法，理由经 [`RtisStatus::Unavailable`]
//! 披露，审计随 P4-4 装配事件落）。

use crate::error::ContextBrokerError;
use crate::source::{Candidate, Content, ContextSource};
use crate::{ContentRef, ContextItemKind, ContextLayer, IntentQuery};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// 源 id（Manifest item source 词表成员，设计稿 §6.1 rtis）。
pub const RTIS_SOURCE_ID: &str = "rtis";

/// 默认单次尝试超时（eri_adapter.py 5s 先例，设计稿 §13.6）。
pub const RTIS_TIMEOUT: Duration = Duration::from_secs(5);

/// 每路最大尝试次数（eri_adapter.py「失败单次重试」口径）。
const MAX_ATTEMPTS: usize = 2;

/// rtis 源运行状态（三态回落的设计稿 §13.6 落面）。
#[derive(Debug, Clone, PartialEq)]
pub enum RtisStatus {
    /// 只读命中正常返回。
    Ok,
    /// 两次尝试后不可用（附原因；candidates 映射为空集）。
    Unavailable(String),
}

/// kit 对内核暴露的只读协议（`<kit>/adapter.json` 的解析结果）。
///
/// 内核只按这份描述驱动子进程：加子命令、改参数名、换结果键都只动描述文件。
#[derive(Debug, Clone, PartialEq)]
pub struct RtisProtocol {
    /// 检索子命令 argv 模板（占位符 `{query}` / `{limit}`）。
    pub search_argv: Vec<String>,
    /// 检索输出里结果数组所在的键。
    pub results_key: String,
    /// 取单条子命令 argv 模板（占位符 `{id}`）。
    pub get_argv: Vec<String>,
    /// 结果行里主键字段名。
    pub id_key: String,
    /// 结果行里标题字段名。
    pub title_key: String,
    /// 结果行里摘要字段名。
    pub summary_key: String,
    /// 结果行里「已验证」字段名（通路字段，健康分输入）。
    pub verified_key: String,
    /// 引用口径：ref_id 前缀（如 `kb:`）。
    pub ref_prefix: String,
    /// 引用口径：uri 模板（占位符 `{id}`）。
    pub uri_template: String,
}

/// 描述文件里出现内核读不懂的形状时的错误（区别于「kit 不可用」）。
#[derive(Debug, Clone, PartialEq)]
pub struct ProtocolError(pub String);

impl std::fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn need_str(obj: &Value, key: &str, where_: &str) -> Result<String, ProtocolError> {
    obj.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| {
            ProtocolError(format!(
                "adapter.json 的 {where_}.{key} 必须是非空字符串（描述文件与内核版本不匹配？）"
            ))
        })
}

fn need_argv(obj: &Value, key: &str, where_: &str) -> Result<Vec<String>, ProtocolError> {
    let arr = obj
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| ProtocolError(format!("adapter.json 的 {where_}.{key} 必须是字符串数组")))?;
    let mut out = Vec::with_capacity(arr.len());
    for v in arr {
        let s = v.as_str().ok_or_else(|| {
            ProtocolError(format!("adapter.json 的 {where_}.{key} 含非字符串元素"))
        })?;
        out.push(s.to_string());
    }
    if out.is_empty() {
        return Err(ProtocolError(format!(
            "adapter.json 的 {where_}.{key} 不能为空数组"
        )));
    }
    Ok(out)
}

/// 解析 `adapter.json`。`schema_version` 不认识就拒绝（宁可不可用，也不要
/// 按猜出来的协议跑）。
pub fn parse_protocol(raw: &str) -> Result<RtisProtocol, ProtocolError> {
    let doc: Value = serde_json::from_str(raw)
        .map_err(|e| ProtocolError(format!("adapter.json 不是合法 JSON: {e}")))?;
    let version = doc
        .get("schema_version")
        .and_then(Value::as_i64)
        .unwrap_or(-1);
    if version != 1 {
        return Err(ProtocolError(format!(
            "adapter.json 的 schema_version={version}，本内核只认 1"
        )));
    }
    let call = doc
        .get("call")
        .ok_or_else(|| ProtocolError("adapter.json 缺 call 对象".to_string()))?;
    let search = call
        .get("search")
        .ok_or_else(|| ProtocolError("adapter.json 缺 call.search".to_string()))?;
    let get = call
        .get("get")
        .ok_or_else(|| ProtocolError("adapter.json 缺 call.get".to_string()))?;
    let item = doc
        .get("item")
        .ok_or_else(|| ProtocolError("adapter.json 缺 item 对象".to_string()))?;
    Ok(RtisProtocol {
        search_argv: need_argv(search, "argv", "call.search")?,
        results_key: need_str(search, "results_key", "call.search")?,
        get_argv: need_argv(get, "argv", "call.get")?,
        id_key: need_str(item, "id_key", "item")?,
        title_key: need_str(item, "title_key", "item")?,
        summary_key: need_str(item, "summary_key", "item")?,
        verified_key: need_str(item, "verified_key", "item")?,
        ref_prefix: need_str(item, "ref_prefix", "item")?,
        uri_template: need_str(item, "uri_template", "item")?,
    })
}

/// 按模板填参：`{query}` / `{limit}` / `{id}`。
fn fill(template: &[String], pairs: &[(&str, String)]) -> Vec<String> {
    template
        .iter()
        .map(|part| {
            let mut s = part.clone();
            for (k, v) in pairs {
                s = s.replace(&format!("{{{k}}}"), v);
            }
            s
        })
        .collect()
}

/// RTIS 只读源（kit 目录 + 协议 + 超时；不持任何写路径）。
#[derive(Debug, Clone)]
pub struct RtisSource {
    kit_dir: PathBuf,
    /// 协议描述。`None` = kit 没给（或给了内核读不懂的版本），此时源以
    /// Unavailable 状态出现，而不是猜一套默认子命令去试。
    protocol: Option<RtisProtocol>,
    protocol_error: Option<String>,
    timeout: Duration,
}

/// 从环境解析 kit 目录（**没有默认值**）。
///
/// 装配点在 core 里，但 kit 装在哪里是部署事实，不是内核常量。写死
/// `integrations/rtis` 会让「没装 domain 的机器」看起来像装了（于是每条
/// 检索都走一遍失败路径），也会让「装在别处」的机器静默不可用（F5 C-4）。
/// 所以这里只认 `RIP_RTIS_DIR`，缺省 = 未安装 = 不激活。
pub fn kit_dir_from_env() -> Option<PathBuf> {
    std::env::var_os("RIP_RTIS_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir())
}

/// 解析 `rt` 二进制：`RTIS_RT_BIN` → `kit_dir/rt`（就地部署与假 kit 测试）
/// → 上溯 `target/{release,debug}/rt`。
///
/// 为什么把 `kit_dir/rt` 排在 target 之前：部署机只拷 kit 目录，那里没有
/// `target/`；测试也用它放假的 `rt`，避免依赖真实知识库。
pub fn resolve_rt_bin(kit_dir: &Path) -> Option<PathBuf> {
    if let Ok(p) = std::env::var("RTIS_RT_BIN") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let local = kit_dir.join("rt");
    if local.is_file() {
        return Some(local);
    }
    let mut dir = Some(kit_dir);
    for _ in 0..8 {
        let Some(d) = dir else { break };
        for profile in ["release", "debug"] {
            let cand = d.join("target").join(profile).join("rt");
            if cand.is_file() {
                return Some(cand);
            }
        }
        dir = d.parent();
    }
    None
}

impl RtisSource {
    /// 用 kit 目录构造（integrations/rtis；timeout 默认 5s）。
    ///
    /// 协议在构造时读一次 `<kit>/adapter.json`：读不到或读不懂就记下原因，
    /// 源以 Unavailable 出现。这样「kit 版本不匹配」会变成一条可读的降级
    /// 说明，而不是在某个子命令上莫名 exit 2。
    pub fn new(kit_dir: PathBuf) -> Self {
        let (protocol, protocol_error) = match std::fs::read_to_string(kit_dir.join("adapter.json"))
        {
            Ok(raw) => match parse_protocol(&raw) {
                Ok(p) => (Some(p), None),
                Err(e) => (None, Some(e.to_string())),
            },
            Err(e) => (
                None,
                Some(format!(
                    "kit 目录 {} 缺少 adapter.json: {e}",
                    kit_dir.display()
                )),
            ),
        };
        Self {
            kit_dir,
            protocol,
            protocol_error,
            timeout: RTIS_TIMEOUT,
        }
    }

    /// 当前生效的只读协议（构造时已解析；None = kit 未提供或版本不匹配）。
    pub fn protocol(&self) -> Option<&RtisProtocol> {
        self.protocol.as_ref()
    }

    /// 协议加载失败的原因（`protocol()` 为 None 时有值）。
    pub fn protocol_error(&self) -> Option<&str> {
        self.protocol_error.as_deref()
    }

    /// 覆盖默认超时（测试与慢环境用）。
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// 关键词检索（返回候选与三态状态）。
    ///
    /// 查询策略（本批实测冻结）：rt.py `--q` 的 FTS5 匹配对整串多词与
    /// CJK 混排命中为 0（「kingdee http 检查」「kingdee http」实测均 0，
    /// 单词 kingdee 实测 2），故按 resource-engine tokenize 词元逐查合并
    /// （至多 3 个词元，按 item_id 去重，顺序保持）；全部词元不可用且零
    /// 结果时返回 Unavailable（部分可用记 Ok，三态回落设计稿 §13.6）。
    pub fn search_with_status(&self, query: &str, limit: usize) -> (Vec<Candidate>, RtisStatus) {
        let query = query.trim();
        if query.is_empty() {
            return (Vec::new(), RtisStatus::Ok);
        }
        let mut tokens = resource_engine::tokenizer::tokenize(query);
        tokens.truncate(3);
        if tokens.is_empty() {
            tokens.push(query.to_string());
        }
        let Some(protocol) = self.protocol.as_ref() else {
            return (
                Vec::new(),
                RtisStatus::Unavailable(
                    self.protocol_error
                        .clone()
                        .unwrap_or_else(|| "kit 未提供 adapter.json".to_string()),
                ),
            );
        };
        let cap = limit.max(1);
        let mut merged: Vec<Candidate> = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut last_unavailable: Option<String> = None;
        for token in &tokens {
            let args = fill(
                &protocol.search_argv,
                &[("query", token.clone()), ("limit", cap.to_string())],
            );
            match self.run_json(&args) {
                Ok(value) => {
                    let results = value
                        .get(&protocol.results_key)
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    for row in &results {
                        if let Some(candidate) = result_to_candidate(row, protocol) {
                            if seen.insert(candidate.item_id.clone()) {
                                merged.push(candidate);
                            }
                        }
                    }
                }
                Err(reason) => {
                    last_unavailable = Some(reason.to_string());
                }
            }
        }
        if merged.is_empty() {
            if let Some(reason) = last_unavailable {
                return (Vec::new(), RtisStatus::Unavailable(reason));
            }
        }
        merged.truncate(cap);
        (merged, RtisStatus::Ok)
    }

    /// 取单条全文（L3 展开；子命令与参数名来自 kit 的 adapter.json）。
    pub fn get_poc(&self, poc_id: i64) -> Result<Value, ContextBrokerError> {
        let protocol = self
            .protocol
            .as_ref()
            .ok_or_else(|| ContextBrokerError::Source {
                source: RTIS_SOURCE_ID.to_string(),
                reason: self
                    .protocol_error
                    .clone()
                    .unwrap_or_else(|| "kit 未提供 adapter.json".to_string()),
            })?;
        let args = fill(&protocol.get_argv, &[("id", poc_id.to_string())]);
        self.run_json(&args)
    }

    /// 跑子进程并解析 stdout JSON（超时/非零退出/坏 JSON 单次重试；两次
    /// 失败报 Source 错误，eri_adapter.py:115-134 口径）。
    fn run_json(&self, args: &[String]) -> Result<Value, ContextBrokerError> {
        let mut last_reason = String::new();
        for attempt in 1..=MAX_ATTEMPTS {
            match run_with_timeout(&self.kit_dir, args, self.timeout) {
                Ok(output) => {
                    if !output.status.success() {
                        last_reason = format!(
                            "rt exited with {} (stderr: {})",
                            output.status,
                            String::from_utf8_lossy(&output.stderr).trim()
                        );
                    } else {
                        match serde_json::from_slice::<Value>(&output.stdout) {
                            Ok(value) => return Ok(value),
                            Err(e) => {
                                last_reason = format!("rt stdout is not valid JSON: {e}");
                            }
                        }
                    }
                }
                Err(reason) => {
                    last_reason = reason;
                }
            }
            if attempt < MAX_ATTEMPTS {
                // 重试间隔 ≥1s（低并发与频控纪律，AGENTS.md §3）。
                std::thread::sleep(Duration::from_secs(1));
            }
        }
        Err(ContextBrokerError::Source {
            source: RTIS_SOURCE_ID.to_string(),
            reason: format!("unavailable after {MAX_ATTEMPTS} attempts: {last_reason}"),
        })
    }
}

/// 带超时的子进程执行（std 无原生 timeout：spawn 后按 20ms 粒度轮询
/// wait，到点 kill；eri_adapter.py subprocess.run(timeout=) 的 std 落面）。
fn run_with_timeout(
    kit_dir: &std::path::Path,
    args: &[String],
    timeout: Duration,
) -> Result<std::process::Output, String> {
    let bin = resolve_rt_bin(kit_dir).ok_or_else(|| {
        format!(
            "rt 二进制不存在（找过 RTIS_RT_BIN、{}/rt、上溯 target/{{release,debug}}/rt）",
            kit_dir.display()
        )
    })?;
    let mut child = Command::new(&bin)
        .args(args)
        .current_dir(kit_dir)
        // kit 目录由 RT_HOME 显式指定：二进制不依赖 cwd 猜目录。
        .env("RT_HOME", kit_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn {}: {e}", bin.display()))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return child
                    .wait_with_output()
                    .map_err(|e| format!("collect output: {e}"))
                    .map(|mut out| {
                        out.status = status;
                        out
                    });
            }
            Ok(None) => {
                if started.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("timeout after {:.1}s", timeout.as_secs_f32()));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(format!("wait failed: {e}")),
        }
    }
}

/// 检索结果行到源级候选。字段名全部来自协议描述（引用口径按设计稿 §9.1：
/// source=rtis、ref_id=<ref_prefix><id>、uri 由模板展开）。
fn result_to_candidate(row: &Value, protocol: &RtisProtocol) -> Option<Candidate> {
    let poc_id = row.get(&protocol.id_key).and_then(Value::as_i64)?;
    let title = row
        .get(&protocol.title_key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let summary = row
        .get(&protocol.summary_key)
        .and_then(Value::as_str)
        .filter(|d| !d.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| title.clone());
    let verified = row
        .get(&protocol.verified_key)
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let _ = verified; // 通路字段：健康分输入随 P4-4 打分接线
    let ref_id = format!("{}{poc_id}", protocol.ref_prefix);
    let uri = protocol.uri_template.replace("{id}", &poc_id.to_string());
    Some(Candidate {
        item_id: ref_id.clone(),
        kind: ContextItemKind::Knowledge,
        layer: ContextLayer::L2,
        title,
        summary: summary.clone(),
        family: None,
        governance: None,
        quality_grade: None,
        reference: ContentRef {
            source: RTIS_SOURCE_ID.to_string(),
            ref_id,
            ref_version: None,
            content_hash: None,
            uri: Some(uri),
        },
        est_tokens: crate::est_tokens(&summary),
    })
}

impl ContextSource for RtisSource {
    fn id(&self) -> &str {
        RTIS_SOURCE_ID
    }

    fn candidates(
        &self,
        q: &IntentQuery,
        limit: usize,
    ) -> Result<Vec<Candidate>, ContextBrokerError> {
        // 查询词取归一化全文（rt.py FTS5 + 失败降级 LIKE，TOOL-INVENTORY §8
        // 冒烟口径：「kingdee HTTP 检查」类任务直送）。不可用态映射空集
        // （设计稿 §9.2 第 4 条），状态经 search_with_status 披露。
        let (candidates, _status) = self.search_with_status(&q.text_normalized, limit);
        Ok(candidates)
    }

    fn load(&self, r: &ContentRef) -> Result<Content, ContextBrokerError> {
        if r.source != RTIS_SOURCE_ID {
            return Err(ContextBrokerError::Source {
                source: RTIS_SOURCE_ID.to_string(),
                reason: format!("ref source {:?} is not rtis", r.source),
            });
        }
        let prefix = self
            .protocol
            .as_ref()
            .map(|p| p.ref_prefix.as_str())
            .unwrap_or("kb:");
        let poc_id = r
            .ref_id
            .strip_prefix(prefix)
            .and_then(|id| id.parse::<i64>().ok())
            .ok_or_else(|| ContextBrokerError::Source {
                source: RTIS_SOURCE_ID.to_string(),
                reason: format!("ref_id {:?} is not {prefix}<id>", r.ref_id),
            })?;
        let value = self.get_poc(poc_id)?;
        let body = serde_json::to_string(&value).map_err(|e| ContextBrokerError::Source {
            source: RTIS_SOURCE_ID.to_string(),
            reason: format!("serialize kit get payload: {e}"),
        })?;
        let uri = self
            .protocol
            .as_ref()
            .map(|p| p.uri_template.replace("{id}", &poc_id.to_string()))
            .unwrap_or_else(|| format!("rtis://poc/{poc_id}"));
        Ok(Content {
            reference: ContentRef {
                uri: Some(uri),
                ..r.clone()
            },
            est_tokens: crate::est_tokens(&body),
            body,
        })
    }
}
