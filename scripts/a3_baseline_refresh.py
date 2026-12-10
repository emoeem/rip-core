#!/usr/bin/env python3
"""a3 基线快照重算器：内核源码基线 与 内核清单基线。

为什么要有这个脚本：`crates/registry-plane/tests/kernel_zero_touch.rs` 拿两份快照做
机器判据（「新增注册项不改内核实现 / 不改既有清单」），但快照此前是手写维护的，
2026-12-05 与 2026-12-10 两次过期都靠人肉 diff 才发现。手工重算容易漏文件、漏
note 里的理由，本脚本把「取 HEAD 的 blob → 排序 → 写回 → 落理由」变成一条命令。

判据仍然按提交内容算（`git ls-tree -r HEAD`），不看工作区：这样合并之后判据依旧
成立，也不会把别人正在改的环境 WIP 算成违规。

用法：

    # 只看漂移，不写盘
    python3 scripts/a3_baseline_refresh.py --check

    # 重算源码基线（改了内核 src 并已在 PR 说明里写清理由时）
    python3 scripts/a3_baseline_refresh.py --src --note "2026-12-10 重算：<提交清单与理由>"

    # 重算清单基线（改了既有 manifest 条目时）
    python3 scripts/a3_baseline_refresh.py --manifests --note "..."

    # 两份一起
    python3 scripts/a3_baseline_refresh.py --all --note "..."

不给 --note 时脚本会拒绝写盘：note 是这份快照唯一的「为什么变了」记录，缺了它，
下次再看快照就只剩一堆哈希。
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent

SRC_BASELINE = REPO_ROOT / "docs/architecture-3.0/audit-f3/kernel-src-baseline.json"
MANIFEST_BASELINE = REPO_ROOT / "docs/architecture-3.0/audit-f3/kernel-manifest-baseline.json"


def git_ls_tree(dirs: list[str]) -> dict[str, str]:
    """返回 {path: blob_sha}，只取 HEAD 里存在的文件。"""
    out = subprocess.run(
        ["git", "ls-tree", "-r", "HEAD", "--", *dirs],
        cwd=REPO_ROOT, capture_output=True, text=True, check=True,
    ).stdout
    files: dict[str, str] = {}
    for line in out.splitlines():
        meta, path = line.split("\t", 1)
        files[path] = meta.split()[2]
    return files


def load(path: Path) -> dict:
    return json.loads(path.read_text(encoding="utf-8"))


def drift(old: dict[str, str], new: dict[str, str]) -> list[str]:
    lines = []
    for p in sorted(set(old) | set(new)):
        a, b = old.get(p), new.get(p)
        if a == b:
            continue
        tag = "M" if a and b else ("D" if a else "A")
        lines.append(f"  {tag} {p}")
    return lines


def rebuild(kind: str, note: str, write: bool) -> int:
    if kind == "src":
        base_path, dirs = SRC_BASELINE, load(SRC_BASELINE)["kernelCrates"]
        keep_rs_only = True
    else:
        base_path, dirs = MANIFEST_BASELINE, load(MANIFEST_BASELINE)["dirs"]
        keep_rs_only = False

    base = load(base_path)
    actual = git_ls_tree(dirs)
    if keep_rs_only:
        actual = {p: s for p, s in actual.items() if p.endswith(".rs")}

    changed = drift(base["files"], actual)
    if not changed:
        print(f"[{kind}] 快照与 HEAD 一致，无需重算")
        return 0

    print(f"[{kind}] 漂移 {len(changed)} 项：")
    for line in changed:
        print(line)

    if not write:
        print(f"[{kind}] --check 模式，未写盘")
        return 1

    if not note:
        print(f"[{kind}] 拒绝写盘：请用 --note 写明变更理由（提交哈希 + 一句话）", file=sys.stderr)
        return 2

    payload = {"note": note}
    if keep_rs_only:
        payload["kernelCrates"] = dirs
    else:
        payload["dirs"] = dirs
    payload["files"] = dict(sorted(actual.items()))
    base_path.write_text(json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"[{kind}] 已写回 {base_path.relative_to(REPO_ROOT)}（{len(actual)} 个文件）")
    return 0


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="a3 基线快照重算（内核源码 / 内核清单）")
    ap.add_argument("--src", action="store_true", help="重算内核源码基线")
    ap.add_argument("--manifests", action="store_true", help="重算内核清单基线")
    ap.add_argument("--all", action="store_true", help="两份都重算")
    ap.add_argument("--check", action="store_true", help="只报漂移，不写盘")
    ap.add_argument("--note", default="", help="写进快照 note 的变更理由（写盘时必填）")
    args = ap.parse_args(argv)

    kinds: list[str] = []
    if args.all:
        kinds = ["src", "manifests"]
    else:
        if args.src:
            kinds.append("src")
        if args.manifests:
            kinds.append("manifests")
    if not kinds:
        ap.print_help()
        return 2

    rc = 0
    for kind in kinds:
        rc |= rebuild(kind, args.note, write=not args.check)
    return rc


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
