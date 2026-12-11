#!/usr/bin/env python3
"""Audit production Rust include_str!/include_bytes! asset dependencies.

Default mode only verifies that every include path resolves to a file and keeps
the original exit semantics (0 = pass, 1 = any unresolved/escaping asset).

Auditable manifest mode is additive:

    python3 scripts/core_compile_asset_audit.py \
        --manifest docs/api/COMPILE-ASSET-MANIFEST.md \
        --json docs/api/compile-asset-manifest.json

Deterministic judgement rules (no guessing):

* License: walk from the asset's own directory up to the workspace root and
  take the first `LICENSE`, `COPYING` or `NOTICE` file found (also accepting
  `LICENSE.*` / `LICENSE-*` style suffixes). Record `见 <path>`. If none is
  found, record `未标明（需人工确认）` — license names are never inferred from
  Cargo.toml or file contents.
* Redistribution risk: an asset is `需随包分发（>1KiB 或二进制）` when its size
  is greater than 1024 bytes, or when its first 8192 bytes contain a NUL byte
  or are not valid UTF-8. Otherwise it is `无（源码内）`.
* One manifest row per unique resolved asset file (references aggregated), so
  the table covers every `include_str!` / `include_bytes!` reference the
  scanner resolves.
"""

from __future__ import annotations

import argparse
import ast
import hashlib
import json
import re
import sys
from dataclasses import dataclass
from pathlib import Path

WORKSPACE = Path(__file__).resolve().parents[1]
MACRO = re.compile(r"include_(?:str|bytes)!\s*")
STRING = re.compile(r'"(?:\\.|[^"\\])*"')
CFG_TEST = re.compile(r"(?m)^\s*#\[cfg\(test\)\]\s*")
CFG_TEST_MODULE = re.compile(
    r"(?m)^\s*#\[cfg\(test\)\]\s*mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;"
)


@dataclass(frozen=True)
class Asset:
    source: Path
    macro: str
    expression: str
    target: Path
    scope: str
    line: int = 0


def _skip_comment_or_literal(text: str, index: int) -> int:
    """Return the first character after a Rust comment/string/char literal."""
    if text.startswith("//", index):
        end = text.find("\n", index + 2)
        return len(text) if end < 0 else end + 1
    if text.startswith("/*", index):
        depth = 1
        cursor = index + 2
        while cursor < len(text) and depth:
            if text.startswith("/*", cursor):
                depth += 1
                cursor += 2
            elif text.startswith("*/", cursor):
                depth -= 1
                cursor += 2
            else:
                cursor += 1
        return cursor
    raw_prefix = "br" if text.startswith("br", index) else "r"
    if text.startswith(raw_prefix, index):
        cursor = index + len(raw_prefix)
        if cursor < len(text) and text[cursor] == "#":
            while cursor < len(text) and text[cursor] == "#":
                cursor += 1
            if cursor < len(text) and text[cursor] == '"':
                hashes = text[index + len(raw_prefix) : cursor]
                terminator = '"' + hashes
                end = text.find(terminator, cursor + 1)
                return len(text) if end < 0 else end + len(terminator)
        elif cursor < len(text) and text[cursor] == '"':
            end = text.find('"', cursor + 1)
            return len(text) if end < 0 else end + 1
    if text[index] == '"':
        cursor = index + 1
        escaped = False
        while cursor < len(text):
            char = text[cursor]
            if escaped:
                escaped = False
            elif char == "\\":
                escaped = True
            elif char == '"':
                return cursor + 1
            cursor += 1
        return len(text)
    if text[index] == "'":
        # A lifetime such as 'a is not a character literal.
        cursor = index + 1
        escaped = False
        while cursor < min(len(text), index + 12):
            char = text[cursor]
            if escaped:
                escaped = False
            elif char == "\\":
                escaped = True
            elif char == "'":
                return cursor + 1
            elif char in "\r\n":
                break
            cursor += 1
    return index


