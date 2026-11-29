"""Self-learning loop: the network trains on the Boat fleet, is gated against its own best version, and promotes
itself without anyone launching each step. See rl/SELF-LEARNING-PLAN.md.

Each cycle:
  1. Train --cycle-updates distributed updates from the current checkpoint (every worker plays a shard and returns
     a gradient; the host merges them). Craft opponents rotate through a league of fixed policies.
  2. Gate: an arena match on fresh seeds with two network arms, the candidate and the incumbent (best so far),
     against the adopted Craft baseline. The paired difference decides.
       - candidate better (difference lower bound > 0): confirm on a second, sealed block of seeds; promote.
       - candidate clearly worse (upper bound < 0): roll back to the incumbent and keep training from it.
       - otherwise: keep training from the candidate.
  3. Log every update and gate to W&B, with the fixed anchors (score against Craft v10; fights against real
     boards at stages 24-28 when --anchors is set; those boards are a readout, never a training signal).

Modes: `full` (the network makes every decision; `--rl-full-actions`) or `foundation` (the network picks
Craft's plan each round). Resumes from its state file. Stops at --hours or --cycles.

Ownership groups (`--own rerolls,items`, full mode; RESTART-PLAN.md Phase C): the network makes only the decisions
of those groups and Craft, through the same menus, plays the rest of the seat, in training and at the gate. Every
owned decision carries Craft's choice in the same menu; `--imitate W` fits them by imitation only (label weight W,
no advantage term). The gate then runs on this loop's own workers (rl/own_gate.py).

    ... --own rerolls --imitate 1 --league baseline --boat 64 --worker-offset 128 --shards 64 --games 32

    cd full-match && ../.venv-rl/bin/python -u -m rl.self_learning --name sl-full --mode full --start CKPT --hours 6
"""
import argparse
import base64
import gzip
from hashlib import sha256
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
from time import monotonic

from rl import track
from rl.foundation_wave import Fleet, blank, merge_counts
from rl.own_gate import gate as own_gate
from rl.ppo import ownership, ppo_update

ROOT = Path(__file__).resolve().parents[2]
BENCH = ROOT / "full-match/benchmark"
OUT = ROOT / ".full-build/experiments/self-learning"
TRAIN = ROOT / "sim-rs/target/release/pac-train"
LEAGUE = ("baseline", "craft-v6.json", "craft-v9.json")
SCRIPT = """set -u
seed=$1 games=$2 rate=$3 mode=$4 seats=$8 extra=${9:-}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
printf '%s' "$5" | base64 -d > "$work/opponent.json"
printf '%s' "$6" | base64 -d > "$work/foundation.json"
gzip -dc "$7" > "$work/checkpoint.json"
if [ "$mode" = full ]; then
  set -- --rl-full-actions --rl-balance-phases
else
  set -- --rl-foundation="$work/foundation.json" --rl-spending-macros --rl-strategy-weight=8
fi
# shellcheck disable=SC2086
"$PAC_WORKER" --rl "$@" $extra --rl-learner-seats="$seats" --rl-checkpoint="$work/checkpoint.json" --opponent="$work/opponent.json" --rl-gradient-only \\
  --generations=1 --games="$games" --workers=16 --seed="$seed" --validation-games=2 --rl-rate="$rate" --rl-trace=1 \\
  --output="$work/out" > "$work/log" 2>&1 || { printf 'PAC_ERROR='; tail -c 1500 "$work/log" | tr '\\n' '|'; echo; exit 0; }
grep '^PAC_RL_UPDATE=' "$work/log" | tail -1
printf 'PAC_GRADIENT='; gzip -c "$work/out/rl-gradient.json" | base64 | tr -d '\\n'; echo
"""


def policy_file(name):
    if name == "baseline":
        return BENCH / json.loads((BENCH / "baseline.json").read_text())["baseline"]
    return BENCH / name


