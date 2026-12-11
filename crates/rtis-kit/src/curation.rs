//! `curation/*.py` 的 Rust 等价实现（1130 行 Python → 本模块）。
//!
//! 五个子命令，对应原五个脚本：
//!
//! | 原脚本 | 本模块 |
//! |---|---|
//! | `import_skills.py` | [`import_skills`] |
//! | `link_skills.py` | [`link_skills`] + [`PAIRS`] |
//! | `poc_assessment.py` | [`validate_poc_assessment`] 等三个校验器 |
//! | `validate_overlay.py` | [`validate_overlay`] |
//! | `search_overlay.py` | [`search_overlay`] |
//!
//! 纪律：`k_meta_overlay.json` 是 RIP 侧只读投影，**不改源库**；校验器只在内存里
//! 判定，唯一写库动作是 `import_skills` / `link_skills`（且都幂等）。

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::{json, Map, Value};

use crate::paths;
use crate::poc;

// ─────────────────────────────────────────────────────────── 路径

/// `curation/` 目录（`k_meta_overlay.json` 就在这里）。
pub fn curation_dir() -> PathBuf {
    paths::kit_home().join("curation")
}

/// overlay 文件路径。
pub fn overlay_path() -> PathBuf {
    curation_dir().join("k_meta_overlay.json")
}

/// 仓库根（`<repo>/integrations/rtis/curation/x.py` 的 `parents[3]`）。
///
/// 由 `kit_home()` 反推而不是向上找 `.git`：overlay 里的 `source_path` /
/// `evidence_refs` 都是相对**仓库根**写的，推错一层会让所有路径校验静默通过。
pub fn repo_root() -> PathBuf {
    let kit = paths::kit_home();
    kit.parent()
        .and_then(|p| p.parent())
        .map(|p| p.to_path_buf())
        .unwrap_or(kit)
}

/// 工作区根（仓库根的上一级）。`evidence_refs` 允许落在仓库外但在工作区内。
pub fn workspace_root() -> PathBuf {
    repo_root()
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(repo_root)
}

fn read_json(path: &Path) -> Result<Value, String> {
    let raw =
        std::fs::read_to_string(path).map_err(|e| format!("读不了 {}: {e}", path.display()))?;
    serde_json::from_str(&raw).map_err(|e| format!("{} 不是合法 JSON: {e}", path.display()))
}

/// 规范化路径（用于「是否在某个目录内」的判定）。
///
/// 先试 `canonicalize()`（能解掉符号链接），失败则**词法**折掉 `.` / `..`。
/// 不能直接回退成原样：`root.join("../../etc/passwd")` 的字符串前缀仍是 root，
/// `starts_with` 会判成「在仓库内」，越界检查整条失效（Python 的 `Path.resolve()`
/// 是非严格模式，对不存在的路径也照样折 `..`，这里必须对齐）。
fn norm(p: &Path) -> PathBuf {
    if let Ok(c) = p.canonicalize() {
        return c;
    }
    let mut out = PathBuf::new();
    for comp in p.components() {
        match comp {
            std::path::Component::ParentDir => {
                // 已经到根就不再回退，和 canonicalize 的行为一致
                if !out.pop() {
                    out.push("/");
                }
            }
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Python `repr()` 的可见形态（字符串用单引号、None 写作 `None`）。
fn py_val_repr(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => "None".into(),
        Some(Value::String(s)) => format!("'{s}'"),
        Some(Value::Bool(true)) => "True".into(),
        Some(Value::Bool(false)) => "False".into(),
        Some(other) => other.to_string(),
    }
}

/// Python `repr(tuple)` —— sqlite `fetchone()` 返回的是行元组，`{row!r}` 会带尾逗号。
fn py_row_repr(code: Option<&str>) -> String {
    match code {
        Some(c) => format!("('{c}',)"),
        None => "None".into(),
    }
}

/// `candidate` 是否等于或在 `root` 之下。
fn within(root: &Path, candidate: &Path) -> bool {
    let r = norm(root);
    let c = norm(candidate);
    c == r || c.starts_with(&r)
}

// ─────────────────────────────────────────────────────────── import_skills

/// frontmatter 里这几把键不参与 tags（它们是结构字段，不是检索词）。
///
/// 保留成常量是给读代码的人一份口径：`tokens()` 只被喂 description / whenToUse /
/// role 三个字段，本来就不含这些键；写在这里是为了下次有人想「把整个 frontmatter
/// 都塞进 tags」时能先看到这条约束。原 Python 版同样定义了但未引用。
#[allow(dead_code)]
const STRUCT_KEYS: [&str; 5] = ["name", "description", "whenToUse", "role", "enabled"];

/// 停用词：skill 正文里高频但无区分度的词。写进 tags 会让每个 skill 互相撞车。
const STOP_WORDS: [&str; 20] = [
    "the", "and", "for", "with", "test", "testing", "方法", "流程", "步骤", "测试", "检查", "确认",
    "前置", "命令", "用法", "说明", "注意", "参考", "目标", "工具",
];

/// 一个 skill 文件解析结果。
#[derive(Debug, Clone, PartialEq)]
pub struct Skill {
    pub file: String,
    pub name: String,
    pub description: String,
    pub when_to_use: String,
    pub role: String,
    pub body: String,
}

fn front_matter_re() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)^---\n(.*?)\n---\n").unwrap())
}

/// 读一个 skill 文件。
pub fn parse_skill(path: &Path) -> Result<Skill, String> {
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("读不了 {}: {e}", path.display()))?;
    let mut meta: BTreeMap<String, String> = BTreeMap::new();
    let mut body = text.clone();
    if let Some(m) = front_matter_re().captures(&text) {
        let head = m.get(1).map(|g| g.as_str()).unwrap_or("");
        for line in head.lines() {
            if let Some((k, v)) = line.split_once(':') {
                meta.insert(k.trim().to_string(), v.trim().to_string());
            }
        }
        body = text[m.get(0).map(|g| g.end()).unwrap_or(0)..].to_string();
    }
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let name = meta
        .get("name")
        .filter(|s| !s.is_empty())
        .cloned()
        .unwrap_or(stem);
    Ok(Skill {
        file: path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default(),
        name,
        description: meta.get("description").cloned().unwrap_or_default(),
        when_to_use: meta.get("whenToUse").cloned().unwrap_or_default(),
        role: meta.get("role").cloned().unwrap_or_default(),
        body,
    })
}

fn ascii_word_re() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[a-zA-Z][a-zA-Z0-9_-]{2,}").unwrap())
}

fn cjk_run_re() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[\x{4e00}-\x{9fff}]+").unwrap())
}

/// 从描述/whenToUse 抽 tags：ASCII 词 + CJK 2-gram，去停用词、去重、限长 24。
pub fn tokens(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let add = |raw: &str, out: &mut Vec<String>, seen: &mut HashSet<String>| {
        let tok = raw.trim().to_lowercase();
        if tok.chars().count() < 2 || STOP_WORDS.contains(&tok.as_str()) || seen.contains(&tok) {
            return;
        }
        seen.insert(tok.clone());
        out.push(tok);
    };
    for m in ascii_word_re().find_iter(text) {
        add(m.as_str(), &mut out, &mut seen);
    }
    for m in cjk_run_re().find_iter(text) {
        let run: Vec<char> = m.as_str().chars().collect();
        for i in 0..run.len().saturating_sub(1) {
            let pair: String = run[i..i + 2].iter().collect();
            add(&pair, &mut out, &mut seen);
        }
    }
    out.truncate(24);
    out
}

/// 标题取「冒号前的主题词」。
///
/// 为什么要短：`poc.title` 在检索里权重 3.0，是全字段最高的一档。125 个 skill 的
/// description 都是「当目标为 X、需要 Y…」这种长句，原样当 title 会把「当/目标/需要」
/// 也顶到 3.0 权重上，直接稀释其它条目的排序。
pub fn short_title(desc: &str, name: &str) -> String {
    let head = desc
        .split(['：', ':'])
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if head.chars().count() >= 6 {
        return head.chars().take(120).collect();
    }
    name.to_string()
}

/// skill → `poc::add_poc` 的入参。字段取舍见模块注释的口径 1~3。
pub fn build_row(sk: &Skill) -> Map<String, Value> {
    let mut tags: Vec<String> = Vec::new();
    for src in [&sk.description, &sk.when_to_use, &sk.role] {
        tags.extend(tokens(src));
    }
    // role 是词表枚举，单独留一个精确 tag 放最前
    if !sk.role.is_empty() {
        tags.insert(0, sk.role.clone());
    }
    let mut dedup: Vec<String> = Vec::new();
    for t in tags {
        if !dedup.contains(&t) {
            dedup.push(t);
        }
    }
    let mut m = Map::new();
    m.insert(
        "title".into(),
        json!(short_title(&sk.description, &sk.name)),
    );
    // 文档 P1-4 要求 `code = 'skill:' + <名>`，验收命令按这个前缀找条目
    m.insert("code".into(), json!(format!("skill:{}", sk.name)));
    m.insert("kind".into(), json!("Skill"));
    m.insert("category".into(), json!("other"));
    m.insert("source".into(), json!("manual"));
    m.insert("verified".into(), json!(1));
    m.insert("verified_note".into(), json!("方法论，无实测要求"));
    m.insert("tags".into(), json!(dedup.join(",")));
    m.insert("content".into(), json!(sk.body));
    m.insert(
        "description".into(),
        json!(take_chars(&sk.description, 2000)),
    );
    m.insert("usage".into(), json!(take_chars(&sk.when_to_use, 2000)));
    m.insert("language".into(), json!("markdown"));
    m
}