def _matching_brace(text: str, open_brace: int) -> int | None:
    depth = 0
    cursor = open_brace
    while cursor < len(text):
        skipped = _skip_comment_or_literal(text, cursor)
        if skipped != cursor:
            cursor = skipped
            continue
        char = text[cursor]
        if char == "{":
            depth += 1
        elif char == "}":
            depth -= 1
            if depth == 0:
                return cursor + 1
        cursor += 1
    return None


def _cfg_item_end(text: str, start: int) -> int | None:
    item = text[start:].lstrip()
    is_simple_item = item.startswith(("use ", "pub use ", "const ", "static ", "type "))
    cursor = start
    while cursor < len(text):
        skipped = _skip_comment_or_literal(text, cursor)
        if skipped != cursor:
            cursor = skipped
            continue
        char = text[cursor]
        if char == ";":
            return cursor + 1
        if char == "{" and not is_simple_item:
            return _matching_brace(text, cursor)
        cursor += 1
    return None


def _strip_cfg_test_items(text: str) -> str:
    """Remove only items gated by #[cfg(test)], preserving following production code."""
    spans: list[tuple[int, int]] = []
    for match in CFG_TEST.finditer(text):
        if any(start <= match.start() < end for start, end in spans):
            continue
        item_start = match.end()
        while item_start < len(text) and text[item_start].isspace():
            item_start += 1
        item_end = _cfg_item_end(text, item_start)
        if item_end is not None:
            spans.append((match.start(), item_end))
    if not spans:
        return text
    chars = list(text)
    for start, end in spans:
        for index in range(start, end):
            if chars[index] != "\n":
                chars[index] = " "
    return "".join(chars)


def _external_test_modules(src_root: Path) -> set[Path]:
    excluded: set[Path] = set()
    for parent in sorted(src_root.rglob("*.rs")):
        text = parent.read_text(encoding="utf-8", errors="replace")
        if parent.name == "mod.rs" or parent.stem in {"lib", "main"}:
            module_dir = parent.parent
        else:
            module_dir = parent.parent / parent.stem
        for match in CFG_TEST_MODULE.finditer(text):
            name = match.group(1)
            for candidate in (module_dir / f"{name}.rs", module_dir / name / "mod.rs"):
                if candidate.is_file():
                    excluded.add(candidate.resolve())
    return excluded


def _balanced_expression(text: str, open_paren: int) -> tuple[str, int] | None:
    depth = 0
    cursor = open_paren
    while cursor < len(text):
        skipped = _skip_comment_or_literal(text, cursor)
        if skipped != cursor:
            cursor = skipped
            continue
        char = text[cursor]
        if char == "(":
            depth += 1
        elif char == ")":
            depth -= 1
            if depth == 0:
                return text[open_paren + 1 : cursor], cursor + 1
        cursor += 1
    return None


def _literal_strings(expression: str) -> list[str]:
    values: list[str] = []
    for token in STRING.findall(expression):
        try:
            value = ast.literal_eval(token)
        except (SyntaxError, ValueError):
            continue
        if isinstance(value, str):
            values.append(value)
    return values


def _crate_root(source: Path) -> Path:
    for parent in source.parents:
        if (parent / "Cargo.toml").is_file() and parent.parent.name == "crates":
            return parent
    raise ValueError(f"cannot locate crate Cargo.toml for {source}")


def _resolve_asset(source: Path, expression: str) -> tuple[Path, str]:
    strings = _literal_strings(expression)
    if "CARGO_MANIFEST_DIR" in expression:
        parts = [value for value in strings if value != "CARGO_MANIFEST_DIR"]
        if not parts:
            raise ValueError("CARGO_MANIFEST_DIR expression has no path suffix")
        return (_crate_root(source) / "".join(parts).lstrip("/")).resolve(), "manifest-relative"
    if expression.strip().startswith('"') and strings:
        return (source.parent / strings[0]).resolve(), "source-relative"
    raise ValueError(f"unsupported include expression: {expression.strip()}")


