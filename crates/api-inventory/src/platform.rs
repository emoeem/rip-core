//! 平台矩阵（A3）：把 `cfg(...)` 的跨平台条件从「文档里手写一段」变成
//! **机器可扫、可基线化**的事实。
//!
//! 为什么要有它：A3 的验收维度之一是「平台矩阵」。在这之前那句话只能靠人翻
//! 代码数一遍 `#[cfg(unix)]` 有几处，而且**没人会发现新加的一处没登记**——
//! 这正是「平台支持范围」最容易被悄悄改掉的地方：加一行 `#[cfg(windows)]`
//! 就多了一个承诺面，加一处 `#[cfg(not(unix))]` 就多了一条没人测过的分支。
//!
//! 做法（与 E7.1 泄漏扫描同一条纪律）：
//! 1. 扫全部 `crates/*/src/**/*.rs`（跳过 `target/`、`vendor/`），抽取条件编译谓词；
//! 2. 归一成 `unix` / `windows` / `target_os=linux` 这类**平台轴**；
//! 3. 与基线 `docs/api/platform-matrix.json` 比对：
//!    - 多出基线没有的 `(crate, axis)` → `PLATFORM-NEW`（新增平台面必须显式登记）；
//!    - 基线有、代码里已没有 → `PLATFORM-STALE`（要求收口，别让矩阵变成死账）。
//!
//! 局限（有意保留）：词法级，不展开 `cfg_attr` 里的嵌套表达式、不解析
//! `target.*` 依赖表；它回答「代码在哪些平台上走了不同分支」，不回答
//! 「那些分支有没有被跑过」——后者只能靠真机 CI。

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use regex::Regex;
use serde::Serialize;

/// 一处条件编译命中。
#[derive(Debug, Clone, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Hit {
    /// crate 名（目录名）。
    pub krate: String,
    /// 归一化后的平台轴，例如 `unix` / `windows` / `target_os=linux`。
    pub axis: String,
    /// 相对 crate 根的源文件路径。
    pub file: String,
    pub line: usize,
}

/// 平台矩阵结论。
#[derive(Debug, Clone, Serialize)]
pub struct PlatformReport {
    pub schema: String,
    pub scanned_crates: usize,
    pub scanned_files: usize,
    pub hits: Vec<Hit>,
    /// crate → 轴集合（基线比对的粒度）。
    pub matrix: BTreeMap<String, BTreeSet<String>>,
}

/// 认出「一个平台谓词」的文本（不命名组：同一行可能同时出现 `not(unix)` 和 `windows`）。
///
/// 只认这六种形态——它们是 Rust 里表达「这段代码只在某平台编译」的全部正常写法；
/// `cfg(test)` / `cfg(feature = ..)` 不属于平台面，刻意不认。
fn axis_regex() -> Regex {
    Regex::new(
        r#"(?:^|[^A-Za-z0-9_])(?:unix|windows)(?:$|[^A-Za-z0-9_])|target_(?:os|arch|family|pointer_width|vendor|env)\s*=\s*"[a-z0-9_]+""#,
    )
    .expect("axis regex")
}

