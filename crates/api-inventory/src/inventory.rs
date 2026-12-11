//! 公共面清单（E8.1）：逐 crate 记录身份、feature、运行时依赖、public item 列表。
//!
//! 语义与 `scripts/api_inventory.py` 完全一致——C3 的验收口径就是「同一输入下
//! JSON/Markdown 与 Python 版逐字节相同」，所以这里的扫描刻意保持词法级：
//! 只认 `pub` 声明行，不解析 rustdoc JSON、不做类型解析。改动必须同步
//! `tests/parity.rs`（该测试直接跑两侧比对）。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde::Serialize;
use serde_json::{json, Value};

use crate::toml_min::{parse_toml_min, workspace_package};

#[allow(clippy::unwrap_used)] // 常量正则，编译期固定
fn item_regex() -> Regex {
    Regex::new(
        r#"(?m)^\s*pub(?:\s*\([^)]*\))?\s+(?:(?:unsafe|async|extern\s+"[^"]*")\s+)*(?:const\s+)?(?P<kind>mod|struct|enum|trait|fn|const|static|type|union)\s+(?P<name>[A-Za-z_][A-Za-z0-9_]*)"#,
    )
    .unwrap()
}

#[allow(clippy::unwrap_used)] // 常量正则，编译期固定
fn block_comment_regex() -> Regex {
    Regex::new(r"(?s)/\*.*?\*/").unwrap()
}

#[allow(clippy::unwrap_used)] // 常量正则，编译期固定
fn line_comment_regex() -> Regex {
    Regex::new(r"//[^\n]*").unwrap()
}

/// 供 `snapshot` 复用的声明正则（`pub` 修饰 + 九种 kind）。
pub fn item_regex_public() -> Regex {
    item_regex()
}

/// public item 的 kind（顺序即 Markdown 明细里的输出顺序）。
pub const KINDS: [&str; 9] = [
    "mod", "struct", "enum", "trait", "fn", "const", "static", "type", "union",
];

/// 扫描时跳过的目录名（与 Python 版的排除表逐字一致）。
const EXCLUDED_DIRS: [&str; 8] = [
    "target",
    "vendor",
    "legacy",
    "sources-snapshot",
    "fixtures",
    "node_modules",
    "experiments",
    "probe-cargo",
];

/// 去注释（先块注释、再行注释，与 Python 顺序一致）。
pub fn strip_comments(source: &str) -> String {
    let no_block = block_comment_regex().replace_all(source, "");
    line_comment_regex().replace_all(&no_block, "").into_owned()
}

/// 一个 crate 的 public 面记录（字段顺序 = JSON 键顺序）。
#[derive(Debug, Clone, Serialize)]
pub struct CrateInfo {
    pub name: String,
    pub version: String,
    pub edition: String,
    pub msrv: Option<String>,
    pub license: Option<String>,
    pub publish: String,
    pub stability: String,
    pub features: Vec<String>,
    pub default_features: String,
    pub runtime_dependencies: Vec<String>,
    pub dependency_count: usize,
    pub source_files: usize,
    pub public_items: BTreeMap<String, Vec<String>>,
    pub public_item_count: usize,
    pub error_types: Vec<String>,
}

/// 全仓清单（`schema` 字段固定 `rip-public-api-inventory/1`）。
#[derive(Debug, Clone, Serialize)]
pub struct Inventory {
    pub schema: String,
    pub crate_count: usize,
    pub total_public_items: usize,
    pub crates: Vec<CrateInfo>,
}

/// 递归收集 `Cargo.toml`（跳过构建产物/vendor/历史快照等目录）。
pub fn crate_manifests(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if EXCLUDED_DIRS.contains(&name) {
                continue;
            }
            // 隐藏目录整棵跳过（`.git` 有 3 GB / 几十万文件，遍历它只换来
            // 25 秒的 sys 时间和 0 结果）。隐藏目录里不可能有 workspace 成员的
            // `Cargo.toml`，所以输出不变；`tests/parity.rs` 与 Python 版逐字节
            // 比对仍在守这条。
            if name.starts_with('.') {
                continue;
            }
            walk(root, &path, out);
            continue;
        }
        if name != "Cargo.toml" {
            continue;
        }
        let text = std::fs::read(&path)
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        if !text.contains("[package]") {
            continue;
        }
        let _ = root;
        out.push(path);
    }
}

fn sorted_unique(mut values: Vec<String>) -> Vec<String> {
    values.sort();
    values.dedup();
    values
}

