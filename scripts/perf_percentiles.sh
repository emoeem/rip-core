#!/usr/bin/env bash
# 延迟百分位（p50/p95/p99）采集：把「单次中位数」升级成可判超时的分布。
#
# 为什么要有它：`docs/phase10/PERF-BASELINE.md` 的两个指标只有一个中位数
# （n=20 / n=30），证明不了「尾部有多长」——而告警阈值、RTO/超时预算全部靠尾部。
# 这两个基准测试现在支持 `BENCH_ITERS` 与 `PERCENTILE` 行，本脚本只是把
# 「跑、抓、落盘」固化，避免每次都手抄。
#
# 用法：
#   scripts/perf_percentiles.sh [ITERS]        # 缺省 200
#
# 输出：
#   - stdout：原始 PERCENTILE 行
#   - docs/phase10/PERF-PERCENTILES.md（覆盖写，带机器上下文与日期）
#
# 注意：这是本地计量，不进 CI（与 PERF-BASELINE 的 `#[ignore]` 口径一致）。
set -euo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${REPO}"

ITERS="${1:-200}"
OUT="docs/phase10/PERF-PERCENTILES.md"
export BENCH_ITERS="$ITERS"

echo "== 装配（context-broker assemble，n=${ITERS}）"
ASSEMBLE="$(cargo test --offline -q -p context-broker --test assemble_bench -- --ignored --nocapture bench_assemble_latency 2>&1 | grep -E '^(METRIC|PERCENTILE) ' || true)"
echo "$ASSEMBLE"

echo "== 派发（runtime-gateway dispatch，n=${ITERS}）"
DISPATCH="$(cargo test --offline -q -p runtime-gateway --test multi_runner_failover -- --ignored --nocapture bench_dispatch_latency 2>&1 | grep -E '^(METRIC|PERCENTILE) ' || true)"
echo "$DISPATCH"

if ! grep -q '^PERCENTILE assemble_ms' <<<"$ASSEMBLE" || ! grep -q '^PERCENTILE dispatch_ms' <<<"$DISPATCH"; then
  echo "FAIL: 没抓到两条 PERCENTILE 行（基准没跑起来，或被 cargo 输出吞了）" >&2
  exit 1
fi

{
  echo "# 延迟百分位实测（p50 / p95 / p99）"
  echo
  echo "> 生成：\`scripts/perf_percentiles.sh ${ITERS}\`　日期：$(date -Iseconds)"
  echo "> 与 \`docs/phase10/PERF-BASELINE.md\` 同一载具、同一口径（debug profile、离线 vendored、内存库全链迁移）。"
  echo
  echo "## 机器上下文"
  echo
  echo '```text'
  echo "kernel : $(uname -sr)"
  echo "cpu    : $(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2- | sed 's/^ //')"
  echo "rustc  : $(rustc --version)"
  echo "iters  : ${ITERS}"
  echo '```'
  echo
  echo "## 采集结果"
  echo
  echo '```text'
  echo "$ASSEMBLE"
  echo "$DISPATCH"
  echo '```'
  echo
  echo "## 怎么读这三个数"
  echo
  echo "- **p50** 是「常态」：与 \`PERF-BASELINE.md\` 的 median 应当同量级，差一个数量级说明机器或代码变了。"
  echo "- **p95** 是「二十分之一会撞到」：任何面向用户的超时预算至少要 > p95，否则正常流量就开始超时。"
  echo "- **p99** 是「很少但一定会有」：告警阈值应设在 p99 之上再留余量；把它当 SLA 数字去承诺是错的（样本 n=${ITERS}，p99 只有约 ${ITERS} 分之 1 的分辨率）。"
  echo
  echo "尾部偏长（p99 ≫ p50）在 debug profile 下通常来自分配器与页缓存抖动，不代表发布 profile 的表现；"
  echo "要做容量结论必须用 release profile 重跑同一脚本，并记录 profile。"
} > "$OUT"

echo "已写入 $OUT"
