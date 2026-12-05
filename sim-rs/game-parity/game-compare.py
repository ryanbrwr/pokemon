#!/usr/bin/env python3
"""Streaming comparator for game traces (pac-game-trace/1): reports the first divergence per game.

usage:
  python3 sim-rs/game-parity/game-compare.py <expected trace | dir> <actual trace | dir> [--all] [--json] [--ignore-keys=k1,k2] [--unordered]

Files are matched by game name (<name>.trace.jsonl[.gz]) when directories are given. Each side is
streamed line by line; the full state is rebuilt from the init snapshot plus every step's diff ("d")
or taken from a step's full "state" (an actual trace may emit full snapshots instead of diffs).
Per step it compares the metadata (ev, kind, stage, phase, rng, uuid) and then the state, key order
of objects included (map insertion order is part of the game state). Numbers compare exactly.

Prints, per game: OK, or the first divergence: step, event index, event kind, stage/phase, the
path of the first differing field and both values. Exit code 1 if any game diverges or is missing.
--all keeps going after the first divergence and reports one line per diverging step (capped).
"""
import gzip
import json
import os
import sys

META = ("ev", "kind", "stage", "phase", "rng", "uuid")
UNORDERED = False  # --unordered: ignore object key order (insertion order) differences
IGNORE = set()  # --ignore-keys=a,b: object keys skipped at any depth (e.g. v7 fields a port does not snapshot yet)


def open_lines(path):
    f = gzip.open(path, "rt") if path.endswith(".gz") else open(path)
    for line in f:
        if line.strip():
            yield json.loads(line)


def apply_ops(state, ops):
    for op in ops:
        path = op[1]
        if not path:
            if op[0] == "s":
                state = op[2]
            continue
        target = state
        for key in path[:-1]:
            target = target[key]
        last = path[-1]
        if op[0] == "s":
            target[last] = op[2]
        else:
            del target[last]
    return state


def first_difference(a, b, path=()):
    """Path and values of the first difference (key order sensitive), or None."""
    if isinstance(a, dict) and isinstance(b, dict):
        ka, kb = [k for k in a if k not in IGNORE], [k for k in b if k not in IGNORE]
        if ka != kb:
            missing = [k for k in ka if k not in b]
            extra = [k for k in kb if k not in a]
            if missing or extra:
                return path, f"keys missing={missing[:5]} extra={extra[:5]}", ""
            if not UNORDERED:
                return path, f"key order {ka[:8]}", f"{kb[:8]}"
        for k in ka:
            d = first_difference(a[k], b[k], path + (k,))
            if d:
                return d
        return None
    if isinstance(a, list) and isinstance(b, list):
        if len(a) != len(b):
            for i, (x, y) in enumerate(zip(a, b)):
                d = first_difference(x, y, path + (i,))
                if d:
                    return d
            return path + ("<len>",), len(a), len(b)
        for i, (x, y) in enumerate(zip(a, b)):
            d = first_difference(x, y, path + (i,))
            if d:
                return d
        return None
    if type(a) is not type(b) and not (isinstance(a, (int, float)) and isinstance(b, (int, float)) and not isinstance(a, bool) and not isinstance(b, bool)):
        return path, a, b
    if a != b:
        return path, a, b
    return None


def short(v, n=160):
    s = json.dumps(v)
    return s if len(s) <= n else s[:n] + "..."


def compare(expected_path, actual_path, report_all=False):
    """Returns a list of divergence dicts (empty when the traces agree)."""
    exp, act = open_lines(expected_path), open_lines(actual_path)
    he, ha = next(exp, None), next(act, None)
    found = []
    if not he or not ha:
        return [{"step": None, "what": "empty trace"}]
    se, sa = None, None
    step = 0
    in_sync = False  # both states verified equal (order included) as of the previous step
    while True:
        e, a = next(exp, None), next(act, None)
        if e is None or a is None:
            if e is not a:
                found.append({"step": step, "what": "trace ended early on the " + ("expected" if e is None else "actual") + " side"})
            break
        if e.get("end") or a.get("end"):
            if not (e.get("end") and a.get("end")):
                found.append({"step": step, "what": "trace ended early on the " + ("actual" if e.get("end") is None else "expected") + " side",
                              "ev": e.get("ev"), "kind": e.get("kind")})
            else:
                for key in ("events", "rng", "uuid", "placements"):
                    if e.get(key) != a.get(key):
                        found.append({"step": "end", "path": key, "expected": e.get(key), "actual": a.get(key)})
                        break
            break
        step = e.get("step", step + 1)
        se = e["state"] if "state" in e else apply_ops(se, e.get("d", []))
        sa = a["state"] if "state" in a else apply_ops(sa, a.get("d", []))
        meta = next((k for k in META if e.get(k) != a.get(k)), None)
        diff = None
        if meta is None and not (in_sync and "d" in e and "d" in a and e["d"] == a["d"]):
            diff = first_difference(se, sa)
        in_sync = meta is None and diff is None
        if meta or diff:
            entry = {"step": step, "ev": e.get("ev"), "kind": e.get("kind"), "stage": e.get("stage"), "phase": e.get("phase")}
            if meta:
                entry.update(path="." + meta, expected=e.get(meta), actual=a.get(meta))
            else:
                entry.update(path="/".join(str(p) for p in diff[0]) or "/", expected=diff[1], actual=diff[2])
            found.append(entry)
            if not report_all or len(found) >= 50:
                break
            # Resynchronize on the expected side so later steps are judged on their own.
            sa = json.loads(json.dumps(se))
            in_sync = True
    return found


def trace_files(path):
    if os.path.isdir(path):
        return {f.split(".trace.jsonl")[0]: os.path.join(path, f) for f in sorted(os.listdir(path)) if ".trace.jsonl" in f}
    return {os.path.basename(path).split(".trace.jsonl")[0]: path}


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    if len(args) != 2:
        print(__doc__)
        sys.exit(2)
    report_all, as_json = "--all" in sys.argv, "--json" in sys.argv
    global UNORDERED
    UNORDERED = "--unordered" in sys.argv
    for a in sys.argv[1:]:
        if a.startswith("--ignore-keys="):
            IGNORE.update(k for k in a.split("=", 1)[1].split(",") if k)
    expected, actual = trace_files(args[0]), trace_files(args[1])
    if len(expected) == 1 and len(actual) == 1:
        actual = {next(iter(expected)): next(iter(actual.values()))}
    bad = 0
    results = {}
    for name, path in expected.items():
        if name not in actual:
            results[name] = [{"what": "missing actual trace"}]
        else:
            results[name] = compare(path, actual[name], report_all)
        if results[name]:
            bad += 1
        if not as_json:
            if not results[name]:
                print(f"{name}: OK")
            for d in results[name]:
                if "path" in d:
                    print(f"{name}: step {d['step']} ev {d.get('ev')} ({d.get('kind')}, stage {d.get('stage')}, phase {d.get('phase')}): "
                          f"{d['path']} expected {short(d['expected'])} actual {short(d['actual'])}")
                else:
                    print(f"{name}: step {d.get('step')}: {d['what']}")
    if as_json:
        print(json.dumps(results, indent=1))
    else:
        print(f"{len(expected) - bad}/{len(expected)} games match")
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
