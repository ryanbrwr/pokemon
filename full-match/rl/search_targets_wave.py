"""One distributed direct-action update with simulator search targets (expert iteration), on the Boat fleet.

Each shard plays `--games` direct-action games (four network seats, four Craft v10 seats) with
`--rl-search-targets`: at a sample of preparation-phase economy menus the worker forks the game once per
(candidate, continuation), plays each continuation to the horizon and attaches the best option as a target
(sim-rs/src/worker/expert.rs). Shards return their gradient, which includes the cross-entropy toward the
targets at `--target-weight`; the host merges them with `pac-train --merge-gradients`.

`--arm off` plays the same seeds without search (timing baseline). `--arm check` plays the first two shards with
search on and target weight 0; its gradients must equal the `off` shards byte for byte, which shows the
continuations leave the real games untouched.

    cd full-match && ../.venv-rl/bin/python -m rl.search_targets_wave --name st-proof --arm off --arm on --arm check
"""
import argparse
import base64
import gzip
import hashlib
import json
from pathlib import Path
import subprocess
from time import monotonic

from .foundation_wave import CHUNK, OUT as _OUT, ROOT, TRAIN, Fleet, blank

OUT = _OUT.parent / "search-targets"
SCRIPT = """set -u
seed=$1 games=$2 rate=$3
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
printf '%s' "$4" | base64 -d > "$work/opponent.json"
printf '%s' "$5" | base64 -d > "$work/flags"
shift 5
printf '%s' "$@" | base64 -d | gzip -dc > "$work/checkpoint.json"
start=$(date +%s%N)
"$PAC_WORKER" --rl --rl-full-actions --rl-checkpoint="$work/checkpoint.json" --opponent="$work/opponent.json" \\
  --rl-scripted-seats=4 --rl-learner-seats=4 --rl-gradient-only --rl-game-report --rl-export-episodes --rl-round-outcomes \\
  --generations=1 --games="$games" --workers=16 --seed="$seed" --validation-games=2 --rl-rate="$rate" --rl-trace=1 \\
  $(cat "$work/flags") --output="$work/out" > "$work/log" 2>&1 || { printf 'PAC_ERROR='; tail -c 1500 "$work/log" | tr '\\n' '|'; echo; exit 0; }
echo "PAC_WALL=$(( ($(date +%s%N) - start) / 1000000 ))"
printf 'PAC_EPISODES_BYTES='; wc -c < "$work/out/rl-episodes.json"
grep '^PAC_RL_UPDATE=' "$work/log" | tail -1
printf 'PAC_GRADIENT='; gzip -c "$work/out/rl-gradient.json" | base64 | tr -d '\\n'; echo
"""
ARMS = {
    "off": [],
    "on": ["--rl-search-targets"],
    "check": ["--rl-search-targets"],
}