/// `build_row` 的字段书写顺序（原 Python dict 的插入序）。
///
/// `--dry-run` 是给人看「这次要写什么」的，字段顺序应与源的书写顺序一致；
/// serde_json::Map 是 BTreeMap，直接序列化会变成字母序（category/code/content…），
/// 对着看很别扭。所以这一行手拼。
const ROW_ORDER: [&str; 12] = [
    "title",
    "code",
    "kind",
    "category",
    "source",
    "verified",
    "verified_note",
    "tags",
    "content",
    "description",
    "usage",
    "language",
];

/// 按 `ROW_ORDER` 拼一行紧凑 JSON。
fn dry_line(row: &Map<String, Value>) -> String {
    let mut parts: Vec<String> = Vec::new();
    for k in ROW_ORDER {
        if let Some(v) = row.get(k) {
            let val = match v {
                Value::String(s) => rtis_search::util::py_json(&Value::String(take_chars(s, 80))),
                other => rtis_search::util::py_json(other),
            };
            parts.push(format!("\"{k}\": {val}"));
        }
    }
    format!("{{{}}}", parts.join(", "))
}

fn take_chars(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// `import_skills.py` 主流程。返回 `(total, created, updated, failed)`。
pub fn import_skills(
    dry_run: bool,
    only: &str,
    out: Option<&Path>,
) -> Result<(usize, usize, usize, usize), String> {
    let dir = paths::skills_dir();
    if !dir.is_dir() {
        return Err(format!("skills 目录不存在: {}", dir.display()));
    }
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map_err(|e| format!("读不了 {}: {e}", dir.display()))?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map(|x| x == "md").unwrap_or(false))
        .filter(|p| {
            only.is_empty()
                || p.file_name()
                    .map(|n| n.to_string_lossy().contains(only))
                    .unwrap_or(false)
        })
        .collect();
    files.sort();
    if files.is_empty() {
        return Err("没有匹配的 skill 文件".into());
    }

    let (mut created, mut updated, mut failed) = (0usize, 0usize, 0usize);
    let mut records: Vec<Value> = Vec::new();
    for path in &files {
        let sk = parse_skill(path)?;
        let row = build_row(&sk);
        let code = row
            .get("code")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if dry_run {
            println!("{}", dry_line(&row));
            records.push(json!({"code": code, "dry_run": true}));
            continue;
        }
        match poc::add_poc(&row) {
            Ok(res) => {
                let is_created = res
                    .get("created")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if is_created {
                    created += 1;
                } else {
                    updated += 1;
                }
                records.push(json!({
                    "code": code,
                    "id": res.get("id"),
                    "created": is_created,
                    "k_meta": res.get("k_meta").and_then(|k| k.get("normalized_type")),
                }));
            }
            Err(e) => {
                // 单条失败不拖垮整批
                failed += 1;
                records.push(json!({"code": code, "ok": false, "error": e}));
                eprintln!("FAIL {code}: {e}");
            }
        }
    }

    if !dry_run {
        println!(
            "{}",
            rtis_search::util::py_json_ordered(&[
                ("ok", json!(failed == 0)),
                ("total", json!(files.len())),
                ("created", json!(created)),
                ("updated", json!(updated)),
                ("failed", json!(failed)),
            ])
        );
    }
    if let Some(p) = out {
        let pretty = serde_json::to_string_pretty(&Value::Array(records)).unwrap_or_default();
        std::fs::write(p, pretty).map_err(|e| format!("写不了 {}: {e}", p.display()))?;
    }
    Ok((files.len(), created, updated, failed))
}

// ─────────────────────────────────────────────────────────── link_skills

/// 一个 skill ↔ POC 配对。
pub struct Pair {
    pub skill: &'static str,
    pub frag: &'static str,
    pub confidence: f64,
    pub why: &'static str,
}

