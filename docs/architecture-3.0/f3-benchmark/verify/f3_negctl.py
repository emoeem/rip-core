#!/usr/bin/env python3
"""C11–C14 负控：证明这些断言不是真空绿。

做法：把三处已知缺陷逐一还原，每次都必须让对应检查项变红；
复原后必须回到全绿。全程只改 /tmp 下的副本，不碰工作树。

用法: python3 verify/f3_negctl.py
退出: 0 = 全部变异都变红且复原后全绿 / 1 = 有变异未被抓到
"""
from __future__ import annotations

import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
DOC = HERE.parent
REPO = DOC.parent.parent.parent
CHECK = HERE / "f3_matrix_check.py"


def run(doc: Path) -> tuple[int, str]:
    """跑 doc 目录下的那份检查器（副本），不是仓库里那份。"""
    r = subprocess.run(
        [sys.executable, str(doc / "verify" / "f3_matrix_check.py")],
        capture_output=True,
        text=True,
        cwd=str(doc),
    )
    return r.returncode, r.stdout + r.stderr


def mutate(doc: Path, fname: str, old: str, new: str) -> None:
    p = doc / fname
    s = p.read_text(encoding="utf-8")
    if s.count(old) != 1:
        raise SystemExit(f"变异锚点未唯一命中：{fname} / {old[:40]!r}")
    p.write_text(s.replace(old, new), encoding="utf-8")


CASES = [
    (
        "M1 还原 D3：§2 借鉴 9→8（少计第 2 行）",
        "01-matrix.md",
        "| `借鉴` | 9 | 1、2、8、10、13、14、15、16、18 | 12 | 4、12、20 |",
        "| `借鉴` | 8 | 1、8、10、13、14、15、16、18 | 12 | 4、12、20 |",
        "C11 §2 `借鉴` 首 token 行号与实测不符",
    ),
    (
        "M2 还原 D1：白名单加回 ISC",
        "06-ecosystem-candidates.md",
        "BSD-3-Clause 之外一律视为不通过**",
        "BSD-3-Clause / ISC 之外一律视为不通过**",
        "C12 白名单口径跨文件不一致",
    ),
    (
        "M3 还原 D2：§2 标题 六条→五条",
        "06-ecosystem-candidates.md",
        "## 2. 六条 `依赖` 的引入形态",
        "## 2. 五条 `依赖` 的引入形态",
        "C13 06 §2 标题写「五条」",
    ),
    (
        "M4 合计数字 20→21（统计表内部不自洽）",
        "01-matrix.md",
        "| **合计** | **20** | 20 行全部有值",
        "| **合计** | **21** | 20 行全部有值",
        "C11 §2 五类首 token 行数之和",
    ),
    (
        "M6 `拒绝` token 次数 4→3（C11 新覆盖的类）",
        "01-matrix.md",
        "| `拒绝:F3-DEP-NN` | 0 | —（无任何行以此为首裁决） | 4 | 3(→05、06)、6(→08)、10(→10) |",
        "| `拒绝:F3-DEP-NN` | 0 | —（无任何行以此为首裁决） | 3 | 3(→05、06)、6(→08)、10(→10) |",
        "C11 §2 `拒绝:F3-DEP-NN` token 出现次数 3",
    ),
    (
        "M7 `拒绝` 非首位行漏第 10 行（附注集合漂移）",
        "01-matrix.md",
        "| `拒绝:F3-DEP-NN` | 0 | —（无任何行以此为首裁决） | 4 | 3(→05、06)、6(→08)、10(→10) |",
        "| `拒绝:F3-DEP-NN` | 0 | —（无任何行以此为首裁决） | 4 | 3(→05、06)、6(→08) |",
        "C11 §2 `拒绝:F3-DEP-NN` 非首位出现行与实测不符",
    ),
    (
        "M8 伪造 `拒绝` 首 token 行数为 1（凭空声称有主裁决）",
        "01-matrix.md",
        "| `拒绝:F3-DEP-NN` | 0 | —（无任何行以此为首裁决） | 4 | 3(→05、06)、6(→08)、10(→10) |",
        "| `拒绝:F3-DEP-NN` | 1 | 3 | 4 | 3(→05、06)、6(→08)、10(→10) |",
        "C11 §2 `拒绝:F3-DEP-NN` 首 token 行数 1 ≠ 实测 0",
    ),
    (
        "M5 一条裁决 依赖→延后（分布偏移）",
        "06-ecosystem-candidates.md",
        "| F3-DEP-07 | backon | 1.7.0 | Apache-2.0 | 2026-12-02 | 137,129,123 | **依赖** |",
        "| F3-DEP-07 | backon | 1.7.0 | Apache-2.0 | 2026-12-02 | 137,129,123 | **延后** |",
        "C14 06 裁决分布",
    ),
]


def main() -> int:
    with tempfile.TemporaryDirectory() as td:
        base = Path(td) / "f3-benchmark"
        # 只复制文档与检查器；检查器靠 __file__ 上溯定位，需保持目录形状
        shutil.copytree(DOC, base, ignore=shutil.ignore_patterns("__pycache__"))
        # 让副本里的检查器能找到 crates/ 与 10 号文档：建符号链接到真实仓库
        fake_repo = Path(td) / "repo"
        fake_repo.mkdir()
        (fake_repo / "crates").symlink_to(REPO / "crates", target_is_directory=True)
        (fake_repo / "docs").mkdir()
        (fake_repo / "docs" / "architecture-3.0").mkdir()
        (fake_repo / "docs" / "architecture-3.0" / "10-reuse-candidate-matrix.md").symlink_to(
            REPO / "docs" / "architecture-3.0" / "10-reuse-candidate-matrix.md"
        )
        shutil.move(str(base), str(fake_repo / "docs" / "architecture-3.0" / "f3-benchmark"))
        doc = fake_repo / "docs" / "architecture-3.0" / "f3-benchmark"
        check = doc / "verify" / "f3_matrix_check.py"

        # 基线：副本原状必须全绿
        rc, out = run(doc)
        if rc != 0:
            print("FAIL 副本基线不是绿的，负控前提不成立：")
            print(out[-1500:])
            return 1
        n_pass = sum(1 for ln in out.splitlines() if ln.startswith("  PASS"))
        print(f"  PASS  副本基线 {n_pass} PASS / EXIT=0")

        ok = True
        for name, fname, old, new, expect in CASES:
            target = doc / fname
            backup = target.read_text(encoding="utf-8")
            try:
                mutate(doc, fname, old, new)
                rc, out = run(doc)
                hit = expect in out and rc != 0
                print(f"  {'PASS' if hit else 'FAIL'}  {name} → {'变红' if hit else '未被抓到'}")
                if not hit:
                    ok = False
                    print("       " + "\n       ".join(out.strip().splitlines()[-6:]))
            finally:
                target.write_text(backup, encoding="utf-8")

        rc, out = run(doc)
        green = rc == 0
        print(f"  {'PASS' if green else 'FAIL'}  全部复原后回到全绿")
        ok = ok and green

        print()
        if ok:
            print(f"OK: {len(CASES)} 处变异全部被独立抓到，复原后全绿")
            return 0
        print("FAILED: 有变异未被抓到或复原后未回绿")
        return 1


if __name__ == "__main__":
    sys.exit(main())