def install(count):
    """Publishes this build's pac-worker on the first `count` idle registered workers that lack it
    (the same machines and push-then-verify steps the native fleet uses)."""
    import tempfile
    from concurrent.futures import ThreadPoolExecutor
    from .foundation_wave import BOAT
    registry = json.loads((ROOT / ".full-build/experiments/fleet.json").read_text())["machines"]
    listing = subprocess.run([str(BOAT), "list", "--json", "--no-update"], cwd=ROOT, capture_output=True, text=True, check=True)
    live = {vm["id"] for vm in json.loads(listing.stdout)["sandboxes"] if vm["state"] == "idle"}
    machines = [m for m in registry if m in live][:count]
    source = ROOT / "sim-rs/fleet/dist/linux-x64/pac-worker"
    digest = hashlib.sha256(source.read_bytes()).hexdigest()
    target = f"/home/user/pac-fleet/pac-worker-{digest}"
    with tempfile.TemporaryDirectory() as folder:
        bundle = Path(folder) / "bundle"
        bundle.mkdir()
        (bundle / "worker.gz").write_bytes(gzip.compress(source.read_bytes()))

        def one(machine):
            def run(*command, timeout=120):
                return subprocess.run([str(BOAT), *command], cwd=ROOT, capture_output=True, text=True, timeout=timeout + 60)
            check = run("exec", "--no-update", machine, "--", "sh", "-c", f"test -x {target} && echo ok")
            if '"stdout":"ok' in check.stdout:
                return False
            staging = f"/home/user/pac-fleet/st-install-{digest[:12]}"
            run("push", "--no-update", "--to", staging, machine, str(bundle))
            publish = (f'gzip -dc {staging}/worker.gz > {staging}/w && echo "{digest}  {staging}/w" | sha256sum -c - >/dev/null '
                       f'&& chmod +x {staging}/w && mv -f {staging}/w {target} && rm -rf {staging}')
            result = run("exec", "--no-update", machine, "--", "sh", "-ec", publish)
            if result.returncode:
                raise RuntimeError(f"install on {machine} failed: {result.stdout[-300:]} {result.stderr[-300:]}")
            return True
        with ThreadPoolExecutor(len(machines)) as pool:
            installed = sum(pool.map(one, machines))
    print(json.dumps({"installed": installed, "workers": len(machines)}), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--name", required=True)
    parser.add_argument("--boat", type=int, default=16)
    parser.add_argument("--shards", type=int, default=16)
    parser.add_argument("--games", type=int, default=8)
    parser.add_argument("--rate", type=float, default=1500.0)
    parser.add_argument("--target-weight", type=float, default=0.5)
    parser.add_argument("--search", default="--rl-search-rate=0.25,--rl-search-continuations=4,--rl-search-horizon=3,--rl-search-craft",
                        help="Comma-separated --rl-search-* worker flags for the searching arms.")
    parser.add_argument("--first-seed", type=int, default=21_000_000_001)
    parser.add_argument("--checkpoint", help="Start from this checkpoint instead of the blank network.")
    parser.add_argument("--arm", action="append", choices=sorted(ARMS), required=True)
    args = parser.parse_args()
    if args.boat > 16:
        raise SystemExit("at most 16 workers")
    record = json.loads((ROOT / "full-match/benchmark/baseline.json").read_text())
    craft = ROOT / "full-match/benchmark" / record["baseline"]
    folder = OUT / args.name
    folder.mkdir(parents=True, exist_ok=True)
    current = folder / "checkpoint-0.json"
    if not current.is_file():
        current.write_text(json.dumps(json.loads(Path(args.checkpoint).read_text()) if args.checkpoint else blank()))
    payload = base64.b64encode(gzip.compress(current.read_bytes())).decode()
    chunks = [payload[i:i + CHUNK] for i in range(0, len(payload), CHUNK)]
    opponent = base64.b64encode(craft.read_bytes()).decode()
    install(args.boat)
    from . import foundation_wave
    foundation_wave.SCRIPT = SCRIPT  # Fleet.run_all runs the module's shard script.
    fleet = Fleet(args.boat)
    summary = {"name": args.name, "workers": len(fleet.machines), "shards": args.shards, "games": args.games,
               "baseline": record["baseline"], "search": args.search, "targetWeight": args.target_weight, "arms": {}}
    for arm in args.arm:
        flags = list(ARMS[arm])
        if flags:
            flags += [f for f in args.search.split(",") if f]
        if arm == "on":
            flags.append(f"--rl-search-target-weight={args.target_weight}")
        shards = 2 if arm == "check" else args.shards
        encoded = base64.b64encode(" ".join(flags).encode()).decode()
        jobs = [[args.first_seed + shard * args.games, args.games, args.rate, opponent, encoded, *chunks] for shard in range(shards)]
        started = monotonic()
        replies = fleet.run_all(jobs, timeout=3000)
        elapsed = monotonic() - started
        shard_dir = folder / arm
        shard_dir.mkdir(exist_ok=True)
        stats, paths, walls, episode_bytes = [], [], [], 0
        for index, reply in enumerate(replies):
            lines = reply.splitlines()
            errors = [line for line in lines if line.startswith("PAC_ERROR=")]
            if errors:
                raise SystemExit(f"{arm} shard {index} failed: {errors[0][10:]}")
            stats += [json.loads(line[len("PAC_RL_UPDATE="):]) for line in lines if line.startswith("PAC_RL_UPDATE=")]
            walls += [int(line[len("PAC_WALL="):]) / 1000 for line in lines if line.startswith("PAC_WALL=")]
            episode_bytes += sum(int(line[len("PAC_EPISODES_BYTES="):]) for line in lines if line.startswith("PAC_EPISODES_BYTES="))
            gradient = gzip.decompress(base64.b64decode(next(line[len("PAC_GRADIENT="):] for line in lines if line.startswith("PAC_GRADIENT="))))
            path = shard_dir / f"gradient-{index}.json"
            path.write_bytes(gradient)
            paths.append(str(path))
        (shard_dir / "stats.json").write_text(json.dumps(stats))
        games = [g for s in stats for g in s.get("gameReport", [])]
        rounds = [r for g in games for seat in g.get("roundOutcomes", []) for r in seat["rounds"]]
        row = {"seconds": round(elapsed), "shardWall": walls, "games": len(games), "episodeBytes": episode_bytes,
               "roundOutcomes": len(rounds), "roundOutcomeSample": rounds[:2],
               "meanGameSeconds": sum(g["seconds"] for g in games) / max(1, len(games)),
               "gradientHashes": [hashlib.sha256(Path(p).read_bytes()).hexdigest()[:16] for p in paths],
               "orders": {str(g["seed"]): g["order"] for g in games}}
        reports = [s["searchTargetsReport"] for s in stats if "searchTargetsReport" in s]
        if reports:
            row["search"] = combine(reports, len(games))
            row["searchCrossEntropy"] = [s.get("searchCrossEntropy") for s in stats]
        if arm != "check":
            following = folder / f"checkpoint-{arm}.json"
            merged = subprocess.run([str(TRAIN), "--merge-gradients", str(current), str(following), str(args.rate), *paths],
                                    cwd=ROOT, capture_output=True, text=True)
            if merged.returncode:
                raise SystemExit(f"merge failed: {merged.stderr[-800:]}")
            row["merge"] = json.loads(merged.stdout.splitlines()[-1])
        summary["arms"][arm] = row
        print(json.dumps({arm: {k: v for k, v in row.items() if k != "orders"}}), flush=True)
    arms = summary["arms"]
    if "off" in arms and "check" in arms:
        summary["checkGradientsMatchOff"] = arms["check"]["gradientHashes"] == arms["off"]["gradientHashes"][:2]
    if "off" in arms and "on" in arms:
        summary["onOrdersMatchOff"] = arms["on"]["orders"] == arms["off"]["orders"]
    (folder / "summary.json").write_text(json.dumps(summary, indent=1))
    print(json.dumps({k: v for k, v in summary.items() if k != "arms"}), flush=True)


def combine(reports, games):
    """Pools the per-shard search reports into one."""
    targets = sum(r["targets"] for r in reports)
    craft = sum(r["craftCompared"] for r in reports)
    best = {}
    for r in reports:
        for k, v in r["best"].items():
            best[k] = best.get(k, 0) + v

    def mean(key, weight):
        total = sum(weight(r) for r in reports)
        return sum((r[key] or 0) * weight(r) for r in reports) / total if total else None
    return {"targets": targets, "targetsPerGame": targets / max(1, games), "best": best,
            "tied": sum(r["tied"] for r in reports),
            "bestDiffersFromSampled": mean("bestDiffersFromSampled", lambda r: r["targets"]),
            "bestDiffersFromNetworkTop": mean("bestDiffersFromNetworkTop", lambda r: r["targets"]),
            "craftCompared": craft, "bestDiffersFromCraft": mean("bestDiffersFromCraft", lambda r: r["craftCompared"]),
            "meanTopGap": mean("meanTopGap", lambda r: r["targets"]),
            "searchSecondsPerGame": sum(r["searchSeconds"] for r in reports) / max(1, games),
            "secondsPerSearchedDecision": sum(r["searchSeconds"] for r in reports) / max(1, targets),
            "children": sum(r["children"] for r in reports), "failedChildren": sum(r["failedChildren"] for r in reports),
            "settings": reports[0]["settings"]}


if __name__ == "__main__":
    main()
