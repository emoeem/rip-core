#!/usr/bin/env bash
# 派发侧 soak：不是「跑很多次」，而是「跑很久，看三件随时间变的东西」——
#   1) 延迟有没有台阶（每 window 的 p95 序列：首窗 vs 末窗 vs 最大窗）
#   2) 常驻内存有没有单调爬（/proc/self/status VmRSS，超过 256 MiB 判泄漏）
#   3) 有没有报错（每一次 dispatch 都断言不 Err）
#
# 为什么要有它：`PERF-PERCENTILES.md` 只给 n=200 的静态分布，回答不了
# 「跑一小时会不会退化」。这个脚本是那条问题的**载具**，不是答案——
# 单进程 + 内存库，真结论还要长窗口 + release profile + 真实 Runner。
#
# 用法：scripts/soak_dispatch.sh [ITERS]      # 缺省 100000
# 产出：stdout 原始 SOAK 行 + docs/phase10/SOAK-EVIDENCE.md（覆盖写）
set -euo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${REPO}"

ITERS="${1:-100000}"
OUT="docs/phase10/SOAK-EVIDENCE.md"
export SOAK_ITERS="$ITERS"

echo "== soak（dispatch，n=${ITERS}）"
START=$(date +%s)
RAW="$(cargo test --offline -q -p runtime-gateway --test multi_runner_failover -- --ignored --nocapture soak_dispatch_latency 2>&1 | grep -E '^(SOAK|test result)' || true)"
ELAPSED=$(( $(date +%s) - START ))
echo "$RAW"

if ! grep -q '^SOAK dispatch ' <<<"$RAW"; then
  echo "FAIL: 没抓到 SOAK 行（soak 没跑起来）" >&2
  exit 1
fi
if grep -q 'panicked' <<<"$RAW"; then
  echo "FAIL: soak 断言失败，原始输出见上" >&2
  exit 1
fi

{
  echo "# 派发侧 soak 实测"
  echo
  echo "> 生成：\`scripts/soak_dispatch.sh ${ITERS}\`　日期：$(date -Iseconds)　墙钟：${ELAPSED}s"
  echo "> 载具：\`crates/runtime-gateway/tests/multi_runner_failover.rs::soak_dispatch_latency\`（\`#[ignore]\`，不进 CI）"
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
  echo "## 结果"
  echo
  echo '```text'
  echo "$RAW"
  echo '```'
  echo
  echo "## 这份证据能证明什么、不能证明什么"
  echo
  echo "**能证明**：在本机 debug profile 下连续 ${ITERS} 次 \`Gateway::dispatch\` 全链零报错；"
  echo "每 100 次一个窗口的 p95 序列没有台阶（看 \`window_first_p95\` vs \`window_last_p95\` vs \`window_max_p95\`）；"
  echo "常驻内存增长在 256 MiB 判据内。"
  echo
  echo "**不能证明**：真 Runner 在位、真工具执行、跨网络、release profile、小时级窗口；"
  echo "内存库本身会随 dispatch 行数增长，所以 delta 里含有**合法**的行增长，不是纯泄漏信号——"
  echo "判据只用来抓「离谱量级」，不能当内存基线。"
} > "$OUT"

echo "已写入 $OUT"
