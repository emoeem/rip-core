#!/usr/bin/env python3
"""E7.1 第 3 项：Kernel 类型泄漏扫描。

判据（写死在这里，评审按这几条判）：
- **L1 契约面与 L0 领域层不得出现 Kernel 侧类型**：`domain`、`*-contracts`
  的 `src/` 里出现数据库 driver（`rusqlite` / `sqlx` / `tokio_postgres` /
  `postgres`）、HTTP 框架（`axum` / `hyper` / `actix_web` / `warp` / `tower_http`）、
  或直接 `use database::` 即判泄漏。契约层要靠自己的 struct/enum 表达，不能把
  driver 行、HTTP 请求体搬到边界上。
- **例外必须显式登记**：`scripts/kernel_leak_allow.txt`，每行
  `<相对路径>|<允许出现的 token>|<理由>`。没有理由的例外视为不合法（脚本报红），
  防止有人用空理由把洞堵上。
- 注释里的提及不算泄漏（`//` / `///` / `//!` 行），因为文档说明「不泄漏
  rusqlite::Error」本身是正确做法。字符串字面量里的提及**算**泄漏——那通常意味着
  错误消息把 driver 名字带给了上层。

用法：
    python3 scripts/kernel_type_leak_scan.py            # 人读报告
    python3 scripts/kernel_type_leak_scan.py --check     # CI：有泄漏 exit 1
    python3 scripts/kernel_type_leak_scan.py --json out.json
"""

from __future__ import annotations

import argparse
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]

SCANNED_CRATES = [
    "crates/domain",
    "crates/knowledge-contracts",
    "crates/runner-contracts",
    "crates/report-contract",
    "crates/tool-state-machine",
    "crates/retrieval-fusion",
]

FORBIDDEN = {
    "rusqlite": "数据库 driver",
    "sqlx": "数据库 driver",
    "tokio_postgres": "数据库 driver",
    "postgres::": "数据库 driver",
    "axum": "HTTP 框架",
    "hyper::": "HTTP 框架",
    "actix_web": "HTTP 框架",
    "warp::": "HTTP 框架",
    "tower_http": "HTTP 框架",
    "use database::": "Kernel 实现 crate",
    "database::rusqlite": "Kernel 实现 crate",
}

ALLOW_FILE = ROOT / "scripts" / "kernel_leak_allow.txt"

COMMENT_PREFIXES = ("//", "///", "//!", "*", "/*")


def load_allow() -> dict[tuple[str, str], str]:
    """读例外表；空理由视为不合法条目，直接报错退出。"""
    if not ALLOW_FILE.exists():
        return {}
    allow: dict[tuple[str, str], str] = {}
    for lineno, raw in enumerate(ALLOW_FILE.read_text().splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        parts = line.split("|")
        if len(parts) != 3 or not parts[2].strip():
            raise SystemExit(
                f"kernel_leak_allow.txt:{lineno} 需要 '<path>|<token>|<理由>' 三段且理由非空"
            )
        allow[(parts[0].strip(), parts[1].strip())] = parts[2].strip()
    return allow


def source_files() -> list[pathlib.Path]:
    files: list[pathlib.Path] = []
    for crate in SCANNED_CRATES:
        base = ROOT / crate / "src"
        if not base.is_dir():
            continue
        files.extend(sorted(base.rglob("*.rs")))
    return files


def strip_line_comment(line: str) -> str:
    """去掉行尾/整行注释；字符串里的 `//` 不做特殊处理（误报优于漏报）。"""
    stripped = line.lstrip()
    if stripped.startswith(COMMENT_PREFIXES):
        return ""
    idx = line.find("//")
    return line if idx < 0 else line[:idx]


def scan() -> list[dict[str, object]]:
    allow = load_allow()
    findings: list[dict[str, object]] = []
    for path in source_files():
        rel = path.relative_to(ROOT).as_posix()
        for lineno, raw in enumerate(path.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
            code = strip_line_comment(raw)
            if not code:
                continue
            for token, kind in FORBIDDEN.items():
                if token not in code:
                    continue
                if (rel, token) in allow:
                    continue
                findings.append(
                    {
                        "path": rel,
                        "line": lineno,
                        "token": token,
                        "kind": kind,
                        "text": code.strip()[:200],
                    }
                )
    return findings


def main() -> int:
    ap = argparse.ArgumentParser(description="Kernel 类型泄漏扫描（E7.1）")
    ap.add_argument("--check", action="store_true", help="有泄漏时 exit 1（CI 用）")
    ap.add_argument("--json", type=pathlib.Path, help="把结果写成 JSON")
    args = ap.parse_args()

    findings = scan()
    scanned = len(source_files())

    if args.json:
        args.json.write_text(
            json.dumps(
                {
                    "schema": "rip-kernel-leak-scan/1",
                    "scanned_crates": SCANNED_CRATES,
                    "scanned_files": scanned,
                    "forbidden_tokens": sorted(FORBIDDEN),
                    "allow_entries": len(load_allow()),
                    "findings": findings,
                },
                ensure_ascii=False,
                indent=2,
            )
            + "\n",
            encoding="utf-8",
        )

    if not findings:
        print(
            f"KERNEL_LEAK_SCAN=PASS  {scanned} files in {len(SCANNED_CRATES)} crates, "
            f"{len(FORBIDDEN)} forbidden tokens, 0 leaks"
        )
        return 0

    print(f"KERNEL_LEAK_SCAN=fail  {len(findings)} leak(s) in {scanned} files:")
    for f in findings:
        print(f"  {f['path']}:{f['line']}  [{f['kind']}] {f['token']}  {f['text']}")
    return 1 if args.check else 0


if __name__ == "__main__":
    sys.exit(main())
