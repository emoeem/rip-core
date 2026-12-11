# 支持矩阵与「不支持」声明（E10 D4 + R12 + A3 的收口文档）

这份文档回答三个问题，且只写**可以核对的**内容：

1. 这套东西在什么平台上被验证过（R12）；
2. 什么明确不支持（D4）——写出来是为了让「没做」和「忘了测」区分开；
3. 版本与兼容承诺到哪一步（A3：SemVer / CHANGELOG / 支持窗口）。

## 1. 已验证平台（只有一行是真的）

| 维度 | 值 | 证据 |
|---|---|---|
| OS | CachyOS（Arch 系，滚动） | `lsb_release`-等价文件：`/etc/os-release` → `PRETTY_NAME="CachyOS"` |
| 架构 | x86_64 | `uname -m` |
| Rust | 1.99.1 (58cf8f9c3 2026-10-13) | `rustc --version` |
| Cargo | 1.99.1 (5f94df478 2026-08-27)，走 rsproxy 镜像 + 离线 vendor | `cargo --version`；`.cargo/config.toml` |
| Python | 3.14.10（脚本一律 `python3 -I`，纯标准库） | `python3 --version` |
| Node | v24.22.3（仅 `web/` 与 `workers/` 侧的既有资产需要） | `node --version` |
| SQLite | 由 `rusqlite` 内嵌编译（系统库版本不参与） | `crates/database/src/lib.rs` |
| CI | GitHub Actions，10 个 job 全部 `runs-on: ubuntu-latest`（含 `remote-consumer` 与 `platform-guard`） | `.github/workflows/ci.yml` |

**本机没有验证过**（因此不能声称支持）：

- **任何非 x86_64 架构**：aarch64 / armv7 / riscv64 上没有跑过 `cargo test --workspace`；
  CI 也没有 matrix。`target/` 的可重复性只在 x86_64 上验证过。
- **任何非 Linux 宿主**：macOS / Windows 未跑过。代码里没有 `#[cfg(windows)]` 分支，
  但也没有人验证过 `rusqlite` 的 bundled 编译在 MSVC 下是否成立。
- **musl 静态目标**：未构建、未测试。
- **PostgreSQL 路径（本机）**：`pg_isready` 在本机无响应且 `RP_TEST_PG_DSN` 未设置，
  本机跑不了。**但 CI 的 `postgres` job 是真的在跑**（`RP_REQUIRE_PG_TESTS=1`，run
  48737718885 / 48741250571 均 success）——所以 PG 是「CI 上验证过、本机不可复现」，
  不是「从未验证」。这条区别很重要：本机自测给出的 PG 结论一律作废，以 CI 为准。
- **Podman 隔离路径**：`podman info` 直接崩在
  `Failed to obtain podman configuration: set sticky bit on: chmod /run/user/1000/libpod: read-only file system`，
  因此 `podman_host` / `podman_vm` 两种隔离档位在本机**不可执行**，相关用例只能靠代码审阅。
- **网络面**：本机离线。任何需要真实外网（advisory DB 刷新、远程 Git revision consumer、
  npm 审计端点、Playwright 远程资源）的验证都没有做。

## 1.1 CI 平台支持面（R12：把隐式支持变成声明 + 守面）

| 维度 | 声明值 | 守面方式 |
| --- | --- | --- |
| Runner OS | `ubuntu-latest`（Linux） | `platform-guard` job 断言 `RUNNER_OS == Linux`，不等则红并指向本节 |
| Runner 架构 | `x86_64`（`RUNNER_ARCH == X64`） | 同上，断言 `RUNNER_ARCH == X64` 且 `uname -m == x86_64` |
| 工具链 | Rust 1.99.1（`dtolnay/rust-toolchain@1.99.1`） | 每个 Rust job 显式钉版本，不用 `stable` |
| Matrix | **没有** matrix（单平台单架构） | 无 matrix 即无隐式承诺；要加平台必须先改本节 + 补该平台实跑证据 |

