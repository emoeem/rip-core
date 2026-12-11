#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""生成 / 校验跨 crate 统一错误码表（A3）。

码空间：`rip.<域>.<枚举>.<变体>`，枚举与变体用 Rust 标识符的 snake_case。
真源是**源码里的 `pub enum *Error`**，本脚本从源码抽出来生成两份产物：

  crates/error-codes/catalog/error-codes.json   人读 + 工具读的码表
  crates/error-codes/src/generated_catalog.rs   编译期静态表（include! 进 lib.rs）

用法：
    python3 scripts/generate_error_catalog.py            # 重新生成
    python3 scripts/generate_error_catalog.py --check     # 只校验是否与源码一致（CI/门禁用）
    python3 scripts/generate_error_catalog.py --check --json

`--check` 不一致时非零退出并逐条列出「源码新增 / 码表多余 / 类别变化」，
不写任何文件——门禁只判定，不替人改码表。
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
CRATES = REPO_ROOT / "crates"
CATALOG = REPO_ROOT / "crates" / "error-codes" / "catalog" / "error-codes.json"
GENERATED = REPO_ROOT / "crates" / "error-codes" / "src" / "generated_catalog.rs"

# crate 目录 → 码空间里的域。新增 crate 必须在这里登记（否则用目录名兜底，
# 而兜底名里带下划线会让 check 报 AREA 违规，逼你显式登记）。
AREA: dict[str, str] = {
    "agent-engine": "agent",
    "audit-engine": "audit",
    "api-inventory": "apiinv",
    "context-broker": "context",
    "database": "db",
    "document-router": "doc",
    "domain": "domain",
    "intel-db": "intel",
    "knowledge-contracts": "knowledge",
    "knowledge-orchestrator": "knowledgeorch",
    "mcp-server": "mcp",
    "memory-plane": "memory",
    "observability": "obs",
    "plugin-orchestrator": "pluginorch",
    "plugin-registry": "pluginreg",
    "plugin-runtime": "plugin",
    "quality-engine": "quality",
    "registry-plane": "registry",
    "report-engine": "report",
    "research-engine": "research",
    "resource-engine": "resource",
    "rollout": "rollout",
    "rp-mcp-parity": "mcpparity",
    "rtis-kit": "rtis-kit",
    "rtis-search": "rtis-search",
    "runner-contracts": "runner",
    "runtime-gateway": "gateway",
    "search-engine": "search",
    "tool-engine": "tool",
    "tool-registry": "toolreg",
    "unified-search": "usearch",
    "verification-engine": "verify",
    "workflow-engine": "workflow",
    "wsw-message": "wsw-msg",
    "wsw-poc": "wsw-poc",
    "wsw-runtime": "wsw-rt",
}

# 变体名 → 类别。显式表优先于关键词推断：关键词只能猜，语义要人定。
EXACT: dict[str, str] = {
    "io": "unavailable",
    "db": "unavailable",
    "not_found": "not_found",
    "illegal_transition": "conflict",
    # run 被另一个推进者持有（043 租约）：是"当前状态冲突"，不是实现缺陷。
    # 归 internal 会误导运维去报警查 bug，实际处置是稍后重试。
    "run_leased": "conflict",
    "cycle_detected": "validation",
    "full": "unavailable",
    "not_running": "unavailable",
    "not_startable": "unavailable",
    "version": "conflict",
    "run_not_found": "not_found",
    "not_claimable": "conflict",
    "not_claimer": "permission",
    "engine": "unavailable",
    "index_not_ready": "unavailable",
    "no_runner_registered": "unavailable",
    "definition": "not_found",
    "probe_failed": "internal",
    "envelope": "validation",
    "domain": "validation",
    "exec": "internal",
    "migration_name": "validation",
    "rcgen": "internal",
    "non_loopback": "validation",
    "config": "validation",
    "ca": "internal",
    "state": "validation",
    "internal": "internal",
    "read": "unavailable",
    "source": "unavailable",
    "workspace": "validation",
    "plan": "validation",
    "broker": "unavailable",
    "tool": "unavailable",
    "content_length_with_chunked": "validation",
    "not_request": "validation",
    "not_response": "validation",
    "trailers_require_chunked": "validation",
    "job_state": "validation",
    "job_terminal": "conflict",
    "job_not_found": "not_found",
    "input_too_large": "validation",
    "unknown_op": "validation",
    "estimate_overflow": "conflict",
    "json": "validation",
    "payload_source": "validation",
    "selector_marker_conflict": "conflict",
    "selector_target_missing": "not_found",
    "conflict": "conflict",
    "dependency_not_completed": "conflict",
    "need_review": "conflict",
    "missing": "not_found",
    "unknown_node": "not_found",
    "unknown_uri": "not_found",
    "scope": "permission",
    "capability": "permission",
    "policy": "permission",
    "budget": "permission",
    "auth": "permission",
    "trust": "permission",
    "permission": "permission",
    "timeout": "timeout",
    "expired": "timeout",
    "cancel": "cancelled",
    "abort": "cancelled",
    "pg": "unavailable",
    "database": "unavailable",
    "progress_rate_limited": "timeout",
    "legacy_import": "validation",
    "node_not_startable": "validation",
    "meta_json": "validation",
    "header_limit": "validation",
    "body_limit": "validation",
}

