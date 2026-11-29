"""Run the full-game Craft benchmark for a direct-action training checkpoint."""

if __name__ == "__main__":
    from native_fleet import dispatch_controller
    dispatch_controller("evaluate-craft")

import argparse
import fcntl
from hashlib import sha256
import json
from pathlib import Path
import random
import subprocess
import sys
from tempfile import NamedTemporaryFile


ROOT = Path(__file__).resolve().parents[1]
DIST = ROOT / ".full-build/distributed-rl"
CRAFT = ROOT / "full-match/benchmark/practice-policy.json"
FIRST_SEED = 94431001
FULL_GAMES = 128
SCREEN_GAMES = (32, 64)
BOOTSTRAP_DRAWS = 5_000
BOOTSTRAP_SEED = 901731
UPPER_PERCENTILE_INDEX = 4_874


def matches(report, checkpoint_hash, craft_hash):
    return (
        report.get("checkpointSha256") == checkpoint_hash
        and report.get("opponentSha256") == craft_hash
        and report.get("label") == "Craft"
        and report.get("games", 0) >= 128
        and report.get("seedPairs", 0) * 2 == report["games"]
        and report.get("bestWithinKind") is True
        and report.get("scriptedControl") is True
        and report.get("scriptedParticipation", 1) == 1
        and not report.get("challengerStartStage")
        and not report.get("challengerLastStage")
        and not report.get("challengerPrepReversalPenalty")
        and not report.get("challengerPrepStateRevisitPenalty")
        and not report.get("optionResidual")
        and not report.get("nativeBundleSha256")
        and len(report.get("challengerPlacements", [])) == 8
        and sum(report["challengerPlacements"]) == 4 * report["games"]
        and bool(report.get("opponentRoundsByStage"))
    )


