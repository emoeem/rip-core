//! 包内容校验和 checksums.sha256（PLUGIN-CONTRACT §5.1 INSTALLED 写入、
//! §5.2 install 行、§6 local_dir 校验列）。
//!
//! 格式与 GNU sha256sum 输出一致：`<64hex><空格><空格><相对路径>`，相对
//! 路径使用 `/` 分隔（跨平台可对账）。目录遍历按路径字典序产出，重复
//! write/verify 得到逐字节相同的清单（幂等）。`checksums.sha256` 与
//! `plugin.lock` 本身不入清单（前者是清单本体，后者在 checksums 之后写）。
//!
//! verify 的 fail-closed 语义：清单内 mismatch、清单内文件缺失、盘上存在
//! 但清单未列（unlisted）三类都算失败，不做「只核对已列条目」的弱校验。

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Serialize;

use tool_registry::hash::sha256_hex;

/// 校验和清单文件名（PLUGIN-CONTRACT §8 目录骨架）。
pub const CHECKSUMS_FILENAME: &str = "checksums.sha256";

/// venv 目录名（RT-2：venv 快照不属 Pack 身份面——打包复制与校验和清单面
/// 一致排除，RT-2-ADR-VENV-GOVERNANCE.md D1）。
pub const VENV_DIRNAME: &str = ".venv";

/// 校验和错误（机器可读）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChecksumError {
    /// 稳定错误码：not_dir / walk_failed / read_failed / write_failed /
    /// no_checksum_file / bad_line。
    pub code: String,
    /// 人类可读原因。
    pub message: String,
}

impl ChecksumError {
    fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
        }
    }
}

impl std::fmt::Display for ChecksumError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "checksum error [{}]: {}", self.code, self.message)
    }
}

impl std::error::Error for ChecksumError {}

/// 校验失败明细（verify 返回 `Vec<ChecksumIssue>`，机器可读）。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChecksumIssue {
    /// 清单内的文件与盘上内容不一致。
    Mismatch {
        /// 相对路径。
        path: String,
        /// 清单记录的 sha256。
        expected: String,
        /// 实际重算的 sha256。
        actual: String,
    },
    /// 清单内的文件在盘上不存在。
    Missing {
        /// 相对路径。
        path: String,
    },
    /// 盘上存在但清单未列出的文件。
    Unlisted {
        /// 相对路径。
        path: String,
    },
    /// 清单行格式非法。
    BadLine {
        /// 行号（1 起）。
        line: usize,
        /// 行原文。
        raw: String,
    },
    /// 清单里的路径越出 `root`（绝对路径 / `..` / 符号链接逃逸）。
    ///
    /// 与 `BadLine` 分开：行本身格式合法，只是路径不可信。
    EscapedPath {
        /// 相对路径（清单里的原文）。
        path: String,
    },
}

impl std::fmt::Display for ChecksumIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ChecksumIssue::Mismatch {
                path,
                expected,
                actual,
            } => write!(f, "mismatch {path}: expected {expected}, actual {actual}"),
            ChecksumIssue::Missing { path } => write!(f, "missing {path}"),
            ChecksumIssue::Unlisted { path } => write!(f, "unlisted {path}"),
            ChecksumIssue::BadLine { line, raw } => write!(f, "bad line {line}: {raw:?}"),
            ChecksumIssue::EscapedPath { path } => {
                write!(f, "escaped path {path:?} (absolute, `..`, or outside root)")
            }
        }
    }
}

/// 校验和清单视图：条目（相对路径 到 sha256）与清单文件自身的 sha256
/// （plugin.lock 的包指纹来源，lock.rs 用）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChecksumManifest {
    /// 相对路径 到 sha256（字典序）。
    pub entries: BTreeMap<String, String>,
    /// checksums.sha256 文件字节内容的 sha256（写入后取得；读取路径时为
    /// 该文件重算值）。
    pub file_sha256: String,
    /// 清单文件绝对/相对路径（诊断用）。
    #[serde(skip_serializing)]
    pub file_path: PathBuf,
}

impl ChecksumManifest {
    /// 单行 JSON（机器可读）。
    pub fn to_json_string(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{\"entries\":{}}".to_string())
    }
}

