#!/usr/bin/env python3
"""Splits a game-oracle --cpu-prof profile into combat / non-combat time.

usage: python3 sim-rs/game-parity/profile-split.py <file.cpuprofile> [--top=N]

Each sample's self time is attributed by its stack: under pacCombatStart/pacCombatUpdate (the
replayer's wrappers of Simulation.start/update) -> "combat"; else under an "ev_<kind>" runner (the
replayer names one per event kind) -> that kind; else "outside events" (module load, log parsing,
snapshots/hashing, room creation). The top self-time functions of the non-combat part are listed too.
"""
import collections
import json
import sys

args = [a for a in sys.argv[1:] if not a.startswith("--")]
top = int(next((a.split("=")[1] for a in sys.argv[1:] if a.startswith("--top=")), "15"))
profile = json.load(open(args[0]))
nodes = {n["id"]: n for n in profile["nodes"]}
parent = {}
for n in profile["nodes"]:
    for c in n.get("children", []):
        parent[c] = n["id"]
self_time = collections.Counter()
for sample, delta in zip(profile["samples"], profile["timeDeltas"]):
    self_time[sample] += delta

def bucket(node_id):
    kind = None
    i = node_id
    while i is not None:
        name = nodes[i]["callFrame"]["functionName"]
        if name in ("pacCombatStart", "pacCombatUpdate"):
            return "combat", None
        if name.startswith("ev_"):
            kind = name[3:]
        i = parent.get(i)
    return ("non-combat", kind) if kind else ("outside events", None)

split = collections.Counter()
kinds = collections.Counter()
functions = collections.Counter()
for node_id, t in self_time.items():
    b, kind = bucket(node_id)
    split[b] += t
    if kind:
        kinds[kind] += t
    if b == "non-combat":
        cf = nodes[node_id]["callFrame"]
        url = cf["url"].split("/")[-1] or "(native)"
        functions[f'{cf["functionName"] or "(anonymous)"} {url}:{cf["lineNumber"] + 1}'] += t
total = sum(split.values())
print(f"total {total / 1e6:.2f}s")
for b, t in split.most_common():
    print(f"  {b:15s} {t / 1e6:7.2f}s {100 * t / total:5.1f}%")
inside = split["combat"] + split["non-combat"]
if inside:
    print(f"inside events: combat {100 * split['combat'] / inside:.1f}%, non-combat {100 * split['non-combat'] / inside:.1f}%")
print("non-combat by event kind:")
for k, t in kinds.most_common(top):
    print(f"  {k:32s} {t / 1e6:7.2f}s")
print("non-combat top self-time functions:")
for k, t in functions.most_common(top):
    print(f"  {t / 1e6:7.2f}s  {k}")
