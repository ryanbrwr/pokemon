#!/usr/bin/env python3
"""Rank items / passives-by-unit by how often they appear in REAL-MISMATCH cases vs clean cases.

usage: attribute.py <cases.jsonl> <oracle.jsonl> <rust.jsonl> [--prefix=item-] [--show=N] [--ids=out.txt]
A case is "bad" when it is a real mismatch (diverges before any unsupported tick), "good" when it
is identical. Prints, per item, bad/good counts and the bad cases whose diverging unit holds it.
"""
import json, sys
from collections import Counter, defaultdict
sys.path.insert(0, __file__.rsplit("/", 1)[0])
from compare import first_divergence


def stream(pa, pb):
    with open(pa) as fa, open(pb) as fb:
        rb = {}
        for la in fa:
            if not la.strip():
                continue
            a = json.loads(la)
            while a["id"] not in rb:
                lb = fb.readline()
                if not lb:
                    break
                if lb.strip():
                    b = json.loads(lb)
                    rb[b["id"]] = b
            yield a["id"], a, rb.pop(a["id"], None)

args = [a for a in sys.argv[1:] if not a.startswith("--")]
opts = dict(a[2:].split("=", 1) for a in sys.argv[1:] if a.startswith("--") and "=" in a)
prefix = opts.get("prefix", "")
cases = {}
with open(args[0]) as f:
    for l in f:
        if l.strip():
            c = json.loads(l)
            if c["id"].startswith(prefix):
                cases[c["id"]] = c
bad, good, at_unit = Counter(), Counter(), Counter()
bad_ids = defaultdict(list)
for cid, a, b in stream(args[1], args[2]):
    if cid not in cases or b is None or a.get("error"):
        continue
    div = first_divergence(a, b)
    ut = b.get("unsupportedTicks") or []
    items = Counter()
    for side in ("blue", "red"):
        for u in cases[cid][side]["units"]:
            for it in u.get("items", []):
                items[it] += 1
        for it in cases[cid][side].get("items", []):
            items["inv:" + it] += 1
    if div is None:
        for it in items:
            good[it] += 1
    elif not ut or div[0] < min(ut):
        for it in items:
            bad[it] += 1
            bad_ids[it].append(cid)
        why = div[1]
        for side in ("blue", "red"):
            for u in cases[cid][side]["units"]:
                if u["name"] + "(" in why:
                    for it in u.get("items", []):
                        at_unit[it] += 1
show = int(opts.get("show", 40))
rows = sorted(bad, key=lambda k: (-at_unit[k], -bad[k]))
print("item                         bad  good  at-diverging-unit  example")
for k in rows[:show]:
    print(f"{k:28s} {bad[k]:4d} {good[k]:5d} {at_unit[k]:6d}            {bad_ids[k][0]}")
if "ids" in opts:
    with open(opts["ids"], "w") as f:
        for k in rows:
            f.write(f"{k} {' '.join(bad_ids[k])}\n")
