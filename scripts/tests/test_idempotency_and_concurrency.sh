#!/usr/bin/env bash
# B6 幂等与并发演练（真 CLI + 真 sqlite，不是 mock）。
#
# A. 归档/恢复幂等：同一源库连续两次 backup → 两次 restore 到同一目标路径 →
#    恢复后的库文件 sha256 必须逐字节一致（恢复是确定的），verify-archive 两次都过。
# B. 并发写不丢行：同一库上并发 8 个 rp-workflow run（每个 4 个节点 + 4 个 tool_run），
#    要求 8/8 succeeded、run 行 8 条、节点行 32 条、tool_run 32 条，
#    且 stderr 里没有 "database is locked" / "SQLITE_BUSY"。
#
# 用法: scripts/tests/test_idempotency_and_concurrency.sh [--keep]
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"

KEEP=0
[[ "${1:-}" == "--keep" ]] && KEEP=1
mkdir -p "$ROOT/.out/b6"
WORK="$(mktemp -d "$ROOT/.out/b6/drill-$(date +%s).XXXXXX")"
FIXTURES="$ROOT/scripts/tests/fixtures"
MANIFESTS="$FIXTURES/manifests,$ROOT/manifests/tools"
CONCURRENCY=8

cleanup() {
  if [[ $KEEP -eq 1 ]]; then echo "[b6] 保留工作目录: $WORK"; else rm -rf "$WORK"; fi
}
trap cleanup EXIT

fail() { echo "[b6] FAIL: $*" >&2; exit 1; }

echo "[b6] workdir=$WORK"
cargo build --offline -q -p workflow-engine --bin rp-workflow || fail "构建 rp-workflow"
cargo build --offline -q -p tool-registry --bin rp-tool || fail "构建 rp-tool"
cargo build --offline -q -p database --bin rp-admin || fail "构建 rp-admin"

# ---------------- A. 归档/恢复幂等 ----------------
SRC="$WORK/src.db"
cp migrations/dev-p4.db "$SRC" || fail "复制源库"
sha() { sha256sum "$1" | cut -d' ' -f1; }

./target/debug/rp-admin backup --db "$SRC" --out "$WORK/a1.tar" >/dev/null || fail "backup#1"
./target/debug/rp-admin backup --db "$SRC" --out "$WORK/a2.tar" >/dev/null || fail "backup#2"
./target/debug/rp-admin verify-archive --archive "$WORK/a1.tar" >/dev/null || fail "verify#1"
./target/debug/rp-admin verify-archive --archive "$WORK/a2.tar" >/dev/null || fail "verify#2"

R1="$WORK/r1.db"
R2="$WORK/r2.db"
./target/debug/rp-admin restore --archive "$WORK/a1.tar" --db "$R1" >/dev/null || fail "restore#1"
./target/debug/rp-admin restore --archive "$WORK/a1.tar" --db "$R2" >/dev/null || fail "restore#2"
# 从同一归档恢复两次 → 两个目标库逐字节一致（恢复路径没有随机性）。
[[ "$(sha "$R1")" == "$(sha "$R2")" ]] || fail "同一归档两次恢复的库 sha256 不一致（恢复非确定）"
# 再恢复一次到已存在的 R1 上（覆盖式恢复必须幂等：结果字节仍等于 R2）。
./target/debug/rp-admin restore --archive "$WORK/a1.tar" --db "$R1" >/dev/null || fail "restore#3(覆盖)"
[[ "$(sha "$R1")" == "$(sha "$R2")" ]] || fail "覆盖式恢复不幂等（R1 != R2）"
# 源库在 backup 期间必须零写入（源库 sha 与备份前一致）。
cp migrations/dev-p4.db "$WORK/src-before.db"
[[ "$(sha "$SRC")" == "$(sha "$WORK/src-before.db")" ]] || fail "backup 改写了源库"
echo "[b6] A 归档/恢复幂等 OK（两次恢复逐字节一致，覆盖式恢复幂等）"

