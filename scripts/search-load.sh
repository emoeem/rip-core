#!/usr/bin/env bash
# 检索 QPS/p99 载具（D2）。release-only，不进默认 CI。
# 用法: scripts/search-load.sh [DOCS] [QUERIES]
set -uo pipefail
cd "$(dirname "$0")/.."

# 可选位置参数覆盖规模（等价于 SEARCH_LOAD_DOCS / SEARCH_LOAD_QUERIES）
if [[ $# -ge 1 && -n "${1:-}" ]]; then export SEARCH_LOAD_DOCS="$1"; fi
if [[ $# -ge 2 && -n "${2:-}" ]]; then export SEARCH_LOAD_QUERIES="$2"; fi

# 载具本身会把结果写到 target/load-latency.json 再断言；断言失败也要把文件打出来，
# 所以这里不用 set -e 直接中断，而是记录退出码后继续。
cargo test --release --offline -p search-engine --test load_latency \
  -- --ignored --nocapture
rc=$?

echo "--- 结果 ---"
cat target/load-latency.json
echo
if [[ $rc -ne 0 ]]; then
  echo "载具断言未通过（exit=$rc）：看上面的 p50/p95/p99 与 kind 分行，"
  echo "瓶颈在 query.rs::load_docs_filtered（每次查询全表扫 + 逐行 JSON 反序列化）。" >&2
fi
exit $rc
