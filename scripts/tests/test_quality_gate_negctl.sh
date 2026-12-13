#!/usr/bin/env bash
# 准出门禁 scripts/quality_gate.sh 的可执行用例（REQ-2026-002-05 / 评审 F5）。
#
# 为什么要有这个文件：
#   本卡真正的阻塞是「准出门禁恒红」，但卡上四条用例全部指向 docs/.../verify/ 下的
#   判据脚本，quality_gate.sh 的 exit 0 与 5 条 NEGCTRL_DISCRIMINATES 只活在评论里。
#   评审 F5 指出这条缺口。本脚本把它钉成可执行断言。
#
# 覆盖两条：
#   正控 —— 正常执行：exit 0 且 5 条负控各判红一次（NEGCTRL_DISCRIMINATES x5）。
#   负控 —— 清掉 negctl_c6.sh 的 exec 位：仍须 exit 0 且仍是 x5，不是 x0。
#            这条钉的是评审 F2 的修法（-x → -f）：改回 -x 时本用例必须判红，
#            因为 exec 位一丢，整段负控会被静默跳过、门禁照样打 QUALITY_OK。
#
# 用法：bash scripts/tests/test_quality_gate_negctl.sh
# 退出码：0 = 两条都过；1 = 任一不过（含负控被静默跳过）。
set -uo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
NEG="$REPO_ROOT/docs/architecture-3.0/f2-reuse-audit/verify/negctl_c6.sh"
EXPECT=5

restore_exec() { [ -f "$NEG" ] && chmod +x "$NEG" 2>/dev/null; return 0; }
trap restore_exec EXIT INT TERM

cd "$REPO_ROOT" || { echo "FAIL: 进不去 $REPO_ROOT"; exit 1; }

LOG="$(mktemp)"
trap 'rm -f "$LOG"; restore_exec' EXIT INT TERM

fail() { echo "FAIL: $*"; echo "--- 门禁输出尾部 ---"; tail -12 "$LOG"; exit 1; }

# ---- 正控：正常执行 ----
if ! bash scripts/quality_gate.sh > "$LOG" 2>&1; then
  fail "正控：门禁非 0 退出（期望 0）"
fi
POS="$(grep -c NEGCTRL_DISCRIMINATES "$LOG" || true)"
echo "正控  exit=0  DISCRIMINATES=$POS"
[ "$POS" -eq "$EXPECT" ] || fail "正控：期望 $EXPECT 条负控判红，实得 $POS"
grep -q '^QUALITY_OK$' "$LOG" || fail "正控：末尾没有 QUALITY_OK"

# ---- 负控：清 exec 位后不得静默跳过 ----
if [ ! -f "$NEG" ]; then
  echo "SKIP 负控：本工作树没有 $NEG（别的卡只带自己的 docs 子目录）"
  echo "CASE_PASS（仅正控）"
  exit 0
fi

chmod -x "$NEG"
if ! bash scripts/quality_gate.sh > "$LOG" 2>&1; then
  fail "负控：清 exec 位后门禁非 0（期望 0，bash 调用不需要 exec 位）"
fi
NEGC="$(grep -c NEGCTRL_DISCRIMINATES "$LOG" || true)"
echo "负控  exit=0  DISCRIMINATES=$NEGC"
[ "$NEGC" -eq "$EXPECT" ] || fail "负控：清 exec 位后负控被静默跳过（实得 $NEGC，期望 $EXPECT）—— 存在性判据退回了 -x"
restore_exec

echo "CASE_PASS"
