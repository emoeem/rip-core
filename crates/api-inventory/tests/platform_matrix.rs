//! `rp-api platform` 的行为契约（A3 平台矩阵）：
//!
//! - 已提交基线 `docs/api/platform-matrix.json` 与当前源码一致 → exit 0；
//! - 新加一处平台条件（`#[cfg(unix)]`）而不登记 → **PLATFORM-NEW**，exit 1；
//! - 基线登记了某 crate 有 `unix`、代码里已经没有 → **PLATFORM-STALE**，exit 1；
//! - 负向谓词 `not(target_os = "linux")` 与正向是两个承诺面，必须分开记；
//! - 基线文件缺失 → exit 2；
//! - `tests/` 下的平台条件同样入矩阵（集成测试的平台面也是承诺面）。
//!
//! 判据为什么长这样：这张矩阵的唯一用途是「新增一个平台承诺面时有人被拦下」。
//! 所以正控（干净基线绿）必须配负控（加一行 cfg 就红、删一行就红）——
//! 只测「绿」等于没测，扫描器自己写错了也照样绿。

use std::path::{Path, PathBuf};
use std::process::Command;

/// 造一个带平台的合成仓：一个 crate、`src/lib.rs` 一处 `cfg(unix)`。
fn synthetic_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rip-a3-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let crate_dir = dir.join("crates").join("alpha");
    std::fs::create_dir_all(crate_dir.join("src")).expect("crate src");
    std::fs::create_dir_all(crate_dir.join("tests")).expect("crate tests");
    std::fs::create_dir_all(&dir).expect("root exists");
    std::fs::write(
        dir.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/alpha\"]\n",
    )
    .expect("workspace manifest");
    std::fs::write(
        crate_dir.join("Cargo.toml"),
        "[package]\nname = \"alpha\"\nversion = \"0.2.0\"\nedition = \"2021\"\n",
    )
    .expect("crate manifest");
    std::fs::write(
        crate_dir.join("src/lib.rs"),
        "#[cfg(unix)]\npub fn use_fork() {}\n\npub fn portable() {}\n",
    )
    .expect("crate source");
    std::fs::write(
        crate_dir.join("tests/smoke.rs"),
        "pub fn no_platform_here() {}\n",
    )
    .expect("test source");
    dir
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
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
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr),
    )
}

#[test]
fn committed_baseline_is_clean() {
    let root = repo_root();
    assert!(
        root.join("docs/api/platform-matrix.json").exists(),
        "A3 基线必须入库：docs/api/platform-matrix.json"
    );
    let (code, output) = run(
        &["platform", "--check", "docs/api/platform-matrix.json"],
        &root,
    );
    assert_eq!(code, 0, "已提交基线应一致，实际输出:\n{output}");
    assert!(output.contains("platform matrix OK"), "输出:\n{output}");
}

#[test]
fn new_platform_branch_is_red() {
    let root = synthetic_root("new");
    let (code, _) = run(&["platform", "--write", "baseline.json"], &root);
    assert_eq!(code, 0, "写基线应成功");
    // 新增一处 windows 条件 → 相对基线是 PLATFORM-NEW。
    std::fs::write(
        root.join("crates/alpha/src/lib.rs"),
        "#[cfg(unix)]\npub fn use_fork() {}\n\n#[cfg(windows)]\npub fn use_named_pipe() {}\n",
    )
    .expect("append platform branch");
    let (code, output) = run(&["platform", "--check", "baseline.json"], &root);
    assert_eq!(code, 1, "新增平台面必须 exit 1，实际输出:\n{output}");
    assert!(output.contains("PLATFORM-NEW"), "输出:\n{output}");
    assert!(output.contains("windows"), "输出:\n{output}");
}

#[test]
fn dropped_platform_branch_is_stale() {
    let root = synthetic_root("stale");
    let (code, _) = run(&["platform", "--write", "baseline.json"], &root);
    assert_eq!(code, 0);
    std::fs::write(
        root.join("crates/alpha/src/lib.rs"),
        "pub fn use_fork() {}\n\npub fn portable() {}\n",
    )
    .expect("drop platform branch");
    let (code, output) = run(&["platform", "--check", "baseline.json"], &root);
    assert_eq!(code, 1, "退役平台面必须 exit 1，实际输出:\n{output}");
    assert!(output.contains("PLATFORM-STALE"), "输出:\n{output}");
}

