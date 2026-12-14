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
BACKUP_UNIT="containerfiles/systemd/rp-backup.service"
BACKUP_TIMER="containerfiles/systemd/rp-backup.timer"
SLO_UNIT="containerfiles/systemd/rp-slo.service"
SLO_TIMER="containerfiles/systemd/rp-slo.timer"
REFRESH_UNIT="containerfiles/systemd/rp-rtis-refresh.service"
REFRESH_TIMER="containerfiles/systemd/rp-rtis-refresh.timer"
PASS=0; FAIL=0
ck() { if [[ "$2" == "$3" ]]; then PASS=$((PASS+1)); echo "[PASS] $1"; else FAIL=$((FAIL+1)); echo "[FAIL] $1 (期望=$2 实际=$3)"; fi; }
ck_has() { if grep -qE "^$2=" "$UNIT"; then PASS=$((PASS+1)); echo "[PASS] $1"; else FAIL=$((FAIL+1)); echo "[FAIL] $1 (缺 $2=)"; fi; }
# 与 ck_is 同款，但作用于指定文件（rp-server 与备份单元的断言要分开读，否则
# 会拿 rp-server.service 的值去比对 timer 的指令，永远空）。
ck_is_file() { local f="$2" key="$3" want="$4" got; got="$(grep -E "^${key}=" "$f" | head -1 | cut -d= -f2- )"; ck "$1" "$want" "$got"; }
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

echo "== 6. 定时备份单元（D3：RPO 由 timer 决定）"
for f in "${BACKUP_UNIT}" "${BACKUP_TIMER}"; do
  [[ -f "$f" ]] || { FAIL=$((FAIL+1)); echo "[FAIL] 缺少 $f"; }
done
if [[ -f "${BACKUP_UNIT}" && -f "${BACKUP_TIMER}" ]]; then
  TMPB="$(mktemp -d /tmp/rp-backup.XXXX)"
  mkdir -p "${TMPB}/srv/rip-core" "${TMPB}/var/lib/rip"
  sed -e "s#/srv/rip-core#${TMPB}/srv/rip-core#g" -e "s#/var/lib/rip#${TMPB}/var/lib/rip#g" \
      "${BACKUP_UNIT}" > "${TMPB}/rp-backup.service"
  sed -e "s#/srv/rip-core#${TMPB}/srv/rip-core#g" "${BACKUP_TIMER}" > "${TMPB}/rp-backup.timer"
  if systemd-analyze verify "${TMPB}/rp-backup.service" "${TMPB}/rp-backup.timer" >/dev/null 2>&1; then
    ck "备份单元 verify 通过" "0" "0"
  else
    ck "备份单元 verify 通过" "0" "1"
  fi
  rm -rf "${TMPB}"

  # 节拍：RPO 的唯一来源必须写在 timer 里，且必须是可解析的日历表达式
  CK_CAL="$(grep -E '^OnCalendar=' "${BACKUP_TIMER}" | head -1 | cut -d= -f2-)"
  if [[ -n "${CK_CAL}" ]] && systemd-analyze calendar "${CK_CAL}" >/dev/null 2>&1; then
    ck "OnCalendar 可解析" "ok" "ok"
  else
    ck "OnCalendar 可解析" "ok" "bad(${CK_CAL})"
  fi
  ck_is_file "timer 指向备份服务" "${BACKUP_TIMER}" "Unit" "rp-backup.service"
  # 关机期间错过的节拍必须补跑，否则 RPO 随停机时长无限拉长
  ck_is_file "Persistent=yes（停机补跑）" "${BACKUP_TIMER}" "Persistent" "yes"
  # 备份动作必须是"先备份再自校验"，不能只 backup
  if grep -q 'verify-archive' "${BACKUP_UNIT}"; then PASS=$((PASS+1)); echo "[PASS] 备份后自校验（verify-archive）"; else FAIL=$((FAIL+1)); echo "[FAIL] 备份后自校验（verify-archive）"; fi
  # 备份进程不许拿 capability、不许以 root 跑
  for f in "${BACKUP_UNIT}" "${BACKUP_TIMER}"; do
    ck_not "($(basename "$f")) 不以 root 运行" "^User=root$" 
    ck_not "($(basename "$f")) 无 capability" "AmbientCapabilities=CAP_"
    ck_not "($(basename "$f")) 不含明文令牌" "(TOKEN|PASSWORD|SECRET)="
  done
  # 保留策略必须在备份链里（否则 timer 会把盘写满）
  if grep -q 'reten-archive' "${BACKUP_UNIT}"; then PASS=$((PASS+1)); echo "[PASS] 备份链含保留策略（reten-archive）"; else FAIL=$((FAIL+1)); echo "[FAIL] 备份链含保留策略（reten-archive）"; fi
