#!/usr/bin/env bash
# R9 第二个缺口演练：**写库中途**被杀（事务窗口内 SIGKILL）。
#
# 与 test_workflow_crash_resume.sh 的分工：
#   - 那个脚本验证「节点执行中被杀 → checkpoint 续跑」，死的时候库里最后一次
#     写入**已经提交**；
#   - 本脚本验证另一半：进程死在 BEGIN IMMEDIATE 与 COMMIT 之间，SQLite 必须
#     把半截事务整个丢掉。判据是那批「故意说谎」的行（n2=succeeded/attempt=99
#     + 假 checkpoint）在崩溃后必须**一行都不存在**。
#
# 判据（任一不成立 exit 1）：
#   1. 崩溃前 run 在 running，n1 已 succeeded（正常提交的部分保留）；
#   2. 崩溃的写进程确实死在事务里（退出码 137 = SIGKILL，且父进程看到信号）；
#   3. 崩溃后 n2 仍是 pending/running（**不是** succeeded）、attempt != 99、
#      output_json 里没有 "lie"；
#   4. 崩溃后 workflow_checkpoint 里没有 n2 的假行；
#   5. 负控（--commit）下同样的行能落库并被看见 —— 证明判据不是空的；
#   6. resume 后 run 到 succeeded，n1 不重跑、n2 跑完、n3 只跑一次。
#
# 用法: scripts/tests/test_workflow_midwrite_crash.sh [--keep]
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"

KEEP=0
[[ "${1:-}" == "--keep" ]] && KEEP=1

mkdir -p "$ROOT/.out/r9"
WORK="$(mktemp -d "$ROOT/.out/r9/midwrite-$(date +%s).XXXXXX")"
DB="$WORK/drill.db"
LEDGER="$WORK/ledger.txt"

# shellcheck source=scripts/tests/lib_ensure_db.sh
source "$ROOT/scripts/tests/lib_ensure_db.sh"

FIXTURES="$ROOT/scripts/tests/fixtures"
MANIFESTS="$FIXTURES/manifests,$ROOT/manifests/tools"

cleanup() {
  if [[ $KEEP -eq 1 ]]; then
    echo "[r9-midwrite] 保留工作目录: $WORK"
  else
    rm -rf "$WORK"
  fi
}
trap cleanup EXIT

fail() {
  echo "[r9-midwrite] FAIL: $*" >&2
  echo "[r9-midwrite] --- ledger ---" >&2
  [[ -f "$LEDGER" ]] && cat "$LEDGER" >&2
  echo "[r9-midwrite] --- db ---" >&2
  [[ -f "$DB" ]] && sqlite3 "$DB" "SELECT run_id,state FROM workflow_run ORDER BY rowid DESC LIMIT 3; SELECT node_id,state,attempt,substr(coalesce(output_json,''),1,40) FROM workflow_run_node ORDER BY rowid LIMIT 12; SELECT node_id,node_state,created_at FROM workflow_checkpoint ORDER BY rowid LIMIT 12;" >&2
  exit 1
}

count_tag() { grep -c "^$1 .* begin$" "$LEDGER" 2>/dev/null || true; }
count_stage() { grep -c "^$1 .* $2$" "$LEDGER" 2>/dev/null || true; }

echo "[r9-midwrite] workdir=$WORK"
ensure_drill_db "$DB" || fail "准备基线库失败"
command -v cargo >/dev/null || fail "缺 cargo"
cargo build --offline -q -p workflow-engine --bin rp-workflow || fail "构建 rp-workflow 失败"
cargo build --offline -q -p tool-registry --bin rp-tool || fail "构建 rp-tool 失败"

./target/debug/rp-tool register \
  --manifest "$FIXTURES/manifests/drill_node.manifest.json" --db "$DB" >/dev/null \
  || fail "登记演练工具失败"
PUT_OUT="$(./target/debug/rp-workflow put "$FIXTURES/drill_workflow.json" --db "$DB")" \
  || fail "put 定义失败: $PUT_OUT"
WF_ID="$(printf '%s' "$PUT_OUT" | python3 -c 'import json,sys; print(json.load(sys.stdin)["workflow_id"])')"

