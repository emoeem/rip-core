#!/usr/bin/env bash
# 升级 / 回滚演练（E10 D1）：在真库上走一遍「升级 → 验证 → 回滚 → 验证」。
#
# 为什么这条能补 D1：D1 缺的是「真机部署升级回滚」的证据。整机部署要 root 与
# 目标机，但**升级与回滚的机制**是"跑迁移 / 恢复归档 + 服务仍能起来"，这部分
# 在本机就能真跑，且跑的是真迁移文件、真 rp_server、真备份归档——不是模拟。
#
# 形状：
#   v41 旧库 → 备份(pre.tar) → 升到最新（migrations/ 最大编号）→ 断言 042 的新列在 + 服务 200
#            → 从 pre.tar 回滚 → 断言回到 v41 签名 + 新列不在 + 服务 200
#
# 版本号不写死：迁移目录会继续加 043/044，写死 42 的断言在「加了迁移但没改脚本」
# 时会假红（2026-12-11 实际发生：043_workflow_run_lease 落地后 CI 红）。靶标仍是 042
# （这条演练要证明「一次真实结构变更能被升级并被回滚」），但「升到哪个版本」
# 由 migrations/ 现况决定。
#
# 退出码：0 全过；1 有断言失败（会打印失败项）。
set -uo pipefail
REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"; cd "${REPO}"
D="${DRILL_DIR:-target/upgrade-drill}"
PORT="${DRILL_PORT:-7896}"
TOKEN="drill-upgrade-$$"
# 目标版本 = migrations/ 里最大的三位编号（不写死）。
LAST="$(ls migrations/[0-9][0-9][0-9]_*.sql 2>/dev/null | sed 's#.*/##' | cut -c1-3 | sort -n | tail -1)"
LAST="$((10#$LAST))"
rm -rf "$D"; mkdir -p "$D/up-to-041"

ADMIN=target/debug/rp-admin
if [[ ! -x $ADMIN ]]; then
  cargo build --offline -q -p database --bin rp-admin || { echo "[FAIL] 构建 rp-admin"; exit 1; }
fi

PASS=0; FAIL=0
ck() { if [[ "$2" == "$3" ]]; then PASS=$((PASS+1)); echo "[PASS] $1"; else FAIL=$((FAIL+1)); echo "[FAIL] $1 (期望=$2 实际=$3)"; fi; }
PIDS=(); cleanup() { for p in "${PIDS[@]:-}"; do [[ -n "${p:-}" ]] && kill "$p" 2>/dev/null; done; }
trap cleanup EXIT

sig() { # 打印 schema 签名：user_version + 表名集合 + api_key 列集合
  python3 - "$1" <<'PY'
import sqlite3, sys, json
db = sys.argv[1]
c = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
ver = c.execute("PRAGMA user_version").fetchone()[0]
tables = sorted(r[0] for r in c.execute(
    "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'"))
cols = sorted(r[1] for r in c.execute("PRAGMA table_info(api_key)"))
print(json.dumps({"user_version": ver, "tables": len(tables), "api_key_cols": cols},
                 sort_keys=True))
PY
}

echo "== 0. 造一个 v41 的旧库（只跑到 041，用真迁移文件）"
for f in migrations/0[0-3]*.sql migrations/04[01]*.sql; do
  ln -s "$(pwd)/$f" "$D/up-to-041/$(basename "$f")"
done
$ADMIN migrate --db "$D/live.db" --dir "$D/up-to-041" >"$D/mig-old.json" 2>&1 || { cat "$D/mig-old.json"; exit 1; }
OLD_SIG="$(sig "$D/live.db")"
echo "   v41 签名: $OLD_SIG"
ck "旧库 user_version=41" "41" "$(python3 -c "import json;print(json.loads('''$OLD_SIG''')['user_version'])")"

echo "== 1. 备份（升级前快照，回滚的唯一依赖）"
$ADMIN backup --db "$D/live.db" --out "$D/pre.tar" >"$D/backup.json" 2>&1
ck "备份归档产出" "0" "$?"
$ADMIN verify-archive --archive "$D/pre.tar" >/dev/null 2>&1
ck "归档自校验通过" "0" "$?"