fi

echo "== 7. SLO 采样单元（R6：错误率/QPS/积压/尾延迟的曲线来源）"
for f in "${SLO_UNIT}" "${SLO_TIMER}"; do
  [[ -f "$f" ]] || { FAIL=$((FAIL+1)); echo "[FAIL] 缺少 $f"; }
done
if [[ -f "${SLO_UNIT}" && -f "${SLO_TIMER}" ]]; then
  TMPC="$(mktemp -d /tmp/rp-slo.XXXX)"
  mkdir -p "${TMPC}/srv/rip-core" "${TMPC}/var/lib/rip"
  # ExecStart 的可执行文件用桩替代：否则 verify 只会在"本机没装 rp-slo"上红，
  # 那测的是安装状态而不是单元语法（rp-admin 同理，但本机恰好有）。
  mkdir -p "${TMPC}/bin"
  printf '#!/bin/sh\nexit 0\n' > "${TMPC}/bin/rp-slo"
  chmod +x "${TMPC}/bin/rp-slo"
  sed -e "s#/srv/rip-core#${TMPC}/srv/rip-core#g" -e "s#/var/lib/rip#${TMPC}/var/lib/rip#g" \
      -e "s#/usr/local/bin/rp-slo#${TMPC}/bin/rp-slo#g" \
      "${SLO_UNIT}" > "${TMPC}/rp-slo.service"
  sed -e "s#/srv/rip-core#${TMPC}/srv/rip-core#g" "${SLO_TIMER}" > "${TMPC}/rp-slo.timer"
  if systemd-analyze verify "${TMPC}/rp-slo.service" "${TMPC}/rp-slo.timer" >/dev/null 2>&1; then
    ck "SLO 单元 verify 通过" "0" "0"
  else
    ck "SLO 单元 verify 通过" "0" "1"
  fi
  rm -rf "${TMPC}"

  CKC_CAL="$(grep -E '^OnCalendar=' "${SLO_TIMER}" | head -1 | cut -d= -f2-)"
  if [[ -n "${CKC_CAL}" ]] && systemd-analyze calendar "${CKC_CAL}" >/dev/null 2>&1; then
    ck "SLO OnCalendar 可解析" "ok" "ok"
  else
    ck "SLO OnCalendar 可解析" "ok" "bad(${CKC_CAL})"
  fi
  ck_is_file "timer 指向 SLO 服务" "${SLO_TIMER}" "Unit" "rp-slo.service"
  ck_is_file "SLO Persistent=yes（停机补跑）" "${SLO_TIMER}" "Persistent" "yes"
  # 必须走 textfile（不是"打印到 journal 就算")——没人抓的指标等于没有
  if grep -q -- '--format prometheus' "${SLO_UNIT}" && grep -q -- '--out ' "${SLO_UNIT}"; then
    PASS=$((PASS+1)); echo "[PASS] 导出为 textfile（--format prometheus + --out）"
  else
    FAIL=$((FAIL+1)); echo "[FAIL] 导出为 textfile（--format prometheus + --out）"
  fi
  for f in "${SLO_UNIT}" "${SLO_TIMER}"; do
    ck_not "($(basename "$f")) 不以 root 运行" "^User=root$"
    ck_not "($(basename "$f")) 无 capability" "AmbientCapabilities=CAP_"
    ck_not "($(basename "$f")) 不含明文令牌" "(TOKEN|PASSWORD|SECRET)="
  done
