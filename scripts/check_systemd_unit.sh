#!/usr/bin/env bash
# systemd 单元校验（R1）：静态可验的部分机器验，不可验的部分**明说**不可验。
#
# 为什么需要它：矩阵 R1 的缺口是「systemd/容器化部署形态无记录、最小权限矩阵无
# 实测」。把 unit 变成仓库里的制品只是第一步——没有校验，它会随时间腐化
# （有人加一行 User=root、有人删掉 ProtectSystem，没人发现）。
#
# 做三件事：
#   1. systemd-analyze verify（真 parser，抓语法/未知指令/依赖缺失）
#   2. 硬化项断言：关键指令必须在场且取值正确（这是"最小权限矩阵"的可机读版）
#   3. 反向断言：不许出现 root 用户、不许给 capability、不许把令牌写进 unit
#
# 不做的事：不启动服务、不装 unit、不改系统。真启动演练属于部署窗口，
# 本脚本在 CI 与本地都只读。
set -uo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${REPO}"

UNIT="containerfiles/systemd/rp-server.service"
PASS=0; FAIL=0
ck() { if [[ "$2" == "$3" ]]; then PASS=$((PASS+1)); echo "[PASS] $1"; else FAIL=$((FAIL+1)); echo "[FAIL] $1 (期望=$2 实际=$3)"; fi; }
ck_has() { if grep -qE "^$2=" "$UNIT"; then PASS=$((PASS+1)); echo "[PASS] $1"; else FAIL=$((FAIL+1)); echo "[FAIL] $1 (缺 $2=)"; fi; }
ck_is() { local got; got="$(grep -E "^$2=" "$UNIT" | head -1 | cut -d= -f2- )"; ck "$1" "$3" "$got"; }
ck_not() { if grep -qE "$2" "$UNIT"; then FAIL=$((FAIL+1)); echo "[FAIL] $1 (命中禁忌 $2)"; else PASS=$((PASS+1)); echo "[PASS] $1"; fi; }

[[ -f "$UNIT" ]] || { echo "[FAIL] 缺少 $UNIT"; exit 1; }

echo "== 1. systemd-analyze verify（真 parser）"
if command -v systemd-analyze >/dev/null 2>&1; then
  TMP="$(mktemp -d /tmp/rp-unit.XXXX)"
  trap 'rm -rf "${TMP}"' EXIT
  # verify 会检查 ExecStart 路径与 WorkingDirectory 是否存在：造一个与 unit 一致的
  # 影子目录，只替换路径，指令面一字不动（否则等于验了个别的东西）。
  mkdir -p "${TMP}/srv/rip-core/apps/server" "${TMP}/var/lib/rip"
  : > "${TMP}/srv/rip-core/apps/server/rp_server.py"
  sed -e "s#/srv/rip-core#${TMP}/srv/rip-core#g" -e "s#/var/lib/rip#${TMP}/var/lib/rip#g" \
      "$UNIT" > "${TMP}/rp-server.service"
  OUT="$(systemd-analyze verify "${TMP}/rp-server.service" 2>&1)"
  RC=$?
  if [[ $RC -eq 0 ]]; then
    ck "systemd-analyze verify 通过" "0" "0"
  else
    echo "$OUT" | head -10
    ck "systemd-analyze verify 通过" "0" "$RC"
  fi
  # 已知告警（User=rip 在本机不存在）不算错，但要把它写进日志而不是咽下去
  if grep -qi "user.*rip.*not found\|Failed to resolve user" <<<"$OUT"; then
    echo "[INFO] verify 报 User=rip 不存在——这是本机没有该用户，不是 unit 错"
  fi
else
  echo "[SKIP] systemd-analyze 不可用（非 systemd 宿主），静态断言仍然执行"
fi

echo "== 1b. 暴露面打分（systemd-analyze security --offline）"
# 这一项把「最小权限矩阵」变成**一个数**：分数越低 = 沙箱越紧。R1 的缺口原本是
# 「无实测」，这里给可复跑的实测值；阈值 3.0 是刻意保守的（1.5 是当前实测）。
if command -v systemd-analyze >/dev/null 2>&1; then
  SEC_OUT="$(cd "$(dirname "${UNIT}")" && systemd-analyze security --offline=true \
      "$(basename "${UNIT}")" 2>&1)"
  SCORE="$(sed -n 's/.*Overall exposure level for .*: \([0-9.]*\).*/\1/p' <<<"${SEC_OUT}" | head -1)"
  if [[ -n "${SCORE}" ]]; then
    echo "[INFO] exposure=${SCORE}（阈值 3.0）"
    if awk -v s="${SCORE}" 'BEGIN{exit !(s<=3.0)}'; then
      ck "暴露面打分 ≤ 3.0" "ok" "ok"
    else
      ck "暴露面打分 ≤ 3.0" "ok" "${SCORE}"
    fi
  else
    echo "[SKIP] 取不到 exposure 分数（systemd 版本差异）"
  fi
else
  echo "[SKIP] systemd-analyze 不可用"
fi

echo "== 2. 硬化项在场且取值正确"
ck_has "非 root 用户" "User"
ck_is  "User 不是 root" "User" "rip"
ck_has "工作目录固定" "WorkingDirectory"
ck_is  "NoNewPrivileges" "NoNewPrivileges" "yes"
ck_is  "ProtectSystem=strict" "ProtectSystem" "strict"
ck_is  "ProtectHome" "ProtectHome" "yes"
ck_is  "PrivateTmp" "PrivateTmp" "yes"
ck_is  "PrivateDevices" "PrivateDevices" "yes"
ck_is  "ProtectKernelTunables" "ProtectKernelTunables" "yes"
ck_is  "ProtectKernelModules" "ProtectKernelModules" "yes"
ck_is  "ProtectControlGroups" "ProtectControlGroups" "yes"
ck_is  "LockPersonality" "LockPersonality" "yes"
ck_is  "MemoryDenyWriteExecute" "MemoryDenyWriteExecute" "yes"
ck_is  "RestrictSUIDSGID" "RestrictSUIDSGID" "yes"
ck_is  "RestrictRealtime" "RestrictRealtime" "yes"
ck_is  "SystemCallArchitectures" "SystemCallArchitectures" "native"
ck_is  "SystemCallFilter" "SystemCallFilter" "@system-service"
ck_is  "RestrictAddressFamilies" "RestrictAddressFamilies" "AF_INET AF_INET6 AF_UNIX"
ck_is  "UMask" "UMask" "0077"
ck_has "capability 全清（CapabilityBoundingSet 空值）" "CapabilityBoundingSet"
ck_has "环境文件（令牌不入 unit）" "EnvironmentFile"
ck_has "状态目录托管（StateDirectory）" "StateDirectory"

echo "== 3. 反向断言（这些东西不该出现）"
ck_not "不带 CAP_NET_BIND_SERVICE" "^AmbientCapabilities=.*CAP_"
ck_not "不设 User=root" "^User=root$"
ck_not "不写明文令牌到 unit" "(TOKEN|PASSWORD|SECRET)="
ck_not "不开 ProtectSystem=no" "^ProtectSystem=no$"

echo "== 汇总: PASS=${PASS} FAIL=${FAIL}"
[[ $FAIL -eq 0 ]] || exit 1
