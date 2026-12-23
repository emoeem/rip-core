# CONTRACT-MATRIX — 契约维度矩阵（E10 A3）

A3 要求「公开 contract 有版本、错误语义、MSRV、feature 矩阵、平台矩阵与兼容策略」。
这一页是**索引**：每个维度指向唯一权威来源，避免同一件事写两遍然后互相漂移。

| 维度 | 现状 | 权威来源（机器可读 / 可执行） |
|---|---|---|
| 版本 | 全仓 `0.2.0`（workspace 继承） | [`docs/api/api-inventory.json`](api-inventory.json)（`rp-api inventory --json` 生成）；根 `Cargo.toml` `[workspace.package]` |
| MSRV | `1.99`（全仓一致） | 同上；CI `rust` job 用 1.99.1 实跑（`SUPPORT-AND-UNSUPPORTED.md` §1） |
| 许可证 | RIP 自有代码 `Apache-2.0`；第三方材料保留原条款 | [根 Cargo.toml](../../Cargo.toml) 的 SPDX 声明、[LICENSE](../../LICENSE) 与 [NOTICE](../../NOTICE)；`rp-api inventory --require-license` 检查各包许可字段非空 |
| 稳定性等级 | 声明在 `[package.metadata.rip] stability`；4 个契约 crate = `beta`，其余 38 个 = `experimental`；`rp-api stability --check` 判红 | [`STABILITY.md`](STABILITY.md)（生成物）与 [`API-COMPATIBILITY-POLICY.md`](API-COMPATIBILITY-POLICY.md) §1 承诺范围表 |
| 公共面签名 | 4 个冻结包有基线，漂移即红 | [`public-api-baseline.txt`](public-api-baseline.txt) + `rp-api snapshot --check`（CI 步骤「公共 API 基线检查」） |
| 逐 crate 清单 | 42 个 crate：版本/MSRV/许可/publish/stability/依赖数/pub 条目数/features | [`API-INVENTORY.md`](API-INVENTORY.md)（人读）与 `api-inventory.json`（机读） |
| feature 矩阵 | 每个 crate 的 `features` / `default features` 逐条列在清单里（当前全仓无 feature 门） | 同上；CI 生成到 `/tmp` 只验非空，仓库内版本随清单更新 |
| 平台矩阵 | **两个面分开记**：①*支持面* = Linux x86_64（CI `platform-guard` job 断言 runner OS/架构，漂移即红）；②*代码里声明的平台分支* = 8 个 crate / 21 处 `cfg` 平台谓词（`unix` 16、`target_os=linux` 2 及其负向 2、`windows` 1），机器扫出来并与基线比对，**新增一个分支即红** | 支持面：[`SUPPORT-AND-UNSUPPORTED.md`](../phase10/SUPPORT-AND-UNSUPPORTED.md) §1 / §1.1；平台分支：[`PLATFORM-MATRIX.md`](PLATFORM-MATRIX.md)（人读）+ [`platform-matrix.json`](platform-matrix.json)（基线）+ `rp-api platform --check`（CI 步骤「平台矩阵基线检查」） |
| 错误语义 | 各 crate 自己的 `XxxError`（`thiserror` 风格）+ **跨 crate 统一码空间** `rip.<域>.<枚举>.<变体>`，8 类处理语义映射到 HTTP 状态与可重试性；248 条覆盖 21 个域 | [`ERROR-CODES.md`](ERROR-CODES.md)；机读 `crates/error-codes/catalog/error-codes.json`；`rp-error-codes {list,show,stats,markdown}`；门禁⑥ `scripts/generate_error_catalog.py --check` |
| 兼容策略 | `0.y.z` 语义 + 进入 1.0 的三条门槛 + 漂移三步 | [`API-COMPATIBILITY-POLICY.md`](API-COMPATIBILITY-POLICY.md) |

## 怎么复现这一页的数字

```bash
cargo run --offline -q -p api-inventory --bin rp-api -- inventory            # 人读表
cargo run --offline -q -p api-inventory --bin rp-api -- inventory \
  --json docs/api/api-inventory.json --markdown docs/api/API-INVENTORY.md    # 更新仓库内副本
cargo run --offline -q -p api-inventory --bin rp-api -- inventory --require-license  # 许可证门禁
cargo run --offline -q -p api-inventory --bin rp-api -- snapshot --check docs/api/public-api-baseline.txt
cargo run --offline -q -p api-inventory --bin rp-api -- platform          # 平台矩阵人读表
cargo run --offline -q -p api-inventory --bin rp-api -- platform --check docs/api/platform-matrix.json
cargo run --offline -q -p api-inventory --bin rp-api -- platform --markdown docs/api/PLATFORM-MATRIX.md
```

## 本页**没有**解决的

1. **跨 crate 统一错误码**（已收口，见 [`ERROR-CODES.md`](ERROR-CODES.md)）：码空间与
   8 类语义已落地并进门禁⑥；**没做的是**把各 crate 的 `thiserror` 枚举改成走统一类型
   ——`impl From<XxxError> for rip::Error` 需要逐 crate 接，改动面 30+ crate，
   按需推进而不是一次性重写。
2. **`stability` 已分级，但只有 4 个包到了 `beta`**：分级声明在
   `[package.metadata.rip] stability`，由 `rp-api stability --check` 门禁
   （`STABILITY_UNKNOWN` / `STABILITY_UNGUARDED` / `STABILITY_SEMVER_CONFLICT`），
   现状与语义见 [`STABILITY.md`](STABILITY.md)。4 个承诺包（`report-contract`、
   `retrieval-fusion`、`runner-contracts`、`tool-state-machine`）标的是 `beta`：
   它们的公共面在签名基线覆盖集里，破坏会被 `snapshot --check` 抓红。
   **仍然缺的不是声明，是语义级检测**——baseline 只盯签名行，盯不住"同样的签名、
   不同的行为"。所以这 4 个包不能升 `stable`（那要在 SemVer 上做出行为承诺），
   门禁也直接拒绝 0.x 声明 `stable`。这条门槛写在 `API-COMPATIBILITY-POLICY.md` §2 第 2 条。
3. **平台矩阵：声明面已机器化，运行面还没有。** `rp-api platform` 现在把「代码里有哪些
   平台条件分支」变成一个可 diff 的基线（新增分支 = PLATFORM-NEW 红，退役 = PLATFORM-STALE 红），
   所以「悄悄多一个没人测过的 `#[cfg(windows)]`」已经能被拦住。
   **仍然缺的是运行面**：CI 10 个 job 全在 `ubuntu-latest`，macOS/Windows/aarch64 没有
   实跑记录——矩阵能告诉你「哪些分支存在」，不能告诉你「它们跑过」。
   不把 macOS/Windows 写进支持面是有意的（`SUPPORT-AND-UNSUPPORTED.md` §1.1 结尾）；
   加 self-hosted runner 是下一步，不是本轮的谎。
