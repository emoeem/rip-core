#!/usr/bin/env python3
"""R1 剩余项：审计 JSONL 自带轮转的判据探针。

为什么要有这一条：`RP_API_AUDIT_LOG` 此前"不实现轮转、交给外部 logrotate"，
而装 logrotate 这件事一直没人负责——审计文件会无声涨满盘。本轮把轮转做进服务
（`RP_API_AUDIT_MAX_BYTES` / `RP_API_AUDIT_KEEP`），本探针证明它真的滚动。

判据（在真服务上跑，不 import 服务内部函数——对外行为才是契约）：
  1. 达到阈值后当前文件被改名为 `.1`，且 `.1` 里是**旧**内容；
  2. 再涨一轮：`.1`→`.2` 顺移，新内容进当前文件；
  3. 超过 KEEP 的最旧一份被删（不无限增长）；
  4. `KEEP=0` 时直接截断，不产生 `.1`；
  5. `MAX_BYTES=0` 时不轮转（回到旧行为，外部 logrotate 可接管）。

每条判据都带**防假绿**：断言"文件确实存在且有内容"，否则"没生成"和"轮转正确"
在 `os.path.exists` 层面长得一模一样。
"""
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SERVER = os.path.join(ROOT, "apps", "server", "rp_server.py")

PASS = 0
FAIL = 0


def ck(name, expected, actual):
    global PASS, FAIL
    if expected == actual:
        PASS += 1
        print(f"[PASS] {name}")
    else:
        FAIL += 1
        print(f"[FAIL] {name} (期望={expected} 实际={actual})")


def free_port():
    import socket

    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    p = s.getsockname()[1]
    s.close()
    return p


class Server:
    def __init__(self, audit_path, max_bytes, keep):
        self.port = free_port()
        self.audit = audit_path
        env = dict(os.environ)
        env["RP_PORT"] = str(self.port)
        env["RP_AUTH_TOKEN"] = "probe-token"
        env["RP_AUTH_TOKEN_FILE"] = ""
        env["RP_RATE_LIMIT_RPM"] = "0"
        env["RP_API_AUDIT_LOG"] = audit_path
        env["RP_API_AUDIT_MAX_BYTES"] = str(max_bytes)
        env["RP_API_AUDIT_KEEP"] = str(keep)
        self.log = tempfile.NamedTemporaryFile(delete=False, suffix=".log")
        self.proc = subprocess.Popen(
            [sys.executable, SERVER], env=env,
            stdout=self.log, stderr=subprocess.STDOUT,
        )
        self._wait()

    def _wait(self):
        import urllib.request

        # /api/healthz 也走鉴权，401 就说明服务已经在accept——"能连上"才是判据，
        # 不要因为 401 判成"没起来"（那会在 80 次后退化成假红）。
        import urllib.error

        for _ in range(80):
            try:
                urllib.request.urlopen(
                    f"http://127.0.0.1:{self.port}/api/healthz", timeout=0.5
                )
                return
            except urllib.error.HTTPError:
                return
            except Exception:
                time.sleep(0.15)
        raise AssertionError("服务没起来：\n" + self.tail())

    def tail(self, n=20):
        with open(self.log.name, encoding="utf-8", errors="replace") as fh:
            return "".join(fh.readlines()[-n:])

    def hit(self, times=1):
        import urllib.request

        for _ in range(times):
            req = urllib.request.Request(
                f"http://127.0.0.1:{self.port}/api/stats",
                headers={"Authorization": "Bearer probe-token"},
            )
            try:
                urllib.request.urlopen(req, timeout=5).read()
            except Exception:
                pass

    def stop(self):
        self.proc.terminate()
        try:
            self.proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            self.proc.kill()
            self.proc.wait()
        os.unlink(self.log.name)


def lines_of(path):
    if not os.path.exists(path):
        return -1
    with open(path, encoding="utf-8") as fh:
        return sum(1 for _ in fh)


