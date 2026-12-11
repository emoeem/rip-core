//! `rp-api stability` 的行为契约（A3 稳定性分级）。
//!
//! 判据为什么长这样：这个门禁的唯一用途是「有人写了 beta/stable 就必须有绊线」。
//! 所以每条正控都配一条负控——只测「干净时绿」等于没测，扫描器自己写错也照样绿。
//!
//! - 全 experimental → exit 0（默认态不该被罚）；
//! - `beta` + 在签名基线覆盖集 → exit 0；
//! - `beta` + 不在覆盖集 → **STABILITY_UNGUARDED** exit 1（承诺了没绊线）；
//! - `stable` + 版本 0.x → **STABILITY_SEMVER_CONFLICT** exit 1；
//! - 拼错级别 `stabel` → **STABILITY_UNKNOWN** exit 1（不能被当实验性放过）；
//! - `--markdown` 与 `--check` 同源（同一份 audit）；
//! - 真仓库当前声明自洽（`--check` exit 0）。

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

/// 造合成仓：一个 crate，清单里带（或不带）`[package.metadata.rip]`。
fn synthetic_root(tag: &str, crate_name: &str, metadata: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rip-a3-stab-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let crate_dir = dir.join("crates").join(crate_name);
    std::fs::create_dir_all(crate_dir.join("src")).expect("crate src");
    std::fs::create_dir_all(&dir).expect("root");
    std::fs::write(
        dir.join("Cargo.toml"),
        format!("[workspace]\nmembers = [\"crates/{crate_name}\"]\n"),
    )
    .expect("workspace manifest");
    std::fs::write(
        crate_dir.join("Cargo.toml"),
        format!(
            "[package]\nname = \"{crate_name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{metadata}"
        ),
    )
    .expect("crate manifest");
    std::fs::write(crate_dir.join("src/lib.rs"), "pub fn nothing() {}\n").expect("source");
    dir
}

fn run(args: &[&str], root: &Path) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_rp-api"))
        .args(args)
        .arg("--root")
        .arg(root)
        .output()
        .expect("run rp-api");
    (
        out.status.code().unwrap_or(-1),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

const BETA: &str = "\n[package.metadata.rip]\nstability = \"beta\"\n";

#[test]
fn committed_repo_is_clean() {
    let (code, output) = run(
        &["stability", "--check", "docs/api/STABILITY.md"],
        &repo_root(),
    );
    assert_eq!(code, 0, "真仓库分级应自洽，实际:\n{output}");
    assert!(output.contains("stability OK"), "输出:\n{output}");
}

#[test]
fn undeclared_defaults_to_experimental_and_passes() {
    let root = synthetic_root("plain", "plain-crate", "");
    let (code, output) = run(&["stability", "--check", "x"], &root);
    assert_eq!(code, 0, "未声明不该被罚，实际:\n{output}");
    assert!(output.contains("0 个 crate"), "输出:\n{output}");
}

#[test]
fn beta_without_baseline_coverage_is_red() {
    // 合成 crate 名不在 DEFAULT_CRATES 里 → 承诺了却没有签名基线绊线。
    let root = synthetic_root("unguarded", "not-a-promise", BETA);
    let (code, output) = run(&["stability", "--check", "x"], &root);
    assert_eq!(code, 1, "未覆盖却声明 beta 必须 exit 1，实际:\n{output}");
    assert!(output.contains("STABILITY_UNGUARDED"), "输出:\n{output}");
}

#[test]
fn beta_with_baseline_coverage_passes() {
    // 名字命中 DEFAULT_CRATES（runner-contracts）→ 覆盖面成立，绿。
    let root = synthetic_root("guarded", "runner-contracts", BETA);
    let (code, output) = run(&["stability", "--check", "x"], &root);
    assert_eq!(code, 0, "有绊线的 beta 应绿，实际:\n{output}");
    assert!(output.contains("1 个 crate"), "输出:\n{output}");
}

#[test]
fn stable_on_zero_major_is_red() {
    let root = synthetic_root(
        "semver",
        "report-contract",
        "\n[package.metadata.rip]\nstability = \"stable\"\n",
    );
    let (code, output) = run(&["stability", "--check", "x"], &root);
    assert_eq!(code, 1, "0.x 声明 stable 必须 exit 1，实际:\n{output}");
    assert!(
        output.contains("STABILITY_SEMVER_CONFLICT"),
        "输出:\n{output}"
    );
}

#[test]
fn misspelled_level_is_red() {
    let root = synthetic_root(
        "typo",
        "runner-contracts",
        "\n[package.metadata.rip]\nstability = \"stabel\"\n",
    );
    let (code, output) = run(&["stability", "--check", "x"], &root);
    assert_eq!(code, 1, "拼错级别必须 exit 1，实际:\n{output}");
    assert!(output.contains("STABILITY_UNKNOWN"), "输出:\n{output}");
}

#[test]
fn top_level_package_stability_is_ignored() {
    // `[package] stability = "stable"` 是未知键：Cargo 会吞掉，我们也不能认，
    // 否则拼错位置也能悄悄变成承诺。它必须仍被读成 experimental。
    let root = synthetic_root("toplevel", "runner-contracts", "stability = \"stable\"\n");
    let (code, output) = run(&["stability", "--check", "x"], &root);
    assert_eq!(code, 0, "顶层 stability 不该生效，实际:\n{output}");
    assert!(output.contains("0 个 crate"), "输出:\n{output}");
}

#[test]
fn markdown_and_check_read_the_same_audit() {
    let root = synthetic_root("mk", "not-a-promise", BETA);
    let (code, md) = run(&["stability", "--markdown", "STABILITY.md"], &root);
    assert_eq!(code, 0, "生成 markdown 本身成功");
    assert!(md.contains("wrote STABILITY.md"));
    let text = std::fs::read_to_string(root.join("STABILITY.md")).expect("markdown");
    assert!(
        text.contains("STABILITY_UNGUARDED"),
        "文档要写清为什么红:\n{text}"
    );
}

#[test]
fn tampered_markdown_is_red_and_restores_green() {
    // 同源守卫的负控：手改文档不改声明 → 必须红；重跑生成器 → 回绿。
    let root = synthetic_root("drift", "runner-contracts", BETA);
    let (code, _) = run(&["stability", "--markdown", "STABILITY.md"], &root);
    assert_eq!(code, 0);
    let path = root.join("STABILITY.md");
    let mut text = std::fs::read_to_string(&path).expect("doc");
    text.push_str("\n<!-- tampered -->\n");
    std::fs::write(&path, text).expect("tamper");
    let (code, output) = run(&["stability", "--check", "STABILITY.md"], &root);
    assert_eq!(code, 1, "手改文档必须红，实际:\n{output}");
    assert!(output.contains("文档在撒谎"), "输出:\n{output}");

    let (code, _) = run(&["stability", "--markdown", "STABILITY.md"], &root);
    assert_eq!(code, 0);
    let (code, output) = run(&["stability", "--check", "STABILITY.md"], &root);
    assert_eq!(code, 0, "重跑生成器后应回绿，实际:\n{output}");
}
