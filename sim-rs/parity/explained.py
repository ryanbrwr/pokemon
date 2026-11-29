#!/usr/bin/env python3
"""Stricter companion to compare.py: a case with `unsupported` features only counts as explained
if its first divergence happens at or after the first tick an unsupported feature was hit
(from the Rust trace's `unsupportedTicks`). Everything else is a real mismatch.

usage: explained.py <oracle.traces.jsonl> <rust.traces.jsonl> [--show=N] [--feature=substr]
"""
import json, sys
from collections import Counter
sys.path.insert(0, __file__.rsplit("/", 1)[0])
from compare import load, first_divergence

args = [a for a in sys.argv[1:] if not a.startswith("--")]
opts = dict(a[2:].split("=", 1) for a in sys.argv[1:] if a.startswith("--") and "=" in a)
def stream(pa, pb):
    # both files are in case order (the Rust runner preserves input order): zip them lazily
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
show = int(opts.get("show", 10))
feat = opts.get("feature")
ok = explained = 0
total_ticks = matched_ticks = 0
early = []
blockers = Counter()
for cid, a, b in stream(args[0], args[1]):
    if b is None or a.get("error"):
        continue
    if feat and not any(feat in u for u in b.get("unsupported", [])):
        continue
    div = first_divergence(a, b)
    total_ticks += len(a["frames"])
    matched_ticks += div[0] if div else len(a["frames"])
    us = b.get("unsupported") or []
    ut = b.get("unsupportedTicks") or []
    if div is None:
        ok += 1
        continue
    first_u = min(ut) if ut else None
    if first_u is not None and div[0] >= first_u:
        explained += 1
        blockers[us[ut.index(first_u)]] += 1
    else:
        early.append((cid, div, list(zip(us, ut))[:3]))
print(f"ticks matched before first divergence: {matched_ticks}/{total_ticks} ({100 * matched_ticks / max(total_ticks, 1):.1f}%)")
print(f"identical {ok}  explained-by-unsupported {explained}  REAL-MISMATCH {len(early)}")
for cid, (t, why), u in early[:show]:
    print(f"  {cid} @tick {t}: {why}   unsupported={u}")
print("first unsupported feature hit (explained cases):")
for k, v in blockers.most_common(show * 2):
    print(f"  {v:5d} {k}")
