#!/usr/bin/env python3
"""manifest_pin_check.py —— native manifest 的「钉值 vs 实际二进制」对账器。

背景（BL-03）：`binary_sha256` 原本只被 validate.rs 校验「64 位小写 hex」，
不比对真实文件，于是清单可以长期钉着一个早已不存在的 hash 而全绿；没有 repin
工具，漂移只能靠人肉发现。本脚本补上对账这一半。

判据方向（这是重点，别写反）：
  · 二进制存在但哈希/版本与清单不符 → DRIFT（自研硬失败，exit 1）
  · 二进制不存在                     → NOBIN（自研算 DRIFT；系统工具算 NOBIN 不计漂移）
  · `pin_kind: version`（系统工具）   → 只比版本号，不符记 VERSION_WARN，不 fail

为什么系统工具不钉哈希：发行版一升级哈希就变，钉哈希等于把「系统升级」变成
「攻防工具全红」，而攻击面里真正要防的是「同名程序被换掉」，版本号 + 包名足以
覆盖这个风险面，同时升级时可复核。

用法：
  python3 scripts/manifest_pin_check.py              # 对账，末行固定 `DRIFT <n>`
  python3 scripts/manifest_pin_check.py --verbose    # 每个清单一行
  python3 scripts/manifest_pin_check.py --selftest   # 自检（含变异负控）
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
MANIFEST_DIR = REPO / "manifests" / "tools"

# 自研工具：仓库自己构建出来的二进制（路径在 target/ 下或仓库内脚本）。
# 它们的哈希必须与实际文件一致 —— 换掉/重建不一致就是真问题。
SELF_BUILT_MARKERS = ("/target/", "tools/host-wrappers/")


def is_self_built(binary: str) -> bool:
    return any(m in binary for m in SELF_BUILT_MARKERS)


def resolve_binary(binary: str) -> tuple[str | None, str]:
    """展开 ${VAR} / ${VAR:-fallback}；返回 (解析后路径 或 None, 备注)。"""
    def sub(m: re.Match[str]) -> str:
        name = m.group(1)
        default = m.group(2)
        val = os.environ.get(name)
        if val:
            return val
        return default if default is not None else ""

    expanded = re.sub(r"\$\{([A-Za-z_][A-Za-z0-9_]*)(?::-([^}]*))?\}", sub, binary)
    if "${" in expanded:
        return None, "unexpanded-var"
    if not expanded:
        return None, "empty-after-expand"
    return expanded, ""


def sha256_file(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def probe_version(path: str, argv: list[str], timeout: float = 10.0) -> tuple[str | None, str]:
    """跑 `<binary> <argv...>`，取版本号；返回 (版本串 或 None, 原始首行)。"""
    try:
        out = subprocess.run(
            [path, *argv],
            capture_output=True,
            text=True,
            timeout=timeout,
            check=False,
        )
    except (OSError, subprocess.SubprocessError) as exc:  # 不可执行 / 超时
        return None, f"probe-error: {exc}"
    text = (out.stdout or "") + (out.stderr or "")
    first = next((ln.strip() for ln in text.splitlines() if ln.strip()), "")
    # 前导 v 要一起吃掉：`v1.9.0` 若从中间的 `9.0` 起匹配，会得出「版本 9.0」这种
    # 半截结果，进而把本来一致的清单误判成漂移。
    m = re.search(r"v?(\d+\.\d+(?:\.\d+)?(?:[.\-+~][0-9A-Za-z.]+)?)", text)
    return (m.group(1) if m else None), first


def version_matches(expected: str, actual: str) -> bool:
    """期望版本可以是前缀（7.1 匹配 7.1.1），也允许直接全等。"""
    if expected == actual:
        return True
    return actual.startswith(expected + ".") or actual.startswith(expected + "-")


def package_version(pkg: str) -> tuple[str | None, str]:
    """发行版包版本：二进制探针不可用时的回落路径。

    为什么需要：系统工具由发行版升级，`--version` 探针可能因为依赖库缺失、
    输出改版而取不到号；这时候「包管理器登记的版本」才是可信来源，否则一次
    系统升级就会让攻防面永久变红，人就会习惯性忽略告警。
    """
    if not pkg:
        return None, "no-package-declared"
    for cmd in (
        ["pacman", "-Q", "--", pkg],
        ["dpkg-query", "-W", "-f=${Version}", pkg],
        ["rpm", "-q", "--qf", "%{VERSION}", pkg],
    ):
        if not shutil.which(cmd[0]):
            continue
        try:
            out = subprocess.run(cmd, capture_output=True, text=True, timeout=10, check=False)
        except (OSError, subprocess.SubprocessError):
            continue
        text = (out.stdout or "").strip()
        if out.returncode != 0 or not text:
            continue
        ver = text.split()[-1]          # pacman 打 "<name> <version>"
        ver = re.sub(r"^\d+:", "", ver)  # epoch
        ver = re.sub(r"-[^-]*$", "", ver)  # release
        ver = ver.lstrip("vV")
        if ver:
            return ver, f"{cmd[0]}: {text}"
    return None, "package-manager-unavailable"


def check_one(path: Path) -> dict:
    doc = json.loads(path.read_text(encoding="utf-8"))
    name = doc.get("name") or path.stem
    runtime = doc.get("runtime") or {}
    row: dict = {"manifest": name, "file": path.name, "kind": doc.get("kind")}

    if runtime.get("type") != "native_rust":
        row.update(status="SKIP", note=f"runtime.type={runtime.get('type')}")
        return row

    binary = runtime.get("binary")
    if not binary:
        row.update(status="SKIP", note="no runtime.binary")
        return row

    pin_kind = runtime.get("pin_kind") or "sha256"
    row["pin_kind"] = pin_kind
    row["self_built"] = is_self_built(binary)

    resolved, why = resolve_binary(binary)
    if resolved is None:
        row.update(status="NOBIN", note=f"path unresolved ({why})")
        return row
    row["binary"] = resolved
    if not (os.path.isfile(resolved) and os.access(resolved, os.X_OK)):
        row.update(status="NOBIN", note="not found or not executable")
        return row

    if pin_kind == "version":
        expected = runtime.get("binary_version")
        argv = runtime.get("version_argv") or ["--version"]
        actual, first_line = probe_version(resolved, argv)
        row["expected"] = expected
        row["actual"] = actual
        row["probe"] = first_line[:100]
        if not expected:
            row.update(status="DRIFT", note="pin_kind=version 但没有 binary_version")
        elif actual is None:
            pkg = runtime.get("package") or ""
            pkg_ver, pkg_note = package_version(pkg)
            row["package"] = pkg
            row["package_version"] = pkg_ver
            if pkg_ver and version_matches(str(expected), pkg_ver):
                row.update(status="OK", note=f"版本取自包管理（二进制探针不可用）：{pkg} {pkg_ver}")
            elif pkg_ver:
                row.update(status="VERSION_WARN", note=f"清单 {expected} / 包管理 {pkg_ver}")
            else:
                row.update(status="VERSION_WARN", note=f"版本探针取不到版本号（{pkg_note}）")
        elif version_matches(str(expected), actual):
            row.update(status="OK")
        else:
            row.update(status="VERSION_WARN", note=f"清单 {expected} / 实际 {actual}")
        return row

    if pin_kind != "sha256":
        row.update(status="DRIFT", note=f"未知 pin_kind={pin_kind!r}（只认 sha256|version）")
        return row

    declared = runtime.get("binary_sha256")
    if not declared:
        row.update(status="DRIFT", note="pin_kind=sha256 但没有 binary_sha256")
        return row
    actual = sha256_file(resolved)
    row["expected"] = declared
    row["actual"] = actual
    if actual == declared:
        row.update(status="OK")
    else:
        row.update(status="DRIFT", note=f"清单 {declared[:12]}… / 实际 {actual[:12]}…")
    return row


def run_check(
    directory: Path = MANIFEST_DIR,
    verbose: bool = False,
    strict_missing: bool = False,
) -> tuple[list[dict], dict]:
    """对账整个清单目录。

    strict_missing=False（默认）时，自研二进制「还没构建」只记 NOBIN 并单独列出，
    不算 DRIFT —— 否则 CI 那种先跑门禁后编译的流水线会恒红（本项目已经踩过
    「准出门禁恒红 → 真红被忽略」）。构建完成后的复验用 --strict-missing。
    """
    rows = [check_one(p) for p in sorted(directory.glob("*.json"))]
    counts = {"OK": 0, "DRIFT": 0, "VERSION_WARN": 0, "NOBIN": 0, "SKIP": 0}
    for r in rows:
        if r["status"] == "NOBIN" and r.get("self_built") and strict_missing:
            # --strict-missing：自研二进制不存在 = 真漂移（清单承诺了一个不存在的东西）
            counts["DRIFT"] += 1
        else:
            counts[r["status"]] = counts.get(r["status"], 0) + 1

    if verbose:
        for r in rows:
            tail = r.get("note") or r.get("actual", "")
            print(f"{r['status']:<12} {r['file'][:46]:<48} {r.get('pin_kind','-'):<8} {tail[:60]}")
    print(
        f"NATIVE_PIN OK {counts['OK']} / DRIFT {counts['DRIFT']} / "
        f"VERSION_WARN {counts['VERSION_WARN']} / NOBIN {counts['NOBIN']} / SKIP {counts['SKIP']}"
    )
    for r in rows:
        if r["status"] in ("DRIFT", "VERSION_WARN"):
            print(f"  {r['status']}: {r['file']} — {r.get('note')}")
    if counts["NOBIN"]:
        for r in rows:
            if r["status"] == "NOBIN":
                hint = "（自研未构建，构建后用 --strict-missing 复验）" if r.get("self_built") else ""
                print(f"  NOBIN: {r['file']} — {r.get('note')}{hint}")
    print(f"DRIFT {counts['DRIFT']}")
    return rows, counts


def selftest() -> int:
    """自检：用临时目录造四份清单，逐条对判据。

    负控（必须红）：把一份 sha256 清单的 hash 改一位 → DRIFT 1、exit 1。
    正控：version 清单版本对得上 → OK 且不 fail。
    """
    import tempfile

    checks: list[tuple[str, bool, str]] = []
    with tempfile.TemporaryDirectory() as tmp:
        tmpdir = Path(tmp)
        fake_bin = tmpdir / "fake-tool"
        fake_bin.write_text("#!/bin/sh\necho 'fake-tool 1.2.3'\n", encoding="utf-8")
        fake_bin.chmod(0o755)
        digest = sha256_file(str(fake_bin))

        def write_manifest(name: str, runtime: dict) -> None:
            doc = {"name": name, "kind": "tool", "runtime": runtime}
            (tmpdir / f"{name}.json").write_text(json.dumps(doc), encoding="utf-8")

        write_manifest("ok-sha", {"type": "native_rust", "binary": str(fake_bin),
                                  "binary_sha256": digest})
        write_manifest("ok-ver", {"type": "native_rust", "binary": str(fake_bin),
                                  "pin_kind": "version", "binary_version": "1.2"})
        write_manifest("bad-sha", {"type": "native_rust", "binary": str(fake_bin),
                                   "binary_sha256": "0" * 64})
        write_manifest("bad-ver", {"type": "native_rust", "binary": str(fake_bin),
                                   "pin_kind": "version", "binary_version": "9.9"})

        rows, counts = run_check(tmpdir, verbose=False)
        by = {r["file"]: r for r in rows}
        checks.append(("正控 hash 相符", by["ok-sha.json"]["status"] == "OK", by["ok-sha.json"]["status"]))
        checks.append(("正控 版本前缀相符", by["ok-ver.json"]["status"] == "OK", by["ok-ver.json"]["status"]))
        checks.append(("负控 hash 改一位 → DRIFT", by["bad-sha.json"]["status"] == "DRIFT", by["bad-sha.json"]["status"]))
        checks.append(("负控 版本不符 → VERSION_WARN", by["bad-ver.json"]["status"] == "VERSION_WARN", by["bad-ver.json"]["status"]))
        checks.append(("负控 DRIFT 计数=1", counts["DRIFT"] == 1, str(counts["DRIFT"])))
        checks.append(("负控 VERSION_WARN 计数=1", counts["VERSION_WARN"] == 1, str(counts["VERSION_WARN"])))

    ok = all(c[1] for c in checks)
    for name, passed, got in checks:
        print(f"{'PASS' if passed else 'FAIL'}  {name}  实得={got}")
    print(f"selftest: {sum(1 for c in checks if c[1])}/{len(checks)} 符合预期")
    return 0 if ok else 1


def main() -> int:
    ap = argparse.ArgumentParser(description="native manifest 钉值与实际二进制对账")
    ap.add_argument("--dir", default=str(MANIFEST_DIR), help="清单目录（默认 manifests/tools）")
    ap.add_argument("--verbose", action="store_true", help="逐清单打印")
    ap.add_argument("--selftest", action="store_true", help="跑自检（含变异负控）")
    ap.add_argument("--strict-missing", action="store_true",
                    help="自研二进制缺失算 DRIFT（构建完成后的复验用；默认只记 NOBIN）")
    args = ap.parse_args()
    if args.selftest:
        return selftest()
    _, counts = run_check(Path(args.dir), verbose=args.verbose, strict_missing=args.strict_missing)
    return 0 if counts["DRIFT"] == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