RULES: tuple[tuple[str, tuple[str, ...]], ...] = (
    ("not_found", ("notfound", "unknown", "missing")),
    ("conflict", ("duplicate", "already", "exists", "cas", "idempot", "drift",
                  "mismatch", "immutable", "frozen", "stale", "overflow", "exceeded")),
    ("permission", ("permission", "denied", "unauthorized", "forbidden")),
    ("timeout", ("timeout", "timedout", "deadline")),
    ("cancelled", ("cancelled", "canceled")),
    ("unavailable", ("unavailable", "notready", "busy", "unreachable", "network",
                     "connect", "bind", "listen", "send", "recv", "tls", "persist",
                     "storage", "sqlite", "pool", "queue", "stuck", "restore", "backup",
                     "migrate")),
    ("validation", ("invalid", "bad", "malformed", "parse", "schema", "validation",
                    "rejected", "unsupported", "decode", "encode", "serialize",
                    "deserialize", "contract", "spec", "type", "range", "empty",
                    "toolong", "toolarge", "field", "uri", "marker", "estimate", "input")),
)

CLASSES = ("validation", "not_found", "conflict", "permission", "timeout", "cancelled",
           "unavailable", "internal")
AREA_RE = re.compile(r"^[a-z][a-z0-9-]*$")
RUST_IDENT_RE = re.compile(r"^[a-z][a-z0-9_]*$")


def snake(name: str) -> str:
    return re.sub(r"(?<!^)(?=[A-Z])", "_", name).lower()


def classify(area: str, variant: str) -> str:
    if variant in EXACT:
        return EXACT[variant]
    for cls, kws in RULES:
        if any(kw in variant for kw in kws):
            return cls
    return "internal"


def enum_variants(text: str) -> list[tuple[str, list[str]]]:
    """抽 `pub enum XxxError { ... }` 的变体名（按出现顺序）。"""
    out: list[tuple[str, list[str]]] = []
    for m in re.finditer(r"pub enum (\w*Error)\s*\{", text):
        i = m.end()
        depth = 1
        j = i
        while depth and j < len(text):
            if text[j] == "{":
                depth += 1
            elif text[j] == "}":
                depth -= 1
            j += 1
        body = text[i:j]
        out.append((m.group(1), re.findall(r"^    ([A-Z]\w*)", body, re.MULTILINE)))
    return out


def scan() -> list[dict]:
    seen: set[tuple[str, str, str]] = set()
    entries: list[dict] = []
    for rs in sorted(CRATES.rglob("*.rs")):
        parts = rs.relative_to(CRATES).parts
        if len(parts) < 3 or parts[1] != "src":
            continue
        crate_dir = parts[0]
        # 未登记就用目录名原样兜底：带下划线会被 AREA_RE 判违规，逼你显式登记。
        area = AREA.get(crate_dir, crate_dir)
        for enum, variants in enum_variants(rs.read_text(encoding="utf-8", errors="ignore")):
            for v in variants:
                key = (area, snake(enum), snake(v))
                if key in seen:
                    continue
                seen.add(key)
                entries.append({
                    "code": f"rip.{key[0]}.{key[1]}.{key[2]}",
                    "area": key[0],
                    "enum": key[1],
                    "variant": key[2],
                    "class": classify(key[0], key[2]),
                    "crate": crate_dir,
                })
    entries.sort(key=lambda e: e["code"])
    return entries


def render_json(entries: list[dict]) -> str:
    doc = {
        "schema": 1,
        "generatedBy": "scripts/generate_error_catalog.py",
        "rule": "code = rip.<area>.<enum>.<variant>；enum/variant 为 Rust 标识符的 snake_case",
        "count": len(entries),
        "codes": entries,
    }
    return json.dumps(doc, ensure_ascii=False, indent=1) + "\n"


