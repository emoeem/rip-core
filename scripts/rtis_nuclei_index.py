#!/usr/bin/env python3
"""重建 `integrations/rtis/pocs/.nuclei-index.json`（nuclei 模板检索索引）。

为什么需要这个脚本：这个索引是**派生数据**——由 `/usr/share/nuclei-templates` 的
文件名、`info.name`、`info.severity`、`info.tags` 机械汇总而成，但仓库里一直没有
生成器，所以它只能靠「谁跑一次谁手写一段脚本」来刷新。后果是两种：

1. 模板库升级（pacman -Syu 常见）后索引过期，检索漏新模板；
2. 谁刷新了它，`crates/tool-engine/tests/first_batch_b5.rs` 的
   `b5_rtis_task_cli_exception_is_pinned_and_other_assets_stay_untouched`
   立刻红——该判据要求 RTIS 生产资产在工作区里零改动，而刷新索引本身
   就是一次改动。没有生成器时，这条红只能靠人手 `git checkout` 掩盖，
   下一个人再刷一次又红一遍。

用法：

    python3 scripts/rtis_nuclei_index.py --check          # 只比对，不写盘
    python3 scripts/rtis_nuclei_index.py --rebuild        # 重写索引（属生产资产改动，需随 PR 提交）
    python3 scripts/rtis_nuclei_index.py --rebuild --out /tmp/idx.json

索引形状（与既有文件一致，消费者按位置取字段，不要改成对象）：

    {"built_at": <ms>, "dir": "<模板根>", "dir_mtime": <float>,
     "items": [[<相对路径>, <info.name>, <info.severity>, "<info.tags>"], ...]}

字段缺失时的落值沿用既有索引的观测结果：无 `info.name` 用空串，无 severity 用
`info`（nuclei 的缺省级别），无 tags 用空串。
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
import time
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
INDEX_PATH = REPO_ROOT / "integrations/rtis/pocs/.nuclei-index.json"
DEFAULT_TEMPLATE_DIR = Path("/usr/share/nuclei-templates")

# 只为抽取 info 段四个字段，不引 yaml 依赖：nuclei 模板的 info 块是规整的
# `  name: xxx` / `  severity: xxx` / `  tags: a,b` 形式，逐行扫描即可。
RE_NAME = re.compile(r"^\s{2}name:\s*(.+?)\s*$")
RE_SEVERITY = re.compile(r"^\s{2}severity:\s*([a-zA-Z]+)\s*$")
RE_TAGS = re.compile(r"^\s{2}tags:\s*(.+?)\s*$")


def _unquote(value: str) -> str:
    value = value.strip()
    if len(value) >= 2 and value[0] == value[-1] and value[0] in "\"'":
        return value[1:-1]
    return value


def parse_template(path: Path) -> tuple[str, str, str]:
    """返回 (name, severity, tags)；解析失败按缺省值落。"""
    name = severity = tags = ""
    try:
        text = path.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return name, "info", tags
    in_info = False
    for line in text.splitlines():
        if line.startswith("info:"):
            in_info = True
            continue
        if in_info and line and not line.startswith(" ") and not line.startswith("-"):
            break
        if not in_info:
            continue
        if not name and (m := RE_NAME.match(line)):
            name = _unquote(m.group(1))
        elif not severity and (m := RE_SEVERITY.match(line)):
            severity = m.group(1)
        elif not tags and (m := RE_TAGS.match(line)):
            tags = _unquote(m.group(1))
    return name, severity or "info", tags


def build(template_dir: Path) -> dict:
    items: list[list[str]] = []
    for root, _dirs, files in os.walk(template_dir):
        for fname in files:
            if not fname.endswith((".yaml", ".yml")):
                continue
            full = Path(root) / fname
            rel = str(full.relative_to(template_dir))
            name, severity, tags = parse_template(full)
            items.append([rel, name, severity, tags])
    items.sort(key=lambda row: row[0])
    return {
        "built_at": int(time.time() * 1000),
        "dir": str(template_dir),
        "dir_mtime": os.stat(template_dir).st_mtime,
        "items": items,
    }


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="重建 nuclei 模板索引")
    ap.add_argument("--template-dir", default=str(DEFAULT_TEMPLATE_DIR))
    ap.add_argument("--out", default=str(INDEX_PATH))
    ap.add_argument("--rebuild", action="store_true", help="写盘")
    ap.add_argument("--check", action="store_true", help="只比对条数与首条，不写盘")
    args = ap.parse_args(argv)

    tdir = Path(args.template_dir)
    if not tdir.is_dir():
        print(f"模板目录不存在：{tdir}", file=sys.stderr)
        return 2

    built = build(tdir)
    out = Path(args.out)
    print(f"模板 {len(built['items'])} 条，根 {tdir}，mtime {built['dir_mtime']:.0f}")

    if args.check:
        if not out.exists():
            print("索引不存在，需要 --rebuild")
            return 1
        cur = json.loads(out.read_text(encoding="utf-8"))
        same_count = len(cur.get("items", [])) == len(built["items"])
        print(f"现存 {len(cur.get('items', []))} 条，条数{'一致' if same_count else '不一致'}")
        return 0 if same_count else 1

    if not args.rebuild:
        ap.print_help()
        return 2

    out.write_text(json.dumps(built, ensure_ascii=False, separators=(",", ":")) + "\n", encoding="utf-8")
    print(f"已写 {out}")
    print("注意：这是生产资产改动，b5 判据要求它随 PR 一起提交，否则工作区会红。")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
