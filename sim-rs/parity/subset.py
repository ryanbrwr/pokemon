#!/usr/bin/env python3
"""Cut a parity subset: the cases whose Rust trace recorded an unsupported feature matching
`feature` (substring, e.g. "ability:POWDER" or "item:"), plus the matching oracle traces.

usage: subset.py <feature> <out_prefix> [--rust=parity/data/rust.traces.jsonl]
           [--cases=parity/data/cases.jsonl] [--oracle=parity/data/oracle.traces.jsonl] [--first]
  --first: only cases where `feature` is the FIRST unsupported feature hit (i.e. porting it
           is what unblocks them)
writes <out_prefix>.cases.jsonl and <out_prefix>.oracle.jsonl
"""
import json, sys
args = [a for a in sys.argv[1:] if not a.startswith("--")]
opts = dict((a[2:].split("=", 1) + [""])[:2] for a in sys.argv[1:] if a.startswith("--"))
feature, prefix = args[0], args[1]
rust = opts.get("rust") or "parity/data/rust.traces.jsonl"
cases = opts.get("cases") or "parity/data/cases.jsonl"
oracle = opts.get("oracle") or "parity/data/oracle.traces.jsonl"
want = set()
with open(rust) as f:
    for line in f:
        t = json.loads(line)
        us, ts = t.get("unsupported") or [], t.get("unsupportedTicks") or []
        if not us:
            continue
        if "first" in opts:
            hit = feature in us[ts.index(min(ts))] if ts else False
        else:
            hit = any(feature in u for u in us)
        if hit:
            want.add(t["id"])
n = 0
with open(cases) as f, open(prefix + ".cases.jsonl", "w") as out:
    for line in f:
        if line.strip() and json.loads(line)["id"] in want:
            out.write(line); n += 1
with open(oracle) as f, open(prefix + ".oracle.jsonl", "w") as out:
    for line in f:
        # ids are the first field: avoid parsing the whole (large) trace
        cid = line[7:line.index('"', 7)]
        if cid in want:
            out.write(line)
print(f"{n} cases -> {prefix}.cases.jsonl / {prefix}.oracle.jsonl")