/// 人工判断过的 skill ↔ POC 配对（原 `link_skills.py` 的 `PAIRS`）。
///
/// `(skill 名, poc code 的唯一子串, 置信度, 依据)`。poc 用 code 子串定位而不是写死
/// 900xxx 数字 id —— id 随重建漂移，code 才是稳定键。依据（`why`）是这份数据的
/// 存在理由：没有依据的边等于垃圾边，`related_pocs` 那一列就没人看。
pub const PAIRS: [(&str, &str, f64, &str); 55] = [
    (
        "hunt-file-upload",
        "easyimage-2.8.5-unauth-upload",
        0.9,
        "该 POC 是五层校验绕过矩阵里「后缀白名单只看客户端 sign」的实测样本",
    ),
    (
        "hunt-file-upload",
        "rule-image-upload-reencode-kills-webshell",
        0.9,
        "上传后能否执行取决于服务端是否重编码，这条规则是矩阵里的判定闸门",
    ),
    (
        "file-handling",
        "easyimage-downphp-three-state-oracle",
        0.8,
        "下载/导出面的三态 oracle 是 file-handling 里「下载端点判读」的实例",
    ),
    (
        "hunt-ssrf",
        "ueditor-catchimage-未授权-ssrf-dns-rebinding",
        0.9,
        "catchimage 是 SSRF 注入面的典型（图片抓取），且演示了 DNS rebinding 绕私网黑名单",
    ),
    (
        "hunt-ssrf",
        "rule-ffmpeg-ssrf-three-paths-blocked-by-own-whitelist",
        0.85,
        "反知识：ffmpeg 三条经典 SSRF 路被自身协议白名单挡住，是「先证否再投入」的样本",
    ),
    (
        "ssrf-internal-network",
        "ueditor-catchimage-未授权-ssrf-dns-rebinding",
        0.8,
        "从 SSRF 到内网端口 oracle 的完整链条",
    ),
    (
        "hunt-idor",
        "rule-signed-url-not-bound-to-identity",
        0.9,
        "签名 URL 只绑资源不绑身份 = IDOR 的一种，这是判定三步法",
    ),
    (
        "hunt-idor",
        "unauth-user-detail-endpoint-full-pii-enumeration",
        0.85,
        "自增 id 全量枚举是 IDOR 最朴素的形态",
    ),
    (
        "hunt-idor",
        "zeai-photo-blur-bypass",
        0.75,
        "客户端打码而非服务端鉴权，属对象级授权缺失",
    ),
    (
        "auth-access-control",
        "明文身份-cookie-伪造",
        0.9,
        "cookie 无签名即完成鉴权，是 auth-access-control 里「会话凭据不可伪造」的反例",
    ),
    (
        "auth-access-control",
        "sso-gateway-401-host-injection-redirect-uri",
        0.8,
        "SSO 网关的 Host 注入落在认证链上",
    ),
    (
        "hunt-ato",
        "明文身份-cookie-伪造",
        0.85,
        "零口令伪造超管会话 = 完整接管链的终点",
    ),
    (
        "hunt-ato",
        "ezviz-oauth-http-plaintext-login",
        0.75,
        "明文登录页是接管链的入口面",
    ),
    (
        "hunt-jwt-crypto",
        "rule-zero-cred-session-forge-frontend-crypto",
        0.8,
        "会话凭据由前端 JS 构造 ⇒ 等价于 alg=none 的算法面缺陷",
    ),
    (
        "hunt-oauth",
        "ezviz-oauth-host-header-login-redirect",
        0.75,
        "OAuth 登录入口的 Host 头注入直接改写跳转目标",
    ),
    (
        "hunt-business-logic",
        "rule-error-response-as-price-oracle",
        0.9,
        "错误响应回显计费字段 → 系统性挖计费缺陷，是逻辑漏洞的高价值形态",
    ),
    (
        "hunt-business-logic",
        "rule-paywall-guards-text-not-media",
        0.85,
        "付费墙只护文本不护媒体，属「同一资源两条鉴权路径」的逻辑缺口",
    ),
    (
        "hunt-business-logic",
        "xingqyh-icu-充值下单",
        0.85,
        "rechargeAmount 与 itemId 解耦 = 金额校验缺失的实测样本",
    ),
    (
        "hunt-fintech-graphql",
        "rule-error-response-as-price-oracle",
        0.7,
        "金融场景下价格字段篡改点识别与该规则同源",
    ),
    (
        "hunt-api-misconfig",
        "rule-422-is-body-validation-not-missing-auth",
        0.9,
        "422 ≠ 免鉴权，是 API 配置缺陷里最常见的误判，必须配这条规则一起读",
    ),
    (
        "hunt-api-misconfig",
        "bff-聚合器未授权批量投递",
        0.8,
        "BFF 聚合器匿名基线判定属 API 配置面的未授权投递",
    ),
    (
        "hunt-shadow-api",
        "bff-聚合器未授权批量投递",
        0.7,
        "未登记的内部聚合接口就是影子 API 的典型",
    ),
    (
        "unauth-exploit",
        "unauth-user-detail-endpoint-full-pii-enumeration",
        0.8,
        "零鉴权端点全量枚举是未授权利用链的第一跳",
    ),
    (
        "unauth-path-key-hunt",
        "ueditor-php-控制器未授权",
        0.75,
        "控制器未授权 + config 泄露，路径不在主站 JS 里，靠独立探测拿到",
    ),
    (
        "hunt-rce",
        "thinkphp-5.0.x-rce",
        0.85,
        "无需 think 字面量的 RCE 判据，属命令执行面",
    ),
    (
        "hunt-rce",
        "thinkphp-5.0.24-反序列化-pop-链",
        0.8,
        "POP 链最终落到任意函数调用",
    ),
    (
        "hunt-deserialization",
        "thinkphp-5.0.24-反序列化-pop-链",
        0.9,
        "POP 链构造是该 skill 的核心手法，这条是可直接回放的实例",
    ),
    (
        "hunt-deserialization",
        "fastjson-无外带探测三步判据",
        0.85,
        "无外带探测是判定入口是否真的可达的第一个闸门",
    ),
    (
        "framework-fastjson",
        "fastjson-无外带探测三步判据",
        0.9,
        "该 POC 就是 fastjson 专项的探测流程本体",
    ),
    (
        "framework-thinkphp",
        "thinkphp-5.0.x-rce",
        0.85,
        "ThinkPHP 专项的版本指纹 → 利用链起点",
    ),
    (
        "framework-thinkphp",
        "thinkphp-后台隐藏-send_code-动作",
        0.8,
        "隐藏动作绕过图形码发短信，是 ThinkPHP 后台面的实例",
    ),
    (
        "hunt-sms-ratelimit",
        "thinkphp-后台隐藏-send_code-动作",
        0.85,
        "绕过图形码直接下发 = 频控与验证码双防线同时失效",
    ),
    (
        "hunt-sms-ratelimit",
        "zeai-婚恋-cms-图形点选验证码可程序化绕过",
        0.8,
        "挑战与答案同源下发 ⇒ 短信通道对脚本完全开放",
    ),
    (
        "hunt-captcha-bypass",
        "zeai-婚恋-cms-图形点选验证码可程序化绕过",
        0.9,
        "该 POC 是「答案同源下发」这类验证码机制缺陷的教科书样本",
    ),
    (
        "hunt-captcha-bypass",
        "注册域白名单与验证码一次性",
        0.8,
        "验证码一次性失效的行为指纹判定",
    ),
    (
        "hunt-race-condition",
        "xingqyh-icu-充值下单",
        0.65,
        "金额校验缺失常与并发条件组合成「重复兑现」",
    ),
    (
        "hunt-source-leak",
        "ezviz-oauth-jsp-error-source-leak",
        0.85,
        "未认证异常页泄露 JSP 源码片段，是 source-leak 的典型触发面",
    ),
    (
        "hunt-source-leak",
        "rule-source-leak-severity",
        0.85,
        "源码片段泄露的定级上限必须配套读，否则会虚报",
    ),
    (
        "hunt-source-leak",
        "Git-源码目录暴露检测",
        0.8,
        ".git/HEAD 非破坏检测是目录暴露面的标准探针",
    ),
    (
        "hunt-host-header",
        "ezviz-oauth-host-header-login-redirect",
        0.9,
        "Host 头注入改写登录跳转 Location，是该 skill 的目标形态之一",
    ),
    (
        "hunt-host-header",
        "sso-gateway-401-host-injection-redirect-uri",
        0.8,
        "401 处理器的 X-Forwarded-Host 注入属同一族",
    ),
    (
        "hunt-open-redirect",
        "rule-401-location-injection-limits",
        0.85,
        "Location 头注入的可利用性上限，是开放重定向定级的边界",
    ),
    (
        "hunt-path-traversal",
        "easyimage-downphp-three-state-oracle",
        0.85,
        "后置扩展名白名单把 LFI 退化成三态 oracle，是该 skill 的高阶判读",
    ),
    (
        "recon-pipeline",
        "playbook-cdn-fronted-origin-bypass-full-chain",
        0.85,
        "该 playbook 就是侦察流水线的下游消费者：从重定向泄露到源站",
    ),
    (
        "web-fingerprint",
        "rule-edge-vs-origin",
        0.85,
        "边缘/前置/源站三分类是指纹识别必须先过的第一关",
    ),
    (
        "hunt-subdomain-takeover",
        "rule-dangling-cdn-custom-domain-takeover-candidate",
        0.9,
        "NXDOMAIN + CNAME 残留指向 CDN 自定义域 = 悬空候选，是该 skill 的核心判据",
    ),
    (
        "cloud-infra-supply-chain",
        "zeai-婚恋-cms-真人认证证件影像落在公网静态目录",
        0.75,
        "对象存储/静态目录未鉴权属云资产暴露面",
    ),
    (
        "passive-recon",
        "case-src-programs-2026-11",
        0.6,
        "SRC 范围登记是被动侦察的前置输入",
    ),
    (
        "triage-validation",
        "rule-uniform-body-catchall-false-positive",
        0.85,
        "字节级相同响应体 ⇒ 不可测，这是提交前七问里「真实性」的判据",
    ),
    (
        "triage-validation",
        "网关统一-200-错误响应导致的假阳性",
        0.85,
        "网关统一 200 是最常见的假阳性来源",
    ),
    (
        "evidence-hygiene",
        "rule-src-scope-gate",
        0.75,
        "范围闸门决定了证据能不能用；越界证据等于没有证据",
    ),
    (
        "evidence-hygiene",
        "rule-domain-family-attribution-five-gates",
        0.8,
        "域名归族五项判据是「这条证据属于谁」的取证纪律",
    ),
    (
        "bb-methodology",
        "playbook-cdn-fronted-origin-bypass-full-chain",
        0.7,
        "总纲里的非线性工作流需要一个可回放的完整链做参照",
    ),
    (
        "source-code-audit",
        "method-static-asset-server-side-injection-forensics",
        0.75,
        "静态资源投毒的只读取证法属代码审计的产物面",
    ),
    (
        "miniprogram-security",
        "case-ai-creation-saas-attack-surface-map",
        0.7,
        "AI 创作 SaaS 的上传→生成攻击面地图可作小程序云开发的类比参照",
    ),
];

/// 把 `PAIRS` 转成可迭代视图（保留常量数组形态，便于与 Python 逐条对账）。
pub fn pairs() -> Vec<Pair> {
    PAIRS
        .iter()
        .map(|(s, f, c, w)| Pair {
            skill: s,
            frag: f,
            confidence: *c,
            why: w,
        })
        .collect()
}

/// `link_skills.py` 主流程。返回 `(ok, miss, dup, total)`。
pub fn link_skills(dry_run: bool) -> Result<(usize, usize, usize, i64), String> {
    let conn = poc::connect()?;
    // code 片段 → 完整 code
    let resolve = |frag: &str| -> Result<Option<String>, String> {
        let mut stmt = conn
            .prepare("SELECT code FROM poc WHERE code LIKE ? ORDER BY length(code) LIMIT 2")
            .map_err(|e| e.to_string())?;
        let rows: Vec<String> = stmt
            .query_map([format!("%{frag}%")], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?
            .filter_map(|r| r.ok())
            .collect();
        if rows.is_empty() {
            return Ok(None);
        }
        if rows.len() > 1 {
            eprintln!("  歧义 '{frag}' → {:?}，取第一条", rows);
        }
        Ok(rows.first().cloned())
    };

    let (mut ok, mut miss, mut dup) = (0usize, 0usize, 0usize);
    for p in pairs() {
        let src = format!("skill:{}", p.skill);
        let has_skill: bool = conn
            .query_row("SELECT 1 FROM poc WHERE code = ?", [&src], |_| Ok(true))
            .unwrap_or(false);
        if !has_skill {
            eprintln!("SKIP 无此 skill: {src}");
            miss += 1;
            continue;
        }
        let Some(dst) = resolve(p.frag)? else {
            eprintln!("SKIP 无匹配 POC: {}", p.frag);
            miss += 1;
            continue;
        };
        if dry_run {
            println!(
                "  {src} → {dst}  ({})  {}",
                p.confidence,
                take_chars(p.why, 40)
            );
            ok += 1;
            continue;
        }
        let n = conn
            .execute(
                "INSERT OR IGNORE INTO k_relation (src, dst, type, confidence, note) VALUES (?,?,?,?,?)",
                rusqlite::params![src, dst, "recommends", p.confidence, p.why],
            )
            .map_err(|e| format!("写 k_relation 失败: {e}"))?;
        if n == 0 {
            dup += 1;
        } else {
            ok += 1;
        }
    }
    if !dry_run {
        conn.execute("COMMIT", []).ok();
    }
    let total: i64 = conn
        .query_row("SELECT COUNT(*) FROM k_relation", [], |r| r.get(0))
        .unwrap_or(0);
    println!(
        "{}插入 {ok} / 跳过 {miss} / 已存在 {dup}；k_relation 现有 {total} 条",
        if dry_run { "[dry] " } else { "" }
    );
    Ok((ok, miss, dup, total))
}

// ─────────────────────────────────────────────────────────── poc_assessment

/// 未评估态的显式声明（原 `ASSESSMENT_DEFAULTS`）。少一个键就是「假装评过了」，
/// 所以这里要求**整对象相等**，不是子集匹配。
pub fn assessment_defaults() -> Value {
    json!({
        "schema_version": 1,
        "evidence_completeness": "not_assessed",
        "artifact_validity": "not_assessed",
        "remediation_status": "unknown",
        "license_status": "unknown",
    })
}

const EVIDENCE_COMPLETENESS: [&str; 3] = ["not_assessed", "incomplete", "complete"];
const ARTIFACT_VALIDITY: [&str; 6] = [
    "not_assessed",
    "candidate",
    "valid",
    "invalid",
    "superseded",
    "disputed",
];
const REMEDIATION_STATUS: [&str; 6] = [
    "unknown",
    "affected",
    "fixed",
    "partially_fixed",
    "not_applicable",
    "disputed",
];
const LICENSE_STATUS: [&str; 6] = [
    "unknown",
    "identified",
    "verified",
    "restricted",
    "prohibited",
    "disputed",
];
const REVIEW_STATUS: [&str; 3] = ["candidate", "approved", "rejected"];
const ARTIFACT_KINDS: [&str; 8] = [
    "source",
    "reproduction",
    "raw_request_response",
    "negative_control",
    "independent_reproduction",
    "advisory",
    "license",
    "other",
];

fn iso_re() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    // 年-月-日T时:分[:秒[.小数]]，后接 Z 或 ±HH:MM。Python 的 fromisoformat 更宽松
    // （接受空格分隔符），这里收紧到 RFC 3339 可见形态 —— 时间戳是取证字段，
    // 放宽松只会让「随手写了个 2026-12-02」这种半成品混进来。
    RE.get_or_init(|| {
        Regex::new(r"^\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}(:\d{2}(\.\d+)?)?(Z|[+-]\d{2}:\d{2})$")
            .unwrap()
    })
}

