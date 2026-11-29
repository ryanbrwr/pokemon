#!/usr/bin/env python3
"""Verify complete serialized practice captures, including IDs from discarded planning fights."""

import argparse
import os
from pathlib import Path
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[2]


def check(worker, directory):
    modules = ROOT / ".full-upstream" / "node_modules"
    oracle = directory / "calibrate.cjs"
    subprocess.run([str(modules / ".bin" / "esbuild"), "full-match/calibrate.ts", "--packages=external",
                    "--bundle", "--platform=node", "--format=cjs", "--tsconfig=tsconfig.full.json",
                    "--log-level=error", f"--outfile={oracle}"], cwd=ROOT, check=True)
    source = oracle.read_text()
    hook = "  Math.random = rng(seed);"
    if source.count(hook) != 1:
        raise RuntimeError("Cannot locate the pinned room creation hook in the calibration oracle")
    oracle.write_text(source.replace(hook, hook + "\n  globalThis.resetPracticeIds();"))
    preload = directory / "uuid.cjs"
    preload.write_text(
        'let counter = 0;\n'
        'globalThis.resetPracticeIds = () => { counter = 0; };\n'
        'Object.defineProperty(globalThis.crypto || require("node:crypto").webcrypto, "randomUUID",\n'
        '  { value: () => "u" + String(++counter).padStart(5, "0") });\n'
    )
    for policy, seed in [("practice-policy", 92511), ("craft-v6", 92512)]:
        native = directory / f"{policy}-rust.json"
        reference = directory / f"{policy}-ts.json"
        path = f"full-match/benchmark/{policy}.json"
        env = dict(os.environ, PAC_FULL_POLICY=path, PAC_RUST_COMBAT="0", NODE_PATH=str(modules))
        subprocess.run(["node", "--require", str(preload), str(oracle), f"--seed={seed}",
                        "--finish-history=full-match/benchmark/elite-coach-lineups.json",
                        "--finish-stages=24,28", f"--collect-file={reference}"], env=env, cwd=ROOT, check=True)
        subprocess.run([str(worker), "--calibration-capture", f"--policy={path}",
                        f"--seed={seed}", f"--collect-file={native}"], env=env, cwd=ROOT, check=True)
        expected = reference.read_bytes()
        if expected != native.read_bytes():
            raise RuntimeError(f"Capture differs from upstream for {policy} seed {seed}")
        print(f"{policy} seed {seed}: {len(expected):,} identical bytes", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--worker", type=Path, default=ROOT / "sim-rs" / "target" / "release" / "pac-worker")
    parser.add_argument("--output", type=Path, help="Keep reference and native captures in a new directory")
    args = parser.parse_args()
    if args.output:
        directory = args.output.resolve()
        directory.mkdir(parents=True, exist_ok=False)
        check(args.worker.resolve(), directory)
    else:
        with tempfile.TemporaryDirectory(prefix="pac-room-capture-") as temp:
            check(args.worker.resolve(), Path(temp))