echo "== 2. 升级（跑完整 migrations 目录）"
$ADMIN migrate --db "$D/live.db" --dir migrations >"$D/mig-new.json" 2>&1
ck "升级命令成功" "0" "$?"
NEW_SIG="$(sig "$D/live.db")"
echo "   升级后签名: $NEW_SIG（期望 user_version=$LAST）"
ck "升级后 user_version=$LAST" "$LAST" "$(python3 -c "import json;print(json.loads('''$NEW_SIG''')['user_version'])")"
python3 - "$D/live.db" <<'PY'
import sqlite3, sys
c = sqlite3.connect(f"file:{sys.argv[1]}?mode=ro", uri=True)
cols = [r[1] for r in c.execute("PRAGMA table_info(api_key)")]
idx = [r[0] for r in c.execute(
    "SELECT name FROM sqlite_master WHERE type='index' AND name='ix_api_key_expires'")]
print("[%s] 042 的 expires_at 列与索引在场%s" %
      ("PASS" if "expires_at" in cols and idx else "FAIL",
       "" if "expires_at" in cols and idx else f" cols={cols} idx={idx}"))
sys.exit(0 if ("expires_at" in cols and idx) else 1)
PY
ck "042 变更落地" "0" "$?"

echo "== 3. 升级后服务可用（真起 rp_server 读升级后的库）"
RP_DB_PATH="$D/live.db" RP_PORT="$PORT" RP_AUTH_TOKEN="$TOKEN" \
  python3 -I apps/server/rp_server.py >"$D/srv-upgrade.log" 2>&1 &
SRV=$!; PIDS+=("$SRV")
UP_OK=1
for _ in $(seq 1 40); do
  code="$(curl -s -o /dev/null -w '%{http_code}' -H "Authorization: Bearer ${TOKEN}" "http://127.0.0.1:${PORT}/api/overview" 2>/dev/null)"
  [[ "$code" == "200" ]] && { UP_OK=0; break; }; sleep 0.5
done
ck "升级后 /api/overview 200" "0" "$UP_OK"
kill $SRV 2>/dev/null; sleep 2

echo "== 4. 回滚（从升级前归档恢复）"
$ADMIN restore --archive "$D/pre.tar" --db "$D/live.db" >"$D/restore.json" 2>&1
ck "回滚命令成功" "0" "$?"
RO_SIG="$(sig "$D/live.db")"
echo "   回滚后签名: $RO_SIG"
ck "回滚后签名 = 升级前签名" "$OLD_SIG" "$RO_SIG"
python3 - "$D/live.db" <<'PY'
import sqlite3, sys
c = sqlite3.connect(f"file:{sys.argv[1]}?mode=ro", uri=True)
cols = [r[1] for r in c.execute("PRAGMA table_info(api_key)")]
gone = "expires_at" not in cols
print("[%s] 回滚后 042 的列已消失%s" % ("PASS" if gone else "FAIL", "" if gone else f" cols={cols}"))
sys.exit(0 if gone else 1)
PY
ck "回滚撤销 042" "0" "$?"

echo "== 5. 回滚后服务仍可用"
RP_DB_PATH="$D/live.db" RP_PORT="$PORT" RP_AUTH_TOKEN="$TOKEN" \
  python3 -I apps/server/rp_server.py >"$D/srv-rollback.log" 2>&1 &
SRV2=$!; PIDS+=("$SRV2")
RB_OK=1
for _ in $(seq 1 40); do
  code="$(curl -s -o /dev/null -w '%{http_code}' -H "Authorization: Bearer ${TOKEN}" "http://127.0.0.1:${PORT}/api/overview" 2>/dev/null)"
  [[ "$code" == "200" ]] && { RB_OK=0; break; }; sleep 0.5
done
ck "回滚后 /api/overview 200" "0" "$RB_OK"

echo "== 汇总: PASS=${PASS} FAIL=${FAIL}（证据目录 ${D}）"
[[ $FAIL -eq 0 ]] || exit 1
