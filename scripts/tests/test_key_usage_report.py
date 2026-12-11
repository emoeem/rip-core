#!/usr/bin/env python3
"""R5 剩余项的判据探针：`key-usage` 报表能不能看出「轮换落地了没有」。

为什么要有这一条：`test_api_key_expiry.py` 证明的是**服务端鉴权会过期**；它证明不了
运维能不能看出"旧 key 还有没有人在用"。而这两件事在事故里是分开的——鉴权已经拦住了，
但客户端还在重试，日志里只有 401，没有人知道是哪把 key、哪台机器。

覆盖：
  1. 只有一把 key 时：active=1，grace/expired/revoked=0（基线，防探针假绿）；
  2. 轮换（宽限 24h）后：新 key active=1、旧 key grace=1（宽限语义在报表里可见）；
  3. 旧 key 的 last_used_at 一旦更新，报表的 `last revoked/grace` 侧必须跟着动——
     这里用"手工把旧 key 的 last_used_at 设成某个时刻"来代表一次真实使用；
  4. 零宽限轮换：旧 key 立刻进 revoked 而不是 grace；
  5. 过期 key 归 expired，不混进 active。

用真二进制 + 真库，不 import 库内函数：报表是给人看的命令，命令的输出才是契约。
"""
import os
import sqlite3
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
ADMIN = os.path.join(ROOT, "target", "debug", "rp-admin")


def run_admin(*args, expect=0):
    proc = subprocess.run([ADMIN, *args], capture_output=True, text=True)
    if proc.returncode != expect:
        raise AssertionError(
            f"rp-admin {' '.join(args)} -> {proc.returncode}\n{proc.stdout}\n{proc.stderr}"
        )
    return proc.stdout


def parse_usage(stdout, caller):
    """从表格里取该 caller 那一行。

    返回 (active, grace, expired, revoked, last_active, last_revoked)——两个时间列
    分开返回：第 3 条判据问的是"宽限侧还在用"，第 4 条问的是"吊销侧的历史"。

    **不用 split() 直接切**：caller 之后的列里有 `-` 占位，用固定列序解析更容易对错。
    """
    for line in stdout.splitlines():
        if not line.startswith(caller):
            continue
        cols = line.split()
        # caller active grace expired revoked last_active last_revoked
        assert len(cols) >= 7, f"列数不足: {cols}"
        active, grace, expired, revoked = (int(x) for x in cols[1:5])
        return active, grace, expired, revoked, cols[5], cols[6]
    raise AssertionError(f"报表里没有 {caller}：\n{stdout}")


def main():
    tmp = tempfile.mkdtemp(prefix="key-usage-")
    db = os.path.join(tmp, "keys.db")
    caller = "caller-usage-probe"

    run_admin("caller-add", "--db", db, "--name", "usage probe", "--level", "T1",
              "--caller-id", caller)
    run_admin("key-gen", "--db", db, "--caller-id", caller, "--label", "first")

    # 1. 基线：单把 key → active=1
    active, grace, expired, revoked, _, _ = parse_usage(
        run_admin("key-usage", "--db", db), caller)
    assert (active, grace, expired, revoked) == (1, 0, 0, 0), \
        f"基线应为 1 把 active，实测 {(active, grace, expired, revoked)}"

    # 2. 宽限 24h 轮换 → 新 key active、旧 key grace
    run_admin("key-rotate", "--db", db, "--caller-id", caller, "--grace-hours", "24")
    active, grace, expired, revoked, _, _ = parse_usage(
        run_admin("key-usage", "--db", db), caller)
    assert (active, grace, expired, revoked) == (1, 1, 0, 0), \
        f"宽限轮换后应为 active=1/grace=1，实测 {(active, grace, expired, revoked)}"

    # 3. 旧 key 被使用 → 报表的时间列要能看到（"轮换后旧凭据还在用"的唯一证据）
    conn = sqlite3.connect(db)
    conn.execute(
        "UPDATE api_key SET last_used_at = '2026-12-11T09:00:00.000Z' "
        "WHERE caller_id = ? AND expires_at IS NOT NULL",
        (caller,),
    )
    conn.commit()
    conn.close()
    _, _, _, _, last_use, _ = parse_usage(run_admin("key-usage", "--db", db), caller)
    assert last_use == "2026-12-11T09:00:00.000Z", f"宽限侧最后使用时刻没跟上：{last_use}"

    # 4. 零宽限轮换 → 旧的那把直接 revoked（不是 grace）
    run_admin("key-rotate", "--db", db, "--caller-id", caller, "--grace-hours", "0")
    active, grace, expired, revoked, _, last_revoked = parse_usage(
        run_admin("key-usage", "--db", db), caller)
    assert revoked >= 2 and grace == 0, \
        f"零宽限轮换后应有 2 把 revoked、0 grace，实测 revoked={revoked} grace={grace}"
    assert last_revoked == "2026-12-11T09:00:00.000Z", \
        f"已吊销侧的最后使用时刻应保留历史，实测 {last_revoked}"

    # 5. 手工把一把 key 推到过去 → expired，且不混进 active
    conn = sqlite3.connect(db)
    conn.execute(
        "UPDATE api_key SET expires_at = '2020-01-01T00:00:00.000Z', revoked_at = NULL "
        "WHERE caller_id = ? AND revoked_at IS NULL",
        (caller,),
    )
    conn.commit()
    conn.close()
    active, grace, expired, revoked, _, _ = parse_usage(
        run_admin("key-usage", "--db", db), caller)
    assert expired >= 1 and active == 0, \
        f"过期后应 expired>=1 且 active=0，实测 active={active} expired={expired}"

    print(f"[PASS] key-usage 报表 5 条判据（库 {db}）")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except AssertionError as exc:
        print(f"[FAIL] {exc}", file=sys.stderr)
        sys.exit(1)