def scan() -> tuple[list[Asset], list[str]]:
    assets: list[Asset] = []
    errors: list[str] = []
    src_root = WORKSPACE / "crates"
    external_tests = _external_test_modules(src_root)
    for source in sorted(src_root.rglob("*.rs")):
        if "src" not in source.parts or source.resolve() in external_tests:
            continue
        text = _strip_cfg_test_items(source.read_text(encoding="utf-8", errors="replace"))
        for match in MACRO.finditer(text):
            open_paren = match.end()
            while open_paren < len(text) and text[open_paren].isspace():
                open_paren += 1
            if open_paren >= len(text) or text[open_paren] != "(":
                continue
            parsed = _balanced_expression(text, open_paren)
            if parsed is None:
                errors.append(f"{source}: unterminated include macro")
                continue
            expression, _ = parsed
            try:
                target, _resolution = _resolve_asset(source, expression)
            except ValueError as error:
                errors.append(f"{source}: {error}")
                continue
            if not target.is_file():
                errors.append(f"{source}: missing compile-time asset {target}")
                continue
            crate = _crate_root(source)
            try:
                target.relative_to(crate)
                scope = "crate-local"
            except ValueError:
                try:
                    target.relative_to(WORKSPACE)
                    scope = "workspace-external"
                except ValueError:
                    scope = "outside-workspace"
                    errors.append(f"{source}: asset escapes workspace: {target}")
            line = text.count("\n", 0, match.start()) + 1
            assets.append(
                Asset(source, match.group(0).strip(), expression, target, scope, line)
            )
    return assets, errors


LICENSE_NAMES = ("LICENSE", "COPYING", "NOTICE")
LICENSE_MISSING = "未标明（需人工确认）"
RISK_NONE = "无（源码内）"
RISK_SHIP = "需随包分发（>1KiB 或二进制）"
SIZE_LIMIT = 1024
BINARY_SAMPLE = 8192


def _relative(path: Path) -> str:
    return path.relative_to(WORKSPACE).as_posix()


def _reference_kind(macro: str) -> str:
    normalized = macro.replace(" ", "")
    if normalized.startswith("include_str!"):
        return "include_str!"
    if normalized.startswith("include_bytes!"):
        return "include_bytes!"
    return "其他"


def _license_candidates(directory: Path) -> list[Path]:
    if not directory.is_dir():
        return []
    found: list[Path] = []
    for entry in sorted(directory.iterdir(), key=lambda item: item.name):
        if not entry.is_file():
            continue
        name = entry.name.upper()
        if name in LICENSE_NAMES:
            found.append(entry)
            continue
        if any(
            name.startswith(f"{base}.") or name.startswith(f"{base}-")
            for base in LICENSE_NAMES
        ):
            found.append(entry)
    return found


def find_license(target: Path) -> str:
    """Return the nearest LICENSE/COPYING/NOTICE reference or the missing marker."""
    for directory in (target.parent, *target.parent.parents):
        try:
            directory.relative_to(WORKSPACE)
        except ValueError:
            break
        candidates = _license_candidates(directory)
        if candidates:
            return f"见 {_relative(candidates[0])}"
        if directory == WORKSPACE:
            break
    return LICENSE_MISSING


def redistribution_risk(target: Path, size: int) -> str:
    if size > SIZE_LIMIT:
        return RISK_SHIP
    head = target.read_bytes()[:BINARY_SAMPLE]
    if b"\x00" in head:
        return RISK_SHIP
    try:
        head.decode("utf-8")
    except UnicodeDecodeError:
        return RISK_SHIP
    return RISK_NONE


