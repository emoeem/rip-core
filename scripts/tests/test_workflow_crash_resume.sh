#!/usr/bin/env bash
# R9 崩溃后续跑演练（真进程 SIGKILL + 真 rp-workflow resume）。
#
# 判据（任一不成立 exit 1）：
#   1. 崩溃前 n1 已跑完（台账 begin/end 各一行）；
#   2. 崩溃时 n2 已经开始（台账有 begin 无 end），run 未到终态；
#   3. resume 后 n1 不重跑（台账 n1 begin 仍只有一行）；
#   4. resume 后 n2 重跑（台账 n2 begin 两行：被杀的那次 + 续跑的那次）；
#   5. n3 只跑一次，run 终态 SUCCEEDED，节点行 n1 attempt=1 且 succeeded。
#
# 用法: scripts/tests/test_workflow_crash_resume.sh [--keep]
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"

KEEP=0
[[ "${1:-}" == "--keep" ]] && KEEP=1

mkdir -p "$ROOT/.out/r9"
WORK="$(mktemp -d "$ROOT/.out/r9/drill-$(date +%s).XXXXXX")"
DB="$WORK/drill.db"
LEDGER="$WORK/ledger.txt"

# shellcheck source=scripts/tests/lib_ensure_db.sh
source "$ROOT/scripts/tests/lib_ensure_db.sh"

FIXTURES="$ROOT/scripts/tests/fixtures"
MANIFESTS="$FIXTURES/manifests,$ROOT/manifests/tools"
SLEEP_SECONDS=6
KILL_AFTER=0.5

cleanup() {
  if [[ $KEEP -eq 1 ]]; then
    echo "[r9] 保留工作目录: $WORK"
  else
    rm -rf "$WORK"
  fi
}
trap cleanup EXIT

fail() {
  echo "[r9] FAIL: $*" >&2
  echo "[r9] --- ledger ---" >&2
  [[ -f "$LEDGER" ]] && cat "$LEDGER" >&2
  echo "[r9] --- db ---" >&2
  [[ -f "$DB" ]] && sqlite3 "$DB" "SELECT run_id,state FROM workflow_run ORDER BY rowid DESC LIMIT 3; SELECT run_id,node_id,state,attempt FROM workflow_run_node ORDER BY rowid DESC LIMIT 12;" >&2
  exit 1
}

count_tag() { grep -c "^$1 .* begin$" "$LEDGER" 2>/dev/null || true; }
count_stage() { grep -c "^$1 .* $2$" "$LEDGER" 2>/dev/null || true; }

echo "[r9] workdir=$WORK"
ensure_drill_db "$DB" || fail "准备基线库失败"
[[ "$(sqlite3 "$DB" 'PRAGMA user_version;')" -ge 42 ]] || fail "基线库版本不足 42"

command -v cargo >/dev/null || fail "缺 cargo"
echo "[r9] 构建 rp-workflow / rp-tool"
cargo build --offline -q -p workflow-engine --bin rp-workflow || fail "构建 rp-workflow 失败"
cargo build --offline -q -p tool-registry --bin rp-tool || fail "构建 rp-tool 失败"

./target/debug/rp-tool register \
  --manifest "$FIXTURES/manifests/drill_node.manifest.json" --db "$DB" >/dev/null \
  || fail "登记演练工具失败"

PUT_OUT="$(./target/debug/rp-workflow put "$FIXTURES/drill_workflow.json" --db "$DB")" \
  || fail "put 定义失败: $PUT_OUT"
WF_ID="$(printf '%s' "$PUT_OUT" | python3 -c 'import json,sys; print(json.load(sys.stdin)["workflow_id"])')"
[[ "$WF_ID" == "wf-drill-crash" ]] || fail "workflow_id 异常: $WF_ID"

echo "[r9] 开始 run（n2 睡 ${SLEEP_SECONDS}s，${KILL_AFTER}s 后 SIGKILL 整个进程组）"
setsid ./target/debug/rp-workflow run "$WF_ID" \
  --input "{\"ledger\":\"$LEDGER\"}" --db "$DB" --manifest-dirs "$MANIFESTS" \
  >"$WORK/run1.out" 2>"$WORK/run1.err" &
RUN_PID=$!
PGID="$(ps -o pgid= -p "$RUN_PID" 2>/dev/null | tr -d ' ')"

# 等 run 行落库（启动要装配 broker/registry，可能超过 1s），再等 n1 完成、
# 确认 n2 已开始，然后才杀——否则杀在「还没进节点」上，演练没有意义。
RUN_ID=""
for _ in $(seq 1 300); do
  RUN_ID="$(sqlite3 "$DB" "SELECT run_id FROM workflow_run ORDER BY rowid DESC LIMIT 1;" 2>/dev/null)"
  [[ -n "$RUN_ID" ]] && break
  sleep 0.1