/// 扫描一个 crate 目录，产出清单行。
pub fn scan_crate(manifest: &Path, root: &Path, inherited: &BTreeMap<String, String>) -> CrateInfo {
    let meta = parse_toml_min(manifest);
    let mut pkg = meta.package.clone();
    for field in ["version", "edition", "rust-version", "authors", "license"] {
        // 两种继承形态：crate 显式写 `field.workspace = true`（解析成 `<workspace>`），
        // 或者**完全不写**该字段（Cargo 里不自动继承，但仓库的意图是"跟 workspace
        // 走"）。A3 之前这里的 license 列全是 `-`，就是因为 34 个 crate 谁都没写
        // license 也没人写 `.workspace = true`——于是"没声明"被读成了"没许可证"。
        let absent = !pkg.contains_key(field);
        let explicit_inherit = pkg.get(field).map(String::as_str) == Some("<workspace>");
        if explicit_inherit || (absent && inherited.contains_key(field)) {
            if let Some(value) = inherited.get(field) {
                pkg.insert(field.to_string(), value.clone());
            }
        }
    }
    let crate_dir = manifest.parent().unwrap_or(root);
    let src = crate_dir.join("src");
    let mut items: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut errors: Vec<String> = Vec::new();
    let mut files = 0usize;
    if src.is_dir() {
        let mut rust_files = Vec::new();
        collect_rs(&src, &mut rust_files);
        rust_files.sort();
        let re = item_regex();
        for rs in &rust_files {
            files += 1;
            let body = std::fs::read(rs)
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default();
            let body = strip_comments(&body);
            let mod_path = rs
                .strip_prefix(crate_dir)
                .ok()
                .map(|p| p.with_extension("").to_string_lossy().into_owned())
                .unwrap_or_default();
            for caps in re.captures_iter(&body) {
                let kind = caps.name("kind").map(|m| m.as_str()).unwrap_or("");
                let name = caps.name("name").map(|m| m.as_str()).unwrap_or("");
                let entry = format!("{mod_path}::{name}");
                items
                    .entry(kind.to_string())
                    .or_default()
                    .push(entry.clone());
                if matches!(kind, "struct" | "enum" | "type" | "trait")
                    && (name.ends_with("Error") || name.ends_with("Errors"))
                {
                    errors.push(entry);
                }
            }
        }
    }
    let publish = pkg.get("publish").cloned();
    let rust_version = pkg
        .get("rust-version")
        .or_else(|| pkg.get("rust_version"))
        .cloned()
        .filter(|v| !v.is_empty());
    let features: Vec<String> = meta.features.keys().cloned().collect();
    let default_features = meta.features.get("default").cloned().unwrap_or_default();
    let dependency_count = meta.dependencies.len();
    let runtime_dependencies = sorted_unique(meta.dependencies.clone());
    let public_item_count = items.values().map(Vec::len).sum();
    let public_items = items
        .into_iter()
        .map(|(kind, mut names)| {
            names.sort();
            (kind, names)
        })
        .collect();
    CrateInfo {
        name: pkg.get("name").cloned().unwrap_or_else(|| {
            crate_dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string()
        }),
        version: pkg.get("version").cloned().unwrap_or_default(),
        edition: pkg.get("edition").cloned().unwrap_or_default(),
        msrv: rust_version,
        license: pkg.get("license").cloned().filter(|v| !v.is_empty()),
        publish: publish.clone().unwrap_or_else(|| "unset".to_string()),
        // A3：分级只从 `[package.metadata.rip] stability` 读。顶层
        // `[package] stability` 是未知键（Cargo 会静默吞掉），从那里读等于
        // 让一个拼错的键悄悄变成"我承诺稳定"——所以两个位置都不看，
        // 只看官方扩展位。没写 = experimental（而不是"忘了写"被当成稳定）。
        stability: meta
            .metadata_rip
            .get("stability")
            .cloned()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| "experimental".to_string()),
        features,
        default_features,
        runtime_dependencies,
        dependency_count,
        source_files: files,
        public_items,
        public_item_count,
        error_types: {
            errors.sort();
            errors
        },
    }
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_rs(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

/// 全仓扫描（manifest 去重按 canonicalize，与 Python 的 `resolve()` 等价）。
pub fn collect(root: &Path) -> Inventory {
    let inherited = workspace_package(root);
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut crates: Vec<CrateInfo> = Vec::new();
    for manifest in crate_manifests(root) {
        let resolved = manifest.canonicalize().unwrap_or_else(|_| manifest.clone());
        if seen.contains(&resolved) {
            continue;
        }
        seen.push(resolved.clone());
        crates.push(scan_crate(&resolved, root, &inherited));
    }
    crates.sort_by(|a, b| a.name.cmp(&b.name));
    let total = crates.iter().map(|c| c.public_item_count).sum();
    Inventory {
        schema: "rip-public-api-inventory/1".to_string(),
        crate_count: crates.len(),
        total_public_items: total,
        crates,
    }
}

fn dash(value: &str) -> String {
    if value.is_empty() {
        "-".to_string()
    } else {
        value.to_string()
    }
}

fn dash_opt(value: &Option<String>) -> String {
    value
        .as_deref()
        .map(dash)
        .unwrap_or_else(|| "-".to_string())
}

fn join_or_dash(values: &[String]) -> String {
    if values.is_empty() {
        "-".to_string()
    } else {
        values.join(", ")
    }
}

/// 渲染 E8.1 的 Markdown 交付物。
pub fn render_markdown(inv: &Inventory) -> String {
    let mut lines: Vec<String> = vec![
        "# RIP public API inventory (E8.1)".to_string(),
        String::new(),
        format!("- crates: {}", inv.crate_count),
        format!("- public items: {}", inv.total_public_items),
        "- generated by `cargo run -p api-inventory --bin rp-api -- inventory` (lexical scan of `src/**/*.rs`)"
            .to_string(),
        String::new(),
        "| crate | ver | edition | MSRV | license | publish | stability | deps | pub items | features |".to_string(),
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |".to_string(),
    ];
    for c in &inv.crates {
        lines.push(format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            c.name,
            dash(&c.version),
            dash(&c.edition),
            dash_opt(&c.msrv),
            dash_opt(&c.license),
            c.publish,
            c.stability,
            c.dependency_count,
            c.public_item_count,
            join_or_dash(&c.features)
        ));
    }
    lines.push(String::new());
    lines.push("## Detail".to_string());
    lines.push(String::new());
    for c in &inv.crates {
        lines.push(format!("### {} {}", c.name, c.version));
        lines.push(String::new());
        lines.push(format!("- files scanned: {}", c.source_files));
        lines.push(format!(
            "- runtime deps ({}): {}",
            c.dependency_count,
            join_or_dash(&c.runtime_dependencies)
        ));
        lines.push(format!(
            "- default features: {}",
            if c.default_features.is_empty() {
                "-".to_string()
            } else {
                c.default_features.clone()
            }
        ));
        lines.push(format!("- error types: {}", join_or_dash(&c.error_types)));
        for kind in KINDS {
            if let Some(names) = c.public_items.get(kind) {
                lines.push(format!(
                    "- pub {kind} ({}): {}",
                    names.len(),
                    names.join(", ")
                ));
            }
        }
        lines.push(String::new());
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// JSON 交付物（与 Python `json.dumps(indent=2, ensure_ascii=False) + "\n"` 等价）。
pub fn render_json(inv: &Inventory) -> String {
    let mut text = serde_json::to_string_pretty(inv).unwrap_or_else(|_| "{}".to_string());
    text.push('\n');
    text
}

/// 人读表格（无 `--json/--markdown` 时的默认输出）。
pub fn render_table(inv: &Inventory) -> String {
    let mut out = format!(
        "crates: {}  public items: {}\n",
        inv.crate_count, inv.total_public_items
    );
    for c in &inv.crates {
        out.push_str(&format!(
            "  {:<24} v{:<8} pub={:<5} deps={:<3} msrv={:<8} license={:<12} {}\n",
            c.name,
            c.version,
            c.public_item_count,
            c.dependency_count,
            c.msrv.clone().unwrap_or_else(|| "-".to_string()),
            c.license.clone().unwrap_or_else(|| "-".to_string()),
            c.stability
        ));
    }
    out
}

/// 供 parity 测试用的 JSON 值（键序与 Python dict 一致）。
pub fn to_value(inv: &Inventory) -> Value {
    serde_json::to_value(inv).unwrap_or_else(|_| json!({}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comment_stripping_matches_python_order() {
        let src =
            "/* block comment\nwith pub fn nope() {} */\npub fn yes() {}\n// pub fn nope2() {}\n";
        let body = strip_comments(src);
        assert!(body.contains("pub fn yes"));
        assert!(!body.contains("nope"));
    }

    #[test]
    fn item_regex_accepts_qualified_and_modified_items() {
        let re = item_regex();
        let src = "pub(crate) fn a() {}\npub unsafe extern \"C\" fn b();\npub async fn c() {}\npub const D: u8 = 1;\npub type E = u8;\n";
        let found: Vec<String> = re
            .captures_iter(src)
            .map(|c| {
                format!(
                    "{}:{}",
                    c.name("kind").map(|m| m.as_str()).unwrap_or(""),
                    c.name("name").map(|m| m.as_str()).unwrap_or("")
                )
            })
            .collect();
        assert_eq!(found, vec!["fn:a", "fn:b", "fn:c", "const:D", "type:E"]);
    }

    #[test]
    fn error_types_pick_up_error_suffix_only() {
        let dir = std::env::temp_dir().join("rip-api-inventory-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).expect("mkdir");
        std::fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nserde = \"1\"\n",
        )
        .expect("manifest");
        std::fs::write(
            dir.join("src/lib.rs"),
            "pub struct FooError;\npub enum Bar { A }\npub type BazErrors = u8;\n",
        )
        .expect("lib");
        let info = scan_crate(&dir.join("Cargo.toml"), &dir, &BTreeMap::new());
        assert_eq!(info.name, "demo");
        assert_eq!(
            info.error_types,
            vec![
                "src/lib::BazErrors".to_string(),
                "src/lib::FooError".to_string()
            ]
        );
        assert_eq!(info.public_item_count, 3);
        assert_eq!(info.dependency_count, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
