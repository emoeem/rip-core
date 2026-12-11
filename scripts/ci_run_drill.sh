#!/usr/bin/env bash
# 在 CI 里跑一个演练脚本，并**保证失败原因能从 API 取到**。
#
# 为什么需要它：R9 的 step 在 GitHub runner 上红了三次，而 `GET
# /repos/{o}/{r}/actions/jobs/{id}/logs` 对匿名/低权限调用返回
# `403 Must have admin rights to Repository.`——也就是说失败原因只存在于
# 需要登录才能看的网页日志里。这不是"CI 红了"，这是**红了但查不动**。
#
# 这个 wrapper 把每个脚本的输出落盘，失败时把尾部压成一条 workflow error
# annotation。annotations 走 `GET /check-runs/{id}/annotations`，匿名可读，
# 于是"哪一步、哪条判据、什么值"直接进 API。
#
# 用法：scripts/ci_run_drill.sh <脚本路径> [脚本路径...]
#   - 逐个跑，**不在第一个失败处停下**（三个演练各自独立，一次跑完能看到
#     到底是一个坏还是三个都坏）；
#   - 任一失败 → 全部跑完后 exit 1；
#   - 每条 annotation 限 4000 字符（GitHub 单条上限内），保留尾部（判据
#     与 db dump 都在尾部）。
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

OUT_DIR="${DRILL_LOG_DIR:-target/drill-logs}"
mkdir -p "$OUT_DIR"

if [[ $# -eq 0 ]]; then
  echo "usage: $0 <drill-script>..." >&2
  exit 2
fi

# 前置守卫：演练 fixture 的 Manifest **不许**声明 runtime.venv。
# 为什么：workers/python/.venv 被 .gitignore 排除，干净检出（CI runner）里
# 根本不存在。一旦 fixture Manifest 声明 venv，venv 探测 fail-closed 会以
# error_category=DEPENDENCY / code=VENV_NOT_PROVISIONED 立即拒绝执行，节点
# 0ms 就 failed —— 演练脚本看到的是"n1 30s 内没跑完"，与崩溃/续跑毫无关系，
# 排查方向被彻底带偏（2026-12 的 R9 就是这样红了两次）。
# 这条守卫把"什么坏了"提前到跑之前说清楚。
guard_fixture_manifests() {
  local dir="scripts/tests/fixtures/manifests" rc=0
  [[ -d "$dir" ]] || return 0
  local f
  for f in "$dir"/*.json; do
    [[ -f "$f" ]] || continue
    if grep -q '"venv"' "$f"; then
      echo "::error title=演练 fixture 声明了 venv::$f 含 runtime.venv。干净检出里 workers/python/.venv 不存在（.gitignore 排除），venv 探测会 fail-closed 拒绝执行。请删掉该声明。"
      rc=1
    fi
  done
  return $rc
}

if ! guard_fixture_manifests; then
  exit 1
fi

failed=()

for script in "$@"; do
  name="$(basename "$script" .sh)"
  log="$OUT_DIR/$name.log"
  echo "::group::$name"
  # `tee` 而不是重定向：runner 的实时日志里也要看得见。
  bash "$script" 2>&1 | tee "$log"
  rc="${PIPESTATUS[0]}"
  echo "::endgroup::"

  if [[ $rc -ne 0 ]]; then
    echo "::error title=$name 失败（exit $rc）::$(tail -c 3800 "$log" | tr '\n' '|' | tr -d '\r')"
    failed+=("$name(exit=$rc)")
  else
    echo "[drill] $name PASS"
  fi
done

if [[ ${#failed[@]} -gt 0 ]]; then
  echo "[drill] 失败：${failed[*]}"
  exit 1
fi
echo "[drill] 全部通过（$# 个脚本）"
