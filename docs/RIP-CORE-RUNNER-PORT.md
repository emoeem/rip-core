# RIP Core Runner Port v2

## 1. 两个不同层次的 Port

RIP Core 现在明确区分 **runtime execution port** 与 **legacy lifecycle driver**：

- `runner-contracts` 是独立 package，定义存储中立的 `RunnerV2` 执行契约。第三方 Runner 只需依赖该 package，不需要 `tool-engine`、Agent、Registry、SQLite 或 PostgreSQL。
- `tool-engine::RunDriver` 是兼容中的旧生命周期 facade，仍接收 `&Engine` 和 `run_id`，负责调用既有 Engine 生命周期路径。它不是独立 Runner SDK，后续迁移完成后才可考虑弃用。

## 2. 新契约 package

路径：`crates/runner-contracts`（独立于 Cargo Workspace，`publish = false`，当前版本 `0.1.0`）。

依赖闭包：只有 `serde_json`；`cargo tree --manifest-path crates/runner-contracts/Cargo.toml` 不含 `tool-engine`、`database`、`domain` 或 Agent。

核心 API：

| 类型 | 职责 |
|---|---|
| `RunnerRequest` | 不可变 run/tool/version、已校验 task、预算、幂等键 |
| `RunnerContext` | workspace、task、trace、caller 只读元数据；不含数据库句柄 |
| `RunnerBudget` | timeout 1–600000 ms，输出 256 B–64 MiB |
| `RunControl` | 协作取消检查和 advisory progress 回报 |
| `RunnerOutcome` | 成功、工具失败、超时、取消的执行结果，不是 ToolRun 终态 |
| `RunnerArtifact` | 角色、URI、SHA-256、大小、MIME、provenance；只描述，不写库 |
| `RunnerEnvironment` | runtime、node、image、worker protocol、非秘密 host fingerprint |
| `RunnerExecution` | outcome + artifacts + environment + elapsed time |
| `RunnerFailure` | 执行前/基础设施失败的类别、代码、消息、retryable 和 summary |
| `RunnerV2` | `execute(request, context, control)`，没有 Engine / Pool / Registry 参数 |

`RunnerV2` 的职责是执行，不得自行改变 ToolRun 状态、写 Artifact/Evidence 数据库行、绕过 output schema 或构造最终 ToolRunResult。Engine 仍然是唯一 terminalization owner。

## 3. 已接入的实现

- `PythonWorkerAdapter` 与 `tool_engine::PythonWorkerRunner` 都实现 `runner_contracts::RunnerV2`。
- `execute_via_engine` 已通过 `RunnerV2::execute` 调用 Python Worker，不再直接调用旧 `execute(cancel_after)`；Engine 构造不可变 `RunnerRequest` / `RunnerContext`，并注入 Engine-backed `RunControl`。
- `EngineRunControl` 只在可信 host adapter 中持有 Engine；Runner 只看到 `RunControl`。它轮询已持久化的 `cancel_requested_at`，并兼容 `cancel_after` 定时取消；Python Worker 每 50 ms 最多轮询一次。
- Worker JSON-RPC cancel 仍使用现有协议；取消结果映射为 `RunnerOutcome::Cancelled`，再由 Engine 负责 ToolRun terminalization。
- Engine 已接入 `RunnerArtifact` 元数据校验和 Artifact 行登记桥接；SHA-256、URI 控制字符、角色、provenance 和有符号 64-bit size 均 fail-closed。整个 Runner artifact batch 现在在单个 SQLite transaction 中登记，任何一条写入失败都会回滚整批，避免部分 Artifact 行残留。Python Worker 当前不产生 RunnerArtifact，截断 Artifact 仍沿用既有路径。
- `RunnerEnvironment` 的 runtime_type / runtime_node_id 已进入 terminal envelope；image_digest / host_fingerprint 仍待后续扩展。
- 新增真实 Python debug worker 测试：独立 RunControl 可直接取消且不创建 Engine；另有外部线程通过 Engine.request_cancel 发起取消，RunnerV2 观察到持久化请求并正确返回 CANCELLED。
- `scripts/core_external_consumer_smoke.sh` 已验证仓库外 Cargo consumer 能直接实现 `RunnerV2`。

## 4. 兼容策略

旧路径仍可用：

- `tool_engine::RunDriver`
- `agent_engine::tool_link::{RunDriver, MockDriver, PythonWorkerDriver}`
- `agent_engine::ToolLink`

新实现优先依赖 `runner-contracts::RunnerV2`；需要接入现有 ToolRun 生命周期时，由受信任的 Engine orchestration adapter 负责转换请求、提供 RunControl、验证输出、登记 artifacts 并构造 terminal envelope。

## 5. 尚未完成的 H3 工作

本次是 H3 的第二批，不是完整 Runner 迁移：

1. Python `execute_via_engine` 已调用 RunnerV2，但仍是 Python 专用 orchestration；尚未抽取通用 Engine-owned `RunnerOrchestrator`，无法通过同一调度器替换任意 RunnerV2。
2. Engine-backed cancellation 已完成；进度回报仍是 advisory no-op，没有持久化 progress event / rate limit / audit adapter。
3. RunnerArtifact → Artifact row bridge 已完成第一版，登记操作已事务化；Python Worker 当前不产生 RunnerArtifact，缺少真实 artifact-emitting Runner 的端到端 conformance；Artifact bytes/materialization 与 URI allowlist 仍需治理。
4. Container / Native Rust adapter 尚未实现 `RunnerV2`；二者仍通过 `execute_*_via_engine` 直接访问 Engine。
5. 尚无完整 conformance suite 覆盖 partial artifacts、worker crash、deadline、duplicate callback、terminal replay 和跨 Runner 统一 Engine terminalization。
6. package 仍 `publish = false`；没有 SemVer 承诺、fresh remote Git consumer 或独立发布流程。

## 6. 验证

- `cargo test --manifest-path crates/runner-contracts/Cargo.toml --offline`：2 unit + 1 external consumer passed。
- `cargo clippy --manifest-path crates/runner-contracts/Cargo.toml --offline --all-targets -- -D warnings`：通过。
- `cargo test --offline -p tool-engine --no-fail-fast`：全量通过；`python_worker_e2e` 10 passed，包括 timed control 与外部 Engine cancel 两种取消路径。
- Runner artifact batch registration 使用 `Pool::with_tx`，与 run 的 trace_id 读取共用同一事务；写入失败整批回滚。
- `cargo clippy --offline -p tool-engine --all-targets -- -D warnings`：通过。
- `bash scripts/core_external_consumer_smoke.sh`：`CORE_EXTERNAL_CONSUMER=PASS`。

不要将此阶段描述为“Runner 已完全解耦”或“Runner SDK 已可正式发布”。
