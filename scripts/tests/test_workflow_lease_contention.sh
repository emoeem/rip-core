#!/usr/bin/env bash
# R9 第三个判据：**跨进程**争抢同一 run 必须被拒（真两个进程，不是一个进程两个线程）。
#
# 为什么需要单独一个脚本：
#   crates/workflow-engine/tests/run_execution.rs 里的 concurrent_resume 用例用
#   两个线程模拟两个 Runner——它证明锁的判定逻辑对，但没证明「跨进程」这一维：
#   线程共享一个 Pool（同一个进程内连接），真部署里两个 Runner 是两个进程、两个
#   连接池、两次 BEGIN IMMEDIATE。跨进程才可能撞上 SQLITE_BUSY、租约行的可见性
#   时机、以及 pid 判活。
#
# 判据（任一不成立 exit 1）：
#   1. 进程 A 正在推进 run 时，进程 B `resume` 必须**非零退出**且退出码为 3；
#   2. B 的 stderr 必须出现 `is leased by`（不是别的失败被误判成「撞锁」）；
#   3. B 不得改动 run 的任何节点行（撞锁是纯读失败，不能留下副作用）；
#   4. A 自己跑完后 run=succeeded，节点各跑一次（台账 n1=1 n2=1 n3=1）；
#   5. A 结束后租约行必须已释放（否则下一次 resume 会把自己锁死）。
#
# 用法: scripts/tests/test_workflow_lease_contention.sh [--keep]
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"

KEEP=0
[[ "${1:-}" == "--keep" ]] && KEEP=1

mkdir -p "$ROOT/.out/r9"
WORK="$(mktemp -d "$ROOT/.out/r9/lease-$(date +%s).XXXXXX")"
DB="$WORK/drill.db"
LEDGER="$WORK/ledger.txt"

# shellcheck source=scripts/tests/lib_ensure_db.sh
source "$ROOT/scripts/tests/lib_ensure_db.sh"

FIXTURES="$ROOT/scripts/tests/fixtures"
MANIFESTS="$FIXTURES/manifests,$ROOT/manifests/tools"

cleanup() {
  if [[ $KEEP -eq 1 ]]; then
    echo "[r9-lease] 保留工作目录: $WORK"
  else
    rm -rf "$WORK"
  fi
}
trap cleanup EXIT

fail() {
  echo "[r9-lease] FAIL: $*" >&2
  echo "[r9-lease] --- ledger ---" >&2
  [[ -f "$LEDGER" ]] && cat "$LEDGER" >&2
  echo "[r9-lease] --- db ---" >&2
  [[ -f "$DB" ]] && sqlite3 "$DB" "SELECT run_id,state FROM workflow_run ORDER BY rowid DESC LIMIT 3; SELECT node_id,state,attempt FROM workflow_run_node ORDER BY rowid; SELECT run_id,owner,pid,expires_at FROM workflow_run_lease;" >&2
  exit 1
}

count_tag() { grep -c "^$1 .* begin$" "$LEDGER" 2>/dev/null || true; }
count_stage() { grep -c "^$1 .* $2$" "$LEDGER" 2>/dev/null || true; }

echo "[r9-lease] workdir=$WORK"
ensure_drill_db "$DB" || fail "准备基线库失败"
cargo build --offline -q -p workflow-engine --bin rp-workflow || fail "构建 rp-workflow 失败"
cargo build --offline -q -p tool-registry --bin rp-tool || fail "构建 rp-tool 失败"

./target/debug/rp-tool register \
  --manifest "$FIXTURES/manifests/drill_node.manifest.json" --db "$DB" >/dev/null \
  || fail "登记演练工具失败"
PUT_OUT="$(./target/debug/rp-workflow put "$FIXTURES/drill_workflow.json" --db "$DB")" \
  || fail "put 定义失败: $PUT_OUT"
WF_ID="$(printf '%s' "$PUT_OUT" | python3 -c 'import json,sys; print(json.load(sys.stdin)["workflow_id"])')"