/// ISO-8601 且必须带时区。
pub fn validate_iso_timestamp(value: Option<&Value>, field: &str) -> Result<(), String> {
    let Some(Value::String(s)) = value else {
        return Err(format!("{field} must be a non-empty ISO-8601 timestamp"));
    };
    if s.trim().is_empty() {
        return Err(format!("{field} must be a non-empty ISO-8601 timestamp"));
    }
    if !iso_re().is_match(s.trim()) {
        return Err(format!("{field} must be an ISO-8601 timestamp"));
    }
    Ok(())
}

/// `poc_assessment_defaults` 必须逐字段等于未评估态。
pub fn validate_assessment_defaults(value: Option<&Value>) -> Result<(), String> {
    let want = assessment_defaults();
    if value != Some(&want) {
        return Err("poc_assessment_defaults must declare the explicit unassessed states".into());
    }
    Ok(())
}

fn sha256_hex(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(path)
        .map_err(|e| format!("cannot hash evidence artifact {}: {e}", path.display()))?;
    let mut h = Sha256::new();
    h.update(&bytes);
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// 本地证据产物的 SHA-256 必须与声明一致。
pub fn validate_local_artifact_hash(path: &Path, expected: &str) -> Result<(), String> {
    let actual = sha256_hex(path)?;
    if actual != expected {
        return Err(format!(
            "evidence artifact SHA-256 mismatch: {}",
            path.display()
        ));
    }
    Ok(())
}

fn non_empty_str(v: Option<&Value>) -> Option<&str> {
    v.and_then(|x| x.as_str()).filter(|s| !s.trim().is_empty())
}

fn arr(v: Option<&Value>) -> Option<&Vec<Value>> {
    v.and_then(|x| x.as_array())
}

/// `poc_assessment` 的完整校验（原 `validate_poc_assessment`）。
///
/// 规则密度高且彼此耦合：`complete` 要求清单齐全、`valid` 要求复现三步、
/// 任何「有主张」的评估都要求 reviewer 与 assessed_at。少一条规则，
/// 就会出现「状态写着 valid、实际只有一句话」的条目。
pub fn validate_poc_assessment(value: &Value, has_missing_evidence: bool) -> Result<(), String> {
    if !value.is_object() {
        return Err("poc_assessment must be an object".into());
    }
    let get = |k: &str| value.get(k);

    let states: [(&str, String, &[&str]); 4] = [
        (
            "evidence_completeness",
            get("evidence_completeness")
                .and_then(|v| v.as_str())
                .unwrap_or("not_assessed")
                .to_string(),
            &EVIDENCE_COMPLETENESS,
        ),
        (
            "artifact_validity",
            get("artifact_validity")
                .and_then(|v| v.as_str())
                .unwrap_or("not_assessed")
                .to_string(),
            &ARTIFACT_VALIDITY,
        ),
        (
            "remediation_status",
            get("remediation_status")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown")
                .to_string(),
            &REMEDIATION_STATUS,
        ),
        (
            "license_status",
            get("license_status")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown")
                .to_string(),
            &LICENSE_STATUS,
        ),
    ];
    for (field, state, allowed) in &states {
        if get(field).map(|v| !v.is_string()).unwrap_or(false) || !allowed.contains(&state.as_str())
        {
            return Err(format!("invalid {field}: '{state}'"));
        }
    }
    let completeness = states[0].1.as_str();
    let validity = states[1].1.as_str();
    let remediation = states[2].1.as_str();
    let license_status = states[3].1.as_str();

    let refs: Vec<String> = match get("evidence_refs") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) => {
            let mut out = Vec::new();
            for r in a {
                match r.as_str() {
                    Some(s) if !s.trim().is_empty() => out.push(s.to_string()),
                    _ => {
                        return Err(
                            "poc_assessment.evidence_refs must be an array of non-empty strings"
                                .into(),
                        )
                    }
                }
            }
            out
        }
        _ => {
            return Err("poc_assessment.evidence_refs must be an array of non-empty strings".into())
        }
    };
    if refs.len() != refs.iter().collect::<HashSet<_>>().len() {
        return Err("poc_assessment.evidence_refs must be unique".into());
    }
    let ref_set: HashSet<&str> = refs.iter().map(|s| s.as_str()).collect();

    let artifacts: &[Value] = match get("evidence_artifacts") {
        None | Some(Value::Null) => &[],
        Some(Value::Array(a)) => a.as_slice(),
        _ => return Err("poc_assessment.evidence_artifacts must be an array".into()),
    };
    let mut artifact_refs: HashSet<String> = HashSet::new();
    for artifact in artifacts {
        if !artifact.is_object() {
            return Err("poc_assessment evidence artifact must be an object".into());
        }
        let refv = artifact.get("ref");
        let Some(r) = non_empty_str(refv) else {
            return Err("poc_assessment evidence artifact requires ref".into());
        };
        if r.starts_with("http://") || r.starts_with("https://") {
            return Err(
                "evidence_artifacts must reference local bytes so SHA-256 can be verified; \
                 use evidence_refs for remote provenance URLs"
                    .into(),
            );
        }
        if !artifact_refs.insert(r.to_string()) {
            return Err(format!(
                "duplicate poc_assessment evidence artifact ref: {r}"
            ));
        }
        let digest = artifact
            .get("sha256")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let hex_ok = digest.len() == 64
            && digest
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c));
        if !hex_ok {
            return Err(format!(
                "evidence artifact sha256 must be 64 lowercase hex characters: {r}"
            ));
        }
        let kind = artifact.get("kind").and_then(|v| v.as_str()).unwrap_or("");
        if !ARTIFACT_KINDS.contains(&kind) {
            return Err(format!("invalid evidence artifact kind for {r}: '{kind}'"));
        }
        validate_iso_timestamp(artifact.get("captured_at"), &format!("captured_at for {r}"))?;
    }
    let art_set: HashSet<&str> = artifact_refs.iter().map(|s| s.as_str()).collect();
    if !art_set.is_subset(&ref_set) {
        return Err("every hashed evidence artifact must also appear in evidence_refs".into());
    }

    let checklist: &[Value] = match get("evidence_checklist") {
        None | Some(Value::Null) => &[],
        Some(Value::Array(a)) => a.as_slice(),
        _ => return Err("poc_assessment.evidence_checklist must be an array".into()),
    };
    let mut checklist_items: HashSet<String> = HashSet::new();
    let mut checklist_missing = false;
    let mut has_present = false;
    for item in checklist {
        if !item.is_object() {
            return Err("poc_assessment evidence checklist item must be an object".into());
        }
        let req = match non_empty_str(item.get("requirement")) {
            Some(r) if !checklist_items.contains(r) => r,
            _ => return Err("evidence checklist requirements must be non-empty and unique".into()),
        };
        checklist_items.insert(req.to_string());
        let state = item.get("status").and_then(|v| v.as_str()).unwrap_or("");
        if !matches!(state, "present" | "missing" | "not_applicable") {
            return Err(format!(
                "invalid evidence checklist status for {req}: '{state}'"
            ));
        }
        if state == "missing" {
            checklist_missing = true;
        }
        if state == "present" {
            has_present = true;
            let item_refs = match item.get("evidence_refs") {
                Some(Value::Array(a)) if !a.is_empty() => a,
                _ => {
                    return Err(format!(
                        "present evidence checklist item requires hashed evidence_refs: {req}"
                    ))
                }
            };
            for r in item_refs {
                let Some(s) = r.as_str() else {
                    return Err(format!(
                        "present evidence checklist item requires hashed evidence_refs: {req}"
                    ));
                };
                if !ref_set.contains(s) || !art_set.contains(s) {
                    return Err(format!(
                        "present evidence checklist item requires hashed evidence_refs: {req}"
                    ));
                }
            }
        }
    }

    if completeness == "complete"
        && (has_missing_evidence
            || checklist_missing
            || checklist.is_empty()
            || !has_present
            || refs.is_empty()
            || artifacts.is_empty())
    {
        return Err(
            "complete evidence assessment requires a full checklist, no declared gaps, \
             evidence_refs and hashed artifacts"
                .into(),
        );
    }
    if completeness == "incomplete" && !(has_missing_evidence || checklist_missing) {
        return Err(
            "incomplete evidence assessment requires an explicit missing-evidence item".into(),
        );
    }
    let claimed_validity = matches!(validity, "valid" | "invalid" | "superseded" | "disputed");
    let actual_result = non_empty_str(get("actual_result"));
    if claimed_validity && (refs.is_empty() || artifacts.is_empty() || actual_result.is_none()) {
        return Err(format!(
            "{validity} artifact validity requires evidence_refs, hashed artifacts and actual_result"
        ));
    }
    if validity == "valid" {
        let conditions = arr(get("reproduction_conditions"));
        let steps = arr(get("reproduction_steps"));
        let ok_strs = |v: Option<&Vec<Value>>| -> bool {
            match v {
                Some(a) if !a.is_empty() => a
                    .iter()
                    .all(|x| x.as_str().map(|s| !s.trim().is_empty()).unwrap_or(false)),
                _ => false,
            }
        };
        if !ok_strs(conditions)
            || !ok_strs(steps)
            || non_empty_str(get("expected_result")).is_none()
        {
            return Err(
                "valid artifact assessment requires reproduction conditions, steps and expected_result"
                    .into(),
            );
        }
    }

    let remediation_claim = remediation != "unknown";
    if remediation_claim {
        let product = non_empty_str(get("affected_product"));
        let versions = arr(get("affected_versions"));
        let versions_ok = match versions {
            Some(a) if !a.is_empty() => {
                a.iter()
                    .all(|v| v.as_str().map(|s| !s.trim().is_empty()).unwrap_or(false))
                    && a.len()
                        == a.iter()
                            .filter_map(|v| v.as_str())
                            .collect::<HashSet<_>>()
                            .len()
            }
            _ => false,
        };
        if product.is_none() || !versions_ok || refs.is_empty() || artifacts.is_empty() {
            return Err(format!(
                "{remediation} remediation assessment requires product, versions and hashed evidence"
            ));
        }
    }
    if license_status != "unknown"
        && (non_empty_str(get("license_expression")).is_none()
            || refs.is_empty()
            || artifacts.is_empty())
    {
        return Err(format!(
            "{license_status} license assessment requires an expression and hashed evidence"
        ));
    }

    let claimed = completeness != "not_assessed"
        || claimed_validity
        || remediation_claim
        || license_status != "unknown";
    if claimed {
        validate_iso_timestamp(get("assessed_at"), "poc_assessment.assessed_at")?;
        if non_empty_str(get("reviewer")).is_none() {
            return Err("assessed POC claims require a reviewer".into());
        }
    }

    let review_status = get("review_status")
        .and_then(|v| v.as_str())
        .unwrap_or("candidate");
    if !REVIEW_STATUS.contains(&review_status) {
        return Err(format!(
            "invalid poc_assessment review_status: '{review_status}'"
        ));
    }
    if matches!(review_status, "approved" | "rejected") {
        if non_empty_str(get("reviewer")).is_none() || non_empty_str(get("review_reason")).is_none()
        {
            return Err(format!(
                "{review_status} POC assessment requires reviewer and review_reason"
            ));
        }
        validate_iso_timestamp(get("reviewed_at"), "poc_assessment.reviewed_at")?;
        if review_status == "approved" && !claimed {
            return Err("cannot approve a POC assessment without an assessed claim".into());
        }
    }
    Ok(())
}

