#!/usr/bin/env python3
"""演练上游（old / new 各起一份）。只有三条路由，够 drill.sh 观测归属与流：

  GET /health          200 {"name": "<name>"}
  GET /events          SSE，每 interval 秒一条 data: {"name":...,"i":...}，
                       共 events 条后补一条 data: {"done":true} 并关流
  GET /slow?ms=200     sleep 后 200 {"name": "<name>"}

同一个进程同时支持 chunked SSE 与普通响应；不复用连接（Connection: close
按需），因为演练只关心「流有没有被切断」。**不是**被测组件，没必要更真。
"""

from __future__ import annotations

import argparse
import json
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlsplit


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "drill-upstream/1.0"

    def log_message(self, fmt, *args):  # noqa: D401
        pass

    @property
    def name(self) -> str:
        return self.server.name  # type: ignore[attr-defined]

    def _json(self, payload: dict) -> None:
        body = json.dumps(payload, ensure_ascii=False).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        url = urlsplit(self.path)
        if url.path == "/health":
            self._json({"name": self.name})
            return
        if url.path == "/events":
            self._events()
            return
        if url.path == "/slow":
            qs = parse_qs(url.query)
            try:
                ms = int(qs.get("ms", ["200"])[0])
            except ValueError:
                ms = 200
            time.sleep(ms / 1000.0)
            self._json({"name": self.name})
            return
        self.send_response(404)
        self.send_header("Content-Length", "0")
        self.end_headers()

    def _events(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Cache-Control", "no-cache")
        self.send_header("Transfer-Encoding", "chunked")
        self.end_headers()

        def send(obj: dict) -> None:
            line = ("data: " + json.dumps(obj, ensure_ascii=False) + "\n\n").encode()
            self.wfile.write(b"%x\r\n" % len(line) + line + b"\r\n")
            self.wfile.flush()

        try:
            for i in range(self.server.events):  # type: ignore[attr-defined]
                send({"name": self.name, "i": i})
                time.sleep(self.server.interval)  # type: ignore[attr-defined]
            send({"done": True})
            self.wfile.write(b"0\r\n\r\n")
            self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError):
            pass


class Upstream(ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = True


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--name", required=True)
    ap.add_argument("--port", type=int, required=True)
    ap.add_argument("--event-interval", type=float, default=0.05)
    ap.add_argument("--events", type=int, default=40)
    args = ap.parse_args()

    srv = Upstream(("127.0.0.1", args.port), Handler)
    srv.name = args.name  # type: ignore[attr-defined]
    srv.interval = args.event_interval  # type: ignore[attr-defined]
    srv.events = args.events  # type: ignore[attr-defined]
    print(f"[backend:{args.name}] port={args.port} events={args.events} "
          f"interval={args.event_interval}", file=sys.stderr, flush=True)
    try:
        srv.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        srv.server_close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
