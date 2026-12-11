#!/usr/bin/env python3
"""E7.1 第 3 项：Kernel 类型泄漏扫描。

判据（写死在这里，评审按这几条判）：
- **扫描面由架构分层表推导，不手写**：读
  `docs/architecture-3.0/audit-f4/layers.json`（F4 唯一权威分层数据），取 layer ∈
  {0, 1} 且**自身 Cargo 清单里没有任何数据库 driver**的 crate 作为「契约/领域面」。
  这些 crate 的 `src/` 出现数据库 driver（`rusqlite` / `sqlx` / `tokio_postgres` /
  `postgres` / `r2d2` / `diesel` / `sea_orm` / `refinery` / `pgvector`）、HTTP 框架
  （`axum` / `hyper` / `actix_web` / `warp` / `tower_http`）、或依赖了下穿到更底层的
  实现 crate，即判泄漏。
  为什么按依赖推导而不是按名字：L0/L1 里 `database`、`rtis-search`、`observability`、
  `intel-db` 本身就是 driver 的合法持有者，把它们扫进来只会逼出一堆例外；反过来
  新加的契约 crate 只要进了 layers.json 就自动进扫描面，不需要回来改脚本。
- **扫描面另有基线钉住，不允许「加个 driver 就逃出扫描面」**：
  `docs/architecture-3.0/audit-f4/kernel-leak-baseline.json` 记下已登记的契约面
  crate。只按推导算扫描集有一个真实漏洞——给 `error-codes` 的 Cargo.toml 加一行
  `rusqlite`，它就「不再持有纯契约依赖」而被推导排除，扫描器反而变绿。所以：
    * 推导合格但基线没登记 → `BASELINE-NEW`，红（新契约面必须显式登记）。
    * 基线登记了、但该 crate 现在闭包里有 driver 或已不存在 → `BASELINE-STALE`，红
      （要么把 driver 去掉，要么在基线里写明它为何是合法持有者）。
  改基线走 `--update-baseline`，属于改架构契约，需人复核。
- **manifest 写坏要给人话**：TOML 畸形或缺 `[package]` 时报一句可读错误，不甩 traceback。
- **下穿检测是通用的，不写死 `database`**：`use <crate>::` / `<crate>::` 里 `<crate>`
  若是本仓其它 crate 且它在 layers.json 的 layer **严格低于**被扫 crate 的 layer，
  也算泄漏（L1 契约去 `use database::`、L0 去 `use domain::` 都命中）。
- **依赖清单也算泄漏面**：被扫 crate 的 `Cargo.toml` 里出现 driver、或依赖了
  layers.json 中 layer 更高的本仓 crate，同样判红——这样「边界被写进 manifest」和
  「边界被写进代码」两条路都堵住。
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
import tomllib

ROOT = pathlib.Path(__file__).resolve().parents[1]

LAYERS_FILE = ROOT / "docs" / "architecture-3.0" / "audit-f4" / "layers.json"
BASELINE_FILE = ROOT / "docs" / "architecture-3.0" / "audit-f4" / "kernel-leak-baseline.json"

# 数据库 driver 的 crate 名（Cargo 依赖名，下划线形态）与代码里出现的 token 形态不同，
# 两边都要有：manifest 侧按 crate 名判，源码侧按 `use`/路径 token 判。
DRIVER_CRATES = {
    "rusqlite",
    "libsqlite3-sys",
    "postgres",
    "tokio-postgres",
    "sqlx",
    "diesel",
    "sea-orm",
    "refinery",
    "pgvector",
    "r2d2",
    "r2d2_postgres",
    "r2d2_sqlite",
    "tiberius",
    "mysql",
    "mongodb",
    "redis",
}

FORBIDDEN = {
    "rusqlite": "数据库 driver",
    "sqlx": "数据库 driver",
    "tokio_postgres": "数据库 driver",
    "postgres::": "数据库 driver",
    "r2d2::": "数据库 driver",
    "r2d2_postgres": "数据库 driver",
    "diesel::": "数据库 driver",
    "sea_orm": "数据库 driver",
    "refinery::": "数据库 driver",
    "pgvector::": "数据库 driver",
    "axum": "HTTP 框架",
    "hyper::": "HTTP 框架",
    "actix_web": "HTTP 框架",
    "warp::": "HTTP 框架",
    "tower_http": "HTTP 框架",
}

ALLOW_FILE = ROOT / "scripts" / "kernel_leak_allow.txt"

COMMENT_PREFIXES = ("//", "///", "//!", "*", "/*")


def set_root(path: pathlib.Path) -> None:
    """把仓库根指到别处（负控用：在临时骨架里造泄漏，证明扫描器真会红）。"""
    global ROOT, LAYERS_FILE, BASELINE_FILE, ALLOW_FILE
    ROOT = path.resolve()
    LAYERS_FILE = ROOT / "docs" / "architecture-3.0" / "audit-f4" / "layers.json"
    BASELINE_FILE = ROOT / "docs" / "architecture-3.0" / "audit-f4" / "kernel-leak-baseline.json"
    ALLOW_FILE = ROOT / "scripts" / "kernel_leak_allow.txt"


def load_layers() -> dict[str, dict[str, object]]:
    """读 F4 分层表；缺失或形状不对就报错退出（不做静默降级）。"""
    if not LAYERS_FILE.exists():
        raise SystemExit(f"缺少分层数据 {LAYERS_FILE.relative_to(ROOT)}（E7 的扫描面靠它推导）")
    payload = json.loads(LAYERS_FILE.read_text(encoding="utf-8"))
    crates = payload.get("crates")
    if not isinstance(crates, dict) or not crates:
        raise SystemExit(f"{LAYERS_FILE.relative_to(ROOT)} 的 crates 段为空或形状不对")
    for name, meta in crates.items():
        if not isinstance(meta, dict) or "layer" not in meta:
            raise SystemExit(f"分层表 {name} 缺 layer 字段")
    return crates


def manifest_path(crate: str) -> pathlib.Path:
    direct = ROOT / "crates" / crate / "Cargo.toml"
    if direct.exists():
        return direct
    alt = ROOT / "tests" / "Cargo.toml"
    if alt.exists():
        return alt
    raise SystemExit(f"分层表里的 {crate} 在仓库里找不到 Cargo.toml")


def declared_deps(crate: str, with_dev: bool = False) -> set[str]:
    """清单里的依赖名（含改名依赖的真实 crate 名）。"""
    path = manifest_path(crate)
    try:
        doc = tomllib.loads(path.read_text(encoding="utf-8"))
    except tomllib.TOMLDecodeError as exc:
        raise SystemExit(f"{path.relative_to(ROOT)} 不是合法 TOML：{exc}") from None
    if "package" not in doc:
        raise SystemExit(f"{path.relative_to(ROOT)} 缺 [package] 段：这不是一个 crate 清单")
    names: set[str] = set()
    for section in ("dependencies", "build-dependencies"):
        for key, val in doc.get(section, {}).items():
            if isinstance(val, dict) and "package" in val:
                names.add(str(val["package"]).replace("-", "_"))
            names.add(key.replace("-", "_"))
    if with_dev:
        for key, val in doc.get("dev-dependencies", {}).items():
            if isinstance(val, dict) and "package" in val:
                names.add(str(val["package"]).replace("-", "_"))
            names.add(key.replace("-", "_"))
    return names


def _path_dep_closure(layers: dict[str, dict[str, object]]) -> dict[str, set[str]]:
    """每个 crate 的**本仓**依赖传递闭包（不含自身）。"""
    direct: dict[str, set[str]] = {}
    alias = {name.replace("-", "_"): name for name in layers}
    for name in layers:
        direct[name] = {
            alias[d] for d in declared_deps(name, with_dev=True) if d in alias and alias[d] != name
        }

    closure: dict[str, set[str]] = {}
    for start in layers:
        seen: set[str] = set()
        stack = list(direct[start])
        while stack:
            cur = stack.pop()
            if cur in seen:
                continue
            seen.add(cur)
            stack.extend(direct.get(cur, ()))
        closure[start] = seen
    return closure


def scanned_set(layers: dict[str, dict[str, object]]) -> list[str]:
    """契约/领域面 = layer ∈ {0,1} 且**依赖闭包**里没有任何数据库 driver 的 crate。

    只看直接依赖不够：`audit-engine`（L1）自己没写 `rusqlite`，但它依赖本仓
    `database`，driver 顺着依赖树就进了边界 —— 验收那句「Kernel contract 依赖树
    不含具体数据库 driver」说的是**闭包**，所以这里按闭包筛。
    """
    closure = _path_dep_closure(layers)
    driver_owners = {
        name for name in layers if declared_deps(name, with_dev=True) & DRIVER_CRATES
    }
    out: list[str] = []
    for name, meta in sorted(layers.items(), key=lambda kv: (int(kv[1]["layer"]), kv[0])):
        if int(meta["layer"]) > 1:
            continue
        if declared_deps(name, with_dev=True) & DRIVER_CRATES:
            continue
        if closure[name] & driver_owners:
            continue
        out.append(name)
    return out


def forbidden_targets(crate: str, layers: dict[str, dict[str, object]]) -> set[str]:
    """被扫 crate 不许依赖的本仓 crate（两种理由取并集）。

    ①**带 driver 的实现 crate**：契约面一旦依赖它，driver 就顺依赖树进了边界，
       验收那句「Kernel contract 依赖树不含具体数据库 driver」当场失效。
    ②**layer 严格高于自己**：反方向上穿（L1 去依赖 L2/L3/L4），那是调用方
       依赖被调用方的典型倒挂。
    """
    mine = int(layers[crate]["layer"])
    driver_owners = {name for name in layers if declared_deps(name, with_dev=True) & DRIVER_CRATES}
    higher = {name for name, meta in layers.items() if int(meta["layer"]) > mine}
    return (driver_owners | higher) - {crate}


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


def crate_base(crate: str) -> pathlib.Path:
    direct = ROOT / "crates" / crate
    return direct if direct.is_dir() else ROOT / "tests"


def source_files(crates: list[str]) -> list[pathlib.Path]:
    files: list[pathlib.Path] = []
    for crate in crates:
        base = crate_base(crate) / "src"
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


def _manifest_findings(
    crates: list[str],
    layers: dict[str, dict[str, object]],
    allow: dict[tuple[str, str], str],
) -> list[dict[str, object]]:
    """清单侧：driver 依赖 + 依赖了不该依赖的本仓 crate。"""
    findings: list[dict[str, object]] = []
    for crate in crates:
        rel = manifest_path(crate).relative_to(ROOT).as_posix()
        deps = declared_deps(crate, with_dev=True)
        for dep in sorted(deps & DRIVER_CRATES):
            if (rel, dep) in allow:
                continue
            findings.append(
                {
                    "path": rel,
                    "line": 0,
                    "token": dep,
                    "kind": "清单里的数据库 driver（依赖树不干净）",
                    "text": f"[dependencies] {dep}",
                }
            )
        bad = forbidden_targets(crate, layers)
        for dep in sorted(d for d in deps if any(d == b.replace("-", "_") for b in bad)):
            if (rel, dep) in allow:
                continue
            findings.append(
                {
                    "path": rel,
                    "line": 0,
                    "token": dep,
                    "kind": "清单依赖了不该依赖的本仓 crate（下穿/倒挂）",
                    "text": f"[dependencies] {dep}",
                }
            )
    return findings


def load_baseline() -> dict[str, object]:
    if not BASELINE_FILE.exists():
        return {"schema": "rip-kernel-leak-baseline/1", "entries": []}
    try:
        payload = json.loads(BASELINE_FILE.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        raise SystemExit(f"{BASELINE_FILE.relative_to(ROOT)} 不是合法 JSON：{exc}") from None
    if not isinstance(payload.get("entries"), list):
        raise SystemExit(f"{BASELINE_FILE.relative_to(ROOT)} 缺 entries 数组")
    return payload


def apply_baseline(
    derived: list[str],
    layers: dict[str, dict[str, object]],
    baseline: dict[str, object],
) -> tuple[list[str], list[dict[str, object]]]:
    """把推导结果与基线对齐，返回 (扫描面, 基线类问题)。

    * 推导合格但基线没登记 → BASELINE-NEW（新契约面必须显式登记）。
    * 基线登记了但推导不合格（闭包有 driver / crate 已不存在）→ BASELINE-STALE。
    """
    entries = {str(e.get("crate", "")): e for e in baseline.get("entries", []) if isinstance(e, dict)}
    issues: list[dict[str, object]] = []
    for crate in derived:
        if crate not in entries:
            issues.append(
                {
                    "path": BASELINE_FILE.relative_to(ROOT).as_posix(),
                    "line": 0,
                    "token": crate,
                    "kind": "BASELINE-NEW 新契约面未登记（新增即失败）",
                    "text": f"把 {crate} 登记进 entries 并写明 layer/理由",
                }
            )
    derived_set = set(derived)
    for crate, entry in entries.items():
        if crate in derived_set:
            continue
        if crate not in layers:
            reason = "分层表里已无此 crate"
        else:
            reason = "闭包里已出现数据库 driver（或依赖了不该依赖的本仓 crate）"
        issues.append(
            {
                "path": BASELINE_FILE.relative_to(ROOT).as_posix(),
                "line": 0,
                "token": crate,
                "kind": f"BASELINE-STALE {reason}",
                "text": f"收口基线：去掉 {crate}，或说明它为何是合法 driver 持有者",
            }
        )
    merged = sorted(derived_set | set(entries))
    return merged, issues


def scan() -> tuple[list[dict[str, object]], list[str], dict[str, dict[str, object]]]:
    layers = load_layers()
    derived = scanned_set(layers)
    crates, baseline_issues = apply_baseline(derived, layers, load_baseline())
    allow = load_allow()
    findings: list[dict[str, object]] = list(baseline_issues)
    findings.extend(_manifest_findings(crates, layers, allow))

    # 源码侧 token 表**按 crate 算**：下穿检测是相对的，全局合并会把
    # `knowledge_contracts::`（L1 自己的路径）当成 L0 domain 的下穿误报。
    per_crate_tokens: dict[str, dict[str, str]] = {}
    for crate in crates:
        tokens: dict[str, str] = dict(FORBIDDEN)
        for target in sorted(forbidden_targets(crate, layers)):
            tokens.setdefault(f"{target.replace('-', '_')}::", "下穿到实现 crate")
        per_crate_tokens[crate] = tokens

    for crate in crates:
        tokens = per_crate_tokens[crate]
        base = crate_base(crate) / "src"
        if not base.is_dir():
            continue
        for path in sorted(base.rglob("*.rs")):
            rel = path.relative_to(ROOT).as_posix()
            for lineno, raw in enumerate(path.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
                code = strip_line_comment(raw)
                if not code:
                    continue
                for token, kind in tokens.items():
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
    return findings, crates, layers


def main() -> int:
    ap = argparse.ArgumentParser(description="Kernel 类型泄漏扫描（E7.1）")
    ap.add_argument("--check", action="store_true", help="有泄漏时 exit 1（CI 用）")
    ap.add_argument("--json", type=pathlib.Path, help="把结果写成 JSON")
    ap.add_argument("--root", type=pathlib.Path, help="换仓库根（负控/临时骨架用）")
    ap.add_argument("--list-crates", action="store_true", help="只打印推导出的扫描面")
    ap.add_argument(
        "--update-baseline",
        action="store_true",
        help="按当前推导结果重写基线（改架构契约，需人复核）",
    )
    args = ap.parse_args()

    if args.root:
        set_root(args.root)

    if args.update_baseline:
        layers = load_layers()
        derived = scanned_set(layers)
        payload = {
            "schema": "rip-kernel-leak-baseline/1",
            "note": (
                "E7.1 扫描面基线：登记「已认定是纯契约/领域面」的 crate。"
                "扫描面由 layers.json 推导，本文件只负责钉住推导结果——"
                "推导合格但未登记 = BASELINE-NEW 红；登记了但已不纯 = BASELINE-STALE 红。"
                "改这张表等于改架构契约，必须走评审（scripts/kernel_type_leak_scan.py --update-baseline）。"
            ),
            "entries": [
                {
                    "crate": c,
                    "layer": int(layers[c]["layer"]),
                    "role": str(layers[c].get("role", ""))[:120],
                }
                for c in derived
            ],
        }
        BASELINE_FILE.write_text(
            json.dumps(payload, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
        )
        print(f"baseline written: {BASELINE_FILE.relative_to(ROOT)}  {len(derived)} entries")
        return 0

    if args.list_crates:
        for c in scanned_set(load_layers()):
            print(c)
        return 0

    findings, crates, layers = scan()
    scanned = len(source_files(crates))

    if args.json:
        args.json.write_text(
            json.dumps(
                {
                    "schema": "rip-kernel-leak-scan/2",
                    "layers_source": LAYERS_FILE.relative_to(ROOT).as_posix(),
                    "scanned_crates": crates,
                    "scanned_crate_layers": {c: int(layers[c]["layer"]) for c in crates},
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
        layers_desc = ",".join(f"L{int(layers[c]['layer'])}:{c}" for c in crates)
        print(
            f"KERNEL_LEAK_SCAN=PASS  {scanned} files in {len(crates)} crates "
            f"(from layers.json), {len(FORBIDDEN)} forbidden tokens + 下穿检测, 0 leaks"
        )
        print(f"  scanned: {layers_desc}")
        return 0

    print(f"KERNEL_LEAK_SCAN=fail  {len(findings)} leak(s) in {scanned} files:")
    for f in findings:
        print(f"  {f['path']}:{f['line']}  [{f['kind']}] {f['token']}  {f['text']}")
    return 1 if args.check else 0


if __name__ == "__main__":
    sys.exit(main())
