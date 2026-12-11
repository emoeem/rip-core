#!/usr/bin/env bash
# 反代 upstream 热切换 + SSE 排空演练（E10 R11 编排层缺口）。
#
# 本机没有 nginx / Caddy / haproxy / envoy，所以用 python stdlib 写了一个
# **语义等价的最小反代**（scripts/proxy_switch_drill/proxy.py），把 nginx
# `reload` 的关键语义在可控模型里验一遍：
#   原子换指针 / 在途连接绑老上游 / SSE 逐块流式 / 排空计数。
# **这不是「nginx reload 已实测」**，边界见 docs/operations/PROXY-SWITCH-DRILL.md。
#
# 用法：bash scripts/proxy_switch_drill/drill.sh
# 末尾打印 PASS=n FAIL=n，有 FAIL 则 exit 1。
set -uo pipefail
REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"; cd "${REPO}"
D="target/proxy_drill"; rm -rf "$D"; mkdir -p "$D"
PY=python3
SRC=scripts/proxy_switch_drill

PASS=0; FAIL=0
ck() { # $1=描述 $2=期望 $3=实际
  if [[ "$2" == "$3" ]]; then PASS=$((PASS+1)); echo "[PASS] $1";
  else FAIL=$((FAIL+1)); echo "[FAIL] $1 (期望=$2 实际=$3)"; fi
}
# 从 JSON 文件取字段（避免行内 python 的引号地狱）
jget() { # $1=file $2=key
  "$PY" - "$1" "$2" <<'PYX'
import json, sys
try:
    v = json.load(open(sys.argv[1])).get(sys.argv[2])
except Exception:
    v = None
print("" if v is None else v)
PYX
}
# 计数：$1=文件 $2=ERE
cnt() { local n; n="$(grep -cE "$2" "$1" 2>/dev/null)"; echo "${n:-0}"; }

PIDS=()
cleanup() {
  for p in "${PIDS[@]:-}"; do [[ -n "${p:-}" ]] && kill "$p" 2>/dev/null; done
  wait 2>/dev/null
}
trap cleanup EXIT INT TERM

# 端口：20000+ 随机区间，三个连续且互不相同（共享 runner 上固定端口会被占掉，
# 表现出来是「old 没起来」，把演练判红——与切换语义无关）。
BASE=$((20000 + RANDOM % 1200))
A=$BASE; B=$((BASE + 1)); C=$((BASE + 2))

echo "== 端口 old=${A} new=${B} proxy=${C}；工作目录 ${D}"

start_backend() { # $1=name $2=port
  "$PY" -I "$SRC/backend.py" --name "$1" --port "$2" \
      --events 40 --event-interval 0.05 >"$D/backend_$1.log" 2>&1 &
  echo $!
}
start_proxy() { # $1=listen 其余透传给 proxy.py
  local listen="$1"; shift
  "$PY" -I "$SRC/proxy.py" --listen "127.0.0.1:${listen}" "$@" \
      >"$D/proxy.log" 2>&1 &
  echo $!
}
wait_code() { # $1=url $2=期望码；10s 超时
  local i code
  for i in $(seq 1 100); do
    code="$(curl -s -m 1 -o /dev/null -w '%{http_code}' "$1" 2>/dev/null)"
    [[ "$code" == "$2" ]] && return 0
    sleep 0.1
  done
  return 1
}

OLD_PID="$(start_backend old "${A}")"; PIDS+=("$OLD_PID")
NEW_PID="$(start_backend new "${B}")"; PIDS+=("$NEW_PID")
PROXY_PID="$(start_proxy "${C}" \
  --upstream "old=127.0.0.1:${A}" --upstream "new=127.0.0.1:${B}" --active old)"
PIDS+=("$PROXY_PID")

if ! wait_code "http://127.0.0.1:${A}/health" 200; then
  echo "[FAIL] old 上游没起来"; tail -5 "$D/backend_old.log"; exit 1
fi
if ! wait_code "http://127.0.0.1:${B}/health" 200; then
  echo "[FAIL] new 上游没起来"; tail -5 "$D/backend_new.log"; exit 1
fi
if ! wait_code "http://127.0.0.1:${C}/__state" 200; then
  echo "[FAIL] 反代没起来"; tail -5 "$D/proxy.log"; exit 1
