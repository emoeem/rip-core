#!/usr/bin/env python3
"""上下文折叠经济学报告（P4：`context_fold` 账本的可复算口径）。

只读 SQLite；只用标准库（`python3 -I` 可跑，零安装红线）。

为什么需要它：折叠一旦开始自我欺骗，最常见的形态是"折叠了很多次"而
`repay_tokens`（摘要自身的成本）已经把省下的吃回去。本脚本把三类数摆在一起：

1. **省下的**：`context_fold.saved_tokens` 之和（区间原文 − 摘要）；
2. **要还的**：`context_fold.repay_tokens` 之和（再读一次摘要的成本）；
3. **已经还过的**：`context_fold_restore` 的行数 × 该折叠的 `repay_tokens`
   （每次还原都是把摘要重新付一遍）。

综合回本：`ceil(repay / saved)`，`saved = 0` 记 `inf`。**只报告，不改库。**

用法：
    python3 -I scripts/context_econ.py --db /path/platform.db
    python3 -I scripts/context_econ.py --db /path/platform.db --json
    python3 -I scripts/context_econ.py --self-test      # 内存库自证算法

退出码：0 正常；2 库文件不存在或读不动；3 自证失败。
"""

from __future__ import annotations

import argparse
import json
import math
import sqlite3
import sys
from dataclasses import dataclass, field
from pathlib import Path


@dataclass
class FoldRow:
    fold_id: str
    workspace_id: str
    manifest_id: str
    from_seq: int
    to_seq: int
    saved_tokens: int
    repay_tokens: int
    restored: int = 0


@dataclass
class EconReport:
    folds: list[FoldRow] = field(default_factory=list)
    restored_rows: int = 0

    @property
    def total_saved(self) -> int:
        return sum(r.saved_tokens for r in self.folds)

    @property
    def total_repay(self) -> int:
        return sum(r.repay_tokens for r in self.folds)

    @property
    def restored_cost(self) -> int:
        return sum(r.repay_tokens * r.restored for r in self.folds)

    @property
    def net_saved(self) -> int:
        return self.total_saved - self.restored_cost

    @property
    def breakeven_turns(self) -> float:
        if self.total_saved == 0:
            return math.inf
        return math.ceil(self.total_repay / self.total_saved) or 1

    def by_manifest(self) -> list[dict]:
        bucket: dict[tuple[str, str], dict] = {}
        for r in self.folds:
            key = (r.workspace_id, r.manifest_id)
            slot = bucket.setdefault(
                key,
                {
                    "workspace_id": r.workspace_id,
                    "manifest_id": r.manifest_id,
                    "folds": 0,
                    "saved_tokens": 0,
                    "repay_tokens": 0,
                    "restored": 0,
                },
            )
            slot["folds"] += 1
            slot["saved_tokens"] += r.saved_tokens
            slot["repay_tokens"] += r.repay_tokens
            slot["restored"] += r.restored
        out = []
        for slot in bucket.values():
            saved = slot["saved_tokens"]
            slot["breakeven_turns"] = (
                math.inf if saved == 0 else math.ceil(slot["repay_tokens"] / saved) or 1
            )
            out.append(slot)
        out.sort(key=lambda s: (-s["saved_tokens"], s["workspace_id"], s["manifest_id"]))
        return out


def load_report(db: Path) -> EconReport:
    conn = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
    try:
        report = EconReport()
        has_fold = conn.execute(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='context_fold'"
        ).fetchone()
        if not has_fold:
            return report
        restored: dict[str, int] = {}
        has_restore = conn.execute(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='context_fold_restore'"
        ).fetchone()
        if has_restore:
            for fold_id, count in conn.execute(
                "SELECT fold_id, COUNT(*) FROM context_fold_restore GROUP BY fold_id"
            ):
                restored[fold_id] = count
            report.restored_rows = sum(restored.values())
        rows = conn.execute(
            "SELECT fold_id, workspace_id, manifest_id, from_seq, to_seq,"
            " saved_tokens, repay_tokens FROM context_fold ORDER BY workspace_id, from_seq"
        )
        for row in rows:
            report.folds.append(
                FoldRow(
                    fold_id=row[0],
                    workspace_id=row[1],
                    manifest_id=row[2],
                    from_seq=int(row[3]),
                    to_seq=int(row[4]),
                    saved_tokens=int(row[5]),
                    repay_tokens=int(row[6]),
                    restored=restored.get(row[0], 0),
                )
            )
        return report
    finally:
        conn.close()


def render_text(report: EconReport) -> str:
    if not report.folds:
        return "no folds recorded (context_fold empty or absent)"
    lines = [
        "context fold economics",
        f"  folds             {len(report.folds)}",
        f"  saved tokens      {report.total_saved}",
        f"  repay tokens      {report.total_repay}",
        f"  restored rows     {report.restored_rows} (repay {report.restored_cost})",
        f"  net saved         {report.net_saved}",
        f"  breakeven (turns) {report.breakeven_turns}",
        "",
        "  per manifest:",
    ]
    for slot in report.by_manifest():
        lines.append(
            "    {ws}/{mid}: folds={folds} saved={saved_tokens} repay={repay_tokens}"
            " restored={restored} breakeven={breakeven_turns}".format(**slot)
        )
    return "\n".join(lines)