def build_manifest(assets: list[Asset]) -> dict[str, object]:
    grouped: dict[Path, list[Asset]] = {}
    for asset in assets:
        grouped.setdefault(asset.target, []).append(asset)
    rows: list[dict[str, object]] = []
    for target in sorted(grouped, key=_relative):
        references = sorted(grouped[target], key=lambda item: (_relative(item.source), item.line))
        size = target.stat().st_size
        digest = hashlib.sha256(target.read_bytes()).hexdigest()
        crate_names: list[str] = []
        for asset in references:
            name = _crate_root(asset.source).name
            if name not in crate_names:
                crate_names.append(name)
        license_note = find_license(target)
        rows.append(
            {
                "path": _relative(target),
                "scope": references[0].scope,
                "crate": crate_names[0],
                "crates": crate_names,
                "size_bytes": size,
                "sha256": digest,
                "sha256_12": digest[:12],
                "license": {
                    "judgement": license_note,
                    "path": None
                    if license_note == LICENSE_MISSING
                    else license_note[len("见 ") :],
                },
                "redistribution": redistribution_risk(target, size),
                "references": [
                    {
                        "file": _relative(asset.source),
                        "line": asset.line,
                        "kind": _reference_kind(asset.macro),
                        "expression": asset.expression,
                    }
                    for asset in references
                ],
            }
        )
    local = [row for row in rows if row["scope"] == "crate-local"]
    external = [row for row in rows if row["scope"] == "workspace-external"]
    return {
        "schema": "rip-compile-asset-manifest/1",
        "workspace": str(WORKSPACE),
        "summary": {
            "references": len(assets),
            "unique_assets": len(rows),
            "crate_local_assets": len(local),
            "workspace_external_assets": len(external),
            "missing_license": sum(1 for row in rows if row["license"]["judgement"] == LICENSE_MISSING),
            "needs_shipping": sum(1 for row in rows if row["redistribution"] == RISK_SHIP),
        },
        "assets": rows,
    }


def render_markdown(manifest: dict[str, object]) -> str:
    summary = manifest["summary"]
    rows = manifest["assets"]
    lines = [
        "# RIP Core 编译期资源清单（E8.4）",
        "",
        "> 本文件由 `scripts/core_compile_asset_audit.py --manifest` 生成，请勿手改。"
        "重新生成：",
        "> `python3 scripts/core_compile_asset_audit.py --manifest docs/api/COMPILE-ASSET-MANIFEST.md "
        "--json docs/api/compile-asset-manifest.json`",
        "",
        "## 汇总",
        "",
        "| 项 | 数量 |",
        "|---|---:|",
        f"| 编译期引用（include_str!/include_bytes!） | {summary['references']} |",
        f"| 唯一资源文件（清单行数） | {summary['unique_assets']} |",
        f"| 其中 crate-local | {summary['crate_local_assets']} |",
        f"| 其中 workspace-external | {summary['workspace_external_assets']} |",
        f"| 许可证未标明（需人工确认） | {summary['missing_license']} |",
        f"| 需随包分发（>1KiB 或二进制） | {summary['needs_shipping']} |",
        "",
        "## 清单",
        "",
        "| 资源相对路径 | 引用点(file:line) | 引用方式 | 字节数 | sha256 前 12 位 | 归属 crate | 许可证判定 | 再分发风险 |",
        "|---|---|---|---:|---|---|---|---|",
    ]
    for row in rows:
        refs = "<br>".join(
            f"{ref['file']}:{ref['line']}" for ref in row["references"]
        )
        kinds = "<br>".join(
            sorted({ref["kind"] for ref in row["references"]})
        )
        lines.append(
            "| {path} | {refs} | {kinds} | {size} | `{sha}` | {crate} | {license} | {risk} |".format(
                path=row["path"],
                refs=refs,
                kinds=kinds,
                size=row["size_bytes"],
                sha=row["sha256_12"],
                crate=row["crate"],
                license=row["license"]["judgement"],
                risk=row["redistribution"],
            )
        )
    lines += [
        "",
        "## 判据",
        "",
        f"- 许可证：从资源所在目录逐级向上到仓库根，取第一个 `LICENSE` / `COPYING` / `NOTICE`"
        f"（含 `LICENSE.*`、`LICENSE-*` 变体）；找到记 `见 <路径>`，否则记 `{LICENSE_MISSING}`。"
        "不从 Cargo.toml 推断许可证名。",
        f"- 再分发风险：文件字节数 > {SIZE_LIMIT}，或前 {BINARY_SAMPLE} 字节含 NUL / 不是合法 UTF-8，"
        f"记 `{RISK_SHIP}`；否则记 `{RISK_NONE}`。",
        "- 引用点只统计生产代码：`#[cfg(test)]` 的 inline 模块/函数与 `#[cfg(test)] mod x;` 外置测试模块不计入。",
        "- 归属 crate 取引用该资源的生产代码所在 crate；同一资源被多个 crate 引用时列首个并保留全部于 JSON `crates` 字段。",
        "",
    ]
    return "\n".join(lines)