def pair_scores(report, games):
    expected = {str(FIRST_SEED + 1_000_000 + 20_000 * (index // 8) + index % 8)
                for index in range(games // 2)}
    scores = report.get("pairScores", {})
    if (report.get("firstSeed") != FIRST_SEED or report.get("games") != games
            or report.get("seedPairs") != games // 2 or not isinstance(scores, dict) or set(scores) != expected
            or any(type(score) not in (float, int) or not 0 <= score <= 1 or score * 32 % 1
                   for score in scores.values())):
        raise ValueError("Craft screen requires exactly the planned mirrored seed pairs and scores.")
    return scores


def protected_craft_scores(craft_hash):
    registry = json.loads((DIST / "incumbent.json").read_text())
    checkpoint_hash = registry["checkpointSha256"]
    checkpoint = Path(registry["checkpoint"])
    report_file = DIST / f"wave-{registry['wave']}" / "craft.json"
    report_bytes = report_file.read_bytes()
    report = json.loads(report_bytes)
    action_hash = sha256((ROOT / "full-match/room.ts").read_bytes()).hexdigest()
    if (registry.get("bestWithinKind") is not True or sha256(checkpoint.read_bytes()).hexdigest() != checkpoint_hash
            or not matches(report, checkpoint_hash, craft_hash) or report.get("actionInterfaceSha256") != action_hash
            or report.get("controlBestWithinKind", False) or report.get("challengerKindTemperature", 1) != 1
            or report.get("challengerTargetTemperature", 1) != 1 or report.get("challengerGreedyTargetMix", 0)):
        raise ValueError("Craft screen needs the protected incumbent's official Craft report with matching rules.")
    return checkpoint_hash, sha256(report_bytes).hexdigest(), pair_scores(report, FULL_GAMES)


def paired_interval(scores, protected):
    deltas = [scores[key] - protected[key] for key in sorted(scores, key=int)]
    rng = random.Random(BOOTSTRAP_SEED)
    draws = sorted(sum(rng.choices(deltas, k=len(deltas))) / len(deltas) for _ in range(BOOTSTRAP_DRAWS))
    return sum(deltas) / len(deltas), (
        draws[BOOTSTRAP_DRAWS - 1 - UPPER_PERCENTILE_INDEX], draws[UPPER_PERCENTILE_INDEX])


def publish(folder, target, content):
    with NamedTemporaryFile(mode="w", dir=folder, delete=False) as temporary:
        temporary.write(content)
    Path(temporary.name).replace(target)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("wave", type=int)
    parser.add_argument("--boat-pool", type=Path)
    parser.add_argument("--local-worker-budget", type=int)
    parser.add_argument("--boat-only", action="store_true")
    parser.add_argument("--boat-dynamic-shards", action="store_true")
    parser.add_argument("--boat-games-per-shard", type=int, choices=(8, 16),
                        help="Use larger mirrored shards on workers that have enough CPU capacity.")
    parser.add_argument("--boat-retained-validation", action="store_true",
                        help="Reuse native evaluation workers and record per-shard timings.")
    parser.add_argument("--boat-shards-per-vm", type=int, choices=(1, 2), default=1)
    parser.add_argument("--prep-reversal-audit", action="store_true")
    screening = parser.add_mutually_exclusive_group()
    screening.add_argument("--prefix-screen", action="store_true",
                        help="Stop below the protected Craft incumbent by the paired bootstrap upper bound after 32 or 64 games.")
    screening.add_argument("--quick", action="store_true",
                           help="Score a 32-game mirrored preview against Craft and save its reusable game receipts.")
    screening.add_argument("--craft-first", action="store_true",
                           help="Run a Craft preview, extending it only when its paired mean beats the incumbent.")
    args = parser.parse_args()
    if args.boat_games_per_shard and not args.boat_dynamic_shards:
        parser.error("Explicit Boat shard size requires dynamic Boat shards.")
    if args.boat_shards_per_vm == 2 and (not args.boat_retained_validation or
                                        not args.boat_dynamic_shards or args.boat_games_per_shard == 16):
        parser.error("Two validation shards per VM require dynamic retained Boat workers and eight games per shard.")
    if args.boat_retained_validation and not (args.boat_only and args.boat_pool):
        parser.error("Retained validation requires a Boat-only worker pool.")
    if args.boat_dynamic_shards and not (args.boat_only and args.boat_pool):
        parser.error("Dynamic benchmark shards require a Boat-only pool.")
    folder = DIST / f"wave-{args.wave}"
    checkpoint = DIST / f"checkpoint-{args.wave}.json"
    published = folder / "craft.json"
    with (folder / "craft-benchmark.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        checkpoint_hash = sha256(checkpoint.read_bytes()).hexdigest()
        craft_hash = sha256(CRAFT.read_bytes()).hexdigest()
        if published.is_file():
            existing = json.loads(published.read_text())
            if matches(existing, checkpoint_hash, craft_hash) and (not args.prep_reversal_audit or existing.get("prepReversals")):
                return

        output = folder / f"craft-{checkpoint_hash[:12]}-{craft_hash[:12]}"
        fast_local = (args.quick or args.craft_first or args.prefix_screen) and not args.boat_pool
        games_per_shard = (args.boat_games_per_shard or 8) if args.boat_dynamic_shards else 8 if fast_local else 16
        local_workers = min(4, args.local_worker_budget or 4) if fast_local else 2
        options = [
            "--label", "Craft", "--first-seed", str(FIRST_SEED),
            "--workers-per-shard", str(16 if args.boat_pool else local_workers),
            "--scripted-control", "--best-within-kind", "--pair-details",
        ]
        if args.boat_pool:
            options.extend(("--boat-pool", str(args.boat_pool.resolve())))
        if args.local_worker_budget is not None:
            options.extend(("--local-worker-budget", str(args.local_worker_budget)))
        if args.boat_only:
            options.append("--boat-only")
        if args.boat_dynamic_shards:
            options.append("--boat-dynamic-shards")
        if args.boat_retained_validation:
            options.extend(("--boat-retained-validation", "--boat-validation-timing"))
        if args.boat_shards_per_vm > 1:
            options.extend(("--boat-shards-per-vm", str(args.boat_shards_per_vm)))
        if args.prep_reversal_audit:
            options.append("--prep-reversal-audit")

        def evaluate(games, destination):
            command = [sys.executable, "full-match/compare-checkpoints.py", str(checkpoint), str(CRAFT),
                       str(destination), "--games", str(games), "--shards", str(games // games_per_shard), *options]
            subprocess.run(command, cwd=ROOT, check=True)
            return (destination / "report.json").read_text()

        preview = None
        if args.quick or args.craft_first or args.prefix_screen:
            incumbent_hash, baseline_hash, protected = protected_craft_scores(craft_hash)
            screen_output = folder / f"craft-screen-{checkpoint_hash[:12]}-{craft_hash[:12]}"
            options.extend(("--shard-receipts", str(screen_output / "receipts")))
        if args.quick or args.craft_first:
            result = evaluate(SCREEN_GAMES[0], screen_output / f"prefix-{SCREEN_GAMES[0]}")
            report = json.loads(result)
            scores = pair_scores(report, SCREEN_GAMES[0])
            mean, (lower, upper) = paired_interval(scores, protected)
            if report["checkpointSha256"] != checkpoint_hash or report["opponentSha256"] != craft_hash:
                raise ValueError("Craft preview inputs changed during evaluation.")
            report.update(quickPreview=True, protectedCheckpointSha256=incumbent_hash,
                          protectedReportSha256=baseline_hash, pairedMeanDelta=mean,
                          pairedLowerBound=lower, pairedUpperBound=upper,
                          protectedScore=sum(protected[key] for key in scores) / len(scores))
            publish(folder, folder / "craft-quick.json", json.dumps(report) + "\n")
            if args.quick or mean <= 0:
                return
            preview = report

        screen = None
        if args.prefix_screen or args.craft_first:
            screen_path = screen_output / "screen.json"
            screen = {
                "status": "running", "candidateSha256": checkpoint_hash, "craftSha256": craft_hash,
                "protectedSha256": incumbent_hash, "protectedReportSha256": baseline_hash,
                "looks": [], "plannedGames": FULL_GAMES, "rejectionBound": 0,
                "bootstrapDraws": BOOTSTRAP_DRAWS, "bootstrapSeed": BOOTSTRAP_SEED,
                "upperOrderStatisticIndex": UPPER_PERCENTILE_INDEX,
                "unadjustedScreeningBounds": True,
            }
            for games in SCREEN_GAMES:
                report = (preview if preview is not None and games == SCREEN_GAMES[0]
                          else json.loads(evaluate(games, screen_output / f"prefix-{games}")))
                bundle = report["receiptNativeBundleSha256"]
                if (report["checkpointSha256"] != checkpoint_hash or report["opponentSha256"] != craft_hash
                        or screen.setdefault("receiptNativeBundleSha256", bundle) != bundle):
                    raise ValueError("Craft screen inputs changed between looks.")
                scores = pair_scores(report, games)
                mean, (_, upper) = paired_interval(scores, protected)
                screen["looks"].append({"games": games, "newGames": report["newGames"], "pairedMeanDelta": mean,
                                        "pairedUpperBound": upper})
                if upper < 0:
                    screen.update({"status": "rejected", "stoppedAfterGames": games})
                    publish(screen_output, screen_path, json.dumps(screen, indent=2) + "\n")
                    print(json.dumps(screen))
                    return
                publish(screen_output, screen_path, json.dumps(screen, indent=2) + "\n")
        result = evaluate(FULL_GAMES, output)
        official = json.loads(result)
        if not matches(official, sha256(checkpoint.read_bytes()).hexdigest(), sha256(CRAFT.read_bytes()).hexdigest()):
            raise ValueError("Craft benchmark checkpoint or settings changed before publication.")
        if screen is not None:
            if (official["receiptNativeBundleSha256"] != screen["receiptNativeBundleSha256"]
                    or official["checkpointSha256"] != checkpoint_hash or official["opponentSha256"] != craft_hash):
                raise ValueError("Craft screen inputs changed before the full benchmark.")
            pair_scores(official, FULL_GAMES)
        if screen is not None:
            confirmed = {seed: score for seed, score in official["pairScores"].items() if seed not in scores}
            mean, (lower, upper) = paired_interval(confirmed, protected)
            screen.update({"status": "completed", "fullBenchmarkNewGames": official["newGames"],
                           "afterScreens": {"games": 2 * len(confirmed), "pairedMeanDelta": mean, "pairedLowerBound": lower,
                                            "pairedUpperBound": upper}})
        publish(folder, published, result)
        if screen is not None:
            publish(screen_output, screen_path, json.dumps(screen, indent=2) + "\n")


if __name__ == "__main__":
    main()
