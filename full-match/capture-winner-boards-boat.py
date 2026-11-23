#!/usr/bin/env python3
"""Capture native final boards for the frozen ladder-winner test on Boat."""

import argparse
from base64 import b64decode
from concurrent.futures import ThreadPoolExecutor
from gzip import decompress
from hashlib import sha256
import json
from pathlib import Path
import shutil
from statistics import mean, median
import subprocess
from tempfile import TemporaryDirectory


ROOT = Path(__file__).resolve().parents[1]
BOAT = ROOT / ".full-build/boat/boat"
GROUP_SEEDS = (68318301, 68338301)
GAMES_PER_SHARD = 4
REMOTE = """set -eu
weights=$1
seed=$2
games=$3
(cd "$weights" && sha256sum -c checksums >/dev/null)
if [ -s .native-bundle.cjs ]; then export PAC_NATIVE_BUNDLE="$PWD/.native-bundle.cjs"; fi
sh full-match/run-native.sh --rl-full-actions --rl-eval-best-within-kind --rl-eval="$weights/checkpoint.json" \
  --opponent="$weights/control.json" --output="$weights/results" --workers="$games" \
  --seed="$seed" --validation-games="$games" --capture-finals >&2
node -e '
const fs = require("node:fs"), zip = require("node:zlib");
const run = JSON.parse(fs.readFileSync(process.argv[1])).validation[0];
if (run.contender.bestWithinKind !== true) throw Error("Incorrect target selection");
const payload = zip.gzipSync(JSON.stringify({results:run.results,pairPoints:run.pairPoints})).toString("base64");
for (let i=0;i<payload.length;i+=3500) console.log("PAC_BOARD_CHUNK="+payload.slice(i,i+3500));
console.log("PAC_BOARD_COMPLETE="+payload.length);
' "$weights/results/validation.json"
"""


def write_json(path, data):
    pending = path.with_suffix(".tmp")
    pending.write_text(json.dumps(data, separators=(",", ":")) + "\n")
    pending.replace(path)


