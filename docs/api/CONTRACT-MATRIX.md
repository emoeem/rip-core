# CONTRACT-MATRIX — 契约维度矩阵（E10 A3）

A3 要求「公开 contract 有版本、错误语义、MSRV、feature 矩阵、平台矩阵与兼容策略」。
这一页是**索引**：每个维度指向唯一权威来源，避免同一件事写两遍然后互相漂移。

| 维度 | 现状 | 权威来源（机器可读 / 可执行） |
|---|---|---|
| 版本 | 全仓 `0.2.0`（workspace 继承） | [`docs/api/api-inventory.json`](api-inventory.json)（`rp-api inventory --json` 生成）；根 `Cargo.toml` `[workspace.package]` |
| MSRV | `1.99`（全仓一致） | 同上；CI `rust` job 用 1.99.1 实跑（`SUPPORT-AND-UNSUPPORTED.md` §1） |
| 许可证 | `UNLICENSED`（内部专有，未授予任何许可） | 根 `Cargo.toml` `license` + `LICENSE` 正文；门禁 `rp-api inventory --require-license`（缺一个就红） |
| 稳定性等级 | 全仓 `experimental`；对外承诺只覆盖 4 个契约 crate | [`API-COMPATIBILITY-POLICY.md`](API-COMPATIBILITY-POLICY.md) §1 承诺范围表 |
| 公共面签名 | 4 个冻结包有基线，漂移即红 | [`public-api-baseline.txt`](public-api-baseline.txt) + `rp-api snapshot --check`（CI 步骤「公共 API 基线检查」） |
| 逐 crate 清单 | 41 个 crate：版本/MSRV/许可/publish/stability/依赖数/pub 条目数/features | [`API-INVENTORY.md`](API-INVENTORY.md)（人读）与 `api-inventory.json`（机读） |
| feature 矩阵 | 每个 crate 的 `features` / `default features` 逐条列在清单里（当前全仓无 feature 门） | 同上；CI 生成到 `/tmp` 只验非空，仓库内版本随清单更新 |
| 平台矩阵 | Linux x86_64 是唯一支持面；CI `platform-guard` job 断言 runner OS/架构 | [`SUPPORT-AND-UNSUPPORTED.md`](../phase10/SUPPORT-AND-UNSUPPORTED.md) §1 / §1.1 |
| 错误语义 | 各 crate 自己的 `XxxError`（`thiserror` 风格）+ **跨 crate 统一码空间** `rip.<域>.<枚举>.<变体>`，8 类处理语义映射到 HTTP 状态与可重试性；248 条覆盖 21 个域 | [`ERROR-CODES.md`](ERROR-CODES.md)；机读 `crates/error-codes/catalog/error-codes.json`；`rp-error-codes {list,show,stats,markdown}`；门禁⑥ `scripts/generate_error_catalog.py --check` |
| 兼容策略 | `0.y.z` 语义 + 进入 1.0 的三条门槛 + 漂移三步 | [`API-COMPATIBILITY-POLICY.md`](API-COMPATIBILITY-POLICY.md) |

## 怎么复现这一页的数字

```bash
cargo run --offline -q -p api-inventory --bin rp-api -- inventory            # 人读表
cargo run --offline -q -p api-inventory --bin rp-api -- inventory \
  --json docs/api/api-inventory.json --markdown docs/api/API-INVENTORY.md    # 更新仓库内副本
cargo run --offline -q -p api-inventory --bin rp-api -- inventory --require-license  # 许可证门禁
cargo run --offline -q -p api-inventory --bin rp-api -- snapshot --check docs/api/public-api-baseline.txt
```

## 本页**没有**解决的

1. **跨 crate 统一错误码**（已收口，见 [`ERROR-CODES.md`](ERROR-CODES.md)）：码空间与
   8 类语义已落地并进门禁⑥；**没做的是**把各 crate 的 `thiserror` 枚举改成走统一类型
   ——`impl From<XxxError> for rip::Error` 需要逐 crate 接，改动面 30+ crate，
   按需推进而不是一次性重写。
2. **`stability = experimental` 覆盖全仓**：4 个承诺包也是 `experimental`。真正进入
   `stable` 需要先有"破坏性变更会被消费者发现"的机制——baseline 只盯签名，盯不住
   语义变化。这条门槛写在 `API-COMPATIBILITY-POLICY.md` §2 第 2 条。
3. **平台矩阵只有 Linux x86_64**：macOS/Windows/aarch64 没有实跑记录，也没有 CI。
   不写进支持面是有意的（`SUPPORT-AND-UNSUPPORTED.md` §1.1 结尾）。
