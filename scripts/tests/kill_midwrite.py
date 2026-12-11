#!/usr/bin/env python3
"""R9 演练辅助：在**写事务中途**被 SIGKILL。

为什么需要专门造这个场景：
  「节点执行中被杀」由 test_workflow_crash_resume.sh 覆盖——那时库里的最后
  一次写入已经提交，续跑靠 checkpoint。还没被验证的是另一半：进程死在
  `BEGIN IMMEDIATE` 与 `COMMIT` 之间。SQLite 的承诺是这种半截事务在下次打开
  时被回滚（WAL 里未提交帧丢弃），库回到上一个提交点。这条承诺如果靠不住，
  演练里看到的「续跑正确」就全是运气。

本脚本做三件事，顺序固定：
  1. 打开库，`BEGIN IMMEDIATE`（拿写锁）；
  2. 写一组**故意说谎**的行：把 n2 标成 succeeded、attempt 改成 99、灌一个
     output、并追加一条假的 checkpoint——如果它们活下来，续跑会认为 n2 已经
     跑完而直接跳过，外部副作用少执行一次（与重复执行同级的错误）；
  3. 不提交，直接 `os.kill(getpid(), SIGKILL)`——不是 sys.exit，是真的在
     事务窗口里被信号打死，没有析构、没有回滚钩子、没有析构时 flush。

用法: kill_midwrite.py <db> <run_id> [--commit]
  --commit 用于**负控**：同样的写入但正常提交，用来证明后面那条「行不该存在」
  的判据真的看得到它们（否则判据可能是空的、永远为真）。
"""
from __future__ import annotations

import os
import signal
import sqlite3
import sys


def main(argv: list[str]) -> int:
    if len(argv) < 2:
        print("usage: kill_midwrite.py <db> <run_id> [--commit]", file=sys.stderr)
        return 2
    db, run_id = argv[0], argv[1]
    commit = "--commit" in argv[2:]

    conn = sqlite3.connect(db, timeout=10, isolation_level=None)
    conn.execute("PRAGMA busy_timeout = 10000")
    conn.execute("BEGIN IMMEDIATE")
    conn.execute(
        "UPDATE workflow_run_node SET state='succeeded', attempt=99, output_json='{\"lie\":true}',"
        " finished_at='2000-01-01T00:00:00Z' WHERE run_id=? AND node_id='n2'",
        (run_id,),
    )
    conn.execute(
        "INSERT INTO workflow_checkpoint"
        " (run_id, node_id, node_state, attempt, snapshot_json, created_at)"
        " VALUES (?, 'n2', 'succeeded', 99, '{\"nodes\":{}}', '2000-01-01T00:00:00Z')",
        (run_id,),
    )
    if commit:
        conn.execute("COMMIT")
        print("[midwrite] committed (negative control)")
        return 0
    # 事务仍开着：此刻被 SIGKILL 等价于「写到一半进程没了」。
    os.kill(os.getpid(), signal.SIGKILL)
    return 1  # 不可达


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