def render_json(report: EconReport) -> str:
    payload = {
        "folds": len(report.folds),
        "saved_tokens": report.total_saved,
        "repay_tokens": report.total_repay,
        "restored_rows": report.restored_rows,
        "restored_cost": report.restored_cost,
        "net_saved": report.net_saved,
        "breakeven_turns": (
            None if math.isinf(report.breakeven_turns) else report.breakeven_turns
        ),
        "by_manifest": [
            {
                **slot,
                "breakeven_turns": (
                    None if math.isinf(slot["breakeven_turns"]) else slot["breakeven_turns"]
                ),
            }
            for slot in report.by_manifest()
        ],
    }
    return json.dumps(payload, ensure_ascii=False, indent=2)


# 与 migrations/001_init.sql:38 逐字同形（040 的 INSERT 需要 name/description/
# applied_at/applied_by 四列）。
SCHEMA_BOOTSTRAP = (
    "CREATE TABLE IF NOT EXISTS schema_version ("
    "version INTEGER PRIMARY KEY, name TEXT NOT NULL, description TEXT,"
    " applied_at TEXT NOT NULL, applied_by TEXT)"
)


def self_test() -> int:
    """用 `migrations/040_context_fold.sql` 建内存库，喂构造数据验算法。"""
    repo = Path(__file__).resolve().parent.parent
    ddl = repo / "migrations" / "040_context_fold.sql"
    if not ddl.exists():
        print(f"self-test: missing {ddl}", file=sys.stderr)
        return 3
    conn = sqlite3.connect(":memory:")
    try:
        conn.executescript(SCHEMA_BOOTSTRAP)
        conn.executescript(ddl.read_text(encoding="utf-8"))
        conn.executemany(
            "INSERT INTO context_fold (fold_id, workspace_id, manifest_id, from_seq, to_seq,"
            " summary_json, saved_tokens, repay_tokens, created_at) VALUES (?,?,?,?,?,?,?,?,?)",
            [
                ("fold-a", "ws-a", "ctxm-1", 0, 40, "{}", 3000, 400, "2026-12-11T00:00:00Z"),
                ("fold-b", "ws-a", "ctxm-1", 40, 80, "{}", 1000, 250, "2026-12-11T00:01:00Z"),
            ],
        )
        conn.execute(
            "INSERT INTO context_fold_restore (fold_id, workspace_id, restored_at)"
            " VALUES ('fold-a', 'ws-a', '2026-12-11T00:02:00Z')"
        )
        conn.commit()
    finally:
        conn.close()

    # 同一个 DDL 落到临时文件后可走真实 load_report 路径
    import tempfile

    with tempfile.TemporaryDirectory() as tmp:
        db = Path(tmp) / "econ.db"
        conn = sqlite3.connect(db)
        try:
            conn.executescript(SCHEMA_BOOTSTRAP)
            conn.executescript(ddl.read_text(encoding="utf-8"))
            conn.executemany(
                "INSERT INTO context_fold (fold_id, workspace_id, manifest_id, from_seq,"
                " to_seq, summary_json, saved_tokens, repay_tokens, created_at)"
                " VALUES (?,?,?,?,?,?,?,?,?)",
                [
                    ("fold-a", "ws-a", "ctxm-1", 0, 40, "{}", 3000, 400, "t"),
                    ("fold-b", "ws-a", "ctxm-1", 40, 80, "{}", 1000, 250, "t"),
                ],
            )
            conn.execute(
                "INSERT INTO context_fold_restore (fold_id, workspace_id, restored_at)"
                " VALUES ('fold-a', 'ws-a', 't')"
            )
            conn.commit()
        finally:
            conn.close()

        report = load_report(db)
        checks = {
            "folds": len(report.folds) == 2,
            "saved": report.total_saved == 4000,
            "repay": report.total_repay == 650,
            "restored_cost": report.restored_cost == 400,
            "net_saved": report.net_saved == 3600,
            "breakeven": report.breakeven_turns == 1,
            "manifest_folds": report.by_manifest()[0]["folds"] == 2,
        }
        failed = [name for name, ok in checks.items() if not ok]
        if failed:
            print(f"self-test FAILED: {failed}; {render_text(report)}", file=sys.stderr)
            return 3
        print("self-test ok: " + ", ".join(sorted(checks)))
        return 0


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="context fold economics (read-only)")
    ap.add_argument("--db", type=Path, help="sqlite database path (read-only open)")
    ap.add_argument("--json", action="store_true", help="emit JSON instead of text")
    ap.add_argument("--self-test", action="store_true", help="verify the arithmetic offline")
    args = ap.parse_args(argv)

    if args.self_test:
        return self_test()
    if not args.db:
        ap.error("--db is required (or use --self-test)")
    if not args.db.exists():
        print(f"db not found: {args.db}", file=sys.stderr)
        return 2
    try:
        report = load_report(args.db)
    except sqlite3.Error as exc:
        print(f"sqlite error: {exc}", file=sys.stderr)
        return 2
    print(render_json(report) if args.json else render_text(report))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