echo "[r9-midwrite] 起 run（n2 睡 6s），等 n1 完成且 n2 进入 running"
setsid ./target/debug/rp-workflow run "$WF_ID" \
  --input "{\"ledger\":\"$LEDGER\"}" --db "$DB" --manifest-dirs "$MANIFESTS" \
  >"$WORK/run1.out" 2>"$WORK/run1.err" &
RUN_PID=$!
PGID="$(ps -o pgid= -p "$RUN_PID" 2>/dev/null | tr -d ' ')"

RUN_ID=""
for _ in $(seq 1 300); do
  RUN_ID="$(sqlite3 "$DB" "SELECT run_id FROM workflow_run ORDER BY rowid DESC LIMIT 1;" 2>/dev/null)"
  [[ -n "$RUN_ID" ]] && break
  sleep 0.1
done
[[ -n "$RUN_ID" ]] || fail "30s 内没拿到 run_id"
for _ in $(seq 1 300); do
  [[ "$(count_stage n1 end)" -eq 1 ]] && break
  sleep 0.1
done
[[ "$(count_stage n1 end)" -eq 1 ]] || fail "n1 30s 内没跑完"
N2_RUNNING=0
for _ in $(seq 1 100); do
  N2_RUNNING="$(sqlite3 "$DB" "SELECT COUNT(*) FROM workflow_run_node WHERE run_id='$RUN_ID' AND node_id='n2' AND state='running';")"
  [[ "$N2_RUNNING" -eq 1 ]] && break
  sleep 0.1
done
[[ "$N2_RUNNING" -eq 1 ]] || fail "n2 没进入 running"

# 负控先做：同一批「说谎行」正常提交时必须真的落库、真的可见。
echo "[r9-midwrite] 负控：同样的写入 + COMMIT，必须落库"
NEG_DB="$WORK/neg.db"
# 必须用 sqlite 的 backup 快照：直接 cp 只会拿到主文件，WAL 里已提交的页
# 全丢（本演练里 run 正持有 WAL），负控就会「看不到自己刚写的行」而假红。
sqlite3 "$DB" ".backup '$NEG_DB'" || fail "负控快照失败"
python3 scripts/tests/kill_midwrite.py "$NEG_DB" "$RUN_ID" --commit >/dev/null || fail "负控写入失败"
NEG_STATE="$(sqlite3 -separator '|' "$NEG_DB" "SELECT state,attempt FROM workflow_run_node WHERE run_id='$RUN_ID' AND node_id='n2';")"
NEG_CKPT="$(sqlite3 "$NEG_DB" "SELECT COUNT(*) FROM workflow_checkpoint WHERE run_id='$RUN_ID' AND node_id='n2' AND node_state='succeeded';")"
[[ "$NEG_STATE" == "succeeded|99" ]] \
  || fail "负控不成立：判据看不到说谎行（实得 '$NEG_STATE'），后面那条「行不该存在」的断言等于没测"
[[ "$NEG_CKPT" -ge 1 ]] || fail "负控不成立：假 checkpoint 没落库"

# 正片：同样的写入，但不提交，事务窗口内 SIGKILL。
echo "[r9-midwrite] 事务窗口内 SIGKILL 写进程"
set +e
python3 scripts/tests/kill_midwrite.py "$DB" "$RUN_ID"
WRITE_RC=$?
set -e 2>/dev/null || true
set +e
[[ $WRITE_RC -eq 137 || $WRITE_RC -eq 9 ]] \
  || fail "写进程没有被 SIGKILL（退出码 $WRITE_RC），演练没打到事务窗口"
echo "[r9-midwrite] 写进程已死于 SIGKILL（rc=$WRITE_RC）"

# 崩溃后立刻检查：半截事务必须被 SQLite 丢掉。
N2_STATE="$(sqlite3 -separator '|' "$DB" "SELECT state,attempt FROM workflow_run_node WHERE run_id='$RUN_ID' AND node_id='n2';")"
[[ "$N2_STATE" != succeeded\|99 ]] \
  || fail "半截事务活下来了：n2 变成 succeeded/attempt=99，续跑会跳过真实工作"
case "$N2_STATE" in
  running\|*|pending\|*) ;;
  *) fail "n2 状态异常（既不是崩溃前的 running 也不是复位后的 pending）：$N2_STATE" ;;