echo "[r9-lease] 进程 A 起 run（n2 睡 6s）"
setsid ./target/debug/rp-workflow run "$WF_ID" \
  --input "{\"ledger\":\"$LEDGER\"}" --db "$DB" --manifest-dirs "$MANIFESTS" \
  >"$WORK/a.out" 2>"$WORK/a.err" &
A_PID=$!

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
[[ "$N2_RUNNING" -eq 1 ]] || fail "n2 没进入 running（A 没在推进）"

# 进程 B：另一个进程（不是线程）同时 resume 同一个 run。
BEFORE_NODES="$(sqlite3 -separator '|' "$DB" "SELECT node_id,state,attempt FROM workflow_run_node WHERE run_id='$RUN_ID' ORDER BY node_id;")"
echo "[r9-lease] 进程 B 试 resume（应当被拒）"
set +e
./target/debug/rp-workflow resume "$RUN_ID" --db "$DB" --manifest-dirs "$MANIFESTS" \
  >"$WORK/b.out" 2>"$WORK/b.err"
B_RC=$?
set -e 2>/dev/null || true

[[ "$B_RC" -eq 3 ]] \
  || fail "撞锁必须 exit 3（可重试），实得 $B_RC；stderr=$(cat "$WORK/b.err" 2>/dev/null | head -3)"
grep -q "is leased by" "$WORK/b.err" \
  || fail "B 的失败原因不是租约（stderr 前后：$(head -3 "$WORK/b.err" 2>/dev/null | tr '\n' ' '))"
AFTER_NODES="$(sqlite3 -separator '|' "$DB" "SELECT node_id,state,attempt FROM workflow_run_node WHERE run_id='$RUN_ID' ORDER BY node_id;")"
[[ "$BEFORE_NODES" == "$AFTER_NODES" ]] \
  || fail "撞锁的 B 改动了节点行（撞锁必须是纯失败，不能有副作用）"
# 撞锁不能篡改租约持有者：仍是 A。
HOLDER_PID="$(sqlite3 "$DB" "SELECT pid FROM workflow_run_lease WHERE run_id='$RUN_ID';")"
[[ "$HOLDER_PID" == "$A_PID" ]] \
  || fail "租约持有者 pid 应为 A($A_PID)，实得 '$HOLDER_PID'（说明 B 抢到了）"
echo "[r9-lease] B 被拒：exit=$B_RC，租约仍归 A(pid=$A_PID)，节点行未被改动"

wait "$A_PID"
A_RC=$?
[[ $A_RC -eq 0 ]] || fail "A 退出码 $A_RC（stderr=$(head -3 "$WORK/a.err" | tr '\n' ' '))"

FINAL_STATE="$(sqlite3 "$DB" "SELECT state FROM workflow_run WHERE run_id='$RUN_ID';")"
[[ "$FINAL_STATE" == "succeeded" ]] || fail "A 跑完 run 终态不是 succeeded，而是 $FINAL_STATE"
[[ "$(count_tag n1)" -eq 1 ]] || fail "n1 应只跑一次（实际 $(count_tag n1)）"
[[ "$(count_tag n2)" -eq 1 ]] || fail "n2 应只跑一次（实际 $(count_tag n2)：撞锁的 B 把节点又跑了一遍？）"
[[ "$(count_tag n3)" -eq 1 ]] || fail "n3 应只跑一次（实际 $(count_tag n3)）"

LEFT="$(sqlite3 "$DB" "SELECT COUNT(*) FROM workflow_run_lease WHERE run_id='$RUN_ID';")"
[[ "$LEFT" -eq 0 ]] || fail "A 结束后租约未释放（残留 $LEFT 行），下一次 resume 会被自己锁死"

echo "[r9-lease] PASS"
echo "[r9-lease]   run_id=$RUN_ID A exit=0 B exit=3"
echo "[r9-lease]   ledger: n1=$(count_tag n1) n2=$(count_tag n2) n3=$(count_tag n3)（各一次，撞锁没有产生重复执行）"
echo "[r9-lease]   租约已释放，节点行在 B 撞锁前后逐字节一致"
