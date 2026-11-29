#!/usr/bin/env python3
"""Compare standalone pac-worker outputs with the upstream TypeScript self-play loop."""

import argparse
import gzip
import json
import os
from pathlib import Path
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[2]
CRAFT = "full-match/benchmark/craft-v6.json"


def run(program, args, env, output):
    output.mkdir(parents=True)
    log = output / "stdout.log"
    with log.open("wb") as stream:
        result = subprocess.run([*program, *args, "--output=" + str(output)],
                                cwd=ROOT, env=env, stdout=stream, stderr=subprocess.STDOUT)
    if result.returncode:
        raise RuntimeError(log.read_text()[-4000:])


def compare_outputs(native, reference):
    files = {p.name for p in reference.iterdir() if p.name != "stdout.log"}
    actual = {p.name for p in native.iterdir() if p.name != "stdout.log"}
    if not files or files != actual:
        raise ValueError(f"Different file sets: {sorted(actual)} and {sorted(files)}")
    for name in sorted(files):
        read = gzip.decompress if name.endswith(".gz") else bytes
        a, b = (read((d / name).read_bytes()) for d in (native, reference))
        if a != b:
            offset = next((i for i, pair in enumerate(zip(a, b)) if pair[0] != pair[1]), min(len(a), len(b)))
            raise ValueError(f"{name} differs at byte {offset}. Native and reference lengths are {len(a)} and {len(b)}.")
    return ", ".join(sorted(files))


def check(workdir, worker, node_modules):
    reference = workdir / "self-play.cjs"
    subprocess.run([str(node_modules / ".bin" / "esbuild"), "full-match/self-play.ts", "--bundle",
                    "--platform=node", "--format=cjs", "--packages=external", "--tsconfig=tsconfig.full.json",
                    "--outfile=" + str(reference), "--log-level=warning"], cwd=ROOT, check=True)
    env = {**os.environ, "PAC_RUST_COMBAT": "1", "PAC_RUST_GAME": "0", "PAC_NO_SCHEMA_TRACKING": "2",
           "NODE_PATH": str(node_modules)}
    for name in ("PAC_GAME_LOG_DIR", "PAC_RUST_GAME_AUDIT", "PAC_WORKER_TRACE"):
        env.pop(name, None)
    curve = workdir / "level-curve.json"
    curve.write_text(json.dumps([min(9, 1 + stage // 3) for stage in range(60)]))
    schedule = ["--workers=2", "--validation-games=2", "--seed=1966000020"]
    training = ["--rl", "--rl-gradient-only", "--generations=1", "--games=1", "--workers=1", "--seed=1966000020"]
    # Bootstrap a real checkpoint for the subsequent evaluation arms.
    cases = [
        ("training", [*training, "--rl-full-actions", "--rl-worker-gradients", "--rl-balance-phases"]),
        ("craft", [*schedule, "--candidate=" + CRAFT, "--opponent=" + CRAFT, "--capture-gold",
                   "--capture-opponent-rounds", "--capture-both-board-audits", "--capture-value-states",
                   "--explore-spending=.3"]),
        ("mixed", [*schedule, "--rl-full-actions", "--rl-eval=" + str(workdir / "training" / "reference" / "rl-checkpoint.json"),
                   "--opponent=" + CRAFT, "--capture-action-audit", "--rl-eval-preparation-control=anchor-loo-roster",
                   "--rl-eval-craft-level-curve=" + str(curve)]),
        ("foundation", [*training, "--rl-foundation=" + CRAFT, "--rl-spending-macros",
                        "--rl-foundation-strategy-only", "--rl-draft-policy"]),
    ]
    for name, args in cases:
        native, original = (workdir / name / backend for backend in ("native", "reference"))
        subprocess.run([str(worker), "--supports", *args], cwd=ROOT, env=env, check=True)
        run(["node", str(reference)], args, env, original)
        run([str(worker)], args, env, native)
        print(f"{name} matched {compare_outputs(native, original)}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--worker", type=Path, default=ROOT / "sim-rs" / "target" / "release" / "pac-worker")
    parser.add_argument("--node-modules", type=Path, default=ROOT / ".full-upstream" / "node_modules")
    parser.add_argument("--output", type=Path, help="Keep both sets of output in a new directory")
    args = parser.parse_args()
    if args.output:
        workdir = args.output.resolve()
        workdir.mkdir(parents=True, exist_ok=False)
        check(workdir, args.worker.resolve(), args.node_modules.resolve())
    else:
        with tempfile.TemporaryDirectory(prefix="pac-worker-parity-") as tmp:
            check(Path(tmp), args.worker.resolve(), args.node_modules.resolve())


if __name__ == "__main__":
    main()
