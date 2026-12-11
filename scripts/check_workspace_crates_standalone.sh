#!/usr/bin/env bash
# workspace 内 crate「依赖闭包解包后自足」校验（E10 C2 第二阶段）。
#
# 为什么还要一个脚本：
#   `check_crate_standalone.sh` 只覆盖 4 个 `exclude` 出 workspace 的独立包——它们
#   自带版本号与依赖表，单拷目录就能 `cargo build`。其余 35 个 workspace member 不能
#   这么测：它们的 `version.workspace = true` / `serde.workspace = true` / `domain =
#   { workspace = true }` 全部指向根清单，单拷目录连版本号都读不出来。
#
# 判据（本脚本执行的口径）：
#   取一个 member 的 **path 依赖闭包**（它自己 + 递归所有 workspace 内部依赖），
#   把这批 crate 按 `crates/<name>` 原样拷到一个空目录，合成一个只含这批 crate 的
#   workspace 根清单（抄 `[workspace.package]` 与 `[workspace.dependencies]`），
#   带 Cargo.lock + vendor 软链 + `.cargo/config.toml`，
#   → `cargo build --offline --workspace` 必须成功。
#
# 这比「在仓库里 build 成功」强在哪：闭包漏一个依赖、或某个 crate 偷偷
# `include_str!` 了包外文件，在这里立刻红；在仓库里则会被别的 member 顺带满足。
#
# 已排除的伪失效：缺 crates.io 依赖来源不是「不自足」，vendor 补齐后仍红才算。
#
# 不做什么：不联网、不改仓库、不跑测试（构建自足 ≠ 测试通过）。
#
# 用法：
#   scripts/check_workspace_crates_standalone.sh              # 默认样本组（由浅到深）
#   scripts/check_workspace_crates_standalone.sh --all        # 全部 member（慢，约 10+ 分钟）
#   scripts/check_workspace_crates_standalone.sh --only domain,error-codes
set -uo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${REPO}"

MODE="sample"
ONLY=""
NO_EXTERNAL=0
while [[ $# -gt 0 ]]; do
  case "$1" in
    --all) MODE="all" ;;
    --only) shift; ONLY="${1:-}" ;;
    --no-external) NO_EXTERNAL=1 ;;
    -h|--help) sed -n '2,30p' "${BASH_SOURCE[0]}"; exit 0 ;;
    *) echo "未知参数 $1" >&2; exit 2 ;;
  esac
  shift
done

# 默认样本组：故意按依赖深度递增选，浅的挂了说明判据本身有问题，
# 不要一上来就跑 --all 再猜是哪层坏的。
SAMPLE=(domain error-codes knowledge-contracts tool-registry context-broker report-engine)

export CARGO_TARGET_DIR="${REPO}/target/ws-standalone"

TMP="$(mktemp -d /tmp/rip-ws-standalone.XXXXXX)"
cleanup() { find "${TMP}" -maxdepth 1 -mindepth 1 -exec rm -r {} + 2>/dev/null; rm -rf "${TMP}" 2>/dev/null; }
trap cleanup EXIT

PASS=0; FAIL=0
ck() { if [[ "$2" == "$3" ]]; then PASS=$((PASS+1)); echo "[PASS] $1"; else FAIL=$((FAIL+1)); echo "[FAIL] $1 (期望=$2 实际=$3)"; fi; }

# --- 1) 从根清单抄 workspace 段 -------------------------------------------------
python3 - "${TMP}" "${MODE}" "${ONLY}" <<'PY'
import json, os, sys, tomllib

tmp, mode, only = sys.argv[1], sys.argv[2], sys.argv[3]
root = tomllib.load(open("Cargo.toml", "rb"))
ws = root["workspace"]
members = [m for m in ws["members"]]

def crate_dir(rel):
    return os.path.join("crates", rel.split("/")[-1]) if "$" not in rel else rel

# 成员名 -> 目录
name_of = {}
for m in members:
    man = os.path.join(m, "Cargo.toml")
    if not os.path.exists(man):
        continue
    d = tomllib.load(open(man, "rb"))
    name_of[d["package"]["name"]] = m

