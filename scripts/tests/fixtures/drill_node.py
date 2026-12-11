#!/usr/bin/env python3
"""R9 崩溃演练节点体：写一行台账 → 睡 N 秒 → 再写一行收尾（只读语义之外的唯一副作用是台账追加）。

用法（经 scripts/rip_cli_worker.py 薄包装，argv 由 manifest input.args 原样传入）:
    drill_node.py <ledger> <tag> <sleep_seconds>

台账行格式: `<tag> <pid> <utc_ms> <stage>`，stage ∈ {begin, end}。
`begin` 在睡眠前落盘并 fsync，所以进程被 SIGKILL 时能证明「节点已经开始过」；
`end` 只有跑完才写，用它区分「跑完」和「被杀」。
"""
from __future__ import annotations

import os
import sys
import time


def main(argv: list[str]) -> int:
    if len(argv) != 3:
        print(f"usage: drill_node.py <ledger> <tag> <sleep_seconds>: got {argv}", file=sys.stderr)
        return 2
    ledger, tag, sleep_raw = argv
    try:
        sleep_s = float(sleep_raw)
    except ValueError:
        print(f"sleep_seconds must be a number, got {sleep_raw!r}", file=sys.stderr)
        return 2

    def note(stage: str) -> None:
        line = f"{tag} {os.getpid()} {int(time.time() * 1000)} {stage}\n"
        with open(ledger, "a", encoding="utf-8") as fh:
            fh.write(line)
            fh.flush()
            os.fsync(fh.fileno())

    note("begin")
    if sleep_s > 0:
        time.sleep(sleep_s)
    note("end")
    print(f"ok {tag}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
