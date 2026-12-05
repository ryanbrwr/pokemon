#!/usr/bin/env python3
"""Targeted item cases: boards built only from units whose single-unit corpus cases are already
identical, with one target item on 1-2 blue units. Isolates item effects from unported abilities.

usage: gen-item-cases.py <cases.jsonl> <oracle.jsonl> <rust.jsonl> <out.jsonl> ITEM [ITEM...] [--n=12] [--stage=20]
"""
import json, random, sys
sys.path.insert(0, __file__.rsplit("/", 1)[0])
from compare import first_divergence

args = [a for a in sys.argv[1:] if not a.startswith("--")]
opts = dict(a[2:].split("=", 1) for a in sys.argv[1:] if a.startswith("--") and "=" in a)
cases_p, oracle_p, rust_p, out_p, items = args[0], args[1], args[2], args[3], args[4:]
n = int(opts.get("n", 12)); stage = int(opts.get("stage", 20))

cases = {}
for l in open(cases_p):
    if l.strip():
        c = json.loads(l)
        if c["id"].startswith("unit-"):
            cases[c["id"]] = c
rust = {}
for l in open(rust_p):
    if l.strip():
        r = json.loads(l)
        if r["id"] in cases:
            rust[r["id"]] = r
clean = set()
for l in open(oracle_p):
    if not l.strip():
        continue
    o = json.loads(l)
    r = rust.get(o["id"])
    if r is None or o.get("error") or r.get("unsupported"):
        continue
    if first_divergence(o, r) is None:
        for side in ("blue", "red"):
            for u in cases[o["id"]][side]["units"]:
                clean.add(u["name"])
pool = sorted(clean)
rng = random.Random(7)
with open(out_p, "w") as f:
    k = 0
    for item in items:
        for i in range(n):
            names = rng.sample(pool, 8)
            def side(ns, with_item):
                us = []
                for j, nm in enumerate(ns):
                    it = [item] if with_item and j < (1 if i % 2 == 0 else 2) else []
                    us.append({"id": f"p{j}", "name": nm, "x": 1 + j, "y": 3, "items": it})
                return {"name": "blue" if with_item else "red", "units": us, "items": [], "level": 4}
            case = {"id": f"titem-{item}-{i:02d}", "stage": stage, "seed": rng.randrange(1, 2**31),
                    "blue": side(names[:4], True), "red": side(names[4:], False)}
            f.write(json.dumps(case) + "\n")
            k += 1
print(f"wrote {k} cases from a pool of {len(pool)} clean units to {out_p}")
