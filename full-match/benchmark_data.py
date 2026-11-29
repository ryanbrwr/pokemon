"""Read live self-play artifacts for the local benchmark dashboard."""

from datetime import datetime, timezone
from functools import lru_cache
from hashlib import sha256
import json
from pathlib import Path
import random
import re


_VALIDATION_PROGRESS = re.compile(r"^Mirrored validation (\d+)/(\d+)")
_TRAINING_PROGRESS = re.compile(r"^RL self-play (?:update|gradient) \d+ (\d+)/(\d+)")
_EXIT = re.compile(r"^exit (\d+)\s")


def matches_incumbent(report, challenger_hash, incumbent_hash):
    return (
        challenger_hash is not None and incumbent_hash is not None
        and report.get("checkpointSha256") == challenger_hash
        and report.get("opponentSha256") == incumbent_hash
        and report.get("games", 0) >= 128
        and report.get("seedPairs", 0) * 2 == report["games"]
        and report.get("bestWithinKind") is True
        and report.get("controlBestWithinKind") is True
        and not report.get("scriptedControl")
        and not report.get("scriptedChallenger")
        and not report.get("foundationSha256")
        and not report.get("spendingBookSha256")
        and not report.get("challengerStartStage")
        and not report.get("challengerLastStage")
        and not report.get("challengerPrepReversalPenalty")
        and not report.get("challengerPrepStateRevisitPenalty")
        and not report.get("optionResidual")
        and not report.get("nativeBundleSha256")
    )


def _utc(seconds):
    if seconds is None:
        return None
    return datetime.fromtimestamp(seconds, timezone.utc).isoformat().replace("+00:00", "Z")


def _decode(value):
    try:
        return json.loads(value)
    except (ValueError, TypeError):
        return None


@lru_cache(maxsize=192)
def _read(path, modified, size):
    return path.read_text(encoding="utf-8", errors="replace")


class _Artifacts:
    def __init__(self):
        self.latest = None

    def read(self, path):
        try:
            status = path.stat()
            value = _read(path, status.st_mtime_ns, status.st_size)
        except OSError:
            return "", None
        self.latest = max(self.latest or 0, status.st_mtime)
        return value, status.st_mtime

    def json(self, path):
        value, stamp = self.read(path)
        parsed = _decode(value)
        return (parsed if isinstance(parsed, dict) else {}), stamp

    def log(self, path):
        value, stamp = self.read(path)
        return value.splitlines(), stamp


def _marker(lines, prefix):
    for line in reversed(lines):
        if line.startswith(prefix):
            parsed = _decode(line[len(prefix):])
            if isinstance(parsed, dict):
                return parsed
    return {}


def _progress(lines, pattern):
    for line in reversed(lines):
        match = pattern.match(line)
        if match:
            done, total = (int(part) for part in match.groups())
            if 0 <= done <= total:
                return done, total
    return 0, None


def _failed(lines):
    for line in reversed(lines):
        match = _EXIT.match(line)
        if match:
            return match[1] != "0"
    return False


