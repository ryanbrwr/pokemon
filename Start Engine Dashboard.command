#!/bin/sh
set -eu
cd "$(dirname "$0")"
port=47835
if curl -fsS "http://127.0.0.1:$port/api/benchmark" >/dev/null 2>&1; then
  open "http://127.0.0.1:$port/benchmark"
  exit
fi
python3 full-match/benchmark_dashboard.py --port "$port" --open
