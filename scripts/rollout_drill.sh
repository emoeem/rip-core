#!/usr/bin/env bash
# 灰度/回滚演练（E10 R11）：用两个真 rp_server 实例把 `rp-rollout` 的四个局面
# 打出来，并断言退出码。**不 pkill**（在一条命令里 pkill 会连自己一起杀），
# 只用自己记下的 PID。
#
# 用法：bash scripts/rollout_drill.sh [OLD_PORT] [NEW_PORT]
set -uo pipefail
REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"; cd "${REPO}"
# 端口：默认动态挑两个空闲端口。固定端口在共享 runner 上会被别的作业占掉，
# 表现出来就是"旧实例没起来"，把演练判红——那与灰度逻辑无关，是最会骗人的一类失败。
pick_port() { python3 -c 'import socket;s=socket.socket();s.bind(("127.0.0.1",0));print(s.getsockname()[1]);s.close()'; }
OLD_PORT="${1:-$(pick_port)}"; NEW_PORT="${2:-$(pick_port)}"
while [[ "${NEW_PORT}" == "${OLD_PORT}" ]]; do NEW_PORT="$(pick_port)"; done
TOKEN="drill-$$"
D="target/rollout-drill"; rm -rf "$D"; mkdir -p "$D"
# 种子库：`migrations/platform*.db` 全部在 .gitignore 里（*.db），所以干净的 CI 检出
# **没有**这两个文件。原来直接 `cp`，cp 失败被 `set -o pipefail` 之外吞掉，服务起来
# 连表都没有 → 探活 500 → 演练判红，看着像"灰度逻辑坏了"，实际是"没有库"。
# 所以：找不到就按 migrations/*.sql 顺序现场建一份（42 个脚本，SQLite 毫秒级）。
SEED="migrations/platform-fullbatch.db"; [[ -f "$SEED" ]] || SEED="migrations/platform.db"
if [[ ! -f "$SEED" ]]; then
  echo "== 种子库不存在（CI 干净检出），现场按 migrations/*.sql 建库"
  python3 - "$D/seed.db" <<'PYEOF' || { echo "[FAIL] 现场建库失败"; exit 1; }
import sqlite3, sys, pathlib
out = pathlib.Path(sys.argv[1])
conn = sqlite3.connect(out)
files = sorted(pathlib.Path("migrations").glob("[0-9][0-9][0-9]_*.sql"))
if not files:
    print("migrations 目录里没有 0NN_*.sql", file=sys.stderr); raise SystemExit(1)
for f in files:
    conn.executescript(f.read_text(encoding="utf-8"))
tables = [r[0] for r in conn.execute("SELECT name FROM sqlite_master WHERE type='table'")]
for need in ("tool", "tool_run"):
    if need not in tables:
        print(f"建库后缺少表 {need}（migrations 顺序有问题？）", file=sys.stderr); raise SystemExit(1)
conn.commit(); conn.close()
print(f"  建库完成：{len(files)} 个脚本，{len(tables)} 张表")
PYEOF
  SEED="$D/seed.db"
fi
cp "$SEED" "$D/a.db"; cp "$SEED" "$D/b.db"

PASS=0; FAIL=0
ck() { if [[ "$2" == "$3" ]]; then PASS=$((PASS+1)); echo "[PASS] $1"; else FAIL=$((FAIL+1)); echo "[FAIL] $1 (期望=$2 实际=$3)"; fi; }
PIDS=()
cleanup() { for p in "${PIDS[@]:-}"; do [[ -n "${p:-}" ]] && kill "$p" 2>/dev/null; done; }
trap cleanup EXIT

