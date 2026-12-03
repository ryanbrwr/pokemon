"""Paired, board-clustered comparison of two `rollout_net --mode holdout --holdout-games` runs.

Both runs must use the same --seed and --games, so game i is the same lobby in each arm. Each bootstrap draw
resamples game indices once and applies them to both arms, then recomputes top2_wr (sum of top-2 wins over
sum of top-2 bouts) and holdout_wr per arm. Bouts against one board are correlated, so resampling games
rather than bouts gives honest intervals.

    python3 full-match/rl/paired_holdout.py base.jsonl candidate.jsonl
"""
import json
import random
import sys


def load(path):
    return {g["seed"]: g for g in map(json.loads, filter(str.strip, open(path)))}


def rate(games, top2):
    sel = [g for g in games if not top2 or g["place"] <= 2]
    bouts = sum(g["bouts"] for g in sel)
    return sum(g["wins"] for g in sel) / bouts if bouts else 0.0


def main(base_path, cand_path, draws=4000):
    base, cand = load(base_path), load(cand_path)
    seeds = sorted(set(base) & set(cand))
    if len(seeds) != len(base) or len(seeds) != len(cand):
        sys.exit(f"runs are not paired: {len(base)} vs {len(cand)} games, {len(seeds)} shared seeds")
    a = [base[s] for s in seeds]
    b = [cand[s] for s in seeds]
    rng = random.Random(0)
    lo, hi = int(draws * 0.025), int(draws * 0.975)
    for label, top2 in (("top2_wr", True), ("holdout_wr", False)):
        diffs, arm_a, arm_b = [], [], []
        for _ in range(draws):
            idx = [rng.randrange(len(seeds)) for _ in seeds]
            ra, rb = rate([a[i] for i in idx], top2), rate([b[i] for i in idx], top2)
            arm_a.append(ra)
            arm_b.append(rb)
            diffs.append(rb - ra)
        for xs in (diffs, arm_a, arm_b):
            xs.sort()
        point_a, point_b = rate(a, top2), rate(b, top2)
        p_le0 = sum(d <= 0 for d in diffs) / draws
        print(
            f"PAIRED {label} games={len(seeds)} base={point_a*100:.1f}% [{arm_a[lo]*100:.1f}-{arm_a[hi]*100:.1f}] "
            f"cand={point_b*100:.1f}% [{arm_b[lo]*100:.1f}-{arm_b[hi]*100:.1f}] "
            f"diff={(point_b-point_a)*100:+.1f}pp [{diffs[lo]*100:+.1f},{diffs[hi]*100:+.1f}] P(diff<=0)={p_le0:.3f}"
        )
    for name, games in (("base", a), ("cand", b)):
        top2 = sum(g["place"] <= 2 for g in games)
        place = sum(g["place"] for g in games) / len(games)
        print(f"  {name}: top2_games={top2}/{len(games)} mean_place={place:.2f}")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
