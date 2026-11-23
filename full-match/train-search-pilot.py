#!/usr/bin/env python3
"""Improve a checkpoint from matched full-game continuations in native self-play."""

import argparse
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
import json
import os
from pathlib import Path
from random import Random
import shutil
from statistics import mean
import subprocess
from tempfile import TemporaryDirectory

from native_bundle_overlay import NATIVE_OVERLAY, copy_overlay_sources


ROOT = Path(__file__).resolve().parents[1]
BOAT = ROOT / ".full-build/boat/boat"
STAGES = (5, 9, 13, 17, 21)
REMOTE = NATIVE_OVERLAY + r"""set -eu
data=$1
mode=$2
preferences=$3
out="$data/result-$4"
shift 4
(cd "$data" && sha256sum -c weights.sha256 >/dev/null)
if [ "$mode" = train ]; then
  set -- --search-training-example --search-futures=6 "$@"
  result=rl-search-training.json
else
  if [ ! -s "$data/native-overlay.cjs" ]; then pac_compile_overlay "$data"; fi
  export PAC_NATIVE_BUNDLE="$PWD/$data/native-overlay.cjs"
  set -- --search-diagnostic="$mode" --search-ranked-targets --search-futures=12 "$@"
  result=rl-search.json
  if [ "$preferences" = true ]; then
    set -- --search-preference-example "$@"
    result=rl-search-training.json
  fi
fi
sh full-match/run-native.sh --rl-search="$data/checkpoint.json" --output="$out" \
  --search-actions=5 --workers=12 "$@" >&2
cat "$out/$result"
"""


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkpoint", type=Path)
    parser.add_argument("pool", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--roots", type=int, default=24)
    parser.add_argument("--first-seed", type=int, required=True)
    parser.add_argument("--focus-decisions", action="store_true",
                        help="Compare legal economy and item alternatives using the ranked-target continuation policy.")
    parser.add_argument("--diagnostics-only", action="store_true",
                        help="Evaluate held-out economy, fielding, and item decisions without updating the checkpoint.")
    parser.add_argument("--mixed-opponents", type=Path, nargs=2, metavar=("FROZEN", "SCRIPTED"),
                        help="Audit decisions against three frozen neural and four scripted seats.")
    parser.add_argument("--paired-preference", action="store_true",
                        help="Train the actor on a separate collection of paired final-placement outcomes.")
    args = parser.parse_args()
    categorized = args.diagnostics_only or args.paired_preference
    pool = json.loads(args.pool.read_text())
    machines = list(dict.fromkeys(pool["workers"].values()))
    if not 1 <= args.roots <= len(machines):
        parser.error("Assign one retained Boat VM to each search root.")
    if categorized and (args.focus_decisions or args.roots % 3 or args.diagnostics_only and args.paired_preference):
        parser.error("Decision diagnostics require three evenly sized groups.")
    if args.mixed_opponents and (not categorized or args.roots % 6):
        parser.error("Mixed diagnostics require equal coverage of adding and replacing units.")

    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    model = args.checkpoint.resolve()
    training_plan = {"checkpointSha256": sha256(model.read_bytes()).hexdigest(), "firstSeed": args.first_seed,
                     "roots": args.roots, "focused": args.focus_decisions}
    if args.diagnostics_only:
        training_plan["diagnosticsOnly"] = True
    if args.paired_preference:
        training_plan["pairedPreferenceTraining"] = True
    if args.mixed_opponents:
        training_plan["mixedOpponentSha256"] = [sha256(model.read_bytes()).hexdigest()
                                               for model in args.mixed_opponents]
    plan_path = output / "collection-plan.json"
    if plan_path.is_file() and json.loads(plan_path.read_text()) != training_plan:
        parser.error("The output directory belongs to a different search collection.")
    plan_path.write_text(json.dumps(training_plan) + "\n")
    env = dict(os.environ, PATH=str(Path.home() / ".local/node/bin") + ":" + os.environ["PATH"])

    def sample(index, machine, data):
        workspace = pool["directory"]
        diagnostic = ("economy", "field", "items")[index % 3] if categorized else "train"
        seeds = (args.first_seed + index * 13 + offset
                 for offset in range(12 if args.focus_decisions or categorized else 3))
        focused: list[str] = []
        stages = STAGES
        if args.focus_decisions:
            stages = (9, 13, 17)
            required = "equip" if index % 4 == 3 else "xp,reroll"
            priority = "advance,equip,move,switch,combine" if required == "equip" else "advance,reroll,xp,buy,equip"
            focused = ["--search-ranked-targets", f"--search-require-actions={required}",
                       f"--search-prioritize={priority}"]
        if categorized:
            stages = (5, 9, 13, 17)
        fielding_target = None
        if args.mixed_opponents:
            focused += [f"--search-frozen={data.name}/frozen.json", f"--search-scripted={data.name}/scripted.json"]
            if diagnostic == "field":
                fielding_target = "field" if (index // 3) % 2 == 0 else "replace"
                focused.append(f"--search-fielding-target={fielding_target}")
        sample_path = output / f"root-{index:03}.json"
        if sample_path.is_file():
            return sample_path
        with sample_path.with_suffix(".log").open("a") as log:
            subprocess.run([str(BOAT), "push", "--no-update", "--to",
                            f"/home/user/{workspace}/{data.name}", machine, str(data)],
                           cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT, timeout=35, check=True)
            for attempt, seed in enumerate(seeds):
                stage = stages[(index + attempt) % len(stages)] if args.focus_decisions or categorized else (
                    STAGES[index % len(STAGES)] if attempt == 0 else STAGES[index % 3])
                seat = (index + attempt) % 8
                message = {}
                for retry in range(3):
                    try:
                        result = subprocess.run([
                            str(BOAT), "exec", "--no-update", "--timeout", "220", "--cwd", workspace, machine,
                            "--", "sh", "-c", REMOTE, "search", data.name, diagnostic,
                            "true" if args.paired_preference else "false", f"{seed}-{retry}",
                            f"--seed={seed}", f"--search-stage={stage}", f"--search-seat={seat}", *focused,
                        ], cwd=ROOT, env=env, capture_output=True, text=True, timeout=235)
                        message = json.loads(result.stdout)
                    except (OSError, ValueError, subprocess.TimeoutExpired) as error:
                        log.write(f"Boat transport failed for seed {seed}: {type(error).__name__}\n")
                        log.flush()
                        continue
                    log.write(result.stderr + message.get("stderr", ""))
                    if not message.get("success"):
                        log.write(str(message.get("error", "")) + "\n")
                    log.flush()
                    if message.get("success") is True or ("stderr" in message and not message.get("timedOut")):
                        break
                stderr = message.get("stderr", "")
                if message.get("success") is True:
                    example = json.loads(message["stdout"])
                    valid = (example.get("diagnostic") == diagnostic and example.get("seed") == seed
                             and len(example.get("futureSeeds", [])) == 12) if args.diagnostics_only else (
                                 len(example.get("options", [])) >= 2)
                    if example.get("stage") != stage or not valid:
                        raise ValueError(f"Unexpected search sample for seed {seed}")
                    if args.paired_preference and not (0 <= example.get("baselineOption", -1) <
                                                       len(example["options"])):
                        raise ValueError(f"Missing sampled policy action for seed {seed}.")
                    if args.mixed_opponents and args.diagnostics_only and (example.get("mixedOpponents") is not True or
                                                 example.get("fieldingTarget") != fielding_target):
                        raise ValueError(f"Unexpected diagnostic lobby or target for seed {seed}")
                    pending = sample_path.with_suffix(".pending")
                    pending.write_text(json.dumps(example) + "\n")
                    pending.replace(sample_path)
                    return sample_path
                if "did not reach that decision" not in stderr:
                    raise RuntimeError(f"Boat search failed for root {index}. See {log.name}")
        raise RuntimeError(f"Root {index} did not reach a legal preparation decision.")

    with TemporaryDirectory(prefix="pac-search-") as temp, ThreadPoolExecutor(max_workers=args.roots) as executor:
        data = Path(temp)
        shutil.copyfile(model, data / "checkpoint.json")
        if args.mixed_opponents:
            for opponent, filename in zip(args.mixed_opponents, ("frozen.json", "scripted.json")):
                shutil.copyfile(opponent, data / filename)
        if categorized:
            copy_overlay_sources(ROOT, data)
        (data / "weights.sha256").write_text("".join(
            f"{sha256(file.read_bytes()).hexdigest()}  {file.name}\n" for file in sorted(data.iterdir())))
        jobs = [executor.submit(sample, index, machines[index], data) for index in range(args.roots)]
        samples = [job.result() for job in jobs]
    if args.diagnostics_only:
        summarize_diagnostics(samples, output)
        return
    subprocess.run([
        "sh", "full-match/run-native.sh", f"--rl-train-search={model}",
        "--search-samples=" + ",".join(map(str, samples)),
        *(["--search-paired-preferences"] if args.paired_preference else []),
        "--rl-target-kl=.01", f"--output={output}",
    ], cwd=ROOT, env=env, check=True)


def summarize_diagnostics(samples, output):
    def preference(difference):
        return (difference > 0) - (difference < 0)

    def agreement(value, predictor):
        vote = value[predictor]
        return .5 if vote == 0 else int(vote == preference(value["placementGain"]))

    rows = {}
    contrasts = {
        "economy": (("xp", "reroll"), ("advance", "reroll")),
        "field": (("field", "advance"), ("replace", "advance")),
        "items": (("equip", "advance"), ("combine", "advance")),
    }
    for path in samples:
        report = json.loads(path.read_text())
        actions = [report["best"], *report["alternatives"]]
        policy = next(action for action in actions if action["index"] == report["policyIndex"])
        ranked = max(actions, key=lambda action: action["prior"])
        # First six seeds choose a candidate. The remaining six score the same candidates on independent futures.
        candidate = min(actions, key=lambda action: mean(action["placements"][:6]))
        critic = min(actions, key=lambda action: mean(action["successorPlaces"][:6]))
        def paired_mean(left, right):
            return mean(a - b for a, b in zip(left["placements"][6:], right["placements"][6:]))
        kind = report["diagnostic"]
        targeted = {}
        def best_target(category):
            eligible = (action for action in actions if category in (action["kind"], action.get("boardChange")))
            return max(eligible, key=lambda action: action["prior"], default=None)
        for first, second in contrasts[kind]:
            left, right = best_target(first), best_target(second)
            if left is not None and right is not None:
                key = f"{first} vs {second}"
                targeted[key] = {
                    "action": left["label"], "reference": right["label"],
                    "placementGain": mean(b - a for a, b in zip(left["placements"], right["placements"])),
                    "actorVote": preference(left["prior"] - right["prior"]),
                    "criticVote": preference(mean(right["successorPlaces"]) - mean(left["successorPlaces"])),
                }
        rows.setdefault(kind, []).append({
            "seed": report["seed"], "stage": report["stage"], "policyAction": policy["label"],
            "rolloutAction": candidate["label"], "criticAction": critic["label"], "actorRankedAction": ranked["label"],
            "rolloutPlacementGain": paired_mean(policy, candidate), "criticPlacementGain": paired_mean(policy, critic),
            "actorRankedPlacementGain": paired_mean(policy, ranked),
            "targetedComparisons": targeted,
        })
    rng = Random(34465)
    summary = {}
    for kind, roots in rows.items():
        row = {"roots": len(roots), "decisions": roots}
        for metric in ("rolloutPlacementGain", "criticPlacementGain", "actorRankedPlacementGain"):
            values = [root[metric] for root in roots]
            row[metric] = mean(values)
            if len(values) > 1:
                draws = sorted(mean(rng.choices(values, k=len(values))) for _ in range(4000))
                row[metric + "Interval95"] = [draws[100], draws[3900]]
        row["targetedComparisons"] = {}
        for first, second in contrasts[kind]:
            comparison = f"{first} vs {second}"
            values = [root["targetedComparisons"][comparison] for root in roots
                      if comparison in root["targetedComparisons"]]
            decisive = [value for value in values if value["placementGain"] != 0]
            if values:
                row["targetedComparisons"][comparison] = {
                    "roots": len(values), "meanPlacementGain": mean(value["placementGain"] for value in values),
                    "decisiveRoots": len(decisive),
                    "actorAgreement": mean(agreement(value, "actorVote") for value in decisive) if decisive else None,
                    "criticAgreement": mean(agreement(value, "criticVote") for value in decisive) if decisive else None,
                }
        summary[kind] = row
    pending = output / "report.pending"
    pending.write_text(json.dumps(summary, indent=2) + "\n")
    pending.replace(output / "report.json")
    print(json.dumps({kind: {key: value for key, value in row.items() if key != "decisions"}
                      for kind, row in summary.items()}))


if __name__ == "__main__":
    main()