def _mirror_points(result, fallback_seed):
    points = result.get("pairPoints")
    if not isinstance(points, list) or not points or len(points) % 2:
        return {}
    if not all(type(point) is int and 0 <= point <= 16 for point in points):
        return {}
    if result.get("games", len(points)) != len(points):
        return {}
    seeds = result.get("seeds")
    if isinstance(seeds, list):
        if len(seeds) != len(points) // 2 or any(type(seed) is not int for seed in seeds):
            return {}
    else:
        seeds = [(fallback_seed, n) for n in range(len(points) // 2)]
    pairs = dict(zip(seeds, (a + b for a, b in zip(points[::2], points[1::2]))))
    return pairs if len(pairs) == len(points) // 2 else {}


@lru_cache(maxsize=96)
def _mirror_interval(pair_totals):
    if not pair_totals:
        return None, None, None
    pairs = [total / 32 for total in pair_totals]
    score = sum(pairs) / len(pairs)
    if len(pairs) < 2:
        return score, None, None
    rng = random.Random(88831)
    trials = 12000
    draws = sorted(sum(rng.choices(pairs, k=len(pairs))) / len(pairs) for _ in range(trials))
    return score, draws[trials // 40], draws[trials * 39 // 40]


def _benchmarks_from_logs(artifacts, paths, identifier, label, opponent, expected_games=None):
    pairs = {}
    finished = failed = played = planned_games = 0
    stamps = []
    unknown_plan = False
    for path in paths:
        lines, stamp = artifacts.log(path)
        if stamp is not None:
            stamps.append(stamp)
        result = _marker(lines, "PAC_RESULT=")
        shard = _mirror_points(result, path.name)
        done, total = _progress(lines, _VALIDATION_PROGRESS)
        if shard:
            finished += 1
            done = total = len(shard) * 2
            for seed, value in shard.items():
                pairs.setdefault(seed, value)
        elif _failed(lines):
            failed += 1
        played += done
        if total is None:
            total = expected_games
        if total is None:
            unknown_plan = True
        else:
            planned_games += total
    score, low, high = _mirror_interval(tuple(pairs.values()))
    return {
        "id": identifier, "label": label, "opponent": opponent,
        "score": score, "games": len(pairs) * 2, "seedPairs": len(pairs), "low": low, "high": high,
        "finishedShards": finished, "plannedShards": len(paths), "failedShards": failed,
        "pendingShards": len(paths) - finished - failed,
        "finishedGames": played, "plannedGames": None if unknown_plan else planned_games,
        "pendingGames": None if unknown_plan else max(0, planned_games - played),
        "timestamp": _utc(max(stamps, default=None)),
    }


def _wave(directory, artifacts):
    label_lines, _ = artifacts.log(directory / "label.txt")
    label = label_lines[0].strip() if label_lines else f"Distributed RL wave {int(directory.name.split('-')[-1])}"
    logs = {path.stem: path for path in directory.glob("*.log") if path.stem.isdigit()}
    local, _ = artifacts.json(directory / "local-plan.json")
    method = local.get("method")
    if method in ("supervised-simulator-warm-start", "reused-native-gradient"):
        checkpoint = directory.parent / f"checkpoint-{directory.name.removeprefix('wave-')}.json"
        warm_start = method == "supervised-simulator-warm-start"
        return {
            "id": directory.name, "label": label,
            "trainingKind": "warm-start" if warm_start else "reused-gradient",
            "games": 0, "plannedGames": 0,
            "checkpoint": ("Neural warm start" if warm_start else "Reused native gradients")
            if checkpoint.is_file() else None,
        }
    if local and (local.get("parallelShards") or method in (
            "paired-terminal-return-policy-search", "paired-item-policy-search")):
        updates = []
        timestamps = []
        partial = 0
        for batch in sorted(directory.glob("update-*")):
            report, stamp = artifacts.json(batch / "report.json")
            if report:
                updates.append(report)
                if stamp is not None:
                    timestamps.append(stamp)
                continue
            for log in batch.glob("*.log"):
                lines, stamp = artifacts.log(log)
                if stamp is not None:
                    timestamps.append(stamp)
                update = _marker(lines, "PAC_RL_UPDATE=")
                progress, _ = _progress(lines, _TRAINING_PROGRESS)
                partial += update.get("lobbies", progress)
        target = local["updates"]
        return {
            "id": directory.name, "label": label, "progressUnit": "updates",
            "finishedShards": len(updates), "plannedShards": target, "failedShards": 0,
            "games": sum(row["games"] for row in updates) + partial,
            "decisions": sum(row.get("decisions", 0) for row in updates),
            "plannedGames": target * local["gamesPerUpdate"],
            "checkpoint": (f"Update {updates[-1]['update']}" if "update" in updates[-1] else "Checkpoint ready")
            if updates and len(updates) == target else None,
            "timestamp": _utc(max(timestamps, default=None)),
        }
    if local:
        updates = []
        timestamps = []
        partial = 0
        for path in logs.values():
            lines, stamp = artifacts.log(path)
            timestamps.append(stamp)
            updates.extend(
                report for line in lines if line.startswith("PAC_RL_UPDATE=")
                if isinstance((report := _decode(line.partition("=")[2])), dict)
            )
            if lines and _TRAINING_PROGRESS.match(lines[-1]):
                partial, _ = _progress(lines, _TRAINING_PROGRESS)
        complete = len(updates)
        target = local["updates"]
        return {
            "id": directory.name, "label": label, "progressUnit": "updates",
            "finishedShards": complete, "plannedShards": target, "failedShards": 0,
            "games": sum(row["lobbies"] for row in updates) + partial,
            "decisions": sum(row["decisions"] for row in updates),
            "plannedGames": target * local["gamesPerUpdate"],
            "checkpoint": f"Update {updates[-1]['update']}" if updates and complete >= target else None,
            "timestamp": _utc(max((stamp for stamp in timestamps if stamp is not None), default=None)),
        }
    gradients = {path.stem: path for path in directory.glob("*.json") if path.stem.isdigit()}
    shards = sorted(set(logs) | set(gradients))
    finished = failed = games = decisions = 0
    progress = []
    stamps = []
    for shard in shards:
        lines, log_stamp = artifacts.log(logs[shard]) if shard in logs else ([], None)
        gradient, gradient_stamp = artifacts.json(gradients[shard]) if shard in gradients else ({}, None)
        stamps.extend(stamp for stamp in (log_stamp, gradient_stamp) if stamp is not None)
        update = _marker(lines, "PAC_RL_UPDATE=")
        done, total = _progress(lines, _TRAINING_PROGRESS)
        if type(gradient.get("games")) is int and gradient["games"] > 0 and isinstance(gradient.get("gradient"), dict):
            finished += 1
            done = total = gradient["games"]
        elif _failed(lines):
            failed += 1
        if type(update.get("lobbies")) is int:
            done = total = update["lobbies"]
        if type(update.get("decisions")) is int:
            decisions += update["decisions"]
        games += done
        progress.append(total)

    merge_lines, merge_stamp = artifacts.log(directory.parent / f"{directory.name}-merge.log")
    merge = _marker(merge_lines, "")
    if merge_stamp is not None:
        stamps.append(merge_stamp)
    update = merge.get("update")
    return {
        "id": directory.name, "label": label, "finishedShards": finished,
        "plannedShards": len(shards), "failedShards": failed,
        "pendingShards": len(shards) - finished - failed,
        "games": games, "decisions": decisions,
        "plannedGames": sum(progress) if progress and all(total is not None for total in progress) else None,
        "checkpoint": f"Update {update}" if type(update) is int else None,
        "checkpointUpdate": update if type(update) is int else None,
        "checkpointHash": merge.get("checkpointHash"),
        "mergedGames": merge.get("games"), "mergedShards": merge.get("shards"),
        "timestamp": _utc(max(stamps, default=None)),
    }


def _numbered_directories(parent, prefix):
    return sorted(
        (path for path in parent.glob(f"{prefix}-*") if path.is_dir() and path.name.removeprefix(f"{prefix}-").isdigit()),
        key=lambda path: int(path.name.split("-")[-1]),
        reverse=True,
    )


def _reported_benchmark(result, stamp, identifier, label, score_key="score", shards=None):
    if not isinstance(result, dict):
        return None
    score = result.get(score_key)
    interval = result.get("interval95")
    games = result.get("games")
    if not isinstance(score, (int, float)) or not 0 <= score <= 1 or type(games) is not int or games <= 0:
        return None
    if not isinstance(interval, list) or len(interval) != 2 or not all(
        isinstance(bound, (int, float)) and 0 <= bound <= 1 for bound in interval
    ):
        interval = [None, None]
    shard_count = result.get("shards", shards)
    return {
        "id": identifier, "label": label, "opponent": "Craft",
        "score": score, "games": games, "seedPairs": games // 2,
        "low": interval[0], "high": interval[1],
        "finishedShards": shard_count, "plannedShards": shard_count, "failedShards": 0, "pendingShards": 0,
        "finishedGames": games, "plannedGames": games, "pendingGames": 0, "timestamp": _utc(stamp),
    }


def _formations(build, artifacts):
    growth = build / "draft-growth"
    historical, stamp = artifacts.json(growth / "formation-speed-report.json")
    rows = []
    for identifier, label, pattern in [
        ("pvp-lineup-search", "PvP lineup search", "pvp-lineup-search-*.log"),
        ("pvp-formation", "PvP formations only", "pvp-formation*.log"),
        ("skip-formation", "No formation trials", "skip-formation.log"),
    ]:
        paths = sorted(growth.glob(pattern))
        if paths:
            row = _benchmarks_from_logs(artifacts, paths, identifier, label, "Craft")
        else:
            row = _reported_benchmark(historical.get(identifier, {}), stamp, identifier, label, "pairScore")
        if row:
            rows.append(row)
    previous, stamp = artifacts.json(build / "formation1500" / "report.json")
    for identifier, label in [
        ("mode3", "Lineup search from stage 13"),
        ("mode2", "Lineup search from stage 17"),
    ]:
        source = previous.get(identifier, {})
        result = _reported_benchmark(
            source.get("sameRevision", {}) if isinstance(source, dict) else {}, stamp, f"formation-{identifier}", label
        )
        if result:
            rows.append(result)
    return rows


def _combat(build, artifacts):
    data, stamp = artifacts.json(build / "formation1500" / "elite-boards.json")
    anchors = data.get("anchors")
    metrics = data.get("metrics")
    if not isinstance(anchors, list) or not anchors or not isinstance(metrics, list):
        return None
    anchor = anchors[0]
    if not isinstance(anchor, dict):
        return None
    profiles = {
        row.get("policy"): row for row in metrics
        if isinstance(row, dict) and row.get("band") == anchor.get("band")
    }
    challenger = profiles.get("challenger")
    craft = profiles.get("incumbent")
    if not challenger or not craft:
        return None

    def stages(profile):
        rows = profile.get("stages")
        return {
            row["stage"]: row.get("score") for row in rows or []
            if isinstance(row, dict) and type(row.get("stage")) is int
        }

    ranked = anchor.get("recordedElo")
    opponent = "Recorded human final boards"
    if isinstance(ranked, list) and len(ranked) == 2 and all(type(value) is int for value in ranked):
        opponent += f" ({ranked[0]}–{ranked[1]} Elo)"
    a, b = stages(challenger), stages(craft)
    return {
        "opponent": opponent, "boards": anchor.get("boards"),
        "bouts": data.get("bouts"), "challengerScore": challenger.get("score"), "craftScore": craft.get("score"),
        "stages": [{"stage": stage, "challengerScore": a.get(stage), "craftScore": b.get(stage)}
                   for stage in sorted(set(a) | set(b))],
        "methodology": data.get("methodology"), "timestamp": _utc(stamp),
    }


def _probability(value):
    return float(value) if type(value) in (int, float) and 0 <= value <= 1 else None


def _sidecar_policy(report, identity):
    policies = report.get("policies")
    if report.get("version") != 1 or not isinstance(policies, list):
        return None
    return next((row for row in policies if isinstance(row, dict) and row.get("id") == identity), None)


def _sidecar_row(directory, artifacts, cohort=None):
    label_lines, _ = artifacts.log(directory / "label.txt")
    result_directory = cohort or directory
    plan, plan_stamp = artifacts.json(result_directory / "plan.json")
    capture_plan = artifacts.json(directory / "plan.json")[0] if cohort else plan
    identifier = directory.name.removeprefix("finals-")
    fallback = "Prior RL checkpoint, local" if identifier == "local-prior" else identifier.replace("-", " ")
    label = (label_lines[0].strip() if label_lines else plan.get("label")) or fallback
    paths = sorted(result_directory.glob("*.log"))
    sources = []
    stamps = [plan_stamp] if plan_stamp is not None else []
    finished = failed = played = lobbies_planned = 0

    # The launcher scores the pooled captures once. Never combine per-shard confidence intervals.
    for name in ("summary.json", "report.json", "finals.json", "result.json"):
        report, stamp = artifacts.json(result_directory / name)
        if stamp is not None and _sidecar_policy(report, "challenger") is not None:
            sources.append((stamp, report))
            stamps.append(stamp)
    for path in paths:
        lines, stamp = artifacts.log(path)
        if stamp is None:
            continue
        stamps.append(stamp)
        report = _marker(lines, "PAC_HIGH_ELO_FINALS=")
        if _sidecar_policy(report, "challenger") is not None:
            sources.append((stamp, report))
        if path.name.startswith("capture-"):
            done, total = _progress(lines, _VALIDATION_PROGRESS)
            capture = _marker(lines, "PAC_FINAL_CAPTURE=")
            if capture and total is None and type(plan.get("gamesPerShard")) is int:
                done = total = plan["gamesPerShard"]
            if total is not None:
                played += done
                lobbies_planned += total
                finished += int(done == total)
        if _failed(lines):
            failed += 1

    _, scoring_stamp = artifacts.json(result_directory / "score-submitted.json")
    if scoring_stamp is not None:
        stamps.append(scoring_stamp)
    latest, report = max(sources, key=lambda source: source[0], default=(None, {}))
    if not label_lines and not plan and not report:
        return None
    candidate = _sidecar_policy(report, "challenger") or {}
    incumbent = _sidecar_policy(report, "incumbent") or {}
    interval = candidate.get("interval95")
    if not isinstance(interval, list) or len(interval) != 2:
        interval = [None, None]
    brackets = candidate.get("brackets")
    bracket_rows = [
        {key: row.get(key) for key in ("label", "score", "boards", "bouts")}
        for row in brackets or [] if isinstance(row, dict)
    ] if isinstance(brackets, list) else []
    control = plan.get("control")
    anchor = report.get("anchorSet", plan.get("anchorSet"))
    planned = plan.get("plannedShards")
    if type(planned) is not int:
        planned = None
    per_shard = plan.get("gamesPerShard")
    planned_lobbies = plan.get("fullLobbies", plan.get("nativeGames"))
    if planned_lobbies is None:
        planned_lobbies = planned * per_shard if planned is not None and type(per_shard) is int else (
            lobbies_planned or report.get("fullLobbies")
        )
    score = _probability(candidate.get("score"))
    if report:
        status = "complete" if score is not None else "insufficient"
    elif paths and failed == len(paths):
        status = "failed"
    else:
        status = "pending"
    gain = report.get("challengerGain")
    if not isinstance(gain, dict):
        gain = None
    return {
        "id": directory.name, "label": label,
        "opponent": "Recorded high-Elo final boards", "anchorSet": anchor,
        "anchorCount": report.get("anchorCount", plan.get("anchorCount")),
        "anchorElo": report.get("anchorElo"), "methodology": report.get("methodology"),
        "trainingWave": capture_plan.get("trainingWave"), "directActions": capture_plan.get("fullActions", False),
        "captureTiming": capture_plan.get("captureTiming"),
        "fullLobbies": report.get("fullLobbies"),
        "playedLobbies": played if not report else report.get("fullLobbies"),
        "plannedLobbies": planned_lobbies,
        "stage": report.get("stage"), "boards": candidate.get("boards"), "bouts": candidate.get("bouts"),
        "score": score, "low": _probability(interval[0]), "high": _probability(interval[1]),
        "brackets": bracket_rows, "control": control if isinstance(control, str) else "Matched control",
        "controlScore": _probability(incumbent.get("score")), "challengerGain": gain,
        "finishedShards": finished if planned is not None else None, "plannedShards": planned,
        "status": status, "scoring": scoring_stamp is not None,
        "resultTimestamp": _utc(latest), "timestamp": _utc(max(stamps, default=None)),
    }


def _sidecars(distributed, artifacts):
    rows = []
    for directory in sorted(distributed.glob("finals-*")):
        if directory.is_dir():
            row = _sidecar_row(directory, artifacts)
            if row:
                rows.append(row)
    return rows


def _sidecar_cohorts(distributed, artifacts):
    cohorts = {}
    for directory in sorted(distributed.glob("finals-*")):
        for cohort in sorted(directory.glob("cohort-*/")):
            row = _sidecar_row(directory, artifacts, cohort)
            if row:
                cohorts.setdefault(cohort.name.removeprefix("cohort-"), []).append(row)
    return cohorts


def _craft_results(report):
    if (not report.get("scriptedControl") or report.get("label") != "Craft"
            or report.get("challengerStartStage") or report.get("challengerPrepReversalPenalty")
            or report.get("challengerPrepStateRevisitPenalty")
            or report.get("optionResidual") or report.get("nativeBundleSha256")
            or report.get("scriptedParticipation", 1) != 1):
        return None
    outcomes = report.get("opponentRoundsByStage", {}).values()
    wins = sum(stage.get("WIN", 0) for stage in outcomes)
    rounds = sum(sum(stage.values()) for stage in outcomes)
    games = report.get("games", 0)
    placements = report.get("challengerPlacements", [])
    if not rounds or not games or len(placements) != 8 or sum(placements) != games * 4:
        return None
    interval = report.get("interval95", [])
    return {"wins": wins, "rounds": rounds, "roundWinRate": wins / rounds,
            "score": _probability(report.get("score")),
            "low": _probability(interval[0]) if len(interval) == 2 else None,
            "high": _probability(interval[1]) if len(interval) == 2 else None,
            "games": games, "firstPlaces": placements[0],
            **({"quickPreview": True, "protectedScore": _probability(report.get("protectedScore"))}
               if report.get("quickPreview") is True else {})}


def _craft_report(folder, artifacts, checkpoint_hash=None, craft_hash=None):
    for name, quick in (("craft.json", False), ("craft-quick.json", True)):
        report, _ = artifacts.json(folder / name)
        if ((report.get("quickPreview") is True) == quick
                and (not quick or report.get("games") == 32)
                and (checkpoint_hash is None or report.get("checkpointSha256") == checkpoint_hash)
                and (craft_hash is None or report.get("opponentSha256") == craft_hash)
                and _craft_results(report) is not None):
            return report
    return {}


def _recent_runs(distributed, training, placements, originals, cohorts, artifacts, limit=4, incumbent_wave=None):
    waves = {int(row["id"].split("-")[-1]): row for row in training}
    wave_numbers = sorted(waves, reverse=True)[:limit]
    if incumbent_wave in waves and incumbent_wave not in wave_numbers:
        wave_numbers.append(incumbent_wave)
    histories = {1: ["1"], 2: ["2"], 3: ["6"], 4: ["8"], 5: ["11", "12"], 6: ["13"]}
    for row in originals:
        wave = row.get("trainingWave")
        candidate = row["id"].removeprefix("finals-")
        if candidate != "16" and type(wave) is int and candidate not in histories.setdefault(wave, []):
            histories[wave].append(candidate)
    original = {row["id"]: row for row in originals}
    expanded = {row["id"]: row for row in cohorts.get("public-37", [])}
    winners = {row["id"]: row for row in cohorts.get("winners-256", [])}
    native = {row["id"]: row for row in placements if row["opponent"] == "Craft"}
    result = []
    for wave in wave_numbers:
        craft_report = _craft_report(distributed / f"wave-{wave}", artifacts)
        craft = _craft_results(craft_report)
        candidates = histories.get(wave, [])
        audited = [candidate for candidate in candidates
                   if winners.get(f"finals-{candidate}", {}).get("captureTiming") == "pre-combat"
                   and winners[f"finals-{candidate}"]["status"] == "complete"]
        if audited:
            candidates = [max(audited, key=lambda candidate: int(candidate))]
        for index, candidate in enumerate(candidates or [None]):
            final_id = f"finals-{candidate}"
            blank, _ = artifacts.json(distributed / final_id / "vs-blank/report.json") if candidate else ({}, None)
            original_result = original.get(final_id)
            winner_result = winners.get(final_id)
            if winner_result and winner_result["status"] == "pending" and original_result:
                winner_result = {**winner_result, "playedLobbies": original_result["playedLobbies"]}
            prior, _ = artifacts.json(distributed / final_id / "vs-prior.json") if candidate else ({}, None)
            comparison, _ = artifacts.json(distributed / f"wave-{wave}" / "previous.json")
            if comparison:
                prior = comparison
            result.append({
                "wave": wave, "primary": index == 0,
                "id": final_id if candidate else f"wave-{wave}",
                "label": (f"Wave {wave} · from scratch" if "from scratch" in waves[wave]["label"] else f"Wave {wave}") if index == 0 else (
                    "Wave 5 · visible-shop variant" if candidate == "12" else original[final_id]["label"]
                ),
                "actionMode": "Direct native actions" if (
                    original.get(final_id, {}).get("directActions")
                    or "shared native gameplay action space" in waves[wave]["label"]
                    or "direct native gameplay actions" in waves[wave]["label"]
                    or waves[wave].get("trainingKind") in ("warm-start", "reused-gradient")
                ) else "Craft-assisted",
                "training": waves[wave] if index == 0 else None,
                "original": original_result,
                "expanded": expanded.get(final_id),
                "winners": winner_result,
                "craft": craft if index == 0 else None,
                "placement": native.get(f"eval-{candidate}-craft"),
                "untrainedControl": blank or None,
                "priorControl": prior or None,
            })
    return result


def snapshot(root: Path) -> dict:
    """Return one read-only view. In-progress writes can be picked up on the next poll."""
    root = Path(root)
    artifacts = _Artifacts()
    build = root / ".full-build"
    distributed = build / "distributed-rl"
    training = [
        _wave(wave, artifacts) for wave in _numbered_directories(distributed, "wave")
        if not (wave / "retired.txt").is_file()
    ]
    benchmarks = []
    for directory in _numbered_directories(distributed, "eval"):
        wave = int(directory.name.split("-")[-1])
        label_lines, _ = artifacts.log(directory / "label.txt")
        plan, _ = artifacts.json(distributed / f"finals-{wave}" / "plan.json")
        coupled = plan.get("writeCraftPlacement", False)
        games_per_shard = plan["gamesPerShard"] if coupled else 32
        label = label_lines[0].strip() if label_lines else (plan.get("label") if coupled else None) or f"Distributed RL wave {wave}"
        for key, opponent in [("craft", "Craft"), ("prior", "Prior checkpoint")]:
            paths = sorted(directory.glob(f"{key}-*.log"))
            if coupled and key == "craft":
                paths = sorted((distributed / f"finals-{wave}").glob("capture-*.log"))
            if paths:
                row = _benchmarks_from_logs(
                    artifacts, paths, f"{directory.name}-{key}", label, opponent, games_per_shard
                )
                benchmarks.append(row)
    benchmarks.extend(_formations(build, artifacts))
    baseline_path = root / "full-match" / "benchmark" / "practice-policy.json"
    baseline, stamp = artifacts.json(baseline_path)
    combat = _combat(build, artifacts)
    combat_benchmarks = _sidecars(distributed, artifacts)
    cohorts = _sidecar_cohorts(distributed, artifacts)
    calibration, _ = artifacts.json(build / "board-calibration" / "report.json")
    incumbent, _ = artifacts.json(distributed / "incumbent.json")
    comparison_runs = [
        row for row in _recent_runs(distributed, training, benchmarks, combat_benchmarks, cohorts, artifacts,
                                    limit=16, incumbent_wave=incumbent.get("wave"))
        if row["primary"] and row["actionMode"] == "Direct native actions"
    ]
    craft_hash = sha256(baseline_path.read_bytes()).hexdigest() if baseline_path.is_file() else None
    for row in comparison_runs:
        wave = row["wave"]
        incumbent_wave = incumbent.get("wave")
        row["incumbentControl"] = None
        checkpoint = distributed / f"checkpoint-{wave}.json"
        try:
            challenger_hash = sha256(checkpoint.read_bytes()).hexdigest()
        except FileNotFoundError:
            row["craft"] = None
            continue
        craft_report = _craft_report(distributed / f"wave-{wave}", artifacts, challenger_hash, craft_hash)
        row["craft"] = _craft_results(craft_report)
        incumbent_hash = incumbent.get("checkpointSha256")
        if not incumbent_wave or challenger_hash == incumbent_hash:
            continue
        for name in ("versus-incumbent.json", "previous.json"):
            report, _ = artifacts.json(distributed / f"wave-{wave}" / name)
            if matches_incumbent(report, challenger_hash, incumbent_hash):
                row["incumbentControl"] = {**report, "label": f"Wave {incumbent_wave}"}
                break
        if row["incumbentControl"] is None:
            promotion = incumbent.get("promotion") or {}
            if matches_incumbent(promotion, incumbent_hash, challenger_hash):
                low, high = promotion["interval95"]
                row["incumbentControl"] = {
                    "label": f"Wave {incumbent_wave}", "games": promotion["games"],
                    "checkpointSha256": challenger_hash, "opponentSha256": incumbent_hash,
                    "score": 1 - promotion["score"], "interval95": [1 - high, 1 - low],
                    "bestWithinKind": True, "controlBestWithinKind": True,
                }
    return {
        "baseline": {"id": "craft", "label": "Craft", "source": str(baseline_path.relative_to(root)),
                     "available": bool(baseline), "timestamp": _utc(stamp)},
        "benchmarks": benchmarks, "training": training, "combat": combat,
        "combatBenchmarks": combat_benchmarks, "combatCohorts": cohorts,
        "recentRuns": _recent_runs(distributed, training, benchmarks, combat_benchmarks, cohorts, artifacts),
        "comparisonRuns": comparison_runs,
        "calibration": calibration or None,
        "incumbentWave": incumbent.get("wave"),
        "ladder": {"elo": None, "target": 1500, "verified": False},
        "updatedAt": _utc(artifacts.latest),
    }
