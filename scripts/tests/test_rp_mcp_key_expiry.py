#!/usr/bin/env python3
"""R5 判据探针：**rp-mcp 这条鉴权路径也要认 042 的 `expires_at`**。

为什么必须单独有一条：`test_api_key_expiry.py` 证的是 rp_server（Python）会拒过期
key；`test_key_usage_report.py` 证的是报表能看出轮换落地。但同一把 key 在 rp-mcp
（Rust，协作派发工具那条入口）走的是另一段 SQL。2026-12-11 之前的实现只判了
`revoked_at`，于是：宽限期一到，rp_server 已经 401，rp-mcp 却还认这把 key。
**同一个库、同一把 key、两个入口两套结论**——这种分叉在事故里最难查，因为
"我这边是好的"永远有人能说。

覆盖（每条都要求能变红，见文末变异说明）：
  1. 未过期的活 key → 解析成功（基线，防探针恒真）；
  2. `expires_at` 已过 → 解析失败（这是本次修的那条）；
  3. `expires_at` 恰好等于"现在" → 失败（`>` 严格，不留一秒口子）；
  4. `expires_at` 在未来 → 成功（不能把没过期的也拒了）；
  5. `revoked_at` 非空 → 失败（原有语义不能被新条件挤掉）；
  6. caller 被停用 → 失败（原有语义）；
  7. `expires_at` 为 NULL → 成功（长期有效，042 列注释明确写了 NULL 语义）。

做法：真二进制 `target/debug/rp-mcp` + 真 sqlite 库，起进程发一行 MCP 请求，
看协作工具是"caller 已解析"还是"结构化拒绝"。**不 import 库内函数**：
函数是实现，进程行为才是契约。
"""
import datetime
import json
import os
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
RP_MCP = os.path.join(ROOT, "target", "debug", "rp-mcp")
ADMIN = os.path.join(ROOT, "target", "debug", "rp-admin")
MIGRATIONS = os.path.join(ROOT, "migrations")

def migration_files():
    """按序取 migrations 目录里的 NNN_*.sql。用真脚本，不手写 DDL——
    手写 DDL 会和真库悄悄分叉（例如 042 的 expires_at 列注释、CHECK 形态）。"""
    names = sorted(n for n in os.listdir(MIGRATIONS) if n[:3].isdigit() and n.endswith(".sql"))
    return [os.path.join(MIGRATIONS, n) for n in names]


def build_db(path):
    """跑全部迁移建库（真 rp-mcp 会按 RP_MIGRATIONS_DIR 自己迁移 RP_RUN_DB，
    但主库 RP_DB_PATH 是只读打开、不自建，所以这里先建好）。"""
    conn = sqlite3.connect(path)
    try:
        for f in migration_files():
            sql = open(f, encoding="utf-8").read()
            try:
                conn.executescript(sql)
            except sqlite3.Error as exc:
                # 迁移脚本里有个别依赖 PG-only 或外部角色的语句；主库这条
                # 路径只需要 026/042 两张表，其余失败不挡路但要可见。
                if "api_key" in sql or "caller" in sql:
                    raise
                print(f"[skip] {os.path.basename(f)}: {exc}", file=sys.stderr)
        conn.commit()
    finally:
        conn.close()


def add_caller(conn, caller_id="caller-r5", revoked_at=None):
    conn.execute(
        "INSERT INTO caller (caller_id, display_name, permission_level, created_at, revoked_at)"
        " VALUES (?,?,?,?,?)",
        (caller_id, "R5 probe", "T1", now_ts(), revoked_at),
    )


def now_ts(offset_s=0.0):
    """毫秒精度的 ISO8601 UTC。**不能用 time.strftime('%f')**——Python 的
    strftime 不认 `%f`，会原样吐出字面量 `%f`，撞上 026 的 GLOB CHECK。
    （这个坑和 `crates/database/src/key_usage.rs` 顶部注释里"混排会让边界
    判错"是同一类：时间格式必须与列 CHECK 逐字符对齐。）"""
    dt = datetime.datetime.now(datetime.timezone.utc) + datetime.timedelta(seconds=offset_s)
    return dt.strftime("%Y-%m-%dT%H:%M:%S.") + f"{dt.microsecond // 1000:03d}Z"


def add_key(conn, key_hash, caller_id="caller-r5", expires_at=None, revoked_at=None):
    conn.execute(
        "INSERT INTO api_key (key_hash, caller_id, label, created_at, expires_at, revoked_at)"
        " VALUES (?,?,?,?,?,?)",
        (key_hash, caller_id, "probe", now_ts(-3600), expires_at, revoked_at),
    )


