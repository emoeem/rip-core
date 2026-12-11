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
| 检索 QPS / p99 | 载具已有：`scripts/search-load.sh`（2000 文档 × 2000 查询，release）；本机实测 **110–130 QPS / p99 15.8–27.7ms**（详见 §4 说明段） | 阈值待运营签；进 CI 前需单独 release job |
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

**检索 QPS / p99 的实测值与测量条件（2026-12-11，D2 补载具）**

| 项 | 值 |
| --- | --- |
| 载具 | `crates/search-engine/tests/load_latency.rs` + `scripts/search-load.sh`（`#[ignore]`，release-only，不进默认 CI） |
| 规模 | 2000 条合成 `IndexDoc`（Han 2-gram 中文词 + ASCII 英文词都能真命中）× 2000 次混合查询（中文词 / 英文词 / 带 `SearchFilters` 的过滤查询，各 1/3；预热 100 次丢弃） |
| 本机实测 | **QPS 110–130**，p50 8.5–16.0 ms，p95 13.9–30.7 ms，p99 **15.8–27.7 ms**，max 20–56 ms，索引构建 51–146 ms |
| 机器 | Linux x86_64，16 核，load average 7–8（**并非空载**，同一 release 二进制连跑三次曾出现 66 / 127 / 128 QPS 的 2 倍漂移） |
| 形态 | 单进程、无网络、SQLite 文件库（`max_connections=1`），索引库在 `std::env::temp_dir()` 下临时建、跑完删 |
| 写出的机器可读结果 | `target/load-latency.json`，形如 `{"docs":2000,"queries":2000,"qps":130.17,"p50_us":8571,"p95_us":13893,"p99_us":15805,"max_us":20108,"build_ms":51.19}` |

**这是下限，不是生产值。** 理由三条：

1. **它是本机单进程数字**，没有真实并发、没有页面缓存竞争、没有生产数据分布
   （合成文档等长、词表只有 22 个词，热缓存比真实语料友好）。
2. **机器不空载**：同一二进制重复跑，QPS 在 66–130 之间浮动，p99 在 15.8–39.0
   ms 之间浮动。任何"我们 p99 = 16ms"的说法都必须带测量条件。
3. **它已经暴露了一个真实瓶颈，而不是在测一个健康路径**：`SearchEngine::search`
   每次调用都走 `query.rs::load_docs_filtered`——对 `search_index_doc` 全表扫，
   并对返回的每一行的 20 个 JSON 列做 `serde_json` 反序列化，**之后**才与 FTS
   命中集求交。固定成本与命中条数无关，实测佐证：
   - 2000 文档时「无关键词的纯浏览查询」（只过滤 + load_docs，不做 FTS）p50 就有
     **17.5–22.8 ms**，即任何查询在命中之前已付掉这份成本，对应的天花板约 45–60 QPS；
   - 规模扫描随文档数近似线性：500 文档 → 536 QPS / p99 3.75 ms；2000 → 110–130
     QPS；4000 → 56 QPS / p99 42.8 ms。

   **量测与门禁分离**：载具默认「只量不判」QPS——写 `target/load-latency.json`、
   打日志、断言 p99 与「三类查询都真命中」，但**不对 QPS 设门禁**。理由：把一个
   已知红的阈值钉在默认路径上，只会练出「看见这条红就跳过」的习惯。要当门禁时
   显式开 `SEARCH_LOAD_GATE=1`：

   ```
   SEARCH_LOAD_GATE=1 cargo test --release --offline -p search-engine \
     --test load_latency -- --ignored --nocapture    # 本机当前会红：QPS 136 <= floor 200
   ```

   阈值仍是 **200，未按实测下调**（`QPS_FLOOR` 保留原值）。真要让门禁稳定转绿，
   改的是查询路径（把过滤条件下推到 SQL、或对 `IndexDoc` 做列式存储避免逐行
   JSON 反序列化），不是阈值。阈值等运营看完瓶颈结论后再签；启用门禁前必须
   单独起一个 release job（默认 `cargo test` 以 `#[ignore]` 跳过，不拖慢现有流水线）。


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
