# RIP Core 外部消费者接入烟测

| 项 | 值 |
|---|---|
| 状态 | 已通过（本地路径依赖、离线 vendored） |
| 日期 | 2026-12-11 |
| 基线 | Git HEAD `d91558927a45b808f1cc8844128b091247f9b2ac`；工作树包含未提交变更 |
| 自动化入口 | `scripts/core_external_consumer_smoke.sh` |
| CI | Rust job 的「Core 独立消费者接入烟测」步骤 |

## 一、目标

此前的 `RIP-CORE-COMPILE-PROOF.md` 验证了五个 crate 在隔离 Workspace 中可编译，但 `--all-targets` 只证明测试目标可编译，并不证明测试断言执行，也没有从一个仓库外的消费者包调用公开 API。

本烟测新增一个临时 Cargo package，位于 RIP Core 仓库之外，以普通 `[dependencies]` path dependency 引入六个 Workspace crate 与四个独立 package，并运行真实 Rust 测试。

## 二、覆盖面

| 消费 crate | 外部调用的公开接口 |
|---|---|
| `tool-registry` | `SUPPORTED_SCHEMA_VERSION` |
| `audit-engine` | `BUFFER_CAP`、`plugin_actions::INSTALL` |
| `runtime-gateway` | `DEFAULT_PROBE_INTERVAL` |
| `knowledge-contracts` | `CONTRACT_PLANE_VERSION`、`CONTRACTS`、`contract_docs()`、Knowledge Store v2 `WorkspaceId` / `PageRequest`、Ingestion v2 `IngestionJobId` / state |
| `tool-engine` | `RunDriver`；外部消费者实现该 trait 并验证 `Send + Sync` / trait object |
| `plugin-registry` | `SUPPORTED_SCHEMA_VERSION`、`v1_schema_json()`、`parse_document()` |

`plugin-registry::v1_schema_json()` 会触发编译期 Schema 资产引用，因此同时覆盖此前发现的仓库根 `schemas/plugin-manifest/v1.json` 资产依赖。

| `retrieval-fusion` | `FusionHit`、`reciprocal_rank_fusion()`；外部测试自行实现 hit 类型 |
| `tool-state-machine` | `RunState`、`is_legal()`；检查合法状态迁移与终态不可迁出 |
| `report-contract` | `from_json()`；校验 Report IR v1，确认不依赖数据库或 renderer |
| `runner-contracts` | 外部消费者实现 `RunnerV2`，构造 request/context/control/result；不依赖 Engine / DB |

## 三、执行方式

在仓库根目录运行：

```bash
bash scripts/core_external_consumer_smoke.sh
```

脚本行为：

1. 在系统临时目录创建仓库外的消费者 package。
2. 通过绝对 path dependency 引用当前工作树的六个 Workspace crate 与四个独立 package。
3. 将 Cargo registry 指向仓库内 vendor，保持离线。
4. 生成消费者自己的 Cargo.lock。
5. 以 `cargo test --offline --locked` 执行公开 API 测试。
6. 退出时只删除脚本自己创建的临时消费者目录。

## 四、实测结果

2026-12-11 本地执行结果：

```text
Locking 119 packages to highest compatible versions
Compiling knowledge-contracts v0.2.0
Compiling tool-registry v0.2.0
Compiling audit-engine v0.2.0
Compiling plugin-registry v0.2.0
Compiling runtime-gateway v0.2.0
Compiling tool-engine v0.2.0
Compiling rip-core-external-consumer v0.1.0
Finished test profile
running 1 test
test external_consumer_can_use_stable_public_surfaces ... ok

test result: ok. 1 passed; 0 failed; 0 ignored
CORE_EXTERNAL_CONSUMER=PASS
```

## 五、边界与尚未证明的事项

本烟测证明的是：仓库外 Cargo package 能通过本地 path dependency 解析六个 Workspace crate 与四个独立 package 的依赖闭包，并能实现 legacy `tool_engine::RunDriver` 和 storage-neutral `runner_contracts::RunnerV2`；构造 Knowledge Store v2 workspace/page 与 Ingestion v2 job/state；调用 `retrieval-fusion`、`tool-state-machine` 和 `report-contract` 的公开接口。`runner-contracts` 独立依赖树仅含 `serde_json`，不含 Tool Engine / DB / Agent。

它**不等于**以下结论：

- 尚未证明 crates.io 发布可行；这些 crate 当前仍为 `publish = false`。
- 尚未证明 Git dependency 在无 vendor、全新网络环境下的下载与解析。
- 尚未证明 `runner-contracts` 已有 SemVer 稳定承诺或 crates.io 发布准备。
- 尚未证明五个 crate 的所有公开 API 都具有 SemVer 稳定性。
- 尚未证明其余七个「抽 trait 后可复用」模块已独立集成。
- 尚未证明数据库密集型模块在没有 RIP 数据库迁移和 fixture 时仍能完成全部行为测试。

下一步应以外部消费者包为载具，逐批扩大到其余候选模块，并为稳定公开 API 建立版本兼容契约。
