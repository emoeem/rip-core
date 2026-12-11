#!/usr/bin/env python3
"""RIP public API inventory (E8.1, read-only).

Walks every workspace crate and records, per crate:
  - package identity: name, version, edition, rust-version (MSRV), license,
    publish flag, crate-type
  - declared cargo features and their default set
  - public surface counts and the actual item list
    (modules / structs / enums / traits / fns / consts / type aliases /
     static / unions), extracted from `src/**/*.rs`
  - error types (public enums/structs whose name ends in `Error`, plus
     `Result<_, X>` aliases)
  - runtime dependency list (non-dev, non-build)
  - stability class taken from `stability = "..."` in package metadata when
    present, else `experimental` (nothing in this repo is published as stable)

Usage:
  scripts/api_inventory.py                # human table + summary
  scripts/api_inventory.py --json PATH    # write machine-readable inventory
  scripts/api_inventory.py --markdown PATH

The scan is intentionally lexical: it reads `pub` item declarations, not
rustdoc JSON. It answers "what does this crate expose and what does it depend
on", not "what is the exact resolved type signature". `--markdown` output is
the E8.1 deliverable; the coarse signature baseline lives in
`scripts/public_api_snapshot.py`.
"""
from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[1]

ITEM_RE = re.compile(
    r"^\s*pub(?:\s*\([^)]*\))?\s+"
    r"(?:(?:unsafe|async|extern\s+\"[^\"]*\")\s+)*"
    r"(?:const\s+)?"
    r"(?P<kind>mod|struct|enum|trait|fn|const|static|type|union)\s+"
    r"(?P<name>[A-Za-z_][A-Za-z0-9_]*)"
    , re.M
)
BLOCK_COMMENT_RE = re.compile(r"/\*.*?\*/", re.S)
LINE_COMMENT_RE = re.compile(r"//[^\n]*")


def strip_comments(source: str) -> str:
    source = BLOCK_COMMENT_RE.sub("", source)
    return LINE_COMMENT_RE.sub("", source)


def crate_manifests() -> list[Path]:
    manifests = []
    for path in sorted(ROOT.rglob("Cargo.toml")):
        rel = path.relative_to(ROOT)
        if any(
            part in {"target", "vendor", "legacy", "sources-snapshot", "fixtures", "node_modules",
                     "experiments", "probe-cargo"}
            for part in rel.parts
        ):
            continue
        text = path.read_text(encoding="utf-8", errors="replace")
        if "[package]" not in text:
            continue
        if 'workspace = true' in text and "[package]" not in text.split("[workspace]")[0]:
            pass
        manifests.append(path)
    return manifests


def workspace_package() -> dict[str, str]:
    """Read `[workspace.package]` defaults that crates inherit via `x.workspace = true`."""
    root = ROOT / "Cargo.toml"
    out: dict[str, str] = {}
    if not root.is_file():
        return out
    section = ""
    for raw in root.read_text(encoding="utf-8", errors="replace").splitlines():
        line = raw.split("#", 1)[0].rstrip()
        if not line.strip():
            continue
        if line.startswith("[") and line.strip().endswith("]"):
            section = line.strip().strip("[]")
            continue
        if section != "workspace.package" or "=" not in line:
            continue
        key, _, value = line.partition("=")
        out[key.strip()] = value.strip().strip('"')
    return out


def parse_toml_min(path: Path) -> dict[str, Any]:
    """Minimal TOML reader for the keys this inventory needs.

    Full TOML is not needed and `tomllib` would be the only alternative
    (Python 3.11+). This keeps the script runnable on the repo's 3.10 floor.
    """
    text = path.read_text(encoding="utf-8", errors="replace")
    data: dict[str, Any] = {"package": {}, "features": {}, "dependencies": []}
    section = ""
    in_deps = False
    for raw in text.splitlines():
        line = raw.split("#", 1)[0].rstrip()
        if not line.strip():
            continue
        if line.startswith("[") and line.strip().endswith("]"):
            header = line.strip().strip("[]")
            section = header
            in_deps = header in {"dependencies", "dev-dependencies", "build-dependencies"}
            if section.startswith("target."):
                in_deps = section.endswith("dependencies")
            continue
        if "=" not in line:
            continue
        key, _, value = line.partition("=")
        key = key.strip().strip('"')
        value = value.strip()
        if section == "package":
            if key.endswith(".workspace"):
                data["package"][key[: -len(".workspace")]] = "<workspace>"
            else:
                data["package"][key] = value.strip('"')
        elif section == "features":
            data["features"][key] = value
        elif in_deps and section == "dependencies":
            dep_key = key
            data["dependencies"].append(dep_key)
    return data


def classify_fallback(stability: str | None, publish: str | None) -> str:
    if stability:
        return stability
    if publish in {"false", "False"}:
        return "experimental"
    return "experimental"


