# 公共 API 兼容承诺（C3 的「对外」那一半）

> 状态：生效中；日期：2026-12-11。
> 工具：`crates/api-inventory`（bin `rp-api`），基线 `docs/api/public-api-baseline.txt`，
> CI 步骤「公共 API 基线检查」每次 PR 都跑 `rp-api snapshot --check`。
> 相关：`docs/api/API-INVENTORY.md`（面清单）、`docs/phase10/SUPPORT-AND-UNSUPPORTED.md`
> §2（不支持声明）、`CHANGELOG.md`。

## 1. 先说清楚「对谁承诺」

仓库里 40+ 个 crate，**只有 4 个对外**——它们能被仓库外的消费者用 `git + rev` 钉定
（`scripts/core_remote_git_consumer_smoke.sh` 就是这个消费者形态的冒烟）：

| crate | 当前版本 | 消费者形态 | 承诺强度 |
| --- | --- | --- | --- |
| `runner-contracts` | 0.1.0 | 外部 Runner 实现方按本 crate 实现 trait | **契约级**：trait 方法签名与错误枚举视为协议 |
| `tool-state-machine` | 0.2.0 | 外部工具执行器复用状态机 | 契约级 |
| `retrieval-fusion` | 0.2.0 | 外部检索实现方实现 `FusionHit` | 契约级 |
| `report-contract` | 0.2.0 | 外部报告生成方消费 IR schema | 契约级（含内嵌 schema 文件） |

其余 crate 是**内部实现**：它们的 `pub` 只是 crate 边界的可见性，不是承诺。
消费者把它们当 API 用会随重构被打破——这不是「不稳定」，是「没承诺」。

## 2. 版本语义

`0.y.z` 阶段（当前全部为 0.x）：

- **`y` 自增 = 允许破坏**。破坏时必须在同一 PR 里：更新基线、在 `CHANGELOG.md`
  写清「什么坏了、怎么迁移」。
- **`z` 自增 = 只加不破**。新增 `pub` 项、放宽约束、加默认实现算兼容。
- 版本号本身不构成承诺（矩阵 A3 已写）：`0.y` 自增不等于「一定破坏」，
  只是「被允许破坏」。

进入 `1.0` 的门槛（三条都满足才升）：契约级 crate 的 trait 在至少两个独立实现上
跑通过 conformance；错误枚举不再需要为兼容而保留 `#[non_exhaustive]` 之外的分支；
`CHANGELOG` 有连续两个 `0.y` 无非破坏性撤回。

## 3. 门禁怎么判

`rp-api snapshot --check docs/api/public-api-baseline.txt` 把每个 `pub` 声明折成一行
比对，退出码：

| 码 | 含义 | 处理 |
| --- | --- | --- |
| 0 | 与基线一致 | 放行 |
| 1 | 漂移（删除/改签名 = BREAKING；新增 = 需补基线） | PR 红，按下面 §3.1 走 |
| 2 | 基线缺失或参数错 | 修工具调用，不要绕过 |

### 3.1 漂移了怎么办

不是「跑 `--write` 盖掉」了事。同一个 PR 里必须有三样：

1. `rp-api snapshot --write docs/api/public-api-baseline.txt` 更新基线；
2. `CHANGELOG.md` 的 `### Changed` / `### Removed` 写清破坏点与迁移路径；
3. 若是契约级 crate 的 BREAKING：`y` 自增，并检查 `docs/phase10/PERF-BASELINE.md`
   与消费者冒烟脚本仍能跑（`scripts/core_remote_git_consumer_smoke.sh`）。

只做第 1 步而不做 2、3 的 PR，评审按「隐式破坏」退回。

## 4. 不承诺什么

- **不承诺** `pub` 项的语义细节：签名一致但行为改了（例如某个 `Err` 的条件变严），
  `--check` 看不出来。行为契约要靠各 crate 的集成测试，不能靠签名基线。
- **不承诺** 内部 crate、`docs/`、脚本、CI 的稳定性。
- **不承诺** 预发布标签（`-rc`）之间的兼容。
- **不承诺** MSRV 之外的编译器行为；MSRV 见各 crate `rust-version`（当前 1.99）。

## 5. 谁在维护这份承诺

- 基线文件的唯一写入者是 `rp-api snapshot --write`（手改会被下一次 CI 覆盖）；
- CI 步骤「公共 API 基线检查」是唯一裁判，本地 `--check` 与它同码同路径；
- 本文件的改动等同改契约，走架构评审（与 `docs/architecture-3.0/audit-f4/layers.json`
  同一档）。