done
[[ -n "$RUN_ID" ]] || fail "30s 内没拿到 run_id（run 行未落库）"
for _ in $(seq 1 300); do
  [[ "$(count_stage n1 end)" -eq 1 ]] && break
  sleep 0.1
done
[[ "$(count_stage n1 end)" -eq 1 ]] || fail "n1 30s 内没跑完（run1.err 见下）"
for _ in $(seq 1 100); do
  [[ "$(count_tag n2)" -ge 1 ]] && break
  sleep 0.1
done
[[ "$(count_tag n2)" -ge 1 ]] || fail "n2 没开始（10s 内无 begin 行）"
sleep "$KILL_AFTER"

kill -9 "-$PGID" 2>/dev/null || kill -9 "$RUN_PID" 2>/dev/null
wait "$RUN_PID" 2>/dev/null
pkill -9 -f "scripts/tests/fixtures/drill_node.py $LEDGER" 2>/dev/null
echo "[r9] 已 SIGKILL run $RUN_ID（pgid=$PGID）"

STATE_AFTER_KILL="$(sqlite3 "$DB" "SELECT state FROM workflow_run WHERE run_id='$RUN_ID';")"
[[ "$STATE_AFTER_KILL" == "running" || "$STATE_AFTER_KILL" == "paused" || "$STATE_AFTER_KILL" == "queued" ]] \
  || fail "崩溃后 run 状态不是可续跑态，而是 $STATE_AFTER_KILL"
[[ "$(count_tag n1)" -eq 1 ]] || fail "n1 应只跑一次（实际 $(count_tag n1) 次 begin）"
[[ "$(count_stage n1 end)" -eq 1 ]] || fail "n1 未跑完（begin/end 不成对）"
[[ "$(count_tag n2)" -eq 1 ]] || fail "n2 应已开始且只开始一次（实际 $(count_tag n2)）"
[[ "$(count_stage n2 end)" -eq 0 ]] || fail "n2 在 ${KILL_AFTER}s 内已跑完，没有制造出中途崩溃；把 KILL_AFTER 调小"
[[ "$(count_tag n3)" -eq 0 ]] || fail "n3 不该在崩溃前执行"

echo "[r9] resume $RUN_ID"
./target/debug/rp-workflow resume "$RUN_ID" --db "$DB" --manifest-dirs "$MANIFESTS" \
  >"$WORK/resume.out" 2>"$WORK/resume.err"
RESUME_RC=$?
if [[ $RESUME_RC -ne 0 ]]; then
  echo "[r9] resume stderr:" >&2; cat "$WORK/resume.err" >&2
  fail "resume 退出码 $RESUME_RC"
fi

[[ "$(count_tag n1)" -eq 1 ]] || fail "resume 后 n1 重跑了（台账 n1=$(count_tag n1)，断点恢复应保持已完成节点不重跑）"
[[ "$(count_tag n2)" -eq 2 ]] || fail "resume 后 n2 应重跑一次（台账 n2=$(count_tag n2)，期望 2：被杀 + 续跑）"
[[ "$(count_stage n2 end)" -eq 1 ]] || fail "resume 后 n2 没有跑完"
[[ "$(count_tag n3)" -eq 1 ]] || fail "n3 应只跑一次（实际 $(count_tag n3)）"
[[ "$(count_stage n3 end)" -eq 1 ]] || fail "n3 未跑完"

FINAL_STATE="$(sqlite3 "$DB" "SELECT state FROM workflow_run WHERE run_id='$RUN_ID';")"
[[ "$FINAL_STATE" == "succeeded" ]] || fail "resume 后 run 终态不是 succeeded，而是 $FINAL_STATE"

N1_ROW="$(sqlite3 -separator '|' "$DB" "SELECT state,attempt FROM workflow_run_node WHERE run_id='$RUN_ID' AND node_id='n1';")"
[[ "$N1_ROW" == "succeeded|1" ]] || fail "n1 节点行应为 succeeded|1，实际 $N1_ROW"
N2_ROW="$(sqlite3 -separator '|' "$DB" "SELECT state,attempt FROM workflow_run_node WHERE run_id='$RUN_ID' AND node_id='n2';")"
[[ "$N2_ROW" == succeeded\|* ]] || fail "n2 节点行应为 succeeded，实际 $N2_ROW"

echo "[r9] PASS"
echo "[r9]   run_id=$RUN_ID state=$FINAL_STATE"
echo "[r9]   ledger: n1=$(count_tag n1) n2=$(count_tag n2) n3=$(count_tag n3)（n1 不重跑、n2 重跑一次、n3 一次）"
echo "[r9]   node rows: n1=$N1_ROW n2=$N2_ROW"