/// 是否跳过（清单文件与 lock 文件不参与哈希清单）。
fn skip_file(name: &str) -> bool {
    name == CHECKSUMS_FILENAME || name == crate::lock::PLUGIN_LOCK_FILENAME
}

/// 单文件哈希上限（64 MiB）。
///
/// 为什么需要：`sha256_file` 原本是「读到 EOF 为止」，对 `/dev/zero`、
/// FIFO 或超大文件永不返回；`sha256_file` 又会被清单里的任意路径驱动。
/// 插件包内的 worker 脚本 / 文档 / 28 MiB 级知识库都远低于此值。
const MAX_HASHFILE_BYTES: u64 = 64 * 1024 * 1024;

/// 清单里的相对路径是否可安全地拼到 `root` 下。
///
/// 三条都要拦，缺一条就能绕：
/// 1. 绝对路径 —— `Path::join` 遇绝对路径会**丢弃 root**（`root.join("/etc/passwd")`
///    就是 `/etc/passwd`）；
/// 2. `..` 组件 —— `root.join("../../x")` 会跑出 root；
/// 3. 拼完再 `starts_with(root)` 复核 —— 兜住前两条没覆盖的形态（含 root 自身
///    是指向别处的符号链接时）。
fn checked_join(root: &Path, listed: &str) -> Option<PathBuf> {
    let rel = Path::new(listed);
    if rel.is_absolute() {
        return None;
    }
    if rel
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return None;
    }
    let full = root.join(rel);
    // 逐组件比较，避免 `starts_with` 在 `root` 含尾随分隔符时的歧义。
    let root_norm: PathBuf = root.components().collect();
    let full_norm: PathBuf = full.components().collect();
    if !full_norm.starts_with(&root_norm) {
        return None;
    }
    Some(full)
}

/// 递归收集 `root` 下全部文件（相对路径 字典序），跳过清单与 lock。
fn walk(root: &Path) -> Result<Vec<PathBuf>, ChecksumError> {
    let mut out = Vec::new();
    walk_inner(root, &mut out)?;
    out.sort();
    Ok(out)
}

fn walk_inner(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), ChecksumError> {
    let entries = fs::read_dir(dir).map_err(|e| {
        ChecksumError::new("walk_failed", format!("read_dir {:?}: {e}", dir.display()))
    })?;
    for entry in entries {
        let entry =
            entry.map_err(|e| ChecksumError::new("walk_failed", format!("dir entry: {e}")))?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        // 用 symlink_metadata：`path.is_dir()` 会**跟随符号链接**，于是
        // `pkg/loop -> .` 让递归永不收敛、`pkg/hostlink -> /etc/hostname`
        // 让 root 外的文件被收进清单。两者都已在审计里实测复现。
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            // 悬空符号链接：跳过，不当作错误（写入侧无法为它取内容）。
            Err(_) => continue,
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            // RT-2：`.venv` 目录整体不入校验和清单面（pack 身份面不含 venv 快照，
            // RT-2-ADR-VENV-GOVERNANCE.md D1；写入与未列检查同面排除）。
            if name == VENV_DIRNAME {
                continue;
            }
            walk_inner(&path, out)?;
        } else if !skip_file(&name) {
            out.push(path);
        }
    }
    Ok(())
}

