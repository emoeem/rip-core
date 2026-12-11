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

## 3. 服务侧指标：错误率 / QPS / 积压 / p95（有新来源）

2026-12-11 起这几项不再是"没有来源"。`rp-slo`（`crates/observability/src/bin/rp-slo.rs`）
从 `tool_run` 的 `status` / `created_at` / `duration_ms` 直接算出来：

| 指标 | 样本名 | 口径 |
| --- | --- | --- |
| 错误率 | `rip_slo_error_rate` | `(FAILED+TIMED_OUT) / 终态数`；`CANCELLED` 不算故障 |
| QPS | `rip_slo_qps` | 窗口内终态数 / 窗口秒数 |
| 在办量 | `rip_slo_backlog_running` | 非终态总行数（**不受窗口约束**） |
| 卡住量 | `rip_slo_backlog_stuck` | 非终态且 `created_at` 早于 `now - stuck_after_secs` |
| 尾延迟 | `rip_slo_p95_ms` | 终态行 `duration_ms` 的 nearest-rank p95 |
| 解析失败 | `rip_slo_unparsable` | `created_at` 解析不了而被跳过的行数（说出来，不静默丢） |

两条写死的纪律（`slo.rs` 头注释同样写着）：

1. **没有终态样本时不发 `rip_slo_error_rate`**——0% 与"一条都没跑过"是两件事，后者
   应该由 `absent()` 报警，编出来的 0 会让"一切正常"的假象进监控。
2. **积压不受窗口约束**——一个在 1 小时窗口里已经卡了 2 小时的任务必须报出来；
   这是"当前状态"而不是"窗口内统计"，两者混用会把长尾卡死藏进窗口外。

实测（夹具 21 行：18 成功 / 1 失败 / 1 取消 / 1 在跑 / 1 两小时前入队未走）：
`error_rate 0.05`、`total 20`、`backlog_running 2`、`backlog_stuck 1`、`p95_ms 117`。
负控：库路径不存在 → exit 1 且 stderr 说明原因（**不返回一份"全 0 的报告"**）。

仍然没有来源的（不编阈值）：数据库连接池等待（单机 SQLite 无池压力数据）、
检索 QPS/p99（`search-engine` 只有正确性用例）、`wsw-runtime` 的 Podman 14 例。

## 4. 怎么把这张表变实

1. `bench_assemble_latency` / `bench_dispatch_latency` 仍是 `#[ignore]`——不是每 PR 跑，
   夜间 `scripts/perf_percentiles.sh` 出曲线，落 `docs/phase10/perf-baseline/log.jsonl`。
2. `rp-slo` 定时跑（`containerfiles/systemd/rp-slo.timer`，每 5 分钟）把
   `rip_slo_*` 写进同一 textfile 目录；**没装 timer 就等于没这条曲线**，文档不能替它
   作证（与备份那条同理）。
3. 目标值（SLO）写在 `docs/operations/SLO.md`，且明确标 **PROVISIONAL**：本机没有
   足够长的历史来证明这些目标合理，签字前它们只是意图，不是承诺。

## 5. 导出：这些数字怎么进监控栈（E10 R6）

阈值只有在「能被抓到」之后才算阈值。本仓库没有长驻的对外服务面，所以**不造
`/metrics` 端点**——那是给一个不存在的服务编一条没人抓的链路。走 textfile：

```bash
# 一次性导出到 node_exporter 的 textfile 目录（原子 rename，见下）
cargo run --offline -q -p observability --bin rp-metrics -- \
  --out /var/lib/node_exporter/textfile/rip.prom

# 有回归就非零退出（3），给 cron / CI 当红线
cargo run --offline -q -p observability --bin rp-metrics -- --check
```

`rp-metrics`（`crates/observability`，bin `rp-metrics`）读三处**已存在的证据**：

