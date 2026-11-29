#!/usr/bin/env python3
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import re
from threading import Lock
from time import monotonic

from benchmark_data import snapshot
from benchmark_boards import art_file, training_boards

ROOT = Path(__file__).resolve().parents[1]
CACHE = Lock()
last_snapshot = (0, b"")


class Dashboard(BaseHTTPRequestHandler):
    def do_GET(self):
        global last_snapshot
        port = self.server.server_port
        if self.headers.get("Host") not in {f"127.0.0.1:{port}", f"localhost:{port}"}:
            self.send_error(403)
            return
        path = self.path.split("?", 1)[0]
        if path in {"/", "/benchmark"}:
            self.reply(200, "text/html; charset=utf-8", (ROOT / "full-match" / "benchmark-dashboard.html").read_bytes())
        elif path == "/api/benchmark":
            try:
                with CACHE:
                    now = monotonic()
                    if not last_snapshot[1] or now - last_snapshot[0] >= 3:
                        last_snapshot = (now, json.dumps(snapshot(ROOT), allow_nan=False).encode())
                    body = last_snapshot[1]
                self.reply(200, "application/json; charset=utf-8", body)
            except (ValueError, OSError, KeyError):
                self.reply(503, "application/json", b'{"error":"Benchmark data is temporarily unavailable."}')
        elif match := re.fullmatch(r"/api/benchmark/boards/wave-([0-9]+)", path):
            try:
                body = json.dumps(training_boards(ROOT, int(match[1])), allow_nan=False).encode()
                self.reply(200, "application/json; charset=utf-8", body)
            except (OSError, ValueError, KeyError):
                self.reply(503, "application/json", b'{"error":"Final boards are temporarily unavailable."}')
        elif art := art_file(ROOT, path):
            try:
                self.reply(200, "image/png", art.read_bytes(), "public, max-age=86400")
            except OSError:
                self.send_error(404)
        else:
            self.send_error(404)

    def reply(self, code, content_type, body, cache_control="no-store"):
        self.send_response(code)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", cache_control)
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Content-Security-Policy", "default-src 'self'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-ancestors 'none'")
        self.end_headers()
        try:
            self.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError):
            pass


if __name__ == "__main__":
    import os
    from native_fleet import dispatch_research
    os.environ["PAC_FLEET_ROOT"] = str(ROOT)
    dispatch_research("benchmark-dashboard")

    parser = argparse.ArgumentParser(description="Live local engine benchmark")
    parser.add_argument("--port", type=int, default=47835)
    parser.add_argument("--open", action="store_true")
    args = parser.parse_args()
    with ThreadingHTTPServer(("127.0.0.1", args.port), Dashboard) as server:
        print(f"Engine benchmarks at http://127.0.0.1:{server.server_port}/benchmark", flush=True)
        if args.open:
            import webbrowser
            webbrowser.open(f"http://127.0.0.1:{server.server_port}/benchmark")
        server.serve_forever()
