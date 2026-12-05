#!/usr/bin/env python3
"""Diff Rust traces against upstream (oracle) traces, tick by tick.

usage: compare.py <oracle.traces.jsonl> <rust.traces.jsonl> [--show=5] [--json=report.json]

A case passes only if every frame (RNG call count, unit order, every traced field), every
ability cast and the winner are identical. A Rust trace may set "unsupported": [...] to say
it hit unported logic; such cases are reported separately with the tick where that happened.
"""
import json, sys
from collections import Counter

FIELDS = ["uid", "team", "hp", "maxHP", "shield", "pp", "x", "y", "atk", "def", "speDef", "ap",
          "speed", "range", "critChance", "critPower", "luck", "status"]


def load(path):
    out = {}
    with open(path) as f:
        for line in f:
            if line.strip():
                t = json.loads(line)
                out[t["id"]] = t
    return out


def first_divergence(a, b):
    """Return (tick, description) of the first difference, or None."""
    fa, fb = a["frames"], b["frames"]
    for tick in range(max(len(fa), len(fb))):
        if tick >= len(fa) or tick >= len(fb):
            return tick, f"fight length: oracle {len(fa) - 1} ticks, rust {len(fb) - 1} ticks"
        x, y = fa[tick], fb[tick]
        ux, uy = x["units"], y["units"]
        if len(ux) != len(uy) or [r[0] for r in ux] != [r[0] for r in uy]:
            return tick, f"units: oracle {[a['names'].get(r[0], r[0]) for r in ux]} rust {[b['names'].get(r[0], r[0]) for r in uy]}"
        for rx, ry in zip(ux, uy):
            for i, (vx, vy) in enumerate(zip(rx, ry)):
                if vx != vy:
                    return tick, f"{a['names'].get(rx[0], rx[0])}({rx[0]}).{FIELDS[i]}: oracle {vx} rust {vy}"
        if x["rng"] != y["rng"]:
            return tick, f"rng calls: oracle {x['rng']} rust {y['rng']}"
    ca, cb = [tuple(c) for c in a["casts"]], [tuple(c) for c in b["casts"]]
    if ca != cb:
        for i, (p, q) in enumerate(zip(ca, cb)):
            if p != q:
                return p[0], f"cast #{i}: oracle {p} rust {q}"
        return (ca if len(ca) > len(cb) else cb)[min(len(ca), len(cb))][0], f"cast count: oracle {len(ca)} rust {len(cb)}"
    if a["winner"] != b["winner"]:
        return len(fa) - 1, f"winner: oracle {a['winner']} rust {b['winner']}"
    return None


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    opts = dict(a[2:].split("=", 1) for a in sys.argv[1:] if a.startswith("--") and "=" in a)
    oracle, rust = load(args[0]), load(args[1])
    show = int(opts.get("show", 5))
    passed, failed, unsupported, missing, errored = [], [], [], [], []
    blockers = Counter()
    matched_ticks = total_ticks = 0
    for cid, a in oracle.items():
        b = rust.get(cid)
        total_ticks += len(a["frames"])
        if a.get("error"):
            errored.append(cid)
            continue
        if b is None:
            missing.append(cid)
            continue
        div = first_divergence(a, b)
        stop = div[0] if div else len(a["frames"])
        matched_ticks += stop
        if b.get("unsupported"):
            unsupported.append((cid, b["unsupported"], div))
            for u in set(b["unsupported"]):
                blockers[u] += 1
        elif div is None:
            passed.append(cid)
        else:
            failed.append((cid, div))
    n = len(oracle)
    print(f"cases {n}: pass {len(passed)}  FAIL {len(failed)}  unsupported {len(unsupported)}  missing {len(missing)}  oracle-error {len(errored)}")
    print(f"ticks matched before first divergence: {matched_ticks}/{total_ticks} ({100 * matched_ticks / max(total_ticks, 1):.1f}%)")
    for cid, (tick, why) in failed[:show]:
        print(f"  FAIL {cid} @tick {tick}: {why}")
    if blockers:
        print("top unported features blocking cases:")
        for name, count in blockers.most_common(show * 3):
            print(f"  {count:5d}  {name}")
    if "json" in opts:
        with open(opts["json"], "w") as f:
            json.dump({"passed": passed, "failed": failed, "unsupported": [(c, u) for c, u, _ in unsupported],
                       "blockers": blockers.most_common(), "matchedTicks": matched_ticks, "totalTicks": total_ticks}, f)
    sys.exit(0 if not failed and not missing else 1)


if __name__ == "__main__":
    main()