def train_update(fleet, args, checkpoint, following, update, opponent):
    # Checkpoints travel as files: a direct-action network is over a megabyte, too big for command arguments.
    digest = sha256(checkpoint.read_bytes()).hexdigest()[:24]
    local = Path(tempfile.gettempdir()) / f"pac-sl-{digest}"
    local.mkdir(exist_ok=True)
    (local / "checkpoint.json.gz").write_bytes(gzip.compress(checkpoint.read_bytes()))
    remote = f"/home/user/pac-fleet/sl-{digest}"
    foundation = base64.b64encode(policy_file("baseline").read_bytes()).decode()
    rival = base64.b64encode(policy_file(opponent).read_bytes()).decode()
    first = args.first_seed + update * args.shards * args.games
    jobs = [[first + shard * args.games, args.games, args.rate, args.mode, rival, foundation, f"{remote}/checkpoint.json.gz", args.learner_seats,
             " ".join(args.worker_flag)]
            for shard in range(args.shards)]
    replies = fleet.run_all(jobs, timeout=600, script=SCRIPT, files=(local, remote))
    folder = following.parent / f"gradients-{update}"
    folder.mkdir(exist_ok=True)
    stats, paths = [], []
    for index, reply in enumerate(replies):
        lines = reply.splitlines()
        errors = [line for line in lines if line.startswith("PAC_ERROR=")]
        if errors:
            raise SystemExit(f"shard {index} failed on its worker: {errors[0][10:]}")
        stats += [json.loads(line[len("PAC_RL_UPDATE="):]) for line in lines if line.startswith("PAC_RL_UPDATE=")]
        path = folder / f"{index}.json"
        path.write_bytes(gzip.decompress(base64.b64decode(next(line[len("PAC_GRADIENT="):] for line in lines
                                                                 if line.startswith("PAC_GRADIENT=")))))
        paths.append(str(path))
    merged = subprocess.run([str(TRAIN), "--merge-gradients", *adam_flag(args, following), str(checkpoint), str(following),
                             str(args.rate), *paths], cwd=ROOT, capture_output=True, text=True)
    shutil.rmtree(folder)
    if merged.returncode:
        raise SystemExit(f"merge failed: {merged.stderr[-800:]}")
    counts = {}
    for row in stats:
        for key, value in (row.get("actionCounts") or {}).items():
            counts[key] = counts.get(key, 0) + value
    total = sum(counts.values()) or 1
    return {"meanReward": sum(r.get("meanReward", 0) for r in stats) / max(1, len(stats)),
            "decisions": sum(r.get("decisions", 0) for r in stats), "opponent": opponent,
            "actionShares": {k: round(100 * v / total, 2) for k, v in sorted(counts.items())},
            "strategies": merge_counts(stats) if args.mode == "foundation" else {}, **ownership(stats)}


def adam_flag(args, following):
    return [f"--adam={Path(following).parent / 'adam.json'}"] if args.adam else []


def arm(label, checkpoint, args):
    flags = [f"learner:{checkpoint}"]
    flags += args.eval_flag
    if args.mode == "foundation":
        flags += [f"--rl-foundation={policy_file('baseline')}", "--rl-spending-macros"]
    if args.anchors:
        flags.append("--stage-matched-stages=24/26/28")
    return f"{label}=" + ",".join(flags)


