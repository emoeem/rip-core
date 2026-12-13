#!/usr/bin/env bash
# 项目检查命令的统一入口（Studio 卡片的准出门禁读它）。
#
# 为什么是一个脚本而不是一长串 && 命令：
#   1) 每张卡跑在自己的 worktree 里，那里只有该卡自己的 docs 子目录；
#      把「全部检查器」写成 && 链会在别的卡上因文件不存在而假红。
#   2) 平台用 /bin/sh -c 执行配置里的命令串，内联 for/if 会被 shell 解析搞坏。
#   3) 检查器清单会增长，写在一处比改配置可靠。
#
# 语义：已存在的检查器必须真跑并且必须绿；不存在就跳过（不假红）。
#       任何一项真跑失败 -> 退出码非 0。verify_gates 始终必跑。
set -euo pipefail

run() {
  local f="$1"
  if [ ! -f "$f" ]; then
    echo "SKIP $f（本工作树没有，属正常：别的卡只带自己的 docs 子目录）"
    return 0
  fi
  echo "== $f"
  python3 "$f"
}

# 1. 架构门禁（任何分支都必须过）
python3 scripts/verify_gates.py

# 2. 各阶段产物检查器（有则必绿）
run docs/architecture-3.0/f2-reuse-audit/verify/f2_inventory_check.py
run docs/architecture-3.0/f3-benchmark/verify/f3_matrix_check.py
run docs/architecture-3.0/f4-third-party-gate/verify/f4_intake_check.py
run docs/architecture-3.0/f4-third-party-gate/verify/f4_acceptance_check.py
run docs/architecture-3.0/f4-third-party-gate/verify/f4_qa_probe.py
run scripts/f3_f4_closure_check.py
run scripts/tests/test_f3_f4_closure_check.py

# 3. 文档自带的变异负控脚本（存在就跑，验检查器有判别力）
#
# negctl_c6.sh 必须带变体名：无参时落到 case 的 *) 分支，打印「未知变体：」并 exit 2。
# 曾经这里无参调用，导致这条准出门禁在任何分支上恒红（main 也一样），
# 于是「门禁红」失去了信息量——真正的红也被当成这条已知红忽略掉。
# 现在逐变体显式跑，每个都必须 NEGCTRL_DISCRIMINATES（rc=0）。
#
# 用 -f 而不是 -x：第 46 行是 `bash "$NEGCTL_C6"`，bash 调用不需要 exec 位。
# 用 -x 会引入一条静默假绿路径——exec 位一丢，整段负控被跳过、门禁照样打
# QUALITY_OK（与 F1 报告 D-5「静默跳过 → CI 真空绿」同类）。同脚本 run() 用 -f。
NEGCTL_C6=docs/architecture-3.0/f2-reuse-audit/verify/negctl_c6.sh
if [ -f "$NEGCTL_C6" ]; then
  for variant in start-out-of-range line-out-of-range file-missing start-gt-end cross-doc; do
    echo "== $NEGCTL_C6 $variant"
    bash "$NEGCTL_C6" "$variant"
  done
fi

echo "QUALITY_OK"