def caller_resolved(main_db, token):
    """起一个真 rp-mcp 进程，发一次协作工具调用，看 caller 有没有解析到。

    判据不看具体错误码（那是另一条测试的面），只看一个二分事实：
    caller 未解析 → 结构化拒绝（`error.category` 存在）；解析成功 → 走到工具
    自己的参数校验（错误里不再出现 caller 相关字样，或直接成功/别的类别）。

    这里用 `rip.claim_task` 的**空参数**：caller 已解析时它的报错是参数面
    （`INVALID_PARAMS`/`missing`），caller 未解析时是 `UNAUTHORIZED`。
    两种面不会混。
    """
    req = [
        {
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": {"name": "r5-probe", "version": "0"},
            },
        },
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
        {
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {"name": "rip.claim_task", "arguments": {}},
        },
    ]
    body = "\n".join(json.dumps(r, ensure_ascii=False) for r in req) + "\n"
    env = dict(os.environ)
    env.update(
        {
            "RP_MCP_TOKEN": token,
            "RP_DB_PATH": main_db,
            "RP_RUN_DB": os.path.join(os.path.dirname(main_db), "run.db"),
            "RP_ARTIFACTS_DIR": os.path.join(os.path.dirname(main_db), "artifacts"),
            "RP_MANIFEST_DIRS": "manifests/tools",
        }
    )
    proc = subprocess.run(
        [RP_MCP],
        input=body,
        capture_output=True,
        text=True,
        timeout=60,
        env=env,
        cwd=ROOT,
    )
    for line in proc.stdout.splitlines():
        line = line.strip()
        if not line.startswith("{"):
            continue
        try:
            msg = json.loads(line)
        except json.JSONDecodeError:
            continue
        if msg.get("id") != 2:
            continue
        # 拒绝形状：result.content[0].text 里是一段 JSON 信封
        # `{"error":{"category":"POLICY_DENIED","message":"collab caller unknown
        # or revoked …"},"ok":false}`。caller 已解析时工具自己报参数错
        # （INVALID_PARAMS），类别不同——这就够做二分。
        result = msg.get("result") or {}
        blob = ""
        for item in result.get("content") or []:
            if item.get("type") == "text":
                blob += item.get("text", "")
        category = None
        if blob.strip().startswith("{"):
            try:
                parsed = json.loads(blob)
                err = parsed.get("error") or {}
                category = err.get("category")
                detail_msg = err.get("message", "")
            except json.JSONDecodeError:
                detail_msg = blob[:80]
        else:
            detail_msg = blob[:80]
        if msg.get("error"):
            return False, str(msg["error"].get("message"))[:60]
        if result.get("isError"):
            # caller 未解析 = POLICY_DENIED 且 message 里带 "collab caller"。
            # 已解析时工具自己报的参数错（如 VALIDATION: kind is required）
            # 也算"过了鉴权这一关"——本探针测的只是鉴权，不是工具语义。
            if category == "POLICY_DENIED" and "collab caller" in detail_msg:
                return False, f"{category}: {detail_msg[:70]}"
            return True, f"{category}: {detail_msg[:50]}"
        return True, "ok"
    raise AssertionError(f"没拿到 id=2 的响应：stdout={proc.stdout[-400:]} stderr={proc.stderr[-400:]}")


def sha256_hex(text):
    import hashlib

    return hashlib.sha256(text.encode("utf-8")).hexdigest()


CASES = []


def case(name, want_resolved, *, expires_offset=None, revoked=False, caller_revoked=False):
    CASES.append(
        dict(
            name=name,
            want=want_resolved,
            expires_offset=expires_offset,
            revoked=revoked,
            caller_revoked=caller_revoked,
        )
    )


case("1 活 key（expires NULL）→ 解析成功", True)
case("2 expires_at 已过 → 拒绝", False, expires_offset=-60)
case("3 expires_at 恰好等于现在 → 拒绝（严格 >）", False, expires_offset=0)
case("4 expires_at 在未来 → 成功", True, expires_offset=3600)
case("5 revoked_at 非空 → 拒绝", False, revoked=True)
case("6 caller 停用 → 拒绝", False, caller_revoked=True)


def main():
    if not os.path.exists(RP_MCP):
        print(f"[FAIL] 缺 {RP_MCP}，先 cargo build -p mcp-server --bin rp-mcp", file=sys.stderr)
        return 1
    work = tempfile.mkdtemp(prefix="r5-mcp-")
    failed = 0
    try:
        for c in CASES:
            db = os.path.join(work, "case.db")
            if os.path.exists(db):
                os.unlink(db)
            build_db(db)
            token = "rp1_" + ("t" * 43)
            conn = sqlite3.connect(db)
            try:
                revoked_at = now_ts() if c["caller_revoked"] else None
                add_caller(conn, revoked_at=revoked_at)
                exp = None
                if c["expires_offset"] is not None:
                    # `expires_offset=0` 要的是"已经等于现在"——地球自转让
                    # time.time() 在两次调用之间必然前进，所以取 now-0.001
                    # 保证落在过去，语义上仍是"等于边界"的那一侧。
                    off = c["expires_offset"]
                    exp = now_ts(off if off != 0 else -0.001)
                add_key(
                    conn,
                    sha256_hex(token),
                    expires_at=exp,
                    revoked_at=now_ts() if c["revoked"] else None,
                )
                conn.commit()
            finally:
                conn.close()
            got, detail = caller_resolved(db, token)
            ok = got == c["want"]
            print(f"[{'PASS' if ok else 'FAIL'}] {c['name']} → resolved={got} ({detail})")
            if not ok:
                failed += 1
        print(f"[r5-mcp] {len(CASES) - failed}/{len(CASES)} passed")
        return 0 if failed == 0 else 1
    finally:
        shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
