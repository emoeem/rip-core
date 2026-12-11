//! RLIMIT_NOFILE 护栏的构造面单测（R7 补口）：CPU/AS 由 Manifest 声明，
//! fd 上限是宿主固定护栏，必须在两种包装机制里都落成真实参数——只测一种
//! 会把「首选机制可用」的宿主漏掉。
//!
//! 从 `native_rust.rs` 拆出（E9.1 大文件治理）；以子模块声明，`super::*`
//! 仍指向 `adapter::native_rust`，私有构造面照旧可见。

use super::*;
use std::path::Path;

fn adapter(max_open_files: Option<u64>) -> NativeRustAdapter {
    NativeRustAdapter::new(NativeRustConfig {
        max_open_files,
        ..NativeRustConfig::default()
    })
}

fn args_of(cmd: &Command) -> Vec<String> {
    cmd.get_args()
        .map(|a| a.to_string_lossy().to_string())
        .collect()
}

#[test]
fn prlimit_wrapper_carries_nofile_alongside_cpu_and_as() {
    let a = adapter(Some(512));
    let cmd = a.resource_command(
        ResolvedWrapper::Prlimit,
        &["/bin/true".to_string()],
        None,
        Some("64Mi"),
        30,
        Path::new("/tmp"),
    );
    let args = args_of(&cmd);
    assert!(args.contains(&"--nofile=512:512".to_string()), "{args:?}");
    assert!(args.contains(&"--cpu=30:30".to_string()), "{args:?}");
    assert!(
        args.contains(&"--as=67108864:67108864".to_string()),
        "{args:?}"
    );
    // 目标程序必须仍排在 `--` 之后，护栏不能吃掉 argv。
    let sep = args.iter().position(|a| a == "--").expect("separator");
    assert_eq!(args[sep + 1], "/bin/true");
}

#[test]
fn systemd_run_wrapper_carries_limit_nofile() {
    let a = adapter(Some(512));
    let cmd = a.resource_command(
        ResolvedWrapper::SystemdRun,
        &["/bin/true".to_string()],
        Some("500m"),
        None,
        30,
        Path::new("/tmp"),
    );
    let args = args_of(&cmd);
    assert!(args.contains(&"-pLimitNOFILE=512".to_string()), "{args:?}");
    assert!(args.contains(&"-pCPUQuota=50%".to_string()), "{args:?}");
}

#[test]
fn nofile_can_be_disabled_explicitly_but_default_is_on() {
    let off = adapter(None);
    let args = args_of(&off.resource_command(
        ResolvedWrapper::Prlimit,
        &["/bin/true".to_string()],
        None,
        None,
        30,
        Path::new("/tmp"),
    ));
    assert!(!args.iter().any(|a| a.starts_with("--nofile")), "{args:?}");
    // 默认（生产路径）必须有护栏，否则配置漂移会静默失去上限。
    assert_eq!(NativeRustConfig::default().max_open_files, Some(1024));
}

#[test]
fn unconfined_wrapper_has_no_limits() {
    let a = adapter(Some(64));
    let cmd = a.resource_command(
        ResolvedWrapper::Unconfined,
        &["/bin/true".to_string()],
        None,
        Some("1Mi"),
        30,
        Path::new("/tmp"),
    );
    let args = args_of(&cmd);
    // Unconfined 时 argv[0] 是 program 本身，get_args() 不含它。
    assert_eq!(cmd.get_program().to_string_lossy(), "/bin/true");
    assert!(args.is_empty(), "{args:?}");
}
