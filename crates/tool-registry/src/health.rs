//! 工具健康探针（P1-3）：把 Manifest 的 `health.probe` 真正跑一次，产出
//! `health_state` 值，供注册面与启动一致性校验写回 `tool.health_state`。
//!
//! 缺陷背景（`RIP-修复计划-2026-12-02.md` P1-3）：41 个 ACTIVE 工具的
//! `health_state` 全为空 —— 注册路径只写静态校验结果，从不实际探测；于是
//! 「manifest 文件已删除」「镜像 digest 全是 0」「二进制路径不存在」这类
//! 失效工具照样以 ACTIVE 出现在 tools/list 里，调用方才发现不可用。
//!
//! 探针口径（故意保守，只读、无副作用、不联网）：
//! - `exec`：跑 `probe.command`，检查退出码是否为 0；若声明了
//!   `expect_contains`，还要求 stdout+stderr 含该子串。
//! - `worker_ping`：容器/worker 通道不在本 crate 的职责面（需要 podman 与
//!   镜像），这里只做**可判定的前置条件检查** —— `runtime.type=podman_host`
//!   时检查镜像 digest 不是全 0 占位、`runtime.type=python_worker` 时检查
//!   `working_dir` 与 venv 路径存在。前置条件不成立即 `unhealthy`，成立则
//!   `unknown`（不冒充健康：真 ping 由 dispatch 侧完成）。
//! - `http_get`：纯本地探针不发起网络请求（避免注册动作产生外部副作用），
//!   只校验 `endpoint` 形状合法 → `unknown`。
//! - `none`：元数据条目，`not_applicable`（PolicyResolver 侧同样返
//!   NotApplicable，不派发）。
//!
//! `native_rust` 工具多一层硬检查：`runtime.binary` 必须存在且是文件。
//! 这条独立于 `health.probe.type`，因为「二进制没了」是比探测失败更硬的
//! 事实（P1-3 的 `rip.wsw.browser` 正是这种）。

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

/// 仓库根：从当前目录往上找第一个含 `.git` 的目录（或 Cargo.toml 含 `[workspace]`）。
///
/// 为什么需要它：manifest 里的 `runtime.command` 与 `runtime.binary` 都是**相对仓库根**
/// 写的（`workers/python/parsing_worker.py`、`target/release/rp-knowledge-fetch`），
/// 但探针跑在哪个目录取决于调用方——`cargo test -p tool-registry` 的 cwd 是
/// `crates/tool-registry`。直接用 `Path::exists()` 会因 cwd 不同得出相反结论：
/// 同一个 manifest 在 CLI 里是 unknown、在单测里是 unhealthy。那不是工具坏了，
/// 是探针量错了地方。
pub fn repo_root() -> PathBuf {
    let mut dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    loop {
        if dir.join(".git").exists() {
            return dir;
        }
        if let Ok(text) = std::fs::read_to_string(dir.join("Cargo.toml")) {
            if text.contains("[workspace]") {
                return dir;
            }
        }
        if !dir.pop() {
            return std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        }
    }
}

/// 把 manifest 里的路径解析成绝对路径：绝对路径原样返回，相对路径按仓库根展开。
fn resolve_repo_path(item: &str) -> PathBuf {
    let p = Path::new(item);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        repo_root().join(p)
    }
}

/// `health_state` 取值。写进 `tool.health_state` 的就是这些字面量。
pub const HEALTHY: &str = "healthy";
/// 前置条件不成立 / 探针失败。
pub const UNHEALTHY: &str = "unhealthy";
/// 通道不可在本进程判定（需要 podman、网络、真 worker 握手）。
pub const UNKNOWN: &str = "unknown";
/// 元数据条目，本就不该被探活。
pub const NOT_APPLICABLE: &str = "not_applicable";

/// 一次探针的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeOutcome {
    /// 写入 `tool.health_state` 的值。
    pub state: &'static str,
    /// 判定依据（写进日志；也是排障时唯一能看的东西）。
    pub detail: String,
}

impl ProbeOutcome {
    fn new(state: &'static str, detail: impl Into<String>) -> Self {
        Self {
            state,
            detail: detail.into(),
        }
    }