fn relpath(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn sha256_file(path: &Path) -> Result<String, ChecksumError> {
    let mut file = fs::File::open(path).map_err(|e| {
        ChecksumError::new("read_failed", format!("open {:?}: {e}", path.display()))
    })?;
    // 大小上限：拿不到 size 的（管道/字符设备）直接拒绝，而不是「读到 EOF」。
    let len = file
        .metadata()
        .map_err(|e| ChecksumError::new("read_failed", format!("stat {:?}: {e}", path.display())))?
        .len();
    if len > MAX_HASHFILE_BYTES {
        return Err(ChecksumError::new(
            "file_too_large",
            format!(
                "{:?} 为 {len} 字节，超过单文件上限 {MAX_HASHFILE_BYTES}",
                path.display()
            ),
        ));
    }
    let mut hasher = database::hash::Sha256Stream::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut read_total: u64 = 0;
    loop {
        let n = file.read(&mut buf).map_err(|e| {
            ChecksumError::new("read_failed", format!("read {:?}: {e}", path.display()))
        })?;
        if n == 0 {
            break;
        }
        read_total += n as u64;
        // 二次护栏：metadata 报的大小可能小于实际可读字节（伪文件/被并发改写）。
        if read_total > MAX_HASHFILE_BYTES {
            return Err(ChecksumError::new(
                "file_too_large",
                format!(
                    "{:?} 读取已超单文件上限 {MAX_HASHFILE_BYTES} 字节",
                    path.display()
                ),
            ));
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finish())
}

/// 计算并写入 `root/checksums.sha256`（幂等：重复调用结果逐字节相同）。
pub fn write_checksums(root: &Path) -> Result<ChecksumManifest, ChecksumError> {
    let files = walk(root)?;
    let mut entries = BTreeMap::new();
    for path in &files {
        let rel = relpath(root, path);
        let sum = sha256_file(path)?;
        entries.insert(rel, sum);
    }
    let body = render_body(&entries);
    let target = root.join(CHECKSUMS_FILENAME);
    fs::write(&target, &body).map_err(|e| {
        ChecksumError::new("write_failed", format!("write {:?}: {e}", target.display()))
    })?;
    Ok(ChecksumManifest {
        file_sha256: sha256_hex(body.as_bytes()),
        entries,
        file_path: target,
    })
}

fn render_body(entries: &BTreeMap<String, String>) -> String {
    let mut out = String::new();
    for (path, sum) in entries {
        out.push_str(sum);
        out.push_str("  ");
        out.push_str(path);
        out.push('\n');
    }
    out
}

/// 读取并校验 `root/checksums.sha256`：清单行解析、盘上重算、三类失败
/// （mismatch / missing / unlisted）全收集后一次性返回。无失败即 Ok。
pub fn verify_checksums(
    root: &Path,
) -> Result<ChecksumManifest, (ChecksumError, Vec<ChecksumIssue>)> {
    let target = root.join(CHECKSUMS_FILENAME);
    let body = match fs::read_to_string(&target) {
        Ok(b) => b,
        Err(e) => {
            return Err((
                ChecksumError::new(
                    "no_checksum_file",
                    format!("read {:?}: {e}", target.display()),
                ),
                Vec::new(),
            ))
        }
    };
    let file_sha256 = sha256_hex(body.as_bytes());
    let mut listed: BTreeMap<String, String> = BTreeMap::new();
    let mut issues = Vec::new();
    for (idx, line) in body.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        // sha256sum 格式：<64hex> + 两个空格 + 路径。按字节解析（路径可能
        // 含非 ASCII 字节，禁止在字符边界不安全处切片）。
        let bytes = line.as_bytes();
        if bytes.len() < 67
            || !bytes[..64]
                .iter()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            || &bytes[64..66] != b"  "
        {
            issues.push(ChecksumIssue::BadLine {
                line: idx + 1,
                raw: line.to_string(),
            });
            continue;
        }
        let path = String::from_utf8_lossy(&bytes[66..]).into_owned();
        let hex = String::from_utf8_lossy(&bytes[..64]).into_owned();
        listed.insert(path, hex);
    }
    // 清单内逐条重算。
    for (path, expected) in &listed {
        let Some(full) = checked_join(root, path) else {
            issues.push(ChecksumIssue::EscapedPath { path: path.clone() });
            continue;
        };
        match sha256_file(&full) {
            Ok(actual) => {
                if actual != *expected {
                    issues.push(ChecksumIssue::Mismatch {
                        path: path.clone(),
                        expected: expected.clone(),
                        actual,
                    });
                }
            }
            Err(_) => issues.push(ChecksumIssue::Missing { path: path.clone() }),
        }
    }
    // 盘上未列出的文件（fail-closed）。
    for path in walk(root).map_err(|e| (e, Vec::new()))? {
        let rel = relpath(root, &path);
        if !listed.contains_key(&rel) {
            issues.push(ChecksumIssue::Unlisted { path: rel });
        }
    }
    if !issues.is_empty() {
        return Err((
            ChecksumError::new(
                "verification_failed",
                format!("{} checksum issue(s)", issues.len()),
            ),
            issues,
        ));
    }
    Ok(ChecksumManifest {
        entries: listed,
        file_sha256,
        file_path: target,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_pkg(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("p6-checksum-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("nested")).unwrap();
        fs::write(dir.join("a.txt"), b"alpha").unwrap();
        fs::write(dir.join("nested/b.bin"), vec![1u8, 2, 3, 250]).unwrap();
        dir
    }

    #[test]
    fn write_then_verify_roundtrip_and_idempotence() {
        let dir = make_pkg("roundtrip");
        let first = write_checksums(&dir).unwrap();
        assert_eq!(first.entries.len(), 2);
        assert!(first.entries.contains_key("a.txt"));
        assert!(first.entries.contains_key("nested/b.bin"));
        let second = write_checksums(&dir).unwrap();
        assert_eq!(
            first.file_sha256, second.file_sha256,
            "idempotent byte-for-byte"
        );
        verify_checksums(&dir)
            .unwrap_or_else(|(e, issues)| panic!("verify failed: {e} {issues:?}"));
        let _ = fs::remove_dir_all(&dir);
    }

    /// RT-2 D1：`.venv` 目录整体不入校验和清单面（pack 身份面不含 venv 快照），
    /// 且盘上 .venv 文件不触发 Unlisted fail-closed（verify walk 同面排除）。
    #[test]
    fn venv_dir_excluded_from_checksum_face() {
        let dir = make_pkg("venv-skip");
        fs::create_dir_all(dir.join(".venv/lib")).unwrap();
        fs::write(dir.join(".venv/pyvenv.cfg"), b"version = 3.14.9\n").unwrap();
        fs::write(dir.join(".venv/lib/blob.bin"), b"binary-blob").unwrap();
        let manifest = write_checksums(&dir).unwrap();
        assert_eq!(manifest.entries.len(), 2, "only a.txt + nested/b.bin");
        assert!(
            !manifest.entries.keys().any(|k| k.starts_with(".venv/")),
            "venv entries must not appear"
        );
        // 未列检查同面：.venv 文件在盘但不 Unlisted
        verify_checksums(&dir)
            .unwrap_or_else(|(e, issues)| panic!("verify must not flag .venv: {e} {issues:?}"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tamper_detected_and_restore_recovers() {
        let dir = make_pkg("tamper");
        write_checksums(&dir).unwrap();
        fs::write(dir.join("a.txt"), b"tampered").unwrap();
        let (_, issues) = verify_checksums(&dir).unwrap_err();
        assert!(
            matches!(&issues[0], ChecksumIssue::Mismatch { path, .. } if path == "a.txt"),
            "{issues:?}"
        );
        fs::write(dir.join("a.txt"), b"alpha").unwrap();
        verify_checksums(&dir).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_and_unlisted_detected() {
        let dir = make_pkg("missing");
        write_checksums(&dir).unwrap();
        fs::remove_file(dir.join("a.txt")).unwrap();
        fs::write(dir.join("extra.txt"), b"extra").unwrap();
        let (_, issues) = verify_checksums(&dir).unwrap_err();
        assert!(issues
            .iter()
            .any(|i| matches!(i, ChecksumIssue::Missing { path } if path == "a.txt")));
        assert!(issues
            .iter()
            .any(|i| matches!(i, ChecksumIssue::Unlisted { path } if path == "extra.txt")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_line_detected() {
        let dir = make_pkg("badline");
        write_checksums(&dir).unwrap();
        fs::write(dir.join(CHECKSUMS_FILENAME), "not-a-checksum-line\n").unwrap();
        let (_, issues) = verify_checksums(&dir).unwrap_err();
        assert!(
            matches!(&issues[0], ChecksumIssue::BadLine { line: 1, .. }),
            "{issues:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// 绝对路径：`Path::join` 会丢弃 root，直接指向 `/etc/hostname` 这类系统文件。
    /// 修复前 verify 会真的去 `sha256_file("/etc/hostname")` 并把结果与清单比对，
    /// 等于给攻击者一个「任意文件内容是否等于某 sha256」的判别器。
    #[test]
    fn absolute_path_in_manifest_is_rejected() {
        let dir = make_pkg("abs");
        write_checksums(&dir).unwrap();
        let mut body = fs::read_to_string(dir.join(CHECKSUMS_FILENAME)).unwrap();
        body.push_str(&format!("{}  /etc/hostname\n", "0".repeat(64)));
        fs::write(dir.join(CHECKSUMS_FILENAME), body).unwrap();

        let (_, issues) = verify_checksums(&dir).unwrap_err();
        assert!(
            issues.iter().any(
                |i| matches!(i, ChecksumIssue::EscapedPath { path } if path == "/etc/hostname")
            ),
            "absolute path must be flagged as escaped, got {issues:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// `..` 组件：`root.join("../../outside.txt")` 会跑到 root 之外。
    #[test]
    fn parent_dir_in_manifest_is_rejected() {
        let dir = make_pkg("dotdot");
        write_checksums(&dir).unwrap();
        let mut body = fs::read_to_string(dir.join(CHECKSUMS_FILENAME)).unwrap();
        body.push_str(&format!("{}  ../../../outside.txt\n", "0".repeat(64)));
        fs::write(dir.join(CHECKSUMS_FILENAME), body).unwrap();

        let (_, issues) = verify_checksums(&dir).unwrap_err();
        assert!(
            issues
                .iter()
                .any(|i| matches!(i, ChecksumIssue::EscapedPath { path } if path.contains(".."))),
            "parent-dir path must be flagged as escaped, got {issues:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// 符号链接：`pkg/hostlink -> /etc/hostname` 曾被 walk 收进清单，
    /// `pkg/loop -> .` 曾让递归永不收敛。修复后 symlink 一律跳过。
    #[cfg(unix)]
    #[test]
    fn symlink_inside_package_is_skipped_by_walk() {
        let dir = make_pkg("symlink");
        std::os::unix::fs::symlink("/etc/hostname", dir.join("hostlink")).unwrap();
        std::os::unix::fs::symlink(".", dir.join("loop")).unwrap();

        // write 侧：符号链接不进清单，且递归能收敛（不挂死）。
        let manifest = write_checksums(&dir).unwrap();
        assert_eq!(
            manifest.entries.len(),
            2,
            "only real files a.txt + nested/b.bin, got {:?}",
            manifest.entries.keys().collect::<Vec<_>>()
        );
        assert!(
            !manifest.entries.keys().any(|k| k.contains("hostlink")),
            "symlink to outside file must not be hashed"
        );
        assert!(
            !manifest.entries.keys().any(|k| k.starts_with("loop/")),
            "symlink loop must not be traversed"
        );

        // verify 侧：盘上的符号链接不触发 Unlisted。
        verify_checksums(&dir)
            .unwrap_or_else(|(e, issues)| panic!("verify must not flag symlinks: {e} {issues:?}"));
        let _ = fs::remove_dir_all(&dir);
    }

    /// 无界读取：清单指向 `/dev/zero` 时，修复前 `sha256_file` 会永远读下去
    /// （实测 1 秒 42 GB，且 `Sha256Accumulator` 把全部字节攒进 `Vec<u8>` → OOM）。
    /// 修复后 `/dev/zero` 走 `EscapedPath`（绝对路径），非绝对路径的超大文件也
    /// 会先被 `MAX_HASHFILE_BYTES` 拦下。
    #[cfg(unix)]
    #[test]
    fn device_file_in_manifest_returns_fast_instead_of_hanging() {
        let dir = make_pkg("devzero");
        write_checksums(&dir).unwrap();
        let mut body = fs::read_to_string(dir.join(CHECKSUMS_FILENAME)).unwrap();
        body.push_str(&format!("{}  /dev/zero\n", "0".repeat(64)));
        fs::write(dir.join(CHECKSUMS_FILENAME), body).unwrap();

        let started = std::time::Instant::now();
        let (_, issues) = verify_checksums(&dir).unwrap_err();
        let elapsed = started.elapsed();
        assert!(
            elapsed < std::time::Duration::from_secs(5),
            "must not hang on /dev/zero, took {elapsed:?}"
        );
        assert!(
            issues
                .iter()
                .any(|i| matches!(i, ChecksumIssue::EscapedPath { path } if path == "/dev/zero")),
            "got {issues:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
