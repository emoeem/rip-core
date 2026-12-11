#!/usr/bin/env bash
# 独立包「解包后自足」校验（E10 C2）。
#
# 为什么需要它：C2 原来记的是「4 个包能 `cargo build --manifest-path` 编译」——
# 那只能证明它们在**仓库里**能编译。真正的判据是：把目录单独拷出去，还能不能构建。
# 这两个问题在 workspace 里长得一模一样，所以必须离开仓库测。
#
# 判据（本脚本执行的口径）：
#   包目录 + Cargo.lock + vendor 源（软链）  →  cargo build --offline 必须成功
#
# 为什么带 vendor：这些包依赖 crates.io 上的第三方 crate。本仓库全量 vendor 了依赖
# 并配置 `[source.crates-io] replace-with = vendored-sources`。不带 vendor 时
# `--offline` 会去下载 .crate 包而失败——那说明的是"没有依赖来源"，不是"包不自足"。
# 两种失效要分清：缺**源码资源**（include_str! 指到包外）是包自己的问题；缺**依赖
# 来源**是分发方式的问题。本脚本只对前者判红，对后者按 vendor 补齐后再判。
#
# 不做什么：不联网、不改仓库、不跑测试（构建自足 ≠ 测试通过，两件事分开记）。
set -uo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${REPO}"

PKGS=("retrieval-fusion" "tool-state-machine" "report-contract" "runner-contracts")
PASS=0; FAIL=0
ck() { if [[ "$2" == "$3" ]]; then PASS=$((PASS+1)); echo "[PASS] $1"; else FAIL=$((FAIL+1)); echo "[FAIL] $1 (期望=$2 实际=$3)"; fi; }

TMP="$(mktemp -d /tmp/rip-standalone.XXXXXX)"
trap 'rm -rf "${TMP}"' EXIT

for pkg in "${PKGS[@]}"; do
  src="crates/${pkg}"
  [[ -d "${src}" ]] || { FAIL=$((FAIL+1)); echo "[FAIL] 缺少 ${src}"; continue; }
  dst="${TMP}/${pkg}"
  cp -r "${src}" "${dst}"
  # 仓库里可能带 target/（构建缓存），拷出去会把"能不能构建"变成"有没有缓存"。
  if [[ -d "${dst}/target" ]]; then find "${dst}" -maxdepth 1 -name target -type d -exec rm -r {} +; fi
  # 锁文件：没有它，--offline 会尝试解析"最新版本"。
  cp Cargo.lock "${dst}/Cargo.lock"
  # 依赖来源：软链 vendor（不复制 464MB）。
  ln -s "${REPO}/vendor" "${dst}/vendor"
  mkdir -p "${dst}/.cargo"
  cat > "${dst}/.cargo/config.toml" <<'CFG'
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "vendor"
CFG

  out="$( cd "${dst}" && timeout 600 cargo build --offline -q 2>&1 )"
  rc=$?
  if [[ $rc -eq 0 ]]; then
    ck "${pkg} 解包后独立构建（包+锁+vendor）" "0" "0"
  else
    echo "$out" | tail -6
    ck "${pkg} 解包后独立构建（包+锁+vendor）" "0" "$rc"
  fi
done

echo "== 汇总: PASS=${PASS} FAIL=${FAIL}"
[[ ${FAIL} -eq 0 ]]