    /// 是否该在注册面直接给 ACTIVE（只有 healthy 才配）。
    pub fn is_usable(&self) -> bool {
        self.state == HEALTHY
    }
}

/// 探针超时上限（Manifest 的 `health.probe.timeout_ms` 可下调，不可上调过此值）。
const MAX_PROBE_TIMEOUT: Duration = Duration::from_secs(30);

/// 对一个已通过静态校验的 Manifest 跑一次健康探针。
///
/// 纯函数式：不写库、不改文件、不发网络请求。任何内部错误都折算成
/// `unhealthy` + detail，不向上抛 —— 探针本身失败不该让注册流程崩。
pub fn probe_manifest(manifest: &Value) -> ProbeOutcome {
    // 1) 二进制存在性（最硬的检查，先做）。
    let runtime_type = manifest
        .get("runtime")
        .and_then(|r| r.get("type"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    if runtime_type == "native_rust" {
        let binary = manifest
            .get("runtime")
            .and_then(|r| r.get("binary"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        if binary.is_empty() {
            return ProbeOutcome::new(UNHEALTHY, "runtime.type=native_rust 但 runtime.binary 为空");
        }
        let path = resolve_repo_path(binary);
        if !path.exists() {
            return ProbeOutcome::new(
                UNHEALTHY,
                format!(
                    "runtime.binary {binary} 不存在（按仓库根解析为 {}）",
                    path.display()
                ),
            );
        }
        if !path.is_file() {
            return ProbeOutcome::new(UNHEALTHY, format!("runtime.binary {binary} 不是文件"));
        }
    }

    // 1.5) 「必须能被探」的前提：只有可执行工具才谈得上健康。
    //
    // 缺陷背景（审计 2026-12-13）：`manifests/` 下混着三类**不是工具**的文件 ——
    //   · `kind=knowledge`（知识源插件，10 个）：没有 runtime，只有 source；
    //   · `kind=model_provider`（1 个）：没有 runtime，只有 authority/模型清单；
    //   · 无 `kind` 的索引/声明文件（`plugins/catalog.json`、
    //     `capabilities/host-catalog-seed.json`、`packs/planned/*.json`）：顶层
    //     是 `entries` / `pack_id`，连 id 都没有。
    // 它们此前一律落进「manifest 缺 health.probe ⇒ unhealthy」，于是整批
    // manifest 的健康面里 19 条 unhealthy 有 18 条是这种**类别误判**，真该修
    // 的失效工具被淹在里面。判据按其自身形状（有没有 runtime / kind 词），
    // 不看目录名 —— 目录名会把 `manifests/tools/` 之外的一切都误伤。
    let kind = manifest.get("kind").and_then(Value::as_str);
    let has_runtime = manifest.get("runtime").is_some();
    if !has_runtime && kind != Some("tool") {
        return ProbeOutcome::new(
            NOT_APPLICABLE,
            format!(
                "非可执行条目（kind={}，无 runtime）：不参与健康探测",
                kind.unwrap_or("<无 kind 的索引/声明文件>")
            ),
        );
    }

    let probe = match manifest.get("health").and_then(|h| h.get("probe")) {
        Some(p) => p,
        None => return ProbeOutcome::new(UNHEALTHY, "manifest 缺 health.probe"),
    };
    let ptype = probe
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let timeout = probe_timeout(probe);
    match ptype {
        "exec" => probe_exec(probe, timeout),
        "worker_ping" => probe_worker_ping(manifest, runtime_type),
        "http_get" => probe_http_get(probe),
        "none" => ProbeOutcome::new(NOT_APPLICABLE, "health.probe.type=none（元数据条目）"),
        other => ProbeOutcome::new(UNHEALTHY, format!("health.probe.type {other:?} 不在词表")),
    }
}

fn probe_timeout(probe: &Value) -> Duration {
    let ms = probe
        .get("timeout_ms")
        .and_then(Value::as_i64)
        .unwrap_or(5000);
    let ms = if ms <= 0 { 5000 } else { ms as u64 };
    Duration::from_millis(ms).min(MAX_PROBE_TIMEOUT)
}

/// `exec`：真跑一次，判退出码（+ 可选关键字）。
fn probe_exec(probe: &Value, timeout: Duration) -> ProbeOutcome {
    let Some(argv) = probe.get("command").and_then(Value::as_array) else {
        return ProbeOutcome::new(UNHEALTHY, "health.probe.type=exec 缺 command 数组");
    };
    let argv: Vec<String> = argv
        .iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    let Some(program) = argv.first() else {
        return ProbeOutcome::new(UNHEALTHY, "health.probe.command 为空");
    };

    let started = Instant::now();
    let child = Command::new(program)
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let child = match child {
        Ok(c) => c,
        Err(e) => return ProbeOutcome::new(UNHEALTHY, format!("spawn {program} 失败: {e}")),
    };

    // 自带超时：直接 kill（不用 wait_timeout crate —— 本 crate 依赖面保持最小）。
    let output = match wait_with_timeout(child, timeout) {
        Ok(o) => o,
        Err(detail) => return ProbeOutcome::new(UNHEALTHY, detail),
    };
    let elapsed = started.elapsed();
    if !output.status.success() {
        let code = output
            .status
            .code()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "signal".to_string());
        return ProbeOutcome::new(
            UNHEALTHY,
            format!("{} 退出码 {code}（{elapsed:?}）", argv.join(" ")),
        );
    }

    if let Some(needle) = probe.get("expect_contains").and_then(Value::as_str) {
        let haystack = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        if !haystack.contains(needle) {
            return ProbeOutcome::new(
                UNHEALTHY,
                format!("{} 输出不含预期关键字 {needle:?}", argv.join(" ")),
            );
        }
    }
    ProbeOutcome::new(HEALTHY, format!("{} 退出 0（{elapsed:?}）", argv.join(" ")))
}

/// 无 wait_timeout 依赖的超时等待：轮询 try_wait，超时 kill。
fn wait_with_timeout(
    mut child: std::process::Child,
    timeout: Duration,
) -> Result<std::process::Output, String> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {}
            Err(e) => return Err(format!("wait 失败: {e}")),
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("探针超时（>{timeout:?}）已 kill"));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child
        .wait_with_output()
        .map_err(|e| format!("收集输出失败: {e}"))
}

/// `worker_ping`：容器/worker 通道的前置条件检查（见模块注释的口径）。
fn probe_worker_ping(manifest: &Value, runtime_type: &str) -> ProbeOutcome {
    let runtime = manifest.get("runtime").unwrap_or(&Value::Null);
    match runtime_type {
        "podman_host" => {
            let image = runtime
                .get("image")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if image.is_empty() {
                return ProbeOutcome::new(
                    UNHEALTHY,
                    "runtime.type=podman_host 但 runtime.image 为空",
                );
            }
            // 占位 digest（全 0）= 镜像从未构建（P1-3 的 rip.security.zap）。
            if let Some(idx) = image.find("@sha256:") {
                let digest = &image[idx + 8..];
                if !digest.is_empty() && digest.chars().all(|c| c == '0') {
                    return ProbeOutcome::new(
                        UNHEALTHY,
                        format!("镜像 digest 为全 0 占位（{image}），镜像从未构建"),
                    );
                }
                if digest.len() != 64 || !digest.chars().all(|c| c.is_ascii_hexdigit()) {
                    return ProbeOutcome::new(UNHEALTHY, format!("镜像 digest 形状非法: {digest}"));
                }
            } else {
                return ProbeOutcome::new(UNHEALTHY, format!("镜像未按 digest 钉定: {image}"));
            }
            ProbeOutcome::new(
                UNKNOWN,
                format!("镜像 digest 形状合法，但容器握手不在注册面（{image}）"),
            )
        }
        "python_worker" => {
            let command = runtime
                .get("command")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).collect::<Vec<_>>())
                .unwrap_or_default();
            if command.is_empty() {
                return ProbeOutcome::new(UNHEALTHY, "runtime.type=python_worker 但 command 为空");
            }
            // command 里指向仓库内文件的项做存在性检查（第一个非解释器项）。
            for item in &command {
                if item.starts_with('-') || !item.contains('/') {
                    continue;
                }
                // command 里的路径是相对仓库根写的，而探针 cwd 取决于调用方
                // （cargo test 在 crates/tool-registry）。必须按仓库根展开，
                // 否则同一个 manifest 会因 cwd 不同得出相反结论。
                let resolved = resolve_repo_path(item);
                if !resolved.exists() {
                    return ProbeOutcome::new(
                        UNHEALTHY,
                        format!(
                            "worker 入口 {item} 不存在（按仓库根解析为 {}）",
                            resolved.display()
                        ),
                    );
                }
            }
            ProbeOutcome::new(UNKNOWN, "worker 入口存在，握手不在注册面".to_string())
        }
        other => ProbeOutcome::new(
            UNHEALTHY,
            format!("health.probe.type=worker_ping 与 runtime.type={other:?} 不匹配"),
        ),
    }
}

