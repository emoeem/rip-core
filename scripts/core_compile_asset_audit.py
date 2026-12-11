#!/usr/bin/env python3
"""Audit production Rust include_str!/include_bytes! asset dependencies."""

from __future__ import annotations

import argparse
import ast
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
            assets.append(Asset(source, match.group(0).strip(), expression, target, scope))
    return assets, errors


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--verbose", action="store_true")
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
    print("CORE_COMPILE_ASSETS=PASS")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
