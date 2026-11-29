#!/usr/bin/env python3
"""Select an experimental training parent from one shared screening run."""

if __name__ == "__main__":
    from native_fleet import dispatch_controller
    dispatch_controller("select-training-parent")

import argparse
from hashlib import sha256
import json
from math import isfinite
from pathlib import Path


def digest(path):
    return sha256(path.read_bytes()).hexdigest()


def schedule(report, row):
    if type(row.get("firstSeed")) is int:
        return tuple(row["firstSeed"] + 20000 * (index // 8) + index % 8 for index in range(row["seedPairs"]))
    starts = sorted(int(path.stem) for path in report.parent.glob("*.log") if path.stem.isdigit())
    if not starts or row["seedPairs"] % len(starts):
        return ()
    pairs = row["seedPairs"] // len(starts)
    seeds = tuple(sorted(seed + offset for seed in starts for offset in range(pairs)))
    return seeds if len(set(seeds)) == row["seedPairs"] else ()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("incumbent", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--candidate", nargs=2, action="append", metavar=("WAVE", "REPORT"), required=True)
    args = parser.parse_args()
    incumbent = json.loads(args.incumbent.read_text())
    incumbent_path = Path(incumbent["checkpoint"])
    reference = digest(incumbent_path)
    if reference != incumbent["checkpointSha256"]:
        parser.error("The protected checkpoint changed.")
    directory = args.incumbent.parent
    parent = incumbent_path
    chosen = incumbent["wave"]
    best_score = .5
    source = None
    protocol = None
    for wave_text, report_name in args.candidate:
        wave = int(wave_text)
        report_path = Path(report_name)
        row = json.loads(report_path.read_text())
        checkpoint = directory / f"checkpoint-{wave}.json"
        score = row.get("score")
        if (row.get("games") != 128 or row.get("seedPairs") != 64
                or row.get("opponentSha256") != reference or row.get("checkpointSha256") != digest(checkpoint)
                or row.get("bestWithinKind") is not True or row.get("controlBestWithinKind") is not True
                or not isinstance(score, (int, float)) or not isfinite(score) or not 0 <= score <= 1):
            parser.error(f"Wave {wave} is missing a valid screening result against the incumbent.")
        seeds = schedule(report_path, row)
        signature = (seeds, row.get("actionInterfaceSha256"))
        if not seeds or protocol is not None and protocol != signature:
            parser.error("Candidate reports must use the same mirrored schedule and native action interface.")
        protocol = signature
        if score > best_score:
            parent, chosen, best_score, source = checkpoint, wave, score, report_path

    plan = directory / f"wave-{chosen}/local-plan.json"
    settings = json.loads(plan.read_text()) if plan.is_file() else {}
    result = {
        "wave": chosen, "checkpoint": str(parent.resolve()), "checkpointSha256": digest(parent),
        "incumbentWave": incumbent["wave"], "screeningScore": best_score,
        "screeningReport": str(source.resolve()) if source else None,
        "decisionTrace": settings.get("decisionTrace", 1),
    }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    pending = args.output.with_suffix(".tmp")
    pending.write_text(json.dumps(result, indent=2) + "\n")
    pending.replace(args.output)
    print(json.dumps(result))


if __name__ == "__main__":
    main()