#[test]
fn negated_predicate_is_a_separate_axis() {
    let root = synthetic_root("negated");
    std::fs::write(
        root.join("crates/alpha/src/lib.rs"),
        "#[cfg(target_os = \"linux\")]\npub fn fast_path() {}\n\n#[cfg(not(target_os = \"linux\"))]\npub fn slow_path() {}\n",
    )
    .expect("write negated predicate");
    let (code, output) = run(&["platform", "--write", "baseline.json"], &root);
    assert_eq!(code, 0, "输出:\n{output}");
    let baseline = std::fs::read_to_string(root.join("baseline.json")).expect("baseline");
    assert!(
        baseline.contains("target_os=linux") && baseline.contains("!target_os=linux"),
        "正负谓词必须分成两条轴，基线:\n{baseline}"
    );
}

#[test]
fn tests_dir_platform_branches_are_scanned() {
    let root = synthetic_root("testsdir");
    std::fs::write(
        root.join("crates/alpha/tests/smoke.rs"),
        "#[cfg(target_arch = \"aarch64\")]\npub fn arm_only() {}\n",
    )
    .expect("write test platform branch");
    let (_, output) = run(&["platform"], &root);
    assert!(
        output.contains("target_arch=aarch64"),
        "tests/ 下的平台条件必须入矩阵，输出:\n{output}"
    );
    assert!(
        output.contains("tests/smoke.rs"),
        "命中要带文件路径（能定位），输出:\n{output}"
    );
}

#[test]
fn missing_baseline_exits_two() {
    let root = synthetic_root("missing");
    let (code, output) = run(&["platform", "--check", "does-not-exist.json"], &root);
    assert_eq!(code, 2, "基线缺失必须 exit 2，实际输出:\n{output}");
}

#[test]
fn no_platform_code_reports_zero_hits() {
    // 反控：一个完全没有平台条件的仓，矩阵必须为空（扫描器不能靠误命中凑数）。
    let root = synthetic_root("clean");
    std::fs::write(
        root.join("crates/alpha/src/lib.rs"),
        "// cfg(unix) 写在注释里不算\npub fn portable() {}\n",
    )
    .expect("write comment-only source");
    let (code, output) = run(&["platform", "--write", "baseline.json"], &root);
    assert_eq!(code, 0, "输出:\n{output}");
    assert!(
        output.contains("0 platform hits"),
        "注释里的 cfg 不得命中，输出:\n{output}"
    );
}

#[test]
fn cfg_inside_string_literal_is_not_a_hit() {
    // 真实回归：合成仓夹具与 toml 解析用例会把整段源码写成字符串
    // （`"#[cfg(unix)]\npub fn f() {}"`），扫描器曾把它当成一条平台承诺面，
    // 于是矩阵里凭空多出一条没人写过的分支。
    // 判据不是「字符串里不扫」，而是「扫描器会为它编出一条假承诺」——
    // 所以夹具必须让 `cfg(` 前面是一个**非引号**字符（`[`），否则这条用例
    // 只是被上一条正则顺手挡掉，证明不了 `inside_string` 在起作用。
    let root = synthetic_root("stringlit");
    std::fs::write(
        root.join("crates/alpha/src/lib.rs"),
        "pub fn fixture() {}\n\n#[test]\nfn writes_a_synthetic_crate() {\n    let text = \"#[cfg(unix)]\\npub fn use_fork() {}\\n\";\n    assert!(!text.is_empty());\n}\n",
    )
    .expect("write string-literal fixture");
    let (code, output) = run(&["platform", "--write", "baseline.json"], &root);
    assert_eq!(code, 0, "输出:\n{output}");
    assert!(
        output.contains("0 platform hits"),
        "字符串字面量里的 cfg 不得命中，输出:\n{output}"
    );
}

#[test]
fn markdown_render_is_idempotent_and_lineno_free() {
    // CI 用 `diff` 守「文档与矩阵同源」。行号会把 diff 变成噪声（在任何地方
    // 加一行代码都会改文档），所以 Markdown 必须不含 `:行号`。
    let root = synthetic_root("idem");
    let (code, first) = run(&["platform"], &root);
    assert_eq!(code, 0);
    let (_, second) = run(&["platform"], &root);
    assert_eq!(first, second, "两次渲染必须逐字节一致");
    assert!(
        !first.contains(".rs:"),
        "Markdown 不得带行号（会与 CI diff 打架），输出:\n{first}"
    );
    assert!(first.contains("处数"), "聚合列应存在:\n{first}");
}
