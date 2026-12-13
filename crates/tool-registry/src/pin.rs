//! BL-03 钉值口径（pin_kind / 路径展开 / 哈希重算）。
//!
//! 为什么需要这一层：native manifest 原先把「哪个二进制」写成本机绝对路径 +
//! 一个 64hex 哈希，哈希从不与真实文件比对（validate.rs 只看格式），于是清单可以
//! 长期钉着一个早已不存在的值而全绿。这里把三件事收口成一个模块：
//!
//! 1. `pin_kind`：`sha256`（缺省，自研产物，比哈希）或 `version`（系统工具，比版本号）；
//! 2. 路径展开：`${VAR}` / `${VAR:-绝对路径兜底}`，让清单不再绑死某台机器的目录；
//! 3. 哈希重算：`rp-tool pin` 用它回写 `binary_sha256`，不再靠人肉。
//!
//! 判据方向：`sha256` 不符 = 硬失败；`version` 不符 = 告警（系统升级不该让攻击面变红）。

use serde_json::Value;

/// 环境变量展开语法：`${NAME}` 或 `${NAME:-fallback}`。
///
/// 只认这一种形态（不做 `$NAME`、不做嵌套），理由是清单是**声明面**：写法越少，
/// 人读清单时越不容易看漏一个「其实没生效」的变量。
pub fn expand_path(raw: &str) -> Result<String, String> {
    let mut out = String::with_capacity(raw.len());
    let bytes: Vec<char> = raw.chars().collect();
    let mut i = 0usize;
    while i < bytes.len() {
        let ch = bytes[i];
        if ch == '$' && i + 1 < bytes.len() && bytes[i + 1] == '{' {
            let mut j = i + 2;
            let mut name = String::new();
            while j < bytes.len() && bytes[j] != '}' && bytes[j] != ':' {
                name.push(bytes[j]);
                j += 1;
            }
            if name.is_empty() || j >= bytes.len() {
                return Err(format!("malformed variable reference in {raw:?}"));
            }
            let mut fallback: Option<String> = None;
            if bytes[j] == ':' {
                // 只支持 `:-` 形态；`:` 后必须跟 `-`
                if j + 1 >= bytes.len() || bytes[j + 1] != '-' {
                    return Err(format!(
                        "unsupported default syntax in {raw:?} (only ${{NAME:-default}})"
                    ));
                }
                let mut k = j + 2;
                let mut fb = String::new();
                while k < bytes.len() && bytes[k] != '}' {
                    fb.push(bytes[k]);
                    k += 1;
                }
                if k >= bytes.len() {
                    return Err(format!("unterminated variable reference in {raw:?}"));
                }
                fallback = Some(fb);
                j = k;
            }
            let value = match std::env::var(&name) {
                Ok(v) if !v.is_empty() => v,
                _ => match fallback {
                    Some(fb) => fb,
                    None => return Err(format!("environment variable {name} is not set")),
                },
            };
            out.push_str(&value);
            i = j + 1;
            continue;
        }
        out.push(ch);
        i += 1;
    }
    if out.is_empty() {
        return Err("expanded to empty path".to_string());
    }
    Ok(out)
}

/// `pin_kind` 词表。缺省 `Sha256`（历史清单全部是这个口径，不破）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinKind {
    /// 比二进制全量 sha256（自研产物；不符即拒绝派发）。
    Sha256,
    /// 比版本号（系统工具软钉；不符只告警，由 pin 检查器对账）。
    Version,
}

impl PinKind {
    /// 清单里的字面量（`sha256` / `version`），用于日志与错误信息。
    pub fn as_str(self) -> &'static str {
        match self {
            PinKind::Sha256 => "sha256",
            PinKind::Version => "version",
        }
    }
}

/// 从 `runtime` 读 `pin_kind`；缺省 sha256，未知名拒绝（别让拼错静默降级成缺省）。
pub fn pin_kind_of(runtime: &Value) -> Result<PinKind, String> {
    match runtime.get("pin_kind") {
        None => Ok(PinKind::Sha256),
        Some(v) => {
            let s = v
                .as_str()
                .ok_or_else(|| "runtime.pin_kind must be a string".to_string())?;
            match s {
                "sha256" => Ok(PinKind::Sha256),
                "version" => Ok(PinKind::Version),
                other => Err(format!(
                    "runtime.pin_kind {other:?} not in sha256|version (BL-03 pin vocabulary)"
                )),
            }
        }
    }
}

/// 解析并校验可执行路径：展开变量后必须是绝对路径（PATH 名称解析仍然拒绝）。
///
/// 返回展开后的路径，供执行面直接 spawn；校验与派发用同一个函数，避免
/// 「登记面允许、执行面拒绝」这类两套口径。
pub fn resolve_binary_path(raw: &str) -> Result<String, String> {
    let expanded = expand_path(raw)?;
    if !expanded.starts_with('/') {
        return Err(format!(
            "runtime.binary {raw:?} resolves to {expanded:?} and must be an absolute path \
             (`/` prefix); PATH name resolution is rejected (RT-1 ADR D3)"
        ));
    }
    Ok(expanded)
}

/// 算文件 sha256（分块，不为大二进制攒内存）。
pub fn sha256_of_file(path: &str) -> Result<String, String> {
    use std::io::Read;
    let mut fh = std::fs::File::open(path).map_err(|e| format!("open {path}: {e}"))?;
    let mut hasher = database::hash::Sha256Stream::new();
    let mut buf = [0u8; 1 << 16];
    loop {
        let n = fh.read(&mut buf).map_err(|e| format!("read {path}: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_plain_variable() {
        std::env::set_var("RIP_PIN_TEST_A", "/opt/thing");
        assert_eq!(
            expand_path("${RIP_PIN_TEST_A}/bin").unwrap(),
            "/opt/thing/bin"
        );
    }

    #[test]
    fn expands_default_when_unset() {
        std::env::remove_var("RIP_PIN_TEST_UNSET");
        assert_eq!(
            expand_path("${RIP_PIN_TEST_UNSET:-/fallback}/bin").unwrap(),
            "/fallback/bin"
        );
    }

    #[test]
    fn rejects_unset_without_default() {
        std::env::remove_var("RIP_PIN_TEST_UNSET2");
        assert!(expand_path("${RIP_PIN_TEST_UNSET2}/bin").is_err());
    }

    #[test]
    fn rejects_relative_after_expand() {
        std::env::set_var("RIP_PIN_TEST_REL", "target/release/x");
        assert!(resolve_binary_path("${RIP_PIN_TEST_REL}").is_err());
    }

    #[test]
    fn pin_kind_defaults_to_sha256() {
        let mut rt = serde_json::json!({"type": "native_rust", "binary": "/bin/ls"});
        assert_eq!(pin_kind_of(&rt).unwrap(), PinKind::Sha256);
        rt["pin_kind"] = serde_json::json!("version");
        assert_eq!(pin_kind_of(&rt).unwrap(), PinKind::Version);
        rt["pin_kind"] = serde_json::json!("SHA256");
        assert!(pin_kind_of(&rt).is_err(), "大小写不同不得静默降级");
    }
}
