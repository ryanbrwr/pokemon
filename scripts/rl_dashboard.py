#!/usr/bin/env python3
"""Lightweight auto-refreshing live dashboard for RunPod RL training runs.

Polls a remote RunPod log (via SSH) or a local log file every few seconds and serves
an interactive HTML + SVG dashboard on http://localhost:8765.
"""
from __future__ import annotations

import argparse
import http.server
import json
import re
import socketserver
import subprocess
import threading
import time
from pathlib import Path
from typing import Any, Dict, List

UPD_RE = re.compile(
    r"Upd\s+(\d+)/(\d+)\s+\|\s+roll=([\d.]+)s\s+lrn=([\d.]+)s\s+\((\d+)\s+dec/s\)\s+\|\s+"
    r"wr_prac=\s*([\d.]+)%\(n=(\d+)\)\s+wr_craft=\s*([\d.]+)%\(n=(\d+)\)\s+\|\s+"
    r"kl=([\d.]+)\s+ent=([\d.]+)\s+vf=([\d.]+)\s+clip=([\d.]+)%\s+shp=([\d.]+)"
)
EVAL_RE = re.compile(
    r"\[EVAL\s+upd=(\d+)\s+n=(\d+)\]\s+vs\s+\S+:\s+wr=([\d.]+)%\s+place=([\d.]+)\s+1st=([\d.]+)%\s+\(([\d.]+)s\)\s+\|\s+"
    r"vs\s+\S+:\s+wr=([\d.]+)%\s+place=([\d.]+)\s+1st=([\d.]+)%\s+\(([\d.]+)s\)"
)

STATE_LOCK = threading.Lock()
STATE: Dict[str, Any] = {
    "updated_at": None,
    "error": None,
    "gpu": "",
    "updates": [],
    "evals": [],
    "raw_tail": "",
    "total_updates": 150,
}


def parse_log(text: str) -> Dict[str, Any]:
    updates: List[Dict[str, Any]] = []
    evals: List[Dict[str, Any]] = []
    total_updates = 150
    for line in text.splitlines():
        m = UPD_RE.search(line)
        if m:
            total_updates = int(m.group(2))
            updates.append(
                {
                    "upd": int(m.group(1)),
                    "roll_s": float(m.group(3)),
                    "lrn_s": float(m.group(4)),
                    "dps": int(m.group(5)),
                    "wr_prac": float(m.group(6)),
                    "n_prac": int(m.group(7)),
                    "wr_craft": float(m.group(8)),
                    "n_craft": int(m.group(9)),
                    "kl": float(m.group(10)),
                    "ent": float(m.group(11)),
                    "vf": float(m.group(12)),
                    "clip": float(m.group(13)),
                    "shp": float(m.group(14)),
                }
            )
            continue
        em = EVAL_RE.search(line)
        if em:
            evals.append(
                {
                    "upd": int(em.group(1)),
                    "n": int(em.group(2)),
                    "wr_prac": float(em.group(3)),
                    "place_prac": float(em.group(4)),
                    "first_prac": float(em.group(5)),
                    "wr_craft": float(em.group(7)),
                    "place_craft": float(em.group(8)),
                    "first_craft": float(em.group(9)),
                }
            )
    tail = "\n".join(text.splitlines()[-30:])
    return {"updates": updates, "evals": evals, "raw_tail": tail, "total_updates": total_updates}


def poll_loop(args: argparse.Namespace) -> None:
    while True:
        try:
            if args.local_log:
                text = Path(args.local_log).read_text(errors="replace")
                gpu = "local"
            else:
                cmd = [
                    "ssh",
                    "-i",
                    str(Path(args.ssh_key).expanduser()),
                    "-p",
                    str(args.ssh_port),
                    "-o",
                    "ConnectTimeout=8",
                    "-o",
                    "BatchMode=yes",
                    args.ssh_host,
                    f"cat {args.remote_log} 2>/dev/null; echo '___GPU___'; "
                    "nvidia-smi --query-gpu=name,utilization.gpu,memory.used,memory.total --format=csv,noheader 2>/dev/null || true",
                ]
                res = subprocess.run(cmd, capture_output=True, text=True, timeout=15)
                if res.returncode != 0:
                    raise RuntimeError(res.stderr.strip() or f"ssh exit {res.returncode}")
                parts = res.stdout.split("___GPU___", 1)
                text = parts[0]
                gpu = parts[1].strip() if len(parts) > 1 else ""
            parsed = parse_log(text)
            with STATE_LOCK:
                STATE.update(parsed)
                STATE["gpu"] = gpu
                STATE["error"] = None
                STATE["updated_at"] = time.strftime("%H:%M:%S")
        except Exception as exc:
            with STATE_LOCK:
                STATE["error"] = str(exc)
        time.sleep(args.interval)


