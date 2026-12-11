# 性能基线：Phase 10 首版（P10-3/P10-4，autoresearch 计量闭环）

> 状态：生效中；日期：2026-11-14；适用版本：Phase 10 批次工作树（P10-3，未 commit，由协调方收口）。
> 相关：docs/phase0/PHASE-ROADMAP.md（§11.3 P10-4 判据、§11.5 风险 4）、docs/phase10/P10-3-TASK.md、docs/phase10/P10-3-BATCH-REPORT.md、docs/phase10/perf-baseline/log.jsonl（ledger 副本）。

## 一、为什么落这个文档

ROADMAP §11.5 风险 4 原文：性能测试的基线缺失，当前无性能数据积累，P10-4 以「不回归」为门（对照 Phase 4 装配耗时、Phase 2 派发延迟的既有记录），不设绝对指标。本批实测核对：docs/phase4 与 docs/phase2 全部验收文档中均无耗时/延迟的绝对数字记录（grep「耗时|elapsed|latency|延迟」零命中既有数值），所谓「既有记录」只有口径没有数字。因此本批以 autoresearch 计量闭环落首版基线：本文档的数值即后续批次的不回归对照基准。

## 一点五、尾部延迟（p95/p99）在哪

中位数只说明常态，说明不了「超时预算该给多少」。两个基准现在都支持 `BENCH_ITERS`
与 `PERCENTILE` 行，`scripts/perf_percentiles.sh [ITERS]` 会把 p50/p95/p99 采下来
写进 `docs/phase10/PERF-PERCENTILES.md`（含机器上下文与读法说明）。

2026-12-11 实测（n=200，debug profile）：

```text
PERCENTILE assemble_ms n=200 p50=1.059 p95=1.826 p99=2.044
PERCENTILE dispatch_ms n=200 p50=0.123 p95=0.254 p99=0.406
```

注意这三条边界：debug profile 下的尾部**不能**直接当 SLA；n=200 时 p99 只有约
1/200 的分辨率；告警阈值必须用 release profile 重跑后再定，本文档不给推测阈值。

## 二、计量口径（数字必须可复现）

| 项 | 值 |
| --- | --- |
| 指标 1（primary） | `assemble_ms`：Phase 4 上下文装配耗时，context-broker L0 到 L3 冷装配全路径（Mock 源 8 条知识项 + rip-rules rulepack，内存库全链迁移，每次迭代独立任务文本不命中同 content_hash 缓存） |
| 指标 2（secondary） | `dispatch_ms`：Phase 2 工具派发延迟，`Gateway::dispatch` 全链（engine.submit 落行 + 心跳探测 + QUEUED 判定，双 Runner 在位健康态） |
| 载具 | `crates/context-broker/tests/assemble_bench.rs`（`#[ignore]` bench_assemble_latency，n=20 取中位数）；`crates/runtime-gateway/tests/multi_runner_failover.rs`（`#[ignore]` bench_dispatch_latency，n=30 取中位数） |
| 冻结基准 | `.auto/measure.sh`（autoresearch 载具，2 条 cargo test --offline 命令原文，METRIC 行解析）；会话工作目录 `.auto/`（/home/emo/code/pensting） |
| 计量方式 | autoresearch `run_experiment(repeat=3)` 取中位数（median_metric）；ledger 落 `.auto/log.jsonl` |
| 执行面 | 本地执行不进 CI（P10-4 口径：模型在环与 VM 长演练除外；性能基准同为本地，`#[ignore]` 不入常规测试流，ci.yml 注释已写明） |
| 机器上下文 | AMD Ryzen 7 7735H（16 线程），Linux 7.3.4-1-cachyos-bore-lto，cargo 离线 vendored 构建，debug profile |

复跑命令（与 measure.sh 同口径，任一终端可执行）：

~~~bash
cd /home/emo/code/pensting/research-platform
cargo test --offline -q -p context-broker --test assemble_bench -- --ignored --nocapture bench_assemble_latency
cargo test --offline -q -p runtime-gateway --test multi_runner_failover -- --ignored --nocapture bench_dispatch_latency
~~~

## 三、首版基线数值（2026-11-14 实测）

| 指标 | run 1 | run 2 | run 3 | 中位数（基线值） | 口径 |
| --- | --- | --- | --- | --- | --- |
| assemble_ms | 2.399 | 2.463 | 2.148 | **2.399** | n=20 冷装配中位数，单次调用 |
| dispatch_ms | 0.474 | 0.454 | 0.475 | **0.474** | n=30 派发中位数，单次调用 |

ledger 原文（run 行全文，`.auto/log.jsonl`，副本 docs/phase10/perf-baseline/log.jsonl）：

~~~json
{"type":"run","run":1,"segment":1,"status":"noop","metric":2.399,"metrics":{"dispatch_ms":0.474},"asi":{"hypothesis":"基线记录而非优化：autoresearch 计量闭环（init/run×3/log noop）落 .auto/log.jsonl，被测面为 P10-3 批次工作树（#[ignore] bench_assemble_latency 与 bench_dispatch_latency）","next_action_hint":"后续批次跑同一 measure.sh 对照本基线，任一指标中位数劣化超 20% 即触发排查（不回归门）","rollback":"无代码改动，noop 不 commit 不 revert"},"description":"P10-3/P10-4 首版性能基线（repeat=3 中位数）：Phase 4 装配 assemble_ms=2.399（runs 2.399/2.463/2.148），Phase 2 派发 dispatch_ms=0.474（runs 0.474/0.454/0.475）；基线口径与不回归门见 docs/phase10/PERF-BASELINE.md","commit":null,"timestamp":"2026-11-14T09:10:11.347Z"}
~~~