def summarize_finishes(games):
    policies = {}
    for game in games:
        for board in game["finalBoards"]:
            side = board["side"]
            capacity = side["level"] + (3 if game["finalRule"] == "CROWDED" else 0)
            counted = [unit for unit in side["units"]
                       if unit.get("passive") != "INANIMATE" and "GOLD_BOW" not in unit["items"]]
            occupied = sum(unit["y"] > 0 for unit in counted)
            ready_bench = sum(unit["y"] == 0 and unit["name"] != "EGG" for unit in counted)
            empty_slots = max(0, capacity - occupied)
            policies.setdefault(board["policy"], []).append({
                "stage": board["stage"], "place": board["place"], "emptySlots": empty_slots,
                "fillableSlots": min(empty_slots, ready_bench),
                "unusedItems": len(side["items"]),
            })
    return {policy: {
        "boards": len(boards), "medianLastPreparedStage": median(board["stage"] for board in boards),
        "topFourRate": mean(board["place"] <= 4 for board in boards),
        "meanEmptySlots": mean(board["emptySlots"] for board in boards),
        "meanFillableSlots": mean(board["fillableSlots"] for board in boards),
        "boardsWithFillableSlots": sum(board["fillableSlots"] > 0 for board in boards),
        "meanUnusedItems": mean(board["unusedItems"] for board in boards),
    } for policy, boards in policies.items()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkpoint", type=Path)
    parser.add_argument("pool", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--wave", type=int, required=True)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    pool = json.loads(args.pool.read_text())
    machines = list(dict.fromkeys(pool["workers"].values()))
    control = ROOT / "full-match/benchmark/practice-policy.json"
    seeds = [start + offset for start in GROUP_SEEDS for offset in range(0, 8, GAMES_PER_SHARD // 2)]
    if len(machines) < len(seeds):
        parser.error("The pool needs eight workers.")
    write_json(args.output / "plan.json", {
        "label": f"Wave {args.wave} · ranked targets", "trainingWave": args.wave, "fullActions": True,
        "bestWithinKind": True, "checkpointSha256": sha256(args.checkpoint.read_bytes()).hexdigest(),
        "actionInterfaceSha256": sha256((ROOT / "full-match/room.ts").read_bytes()).hexdigest(),
        "control": "Craft", "nativeGames": 32, "plannedShards": 2, "gamesPerShard": 16,
    })

    def capture(index, weights):
        seed = seeds[index]
        log_path = args.output / f"boat-{seed}.log"
        for offset in (0, len(seeds)):
            machine = machines[(index + offset) % len(machines)]
            try:
                with log_path.open("a") as log:
                    subprocess.run([str(BOAT), "push", "--no-update", "--to",
                                    f"/home/user/{pool['directory']}/{weights.name}", machine, str(weights)],
                                   cwd=ROOT, stdout=log, stderr=subprocess.STDOUT, check=True, timeout=45)
                    chunks = []
                    sizes = []
                    stdout_parts = []
                    with subprocess.Popen([str(BOAT), "exec", "--no-update", "--stream", "--timeout", "140",
                                           "--cwd", pool["directory"], machine, "--", "sh", "-c", REMOTE, "capture",
                                           weights.name, str(seed), str(GAMES_PER_SHARD)],
                                          cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True) as process:
                        for line in process.stdout:
                            try:
                                frame = json.loads(line)
                            except ValueError:
                                log.write(line)
                                continue
                            if frame.get("type") == "stdout":
                                stdout_parts.append(frame["data"])
                            elif frame.get("type") == "stderr":
                                log.write(frame["data"])
                    for entry in "".join(stdout_parts).splitlines():
                        if entry.startswith("PAC_BOARD_CHUNK="):
                            chunks.append(entry.partition("=")[2])
                        elif entry.startswith("PAC_BOARD_COMPLETE="):
                            sizes.append(int(entry.partition("=")[2]))
                        else:
                            log.write(entry + "\n")
                    payload = "".join(chunks)
                    if process.returncode or sizes != [len(payload)]:
                        raise ValueError("Incomplete Boat board capture.")
                captured = json.loads(decompress(b64decode(payload, validate=True)))
                games = captured["results"]
                expected = [seed + 1_000_000 + i // 2 for i in range(GAMES_PER_SHARD)]
                if ([game["seed"] for game in games] != expected
                        or len(captured["pairPoints"]) != GAMES_PER_SHARD
                        or any(len(game["finalBoards"]) != 8 for game in games)):
                    raise ValueError("Boat capture contains the wrong seeds or incomplete boards.")
                return captured
            except (OSError, ValueError, subprocess.SubprocessError) as error:
                with log_path.open("a") as log:
                    log.write(f"Retrying after {error}\n")
        raise RuntimeError(f"Boat capture failed for seed {seed}. See {log_path.name}")

    with TemporaryDirectory(prefix="pac-final-capture-") as temp, ThreadPoolExecutor(max_workers=len(seeds)) as threads:
        weights = Path(temp)
        shutil.copyfile(args.checkpoint, weights / "checkpoint.json")
        shutil.copyfile(control, weights / "control.json")
        (weights / "checksums").write_text("".join(f"{sha256(file.read_bytes()).hexdigest()}  {file.name}\n"
                                                for file in sorted(weights.glob("*.json"))))
        captured = list(threads.map(lambda index: capture(index, weights), range(len(seeds))))
    chunks_per_group = 16 // GAMES_PER_SHARD
    for index, start in enumerate(GROUP_SEEDS):
        group = captured[index * chunks_per_group:(index + 1) * chunks_per_group]
        records = [game for entry in group for game in entry["results"]]
        points = [point for entry in group for point in entry["pairPoints"]]
        write_json(args.output / f"validation-{start}.json", {"validation": [{"results": records, "pairPoints": points}]})
    write_json(args.output / "finish-diagnostics.json", summarize_finishes(
        game for entry in captured for game in entry["results"]))
    print(f"Captured 32 mirrored games for Wave {args.wave} on Boat.")


if __name__ == "__main__":
    main()