// ─────────────────────────────────────────────────────────── search_overlay

/// `search_overlay.py` 的过滤条件。
#[derive(Debug, Default, Clone)]
pub struct OverlayFilter {
    pub evidence_levels: Vec<String>,
    pub lifecycle: Option<String>,
    pub category: Option<String>,
    pub dedup_status: Option<String>,
    pub missing_evidence: bool,
    pub relation_poc: Option<String>,
}

fn str_at(v: Option<&Value>) -> String {
    v.and_then(|x| x.as_str()).unwrap_or("").to_string()
}

/// 只读检索 overlay（`k_meta_overlay.json`）。
///
/// 输出与 Python 版一致：`{count, knowledge_ids, entries}`，紧凑 JSON。
pub fn search_overlay(filter: &OverlayFilter) -> Result<Value, String> {
    let data = read_json(&overlay_path())?;
    let all = data
        .get("entries")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut entries: Vec<Value> = all.clone();

    if !filter.evidence_levels.is_empty() {
        let want: HashSet<&str> = filter.evidence_levels.iter().map(|s| s.as_str()).collect();
        entries.retain(|e| want.contains(str_at(e.get("evidence_level")).as_str()));
    }
    if let Some(lc) = &filter.lifecycle {
        entries.retain(|e| str_at(e.get("lifecycle")) == *lc);
    }
    if let Some(cat) = &filter.category {
        let needle = cat.to_lowercase();
        entries.retain(|e| {
            str_at(e.get("original_category"))
                .to_lowercase()
                .contains(&needle)
        });
    }
    if let Some(ds) = &filter.dedup_status {
        entries.retain(|e| str_at(e.get("dedup_status")) == *ds);
    }
    if filter.missing_evidence {
        // Python 判的是真值：非空数组、非空串、true 都算
        entries.retain(|e| match e.get("missing_evidence") {
            Some(Value::Array(a)) => !a.is_empty(),
            Some(Value::String(s)) => !s.is_empty(),
            Some(Value::Bool(b)) => *b,
            _ => false,
        });
    }
    if let Some(rel) = &filter.relation_poc {
        // 允许传 knowledge_id（数字串）或直接传 code
        let code = all
            .iter()
            .find(|e| {
                e.get("knowledge_id")
                    .map(|k| k.to_string().trim_matches('"') == rel.as_str())
                    .unwrap_or(false)
            })
            .map(|e| str_at(e.get("code")))
            .unwrap_or_else(|| rel.clone());
        let relations = data
            .get("relations")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let mut matched: HashSet<String> = HashSet::new();
        for edge in &relations {
            let src = str_at(edge.get("src"));
            let dst = str_at(edge.get("dst"));
            if src == code {
                matched.insert(dst);
            } else if dst == code {
                matched.insert(src);
            }
        }
        entries.retain(|e| matched.contains(&str_at(e.get("code"))));
    }

    let ids: Vec<Value> = entries
        .iter()
        .map(|e| e.get("knowledge_id").cloned().unwrap_or(Value::Null))
        .collect();
    Ok(json!({
        "count": entries.len(),
        "knowledge_ids": ids,
        "entries": entries,
    }))
}

// ─────────────────────────────────────────────────────────── validate_overlay

const LEVELS: [&str; 5] = ["K0", "K1", "K2", "K3", "K4"];
const LIFECYCLES: [&str; 8] = [
    "Discovered",
    "Candidate",
    "Researched",
    "Lab-validated",
    "Field-validated",
    "Verified",
    "Deprecated",
    "Rejected",
];
const RELATION_TYPES: [&str; 8] = [
    "supports",
    "contradicts",
    "requires",
    "supersedes",
    "derived_from",
    "uses_tool",
    "has_case",
    "recommends",
];

/// `urlparse` 的 scheme/netloc 判定（只用于 http(s) 溯源 URL 的形状校验）。
fn url_shape(s: &str) -> Option<(String, String)> {
    let (scheme, rest) = s.split_once("://")?;
    let netloc = rest.split(['/', '?', '#']).next().unwrap_or("");
    Some((scheme.to_lowercase(), netloc.to_string()))
}

/// 把 `ref` 里 `#fragment` 去掉再按仓库根拼绝对路径。
fn ref_path(base: &Path, r: &str) -> PathBuf {
    let local = r.split('#').next().unwrap_or(r);
    base.join(local)
}

/// Python dict repr（`{'K0': 3, 'K1': 1}`），只用于那三行统计输出。
fn py_dict(items: &[(String, usize)]) -> String {
    let body: Vec<String> = items.iter().map(|(k, v)| format!("'{k}': {v}")).collect();
    format!("{{{}}}", body.join(", "))
}