/// 一行里是否有 `cfg(` / `cfg_attr(` 调用（只扫这类行，避免散文误命中）。
fn cfg_call_regex() -> Regex {
    // 前面不能是引号：`[target.'cfg(unix)'.dependencies]` 是 Cargo.toml 片段，
    // 不是条件编译；它在源码里只会出现在字符串里（toml_min 的解析用例）。
    Regex::new(r#"(?:^|[^A-Za-z0-9_'"])cfg(?:_attr)?\s*\("#).expect("cfg call regex")
}

/// 该行在 `at` 之前是否已经进入字符串字面量（未闭合的 `"`）。
///
/// 用途：本仓的合成仓夹具与 toml 用例会把 `#[cfg(unix)]` 写成字符串内容
/// （`"#[cfg(unix)]\npub fn f() {}"`）。那不是真实的平台承诺面，计进矩阵
/// 就是给自己造噪声——噪声一多，真命中会被淹掉。
///
/// `\"` 是转义引号，不切换字符串状态——否则「把一段源码写成字符串」的夹具
/// （`let text = "#[cfg(unix)]…"` 的转义形态）会被数成偶数个引号，假命中照旧。
/// 局限：不认 `r#"…"#` 原始字符串；本仓 `grep -rn 'r#".*cfg(' crates` 为空。
/// 真出现了会**多报**而不是漏报，不会让基线悄悄放行一个真实分支。
fn inside_string(line: &str, at: usize) -> bool {
    let bytes = line.as_bytes();
    let mut open = false;
    for (i, ch) in bytes[..at.min(bytes.len())].iter().enumerate() {
        if *ch == b'"' && (i == 0 || bytes[i - 1] != b'\\') {
            open = !open;
        }
    }
    open
}

/// 把一个平台谓词原文归一成轴名（`target_os = "linux"` → `target_os=linux`）。
fn normalize_axis(text: &str) -> String {
    // 正则两端的「边界字符」（`(`、`)`、`!`、空格、引号）不属于轴名本身，
    // 先削掉，否则矩阵里会出现 `(unix)` 这种读起来像注释的轴名。
    let trimmed = text
        .trim()
        .trim_matches(|c: char| !c.is_alphanumeric() && c != '_');
    if let Some((key, value)) = trimmed.split_once('=') {
        let key = key.trim();
        let value = value.trim().trim_matches('"');
        format!("{key}={value}")
    } else {
        trimmed.to_string()
    }
}

/// 收集一个 crate 下的 `*.rs`（递归，按路径排序，跳过构建产物）。
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if matches!(name, "target" | "vendor" | "node_modules") || name.starts_with('.') {
                continue;
            }
            rust_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

/// 扫描全仓平台条件。
pub fn scan(root: &Path) -> PlatformReport {
    let axis_re = axis_regex();
    let cfg_re = cfg_call_regex();
    let mut hits: Vec<Hit> = Vec::new();
    let mut matrix: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut scanned_files = 0usize;
    let crates_dir = root.join("crates");
    let mut crate_dirs: Vec<PathBuf> = std::fs::read_dir(&crates_dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect()
        })
        .unwrap_or_default();
    crate_dirs.sort();
    for crate_dir in &crate_dirs {
        let krate = crate_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        // 扫 `src/` 与 `tests/`：集成测试里的 `#[cfg(unix)]` 同样是平台承诺面
        // （它决定「这条用例在某些平台上根本不跑」），漏掉就等于矩阵撒谎。
        // 不扫 `benches/`、`examples/`：它们不进发布物，也不进 CI 门禁。
        let mut files = Vec::new();
        rust_files(&crate_dir.join("src"), &mut files);
        rust_files(&crate_dir.join("tests"), &mut files);
        files.sort();
        for rs in &files {
            let Ok(bytes) = std::fs::read(rs) else {
                continue;
            };
            let text = crate::inventory::strip_comments(&String::from_utf8_lossy(&bytes));
            scanned_files += 1;
            let rel = rs
                .strip_prefix(crate_dir)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            for (idx, line) in text.lines().enumerate() {
                // 只扫真正的 `cfg(` / `cfg_attr(` 调用行，避免散文与 `feature = ..` 误命中。
                if !cfg_re.is_match(line) {
                    continue;
                }
                let mut axes: BTreeSet<String> = BTreeSet::new();
                for m in axis_re.find_iter(line) {
                    if inside_string(line, m.start()) {
                        continue;
                    }
                    let raw = normalize_axis(m.as_str());
                    // 负向谓词（`not(unix)` / `not(target_os = "linux")`）记成 `!axis`：
                    // 「只在非 unix 上编译」和「只在 unix 上编译」是两个不同的承诺面，
                    // 合并成一条会让矩阵撒谎。
                    let prefix = line[..m.start()].trim_end();
                    let negated = prefix
                        .rsplit_once("not")
                        .map(|(_, tail)| tail.trim_start().starts_with('('))
                        .unwrap_or(false);
                    let axis = if negated { format!("!{raw}") } else { raw };
                    axes.insert(axis.clone());
                    matrix
                        .entry(krate.clone())
                        .or_default()
                        .insert(axis.clone());
                    hits.push(Hit {
                        krate: krate.clone(),
                        axis,
                        file: rel.clone(),
                        line: idx + 1,
                    });
                }
            }
        }
    }
    hits.sort();
    PlatformReport {
        schema: "rip-platform-matrix/1".to_string(),
        scanned_crates: crate_dirs.len(),
        scanned_files,
        hits,
        matrix,
    }
}

/// 基线里的一行：`crate → 轴列表`。
#[derive(Debug, Clone, Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct BaselineEntry {
    pub krate: String,
    pub axes: Vec<String>,
}

/// 平台矩阵基线文件。
#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct Baseline {
    pub schema: String,
    pub note: String,
    pub entries: Vec<BaselineEntry>,
}