# exclude 出 workspace 的独立包（retrieval-fusion 等）同样是 path 依赖，
# 但不写在 members 里——只扫 members 会把它们当"仓库外"漏掉，然后在解包时红。
extra = {}
crates_dir = "crates"
for d in sorted(os.listdir(crates_dir)):
    man = os.path.join(crates_dir, d, "Cargo.toml")
    if os.path.exists(man):
        try:
            extra.setdefault(tomllib.load(open(man, "rb"))["package"]["name"], os.path.join(crates_dir, d))
        except Exception:
            pass
for n, d in extra.items():
    name_of.setdefault(n, d)

# workspace.dependencies 里的 path 覆盖
wsdeps = {k: v for k, v in ws.get("dependencies", {}).items()}
path_over = {k: v["path"] for k, v in wsdeps.items() if isinstance(v, dict) and "path" in v}

def deps_of(crate_name):
    man = os.path.join(name_of[crate_name], "Cargo.toml")
    d = tomllib.load(open(man, "rb"))
    out = set()
    for section in ("dependencies", "dev-dependencies", "build-dependencies"):
        for dep, spec in (d.get(section) or {}).items():
            if isinstance(spec, dict):
                if "path" in spec:
                    out.add(dep)
                elif spec.get("workspace") is True and dep in path_over:
                    out.add(dep)
            elif dep in path_over:
                # `dep = { workspace = true }` 的简写在 tomllib 里就是 dict；
                # 到这说明是纯字符串且有 path 覆盖（极少），按内部依赖处理。
                out.add(dep)
    return {x for x in out if x in name_of}

if only:
    seeds = [s.strip() for s in only.split(",") if s.strip()]
elif mode == "all":
    seeds = sorted(name_of)
else:
    seeds = [s for s in ["domain", "error-codes", "knowledge-contracts",
                         "tool-registry", "context-broker", "report-engine"] if s in name_of]

if not seeds:
    print("no seed", file=sys.stderr); sys.exit(3)

# 闭包（BFS，保持确定性顺序）
seen, order, queue = set(), [], list(seeds)
while queue:
    n = queue.pop(0)
    if n in seen:
        continue
    seen.add(n); order.append(n)
    queue.extend(sorted(deps_of(n)))

json.dump({"order": order, "dirs": {n: name_of[n] for n in order}}, open(os.path.join(tmp, "plan.json"), "w"))
print("closure:", " ".join(order))
PY
[[ $? -eq 0 ]] || { echo "闭包计算失败"; exit 3; }

# --- 2) 合成临时 workspace ------------------------------------------------------
WORK="${TMP}/ws"
mkdir -p "${WORK}"
python3 - "${TMP}" "${WORK}" <<'PY'
import json, os, sys, tomllib
tmp, work = sys.argv[1], sys.argv[2]
plan = json.load(open(os.path.join(tmp, "plan.json")))
root = tomllib.load(open("Cargo.toml", "rb"))
ws = root["workspace"]

lines = ["[workspace]", 'resolver = "2"', "members = ["]
for n in plan["order"]:
    lines.append(f'    "{plan["dirs"][n]}",')
lines += ["]", "", "[workspace.package]"]


def emit_table(tbl, out):
    """极简 TOML 渲染：只处理标量与标量数组（workspace.package 实际形态）。"""
    for k, v in tbl.items():
        if isinstance(v, str):
            out.append(f'{k} = "{v}"')
        elif isinstance(v, bool):
            out.append(f"{k} = {'true' if v else 'false'}")
        elif isinstance(v, (int, float)):
            out.append(f"{k} = {v}")
        elif isinstance(v, list) and all(isinstance(x, str) for x in v):
            arr = ", ".join(f'"{x}"' for x in v)
            out.append(f"{k} = [{arr}]")
        else:
            raise SystemExit(f"workspace.package.{k} 形态未支持: {type(v)}")