/// `validate_overlay.py`：不写源库，只判定 overlay 是否可发布。
///
/// 返回人读的 PASS 摘要；任一条不过返回 `Err("FAIL: ...")` 形态的文案。
/// 这里的规则密度是整批 curation 脚本里最高的 —— 每条 fail 都对应一种
/// 「看着像评过了、其实证据不够」的历史事故。
pub fn validate_overlay() -> Result<String, String> {
    let root = repo_root();
    let ws = workspace_root();
    let db = paths::kb_path();
    let data = read_json(&overlay_path())?;

    if data.get("schema_version").and_then(|v| v.as_i64()) != Some(1) {
        return Err("schema_version must be 1".into());
    }
    validate_assessment_defaults(data.get("poc_assessment_defaults"))?;
    let entries = data
        .get("entries")
        .and_then(|v| v.as_array())
        .ok_or("entries, external_entities and relations must be arrays")?;
    let relations = data
        .get("relations")
        .and_then(|v| v.as_array())
        .ok_or("entries, external_entities and relations must be arrays")?;
    let external = match data.get("external_entities") {
        None => &Vec::new(),
        Some(Value::Array(a)) => a,
        _ => return Err("entries, external_entities and relations must be arrays".into()),
    };

    let conn = rusqlite::Connection::open_with_flags(
        &db,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
    )
    .map_err(|e| format!("打不开知识库（只读）{}: {e}", db.display()))?;

    let mut seen: HashSet<i64> = HashSet::new();
    for e in entries {
        let kid = match e.get("knowledge_id").and_then(|v| v.as_i64()) {
            Some(k) => k,
            None => {
                return Err(format!(
                    "invalid or duplicate knowledge_id: {}",
                    py_val_repr(e.get("knowledge_id"))
                ))
            }
        };
        if !seen.insert(kid) {
            return Err(format!("invalid or duplicate knowledge_id: {kid}"));
        }
        let code = str_at(e.get("code"));
        let got: Option<String> = conn
            .query_row("SELECT code FROM poc WHERE id = ?", [kid], |r| r.get(0))
            .ok();
        if got.as_deref() != Some(code.as_str()) {
            return Err(format!(
                "POC id/code mismatch for {kid}: expected '{code}', got {}",
                py_row_repr(got.as_deref())
            ));
        }
        let has_meta: bool = conn
            .query_row("SELECT 1 FROM k_meta WHERE knowledge_id = ?", [kid], |_| {
                Ok(true)
            })
            .unwrap_or(false);
        if has_meta {
            return Err(format!(
                "RTIS already has authoritative k_meta for {kid}; remove overlay row"
            ));
        }

        let level = str_at(e.get("evidence_level"));
        let lifecycle = str_at(e.get("lifecycle"));
        if !LEVELS.contains(&level.as_str()) || !LIFECYCLES.contains(&lifecycle.as_str()) {
            return Err(format!(
                "invalid level/lifecycle for {kid}: '{level}'/'{lifecycle}'"
            ));
        }
        let sources: Vec<String> = match e.get("source_urls") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(a)) => a.iter().map(|v| str_at(Some(v))).collect(),
            _ => return Err(format!("source_urls must be an array: {kid}")),
        };
        let refs: Vec<String> = match e.get("evidence_refs") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(a)) => a.iter().map(|v| str_at(Some(v))).collect(),
            _ => Vec::new(),
        };
        let envs = match e.get("environment_refs") {
            Some(Value::Array(a)) => a
                .iter()
                .map(|v| str_at(Some(v)))
                .collect::<HashSet<String>>(),
            _ => HashSet::new(),
        };
        let truthy = |k: &str| -> bool {
            match e.get(k) {
                Some(Value::Bool(b)) => *b,
                Some(Value::String(s)) => !s.is_empty(),
                Some(Value::Array(a)) => !a.is_empty(),
                Some(Value::Number(_)) => true,
                Some(Value::Object(o)) => !o.is_empty(),
                _ => false,
            }
        };
        match level.as_str() {
            "K1" if sources.is_empty() => return Err(format!("K1 requires source_urls: {kid}")),
            "K2" if refs.is_empty() => return Err(format!("K2 requires evidence_refs: {kid}")),
            "K3" if refs.is_empty() || !truthy("experiment_ref") || !truthy("rerun_ref") => {
                return Err(format!(
                    "K3 requires evidence_refs, experiment_ref and rerun_ref: {kid}"
                ))
            }
            "K4" if envs.len() < 2 => {
                return Err(format!(
                    "K4 requires at least two distinct environment_refs: {kid}"
                ))
            }
            _ => {}
        }
        match lifecycle.as_str() {
            "Researched" if sources.is_empty() && refs.is_empty() => {
                return Err(format!(
                    "Researched requires a source document or URL: {kid}"
                ))
            }
            "Lab-validated" if !truthy("experiment_ref") || !truthy("rerun_ref") => {
                return Err(format!(
                    "Lab-validated requires reproducible experiment references: {kid}"
                ))
            }
            "Field-validated" if !truthy("outcome_ref") => {
                return Err(format!(
                    "Field-validated requires a structured outcome_ref: {kid}"
                ))
            }
            "Verified" if !truthy("human_review_ref") || envs.len() < 2 => {
                return Err(format!(
                    "Verified requires human_review_ref and two distinct environments: {kid}"
                ))
            }
            _ => {}
        }
        if e.get("redact_verified_note").and_then(|v| v.as_bool()) == Some(true)
            && non_empty_str(e.get("redacted_verified_note")).is_none()
        {
            return Err(format!(
                "redact_verified_note requires a non-empty redacted_verified_note: {kid}"
            ));
        }
        for url in &sources {
            match url_shape(url) {
                Some((scheme, netloc))
                    if (scheme == "http" || scheme == "https") && !netloc.is_empty() => {}
                _ => return Err(format!("invalid upstream source URL: {kid}: '{url}'")),
            }
        }
        if sources.len() != sources.iter().collect::<HashSet<_>>().len() {
            return Err(format!("duplicate upstream source URLs: {kid}"));
        }
        if let Some(sp) = non_empty_str(e.get("source_path")) {
            let cand = root.join(sp);
            if !within(&root, &cand) {
                return Err(format!("source_path escapes repository: {kid}: {sp}"));
            }
            if !cand.exists() {
                return Err(format!("source_path does not exist: {kid}: {sp}"));
            }
        }
        if let Some(sc) = non_empty_str(e.get("source_commit")) {
            let out = crate::proc::run(
                &[
                    "git".to_string(),
                    "cat-file".to_string(),
                    "-e".to_string(),
                    format!("{sc}^{{commit}}"),
                ],
                std::time::Duration::from_secs(30),
                Some(&root),
            )
            .map_err(|e| format!("git 调用失败: {e}"))?;
            if out.code != 0 {
                return Err(format!(
                    "source_commit is not present in repository history: {kid}: {sc}"
                ));
            }
        }
        if let Some(si) = e.get("source_integrity") {
            let s = str_at(Some(si));
            if !si.is_null() && !matches!(s.as_str(), "complete" | "partial" | "missing") {
                return Err(format!("invalid source_integrity for {kid}: '{s}'"));
            }
            if s == "missing" {
                let empty = match e.get("missing_evidence") {
                    Some(Value::Array(a)) => a.is_empty(),
                    _ => true,
                };
                if empty {
                    return Err(format!(
                        "missing source_integrity requires explicit missing_evidence: {kid}"
                    ));
                }
            }
        }
        for (field, allowed) in [
            (
                "verification_result",
                &[
                    "candidate_not_verified",
                    "historical_evidence_supported",
                    "not_applicable",
                ][..],
            ),
            (
                "dedup_status",
                &[
                    "independent",
                    "related-family",
                    "duplicate_candidate",
                    "duplicate",
                ][..],
            ),
            (
                "independent_knowledge_status",
                &["independent", "family-member", "duplicate"][..],
            ),
        ] {
            if let Some(v) = e.get(field) {
                if !v.is_null() && !allowed.contains(&str_at(Some(v)).as_str()) {
                    return Err(format!("invalid {field} for {kid}: '{}'", str_at(Some(v))));
                }
            }
        }
        if let Some(Value::Array(me)) = e.get("missing_evidence") {
            if !me.is_empty() && !truthy("review_gate") {
                return Err(format!(
                    "missing_evidence requires an actionable review_gate: {kid}"
                ));
            }
        }
        if let Some(assessment) = e.get("poc_assessment") {
            if !assessment.is_null() {
                let has_missing = match e.get("missing_evidence") {
                    Some(Value::Array(a)) => !a.is_empty(),
                    _ => false,
                };
                validate_poc_assessment(assessment, has_missing)
                    .map_err(|m| format!("POC assessment for {kid}: {m}"))?;
                for r in assessment
                    .get("evidence_refs")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default()
                {
                    let s = str_at(Some(&r));
                    if s.starts_with("http://") || s.starts_with("https://") {
                        match url_shape(&s) {
                            Some((scheme, netloc)) if scheme == "https" && !netloc.is_empty() => {}
                            _ => {
                                return Err(format!(
                                    "assessment evidence URL must be HTTPS: {kid}: {s}"
                                ))
                            }
                        }
                        continue;
                    }
                    let cand = ref_path(&root, &s);
                    if !within(&ws, &cand) || !cand.is_file() {
                        return Err(format!(
                            "assessment evidence ref does not resolve inside workspace: {kid}: {s}"
                        ));
                    }
                }
                for artifact in assessment
                    .get("evidence_artifacts")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default()
                {
                    let r = str_at(artifact.get("ref"));
                    if r.starts_with("http://") || r.starts_with("https://") {
                        match url_shape(&r) {
                            Some((scheme, netloc)) if scheme == "https" && !netloc.is_empty() => {}
                            _ => {
                                return Err(format!(
                                    "evidence artifact URL must be HTTPS: {kid}: {r}"
                                ))
                            }
                        }
                        continue;
                    }
                    let cand = ref_path(&root, &r);
                    if !within(&ws, &cand) || !cand.is_file() {
                        return Err(format!(
                            "evidence artifact does not resolve inside workspace: {kid}: {r}"
                        ));
                    }
                    validate_local_artifact_hash(&cand, &str_at(artifact.get("sha256")))
                        .map_err(|m| format!("POC assessment for {kid}: {m}"))?;
                }
            }
        }
        for r in &refs {
            if r.starts_with("http://") || r.starts_with("https://") {
                continue;
            }
            let cand = ref_path(&root, r);
            if !within(&ws, &cand) {
                return Err(format!("evidence ref escapes workspace: {kid}: {r}"));
            }
            if !cand.is_file() {
                return Err(format!("evidence ref does not exist: {kid}: {r}"));
            }
        }
        for url in &sources {
            if !url.starts_with("https://") {
                return Err(format!("source URL must be HTTPS: {kid}: '{url}'"));
            }
        }
    }

    // 关系端点可以指向两类东西：overlay 里还没退休的条目，以及**已经在
    // `k_meta` 里落地的知识卡**。后者是 2026-12-03 补上的 —— overlay 条目
    // 迁进 k_meta 后会从 overlay 里退休，若只认 overlay，已迁走的卡片会让
    // 所有指向它的关系变成「unresolved source」，校验从此恒红。
    let mut entry_codes: HashSet<String> = entries.iter().map(|e| str_at(e.get("code"))).collect();
    if let Ok(con) = poc::connect() {
        if let Ok(mut stmt) =
            con.prepare("SELECT p.code FROM k_meta m JOIN poc p ON p.id = m.knowledge_id")
        {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                for code in rows.flatten() {
                    entry_codes.insert(code);
                }
            }
        }
    }
    let mut external_codes: HashSet<String> = HashSet::new();
    for entity in external {
        let code = str_at(entity.get("code"));
        if code.trim().is_empty() || entry_codes.contains(&code) || external_codes.contains(&code) {
            return Err(format!(
                "invalid or duplicate external entity code: '{code}'"
            ));
        }
        if !truthy_field(entity, "entity_type") || !truthy_field(entity, "title") {
            return Err(format!(
                "external entity requires entity_type and title: {code}"
            ));
        }
        external_codes.insert(code);
    }

    for edge in relations {
        let ty = str_at(edge.get("type"));
        if !RELATION_TYPES.contains(&ty.as_str()) {
            return Err(format!("unsupported relation type: {}", py_map_repr(edge)));
        }
        let conf = edge
            .get("confidence")
            .and_then(|v| v.as_f64())
            .unwrap_or(-1.0);
        if !(0.0..=1.0).contains(&conf) {
            return Err(format!(
                "invalid relation confidence: {}",
                py_map_repr(edge)
            ));
        }
        let src = str_at(edge.get("src"));
        let dst = str_at(edge.get("dst"));
        if src.is_empty() || dst.is_empty() || src == dst {
            return Err(format!("invalid relation endpoints: {}", py_map_repr(edge)));
        }
        if !entry_codes.contains(&src) && !external_codes.contains(&src) {
            return Err(format!("unresolved relation source: {src}"));
        }
        if !entry_codes.contains(&dst) && !external_codes.contains(&dst) {
            return Err(format!("unresolved relation target: {dst}"));
        }
    }

    let mut level_counts: Vec<(String, usize)> = LEVELS
        .iter()
        .map(|k| {
            (
                k.to_string(),
                entries
                    .iter()
                    .filter(|e| str_at(e.get("evidence_level")) == *k)
                    .count(),
            )
        })
        .collect();
    level_counts.sort();
    let mut lc_counts: BTreeMap<String, usize> = BTreeMap::new();
    for e in entries {
        *lc_counts.entry(str_at(e.get("lifecycle"))).or_insert(0) += 1;
    }
    let lc_vec: Vec<(String, usize)> = lc_counts.into_iter().collect();

    Ok(format!(
        "PASS: {} curation entries; {} external entities; {} resolved relations; source DB read-only\nEvidence levels: {}\nLifecycles: {}",
        entries.len(),
        external.len(),
        relations.len(),
        py_dict(&level_counts),
        py_dict(&lc_vec),
    ))
}

