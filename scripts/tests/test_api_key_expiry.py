#!/usr/bin/env python3
"""R5 密钥轮换宽限期的判据探针（运行时路径，不是 SQL 复刻）。

为什么用真库 + 真函数：`_resolve_caller_key` 的过期判定写在 SQL 里，复刻
一份 SQL 只能证明「我写的 SQL 会过期」，证明不了服务器那条路径会过期。
所以这里用 rp-admin 真签 key、真轮换，再调 rp_server 的鉴权函数断言。

覆盖：
  1. key-gen 后新 key 可用（基线，防止探针一开始就是假绿）；
  2. key-rotate 宽限期 24h → 新旧 key 都可用（宽限期语义）；
  3. 把旧 key 的 expires_at 手工推到过去 → 旧 key 立即失效、新 key 仍可用
     （过期判定真的进了 WHERE，而不是只在文档里）；
  4. key-rotate --grace-hours 0 → 旧 key 立即 revoked，不可用（硬切形态）；
  5. 停用 caller 后不轮换（写侧镜像 D1 join 判定）。
"""
import os
import sqlite3
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
ADMIN = os.path.join(ROOT, "target", "debug", "rp-admin")
SERVER = os.path.join(ROOT, "apps", "server", "rp_server.py")


def run_admin(*args, expect=0):
    proc = subprocess.run([ADMIN, *args], capture_output=True, text=True)
    if proc.returncode != expect:
        raise AssertionError(f"rp-admin {args} -> {proc.returncode}\n{proc.stdout}\n{proc.stderr}")
    return proc.stdout


def load_server(db_path):
    os.environ["RP_DB_PATH"] = db_path
    import importlib.util

    spec = importlib.util.spec_from_file_location("rp_server_under_test", SERVER)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def main():
    with tempfile.TemporaryDirectory() as tmp:
        db = os.path.join(tmp, "platform.db")
        # caller-add 会自动 migrate（写路径惯例）。
        run_admin("caller-add", "--db", db, "--name", "R5", "--level", "T1", "--caller-id", "caller-r5")
        first = run_admin("key-gen", "--db", db, "--caller-id", "caller-r5", "--label", "old")
        import json

        old_key = json.loads(first)["key"]
        server = load_server(db)

        # 1. 基线
        assert server._resolve_caller_key(f"Bearer {old_key}") == "caller-r5", "baseline key must work"

        # 2. 宽限期轮换：新旧并存
        rotated = json.loads(
            run_admin("key-rotate", "--db", db, "--caller-id", "caller-r5", "--label", "new")
        )
        new_key = rotated["key"]
        assert rotated["grace_hours"] == 24 and rotated["old_keys_expired"] == 1, rotated
        assert server._resolve_caller_key(f"Bearer {old_key}") == "caller-r5", "grace window must keep old key"
        assert server._resolve_caller_key(f"Bearer {new_key}") == "caller-r5", "new key must work"

        # 3. 把旧 key 推到过去 → 立刻失效（模拟宽限期结束）
        with sqlite3.connect(db) as conn:
            conn.execute(
                "UPDATE api_key SET expires_at = strftime('%Y-%m-%dT%H:%M:%fZ','now','-1 hours')"
                " WHERE label = 'old'"
            )
        assert server._resolve_caller_key(f"Bearer {old_key}") is None, "expired key must be rejected"
        assert server._resolve_caller_key(f"Bearer {new_key}") == "caller-r5", "new key must survive"

        # 4. 零宽限 = 立即吊销
        hard = json.loads(
            run_admin(
                "key-rotate", "--db", db, "--caller-id", "caller-r5", "--grace-hours", "0", "--label", "hard"
            )
        )
        hard_key = hard["key"]
        assert hard["old_keys_expired"] >= 1 and hard["old_keys_expire_at"] is None, hard
        assert server._resolve_caller_key(f"Bearer {new_key}") is None, "zero grace must revoke immediately"
        assert server._resolve_caller_key(f"Bearer {hard_key}") == "caller-r5", "rotated key must work"

        # 5. 停用 caller 后拒绝轮换
        run_admin("caller-revoke", "--db", db, "--caller-id", "caller-r5")
        proc = subprocess.run(
            [ADMIN, "key-rotate", "--db", db, "--caller-id", "caller-r5"], capture_output=True, text=True
        )
        assert proc.returncode != 0 and "不轮换" in proc.stderr, (proc.returncode, proc.stderr)

    print("OK: api key expiry probe (5 checks)")


if __name__ == "__main__":
    main()