def arena(name, arms, games, first_seed, args, reference=None, fleet=None):
    if args.own:
        # Ownership groups: the gate plays on this loop's own workers with the training flags' evaluation twins.
        parsed = {text.partition("=")[0]: text.partition("=")[2].split(",") for text in arms}
        return own_gate(fleet, {label: (tokens[0][len("learner:"):], tokens[1:]) for label, tokens in parsed.items()},
                        games, first_seed, args.gate_opponent or "baseline", reference)
    command = [sys.executable, "-m", "rl.arena", "--name", name, "--games", str(games), "--boat", str(args.boat),
               "--no-early-stop", "--first-seed", str(first_seed), *sum((["--arm", a] for a in arms), [])]
    if args.gate_opponent:
        command += ["--opponent", args.gate_opponent, "--base", args.gate_opponent]
    if reference:
        command += ["--reference", reference]
    environment = None
    if args.anchors:
        import os
        environment = {**os.environ, "PAC_REPLAY_BOARDS": str(ROOT / ".full-build/experiments/elite-boards-2.json")}
    result = subprocess.run(command, cwd=ROOT / "full-match", capture_output=True, text=True, env=environment)
    lines = [line for line in result.stdout.splitlines() if line.startswith('{"experiment"')]
    if result.returncode or not lines:
        raise SystemExit(f"arena {name} failed: {(result.stderr or result.stdout)[-600:]}")
    return json.loads(lines[-1])["arms"]