fn truthy_field(v: &Value, k: &str) -> bool {
    match v.get(k) {
        Some(Value::String(s)) => !s.trim().is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(_)) => true,
        _ => false,
    }
}

/// 关系边的字段书写顺序（`k_meta_overlay.json` 里的既有顺序）。
///
/// `serde_json::Map` 在未启用 `preserve_order` 时是 BTreeMap，直接迭代会按字母序
/// 打出 `{'confidence': .., 'dst': .., 'src': .., 'type': ..}`，与 Python 的插入序
/// 不同。启用 `preserve_order` 是 workspace 级 feature，会改变全仓 serde_json 的
/// 内存布局，代价远大于这条诊断文案 —— 所以在这里钉一份本格式的字段顺序。
const EDGE_KEY_ORDER: [&str; 5] = ["src", "dst", "type", "confidence", "note"];

/// Python dict repr（`{k!r}` 用单引号），用于 fail 文案里的边。
fn py_map_repr(v: &Value) -> String {
    let Some(m) = v.as_object() else {
        return format!("{v}");
    };
    let mut keys: Vec<&String> = EDGE_KEY_ORDER
        .iter()
        .filter_map(|k| m.get_key_value(*k).map(|(kk, _)| kk))
        .collect();
    let mut rest: Vec<&String> = m
        .keys()
        .filter(|k| !EDGE_KEY_ORDER.contains(&k.as_str()))
        .collect();
    rest.sort();
    keys.extend(rest);
    let body: Vec<String> = keys
        .iter()
        .map(|k| {
            let val = match &m[*k] {
                Value::Null => "None".into(),
                Value::String(s) => format!("'{s}'"),
                other => other.to_string(),
            };
            format!("'{k}': {val}")
        })
        .collect();
    format!("{{{}}}", body.join(", "))
}

/// curation 的入口分发（`rtis-curate <子命令>`）。
/// 把 overlay 里的**人工判断**搬进 `k_meta`，然后把这些条目从 overlay 里退休。
///
/// 为什么需要这一步：`validate_overlay` 的规则是「库里已有权威 `k_meta` 就该删
/// overlay 行」。P0-1 回填之后 49 条全部命中这条规则，于是校验恒 FAIL；直接删
/// overlay 又会丢掉人工给的证据边界（overlay 说 `K0/Candidate`，机器回填按
/// `verified_note` 猜成 `K3/Field-validated`）。
///
/// 所以顺序是：overlay 的内容先写进 `k_meta`（人工优先），并把
/// `verification_basis` 置为 [`rtis_search::kmeta::FROZEN_BASIS`] 冻结，之后
/// 自动同步不再碰这些行；最后把这些条目从 overlay 移除，让校验回到 PASS。
pub fn apply_overlay(apply: bool) -> Result<String, String> {
    let path = overlay_path();
    let raw = std::fs::read_to_string(&path)
        .map_err(|e| format!("读 overlay 失败 {}: {e}", path.display()))?;
    let mut doc: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("overlay 不是合法 JSON {}: {e}", path.display()))?;
    let entries = doc
        .get("entries")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if entries.is_empty() {
        return Ok("overlay 无条目，无需迁移".to_string());
    }

    let con = poc::connect()?;
    let mut migrated: Vec<i64> = Vec::new();
    let mut kept: Vec<Value> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();

    for e in &entries {
        let Some(kid) = e.get("knowledge_id").and_then(Value::as_i64) else {
            kept.push(e.clone());
            skipped.push("缺 knowledge_id".to_string());
            continue;
        };
        let exists: i64 = con
            .query_row(
                "SELECT count(*) FROM k_meta WHERE knowledge_id = ?1",
                [kid],
                |r| r.get(0),
            )
            .map_err(|err| format!("查 k_meta 失败: {err}"))?;
        if exists == 0 {
            // 库里没有权威行 —— 保留在 overlay 里仍由它供数。
            kept.push(e.clone());
            continue;
        }
        let mut sets: Vec<String> = Vec::new();
        let mut vals: Vec<rusqlite::types::Value> = Vec::new();
        for field in [
            "original_category",
            "normalized_type",
            "archetypes",
            "technology_tags",
            "method_tags",
            "evidence_level",
            "lifecycle",
            "version",
            "dedup_key",
            "last_reviewed",
        ] {
            let Some(v) = e.get(field) else { continue };
            if v.is_null() {
                continue;
            }
            sets.push(format!("{field} = ?"));
            let s = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            vals.push(rusqlite::types::Value::Text(s));
        }
        sets.push("verification_basis = ?".to_string());
        vals.push(rusqlite::types::Value::Text(
            rtis_search::kmeta::FROZEN_BASIS.to_string(),
        ));
        sets.push("updated_at = ?".to_string());
        vals.push(rusqlite::types::Value::Text(rtis_search::util::now_iso_ms()));
        vals.push(rusqlite::types::Value::Integer(kid));
        if apply {
            con.execute(
                &format!(
                    "UPDATE k_meta SET {} WHERE knowledge_id = ?",
                    sets.join(", ")
                ),
                rusqlite::params_from_iter(vals),
            )
            .map_err(|err| format!("更新 k_meta {kid} 失败: {err}"))?;
        }
        migrated.push(kid);
    }

    let mut out = format!(
        "{}overlay {} 条：可迁移（库已有权威行）{} 条；保留（库无行）{} 条；跳过 {} 条",
        if apply { "" } else { "[dry-run] " },
        entries.len(),
        migrated.len(),
        kept.len(),
        skipped.len()
    );
    if !migrated.is_empty() {
        out.push_str(&format!(
            "\n迁移 id：{:?}",
            &migrated[..migrated.len().min(12)]
        ));
    }
    if apply {
        if let Some(obj) = doc.as_object_mut() {
            obj.insert("entries".into(), Value::Array(kept.clone()));
            obj.insert(
                "_retired_note".into(),
                json!(format!(
                    "{} 条已于 {} 迁入 k_meta（verification_basis={}），其余保留",
                    migrated.len(),
                    rtis_search::util::now_iso_ms(),
                    rtis_search::kmeta::FROZEN_BASIS
                )),
            );
        }
        let text = serde_json::to_string_pretty(&doc).map_err(|e| format!("序列化失败: {e}"))?;
        std::fs::write(&path, format!("{text}\n"))
            .map_err(|e| format!("写 overlay 失败 {}: {e}", path.display()))?;
        out.push_str("\n已写回 overlay（上述条目已退休）");
    } else {
        out.push_str("\n（dry-run：加 --apply 才写库与写回 overlay）");
    }
    Ok(out)
}