boot() { # $1=log $2=port
  RP_DB_PATH=$D/$1.db RP_PORT=$2 RP_AUTH_TOKEN=$TOKEN \
    python3 -I apps/server/rp_server.py >"$D/$1.log" 2>&1 &
  echo $!
}
wait_up() { # $1=port
  # 120 × 0.5s = 60s：冷启动 runner 上服务首启明显慢于本机，20s 不够。
  for _ in $(seq 1 120); do
    code="$(curl -s -o /dev/null -w '%{http_code}' -H "Authorization: Bearer ${TOKEN}" \
      "http://127.0.0.1:$1/api/overview" 2>/dev/null)"
    [[ "$code" == "200" ]] && return 0
    sleep 0.5
  done
  return 1
}

echo "== 起两个实例（old=${OLD_PORT} new=${NEW_PORT}）"
OLD_PID="$(boot a "${OLD_PORT}")"; PIDS+=("$OLD_PID")
wait_up "${OLD_PORT}" || { echo "[FAIL] 旧实例没起来"; tail -5 "$D/a.log"; exit 1; }
NEW_PID="$(boot b "${NEW_PORT}")"; PIDS+=("$NEW_PID")
wait_up "${NEW_PORT}" || { echo "[FAIL] 新实例没起来"; tail -5 "$D/b.log"; exit 1; }

B=target/debug/rp-rollout
# 二进制优先用现成的：`cargo test -p rollout` 之后再 build 是浪费，而且这个脚本
# 也可能在"只有构建产物、没有 Cargo.toml"的环境里跑（比如解包校验）。
if [[ ! -x "$B" ]]; then
  cargo build --offline -q -p rollout --bin rp-rollout || { echo "[FAIL] 构建 rp-rollout"; exit 1; }
fi
probe() { "$B" --old "127.0.0.1:${OLD_PORT}" --new "127.0.0.1:${NEW_PORT}" \
            --auth "Bearer ${TOKEN}" --json-out "$D/$1.json" >"$D/$1.out" 2>&1; echo $?; }

echo "== 场景 1：两侧都健康 → promote(0)"
ck "两侧都健康=promote" "0" "$(probe both_up)"

echo "== 场景 2：新版下线 → rollback(3)"
kill "$NEW_PID" 2>/dev/null; sleep 2
ck "新版下线=rollback" "3" "$(probe new_down)"

echo "== 场景 3：新版回来 → promote(0)"
NEW_PID="$(boot b "${NEW_PORT}")"; PIDS+=("$NEW_PID")
wait_up "${NEW_PORT}" || { echo "[FAIL] 新实例没回来"; exit 1; }
ck "新版回来=promote" "0" "$(probe recovered)"

echo "== 场景 4：旧版下线（新版健康）→ advance(0)"
kill "$OLD_PID" 2>/dev/null; sleep 2
ck "旧版下线=advance" "0" "$(probe old_down)"

echo "== 场景 5：两侧都下线 → abort(4)"
kill "$NEW_PID" 2>/dev/null; sleep 2
ck "两侧都下线=abort" "4" "$(probe both_down)"

echo "== 记录形状校验"
python3 - "$D" <<'PY'
import json, sys, pathlib
d = pathlib.Path(sys.argv[1])
want = {"both_up": ("promote", False), "new_down": ("rollback", False),
        "recovered": ("promote", False), "old_down": ("advance", False),
        "both_down": ("abort", True)}
bad = []
for stem, (action, human) in want.items():
    rec = json.loads((d / f"{stem}.json").read_text(encoding="utf-8"))
    if rec["action"] != action or rec["needs_human"] != human:
        bad.append((stem, rec["action"], rec["needs_human"]))
    for side in ("old", "new"):
        if not {"healthy", "status", "detail"} <= set(rec[side]):
            bad.append((stem, side, "字段不全"))
print("[%s] 5 份记录 action/needs_human/字段齐备%s" %
      ("PASS" if not bad else "FAIL", "" if not bad else f" 违例={bad}"))
sys.exit(1 if bad else 0)
PY
ck "记录形状" "0" "$?"

echo "== 汇总: PASS=${PASS} FAIL=${FAIL}"
[[ $FAIL -eq 0 ]] || exit 1