def write_outputs(manifest: dict[str, object], manifest_path: Path | None, json_path: Path | None) -> None:
    if manifest_path is not None:
        manifest_path.parent.mkdir(parents=True, exist_ok=True)
        manifest_path.write_text(render_markdown(manifest), encoding="utf-8")
        print(f"COMPILE_ASSET_MANIFEST={manifest_path}")
    if json_path is not None:
        json_path.parent.mkdir(parents=True, exist_ok=True)
        json_path.write_text(
            json.dumps(manifest, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
            encoding="utf-8",
        )
        print(f"COMPILE_ASSET_MANIFEST_JSON={json_path}")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--verbose", action="store_true")
    parser.add_argument(
        "--manifest",
        type=Path,
        default=None,
        help="write the auditable Markdown manifest to this path (additive)",
    )
    parser.add_argument(
        "--json",
        type=Path,
        default=None,
        help="write the machine-readable manifest JSON to this path (additive)",
    )
    args = parser.parse_args()
    assets, errors = scan()
    local = [asset for asset in assets if asset.scope == "crate-local"]
    external = [asset for asset in assets if asset.scope == "workspace-external"]
    unique_external = {asset.target for asset in external}
    print(
        f"CORE_COMPILE_ASSETS: {len(assets)} resolved "
        f"({len(local)} crate-local, {len(external)} workspace-external references, "
        f"{len(unique_external)} unique workspace assets)"
    )
    grouped: dict[str, list[Asset]] = {}
    for asset in external:
        grouped.setdefault(asset.source.relative_to(WORKSPACE).as_posix(), []).append(asset)
    for source, rows in sorted(grouped.items()):
        targets = sorted({row.target.relative_to(WORKSPACE).as_posix() for row in rows})
        print(f"  {source}")
        for target in targets:
            print(f"    -> {target}")
    if args.verbose:
        for asset in local:
            print(
                f"  local {asset.source.relative_to(WORKSPACE)} "
                f"-> {asset.target.relative_to(WORKSPACE)}"
            )
    for error in errors:
        print(f"ERROR: {error}", file=sys.stderr)
    if errors:
        print(f"CORE_COMPILE_ASSETS=FAIL ({len(errors)} errors)")
        return 1
    if args.manifest is not None or args.json is not None:
        manifest = build_manifest(assets)
        write_outputs(manifest, args.manifest, args.json)
        summary = manifest["summary"]
        print(
            f"CORE_COMPILE_ASSET_MANIFEST: {summary['unique_assets']} unique assets "
            f"({summary['workspace_external_assets']} workspace-external, "
            f"{summary['crate_local_assets']} crate-local), "
            f"{summary['needs_shipping']} need shipping, "
            f"{summary['missing_license']} missing license marker"
        )
    print("CORE_COMPILE_ASSETS=PASS")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
