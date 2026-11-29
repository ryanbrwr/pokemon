#!/usr/bin/env python3
"""Improve a checkpoint from matched full-game continuations in native self-play."""

if __name__ == "__main__":
    from native_fleet import dispatch_controller
    dispatch_controller("train-search-pilot")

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
futures=$5
shift 5
(cd "$data" && sha256sum -c weights.sha256 >/dev/null)
if [ "$mode" = train ]; then
  set -- --search-training-example --search-futures=6 "$@"
  result=rl-search-training.json
else
  if [ ! -s "$data/native-overlay.cjs" ]; then pac_compile_overlay "$data"; fi
  export PAC_NATIVE_BUNDLE="$PWD/$data/native-overlay.cjs"
  set -- --search-diagnostic="$mode" --search-ranked-targets --search-futures="$futures" "$@"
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
    parser.add_argument("--field-on-advance", action="store_true",
                        help="Test one extra legal bench-to-field move when the actor chooses to end preparation.")
    parser.add_argument("--field-stage", action="append", type=int,
                        help="Choose preparation stages for the field-on-advance audit.")
    parser.add_argument("--scripted-opening", action="store_true",
                        help="Audit Stage 17 and 20 decisions after a scripted opening from a fresh game.")
    parser.add_argument("--preparation-plans", type=int, choices=range(2, 9),
                        help="Compare full preparation sequences sampled from the policy.")
    parser.add_argument("--preparation-models", type=Path, nargs="+",
                        help="Use one learned checkpoint per alternative preparation sequence.")
    parser.add_argument("--futures", type=int, default=12)
    args = parser.parse_args()
    if args.field_on_advance and (not args.diagnostics_only or not args.mixed_opponents):
        parser.error("The field-on-advance audit needs held-out diagnostics and a mixed lobby.")
    if args.field_stage and (not args.field_on_advance or any(not 1 <= stage <= 60 for stage in args.field_stage)):
        parser.error("Field stages must be between 1 and 60 and require --field-on-advance.")
    if args.scripted_opening and (not args.diagnostics_only or not args.mixed_opponents or args.field_on_advance):
        parser.error("The scripted opening needs mixed, held-out economy, item and fielding diagnostics.")
    if args.preparation_plans and not args.scripted_opening:
        parser.error("Preparation-plan audits require a matched opening.")
    if args.preparation_models and len(args.preparation_models) != (args.preparation_plans or 0) - 1:
        parser.error("Supply one checkpoint per alternative preparation plan.")
    if not 2 <= args.futures <= 64:
        parser.error("Use two to 64 futures per action.")
    categorized = args.diagnostics_only or args.paired_preference
    pool = json.loads(args.pool.read_text())
    machines = list(dict.fromkeys(pool["workers"].values()))
    if not 1 <= args.roots <= len(machines):
        parser.error("Assign one retained Boat VM to each search root.")
    if categorized and (args.focus_decisions or args.roots % 3 and not args.field_on_advance or
                        args.diagnostics_only and args.paired_preference):
        parser.error("Decision diagnostics require three evenly sized groups.")
    if args.mixed_opponents and (not categorized or args.roots % 6 and not args.field_on_advance):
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
    if args.field_on_advance:
        training_plan["fieldOnAdvance"] = True
    if args.field_stage:
        training_plan["fieldStages"] = args.field_stage
    if args.scripted_opening:
        training_plan["scriptedOpening"] = True
    if args.preparation_plans:
        training_plan["preparationPlans"] = args.preparation_plans
    if args.preparation_models:
        hashes = [sha256(path.read_bytes()).hexdigest() for path in args.preparation_models]
        if len(set(hashes + [training_plan["checkpointSha256"]])) != len(hashes) + 1:
            parser.error("Preparation plans need distinct checkpoints.")
        training_plan["preparationModelHashes"] = hashes
    if args.futures != 12:
        training_plan["futuresPerAction"] = args.futures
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
        if args.scripted_opening:
            stages = (17, 20)
            focused += ["--search-scripted-opening", "--search-phase-aligned-futures"]
        if args.preparation_plans:
            diagnostic = "plans"
            focused.append(f"--search-preparation-plans={args.preparation_plans}")
        if args.preparation_models:
            alternatives = ",".join(f"{data.name}/proposer-{index}.json"
                                    for index in range(len(args.preparation_models)))
            focused.append(f"--search-preparation-models={alternatives}")
        if args.field_on_advance:
            diagnostic, stages = "field", args.field_stage or (5, 7, 10, 13)
            focused += ["--search-audit-field-on-advance", "--search-phase-aligned-futures"]
        fielding_target = None
        if args.mixed_opponents:
            focused += [f"--search-frozen={data.name}/frozen.json", f"--search-scripted={data.name}/scripted.json"]
            if diagnostic == "field":
                fielding_target = "field" if args.field_on_advance or (index // 3) % 2 == 0 else "replace"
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
                if args.field_on_advance:
                    stage = stages[index % len(stages)]
                seat = (index + attempt) % 8
                message = {}
                for retry in range(3):
                    try:
                        result = subprocess.run([
                            str(BOAT), "exec", "--no-update", "--timeout", "220", "--cwd", workspace, machine,
                            "--", "sh", "-c", REMOTE, "search", data.name, diagnostic,
                            "true" if args.paired_preference else "false", f"{seed}-{retry}", str(args.futures),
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
                             and len(example.get("futureSeeds", [])) == args.futures) if args.diagnostics_only else (
                                 len(example.get("options", [])) >= 2)
                    if example.get("stage") != stage or not valid:
                        raise ValueError(f"Unexpected search sample for seed {seed}")
                    if args.paired_preference and not (0 <= example.get("baselineOption", -1) <
                                                       len(example["options"])):
                        raise ValueError(f"Missing sampled policy action for seed {seed}.")
                    if args.mixed_opponents and args.diagnostics_only and (example.get("mixedOpponents") is not True or
                                                 example.get("fieldingTarget") != fielding_target):
                        raise ValueError(f"Unexpected diagnostic lobby or target for seed {seed}")
                    if args.scripted_opening and (example.get("scriptedOpening") is not True
                                                  or example.get("phaseAlignedFutures") is not True):
                        raise ValueError(f"Unexpected opening or continuation for seed {seed}.")
                    if args.preparation_models and example.get("preparationModelHashes") != hashes:
                        raise ValueError(f"Unexpected preparation checkpoints for seed {seed}.")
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
        for index, proposer in enumerate(args.preparation_models or []):
            shutil.copyfile(proposer, data / f"proposer-{index}.json")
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
        if args.preparation_plans:
            summarize_preparation_plans(samples, output)
        else:
            (summarize_field_on_advance if args.field_on_advance else summarize_diagnostics)(samples, output)
        return
    subprocess.run([
        "sh", "full-match/run-native.sh", f"--rl-train-search={model}",
        "--search-samples=" + ",".join(map(str, samples)),
        *(["--search-paired-preferences"] if args.paired_preference else []),
        "--rl-target-kl=.01", f"--output={output}",
    ], cwd=ROOT, env=env, check=True)



def summarize_field_on_advance(samples, output):
    roots = []
    seeds = set()
    for sample in samples:
        report = json.loads(sample.read_text())
        policies = [report["best"], *report["alternatives"]]
        ordinary = next(arm for arm in policies if arm["kind"] == "advance")
        intervention = next(arm for arm in policies if arm.get("boardChange") == "field")
        count = len(report["futureSeeds"])
        if (len(policies) != 2 or count < 2 or report["seed"] in seeds or not report["commitFieldAudit"] or
                report["policyIndex"] != ordinary["index"] or
                any(len(arm["nextCombat"]) != count or len(arm["placements"]) != count for arm in policies)):
            raise ValueError(f"{sample} lacks paired field-on-advance outcomes.")
        if any(b["fielded"] != a["fielded"] + 1
               for a, b in zip(ordinary["nextCombat"], intervention["nextCombat"])):
            raise ValueError(f"{sample} did not field exactly one extra unit before combat.")
        seeds.add(report["seed"])
        roots.append({
            "seed": report["seed"], "stage": report["stage"], "rootHash": report["rootHash"],
            "actions": [ordinary["label"], intervention["label"]], "futures": count,
            "winGain": mean((b["result"] == "WIN") - (a["result"] == "WIN")
                            for a, b in zip(ordinary["nextCombat"], intervention["nextCombat"])),
            "lifeGain": mean(b["life"] - a["life"] for a, b in zip(ordinary["nextCombat"], intervention["nextCombat"])),
            "placementGain": mean(a - b for a, b in zip(ordinary["placements"], intervention["placements"])),
        })
    rng = Random(30257)
    results = {}
    for metric in ("winGain", "lifeGain", "placementGain"):
        observations = [root[metric] for root in roots]
        draws = sorted(mean(rng.choices(observations, k=len(observations))) for _ in range(4000))
        results[metric] = {"mean": mean(observations), "interval95": [draws[100], draws[3899]]}
    result = {"rootCount": len(roots), "pairedFutures": sum(root["futures"] for root in roots),
              "results": results, "roots": roots}
    pending = output / "report.pending"
    pending.write_text(json.dumps(result, indent=2) + "\n")
    pending.replace(output / "report.json")
    print(json.dumps({"rootCount": len(roots), "results": results}), flush=True)


def summarize_preparation_plans(samples, output):
    roots = [json.loads(path.read_text()) for path in samples]
    if len({root["rootHash"] for root in roots}) != len(roots):
        raise ValueError("Preparation-plan audit contains duplicate decision states.")
    gains = [root["holdoutPlacementGain"] for root in roots]
    rng = Random(34465)
    draws = sorted(mean(rng.choices(gains, k=len(gains))) for _ in range(4000))
    result = {"roots": len(roots), "plansPerRoot": len(roots[0]["placements"]),
              "futuresPerPlan": roots[0]["futuresPerAction"],
              "meanPlacementGain": mean(gains), "interval95": [draws[100], draws[3900]],
              "selectedAlternative": sum(root["selected"] != 0 for root in roots)}
    pending = output / "report.pending"
    pending.write_text(json.dumps(result, indent=2) + "\n")
    pending.replace(output / "report.json")
    print(json.dumps(result), flush=True)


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
        # Select candidates on the first half and score them on the remaining futures.
        split = len(report["futureSeeds"]) // 2
        candidate = min(actions, key=lambda action: mean(action["placements"][:split]))
        critic = min(actions, key=lambda action: mean(action["successorPlaces"][:split]))
        def paired_mean(left, right):
            return mean(a - b for a, b in zip(left["placements"][split:], right["placements"][split:]))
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