HTML_PAGE = """<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width,initial-scale=1" />
<title>Pokemon Auto Chess RL — Live RunPod Dashboard</title>
<style>
  :root {
    --bg: #0c0f14; --panel: #141923; --border: #242c3c;
    --text: #e6edf3; --muted: #8b949e; --accent: #58a6ff;
    --green: #3fb950; --orange: #d29922; --purple: #bc8cff; --red: #f85149;
  }
  * { box-sizing: border-box; }
  body { margin: 0; font-family: -apple-system, BlinkMacSystemFont, "Inter", sans-serif; background: var(--bg); color: var(--text); padding: 20px; }
  header { display: flex; flex-wrap: wrap; justify-content: space-between; align-items: baseline; gap: 12px; margin-bottom: 18px; border-bottom: 1px solid var(--border); padding-bottom: 12px; }
  h1 { margin: 0; font-size: 18px; font-weight: 600; }
  .meta { color: var(--muted); font-size: 13px; font-family: ui-monospace, SFMono-Regular, monospace; }
  .cards { display: grid; grid-template-columns: repeat(auto-fit, minmax(170px, 1fr)); gap: 12px; margin-bottom: 18px; }
  .card { background: var(--panel); border: 1px solid var(--border); border-radius: 8px; padding: 12px 14px; }
  .card .label { color: var(--muted); font-size: 11px; text-transform: uppercase; letter-spacing: 0.06em; }
  .card .val { font-size: 22px; font-weight: 600; margin-top: 4px; font-variant-numeric: tabular-nums; }
  .card .sub { color: var(--muted); font-size: 12px; margin-top: 2px; }
  .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(460px, 1fr)); gap: 16px; margin-bottom: 16px; }
  .panel { background: var(--panel); border: 1px solid var(--border); border-radius: 8px; padding: 14px; }
  .panel h2 { margin: 0 0 10px 0; font-size: 14px; font-weight: 600; display: flex; justify-content: space-between; }
  .legend { display: flex; gap: 14px; font-size: 12px; color: var(--muted); }
  .dot { display: inline-block; width: 9px; height: 9px; border-radius: 50%; margin-right: 5px; vertical-align: middle; }
  svg { width: 100%; height: 240px; display: block; }
  table { width: 100%; border-collapse: collapse; font-size: 13px; font-variant-numeric: tabular-nums; }
  th, td { text-align: right; padding: 6px 8px; border-bottom: 1px solid var(--border); }
  th:first-child, td:first-child { text-align: left; }
  th { color: var(--muted); font-weight: 500; font-size: 12px; }
  pre { margin: 0; font-size: 12px; line-height: 1.45; color: #c9d1d9; overflow-x: auto; max-height: 280px; overflow-y: auto; font-family: ui-monospace, SFMono-Regular, monospace; }
</style>
</head>
<body>
<header>
  <h1>Pokemon Auto Chess — Milestone 2 Live RL</h1>
  <div class="meta" id="meta">Connecting...</div>
</header>

<div class="cards">
  <div class="card"><div class="label">Progress</div><div class="val" id="c-upd">—</div><div class="sub" id="c-dps">—</div></div>
  <div class="card"><div class="label">Best Eval vs Practice</div><div class="val" style="color:var(--green)" id="c-prac">—</div><div class="sub" id="c-prac-sub">M2 gate: &gt;55%</div></div>
  <div class="card"><div class="label">Best Eval vs Craft v11</div><div class="val" style="color:var(--accent)" id="c-craft">—</div><div class="sub" id="c-craft-sub">M2 gate: &gt;55%</div></div>
  <div class="card"><div class="label">Rollout WR (Practice)</div><div class="val" id="c-rprac">—</div><div class="sub" id="c-rcraft">—</div></div>
  <div class="card"><div class="label">KL-to-BC / Entropy</div><div class="val" id="c-kl">—</div><div class="sub" id="c-vf">—</div></div>
</div>

<div class="grid">
  <div class="panel">
    <h2>Pairwise Winrate (%)
      <span class="legend">
        <span><i class="dot" style="background:var(--green)"></i>Practice (rollout)</span>
        <span><i class="dot" style="background:var(--accent)"></i>Craft v11 (rollout)</span>
        <span><i class="dot" style="background:var(--orange)"></i>64/128g Eval</span>
      </span>
    </h2>
    <svg id="chart-wr" viewBox="0 0 600 240"></svg>
  </div>
  <div class="panel">
    <h2>Stability: KL-to-BC &amp; Entropy
      <span class="legend">
        <span><i class="dot" style="background:var(--purple)"></i>KL(pi_bc || pi)</span>
        <span><i class="dot" style="background:var(--orange)"></i>Entropy</span>
        <span><i class="dot" style="background:var(--red)"></i>Value Loss</span>
      </span>
    </h2>
    <svg id="chart-stab" viewBox="0 0 600 240"></svg>
  </div>
</div>

<div class="grid">
  <div class="panel">
    <h2>Greedy Eval Checkpoints</h2>
    <table>
      <thead><tr><th>Update</th><th>Games</th><th>vs Practice WR</th><th>Place</th><th>1st%</th><th>vs Craft v11 WR</th><th>Place</th></tr></thead>
      <tbody id="eval-body"><tr><td colspan="7" style="text-align:center;color:var(--muted)">Waiting for first eval...</td></tr></tbody>
    </table>
  </div>
  <div class="panel">
    <h2>Live Log Tail</h2>
    <pre id="log-tail">Loading...</pre>
  </div>
</div>

<script>
function linePath(pts, xFn, yFn) {
  if (!pts.length) return '';
  return pts.map((p, i) => (i ? 'L' : 'M') + xFn(p[0]).toFixed(1) + ',' + yFn(p[1]).toFixed(1)).join(' ');
}

function drawWR(updates, evals, maxUpd) {
  const svg = document.getElementById('chart-wr');
  const W = 600, H = 240, L = 40, R = 14, T = 14, B = 26;
  const xMax = Math.max(maxUpd, updates.length ? updates[updates.length-1].upd : 25);
  const x = u => L + (u / xMax) * (W - L - R);
  const y = v => H - B - (Math.max(0, Math.min(80, v)) / 80) * (H - T - B);
  let h = '';
  for (const g of [0, 20, 40, 55, 60, 80]) {
    const yy = y(g);
    const dash = g === 55 ? 'stroke-dasharray="4 4" stroke="#3fb950"' : 'stroke="#242c3c"';
    h += `<line x1="${L}" y1="${yy}" x2="${W-R}" y2="${yy}" ${dash} stroke-width="1"/>`;
    h += `<text x="${L-6}" y="${yy+4}" text-anchor="end" fill="#8b949e" font-size="11">${g}%</text>`;
  }
  const pRoll = updates.filter(u => u.n_prac > 0).map(u => [u.upd, u.wr_prac]);
  const cRoll = updates.filter(u => u.n_craft > 0).map(u => [u.upd, u.wr_craft]);
  if (pRoll.length) h += `<path d="${linePath(pRoll, x, y)}" fill="none" stroke="#3fb950" stroke-width="2"/>`;
  if (cRoll.length) h += `<path d="${linePath(cRoll, x, y)}" fill="none" stroke="#58a6ff" stroke-width="2"/>`;
  for (const e of evals) {
    h += `<circle cx="${x(e.upd)}" cy="${y(e.wr_prac)}" r="5" fill="#d29922" stroke="#0c0f14" stroke-width="1.5"/>`;
    h += `<circle cx="${x(e.upd)}" cy="${y(e.wr_craft)}" r="5" fill="#58a6ff" stroke="#d29922" stroke-width="1.5"/>`;
  }
  for (let u = 0; u <= xMax; u += Math.max(25, Math.round(xMax / 6 / 5) * 5)) {
    h += `<text x="${x(u)}" y="${H-6}" text-anchor="middle" fill="#8b949e" font-size="11">${u}</text>`;
  }
  svg.innerHTML = h;
}

function drawStab(updates, maxUpd) {
  const svg = document.getElementById('chart-stab');
  const W = 600, H = 240, L = 40, R = 14, T = 14, B = 26;
  const xMax = Math.max(maxUpd, updates.length ? updates[updates.length-1].upd : 25);
  const yMax = Math.max(1.0, ...updates.map(u => Math.max(u.kl, u.ent, u.vf)));
  const x = u => L + (u / xMax) * (W - L - R);
  const y = v => H - B - (Math.max(0, v) / yMax) * (H - T - B);
  let h = '';
  for (let i = 0; i <= 4; i++) {
    const val = (yMax * i) / 4;
    const yy = y(val);
    h += `<line x1="${L}" y1="${yy}" x2="${W-R}" y2="${yy}" stroke="#242c3c" stroke-width="1"/>`;
    h += `<text x="${L-6}" y="${yy+4}" text-anchor="end" fill="#8b949e" font-size="11">${val.toFixed(2)}</text>`;
  }
  h += `<path d="${linePath(updates.map(u=>[u.upd,u.kl]), x, y)}" fill="none" stroke="#bc8cff" stroke-width="2"/>`;
  h += `<path d="${linePath(updates.map(u=>[u.upd,u.ent]), x, y)}" fill="none" stroke="#d29922" stroke-width="2"/>`;
  h += `<path d="${linePath(updates.map(u=>[u.upd,u.vf]), x, y)}" fill="none" stroke="#f85149" stroke-width="1.5" stroke-dasharray="3 3"/>`;
  for (let u = 0; u <= xMax; u += Math.max(25, Math.round(xMax / 6 / 5) * 5)) {
    h += `<text x="${x(u)}" y="${H-6}" text-anchor="middle" fill="#8b949e" font-size="11">${u}</text>`;
  }
  svg.innerHTML = h;
}

async function refresh() {
  try {
    const res = await fetch('/api/status');
    const d = await res.json();
    document.getElementById('meta').textContent =
      (d.error ? 'ERR: ' + d.error + ' | ' : '') +
      (d.gpu || 'GPU: —') + ' | Updated ' + (d.updated_at || '—');
    const last = d.updates[d.updates.length - 1];
    if (last) {
      document.getElementById('c-upd').textContent = `${last.upd} / ${d.total_updates}`;
      document.getElementById('c-dps').textContent = `${last.dps} dec/s | roll ${last.roll_s}s / lrn ${last.lrn_s}s`;
      document.getElementById('c-rprac').textContent = `${last.wr_prac.toFixed(1)}%`;
      document.getElementById('c-rcraft').textContent = `Craft v11: ${last.wr_craft.toFixed(1)}% (n=${last.n_craft})`;
      document.getElementById('c-kl').textContent = `${last.kl.toFixed(3)} / ${last.ent.toFixed(2)}`;
      document.getElementById('c-vf').textContent = `vf=${last.vf.toFixed(3)} | clip=${last.clip.toFixed(1)}%`;
    }
    if (d.evals.length) {
      const bp = d.evals.reduce((a, b) => b.wr_prac > a.wr_prac ? b : a);
      const bc = d.evals.reduce((a, b) => b.wr_craft > a.wr_craft ? b : a);
      document.getElementById('c-prac').textContent = `${bp.wr_prac.toFixed(1)}%`;
      document.getElementById('c-prac-sub').textContent = `place ${bp.place_prac.toFixed(2)} | 1st ${bp.first_prac.toFixed(1)}% (upd ${bp.upd})`;
      document.getElementById('c-craft').textContent = `${bc.wr_craft.toFixed(1)}%`;
      document.getElementById('c-craft-sub').textContent = `place ${bc.place_craft.toFixed(2)} | 1st ${bc.first_craft.toFixed(1)}% (upd ${bc.upd})`;
      document.getElementById('eval-body').innerHTML = d.evals.slice().reverse().map(e =>
        `<tr><td>#${e.upd}</td><td>${e.n}</td><td style="color:var(--green)">${e.wr_prac.toFixed(1)}%</td><td>${e.place_prac.toFixed(2)}</td><td>${e.first_prac.toFixed(1)}%</td><td style="color:var(--accent)">${e.wr_craft.toFixed(1)}%</td><td>${e.place_craft.toFixed(2)}</td></tr>`
      ).join('');
    }
    document.getElementById('log-tail').textContent = d.raw_tail || 'No log lines yet.';
    drawWR(d.updates, d.evals, d.total_updates);
    drawStab(d.updates, d.total_updates);
  } catch (e) {}
}
refresh();
setInterval(refresh, 5000);
</script>
</body>
</html>
"""


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self) -> None:
        if self.path == "/api/status":
            with STATE_LOCK:
                body = json.dumps(STATE).encode("utf-8")
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(body)
        else:
            body = HTML_PAGE.encode("utf-8")
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.end_headers()
            self.wfile.write(body)

    def log_message(self, format: str, *args: Any) -> None:
        return


def main() -> None:
    parser = argparse.ArgumentParser(description="Live RL training dashboard.")
    parser.add_argument("--port", type=int, default=8765)
    parser.add_argument("--interval", type=float, default=10.0)
    parser.add_argument("--local-log", type=str, default=None)
    parser.add_argument("--ssh-host", type=str, default="root@64.247.206.80")
    parser.add_argument("--ssh-port", type=int, default=17480)
    parser.add_argument("--ssh-key", type=str, default="~/.ssh/ascii_box_ed25519")
    parser.add_argument("--remote-log", type=str, default="/workspace/pokemon/.full-build/runpod-m2/run.log")
    args = parser.parse_args()

    t = threading.Thread(target=poll_loop, args=(args,), daemon=True)
    t.start()

    socketserver.TCPServer.allow_reuse_address = True
    with socketserver.TCPServer(("127.0.0.1", args.port), Handler) as httpd:
        print(f"Live RL dashboard running at http://localhost:{args.port}", flush=True)
        httpd.serve_forever()


if __name__ == "__main__":
    main()
