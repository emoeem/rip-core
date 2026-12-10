#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""kernel / domain / app 三分依赖方向检查器。

与 scripts/arch_dep_check.py 的分工：
  * arch_dep_check.py 查的是**五层架构分层**（L0 到 L4），数据权威是
    docs/architecture-3.0/audit-f4/layers.json。
  * 本脚本查的是**三档模块归属**（kernel 可复用内核 / domain 本仓业务 / app 对外出口），
    数据权威是 scripts/three_way_baseline.json。

两者回答不同的问题。一个 crate 可以同时是「分层 L2」与「三档 domain」，不冲突。
本脚本存在的理由：分层表允许 L4 依赖 L4（同层签约即可），因此 domain 包之间的
互相引用在分层视角下是合法的；但从「摘掉一条产品线，内核还能不能编译」这个
角度看，必须单独有一条规则管住 kernel 与 domain 的边界。

规则（编号即输出里的 code）：

    T1 TIER-UNKNOWN       出现三档表里没有的包：没登记就等于没有约束。
    T2 KERNEL-DEP-DOMAIN  kernel 档依赖 domain 档（正常依赖边）。这是本文档的核心红线：
                          摘掉业务领域包时内核必须还能编译。
    T3 DOMAIN-DEP-APP     domain 档依赖 app 档（app 是最外层出口，不许被反向依赖）。
    T4 KERNEL-DEP-APP     kernel 档依赖 app 档。
    T5 VOCAB-CEILING      kernel 档 crate 的 RIP 专有词汇命中数超过登记上限。
    T6 VOCAB-STALE        登记了上限但实测归零：必须删掉该条，否则基线变成永久豁免。
    T7 PY-TIER-DIR        Python 侧 kernel 档模块依赖 domain 档模块（同 T2 口径）。

口径：
  * 只判 kind=normal 的依赖边。dev/build 边沿用 F1 04 §2.2 定案不判方向，
    但会在输出的 dev_edges 里登记，供人工复核。
  * 依赖声明支持 path=、{ workspace = true }、改名依赖 package=，
    与 Cargo 的实际解析结果一致（直接读 cargo metadata，不自己解析 TOML）。
  * 词汇统计只数非注释行，并跳过 #[cfg(test)] 之后的内容；与
    docs/RIP-CORE-EXTRACTION.md 1.4 的工时口径同源，但那里含注释，这里不含，
    因此本脚本的数一定小于等于那份文档的表值。

用法：
    python3 scripts/arch_three_way_check.py             # 人读，退出码 0/1
    python3 scripts/arch_three_way_check.py --json      # 机器读
    python3 scripts/arch_three_way_check.py --root DIR  # 换仓库根（负控用）