esac
LIE_OUT="$(sqlite3 "$DB" "SELECT COUNT(*) FROM workflow_run_node WHERE run_id='$RUN_ID' AND node_id='n2' AND coalesce(output_json,'') LIKE '%lie%';")"
[[ "$LIE_OUT" -eq 0 ]] || fail "半截事务的输出字段活下来了（=外部会读到假结果）"
FAKE_CKPT="$(sqlite3 "$DB" "SELECT COUNT(*) FROM workflow_checkpoint WHERE run_id='$RUN_ID' AND node_id='n2' AND created_at='2000-01-01T00:00:00Z';")"
[[ "$FAKE_CKPT" -eq 0 ]] || fail "半截事务的假 checkpoint 活下来了"
RUN_STATE="$(sqlite3 "$DB" "SELECT state FROM workflow_run WHERE run_id='$RUN_ID';")"
[[ "$RUN_STATE" == "running" || "$RUN_STATE" == "paused" ]] \
  || fail "崩溃后 run 状态应为可续跑态，实得 $RUN_STATE"
echo "[r9-midwrite] 半截事务已回滚：n2=$N2_STATE run=$RUN_STATE"

kill -9 "-$PGID" 2>/dev/null || kill -9 "$RUN_PID" 2>/dev/null
wait "$RUN_PID" 2>/dev/null
pkill -9 -f "scripts/tests/fixtures/drill_node.py $LEDGER" 2>/dev/null
sleep 0.2

# 跨进程互斥的真实证据：run 进程已被 SIGKILL，但它留下的租约行还在。
# resume 之所以能进去，只能是「pid 不在 /proc → 立即抢到」那条路径（TTL 是
# 900s，远未到期）。如果租约释放改成靠 TTL，这一行会一直是别人持有。
LEASE_ROW="$(sqlite3 -separator '|' "$DB" "SELECT owner,pid FROM workflow_run_lease WHERE run_id='$RUN_ID';")"
[[ -n "$LEASE_ROW" ]] || echo "[r9-midwrite] （无租约残留：可能是 drop 前已释放）" >&2
if [[ -n "$LEASE_ROW" ]]; then
  HOLDER_PID="${LEASE_ROW##*|}"
  if [[ -d "/proc/$HOLDER_PID" ]]; then
    fail "持锁 pid $HOLDER_PID 仍活着，resume 会走 TTL 而不是崩溃判活路径（演练没打到这条分支）"
  fi
  echo "[r9-midwrite] 租约残留 owner|pid=$LEASE_ROW，持锁进程已死（/proc/$HOLDER_PID 不存在）"
fi

echo "[r9-midwrite] resume $RUN_ID"
./target/debug/rp-workflow resume "$RUN_ID" --db "$DB" --manifest-dirs "$MANIFESTS" \
  >"$WORK/resume.out" 2>"$WORK/resume.err"
RESUME_RC=$?
if [[ $RESUME_RC -ne 0 ]]; then
  echo "[r9-midwrite] resume stderr:" >&2; cat "$WORK/resume.err" >&2
  fail "resume 退出码 $RESUME_RC"
fi

FINAL_STATE="$(sqlite3 "$DB" "SELECT state FROM workflow_run WHERE run_id='$RUN_ID';")"
[[ "$FINAL_STATE" == "succeeded" ]] || fail "resume 后 run 终态不是 succeeded，而是 $FINAL_STATE"
[[ "$(count_tag n1)" -eq 1 ]] || fail "n1 应只跑一次（实际 $(count_tag n1)）"
[[ "$(count_tag n2)" -eq 2 ]] || fail "n2 应重跑一次（台账 n2=$(count_tag n2)，期望 2：被杀 + 续跑）"
[[ "$(count_stage n2 end)" -eq 1 ]] || fail "n2 没有跑完"
[[ "$(count_tag n3)" -eq 1 ]] || fail "n3 应只跑一次（实际 $(count_tag n3)）"

echo "[r9-midwrite] PASS"
echo "[r9-midwrite]   run_id=$RUN_ID state=$FINAL_STATE"
echo "[r9-midwrite]   ledger: n1=$(count_tag n1) n2=$(count_tag n2) n3=$(count_tag n3)"
echo "[r9-midwrite]   半截事务判据：n2=$N2_STATE / 假 checkpoint=$FAKE_CKPT / 说谎 output=$LIE_OUT"
