#!/usr/bin/env python3
"""Summarizes the corpus: python3 sim-rs/game-parity/manifest.py [data dir] > data/manifest.json"""
import gzip
import json
import os
import sys

data = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(__file__), "data")
logs, traces = os.path.join(data, "logs"), os.path.join(data, "traces")
games = []
for f in sorted(os.listdir(logs)):
    if not f.endswith(".log.jsonl.gz"):
        continue
    name = f[: -len(".log.jsonl.gz")]
    with gzip.open(os.path.join(logs, f), "rt") as fh:
        lines = fh.read().splitlines()
    header, footer = json.loads(lines[0]), json.loads(lines[-1])
    trace = os.path.join(traces, name + ".trace.jsonl.gz")
    steps, ok = None, None
    if os.path.exists(trace):
        with gzip.open(trace, "rt") as fh:
            tl = fh.read().splitlines()
        steps, ok = len(tl) - 3, json.loads(tl[-1]).get("ok")
    games.append({
        "name": name, "seed": header["seed"], "run": header.get("run"),
        "seats": [s["entrant"] for s in header["seats"]],
        "finalStage": footer["stage"], "incomplete": footer["incomplete"], "events": footer["events"],
        "logLines": len(lines), "rng": footer["rng"], "uuid": footer["uuid"],
        "placements": footer["placements"], "stats": footer["stats"], "commands": footer["commands"],
        "logBytes": os.path.getsize(os.path.join(logs, f)),
        "traceBytes": os.path.getsize(trace) if os.path.exists(trace) else None, "traceSteps": steps, "replayOk": ok,
    })
total = lambda k: sum(g[k] or 0 for g in games)
summary = {
    "games": len(games), "runs": sorted({(g["run"] or {}).get("label", "?") for g in games}),
    "finalStages": sorted(g["finalStage"] for g in games),
    "events": total("events"), "traceSteps": total("traceSteps"),
    "logBytes": total("logBytes"), "traceBytes": total("traceBytes"),
    "replayOk": sum(1 for g in games if g["replayOk"]),
    "policyDraws": sum(g["stats"]["policyDraws"] for g in games),
    "policyUuids": sum(g["stats"]["policyUuids"] for g in games),
    "literalDraws": sum(g["stats"]["literalDraws"] for g in games),
    "nestedPickDeviations": sum(g["stats"]["nestedPickDeviations"] for g in games),
    "mixedStreamEvents": sum(g["stats"]["mixedStreamEvents"] for g in games),
}
print(json.dumps({"summary": summary, "games": games}, indent=1))