| 来源 | 缺省路径 | 产出样本 |
| --- | --- | --- |
| 计量账本 | `docs/phase10/perf-baseline/log.jsonl` | `rip_perf_runs`、`rip_perf_assemble_ms_median`、`rip_perf_dispatch_ms_median` |
| 尾部延迟 | `docs/phase10/PERF-PERCENTILES.md` | `rip_perf_assemble_ms_p50/p95/p99`、`rip_perf_dispatch_ms_p50/p95/p99` |
| soak | `docs/phase10/SOAK-EVIDENCE.md` | `rip_soak_mean_ms`、`rip_soak_iterations`、`rip_soak_window_last_p95_ms`、`rip_soak_rss_delta_mib` |

外加一条判据样本：`rip_perf_regression`（1 = 有指标越过 §2 的不回归门）。
门值可覆盖：`--assemble-limit 2.879 --dispatch-limit 0.569`（就是 §2 的两个数）。

写文件时先落 `.tmp` 再 `rename`：textfile collector 可能随时读，读到半截文件
会判格式错误并丢掉**整份**样本（这是 textfile 方案的经典坑，已实现并写在这里）。

挂到 cron（每 5 分钟）：

```cron
*/5 * * * * cd /srv/rip-core && /usr/bin/cargo run --offline -q -p observability --bin rp-metrics -- --out /var/lib/node_exporter/textfile/rip.prom
```

告警规则（Prometheus rule 文件，直接可用）：

```yaml
groups:
  - name: rip-perf
    rules:
      - alert: RipAssembleRegression
        expr: rip_perf_assemble_ms_median > 2.879
        for: 30m
        labels: { severity: warning }
        annotations: { summary: "assemble_ms 越过 20% 不回归门（基线 2.399）" }
      - alert: RipDispatchRegression
        expr: rip_perf_dispatch_ms_median > 0.569
        for: 30m
        labels: { severity: warning }
        annotations: { summary: "dispatch_ms 越过 20% 不回归门（基线 0.474）" }
      - alert: RipPerfRegressionFlag
        expr: rip_perf_regression == 1
        for: 10m
        labels: { severity: critical }
        annotations: { summary: "rp-metrics --check 判定有指标越门，去看同目录导出日志" }
      - alert: RipSloErrorRateHigh
        # 目标 0.5%（见 docs/operations/SLO.md，PROVISIONAL）——这里只把阈值抄过去，
        # 判据本体在 rp-slo；改目标时两处一起改。
        expr: rip_slo_error_rate > 0.005
        for: 15m
        labels: { severity: warning }
        annotations: { summary: "tool_run 失败率超 0.5%（窗口内终态为分母，不含取消）" }
      - alert: RipSloBacklogStuck
        # 卡住的积压不看窗口，所以这条不需要 for 太长——它本身就是"已经卡很久"。
        expr: rip_slo_backlog_stuck > 0
        for: 10m
        labels: { severity: warning }
        annotations: { summary: "有非终态 run 超过 stuck_after_secs 未进终态" }
      - alert: RipSloLatencyP95High
        expr: rip_slo_p95_ms > 2400
        for: 15m
        labels: { severity: warning }
        annotations: { summary: "终态 run 的 p95 耗时超 2.4s（与 assemble 门同一量级）" }
      - alert: RipSloStale
        # 与 rip_perf 同理：样本消失比数值不对更常见。
        expr: absent(rip_slo_qps)
        for: 30m
        labels: { severity: warning }
        annotations: { summary: "rp-slo 没在跑（timer 没装或导出失败）" }
      - alert: RipMetricsStale
        # 样本消失 = 导出没跑（比「值不对」更常见），absent 必须单独告警
        expr: absent(rip_perf_regression)
        for: 30m
        labels: { severity: warning }
        annotations: { summary: "rip.prom 没更新或导出失败" }
```

**这张表仍然不能说的事**：`rip_perf_*` 是「最近一次本地计量的结果」，不是持续观测
（两个基准仍是 `#[ignore]`）。`rip_slo_*` 是**真的窗口统计**，但窗口只在 timer 装好
之后才有连续性。磁盘增长仍靠 node_exporter 的 `node_filesystem_avail_bytes`，本仓库
不做长期采样。