fi
echo "== 三进程就绪"

P="http://127.0.0.1:${C}"
hdr_up() { grep -i '^x-upstream:' "$1" | tr -d '\r' | awk '{print $2}'; }
body_name() { grep -oE '"name": *"[a-z]+"' "$1" | grep -oE 'old|new' | head -1; }

# ---------------------------------------------------------------- T1 基线
curl -s -D "$D/t1.hdr" "$P/health" > "$D/t1.body"
ck "T1 基线 header=old" "old" "$(hdr_up "$D/t1.hdr")"
ck "T1 基线 body=old" "old" "$(body_name "$D/t1.body")"

# --------------------------------------------------- T2 SSE 长连接（在途）
curl -sN "$P/events" > "$D/sse_before.txt" 2>"$D/sse_before.err" &
SSE_PID=$!
PIDS+=("$SSE_PID")
sleep 0.5
PRE="$(cnt "$D/sse_before.txt" '^data:')"
echo "   切换前已到达 data 行数=${PRE}（期望 1..39，说明流还在跑）"
ck "T2 SSE 正在途中（未结束）" "yes" \
  "$( [[ "${PRE:-0}" -ge 1 && "${PRE:-0}" -lt 41 ]] && echo yes || echo no)"

# ------------------------------------------- T6a 切换前并发普通请求 20 个
seq 20 | xargs -P 20 -I{} curl -s -o /dev/null -w '%{http_code}\n' \
  "$P/slow?ms=50" > "$D/slow_before.txt"
ck "T6a 切换前 20 个 /slow 全 200" "20" "$(cnt "$D/slow_before.txt" '^200$')"

# ------------------------------------------------------------ T3 热切换
curl -s -X POST -H 'Content-Type: application/json' \
  -d '{"to":"new"}' "$P/__switch" > "$D/t3.json"
echo "   switch -> $(cat "$D/t3.json")"
ck "T3 切换响应 active=new" "new" "$(jget "$D/t3.json" active)"

# ------------------------------------------------- T4 新请求走新 upstream
curl -s -D "$D/t4.hdr" "$P/health" > "$D/t4.body"
ck "T4 新请求 header=new" "new" "$(hdr_up "$D/t4.hdr")"
ck "T4 新请求 body=new" "new" "$(body_name "$D/t4.body")"

# ------------------------------------------- T6b 切换后并发普通请求 20 个
seq 20 | xargs -P 20 -I{} curl -s -o /dev/null -w '%{http_code}\n' \
  "$P/slow?ms=50" > "$D/slow_after.txt"
ck "T6b 切换后 20 个 /slow 全 200" "20" "$(cnt "$D/slow_after.txt" '^200$')"

# ------------------------------------------------- T5 老 SSE 完整跑完
DONE=no
for _ in $(seq 1 200); do
  kill -0 "$SSE_PID" 2>/dev/null || { DONE=yes; break; }
  sleep 0.1
done
wait "$SSE_PID" 2>/dev/null
ck "T5 老 SSE 在 20s 内自行结束" "yes" "$DONE"
LINES="$(cnt "$D/sse_before.txt" '^data:')"
echo "   sse_before.txt: $(wc -l < "$D/sse_before.txt") 行，其中 data 行=${LINES}"
ck "T5 data 行=41（40 事件 + done）" "41" "$LINES"
ck "T5 含 done 终止帧" "1" "$(cnt "$D/sse_before.txt" '"done": *true')"
ck "T5 全部来自 old（new 出现 0 次）" "0" "$(cnt "$D/sse_before.txt" '"name": *"new"')"
ck "T5 old 事件数=40" "40" "$(cnt "$D/sse_before.txt" '"name": *"old"')"
ck "T5 事件序号 0..39 无缺口" "40" \
  "$(grep -oE '"i": *[0-9]+' "$D/sse_before.txt" | grep -oE '[0-9]+' | sort -nu | wc -l)"

# ------------------------------------------------------- T7 排空计数
DRAINED="$(jget "$D/t3.json" drained)"
echo "   切换时 drained=${DRAINED}"
ck "T7 drained>=1（切换时 SSE 在途）" "yes" \
  "$( [[ "${DRAINED:-0}" -ge 1 ]] && echo yes || echo no)"

