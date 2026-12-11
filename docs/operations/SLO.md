# SLO（服务级目标）——口径、测法与"哪些还不能承诺"

> 状态：**PROVISIONAL（待运营签字）**。本机没有足够长的历史证明这些目标合理，
> 所以下面的数字是"意图"，不是"承诺"。签字前谁都不该拿它当 SLA 讲。
> 测量本体在 `crates/observability/src/slo.rs`（含单测），导出在 `rp-slo`。

## 1. 为什么先写"不能承诺"的部分

这个仓库的老毛病是**把没量过的东西写成结论**（矩阵里有好几行是这么来的，后来
返工）。所以这份文档的顺序是：先列现在**真能测**的，再列**测不了**的，最后才是
目标值。反过来写，目标值会变成自证。

## 2. 现在真能测的（来源 `tool_run`）

| SLI | 计算 | 命令 |
| --- | --- | --- |
| 可用性（成功占比） | `1 - error_rate`，分母是窗口内终态数 | `rp-slo --db … --window-secs 3600` |
| 错误率 | `(FAILED+TIMED_OUT)/终态`，`CANCELLED` 不算故障 | 同上 |
| 吞吐 QPS | 窗口内终态数 / 窗口秒数 | 同上 |
| 积压（在办） | 非终态总数，**不受窗口约束** | 同上 |
| 积压（卡住） | 非终态且 `created_at < now - stuck_after_secs` | `--stuck-after-secs 600` |
| 尾延迟 | 终态行 `duration_ms` 的 nearest-rank p95 | 同上 |

关键口径（写死在代码里、单测守着）：

- **没终态样本就不发 `rip_slo_error_rate`**：0% 与"一条没跑过"必须可区分，否则
  监控上会出现"一切正常"的假象。
- **积压不受窗口过滤**：卡了 2 小时的任务在 1 小时窗口里也必须报出来。
- **`CANCELLED` 不进错误率**：人主动取消不是故障；但它仍进终态分母的计数，
  所以在报告里单列，避免"取消多→错误率看起来低"的自欺。

## 3. 现在测不了的（不设阈值）

| 想要 | 缺什么 | 现在能做的 |
| --- | --- | --- |
| 请求 5xx 比例 | 没有对外 HTTP 服务面（`rp-server` 是本地 REST，没接进来） | 接进反向代理后取代理侧指标 |
| 连接池等待 | 单机 SQLite，无池化压力数据 | 换 PG 后再测（矩阵 B4 同源） |
| 检索 QPS / p99 | `search-engine` 只有正确性用例 | 先补压测载具 |
| 磁盘增长速率 | `scripts/disk_gc.sh` 存在但无长期采样 | node_exporter `node_filesystem_avail_bytes` |

## 4. 目标值（PROVISIONAL）

| SLO | 目标 | 依据 | 谁签 |
| --- | --- | --- | --- |
| 可用性（终态成功占比） | ≥ 99.5% / 30 天 | 内部工具，允许每 200 次失败 1 次 | 运营 |
| p95 单次 run 耗时 | ≤ 2.4 s | 与 `assemble_ms` 回归门（2.399ms×1000 量级）同阶；先用宽松值 | 运营 |
| 卡住积压 | 0（超过 10 min 即告警） | 卡住本身就是异常，不需要比例阈值 | 运营 |
| 备份 RPO | 15 min | 见 `RPO-RTO.md`（timer 已备制品） | 运营 |

签字前这些值只用于**告警初值**，改阈值请同时改
`docs/phase10/METRICS-AND-ALERTS.md` 里的 `RipSloErrorRateHigh` 等规则——一处改、
两处生效，别让文档与规则各说一套。

## 5. 怎么跑

```bash
# 一次性看（JSON）
./target/debug/rp-slo --db migrations/dev-p4.db --window-secs 3600

# 进监控栈（Prometheus textfile，供 node_exporter textfile collector）
./target/debug/rp-slo --db /var/lib/rip/platform.db --format prometheus \
  --out /var/lib/rip/metrics/slo.prom

# 定时（制品，装上才算数）
sudo install -m 0644 containerfiles/systemd/rp-slo.{service,timer} /etc/systemd/system/
sudo systemctl daemon-reload && sudo systemctl enable --now rp-slo.timer
systemctl list-timers rp-slo.timer
```

**制品 ≠ 事实**：没装 timer 之前，`rip_slo_*` 的曲线不存在，文档里也就不该写
"我们有错误率曲线"。

## 6. 验收（可复核）

```bash
cargo test --offline -p observability           # 24 passed（含 slo 的 9 条口径用例）
./target/debug/rp-slo --db /nonexistent.db; echo $?   # 1：缺库不返回全 0 报告
bash scripts/check_systemd_unit.sh               # 含 rp-slo 单元的静态校验
```
