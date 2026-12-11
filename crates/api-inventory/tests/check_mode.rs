//! `rp-api snapshot --check` 的行为契约（C3）：
//! - 基线一致 → exit 0；
//! - 源码里少一条（删除/改签名）→ BREAKING，exit 1；
//! - 源码里多一条（新增 public item）→ ADDITIVE，exit 1；
//! - 基线文件缺失 → exit 2；
//! - 默认范围是四个独立发布候选。
//!
//! 这些正是原 `scripts/tests/test_public_api_snapshot.py` 断言的判据，现在直接
//! 打在真二进制上（不再 import 被测模块）。ADDITIVE/BREAKING 必须在**合成仓**
//! 上做：直接改真基线文件不是「新增」，而是"基线比源码多一行"＝BREAKING。

use std::path::{Path, PathBuf};
use std::process::Command;

const CRATES: [&str; 4] = [
    "report-contract",
    "retrieval-fusion",
    "runner-contracts",
    "tool-state-machine",
];

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn workdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rip-c3-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("tmp dir");
    dir
}

/// 造一个只有四个候选 crate 的合成仓（`--check` 要求四个都在）。
fn synthetic_root(tag: &str) -> PathBuf {
    let root = workdir(tag);
    std::fs::write(root.join("Cargo.toml"), "[workspace]\nmembers = []\n")
        .expect("workspace manifest");
    for name in CRATES {
        let dir = root.join("crates").join(name);
        std::fs::create_dir_all(dir.join("src")).expect("crate dir");
        std::fs::write(
            dir.join("Cargo.toml"),
            format!("[package]\nname = \"{name}\"\nversion = \"0.2.0\"\nedition = \"2021\"\n"),
        )
        .expect("crate manifest");
        std::fs::write(
            dir.join("src/lib.rs"),
            "pub fn alpha() {}\npub struct Beta;\n",
        )
        .expect("crate source");
    }
    root
}

fn run(args: &[&str], root: &Path) -> (i32, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rp-api"));
    cmd.args(args).arg("--root").arg(root);
    let out = cmd.output().expect("run rp-api");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr),
    )
}

#[test]
fn committed_baseline_is_clean() {
    let root = repo_root();
    let (code, output) = run(
        &["snapshot", "--check", "docs/api/public-api-baseline.txt"],
        &root,
    );
    assert_eq!(code, 0, "已提交基线应一致，实际输出:\n{output}");
    assert!(output.contains("public API baseline OK"), "输出:\n{output}");
}

#[test]
fn added_public_item_is_additive() {
    let root = synthetic_root("additive");
    let (code, _) = run(&["snapshot", "--write", "baseline.txt"], &root);
    assert_eq!(code, 0);
    // 源码里加一条 public item → 相对基线是 ADDITIVE。
    std::fs::write(
        root.join("crates/report-contract/src/lib.rs"),
        "pub fn alpha() {}\npub struct Beta;\npub fn gamma() {}\n",
    )
    .expect("append item");
    let (code, output) = run(&["snapshot", "--check", "baseline.txt"], &root);
    assert_eq!(code, 1, "新增必须 exit 1，实际输出:\n{output}");
    assert!(output.contains("ADDITIVE"), "输出:\n{output}");
    assert!(output.contains("pub fn gamma"), "输出:\n{output}");
}

#[test]
fn removed_public_item_is_breaking() {
    let root = synthetic_root("breaking");
    let (code, _) = run(&["snapshot", "--write", "baseline.txt"], &root);
    assert_eq!(code, 0);
    std::fs::write(
        root.join("crates/report-contract/src/lib.rs"),
        "pub fn alpha() {}\n",
    )
    .expect("drop item");
    let (code, output) = run(&["snapshot", "--check", "baseline.txt"], &root);
    assert_eq!(code, 1, "删除必须 exit 1，实际输出:\n{output}");
    assert!(output.contains("BREAKING"), "输出:\n{output}");
}

#[test]
fn signature_edit_is_breaking() {
    let root = synthetic_root("sigchange");
    let (code, _) = run(&["snapshot", "--write", "baseline.txt"], &root);
    assert_eq!(code, 0);
    std::fs::write(
        root.join("crates/report-contract/src/lib.rs"),
        "pub fn alpha() -> u8 { 1 }\npub struct Beta;\n",
    )
    .expect("change signature");
    let (code, output) = run(&["snapshot", "--check", "baseline.txt"], &root);
    assert_eq!(code, 1, "改签名必须 exit 1，实际输出:\n{output}");
    assert!(output.contains("BREAKING"), "输出:\n{output}");
}

#[test]
fn missing_baseline_exits_two() {
    let root = synthetic_root("missing");
    let (code, output) = run(&["snapshot", "--check", "does-not-exist.txt"], &root);
    assert_eq!(code, 2, "基线缺失必须 exit 2，实际输出:\n{output}");
    assert!(output.contains("missing"), "输出:\n{output}");
}

#[test]
fn default_scope_is_the_four_publish_candidates() {
    let (code, output) = run(&["snapshot"], &repo_root());
    assert_eq!(code, 0);
    assert!(
        output.contains("across 4 crates"),
        "默认范围应为 4 个包，输出:\n{output}"
    );
}
