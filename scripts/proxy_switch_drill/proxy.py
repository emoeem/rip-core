#!/usr/bin/env python3
"""最小语义反代（演练专用，仅 HTTP/1.1 明文）。

它存在的唯一理由：本机没有 nginx / Caddy / haproxy / envoy，而 R11 缺的是
「reload 时在途连接怎么办」这一条语义。这里把 nginx reload 的关键行为在
一个可控模型里实现出来，供 drill.sh 断言：

  1. 控制面 `POST /__switch {"to":"new"}` 用一把锁原子替换 active 指针；
  2. 每个请求在**开始转发前**读取一次 active 并绑在本连接上 —— 模拟 reload
     时老 worker 把在途请求做完、新连接才走新 worker；
  3. 排空计数：切换瞬间记录 in_flight，作为响应里的 drained；
  4. `text/event-stream` 响应逐块 readline → flush，不整体 buffer。

**不是** nginx/Caddy：没有 worker/keepalive 池/proxy_buffering/HTTP2/TLS。
边界写在 docs/operations/PROXY-SWITCH-DRILL.md。

环境变量 RP_PROXY_MUTATION 只服务变异负控（drill 的「判据能不能真红」）：
  stream_rebind  每块都重读 active 并换上游（应让 T5 红）
  no_drain       切换时 drained 恒为 0（应让 T7 红）
  stale_header   X-Upstream 恒报 old（应让 T4/T8 红）
生产路径一律不设该变量。
"""

from __future__ import annotations

import argparse
import http.client
import json
import os
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit

HOP_BY_HOP = {
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailers",
    "transfer-encoding",
    "upgrade",
    "content-length",
    "host",
}


class State:
    def __init__(self, upstreams: dict[str, tuple[str, int]], active: str):
        self.lock = threading.Lock()
        self.upstreams = upstreams
        self.active = active
        self.in_flight = 0
        self.served = {name: 0 for name in upstreams}
        self.switches = 0


class ProxyHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "minipx/1.0"

    # 静默访问日志（演练里 curl 量很大），真正的错误走 _fail 打到 stderr。
    def log_message(self, fmt, *args):  # noqa: D401
        pass

    # ---------------------------------------------------------------- entry
    def do_GET(self):
        self._dispatch()

    def do_POST(self):
        self._dispatch()

    def do_HEAD(self):
        self._dispatch()

    # ------------------------------------------------------------- control
    def _json(self, code: int, payload: dict, extra: dict | None = None) -> None:
        body = json.dumps(payload, ensure_ascii=False).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        for k, v in (extra or {}).items():
            self.send_header(k, v)
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)

    def _read_body(self) -> bytes:
        try:
            n = int(self.headers.get("Content-Length") or 0)
        except ValueError:
            n = 0
        return self.rfile.read(n) if n > 0 else b""

    def _loopback(self) -> bool:
        return self.client_address[0] in ("127.0.0.1", "::1")

    def _dispatch(self) -> None:
        body = self._read_body()
        path = urlsplit(self.path).path
        st: State = self.server.state

        if path == "/__state":
            with st.lock:
                self._json(
                    200,
                    {
                        "active": st.active,
                        "in_flight": st.in_flight,
                        "served": dict(st.served),
                        "switches": st.switches,
                    },
                )
            return

        if path == "/__switch":
            if not self._loopback():
                self._json(403, {"ok": False, "error": "control plane is loopback-only"})
                return
            self._switch(body, st)
            return

        self._forward(body, st)

    def _switch(self, body: bytes, st: State) -> None:
        try:
            target = json.loads(body or b"{}").get("to")
        except json.JSONDecodeError:
            self._json(400, {"ok": False, "error": "bad json"})
            return
        with st.lock:
            if target not in st.upstreams:
                self._json(
                    400,
                    {"ok": False, "error": f"unknown upstream {target!r}",
                     "known": sorted(st.upstreams)},
                )
                return
            drained = st.in_flight
            st.active = target
            st.switches += 1
            if os.environ.get("RP_PROXY_MUTATION") == "no_drain":
                drained = 0
        self._json(200, {"ok": True, "active": target, "drained": drained})

    # ------------------------------------------------------------- forward
    def _forward(self, body: bytes, st: State) -> None:
        mutation = os.environ.get("RP_PROXY_MUTATION", "")
        # 关键语义：进入转发前读一次 active，绑死在这个连接上。
        with st.lock:
            bound = st.active
            st.in_flight += 1
            st.served[bound] += 1
        try:
            self._relay(bound, body, st, mutation)
        finally:
            with st.lock:
                st.in_flight -= 1

    def _open(self, name: str, body: bytes, st: State):
        host, port = st.upstreams[name]
        conn = http.client.HTTPConnection(host, port, timeout=30)
        headers = {
            k: v for k, v in self.headers.items() if k.lower() not in HOP_BY_HOP
        }
        headers["Host"] = f"{host}:{port}"
        conn.request(self.command, self.path, body=body or None, headers=headers)
        return conn, conn.getresponse()

    def _relay(self, bound: str, body: bytes, st: State, mutation: str) -> None:
        try:
            conn, resp = self._open(bound, body, st)
        except OSError as exc:
            self._json(502, {"error": f"upstream {bound} unreachable: {exc}"})
            return

        ctype = resp.getheader("Content-Type", "") or ""
        streaming = ctype.startswith("text/event-stream")
        reported = "old" if mutation == "stale_header" else bound

        try:
            if not streaming:
                payload = resp.read()
                self.send_response(resp.status)
                for k, v in resp.getheaders():
                    if k.lower() in HOP_BY_HOP or k.lower() == "x-upstream":
                        continue
                    self.send_header(k, v)
                self.send_header("X-Upstream", reported)
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                if self.command != "HEAD":
                    self.wfile.write(payload)
                return

            # SSE：逐块转发，不 buffer。
            self.send_response(resp.status)
            self.send_header("Content-Type", ctype)
            self.send_header("Cache-Control", "no-cache")
            self.send_header("X-Accel-Buffering", "no")
            self.send_header("X-Upstream", reported)
            self.send_header("Transfer-Encoding", "chunked")
            self.end_headers()
            current = bound
            while True:
                if mutation == "stream_rebind":
                    with st.lock:
                        want = st.active
                    if want != current:
                        # 变异负控：每块都跟 active 走（真实反代不会这样切在途流）
                        try:
                            conn.close()
                        except Exception:  # noqa: BLE001
                            pass
                        try:
                            conn, resp = self._open(want, b"", st)
                        except OSError:
                            break
                        current = want
                line = resp.readline()
                if not line:
                    break
                self.wfile.write(b"%x\r\n" % len(line) + line + b"\r\n")
                self.wfile.flush()
            self.wfile.write(b"0\r\n\r\n")
            self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError):
            # 客户端先走（curl 被 kill）——不是反代错误，安静收尾。
            pass
        finally:
            try:
                conn.close()
            except Exception:  # noqa: BLE001
                pass


class Proxy(ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = True


def parse_upstream(spec: str) -> tuple[str, tuple[str, int]]:
    name, _, addr = spec.partition("=")
    if not name or not addr:
        raise SystemExit(f"--upstream 需要 name=HOST:PORT，收到 {spec!r}")
    host, _, port = addr.rpartition(":")
    if not host or not port.isdigit():
        raise SystemExit(f"--upstream 地址不合法：{spec!r}")
    return name, (host, int(port))


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--listen", default="127.0.0.1:18080")
    ap.add_argument("--upstream", action="append", default=[],
                    metavar="NAME=HOST:PORT")
    ap.add_argument("--active", default=None)
    args = ap.parse_args()

    if not args.upstream:
        ap.error("至少一个 --upstream")
    upstreams = dict(parse_upstream(s) for s in args.upstream)
    active = args.active or next(iter(upstreams))
    if active not in upstreams:
        ap.error(f"--active {active!r} 不在 --upstream 里")

    host, _, port = args.listen.rpartition(":")
    srv = Proxy((host or "127.0.0.1", int(port)), ProxyHandler)
    srv.state = State(upstreams, active)
    print(
        f"[proxy] listen={args.listen} active={active} "
        f"upstreams={ {k: f'{h}:{p}' for k, (h, p) in upstreams.items()} }",
        file=sys.stderr, flush=True,
    )
    try:
        srv.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        srv.server_close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
