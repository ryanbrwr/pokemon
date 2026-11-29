#!/usr/bin/env python3
"""Merge per-process live captures into one cases file (with the live outcome attached)."""
import json, pathlib, sys
src, out = pathlib.Path(sys.argv[1]), sys.argv[2]
outcomes = {}
for f in sorted(src.glob("outcomes-*.jsonl")):
    for line in f.open():
        r = json.loads(line); outcomes[r["id"]] = r["winner"]
n = 0
with open(out, "w") as w:
    for f in sorted(src.glob("cases-*.jsonl")):
        for line in f.open():
            r = json.loads(line)
            r["liveWinner"] = outcomes.get(r["id"])
            w.write(json.dumps(r) + "\n"); n += 1
print(f"merged {n} live cases ({sum(1 for v in outcomes.values())} with outcomes) -> {out}")
