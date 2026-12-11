#!/usr/bin/env bash
# canary 按比例放量演练（E10 R11 缺口二）：把「分批放量」的三条性质在**真二进制**上跑一遍。
#
# 为什么不是只有单元测试：`crates/rollout/src/canary.rs` 里的 `side_for` 是纯函数，
# 单测能证明性质；但真正在做路由决策的是 `rp-canary` 这个二进制，它自己还有一层
# 参数解析、批次编排和退出码。单测绿而 CLI 错（或反之）是常见分叉，所以这里跑真的。
#
# 三条性质（任一不成立 exit 1）：
#   1. 单调：同一 key 随百分比增长只允许 old → new 一次，不许来回跳；
#   2. 粘性：同一批内重复判定同一侧；
#   3. 可复现：同一 key 跨进程（两次调用）落同一侧 —— 这一条排除了
#      `std::hash::RandomState` 那种"每次启动换种子"的实现。
# 外加两条计划合法性：末批必须是 100%；非递增计划必须被拒。
#
# 用法: scripts/canary_drill.sh
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

B="target/debug/rp-canary"
FAILED=0
note() { echo "[canary] $*"; }
fail() { echo "[canary] FAIL: $*" >&2; FAILED=1; }

# 二进制优先用现成的（`cargo test -p rollout` 刚跑过就会在），没有才 build。
[[ -x "$B" ]] || cargo build --offline -q -p rollout --bin rp-canary \
  || { echo "[canary] FAIL: 构建 rp-canary 失败"; exit 1; }

note "== 性质 1：单调（2000 key × 1..100%）"
OUT="$("$B" --check-monotone --n 2000)"
RC=$?
echo "$OUT" | sed 's/^/    /'
if [[ $RC -ne 0 ]]; then
  fail "单调性被破坏（rc=$RC）"
else
  note "PASS 单调：flips=0"
fi

# 一批固定 key，供性质 2/3 用。
KEYS="u-1,u-2,u-3,u-4,u-5,u-6,u-7,u-8,u-9,u-10"
OUT1="$("$B" --plan 5,25,100 --keys "$KEYS" --at 25 --show-per-key)" || fail "第一次调用失败"
OUT2="$("$B" --plan 5,25,100 --keys "$KEYS" --at 25 --show-per-key)" || fail "第二次调用失败"

note "== 性质 3：可复现（同一 key 两次进程内落同一侧）"
# 只比 key,bucket,side 那一段，前面的表头/批次行不参与比较。
SEG1="$(printf '%s\n' "$OUT1" | sed -n '/^key,bucket/,$p')"
SEG2="$(printf '%s\n' "$OUT2" | sed -n '/^key,bucket/,$p')"
if [[ -z "$SEG1" ]]; then
  fail "没拿到 per-key 段（--show-per-key 输出为空）"
elif [[ "$SEG1" != "$SEG2" ]]; then
  fail "同一批 key 两次调用结果不同（说明分桶带了随机种子）"
  diff <(printf '%s\n' "$SEG1") <(printf '%s\n' "$SEG2") | head -6 >&2
else
  note "PASS 可复现：两次调用逐字节一致"
fi

note "== 性质 2：粘性（同批重复判定同一侧）"
# 对每个 key 在 30% 下判 50 次，任何一次翻转即失败。
STICKY_BAD=0
for k in u-1 u-2 u-3 u-4 u-5; do
  first=""
  for _ in $(seq 1 50); do
    cur="$("$B" --plan 30,100 --keys "$k" --at 30 --show-per-key | grep "^$k," | cut -d, -f3)"
    [[ -z "$first" ]] && first="$cur"
    [[ "$cur" != "$first" ]] && { STICKY_BAD=$((STICKY_BAD + 1)); break; }
  done
done
if [[ $STICKY_BAD -ne 0 ]]; then
  fail "粘性被破坏：$STICKY_BAD 个 key 在 30% 下判定翻转"
else
  note "PASS 粘性：5 个 key × 50 次判定无翻转"
fi

note "== 计划合法性"
if "$B" --plan 5,50 --keys a >/dev/null 2>&1; then
  fail "末批 50% 的计划被接受了（应拒绝：灰度不能长期停在中间态）"
else
  note "PASS 末批非 100% 被拒（rc=$?）"
fi
if "$B" --plan 10,5,100 --keys a >/dev/null 2>&1; then
  fail "非递增计划被接受了"
else
  note "PASS 非递增计划被拒"
fi
if ! "$B" --plan 100 --keys a >/dev/null 2>&1; then
  fail "单批 100% 的合法计划被拒了"
else
  note "PASS 单批 100% 被接受"
fi

note "== 覆盖率与百分比一致（1 万 key，允许 ±10% 相对误差）"
printf '%s\n' $(seq 1 10000 | sed 's/^/k/') > target/canary-keys.txt
COV="$("$B" --plan 5,25,100 --keys-file target/canary-keys.txt)" || fail "1 万 key 调用失败"
echo "$COV" | sed 's/^/    /'
for pair in "5:batch\[0\]" "25:batch\[1\]"; do
  want="${pair%%:*}"; pat="${pair##*:}"
  line="$(printf '%s\n' "$COV" | grep "$pat")"
  got="$(printf '%s' "$line" | sed -n 's/.*(\([0-9.]*\)%).*/\1/p')"
  if [[ -z "$got" ]]; then
    fail "取不到 ${want}% 批次的实际覆盖率：$line"
    continue
  fi
  # |got - want| / want <= 0.10
  ok="$(python3 - "$want" "$got" <<'PY'
import sys
want, got = float(sys.argv[1]), float(sys.argv[2])
print(1 if abs(got - want) / want <= 0.10 else 0)
PY
)"
  if [[ "$ok" == "1" ]]; then
    note "PASS ${want}% → 实际 ${got}%"
  else
    fail "${want}% → 实际 ${got}%，超出 ±10%"
  fi
done

if [[ $FAILED -ne 0 ]]; then
  echo "[canary] 失败"
  exit 1
fi
echo "[canary] 全部通过"
