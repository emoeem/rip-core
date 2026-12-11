# 指标与告警阈值（E10 D1 的一部分）

只写**本机量到过的数**，以及由这些数推出的阈值。没有量过的指标一律标「未测量」，
不写"经验值"假装有依据。

## 1. 已测量的延迟指标

| 指标 | 数值 | 口径 | 证据 |
|---|---|---|---|
| `assemble_ms`（Phase 4 上下文装配） | 中位 **2.399 ms**（runs 2.399 / 2.463 / 2.148） | `repeat=3` 取中位，`#[ignore] bench_assemble_latency` | `docs/phase10/perf-baseline/log.jsonl:2`、`docs/phase10/PERF-BASELINE.md` |
| `dispatch_ms`（Phase 2 工具派发） | 中位 **0.474 ms**（runs 0.474 / 0.454 / 0.475） | 同上，`bench_dispatch_latency` | 同上 |
| 折叠经济学（P11） | 无延迟指标；只有 token 账（saved / repay / breakeven） | `rp-context-econ` | `crates/context-broker/src/bin/rp-context-econ.rs` |

两个 bench 都是 `#[ignore]`，**不进 CI**——所以这两个数是"某个时点在某台机器上量到过"，
不是持续观测。

## 2. 由已有数据推出的阈值（可以立刻生效）

| 规则 | 阈值 | 依据 |
|---|---|---|
| 装配性能不回归门 | `assemble_ms` 中位劣化 > **20%**（即 > 2.879 ms）→ 触发排查 | `log.jsonl` 的 `next_action_hint` 原文；20% 是当时定的门，不是本文新编 |
| 派发性能不回归门 | `dispatch_ms` 中位劣化 > **20%**（即 > 0.569 ms）→ 触发排查 | 同上 |
| 折叠收益为负 | `saved_tokens ≤ 0` 或 `repay_tokens / saved_tokens ≥ 1`（回本 ≥ 1 轮）→ 该折叠应被拒 | `crates/context-broker/src/fold.rs` 的 `compress` 已经硬拒这两类；报表侧 `rp-context-econ` 的 `breakeven_turns` 用来发现"合起来仍然亏"的账本 |
| 折叠后仍在膨胀 | `net_saved < 0`（还原成本超过省下的）→ 说明还原过频，该会话不该折 | `EconReport::net_saved` |

## 3. 未测量的指标（不能设阈值）

以下都在矩阵里被点过，但本机**没有任何观测值**，所以这里只列名字，不编数字：

- 请求错误率 / 5xx 比例（无对外服务面实测）；
- 工具派发失败率（`tool_execution` 表在 Phase 4 恒空）；
- 队列积压深度、run 超时率（`wsw-runtime` 的 14 例需 Podman，本机不可跑）；
- 数据库连接池等待时长（单机 SQLite，无池化压力数据）；
- 检索 QPS 与 p99（`search-engine` 只有正确性用例，无压测）；
- 磁盘增长速率（`scripts/disk_gc.sh` 存在但未做长期采样）。

## 4. 怎么把这张表变实

1. 把 `bench_assemble_latency` / `bench_dispatch_latency` 从 `#[ignore]` 提升为
   **夜间任务**（不是每个 PR 都跑；`repeat=5` 取中位，落 `perf-baseline/log.jsonl`）。
2. `rp-context-econ --json` 的输出进同一份日志，让 `breakeven_turns` / `net_saved`
   有历史曲线——没有曲线的阈值等于没有阈值。
3. 错误率这类指标必须先有对外服务面；当前没有，就不要在文档里假装有 SLO。