impl Baseline {
    /// 从报告生成基线（轴排序，crate 排序）。
    pub fn from_report(report: &PlatformReport) -> Self {
        let entries = report
            .matrix
            .iter()
            .map(|(k, axes)| BaselineEntry {
                krate: k.clone(),
                axes: axes.iter().cloned().collect(),
            })
            .collect();
        Baseline {
            schema: "rip-platform-baseline/1".to_string(),
            note: "A3 平台矩阵基线：登记每个 crate 已声明支持的平台条件分支。\
                   新增一行 cfg 平台谓词即 PLATFORM-NEW 红，须显式登记并说明该分支是否在 CI/真机上验过；\
                   登记了而代码已无该分支 = PLATFORM-STALE 红。改这张表等于改平台承诺，必须走评审。"
                .to_string(),
            entries,
        }
    }

    /// 从磁盘读基线；文件不存在按空基线（首跑由 `--write` 生成）。
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("读取 {} 失败：{e}", path.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("解析 {} 失败：{e}", path.display()))
    }
}

/// 基线比对结论。
#[derive(Debug, Clone, Serialize)]
pub struct Drift {
    /// 新增的平台面（crate, axis）。
    pub added: Vec<(String, String)>,
    /// 基线有、代码已无的（crate, axis）。
    pub removed: Vec<(String, String)>,
    /// 本次报告（供调用方渲染矩阵表）。
    pub report: PlatformReport,
}

impl Drift {
    pub fn is_clean(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }
}

/// 与基线比对。
pub fn diff(report: PlatformReport, baseline: &Baseline) -> Drift {
    let mut known: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for entry in &baseline.entries {
        known
            .entry(entry.krate.clone())
            .or_default()
            .extend(entry.axes.iter().cloned());
    }
    let mut added = Vec::new();
    let mut removed = Vec::new();
    for (krate, axes) in &report.matrix {
        for axis in axes {
            if !known.get(krate).map(|s| s.contains(axis)).unwrap_or(false) {
                added.push((krate.clone(), axis.clone()));
            }
        }
    }
    for (krate, axes) in &known {
        for axis in axes {
            if !report
                .matrix
                .get(krate)
                .map(|s| s.contains(axis))
                .unwrap_or(false)
            {
                removed.push((krate.clone(), axis.clone()));
            }
        }
    }
    added.sort();
    removed.sort();
    Drift {
        added,
        removed,
        report,
    }
}

/// 渲染人读的平台矩阵（Markdown）。
pub fn render_markdown(report: &PlatformReport) -> String {
    let mut lines = vec![
        "# 平台矩阵（A3）".to_string(),
        String::new(),
        // 只写 crate 数：增删 crate 是该红的架构事件，而「源文件数」会被任何
        // 普通编辑（加一个测试文件、拆一个模块）改动——CI 用 diff 守这份文档，
        // 把易变计数写进去等于让每次正常提交都触发「重跑生成器」，门禁退化成
        // 噪声（与下方「不写行号」同一条理由）。源文件数在 `--json` 里取。
        format!(
            "- 扫描范围：{} 个 crate（`crates/*/src/**/*.rs` + `crates/*/tests/**/*.rs`；源文件计数见 `--json`）",
            report.scanned_crates
        ),
        format!("- 命中平台条件分支的 crate：{} 个", report.matrix.len()),
        "- 生成器：`cargo run -p api-inventory --bin rp-api -- platform --markdown <path>`"
            .to_string(),
        String::new(),
        "| crate | 平台轴 | 承诺面 |".to_string(),
        "| --- | --- | --- |".to_string(),
    ];
    for (krate, axes) in &report.matrix {
        let joined = axes.iter().cloned().collect::<Vec<_>>().join(", ");
        lines.push(format!("| {krate} | {joined} | {} |", axes.len()));
    }
    lines.push(String::new());
    lines.push("## 逐处命中".to_string());
    lines.push(String::new());
    // 不写行号、按 (crate, 文件, 轴) 聚合成「处数」：这张表与文档同源（CI 用 diff
    // 守），而行号会被「在别处加一行代码」整体改写——那样每次普通编辑都要重跑
    // 生成器，门禁会退化成噪声。要精确定位时用 `--json` 拿行号。
    lines.push("| crate | 文件 | 轴 | 处数 |".to_string());
    lines.push("| --- | --- | --- | --- |".to_string());
    let mut grouped: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    for hit in &report.hits {
        *grouped
            .entry((hit.krate.clone(), hit.file.clone(), hit.axis.clone()))
            .or_insert(0) += 1;
    }
    for ((krate, file, axis), count) in &grouped {
        lines.push(format!("| {krate} | {file} | {axis} | {count} |"));
    }
    lines.push(String::new());
    lines.join("\n")
}
