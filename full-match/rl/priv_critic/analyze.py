"""Offline check: does a critic that sees the seat's next shops and drops predict the outcome much better early on?

Normal critic input: the actor's value, core state + rich global obs, the actor's recurrent state, pooled board/bench/shop units.
Privileged critic input: the same plus the opening shop and held items of the next 4 stages (priv.npy)
and copies of the seat's held families and pairs in those stages' shops (match).
Targets: placement score (4.5 - place) / 3.5 and final-board win rate vs 8 elite boards.
Grouped 5-fold CV by lobby; error reported by stage bucket.
"""
import glob
import os
import json
import sys

import numpy as np
from sklearn.ensemble import HistGradientBoostingRegressor
from sklearn.linear_model import RidgeCV
from sklearn.model_selection import GroupKFold
from sklearn.neural_network import MLPRegressor
from sklearn.preprocessing import StandardScaler

KINDS = sys.argv[2].split(",") if len(sys.argv) > 2 else ["ridge"]
OUT = os.environ.get("PRIV_CHECK_DIR", ".full-build/priv-critic")
files = sorted(glob.glob(f"{OUT}/feat_c*.npz"))
parts = [dict(np.load(f)) for f in files]
D = {k: np.concatenate([p[k] for p in parts]) for k in parts[0]}
stage = D["stage"].astype(int)
keep = (stage >= 3) & (stage <= 20)
D = {k: v[keep] for k, v in D.items()}
stage = D["stage"].astype(int)
X_norm = np.concatenate([D["value"][:, None], D["glob"], D["hidden"], D["cur"]], 1).astype(np.float32)
X_priv = np.concatenate([X_norm, D["priv"].astype(np.float32)] + ([D["match"]] if "match" in D else []), 1)
targets = {"place_score": (4.5 - D["place"]) / 3.5, "board_wr": D["bq"].astype(np.float32)}
groups = D["lobby"]
n_ep = len(np.unique(D["ep"]))
print(f"files={len(files)} rows={len(stage)} episodes={n_ep} lobbies={len(np.unique(groups))} dims norm={X_norm.shape[1]} priv={X_priv.shape[1]}")

buckets = [("3-4", 3, 4), ("5-7", 5, 7), ("8-10", 8, 10), ("11-15", 11, 15), ("16-20", 16, 20)]
gkf = GroupKFold(n_splits=5)


def cv_pred(X, y, kind):
    pred = np.zeros_like(y, dtype=np.float64)
    for tr, te in gkf.split(X, y, groups):
        sc = StandardScaler().fit(X[tr])
        a, b = sc.transform(X[tr]), sc.transform(X[te])
        if kind == "hgb":
            m = HistGradientBoostingRegressor(max_iter=300, learning_rate=0.05, max_leaf_nodes=31, min_samples_leaf=40,
                                              l2_regularization=1.0, early_stopping=True, validation_fraction=0.1,
                                              n_iter_no_change=20, random_state=0).fit(X[tr], y[tr])
            pred[te] = m.predict(X[te])
            continue
        if kind == "ridge":
            m = RidgeCV(alphas=np.logspace(-1, 4, 11)).fit(a, y[tr])
        else:
            m = MLPRegressor(hidden_layer_sizes=(256, 128), alpha=1e-3, learning_rate_init=1e-3, max_iter=60,
                             early_stopping=True, validation_fraction=0.1, n_iter_no_change=6, random_state=0).fit(a, y[tr])
        pred[te] = m.predict(b)
    return pred


def boot_ratio(e_n, e_p, g, reps=1000, seed=0):
    rng = np.random.default_rng(seed)
    ug, inv = np.unique(g, return_inverse=True)
    sn, sp = np.bincount(inv, e_n), np.bincount(inv, e_p)
    r = []
    for _ in range(reps):
        s = rng.integers(0, len(ug), len(ug))
        r.append(1 - sp[s].sum() / sn[s].sum())
    return np.percentile(r, [2.5, 97.5])


res = {}
for tname, y in targets.items():
    y = y.astype(np.float64)
    for kind in KINDS:
        pn, pp = cv_pred(X_norm, y, kind), cv_pred(X_priv, y, kind)
        for bname, lo, hi in buckets:
            m = (stage >= lo) & (stage <= hi)
            var = y[m].var()
            en, ep_ = (y[m] - pn[m]) ** 2, (y[m] - pp[m]) ** 2
            ci = boot_ratio(en, ep_, groups[m])
            row = {"n": int(m.sum()), "mse_norm": en.mean(), "mse_priv": ep_.mean(), "r2_norm": 1 - en.mean() / var,
                   "r2_priv": 1 - ep_.mean() / var, "mse_cut": 1 - ep_.mean() / en.mean(), "cut_ci": ci.tolist()}
            if tname == "place_score":
                ev = (y[m] - D["value"][m]) ** 2
                row["r2_actor_value"] = 1 - ev.mean() / var
            res[f"{tname}/{kind}/{bname}"] = row
            print(f"{tname:11s} {kind:5s} st{bname:6s} n={row['n']:6d} R2 norm={row['r2_norm']:.3f} priv={row['r2_priv']:.3f} "
                  f"MSE cut={row['mse_cut']*100:5.1f}% [{ci[0]*100:.1f},{ci[1]*100:.1f}]"
                  + (f" actorV R2={row['r2_actor_value']:.3f}" if 'r2_actor_value' in row else ""), flush=True)
json.dump(res, open(sys.argv[1] if len(sys.argv) > 1 and sys.argv[1] else f"{OUT}/result.json", "w"), indent=1)
