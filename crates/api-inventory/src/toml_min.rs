//! 最小 TOML 读取（只读本仓清单里 API inventory 需要的键）。
//!
//! 刻意不用 `toml` crate：C3 的验收口径是「与 `scripts/api_inventory.py`
//! 的 `parse_toml_min` 逐字节等价」，任何真实 TOML 解析器都会在无关语法上
//! 产生不同结果（例如多行数组、inline table、target.* 依赖）。这里的规则
//! 与 Python 版一一对应，改动必须同时改 `tests/parity.rs` 的期望。
//!
//! 规则（照抄 Python 实现，含它的粗糙处）：
//! - 每行先按第一个 `#` 截断（字符串内的 `#` 也会被截，Python 同样如此）；
//! - `[section]` 行切换段；`target.*` 段里只有以 `dependencies` 结尾才算依赖段；
//! - 只有 `section == "dependencies"` 的键进依赖列表（dev/build/target 段不进）；
//! - `package` 段里 `x.workspace` 记成 `x = "<workspace>"`（继承标记）；
//! - 值只做 `strip('"')`，不做类型判定。

use std::collections::BTreeMap;
use std::path::Path;

/// 一个清单文件的解析结果（键序按文件出现顺序保存，便于确定性输出）。
#[derive(Debug, Default, Clone)]
pub struct ManifestMeta {
    /// `[package]` 段：键 → 原始值（`x.workspace = true` 记作 `x = "<workspace>"`）。
    pub package: BTreeMap<String, String>,
    /// `[features]` 段：feature 名 → 原始值文本。
    pub features: BTreeMap<String, String>,
    /// `[dependencies]` 段声明的运行时依赖键（保序、允许重复）。
    pub dependencies: Vec<String>,
    /// `[package.metadata.rip]` 段（A3 稳定性分级等仓库自有声明）。
    ///
    /// 为什么不用顶层 `[package] stability`：那是未知键，`cargo publish`
    /// 的清单校验与下游再解析都不认它；`package.metadata.<x>` 是官方留给
    /// 下游的扩展位，语义明确且不会被工具链误读。
    pub metadata_rip: std::collections::BTreeMap<String, String>,
}

impl ManifestMeta {
    /// 取 `[package]` 键（缺失返回 `None`）。
    pub fn package(&self, key: &str) -> Option<&str> {
        self.package.get(key).map(String::as_str)
    }
}

/// 截断注释并去掉行尾空白（与 Python `raw.split("#", 1)[0].rstrip()` 等价）。
fn strip_comment(raw: &str) -> &str {
    let cut = raw.find('#').unwrap_or(raw.len());
    raw[..cut].trim_end()
}

/// 去引号（Python `value.strip('"')`：两端所有引号都剥，不是单个）。
fn strip_quotes(value: &str) -> &str {
    value.trim_matches('"')
}

/// 读入清单文本并解析（读不到/非 UTF-8 时按空清单处理，绝不 panic）。
pub fn parse_toml_min(path: &Path) -> ManifestMeta {
    let text = std::fs::read(path)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    parse_toml_min_str(&text)
}

/// 同上，输入为已读入的文本（测试与 parity 用）。
pub fn parse_toml_min_str(text: &str) -> ManifestMeta {
    let mut meta = ManifestMeta::default();
    let mut section = String::new();
    let mut in_deps = false;
    for raw in text.lines() {
        let line = strip_comment(raw);
        if line.trim().is_empty() {
            continue;
        }
        if line.starts_with('[') && line.trim().ends_with(']') {
            let header = line.trim().trim_matches('[').trim_matches(']').to_string();
            in_deps = matches!(
                header.as_str(),
                "dependencies" | "dev-dependencies" | "build-dependencies"
            );
            if header.starts_with("target.") {
                in_deps = header.ends_with("dependencies");
            }
            section = header;
            continue;
        }
        let Some((key_raw, value_raw)) = line.split_once('=') else {
            continue;
        };
        let key = strip_quotes(key_raw.trim()).to_string();
        let value = value_raw.trim();
        if section == "package" {
            if let Some(stripped) = key.strip_suffix(".workspace") {
                meta.package
                    .insert(stripped.to_string(), "<workspace>".to_string());
            } else {
                meta.package.insert(key, strip_quotes(value).to_string());
            }
        } else if section == "features" {
            meta.features.insert(key, value.to_string());
        } else if section == "package.metadata.rip" {
            meta.metadata_rip
                .insert(key, strip_quotes(value).to_string());
        } else if in_deps && section == "dependencies" {
            meta.dependencies.push(key);
        }
    }
    meta
}

/// 读 `[workspace.package]` 默认值（crate 用 `x.workspace = true` 继承）。
///
/// Python 版按行扫、按 `strip('"')` 去引号；这里保持同一口径。
pub fn workspace_package(root: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let path = root.join("Cargo.toml");
    let Ok(bytes) = std::fs::read(&path) else {
        return out;
    };
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let mut section = String::new();
    for raw in text.lines() {
        let line = strip_comment(raw);
        if line.trim().is_empty() {
            continue;
        }
        if line.starts_with('[') && line.trim().ends_with(']') {
            section = line.trim().trim_matches('[').trim_matches(']').to_string();
            continue;
        }
        if section != "workspace.package" {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        out.insert(
            key.trim().to_string(),
            strip_quotes(value.trim()).to_string(),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_inheritance_and_dependency_scope() {
        let text = r#"
[package]
name = "demo"
version.workspace = true
edition.workspace = true

[features]
default = ["std"]
std = []

[dependencies]
serde = { version = "1" }
regex = "=1.13.1"   # trailing comment

[dev-dependencies]
criterion = "0.5"

[target.'cfg(unix)'.dependencies]
libc = "0.2"
"#;
        let meta = parse_toml_min_str(text);
        assert_eq!(meta.package("name"), Some("demo"));
        assert_eq!(meta.package("version"), Some("<workspace>"));
        assert_eq!(
            meta.features.get("default").map(String::as_str),
            Some(r#"["std"]"#)
        );
        assert_eq!(
            meta.dependencies,
            vec!["serde".to_string(), "regex".to_string()]
        );
    }

    #[test]
    fn hash_inside_value_is_truncated_like_python() {
        // Python 版按第一个 `#` 截断，字符串里的 `#` 同样被切掉——这是已知粗糙处，
        // parity 测试要求新实现继续这样，而不是"修好"它。
        let meta = parse_toml_min_str("[package]\nname = \"a#b\"\n");
        assert_eq!(meta.package("name"), Some("a"));
    }

    #[test]
    fn missing_file_yields_empty_manifest() {
        let meta = parse_toml_min(Path::new("/nonexistent/Cargo.toml"));
        assert!(meta.package.is_empty());
        assert!(meta.dependencies.is_empty());
    }
}