dashboard 静态副本：docs/phase10/perf-baseline/autoresearch-dashboard.html，live 面由 `export_dashboard` 随时重建。

## 四、不回归门（后续批次执行）

1. 同口径复跑：跑本文档第二节两条命令（或 autoresearch measure.sh，repeat=3 取中位数）。
2. 判定：任一指标中位数劣化超过基线 20%（assemble_ms > 2.879 或 dispatch_ms > 0.569）即视为回归，触发排查（先核对机器负载与噪声，repeat=5 复测确认后查改动面）；20% 以内视为进程内测量噪声放行。
3. 可比性边界：基线数值只在同机器（Ryzen 7 7735H）、同 profile（debug）、同载具口径下可比；跨机器或载具变更（`benchmark_drift`）时必须先重落基线（init_experiment 新 segment + 更新本文档第三节），不做跨口径对比。
4. 门只对照「不回归」，不设绝对指标（ROADMAP §11.5 风险 4 原文口径）。

## 五、闭环产物清单

| 产物 | 路径 | 说明 |
| --- | --- | --- |
| ledger | `.auto/log.jsonl`（会话工作目录） | config 行 + run 行，autoresearch 单一事实源 |
| ledger 副本 | docs/phase10/perf-baseline/log.jsonl | 入库证据（本批复制） |
| dashboard | `autoresearch-dashboard.html`（会话工作目录） | export_dashboard 静态副本 |
| dashboard 副本 | docs/phase10/perf-baseline/autoresearch-dashboard.html | 入库证据（本批复制） |
| 基准载具 | crates/context-broker/tests/assemble_bench.rs、crates/runtime-gateway/tests/multi_runner_failover.rs（bench_dispatch_latency） | `#[ignore]`，本地执行 |
| 冻结基准 | `.auto/measure.sh` | 2 条 cargo test 原文，批次内不修改 |

## 五点五、插件知识源冷查询（R8 专项，真实库口径）

上面第二节的 `assemble_ms` 用 Mock 源，量不到「真实插件库 14 万条」的扫描成本；这一节单独记 R8 的数字，载具是 `crates/context-broker/tests/plugin_source_bench.rs`（`#[ignore]`，`RIP_BENCH_DB` 指定库）。

数据面：`migrations/dev-p6.db`（462 MB；`knowledge.cve-v5|0.1.0` = 144 449 条 APPROVED）。

复跑命令：

~~~bash
cd /media/emo/code/pensting/rip-core
RIP_BENCH_DB=$PWD/migrations/dev-p6.db \
  cargo test --offline -p context-broker --test plugin_source_bench -- --ignored --nocapture
~~~

R8 第三轮（`PREFILTER_ROW_CAP = 4096`，SQL 侧按命中词数降序截断）同机 A/B，每查询 n=5 取中位数：

| 查询 | 改前 `candidates_ms` | 改后 | 倍数 | 说明 |
| --- | --- | --- | --- | --- |
| `cve` | 2388.7 | **210.9** | **11.3×** | 命中 144 449 行，原来要把 14 万行 `format!` 进 Rust 打分；现在 SQL 侧按命中词数排序取前 4096 行 |
| `sql injection` | 609.3 | 561.2 | 1.09× | 命中面本来就窄（门槛已挡掉大部分），截断没到边 |
| `kingdee` | 275.6 | 265.2 | 1.04× | 同上 |

召回安全（不是靠人眼看数字）：`sql_prefilter_is_superset_of_relevance_scoring`（打分命中 ⇒ 预筛必有）、`multi_term_prefilter_applies_the_scoring_minimum`（多词门槛与打分同口径）、`row_cap_keeps_the_highest_hit_rows`（**新增**：201 条构造数据里唯一的高命中行键名排在字母序最后，`cap=1` 必须只回它；排序键退回 `entry_kind, item_key` 会当场红）。

剩余口径：截断是**有意的召回上限**，但不会低于调用方要的条数——`candidates()` 用 `cap = PREFILTER_ROW_CAP.max(limit)`，即「至少 4096，且不少于 `limit`」。所以只有当查询命中 > `max(4096, limit)` 行时才会丢尾部，丢的部分按 SQL 命中词数降序排在后面（打分上大概率也是低分），并在有序键上确定。

## 六、已知限制（坏消息必写）

1. 进程内 debug profile 测量：数值含 debug 未优化开销（无 --release），绝对值偏大；不回归门只做同口径相对比较，受此影响有限，但不可对外当绝对性能数字引用。
2. 噪声来源：CI/后台任务、CPU 频率波动；repeat=3 中位数可吸收单次抖动，第二节命令可随时复跑核验。
3. 装配基准的数据面是 Mock 源 + rip-rules（与 P4-4 契约测试同构），不是真实平台库数据面；口径变更须重落基线（第四节第 3 条）。
4. dispatch_ms 的双 Runner 是内存探针（SwitchProbe），不含真实 podman/VM 探测开销；真实 Runner 面的延迟属 VM 长演练口径，按 P10-4 保持本地执行、不落本基线。
5. 模型在环（Agent 节点）与 VM 长演练不在本基线面内（P10-4 口径排除项，本地执行）。
