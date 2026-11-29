#!/usr/bin/env python3
"""Retest a selected search action on future seeds unused for selecting it."""

if __name__ == "__main__":
    from native_fleet import dispatch_controller
    dispatch_controller("audit-search-futures")

import argparse
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
import json
from pathlib import Path
from random import Random
import shutil
from statistics import mean, variance
import subprocess
from tempfile import TemporaryDirectory

from native_bundle_overlay import NATIVE_OVERLAY, copy_overlay_sources


ROOT = Path(__file__).resolve().parents[1]
BOAT = str(ROOT / ".full-build/boat/boat")
REMOTE = NATIVE_OVERLAY + r"""
set -eu
data=$1
shift
(cd "$data" && sha256sum -c checksums >/dev/null)
pac_compile_overlay "$data"
sh full-match/run-native.sh --rl-search="$data/checkpoint.json" --output="$data/holdout" +  --search-frozen="$data/frozen.json" --search-scripted="$data/scripted.json" +  --search-ranked-targets --workers=12 "$@" >&2
cat "$data/holdout/rl-search.json"
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("collection", type=Path)
    parser.add_argument("pool", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--futures", type=int, default=32)
    parser.add_argument("--phase-aligned", action="store_true",
                        help="Use a separate shared random stream in each later stage and phase.")
    parser.add_argument("--root-indices", type=int, nargs="+")
    parser.add_argument("--frozen", type=Path, required=True)
    parser.add_argument("--scripted", type=Path, required=True)
    args = parser.parse_args()
    if not 2 <= args.futures <= 128:
        parser.error("Choose two to 128 independent futures per action.")
    config = json.loads((args.collection / "collection-plan.json").read_text())
    model = Path(json.loads((args.collection / "parent.json").read_text())["checkpoint"])
    inputs = {"checkpoint.json": model, "frozen.json": args.frozen, "scripted.json": args.scripted}
    digests = {name: sha256(path.read_bytes()).hexdigest() for name, path in inputs.items()}
    if (digests["checkpoint.json"] != config["checkpointSha256"] or
        [digests["frozen.json"], digests["scripted.json"]] != config["mixedOpponentSha256"]):
        parser.error("The audit requires the exact model and opponents used to collect roots.")

    roots = []
    samples = (sorted(args.collection.glob("root-*.json")) if args.root_indices is None else
               [args.collection / f"root-{index:03}.json" for index in sorted(set(args.root_indices))])
    for sample in samples:
        root_hash = json.loads(sample.read_text())["rootHash"]
        records = [json.loads(line.partition("=")[2]) for line in sample.with_suffix(".log").read_text().splitlines()
                   if line.startswith("PAC_RL_SEARCH=")]
        recorded = next(row for row in records if row["rootHash"] == root_hash)
        roots.append(recorded)
    pool = json.loads(args.pool.read_text())
    machines = list(dict.fromkeys(pool["workers"].values()))
    if len(roots) < 2 or len(machines) < len(roots):
        parser.error("The audit requires at least two roots and one retained worker per root.")
    args.output.mkdir(parents=True, exist_ok=True)

    def evaluate(root, machine, data):
        baseline, proposed = root["policyIndex"], root["best"]["index"]
        if baseline == proposed:
            return {"rootHash": root["rootHash"], "testedChange": False, "gain": 0}
        logfile = args.output / (root["rootHash"][:12] + ".log")
        recorded = logfile.read_text().splitlines() if logfile.is_file() else ()
        report = next((json.loads(line.partition("=")[2]) for line in reversed(recorded)
                       if line.startswith("PAC_RL_SEARCH=")), None)
        if report is None:
            with logfile.open("a") as log:
                subprocess.run([BOAT, "push", "--no-update", "--to", f"/home/user/{pool['directory']}/{data.name}",
                                machine, str(data)], cwd=ROOT, stdout=log, stderr=subprocess.STDOUT, check=True, timeout=45)
                flags = [f"--seed={root['seed']}", f"--search-stage={root['stage']}", f"--search-seat={root['seat']}",
                         f"--search-diagnostic={root['diagnostic']}", f"--search-action-indices={baseline},{proposed}",
                         f"--search-future-offset={root['futuresPerAction']}", f"--search-futures={args.futures}"]
                if root.get("fieldingTarget"):
                    flags.append("--search-fielding-target=" + root["fieldingTarget"])
                if args.phase_aligned:
                    flags.append("--search-phase-aligned-futures")
                call = subprocess.run([BOAT, "exec", "--no-update", "--timeout", "380", "--cwd", pool["directory"],
                                       machine, "--", "sh", "-c", REMOTE, "audit", data.name, *flags],
                                      cwd=ROOT, capture_output=True, text=True, timeout=395)
                response = json.loads(call.stdout)
                log.write(call.stderr + response.get("stderr", ""))
                if call.returncode or response.get("success") is not True:
                    raise RuntimeError(f"Boat could not replay the held-out futures for {root['rootHash']}.")
                report = json.loads(response["stdout"])
        outcomes = {row["index"]: row["placements"] for row in [report["best"], *report["alternatives"]]}
        if (report["rootHash"] != root["rootHash"] or report["policyIndex"] != baseline or
            bool(report.get("phaseAlignedFutures")) != args.phase_aligned or
            set(outcomes) != {baseline, proposed} or any(len(places) != args.futures for places in outcomes.values()) or
            len(set(report["futureSeeds"])) != args.futures or set(report["futureSeeds"]) & set(root["futureSeeds"])):
            raise ValueError("The audit changed its starting position, comparison actions, or held-out seeds.")
        differences = [a - b for a, b in zip(outcomes[baseline], outcomes[proposed])]
        return {"rootHash": root["rootHash"], "testedChange": True,
                "gain": mean(differences), "pairedVariance": variance(differences)}

    with TemporaryDirectory(prefix="pac-search-audit-") as temp, ThreadPoolExecutor(max_workers=len(roots)) as executor:
        data = Path(temp)
        for name, source in inputs.items():
            shutil.copyfile(source, data / name)
        copy_overlay_sources(ROOT, data)
        (data / "checksums").write_text("".join(
            f"{sha256(path.read_bytes()).hexdigest()}  {path.name}\n" for path in sorted(data.iterdir())))
        rows = list(executor.map(lambda pair: evaluate(*pair, data), zip(roots, machines)))
    gains = [row["gain"] for row in rows]
    random = Random(307193)
    draws = sorted(mean(random.choices(gains, k=len(gains))) for _ in range(8000))
    audit = {"roots": len(rows), "testedChanges": sum(row["testedChange"] for row in rows),
             "futuresPerAction": args.futures, "phaseAligned": args.phase_aligned,
             "meanPlacementGain": mean(gains),
             "interval95": [draws[200], draws[7800]], "decisions": rows}
    pending = args.output / "report.pending"
    pending.write_text(json.dumps(audit, indent=2) + "\n")
    pending.replace(args.output / "report.json")
    print(json.dumps(audit))


if __name__ == "__main__":
    main()