def scan_crate(manifest: Path) -> dict[str, Any]:
    meta = parse_toml_min(manifest)
    pkg = dict(meta["package"])
    inherited = workspace_package()
    for field in ("version", "edition", "rust-version", "authors", "license"):
        if pkg.get(field) == "<workspace>" and field in inherited:
            pkg[field] = inherited[field]
    crate_dir = manifest.parent
    src = crate_dir / "src"
    items: dict[str, list[str]] = {}
    errors: list[str] = []
    files: list[str] = []
    if src.is_dir():
        for rs in sorted(src.rglob("*.rs")):
            files.append(str(rs.relative_to(ROOT)))
            body = strip_comments(rs.read_text(encoding="utf-8", errors="replace"))
            mod_path = str(rs.relative_to(crate_dir).with_suffix(""))
            for match in ITEM_RE.finditer(body):
                kind = match.group("kind")
                name = match.group("name")
                entry = f"{mod_path}::{name}"
                items.setdefault(kind, []).append(entry)
                if (
                    kind in {"struct", "enum", "type", "trait"}
                    and (name.endswith("Error") or name.endswith("Errors"))
                ):
                    errors.append(entry)
    publish = pkg.get("publish")
    rust_version = pkg.get("rust-version") or pkg.get("rust_version")
    features = meta["features"]
    default_features = features.get("default", "")
    return {
        "name": pkg.get("name", crate_dir.name),
        "version": pkg.get("version", ""),
        "edition": pkg.get("edition", ""),
        "msrv": rust_version or None,
        "license": pkg.get("license") or None,
        "publish": publish or "unset",
        "stability": classify_fallback(pkg.get("stability"), publish),
        "features": sorted(features),
        "default_features": default_features,
        "runtime_dependencies": sorted(dict.fromkeys(meta["dependencies"])),
        "dependency_count": len(meta["dependencies"]),
        "source_files": len(files),
        "public_items": {k: sorted(v) for k, v in sorted(items.items())},
        "public_item_count": sum(len(v) for v in items.values()),
        "error_types": sorted(errors),
    }


def collect() -> dict[str, Any]:
    seen: set[Path] = set()
    crates = []
    for manifest in crate_manifests():
        resolved = manifest.resolve()
        if resolved in seen:
            continue
        seen.add(resolved)
        crates.append(scan_crate(resolved))
    crates.sort(key=lambda c: c["name"])
    return {
        "schema": "rip-public-api-inventory/1",
        "crate_count": len(crates),
        "total_public_items": sum(c["public_item_count"] for c in crates),
        "crates": crates,
    }


def render_markdown(inv: dict[str, Any]) -> str:
    lines = [
        "# RIP public API inventory (E8.1)",
        "",
        f"- crates: {inv['crate_count']}",
        f"- public items: {inv['total_public_items']}",
        "- generated by `scripts/api_inventory.py` (lexical scan of `src/**/*.rs`)",
        "",
        "| crate | ver | edition | MSRV | license | publish | stability | deps | pub items | features |",
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |",
    ]
    for c in inv["crates"]:
        lines.append(
            "| {name} | {version} | {edition} | {msrv} | {license} | {publish} | {stability} | {dependency_count} | {public_item_count} | {features} |".format(
                name=c["name"],
                version=c["version"] or "-",
                edition=c["edition"] or "-",
                msrv=c["msrv"] or "-",
                license=c["license"] or "-",
                publish=c["publish"],
                stability=c["stability"],
                dependency_count=c["dependency_count"],
                public_item_count=c["public_item_count"],
                features=", ".join(c["features"]) or "-",
            )
        )
    lines += ["", "## Detail", ""]
    for c in inv["crates"]:
        lines.append(f"### {c['name']} {c['version']}")
        lines.append("")
        lines.append(f"- files scanned: {c['source_files']}")
        lines.append(f"- runtime deps ({c['dependency_count']}): {', '.join(c['runtime_dependencies']) or '-'}")
        lines.append(f"- default features: {c['default_features'] or '-'}")
        lines.append(f"- error types: {', '.join(c['error_types']) or '-'}")
        for kind in ("mod", "struct", "enum", "trait", "fn", "const", "static", "type", "union"):
            names = c["public_items"].get(kind)
            if names:
                lines.append(f"- pub {kind} ({len(names)}): {', '.join(names)}")
        lines.append("")
    return "\n".join(lines) + "\n"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--json", help="write inventory JSON to PATH")
    ap.add_argument("--markdown", help="write inventory Markdown to PATH")
    args = ap.parse_args()
    inv = collect()
    if args.json:
        Path(args.json).write_text(json.dumps(inv, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        print(f"wrote {args.json}")
    if args.markdown:
        Path(args.markdown).write_text(render_markdown(inv), encoding="utf-8")
        print(f"wrote {args.markdown}")
    if not args.json and not args.markdown:
        print(f"crates: {inv['crate_count']}  public items: {inv['total_public_items']}")
        for c in inv["crates"]:
            print(
                f"  {c['name']:<24} v{c['version']:<8} pub={c['public_item_count']:<5} "
                f"deps={c['dependency_count']:<3} msrv={c['msrv'] or '-':<8} "
                f"license={c['license'] or '-':<12} {c['stability']}"
            )
    return 0


if __name__ == "__main__":
    sys.exit(main())