# ------------------------------------------------------------ T8 切回 old
curl -s -X POST -H 'Content-Type: application/json' \
  -d '{"to":"old"}' "$P/__switch" > "$D/t8.json"
curl -s -D "$D/t8.hdr" "$P/health" > "$D/t8.body"
ck "T8 切回 header=old" "old" "$(hdr_up "$D/t8.hdr")"
ck "T8 切回 body=old" "old" "$(body_name "$D/t8.body")"
curl -s "$P/__state" > "$D/state.json"
echo "   state -> $(cat "$D/state.json")"

# ------------------------------------- NEG 变异负控：判据能不能真红
# 不计入 8 条判据，单独列出。每条都要让对应的 T 判据变红，再还原复绿。
wait_free() { # $1=port，等端口真的空出来（kill 之后 0.3s 不够，会让新进程 bind 失败）
  local i
  for i in $(seq 1 60); do
    "$PY" - "$1" <<'PYX' && return 0
import socket, sys
s = socket.socket()
try:
    s.bind(("127.0.0.1", int(sys.argv[1])))
except OSError:
    raise SystemExit(1)
finally:
    s.close()
PYX
    sleep 0.1
  done
  return 1
}

neg_proxy() { # $1=mutation  → 起一个带变异的 proxy，接替 PROXY_PID
  local mut="$1"
  kill "${PROXY_PID}" 2>/dev/null; wait_free "${C}" || true
  RP_PROXY_MUTATION="$mut" "$PY" -I "$SRC/proxy.py" \
    --listen "127.0.0.1:${C}" --upstream "old=127.0.0.1:${A}" \
    --upstream "new=127.0.0.1:${B}" --active old >"$D/proxy_neg_$mut.log" 2>&1 &
  PROXY_PID=$!; PIDS+=("$PROXY_PID")
  wait_code "$P/__state" 200
}

echo "== NEG-1 变异：stream_rebind（每块重读 active 并换上游）→ T5 必须红"
if neg_proxy stream_rebind; then
  curl -sN "$P/events" > "$D/sse_neg.txt" 2>/dev/null &
  SP=$!
  sleep 0.5
  curl -s -X POST -d '{"to":"new"}' "$P/__switch" > "$D/neg1_switch.json"
  for _ in $(seq 1 200); do kill -0 "$SP" 2>/dev/null || break; sleep 0.1; done
  wait "$SP" 2>/dev/null
  NNEW="$(cnt "$D/sse_neg.txt" '"name": *"new"')"
  NOLD="$(cnt "$D/sse_neg.txt" '"name": *"old"')"
  echo "   变异流: data=$(cnt "$D/sse_neg.txt" '^data:') old=${NOLD} new=${NNEW}"
  ck "NEG-1 变异让流里出现 new（T5 会红）" "yes" \
    "$( [[ "${NNEW:-0}" -ge 1 ]] && echo yes || echo no)"
else
  ck "NEG-1 变异反代可起" "yes" "no"
fi

echo "== NEG-2 变异：no_drain（切换时 drained 恒 0）→ T7 必须红"
if neg_proxy no_drain; then
  curl -s -X POST -d '{"to":"new"}' "$P/__switch" > "$D/neg2_switch.json"
  echo "   NEG-2 切换响应 -> $(cat "$D/neg2_switch.json")"
  ck "NEG-2 drained=0（T7 会红）" "0" "$(jget "$D/neg2_switch.json" drained)"
else
  ck "NEG-2 变异反代可起" "yes" "no"
fi

echo "== 还原：干净 proxy 复绿"
kill "${PROXY_PID}" 2>/dev/null; wait_free "${C}" || true
PROXY_PID="$(start_proxy "${C}" --upstream "old=127.0.0.1:${A}" \
  --upstream "new=127.0.0.1:${B}" --active old)"; PIDS+=("$PROXY_PID")
if wait_code "$P/__state" 200; then
  curl -s -D "$D/restore.hdr" "$P/health" > "$D/restore.body"
  ck "还原后 X-Upstream=old" "old" "$(hdr_up "$D/restore.hdr")"
  echo "   restore state -> $(curl -s "$P/__state")"
else
  ck "还原后反代可用" "yes" "no"
fi

echo "== 汇总: PASS=${PASS} FAIL=${FAIL}"
[[ $FAIL -eq 0 ]] || exit 1
