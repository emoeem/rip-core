#!/usr/bin/env bash
# 负控：把一份自研清单的 binary_sha256 改一位，必须报 DRIFT 1 并 exit 1。
# 判据锚：A-03 / BL-03（判据必须对「内容变了」发信号，而不是只校验格式）。
set -u
cd "$(dirname "$0")/../.." || exit 2
TMP=$(mktemp -d)
cp -r manifests "$TMP/manifests"
python3 - "$TMP/manifests/tools/rip.wsw.browser.json" <<'PY'
import json, pathlib, sys
p = pathlib.Path(sys.argv[1])
d = json.loads(p.read_text())
sha = d["runtime"]["binary_sha256"]
d["runtime"]["binary_sha256"] = ("0" if sha[0] != "0" else "1") + sha[1:]
p.write_text(json.dumps(d, ensure_ascii=False, indent=1) + "\n")
PY
out=$(python3 scripts/manifest_pin_check.py --dir "$TMP/manifests/tools"); rc=$?
echo "tmp=$TMP"   # 保留临时目录供复核，不自动清理
last=$(printf '%s\n' "$out" | tail -1)
echo "rc=$rc last=$last"
[ "$rc" -eq 1 ] || { echo "NEGCTRL_FAIL: 期望 exit 1，实得 $rc"; exit 1; }
[ "$last" = "DRIFT 1" ] || { echo "NEGCTRL_FAIL: 期望 DRIFT 1，实得 $last"; exit 1; }
echo NEGCTRL_OK
