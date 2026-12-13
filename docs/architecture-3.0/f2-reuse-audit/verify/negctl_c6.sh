#!/usr/bin/env bash
# C6 引用完整性判据的变异负控（证明判据能判红，而不是只会跑绿）
#
# 用法：
#   bash verify/negctl_c6.sh start-out-of-range     # 区间 START 越界（本轮修的盲区）
#   bash verify/negctl_c6.sh line-out-of-range      # 单行行号越界
#   bash verify/negctl_c6.sh file-missing           # 文件不存在
#   bash verify/negctl_c6.sh start-gt-end           # start > end（两端各自合法但区间为空）
#   bash verify/negctl_c6.sh cross-doc              # 注入 01-inventory.md（证明不只对 03 生效）
#
# 每个变体做三件事：就地变异 → 跑 --only C6 → 无论结果如何先复原。
# 退出码：0 = 判据确实判红且已复原（期望）；1 = 判据没判红（盲区）或复原失败。
#
# 设计原则：变异必须在**真实文档**上做（检查器用 REPO 相对路径读真实源码行数），
# 所以不能用 /tmp 副本；一律用 trap 保证任何退出路径都复原。

set -uo pipefail

VARIANT="${1:-}"
DOC_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$DOC_DIR" || exit 1

restore_all() {
  for f in 03-replacements.md 01-inventory.md; do
    if [ -f "/tmp/negctl_c6_$f.bak" ]; then
      cp "/tmp/negctl_c6_$f.bak" "$f"
      rm -f "/tmp/negctl_c6_$f.bak"
    fi
  done
}
trap restore_all EXIT INT TERM

case "$VARIANT" in
  start-out-of-range)
    TARGET=03-replacements.md
    FROM='crates/rtis-kit/src/skill.rs:15-63'
    TO='crates/rtis-kit/src/skill.rs:999999-63'
    EXPECT='skill.rs:999999-63 越界'
    ;;
  line-out-of-range)
    TARGET=03-replacements.md
    FROM='crates/plugin-runtime/src/deps.rs:347'
    TO='crates/plugin-runtime/src/deps.rs:99999'
    EXPECT='deps.rs:99999 越界'
    ;;
  file-missing)
    TARGET=03-replacements.md
    FROM='crates/plugin-runtime/src/deps.rs:347'
    TO='crates/plugin-runtime/src/nosuch.rs:347'
    EXPECT='文件不存在 crates/plugin-runtime/src/nosuch.rs'
    ;;
  start-gt-end)
    TARGET=03-replacements.md
    FROM='crates/rtis-kit/src/skill.rs:15-63'
    TO='crates/rtis-kit/src/skill.rs:63-15'
    EXPECT='skill.rs:63-15 越界'
    ;;
  cross-doc)
    TARGET=01-inventory.md
    FROM='crates/database/src/pool.rs:1-15'
    TO='crates/database/src/pool.rs:99999-15'
    EXPECT='01-inventory.md: crates/database/src/pool.rs:99999-15 越界'
    ;;
  *)
    echo "未知变体：$VARIANT" >&2
    echo "可选：start-out-of-range | line-out-of-range | file-missing | start-gt-end | cross-doc" >&2
    exit 2
    ;;
esac

cp "$TARGET" "/tmp/negctl_c6_$TARGET.bak" || exit 1

# 只替换第一次出现，避免把文档里所有同形引用一起改掉
python3 - "$TARGET" "$FROM" "$TO" <<'PY' || exit 1
import sys, pathlib
p = pathlib.Path(sys.argv[1]); src, dst = sys.argv[2], sys.argv[3]
t = p.read_text(encoding="utf-8")
if src not in t:
    print(f"变异失败：{sys.argv[1]} 里找不到 {src}", file=sys.stderr)
    sys.exit(1)
p.write_text(t.replace(src, dst, 1), encoding="utf-8")
PY

echo "=== 变异：$TARGET  $FROM → $TO ==="
OUT="$(python3 verify/f2_inventory_check.py --only C6 2>&1)"
RC=$?
echo "$OUT"
echo "rc=$RC"
restore_all
trap - EXIT INT TERM

echo "=== 复原后 ==="
OUT2="$(python3 verify/f2_inventory_check.py --only C6 2>&1)"
RC2=$?
echo "$OUT2"
echo "rc=$RC2"

if [ "$RC" -ne 1 ]; then
  echo "NEGCTRL_FAILED: 变异后 C6 未判红（rc=$RC，应为 1）——判据有盲区" >&2
  exit 1
fi
if ! grep -qF "$EXPECT" <<<"$OUT"; then
  echo "NEGCTRL_FAILED: 判红但未点名预期位置（期望含「$EXPECT」）" >&2
  exit 1
fi
if [ "$RC2" -ne 0 ]; then
  echo "NEGCTRL_FAILED: 复原后 C6 仍红（rc=$RC2）——工作树未复原干净" >&2
  exit 1
fi
echo "NEGCTRL_DISCRIMINATES"