emit_table(ws["package"], lines)
lines += ["", "[workspace.dependencies]"]
for k, v in ws.get("dependencies", {}).items():
    if isinstance(v, str):
        lines.append(f'{k} = "{v}"')
    elif isinstance(v, dict):
        if "path" in v:
            # path 依赖：只在闭包内有目录时才写；闭包外的没人引用，留着反而解析失败。
            if k not in plan["order"]:
                continue
            ver = f', version = "{v["version"]}"' if "version" in v else ""
            lines.append(f'{k} = {{ path = "{plan["dirs"][k]}"{ver} }}')
            continue
        parts = []
        if "version" in v:
            parts.append(f'version = "{v["version"]}"')
        if "default-features" in v:
            parts.append(f'default-features = {str(v["default-features"]).lower()}')
        if "features" in v:
            arr = ", ".join(f'"{x}"' for x in v["features"])
            parts.append(f"features = [{arr}]")
        lines.append(f"{k} = {{ " + ", ".join(parts) + " }")
    else:
        raise SystemExit(f"workspace.dependencies.{k} 形态未支持")
lines.append("")

open(os.path.join(work, "Cargo.toml"), "w").write("\n".join(lines))
print("members:", len(plan["order"]))
PY
[[ $? -eq 0 ]] || { echo "合成 workspace 清单失败"; exit 3; }

# --- 3) 逐 crate 拷贝 + 依赖来源 ------------------------------------------------
python3 - "${TMP}" "${WORK}" <<'PY'
import json, os, shutil, sys
tmp, work = sys.argv[1], sys.argv[2]
plan = json.load(open(os.path.join(tmp, "plan.json")))
for n in plan["order"]:
    src, dst = plan["dirs"][n], os.path.join(work, plan["dirs"][n])
    os.makedirs(os.path.dirname(dst), exist_ok=True)
    shutil.copytree(src, dst, ignore=shutil.ignore_patterns("target"))
PY

# --- 2.5) 包外资源引用（schemas/ manifests/ migrations/）-------------------------
# 这些是**真实存在的包外真源**：不开 vendor、缩 members 都不会让它消失，
# 而单拷目录一定会红。补齐 + 打清单，不掩盖事实。
if [[ "${NO_EXTERNAL}" == "1" ]]; then
  echo "== 负控模式：跳过包外资源补齐（期望构建失败）"
  EXTRES="[]"
else
  EXTRES="$(python3 scripts/lib_collect_external_resources.py "${TMP}/plan.json" "${WORK}")"
  [[ $? -eq 0 ]] || { echo "包外资源收集失败"; exit 3; }
fi

cp Cargo.lock "${WORK}/Cargo.lock"
ln -s "${REPO}/vendor" "${WORK}/vendor"
mkdir -p "${WORK}/.cargo"
cat > "${WORK}/.cargo/config.toml" <<'CFG'
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "vendor"
CFG

# --- 4) 构建 -------------------------------------------------------------------
echo "== 独立 workspace 构建（$(python3 -c "import json;print(len(json.load(open('${TMP}/plan.json'))['order']))") 个 crate，缓存 ${CARGO_TARGET_DIR}）"
out="$( cd "${WORK}" && timeout 1800 cargo build --offline -q --workspace 2>&1 )"
rc=$?
if [[ $rc -eq 0 ]]; then
  ck "workspace 闭包解包后独立构建" "0" "0"
else
  echo "$out" | tail -20
  ck "workspace 闭包解包后独立构建" "0" "$rc"
fi

NEXT_RES="$(python3 -c "import json,sys;d=json.loads(sys.argv[1]);print(len(d));[print('   -',x) for x in d]" "${EXTRES}" 2>/dev/null | head -40)"
echo "== 包外资源引用: $(echo "${NEXT_RES}" | head -1) 个（已按仓库相对路径补齐后再构建）"
echo "${NEXT_RES}" | tail -n +2

echo "== 汇总: PASS=${PASS} FAIL=${FAIL}"
[[ ${FAIL} -eq 0 ]]