RUST_CLASS = {
    "validation": "Validation",
    "not_found": "NotFound",
    "conflict": "Conflict",
    "permission": "Permission",
    "timeout": "Timeout",
    "cancelled": "Cancelled",
    "unavailable": "Unavailable",
    "internal": "Internal",
}


def render_rust(entries: list[dict]) -> str:
    lines = [
        "// @generated by scripts/generate_error_catalog.py —— 不要手改，改脚本后重跑。",
        f"// 共 {len(entries)} 条；码空间 rip.<域>.<枚举>.<变体>。",
        "",
        "pub(crate) static CATALOG: &[CatalogEntry] = &[",
    ]
    for e in entries:
        lines.append(
            '    CatalogEntry { code: "%s", area: "%s", enum_name: "%s", variant: "%s", '
            'class: Class::%s, crate_name: "%s" },'
            % (e["code"], e["area"], e["enum"], e["variant"], RUST_CLASS[e["class"]], e["crate"])
        )
    lines += ["];", ""]
    return "\n".join(lines)


def main() -> int:
    ap = argparse.ArgumentParser(description="A3 跨 crate 统一错误码表生成/校验")
    ap.add_argument("--check", action="store_true", help="只校验生成的码表与源码是否一致（不写文件）")
    ap.add_argument("--json", action="store_true", help="机器可读输出")
    args = ap.parse_args()

    entries = scan()
    problems: list[str] = []
    for e in entries:
        if not AREA_RE.match(e["area"]):
            problems.append(f"[AREA] {e['code']}：域 `{e['area']}` 不合规（需小写字母/数字/连字符，"
                            f"且应在 scripts/generate_error_catalog.py 的 AREA 表里登记）")
        if not RUST_IDENT_RE.match(e["enum"]) or not RUST_IDENT_RE.match(e["variant"]):
            problems.append(f"[IDENT] {e['code']}：枚举/变体不是 snake_case 标识符")
        if e["class"] not in CLASSES:
            problems.append(f"[CLASS] {e['code']}：类别 `{e['class']}` 不在封闭集合内")
    if problems:
        for p in problems:
            print(p, file=sys.stderr)
        return 1

    want_json = render_json(entries)
    want_rust = render_rust(entries)

    if args.check:
        diffs: list[str] = []
        old = json.loads(CATALOG.read_text(encoding="utf-8")) if CATALOG.exists() else {"codes": []}
        old_map = {c["code"]: c for c in old.get("codes", [])}
        new_map = {e["code"]: e for e in entries}
        for code in sorted(set(new_map) - set(old_map)):
            diffs.append(f"[新增] {code}（{new_map[code]['crate']}，class={new_map[code]['class']}）")
        for code in sorted(set(old_map) - set(new_map)):
            diffs.append(f"[多余] {code}：源码里已没有这个变体")
        for code in sorted(set(old_map) & set(new_map)):
            if old_map[code].get("class") != new_map[code]["class"]:
                diffs.append(f"[类别变化] {code}：{old_map[code].get('class')} → {new_map[code]['class']}")
        if CATALOG.exists() and CATALOG.read_text(encoding="utf-8") != want_json:
            diffs.append(f"[文件漂移] {CATALOG.relative_to(REPO_ROOT)} 与源码不一致（重跑脚本）")
        if GENERATED.exists() and GENERATED.read_text(encoding="utf-8") != want_rust:
            diffs.append(f"[文件漂移] {GENERATED.relative_to(REPO_ROOT)} 与源码不一致（重跑脚本）")
        if not GENERATED.exists():
            diffs.append(f"[缺失] {GENERATED.relative_to(REPO_ROOT)} 不存在")
        ok = not diffs
        if args.json:
            print(json.dumps({"ok": ok, "count": len(entries), "diffs": diffs},
                             ensure_ascii=False, indent=2))
        elif ok:
            print(f"error_catalog: OK —— {len(entries)} 条码表与源码一致")
        else:
            print(f"error_catalog: FAIL —— {len(diffs)} 处不一致（码表 {len(old_map)} 条 / 源码 {len(entries)} 条）")
            for d in diffs[:40]:
                print(f"    {d}")
        return 0 if ok else 1

    CATALOG.parent.mkdir(parents=True, exist_ok=True)
    GENERATED.parent.mkdir(parents=True, exist_ok=True)
    CATALOG.write_text(want_json, encoding="utf-8")
    GENERATED.write_text(want_rust, encoding="utf-8")
    print(f"error_catalog: 写入 {len(entries)} 条 → "
          f"{CATALOG.relative_to(REPO_ROOT)}、{GENERATED.relative_to(REPO_ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