pub fn dispatch(args: &[String]) -> Result<i32, String> {
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("");
    let flag = |name: &str| args.iter().any(|a| a == name);
    let value = |name: &str| -> Option<String> {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    match cmd {
        "import-skills" => {
            let (_total, _created, _updated, failed) = import_skills(
                flag("--dry-run"),
                &value("--only").unwrap_or_default(),
                value("--out").map(PathBuf::from).as_deref(),
            )?;
            Ok(if failed == 0 { 0 } else { 1 })
        }
        "link-skills" => {
            let (_, miss, _, _) = link_skills(flag("--dry"))?;
            Ok(if miss == 0 { 0 } else { 1 })
        }
        "validate-overlay" => {
            match validate_overlay() {
                Ok(text) => {
                    println!("{text}");
                    Ok(0)
                }
                Err(m) => {
                    eprintln!("FAIL: {m}");
                    Ok(1)
                }
            }
        }
        "apply-overlay" => {
            let text = apply_overlay(flag("--apply"))?;
            println!("{text}");
            Ok(0)
        }
        "search-overlay" => {
            let mut f = OverlayFilter::default();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--evidence-level" => {
                        if let Some(v) = args.get(i + 1) {
                            f.evidence_levels.push(v.clone());
                        }
                        i += 2;
                    }
                    "--lifecycle" => {
                        f.lifecycle = args.get(i + 1).cloned();
                        i += 2;
                    }
                    "--category" => {
                        f.category = args.get(i + 1).cloned();
                        i += 2;
                    }
                    "--dedup-status" => {
                        f.dedup_status = args.get(i + 1).cloned();
                        i += 2;
                    }
                    "--relation-poc" => {
                        f.relation_poc = args.get(i + 1).cloned();
                        i += 2;
                    }
                    "--missing-evidence" => {
                        f.missing_evidence = true;
                        i += 1;
                    }
                    _ => i += 1,
                }
            }
            let out = search_overlay(&f)?;
            println!("{}", rtis_search::util::py_json(&out));
            Ok(0)
        }
        other => Err(format!(
            "用法: rtis-curate <import-skills|link-skills|validate-overlay|search-overlay|apply-overlay> [参数]（收到 {other:?}）"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_words_keep_structural_terms_out_of_tags() {
        // 「目标」「工具」在 Python 版里是停用词；漏掉会让成批 skill 的 tags 互相撞车
        let t = tokens("当目标为 X、需要工具时调动本技能");
        assert!(!t.iter().any(|x| x == "目标"), "目标 应被停用: {t:?}");
        assert!(!t.iter().any(|x| x == "工具"), "工具 应被停用: {t:?}");
    }

    #[test]
    fn tokens_cap_at_24_and_dedup() {
        let t = tokens(&"测试 测试 测试 alpha beta gamma delta epsilon zeta eta theta".repeat(4));
        assert!(t.len() <= 24);
        let uniq: HashSet<&String> = t.iter().collect();
        assert_eq!(uniq.len(), t.len());
    }

    #[test]
    fn short_title_prefers_topic_before_colon() {
        assert_eq!(
            short_title(
                "业务逻辑漏洞挖掘：状态机跳跃、负数/零值",
                "hunt-business-logic"
            ),
            "业务逻辑漏洞挖掘"
        );
        // 冒号前不足 6 字 → 退回 name（避免把「当目标为…」这种半句当标题）
        assert_eq!(
            short_title("当目标：很短的半句", "some-skill"),
            "some-skill"
        );
        assert_eq!(short_title("", "fallback-name"), "fallback-name");
    }

    #[test]
    fn build_row_uses_documented_conventions() {
        let sk = Skill {
            file: "x.md".into(),
            name: "hunt-x".into(),
            description: "某个主题：说明".into(),
            when_to_use: "当需要时".into(),
            role: "vuln-scan".into(),
            body: "正文".into(),
        };
        let row = build_row(&sk);
        assert_eq!(row["code"], json!("skill:hunt-x"));
        assert_eq!(row["kind"], json!("Skill"));
        assert_eq!(row["category"], json!("other"));
        assert_eq!(row["source"], json!("manual"));
        assert_eq!(row["verified"], json!(1));
        assert_eq!(row["verified_note"], json!("方法论，无实测要求"));
        // role 必须是 tags 的第一个（精确枚举值）
        let tags = row["tags"].as_str().unwrap();
        assert!(tags.starts_with("vuln-scan,"), "{tags}");
    }

    #[test]
    fn iso_timestamp_requires_timezone() {
        assert!(validate_iso_timestamp(Some(&json!("2026-12-03T01:02:03Z")), "t").is_ok());
        assert!(validate_iso_timestamp(Some(&json!("2026-12-03T01:02:03.456+08:00")), "t").is_ok());
        // 无时区必须拒：没有时区的时间戳在取证里等于没说清什么时候
        assert!(validate_iso_timestamp(Some(&json!("2026-12-03T01:02:03")), "t").is_err());
        assert!(validate_iso_timestamp(Some(&json!("2026-12-03")), "t").is_err());
        assert!(validate_iso_timestamp(None, "t").is_err());
        assert!(validate_iso_timestamp(Some(&json!("")), "t").is_err());
    }

    #[test]
    fn assessment_defaults_must_be_exact() {
        assert!(validate_assessment_defaults(Some(&assessment_defaults())).is_ok());
        let mut bad = assessment_defaults();
        bad["license_status"] = json!("verified");
        assert!(validate_assessment_defaults(Some(&bad)).is_err());
        assert!(validate_assessment_defaults(None).is_err());
    }

    #[test]
    fn assessment_rejects_claims_without_evidence() {
        // 「写着 valid，实际只有一句话」必须被拒
        let v = json!({"artifact_validity": "valid"});
        assert!(validate_poc_assessment(&v, false)
            .unwrap_err()
            .contains("requires evidence_refs"));

        // complete 但没有清单 / 没有产物
        let v = json!({"evidence_completeness": "complete"});
        assert!(validate_poc_assessment(&v, false).is_err());

        // 空对象是合法的（全未评估）
        assert!(validate_poc_assessment(&json!({}), false).is_ok());

        // 远程 URL 不能当 evidence_artifacts（无法核 SHA-256）
        let v = json!({"evidence_artifacts": [{"ref": "https://x/y", "sha256": "a".repeat(64), "kind": "source"}]});
        assert!(validate_poc_assessment(&v, false)
            .unwrap_err()
            .contains("local bytes"));
    }

    #[test]
    fn assessment_artifact_sha256_must_be_64_lowercase_hex() {
        let mk = |d: &str| {
            json!({"evidence_artifacts": [{"ref": "a.md", "sha256": d, "kind": "source"}],
                                   "evidence_refs": ["a.md"]})
        };
        assert!(validate_poc_assessment(&mk(&"a".repeat(64)), false).is_err()); // 缺 captured_at
        assert!(validate_poc_assessment(&mk(&"A".repeat(64)), false).is_err()); // 大写不合法
        assert!(validate_poc_assessment(&mk(&"a".repeat(63)), false).is_err());
    }

    #[test]
    fn norm_resolves_dotdot_lexically_even_when_missing() {
        // 关键回归：canonicalize 失败后若原样返回，`root/../../etc/passwd` 的字符串
        // 前缀仍是 root，越界检查会整条失效
        let root = Path::new("/media/emo/code/pensting/rip-core");
        let cand = root.join("../../etc/passwd");
        assert!(!within(root, &cand), "带 .. 的路径必须判成越界");
        assert!(
            within(root, &root.join("README.md")),
            "仓库内的不存在的文件仍算在界内"
        );
    }

    #[test]
    fn edge_repr_follows_overlay_field_order() {
        let v = json!({"confidence": 0.5, "dst": "b", "src": "a", "type": "supports"});
        assert_eq!(
            py_map_repr(&v),
            "{'src': 'a', 'dst': 'b', 'type': 'supports', 'confidence': 0.5}"
        );
    }
}