def late_rate(name, label):
    wins = fights = 0
    for shard in (ROOT / ".full-build/experiments/arena" / name / label).glob("*.json"):
        for game in json.loads(shard.read_text()):
            for stage, won, played in game.get("replay", []):
                if stage >= 24:
                    wins, fights = wins + won, fights + played
    return wins / fights if fights else None


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--name", required=True)
    parser.add_argument("--mode", choices=("full", "foundation"), default="full")
    parser.add_argument("--start", help="Starting checkpoint (default: the blank network).")
    parser.add_argument("--boat", type=int, default=32)
    parser.add_argument("--league", type=lambda text: text.split(","),
                        help="Craft opponents rotated by update; also the Craft labelled by --rl-craft-label-weight. "
                             f"Default {','.join(LEAGUE)}; with --own, the baseline alone (it is also the Craft that plays "
                             "the rest of the network's seat).")
    parser.add_argument("--own", help="Ownership groups, comma separated (rerolls, roster, items, choices, positions): the "
                        "network makes these decisions and Craft plays the rest of its seat, in training and at the gate. "
                        "Adds --rl-own, --rl-normalize-advantage, --rl-stop-critic-encoder and four Craft seats per game.")
    parser.add_argument("--imitate", type=float, default=0.0,
                        help="With --own: fit the owned decisions to Craft's choice in the same menu, by imitation only "
                             "(--rl-craft-label-weight=W --rl-actor-weight=0). 0 trains by reinforcement.")
    parser.add_argument("--own-label-weight", type=float, default=0.0,
                        help="With --own and reinforcement: keep a pull of this weight toward Craft's choice.")
    parser.add_argument("--worker-offset", type=int, default=0,
                        help="Use registered workers from this position on, so two loops can share the fleet.")
    parser.add_argument("--shards", type=int, default=32)
    parser.add_argument("--games", type=int, default=64)
    parser.add_argument("--rate", type=float, default=0.65)
    parser.add_argument("--adam", action="store_true",
                        help="Merge with Adam (--rate is then its learning rate, e.g. 0.001; moments kept in the run folder). "
                             "Needed for imitation: plain steps on the cloned network overshoot or do not move.")
    parser.add_argument("--learner-seats", type=int, default=7,
                        help="Network seats per game (1-7); the rest are Craft opponents from the league.")
    parser.add_argument("--worker-flag", action="append", default=[],
                        help="Extra trainer flag for every shard, e.g. --worker-flag=--rl-search-targets --worker-flag=--rl-search-rate=0.05 "
                             "--worker-flag=--rl-search-target-weight=0.5 (see sim-rs/src/worker/expert.rs).")
    parser.add_argument("--gate-opponent", help="Craft policy file the gate plays against (default: the adopted baseline). "
                        "The Craft prior follows the opponent, so this also sets the prior at the gate.")
    parser.add_argument("--eval-flag", action="append", default=[],
                        help="Extra flag for the gate's network arms, e.g. --eval-flag=--rl-craft-prior=4 --eval-flag=--rl-craft-formation.")
    parser.add_argument("--ppo-epochs", type=int, default=0,
                        help="Distributed PPO (rl/ppo.py): rollout once, then this many clipped-surrogate epochs on the "
                             "episodes each worker kept. 0 keeps the single policy-gradient step per update.")
    parser.add_argument("--ppo-target-kl", type=float, default=0.02,
                        help="Stop an update's PPO epochs once the mean KL to the behaviour policy exceeds 1.5x this.")
    parser.add_argument("--cycle-updates", type=int, default=5)
    parser.add_argument("--gate-games", type=int, default=1024)
    parser.add_argument("--confirm-games", type=int, default=2048)
    parser.add_argument("--cycles", type=int, default=1000)
    parser.add_argument("--hours", type=float, default=6.0)
    parser.add_argument("--anchors", action="store_true", help="Also fight the 1450+ real boards at stages 24-28 (readout).")
    parser.add_argument("--first-seed", type=int, default=20_000_000_001)
    args = parser.parse_args()
    if args.ppo_epochs and args.mode != "full":
        parser.error("--ppo-epochs needs --mode full")
    if (args.imitate or args.own_label_weight) and not args.own or args.own and args.mode != "full" \
            or args.imitate and args.own_label_weight:
        parser.error("--imitate and --own-label-weight (one of them) need --own, which needs --mode full")
    args.league = args.league or (["baseline"] if args.own else list(LEAGUE))
    if args.own:
        args.worker_flag += [f"--rl-own={args.own}", "--rl-normalize-advantage", "--rl-stop-critic-encoder", "--rl-scripted-seats=4"]
        if args.imitate:
            args.worker_flag += [f"--rl-craft-label-weight={args.imitate}", "--rl-actor-weight=0"]
        elif args.own_label_weight:
            args.worker_flag.append(f"--rl-craft-label-weight={args.own_label_weight}")
        args.eval_flag.append(f"--rl-own={args.own}")
    folder = OUT / args.name
    folder.mkdir(parents=True, exist_ok=True)
    state_file = folder / "state.json"
    if state_file.is_file():
        state = json.loads(state_file.read_text())
    else:
        start = folder / "checkpoint-0.json"
        start.write_text(Path(args.start).read_text() if args.start else json.dumps(blank()))
        state = {"update": 0, "cycle": 0, "current": str(start), "incumbent": str(start), "promotions": [], "history": [],
                 "settings": vars(args)}
        state_file.write_text(json.dumps(state, indent=1))
    run = track.start(args.name, "self-learning", config=vars(args), group="self-learning", tags=[args.mode])
    began = monotonic()
    fleet = Fleet(args.boat, args.worker_offset)
    try:
        while state["cycle"] < args.cycles and (monotonic() - began) / 3600 < args.hours:
            for _ in range(args.cycle_updates):
                update = state["update"]
                current, following = Path(state["current"]), folder / f"checkpoint-{update + 1}.json"
                started = monotonic()
                # Boat lifetimes only renew when asked; keep this run's workers alive one more hour each update.
                fleet.extend()
                opponent = args.league[update % len(args.league)]
                if args.ppo_epochs:
                    row = ppo_update(fleet, args, current, following, update, policy_file(opponent))
                else:
                    row = train_update(fleet, args, current, following, update, opponent)
                row.update({"update": update + 1, "seconds": round(monotonic() - started)})
                if update > 0 and Path(state["current"]) != Path(state["incumbent"]):
                    current.unlink(missing_ok=True)
                state["current"], state["update"] = str(following), update + 1
                state["history"].append(row)
                state_file.write_text(json.dumps(state, indent=1))
                ppo = {}
                if args.ppo_epochs:
                    ppo = {"ppo/epochsApplied": row["epochsApplied"], "ppo/finalKl": row["finalKl"],
                           "ppo/rolloutSeconds": row["rolloutSeconds"], "ppo/dataMegabytes": row["dataMegabytes"]}
                    for e in row["epochs"]:
                        for key in ("kl", "clipFraction", "valueLoss", "meanRatio", "gradientSeconds"):
                            ppo[f"ppo/epoch{e['epoch']}/{key}"] = e[key]
                owned = {}
                if "craftSeatScore" in row:
                    owned["train/craftSeatScore"] = row["craftSeatScore"]
                if "craftCrossEntropy" in row:
                    owned["imitation/crossEntropy"] = row["craftCrossEntropy"]
                for key, name in (("craftAgreementSampled", "sampled"), ("craftAgreementGreedy", "greedy")):
                    for kind, cell in row.get(key, {}).items():
                        owned[f"imitation/{name}/{kind}"] = cell["agreement"]
                run.log({"update": row["update"], "train/meanReward": row["meanReward"], "train/seconds": row["seconds"],
                         **ppo, **owned, **{f"actions/{k}": v for k, v in row["actionShares"].items()}})
                print(json.dumps({k: row[k] for k in ("update", "seconds", "meanReward", "opponent", "strategies", "craftSeatScore",
                                                      "craftCrossEntropy", "craftAgreementSampled", "craftAgreementGreedy")
                                  if k in row}), flush=True)
            cycle = state["cycle"]
            gate_seed = args.first_seed + 900_000_000 + cycle * 20_000
            name = f"{args.name}-gate{cycle}"
            arms = [arm("candidate", state["current"], args), arm("incumbent", state["incumbent"], args)]
            result = arena(name, arms, args.gate_games, gate_seed, args, reference="incumbent", fleet=fleet)
            difference = result["candidate"]["difference"]
            gate = {"cycle": cycle, "update": state["update"], "candidateVsCraft": result["candidate"]["mean"],
                    "candidateInterval": [result["candidate"].get("low"), result["candidate"].get("high")],
                    "incumbentVsCraft": result["incumbent"]["mean"], "difference": difference,
                    "candidateLate": late_rate(name, "candidate"), "incumbentLate": late_rate(name, "incumbent")}
            if difference["low"] > 0:
                confirm = arena(f"{args.name}-confirm{cycle}", arms, args.confirm_games, gate_seed + 10_000, args,
                                reference="incumbent", fleet=fleet)
                gate["confirm"] = confirm["candidate"]["difference"]
                if gate["confirm"]["low"] > 0:
                    promoted = folder / f"promoted-{len(state['promotions']) + 1}.json"
                    shutil.copyfile(state["current"], promoted)
                    state["incumbent"] = str(promoted)
                    state["promotions"].append({"cycle": cycle, "update": state["update"], "path": str(promoted),
                                                "vsCraft": confirm["candidate"]["mean"]})
                    gate["decision"] = "promoted"
                else:
                    gate["decision"] = "not confirmed"
            elif difference["high"] < 0:
                rollback = folder / f"checkpoint-{state['update']}-rollback.json"
                shutil.copyfile(state["incumbent"], rollback)
                state["current"] = str(rollback)
                gate["decision"] = "rolled back"
            else:
                gate["decision"] = "continue"
            state["cycle"] = cycle + 1
            state.setdefault("gates", []).append(gate)
            state_file.write_text(json.dumps(state, indent=1))
            run.log({"update": state["update"], "gate/candidateVsCraft": gate["candidateVsCraft"],
                     "gate/incumbentVsCraft": gate["incumbentVsCraft"], "gate/difference": difference["mean"],
                     "gate/promotions": len(state["promotions"]),
                     **({"anchor/late1450": gate["candidateLate"]} if gate["candidateLate"] is not None else {})})
            print(json.dumps({"gate": gate}), flush=True)
    finally:
        fleet.close()
        track.final(run, {"updates": state["update"], "promotions": len(state["promotions"]), "incumbent": state["incumbent"]})
        run.finish()


if __name__ == "__main__":
    main()