/// `http_get`：只校验 endpoint 形状（注册面不发网络请求）。
fn probe_http_get(probe: &Value) -> ProbeOutcome {
    let endpoint = probe
        .get("endpoint")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if endpoint.is_empty() {
        return ProbeOutcome::new(UNHEALTHY, "health.probe.type=http_get 缺 endpoint");
    }
    if !(endpoint.starts_with("http://") || endpoint.starts_with("https://")) {
        return ProbeOutcome::new(UNHEALTHY, format!("endpoint 不是 http(s): {endpoint}"));
    }
    ProbeOutcome::new(
        UNKNOWN,
        format!("endpoint 形状合法，注册面不发起网络探测（{endpoint}）"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn native_manifest(binary: &str, probe: Value) -> Value {
        json!({
            "id": "rip.test.x",
            "runtime": {"type": "native_rust", "binary": binary},
            "health": {"probe": probe}
        })
    }

    #[test]
    fn missing_binary_is_unhealthy_even_if_probe_would_pass() {
        let m = native_manifest(
            "/nonexistent/x",
            json!({"type": "exec", "command": ["true"]}),
        );
        let o = probe_manifest(&m);
        assert_eq!(o.state, UNHEALTHY);
        assert!(o.detail.contains("不存在"));
    }

    #[test]
    fn exec_probe_passes_on_zero_exit() {
        let m = native_manifest("/bin/sh", json!({"type": "exec", "command": ["true"]}));
        let o = probe_manifest(&m);
        assert_eq!(o.state, HEALTHY);
    }

    #[test]
    fn exec_probe_fails_on_nonzero_exit() {
        let m = native_manifest("/bin/sh", json!({"type": "exec", "command": ["false"]}));
        assert_eq!(probe_manifest(&m).state, UNHEALTHY);
    }

    #[test]
    fn exec_probe_checks_expected_keyword() {
        let ok = native_manifest(
            "/bin/sh",
            json!({"type": "exec", "command": ["echo", "hello"], "expect_contains": "hello"}),
        );
        assert_eq!(probe_manifest(&ok).state, HEALTHY);
        let bad = native_manifest(
            "/bin/sh",
            json!({"type": "exec", "command": ["echo", "hello"], "expect_contains": "bye"}),
        );
        assert_eq!(probe_manifest(&bad).state, UNHEALTHY);
    }

    #[test]
    fn placeholder_image_digest_is_unhealthy() {
        let m = json!({
            "id": "rip.test.zap",
            "runtime": {"type": "podman_host", "image": "localhost/x@sha256:0000000000000000000000000000000000000000000000000000000000000000"},
            "health": {"probe": {"type": "worker_ping"}}
        });
        let o = probe_manifest(&m);
        assert_eq!(o.state, UNHEALTHY);
        assert!(o.detail.contains("全 0"));
    }

    #[test]
    fn manifest_paths_resolve_against_the_repo_root_not_the_cwd() {
        // 绝对路径原样返回
        let abs = resolve_repo_path("/tmp/definitely-absolute");
        assert!(abs.is_absolute());
        assert_eq!(abs, PathBuf::from("/tmp/definitely-absolute"));

        // 相对路径必须按仓库根展开，而不是按当前工作目录。
        // 这条是 b1 三件 python_worker 判红的根因：cargo test 的 cwd 是
        // crates/tool-registry，`workers/python/x.py` 在那里当然不存在。
        let root = repo_root();
        assert!(
            root.join("Cargo.toml").is_file(),
            "repo_root 必须指向含 workspace Cargo.toml 的目录，实际: {}",
            root.display()
        );
        let rel = resolve_repo_path("workers/python/parsing_worker.py");
        assert_eq!(rel, root.join("workers/python/parsing_worker.py"));
        assert!(rel.is_file(), "解析结果必须真实存在: {}", rel.display());
    }

    #[test]
    fn metadata_entry_is_not_applicable() {
        let m = json!({
            "id": "rip.test.meta",
            "runtime": {"type": "python_worker", "command": ["python3", "workers/x.py"]},
            "health": {"probe": {"type": "none"}}
        });
        assert_eq!(probe_manifest(&m).state, NOT_APPLICABLE);
    }

    /// 非可执行条目不该被当成「失效工具」。
    ///
    /// 缺陷背景：`manifests/plugins/*.json`（kind=knowledge）、
    /// `manifests/model-providers/*.json`（kind=model_provider）以及
    /// `plugins/catalog.json` / `capabilities/host-catalog-seed.json` /
    /// `packs/planned/*.json`（无 kind 的索引与声明文件）都没有 `runtime`。
    /// 修复前它们全部落进「manifest 缺 health.probe ⇒ unhealthy」，
    /// 19 条 unhealthy 里 18 条是这种类别误判。
    #[test]
    fn non_executable_manifest_kinds_are_not_applicable_not_unhealthy() {
        // 知识源插件：有 kind、无 runtime、无 health。
        let knowledge = json!({
            "schema_version": "1",
            "id": "knowledge.cve-v5",
            "kind": "knowledge",
            "source": {"type": "url", "uri": "https://example.invalid/cve.json"}
        });
        assert_eq!(probe_manifest(&knowledge).state, NOT_APPLICABLE);

        // 模型供应商：有 kind、无 runtime。
        let provider = json!({
            "schema_version": "1",
            "kind": "model_provider",
            "entry_key": "openai.compatible"
        });
        assert_eq!(probe_manifest(&provider).state, NOT_APPLICABLE);

        // 索引/声明文件：连 kind 都没有，顶层是 entries / pack_id。
        let catalog = json!({"schema_version": "1", "entries": [], "content_sha256": "0"});
        assert_eq!(probe_manifest(&catalog).state, NOT_APPLICABLE);
        let pack = json!({"schema_version": "1", "pack_id": "document", "status": "planned"});
        assert_eq!(probe_manifest(&pack).state, NOT_APPLICABLE);

        // 反例（负控）：**声明自己是 tool 却没有 runtime** 仍然是缺陷，
        // 不能被这条豁免顺手放过。
        let broken_tool = json!({"schema_version": "1", "id": "rip.x", "kind": "tool"});
        assert_eq!(probe_manifest(&broken_tool).state, UNHEALTHY);
        assert!(probe_manifest(&broken_tool)
            .detail
            .contains("缺 health.probe"));

        // 反例（负控）：**有 runtime 但缺 health** 也仍然是缺陷。
        let no_probe = json!({
            "id": "rip.x",
            "runtime": {"type": "native_rust", "binary": "/bin/sh"},
            "kind": "tool"
        });
        assert_eq!(probe_manifest(&no_probe).state, UNHEALTHY);
    }

    #[test]
    fn http_probe_only_validates_shape() {
        let m = json!({
            "id": "rip.test.http",
            "runtime": {"type": "python_worker", "command": ["python3"]},
            "health": {"probe": {"type": "http_get", "endpoint": "http://127.0.0.1:9/health"}}
        });
        assert_eq!(probe_manifest(&m).state, UNKNOWN);
        let bad = json!({
            "id": "rip.test.http",
            "runtime": {"type": "python_worker", "command": ["python3"]},
            "health": {"probe": {"type": "http_get", "endpoint": "ftp://x"}}
        });
        assert_eq!(probe_manifest(&bad).state, UNHEALTHY);
    }
}