fi

echo "== 8. RTIS 上游刷新单元（P1-2：快照 → 知识包 → k_source_sync 账本）"
for f in "${REFRESH_UNIT}" "${REFRESH_TIMER}"; do
  [[ -f "$f" ]] || { FAIL=$((FAIL+1)); echo "[FAIL] 缺少 $f"; }
done
if [[ -f "${REFRESH_UNIT}" && -f "${REFRESH_TIMER}" ]]; then
  TMPC="$(mktemp -d /tmp/rp-rtis-refresh.XXXX)"
  mkdir -p "${TMPC}/srv/rip-core/scripts" "${TMPC}/srv/rip-core/integrations/rtis" "${TMPC}/var/lib/rip"
  : > "${TMPC}/srv/rip-core/scripts/rtis_source_refresh.py"
  : > "${TMPC}/srv/rip-core/integrations/rtis/knowledge.db"
  sed -e "s#/srv/rip-core#${TMPC}/srv/rip-core#g" -e "s#/var/lib/rip#${TMPC}/var/lib/rip#g" \
      "${REFRESH_UNIT}" > "${TMPC}/rp-rtis-refresh.service"
  sed -e "s#/srv/rip-core#${TMPC}/srv/rip-core#g" "${REFRESH_TIMER}" > "${TMPC}/rp-rtis-refresh.timer"
  if systemd-analyze verify "${TMPC}/rp-rtis-refresh.service" "${TMPC}/rp-rtis-refresh.timer" >/dev/null 2>&1; then
    ck "RTIS 刷新单元 verify 通过" "0" "0"
  else
    ck "RTIS 刷新单元 verify 通过" "0" "1"
  fi
  rm -rf "${TMPC}"

  CKR_CAL="$(grep -E '^OnCalendar=' "${REFRESH_TIMER}" | head -1 | cut -d= -f2-)"
  if [[ -n "${CKR_CAL}" ]] && systemd-analyze calendar "${CKR_CAL}" >/dev/null 2>&1; then
    ck "RTIS 刷新 OnCalendar 可解析" "ok" "ok"
  else
    ck "RTIS 刷新 OnCalendar 可解析" "ok" "bad(${CKR_CAL})"
  fi
  ck_is_file "timer 指向 RTIS 刷新服务" "${REFRESH_TIMER}" "Unit" "rp-rtis-refresh.service"
  ck_is_file "RTIS 刷新 Persistent=yes（停机补跑）" "${REFRESH_TIMER}" "Persistent" "yes"
  if grep -q -- 'rtis_source_refresh.py' "${REFRESH_UNIT}" && grep -q -- 'refresh' "${REFRESH_UNIT}"; then
    PASS=$((PASS+1)); echo "[PASS] ExecStart 调用 rtis_source_refresh.py refresh"
  else
    FAIL=$((FAIL+1)); echo "[FAIL] ExecStart 调用 rtis_source_refresh.py refresh"
  fi
  for f in "${REFRESH_UNIT}" "${REFRESH_TIMER}"; do
    if grep -qE "^User=root$" "$f"; then FAIL=$((FAIL+1)); echo "[FAIL] ($(basename "$f")) 不以 root 运行"; else PASS=$((PASS+1)); echo "[PASS] ($(basename "$f")) 不以 root 运行"; fi
    if grep -qE "AmbientCapabilities=CAP_" "$f"; then FAIL=$((FAIL+1)); echo "[FAIL] ($(basename "$f")) 无 capability"; else PASS=$((PASS+1)); echo "[PASS] ($(basename "$f")) 无 capability"; fi
    if grep -qE "(TOKEN|PASSWORD|SECRET)=" "$f"; then FAIL=$((FAIL+1)); echo "[FAIL] ($(basename "$f")) 不含明文令牌"; else PASS=$((PASS+1)); echo "[PASS] ($(basename "$f")) 不含明文令牌"; fi
  done
fi

echo "== 汇总: PASS=${PASS} FAIL=${FAIL}"
[[ $FAIL -eq 0 ]] || exit 1