退出码：0 = 通过；1 = 判定失败；2 = 数据或环境错误。
"""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
BASELINE = "scripts/three_way_baseline.json"

TIER_KERNEL = "kernel"
TIER_DOMAIN = "domain"
TIER_APP = "app"
TIERS = (TIER_KERNEL, TIER_DOMAIN, TIER_APP)


class Fail(Exception):
    """数据或环境错误，对应退出码 2。"""


def load_baseline(root: Path) -> dict:
    p = root / BASELINE
    if not p.is_file():
        raise Fail(f"三分基线缺失: {p}")
    try:
        data = json.loads(p.read_text(encoding="utf-8"))
    except json.JSONDecodeError as e:
        raise Fail(f"三分基线 JSON 非法: {p}: {e}")
    if not isinstance(data.get("tiers"), dict):
        raise Fail(f"三分基线缺 tiers: {p}")
    for name, meta in data["tiers"].items():
        if meta.get("tier") not in TIERS:
            raise Fail(f"三分基线里 {name} 的 tier 非法: {meta.get('tier')!r}")
    return data


def cargo_edges(root: Path) -> tuple[list[dict], list[dict]]:
    """返回 (normal 边, dev/build 边)，只保留工作区内部边。"""
    try:
        out = subprocess.run(
            ["cargo", "metadata", "--offline", "--format-version", "1"],
            cwd=root,
            capture_output=True,
            text=True,
            timeout=180,
        )
    except (OSError, subprocess.SubprocessError) as e:
        raise Fail(f"cargo metadata 调用失败: {e}")
    if out.returncode != 0:
        raise Fail(f"cargo metadata 退出码 {out.returncode}: {out.stderr[:400]}")
    try:
        meta = json.loads(out.stdout)
    except json.JSONDecodeError as e:
        raise Fail(f"cargo metadata 输出非法 JSON: {e}")

    members = set(meta["workspace_members"])
    internal = {p["name"] for p in meta["packages"] if p["id"] in members}
    normal: list[dict] = []
    other: list[dict] = []
    for pkg in sorted(meta["packages"], key=lambda p: p["name"]):
        if pkg["id"] not in members:
            continue
        for dep in pkg["dependencies"]:
            if dep["name"] not in internal:
                continue
            edge = {
                "from": pkg["name"],
                "to": dep["name"],
                "kind": dep["kind"] or "normal",
                "optional": bool(dep.get("optional")),
            }
            (normal if edge["kind"] == "normal" else other).append(edge)
    return normal, other


COMMENT_PREFIX = ("//", "/*", "*", "*/", "#")


def vocab_hits(src_dir: Path, rgx: re.Pattern[str]) -> int:
    if not src_dir.is_dir():
        return 0
    total = 0
    for f in sorted(src_dir.rglob("*.rs")):
        try:
            text = f.read_text(encoding="utf-8", errors="ignore")
        except OSError:
            continue
        in_test = False
        for line in text.splitlines():
            if "#[cfg(test)]" in line:
                in_test = True
            if in_test:
                continue
            stripped = line.strip()
            if not stripped or stripped.startswith(COMMENT_PREFIX):
                continue
            if rgx.search(line):
                total += 1
    return total


def check(root: Path) -> dict:
    base = load_baseline(root)
    tiers = {k: v["tier"] for k, v in base["tiers"].items()}
    ceilings = base.get("vocabCeiling", {}).get("crates", {}) or {}
    rgx = re.compile(
        base.get("vocabCeiling", {}).get("regex", r"rtis|red.?team|红队|pentest|vuln|wsw"),
        re.I,
    )

    normal, other = cargo_edges(root)
    violations: list[dict] = []
    judged = 0

    for edge in normal:
        a, b = edge["from"], edge["to"]
        if a not in tiers:
            violations.append(
                {"code": "T1", "edge": f"{a} -> {b}", "detail": f"{a} 未登记三档"}
            )
            continue
        if b not in tiers:
            violations.append(
                {"code": "T1", "edge": f"{a} -> {b}", "detail": f"{b} 未登记三档"}
            )
            continue
        judged += 1
        pair = (tiers[a], tiers[b])
        if pair == (TIER_KERNEL, TIER_DOMAIN):
            violations.append(
                {
                    "code": "T2",
                    "edge": f"{a} -> {b}",
                    "detail": "kernel 档依赖 domain 档：摘掉业务领域包后内核编不过",
                }
            )
        elif pair == (TIER_DOMAIN, TIER_APP):
            violations.append(
                {"code": "T3", "edge": f"{a} -> {b}", "detail": "domain 档依赖 app 档"}
            )
        elif pair == (TIER_KERNEL, TIER_APP):
            violations.append(
                {"code": "T4", "edge": f"{a} -> {b}", "detail": "kernel 档依赖 app 档"}
            )

    vocab: dict[str, dict] = {}
    for name, tier in sorted(tiers.items()):
        if tier != TIER_KERNEL:
            continue
        manifest = root / "crates" / name / "Cargo.toml"
        if not manifest.is_file():
            continue
        hits = vocab_hits(root / "crates" / name / "src", rgx)
        ceiling = ceilings.get(name)
        vocab[name] = {"hits": hits, "ceiling": ceiling}
        if ceiling is None and hits > 0:
            violations.append(
                {
                    "code": "T5",
                    "edge": name,
                    "detail": f"kernel 档有新词汇命中 {hits} 行但未登记上限",
                }
            )
        elif ceiling is not None and hits > ceiling:
            violations.append(
                {
                    "code": "T5",
                    "edge": name,
                    "detail": f"命中 {hits} 行超过登记上限 {ceiling}",
                }
            )
        elif ceiling is not None and hits == 0:
            violations.append(
                {
                    "code": "T6",
                    "edge": name,
                    "detail": "登记上限为 "
                    f"{ceiling} 但实测归零：删掉这条，别让基线变成永久豁免",
                }
            )

    py_violations = check_python(root, base)
    violations.extend(py_violations)

    return {
        "judged_edges": judged,
        "dev_edges": [f"{e['from']} -> {e['to']} ({e['kind']})" for e in other],
        "vocab": vocab,
        "violations": violations,
        "tier_counts": {
            t: sum(1 for v in tiers.values() if v == t) for t in TIERS
        },
    }


def check_python(root: Path, base: dict) -> list[dict]:
    """Python 侧只做 import 关系判档，规则同 T2。"""
    py_tiers = base.get("pythonTiers", {}) or {}
    module_tier: dict[str, str] = {}
    for rel, meta in py_tiers.items():
        stem = Path(rel).stem
        module_tier[stem] = meta["tier"]

    out: list[dict] = []
    for rel, meta in sorted(py_tiers.items()):
        f = root / rel
        if not f.is_file():
            continue
        try:
            text = f.read_text(encoding="utf-8", errors="ignore")
        except OSError:
            continue
        if meta["tier"] != TIER_KERNEL:
            continue
        for m in re.finditer(r"^\s*(?:from|import)\s+([A-Za-z_][\w]*)", text, re.M):
            mod = m.group(1)
            if mod == Path(rel).stem:
                continue
            if module_tier.get(mod) == TIER_DOMAIN:
                out.append(
                    {
                        "code": "T7",
                        "edge": f"py:{Path(rel).stem} -> py:{mod}",
                        "detail": "Python kernel 档模块依赖 domain 档模块",
                    }
                )
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description="kernel/domain/app 三分依赖方向检查")
    ap.add_argument("--root", default=str(REPO_ROOT), help="仓库根，负控用")
    ap.add_argument("--json", action="store_true", help="输出 JSON")
    args = ap.parse_args()

    root = Path(args.root).resolve()
    try:
        result = check(root)
    except Fail as e:
        print(f"[arch_three_way_check] {e}", file=sys.stderr)
        return 2

    if args.json:
        print(json.dumps(result, ensure_ascii=False, indent=2))
        return 0 if not result["violations"] else 1

    counts = result["tier_counts"]
    print(
        "三档分布: kernel=%d domain=%d app=%d"
        % (counts[TIER_KERNEL], counts[TIER_DOMAIN], counts[TIER_APP])
    )
    print(f"判定依赖边: {result['judged_edges']} 条（normal）")
    print(f"不判定的 dev/build 边: {len(result['dev_edges'])} 条")
    for e in result["dev_edges"]:
        print(f"  [dev] {e}")
    print("词汇命中（kernel 档，非注释生产行）:")
    for name, v in sorted(result["vocab"].items(), key=lambda kv: -kv[1]["hits"]):
        cap = v["ceiling"]
        cap_s = "未登记" if cap is None else str(cap)
        print(f"  {name:24} hits={v['hits']:4} 上限={cap_s}")
    if not result["violations"]:
        print("RESULT: PASS, violations=0")
        return 0
    print(f"RESULT: FAIL, violations={len(result['violations'])}")
    for v in result["violations"]:
        print(f"  [{v['code']}] {v['edge']}: {v['detail']}")
    return 1


if __name__ == "__main__":
    sys.exit(main())