为什么要一个只做断言的 job：没有它，「支持什么平台」就只存在于 `runs-on` 的字面里，
换 runner 是静默的（CI 全绿、支持面悄悄变了）。有了它，换平台那次提交必然红，
并把人引到本节——**声明的变化必须是一次显式的提交**，不能是 `runs-on` 的副作用。

## 2. 「不支持」声明（明确不做，不是没做完）

以下能力是**设计上不做**，不是 backlog：

| 项 | 声明 | 理由 |
|---|---|---|
| 第三方记忆 provider（Zep / Mem0 / 向量库托管服务） | 不支持 | 记忆只落本地 SQLite（`memory-plane`）。第三方 provider 需要真实凭据与网络面，离线无法验证，且会把「谁能在本地读到别人的记忆」这个问题从 SQL 层推到一个不可审计的服务里 |
| 记忆层的 HTTP 代理矩阵 | 不支持 | 同上；`memory-plane` 只暴露 Rust trait |
| 跨 workspace 的「管理员视角」读 | 不支持 | 隔离按 workspace fail-closed；需要跨租户读时，正确做法是以目标 workspace 的身份进入，而不是给一个旁路 |
| 折叠账本的自动触发（按阈值在装配面自动折） | 未支持（暂缓） | 阈值必须先有真实长会话数据才能定；现在定就是拍脑袋。当前只能显式调用 `FoldLedger::compress` |
| 基于历史成功率的 online 学习排序 | 不支持（当前阶段） | `tool_execution` 的成功率数据在 Phase 4 恒空（`crates/context-broker/src/score.rs` 的 w5 注释），没有数据就没有策略；保留 w5 权重为 0 的通路 |
| 迁移的自动回滚 | 不支持 | `MIGRATION.md:63-64` 定义回滚 = 还原备份；执行器只前进 |
| 多 master 写入 / 集群模式 | 不支持 | 单一 SQLite 文件 + WAL；没有协调层 |
| 恢复期的在线写入 | 不支持 | 恢复契约为离线（替换主文件前不接管写入方）；在线恢复未设计，见 `docs/phase10/BACKUP-DRILL-EVIDENCE.md` §4 |

## 3. 版本与兼容（A3）

- **SemVer**：`crates/*` 均为 `0.2.0`（workspace 内版本统一由根 `Cargo.toml` 的
  `[workspace.package] version` 决定）。`0.y.z` 语义下，`y` 自增视为可能破坏兼容。
- **公共 API 基线**：`docs/api/public-api-baseline.txt` 由 `rp-api snapshot`（`crates/api-inventory`）
  维护，CI 里 `--check` 一旦红就说明**有破坏性变更**，必须显式更新基线并写进 CHANGELOG。
- **兼容承诺的范围**：只承诺 4 个对外 crate（`runner-contracts` / `tool-state-machine` /
  `retrieval-fusion` / `report-contract`），其余 `pub` 是内部实现而非承诺；版本语义、漂移
  处理三步、明确不承诺项见 `docs/api/API-COMPATIBILITY-POLICY.md`。
- **CHANGELOG**：`CHANGELOG.md`（Keep a Changelog 形态，`[Unreleased]` 段随提交累积）。
- **支持窗口**：没有 LTS。只保证「当前 HEAD 的 `cargo test --workspace` 全绿」与
  「公共 API 基线不漂移」两件事。
- **数据库 schema**：`migrations/` 只前进，链尾由 `crates/database/src/lib.rs` 的
  `LATEST_MIGRATION_VERSION` 单点定义（当前 40）。改链尾必须同步
  `crates/database/tests/migrations_*.rs` 里的显式清单——那几处是**有意**保留的
  人工 oracle，并在断言里绑定了 `LATEST_MIGRATION_VERSION`，所以只改常量不改清单会红。

## 4. 这份文档的维护规则

- 加新平台验证 → 在 §1 加一行，**必须带命令与输出**；没跑过的不许写进 §1。
- 新增「不支持」→ 在 §2 加一行，写清理由；理由必须是设计或环境事实，不能是「时间不够」。
- 与 `docs/phase10/PRODUCTION-READINESS-MATRIX.md` 的关系：矩阵回答「做了没有」，
  本文回答「在什么前提下算数」。