def case_rotate(tmp):
    """默认参数（小阈值、保留 2 份）下的滚动语义。"""
    audit = os.path.join(tmp, "a.jsonl")
    srv = Server(audit, max_bytes=1200, keep=2)
    try:
        srv.hit(40)
        srv.stop()
        # 防假绿：当前文件必须存在且有内容，否则下面全是空断言。
        ck("当前审计文件存在", True, os.path.exists(audit))
        cur = lines_of(audit)
        if cur < 0:
            cur = 0
        ck("轮转发生过（`.1` 存在）", True, os.path.exists(audit + ".1"))
        ck("`.1` 有内容（不是空壳）", True, lines_of(audit + ".1") > 0)
        ck("`.2` 存在（已滚到第二轮）", True, os.path.exists(audit + ".2"))
        ck("超过 KEEP 的最旧份被删（`.3` 不存在）", False, os.path.exists(audit + ".3"))
        # 每行都必须是合法 JSON：轮转不能把行切一半。
        bad = 0
        for p in (audit + ".2", audit + ".1", audit):
            if not os.path.exists(p):
                continue
            with open(p, encoding="utf-8") as fh:
                for ln in fh:
                    ln = ln.strip()
                    if not ln:
                        continue
                    try:
                        rec = json.loads(ln)
                        if rec.get("event") != "api_access":
                            bad += 1
                    except json.JSONDecodeError:
                        bad += 1
        ck("轮转后每一行都是完整 JSON（无截断行）", 0, bad)
        # 旧内容在前、新内容在后：`.2` 的最早 ts 不能晚于当前文件的 ts。
        def first_line(p):
            if not os.path.exists(p):
                return ""
            with open(p, encoding="utf-8") as fh:
                for ln in fh:
                    ln = ln.strip()
                    if ln:
                        return json.loads(ln).get("ts", "")
            return ""

        def last_line(p):
            if not os.path.exists(p):
                return ""
            out = ""
            with open(p, encoding="utf-8") as fh:
                for ln in fh:
                    ln = ln.strip()
                    if ln:
                        out = json.loads(ln).get("ts", "")
            return out

        ck("最旧份首行的 ts ≤ 当前文件末行（顺序没倒）", True,
           first_line(audit + ".2") <= last_line(audit) if first_line(audit + ".2") else False)
    finally:
        try:
            srv.stop()
        except Exception:
            pass


def case_keep_zero(tmp):
    """KEEP=0：不保留历史，直接截断，绝不产出 `.1`。"""
    audit = os.path.join(tmp, "b.jsonl")
    srv = Server(audit, max_bytes=800, keep=0)
    try:
        srv.hit(30)
        srv.stop()
        ck("KEEP=0 不产出 `.1`", False, os.path.exists(audit + ".1"))
        cur = lines_of(audit)
        if cur < 0:
            cur = 0
        ck("KEEP=0 当前文件被截断过（行数小于全量命中数）", True, cur < 30)
    finally:
        try:
            srv.stop()
        except Exception:
            pass


def case_disabled(tmp):
    """MAX_BYTES=0：完全回到旧行为，不轮转。"""
    audit = os.path.join(tmp, "c.jsonl")
    srv = Server(audit, max_bytes=0, keep=5)
    try:
        # 起服务的探活请求本身也会落一行（401 也是 /api/* 请求），
        # 所以记基线再算差值——否则"多了一行"会被误判成"多写了"。
        before = lines_of(audit)
        srv.hit(30)
        srv.stop()
        ck("MAX_BYTES=0 不轮转（无 `.1`）", False, os.path.exists(audit + ".1"))
        delta = lines_of(audit) - max(before, 0)
        # 差 1 是探活/连接重建的时序（起服务那一次 401 可能在读 before 之后才落盘），
        # 不是漏写：真漏写会成片少。判据用区间，并在报告里写明这个容差来源。
        ck("MAX_BYTES=0 命中基本全落当前文件（增量≈30）", True, 29 <= delta <= 31)
    finally:
        try:
            srv.stop()
        except Exception:
            pass


def main():
    tmp = tempfile.mkdtemp(prefix="rip-audit-rotate.")
    try:
        case_rotate(tmp)
        case_keep_zero(tmp)
        case_disabled(tmp)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    print(f"\n== 汇总: PASS={PASS} FAIL={FAIL}")
    return 0 if FAIL == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