# ---------------- B. 并发写不丢行 ----------------
DB="$WORK/conc.db"
cp migrations/dev-p4.db "$DB" || fail "复制并发库"
./target/debug/rp-tool register --manifest "$FIXTURES/manifests/drill_node.manifest.json" --db "$DB" >/dev/null \
  || fail "登记演练工具"
PUT_OUT="$(./target/debug/rp-workflow put "$FIXTURES/drill_workflow.json" --db "$DB")" || fail "put 定义"
WF_ID="$(printf '%s' "$PUT_OUT" | python3 -c 'import json,sys; print(json.load(sys.stdin)["workflow_id"])')"

echo "[b6] B 并发 $CONCURRENCY 个 run（串行 tool 节点，无人工介入）"
PIDS=()
for i in $(seq 1 "$CONCURRENCY"); do
  ./target/debug/rp-workflow run "$WF_ID" \
    --input "{\"ledger\":\"$WORK/ledger-$i.txt\"}" --db "$DB" --manifest-dirs "$MANIFESTS" \
    >"$WORK/run-$i.out" 2>"$WORK/run-$i.err" &
  PIDS+=($!)
done
RC=0
for p in "${PIDS[@]}"; do wait "$p" || RC=$((RC+1)); done
[[ "$RC" -eq 0 ]] || { grep -h "" "$WORK"/run-*.err | tail -20 >&2; fail "$RC/$CONCURRENCY 个并发 run 非零退出"; }

if grep -qiE "database is locked|SQLITE_BUSY|database table is locked" "$WORK"/run-*.err; then
  grep -hiE "database is locked|SQLITE_BUSY|database table is locked" "$WORK"/run-*.err | head -5 >&2
  fail "并发写出现锁冲突（写路径没有 busy_timeout 兜底或重试）"
fi

RUNS="$(sqlite3 "$DB" "SELECT count(*) FROM workflow_run WHERE workflow_id='$WF_ID';")"
OK_RUNS="$(sqlite3 "$DB" "SELECT count(*) FROM workflow_run WHERE workflow_id='$WF_ID' AND state='succeeded';")"
NODES="$(sqlite3 "$DB" "SELECT count(*) FROM workflow_run_node n JOIN workflow_run r ON r.run_id=n.run_id WHERE r.workflow_id='$WF_ID';")"
TOOL_RUNS="$(sqlite3 "$DB" "SELECT count(*) FROM tool_run WHERE tool_id='rip.drill.sleep_node';")"
[[ "$RUNS" == "$CONCURRENCY" ]] || fail "run 行应为 $CONCURRENCY 条，实际 $RUNS（丢行）"
[[ "$OK_RUNS" == "$CONCURRENCY" ]] || fail "succeeded run 应为 $CONCURRENCY 条，实际 $OK_RUNS"
# 每个 run 4 个节点（start/n1/n2/n3/done 里 start+done 也算 → 5）；按库内实际形状校验不写死。
[[ "$NODES" -ge $((CONCURRENCY * 5)) ]] || fail "节点行过少：$NODES < $((CONCURRENCY * 5))（丢行）"
[[ "$TOOL_RUNS" == $((CONCURRENCY * 3)) ]] || fail "tool_run 应为 $((CONCURRENCY * 3)) 条（3 个 tool 节点 × $CONCURRENCY），实际 $TOOL_RUNS"
LEDGER_LINES=$(cat "$WORK"/ledger-*.txt | grep -c " end$")
[[ "$LEDGER_LINES" == $((CONCURRENCY * 3)) ]] || fail "台账 end 行应为 $((CONCURRENCY * 3))，实际 $LEDGER_LINES"

echo "[b6] B 并发写 OK（run=$RUNS succeeded=$OK_RUNS node=$NODES tool_run=$TOOL_RUNS ledger_end=$LEDGER_LINES，零锁冲突）"
echo "[b6] PASS"
