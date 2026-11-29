#!/usr/bin/env python3
"""Fit the placement value model Q(state, spending intent) from captured Craft lobbies.

Run it on a Boat worker with full-match/boat-value.py train.
"""
from pathlib import Path

if __name__ == "__main__" and Path(__file__).with_name("native_fleet.py").is_file():
    from native_fleet import dispatch_fit
    dispatch_fit("value")

import argparse
import gzip
import json
import os
import random

import numpy as np
import torch
from torch import nn

ROOT = Path(__file__).resolve().parents[1]
OUTPUT = Path(os.environ["PAC_VALUE_DIR"]) if os.environ.get("PAC_VALUE_DIR") else ROOT / ".full-build/experiments/value-search"
UNITS, SHOP, RIVALS, INTENTS, PLACES = 24, 8, 7, 4, 8


def load(files, keep_ineligible, rng):
    rows = {key: [] for key in ("s", "u", "um", "sh", "shn", "r", "rm", "a", "x", "n", "e", "place", "game")}
    header = None
    for file in files:
        with gzip.open(file, "rt") as source:
            header = json.loads(next(source))
            for line in source:
                game = json.loads(line)
                for state in game["states"]:
                    if not state["e"] and rng.random() >= keep_ineligible:
                        continue
                    f = state["f"]
                    units = np.zeros((UNITS, 12), np.float32)
                    count = min(UNITS, len(f["u"]))
                    if count:
                        units[:count] = f["u"][:count]
                    shop = np.zeros(SHOP, np.int64)
                    shop[:min(SHOP, len(f["sh"]))] = f["sh"][:SHOP]
                    rivals = np.zeros((RIVALS, 7), np.float32)
                    if f["r"]:
                        rivals[:len(f["r"])] = f["r"]
                    rows["s"].append(np.asarray(f["s"], np.float32))
                    rows["u"].append(units)
                    rows["um"].append(count)
                    rows["sh"].append(shop)
                    rows["shn"].append(min(SHOP, len(f["sh"])))
                    rows["r"].append(rivals)
                    rows["rm"].append(len(f["r"]))
                    for key in ("a", "x", "n", "e", "place"):
                        rows[key].append(state[key])
                    rows["game"].append(game["seed"])
    data = {key: torch.from_numpy(np.asarray(value)) for key, value in rows.items()}
    return data, header


class Value(nn.Module):
    def __init__(self, vocabulary, scalars, width=16, hidden=64, rival=32, context=True):
        super().__init__()
        self.context = context
        self.embedding = nn.Embedding(vocabulary, width)
        self.unit = nn.Linear(width + 11, hidden)
        self.rival = nn.Linear(7, rival)
        size = scalars + INTENTS + (4 * hidden + width + 2 * rival if context else 0)
        self.trunk = nn.Sequential(nn.Linear(size, 256), nn.ReLU(), nn.Linear(256, 128), nn.ReLU(), nn.Linear(128, PLACES))

    @staticmethod
    def pool(values, mask):
        count = mask.sum(1, keepdim=True).clamp(min=1)
        mean = (values * mask.unsqueeze(-1)).sum(1) / count
        peak = values.masked_fill(~mask.unsqueeze(-1), float("-inf")).max(1).values
        return torch.cat([mean, torch.where(mask.any(1, keepdim=True), peak, torch.zeros_like(peak))], 1)

    def forward(self, batch, action=None):
        action = batch["a"] if action is None else action
        parts = [batch["s"], nn.functional.one_hot(action, INTENTS).float()]
        if self.context:
            units = batch["u"]
            present = torch.arange(UNITS, device=units.device)[None] < batch["um"][:, None]
            encoded = torch.relu(self.unit(torch.cat([self.embedding(units[..., 0].long()), units[..., 1:]], -1)))
            field = units[..., 1] == 1
            shop_mask = (torch.arange(SHOP, device=units.device)[None] < batch["shn"][:, None]).float()
            shop = (self.embedding(batch["sh"]) * shop_mask.unsqueeze(-1)).sum(1) / batch["shn"].clamp(min=1)[:, None]
            rivals = torch.relu(self.rival(batch["r"]))
            rival_mask = torch.arange(RIVALS, device=units.device)[None] < batch["rm"][:, None]
            parts = [batch["s"], self.pool(encoded, present & field), self.pool(encoded, present & ~field), shop,
                     self.pool(rivals, rival_mask), parts[1]]
        return self.trunk(torch.cat(parts, 1))


def batches(data, size, shuffle, device):
    count = len(data["a"])
    order = torch.randperm(count) if shuffle else torch.arange(count)
    for start in range(0, count, size):
        index = order[start:start + size]
        yield {key: value[index].to(device) for key, value in data.items()}


def expected(logits):
    return (logits.softmax(-1) * torch.arange(1, PLACES + 1, device=logits.device)).sum(-1)


def fit(train, holdout, vocabulary, context, epochs, device, seed):
    torch.manual_seed(seed)
    model = Value(vocabulary, train["s"].shape[1], context=context).to(device)
    optimizer = torch.optim.AdamW(model.parameters(), lr=2e-3, weight_decay=1e-4)
    steps = epochs * (len(train["a"]) // 2048 + 1)
    schedule = torch.optim.lr_scheduler.OneCycleLR(optimizer, max_lr=2e-3, total_steps=steps)
    for epoch in range(epochs):
        model.train()
        for batch in batches(train, 2048, True, device):
            loss = nn.functional.cross_entropy(model(batch), batch["place"] - 1)
            optimizer.zero_grad()
            loss.backward()
            optimizer.step()
            schedule.step()
        print(f"{'full' if context else 'scalars'} epoch {epoch + 1}/{epochs} holdout {score(model, holdout, device)}", flush=True)
    return model


@torch.no_grad()
def predict(model, data, device, action=None):
    model.eval()
    logits = []
    for batch in batches(data, 8192, False, device):
        logits.append(model(batch, None if action is None else torch.full_like(batch["a"], action)).cpu())
    return torch.cat(logits)


def score(model, data, device):
    logits = predict(model, data, device)
    error = expected(logits) - data["place"]
    return {"crossEntropy": round(nn.functional.cross_entropy(logits, data["place"] - 1).item(), 4),
            "rmse": round(error.pow(2).mean().sqrt().item(), 4)}


def stage_baseline(train, holdout):
    stage = lambda data: (data["s"][:, 0] * 35).round().long().clamp(0, 40)
    counts = torch.ones(41, PLACES)
    counts.index_put_((stage(train), train["place"] - 1), torch.ones(len(train["a"])), accumulate=True)
    logits = (counts / counts.sum(1, keepdim=True)).log()[stage(holdout)]
    error = expected(logits) - holdout["place"]
    return {"crossEntropy": round(nn.functional.cross_entropy(logits, holdout["place"] - 1).item(), 4),
            "rmse": round(error.pow(2).mean().sqrt().item(), 4)}


def greedy_policy_value(model, data, device, margin):
    """Self-normalized importance estimate of following the model's intent choice at one eligible decision."""
    eligible = data["e"] == 1
    subset = {key: value[eligible] for key, value in data.items()}
    predictions = torch.stack([expected(predict(model, subset, device, action)) for action in range(INTENTS)], 1)
    legal = torch.ones_like(predictions, dtype=torch.bool)
    legal[:, 2] = subset["s"][:, 18] == 1
    legal[:, 3] = subset["s"][:, 19] == 1
    adjusted = predictions.masked_fill(~legal, float("inf"))
    adjusted[:, 1:] += margin
    choice = adjusted.argmin(1)
    explore = 1 - (subset["a"] == 0).float().mean().item() if (subset["x"] == 1).any() else 0
    alternatives = legal[:, 1:].sum(1).clamp(min=1)
    propensity = torch.where(subset["a"] == 0, torch.full((len(choice),), 1 - explore), explore / alternatives)
    weight = (choice == subset["a"]).float() / propensity
    place = subset["place"].float()
    games = subset["game"]
    unique = games.unique()
    index = {seed.item(): position for position, seed in enumerate(unique)}
    group = torch.tensor([index[seed.item()] for seed in games])
    numerator = torch.zeros(len(unique)).index_add_(0, group, weight * place)
    denominator = torch.zeros(len(unique)).index_add_(0, group, weight)
    behavior = torch.zeros(len(unique)).index_add_(0, group, place)
    size = torch.zeros(len(unique)).index_add_(0, group, torch.ones(len(place)))
    rng = np.random.default_rng(7)
    draws = []
    for _ in range(2000):
        sample = rng.integers(0, len(unique), len(unique))
        draws.append((numerator[sample].sum() / denominator[sample].sum() - behavior[sample].sum() / size[sample].sum()).item())
    draws.sort()
    return {"eligibleDecisions": int(eligible.sum()), "exploration": round(explore, 4),
            "changedFraction": round((choice != 0).float().mean().item(), 4),
            "choiceShares": [round((choice == action).float().mean().item(), 4) for action in range(INTENTS)],
            "meanPredictedGain": round((predictions[:, 0] - predictions.gather(1, choice[:, None])[:, 0]).mean().item(), 4),
            "estimatedPlacementChange": round((numerator.sum() / denominator.sum() - behavior.sum() / size.sum()).item(), 4),
            "interval95": [round(draws[50], 4), round(draws[1949], 4)]}


def export(model, margin, header, scalars, holdout, device, target):
    layer = lambda module: {"w": module.weight.detach().cpu().tolist(), "b": module.bias.detach().cpu().tolist()}
    fixtures = []
    picks = [index for index in range(0, len(holdout["a"]), max(1, len(holdout["a"]) // 6))][:6]
    for index in picks:
        one = {key: value[index:index + 1] for key, value in holdout.items()}
        count, shop_count, rivals = int(one["um"]), int(one["shn"]), int(one["rm"])
        intent = int(one["a"])
        fixtures.append({"state": {"s": one["s"][0].tolist(), "u": [[int(row[0])] + row[1:].tolist() for row in one["u"][0][:count]],
                                   "sh": one["sh"][0][:shop_count].tolist(), "r": one["r"][0][:rivals].tolist()},
                         "intent": intent, "expected": expected(predict(model, one, device)).item()})
    target.write_text(json.dumps({
        "version": 2, "kind": "placement-value", "margin": margin, "vocabulary": header["vocabulary"],
        "scalarWidth": scalars, "unitWidth": 11, "rivalWidth": 7,
        "embedding": model.embedding.weight.detach().cpu().tolist(), "unit": layer(model.unit), "rival": layer(model.rival),
        "trunk": [layer(module) for module in model.trunk if isinstance(module, nn.Linear)], "fixtures": fixtures}))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--epochs", type=int, default=10)
    parser.add_argument("--keep-ineligible", type=float, default=.3)
    parser.add_argument("--margin", type=float, default=.1)
    parser.add_argument("--max-shards", type=int, default=0)
    parser.add_argument("--name", default="value-model")
    args = parser.parse_args()
    files = sorted((OUTPUT / "corpus").glob("*.jsonl.gz"), key=lambda path: int(path.name.split(".")[0]))
    if args.max_shards:
        files = files[:args.max_shards]
    if len(files) < 10:
        raise SystemExit("Collect at least ten shards first.")
    cut = len(files) - max(1, len(files) // 10)
    rng = random.Random(11)
    train, header = load(files[:cut], args.keep_ineligible, rng)
    holdout, _ = load(files[cut:], 1, rng)
    device = "mps" if torch.backends.mps.is_available() else "cpu"
    print(f"{len(train['a'])} training and {len(holdout['a'])} held-out states from {cut} and {len(files) - cut} shards on {device}.", flush=True)
    model = fit(train, holdout, header["vocabulary"], True, args.epochs, device, 3)
    scalars = fit(train, holdout, header["vocabulary"], False, args.epochs, device, 3)
    eligible = {key: value[holdout["e"] == 1] for key, value in holdout.items()}
    report = {
        "shards": {"train": cut, "holdout": len(files) - cut, "firstHoldout": files[cut].name},
        "states": {"train": len(train["a"]), "holdout": len(holdout["a"])},
        "holdout": {"stageOnly": stage_baseline(train, holdout), "scalarsOnly": score(scalars, holdout, device),
                    "full": score(model, holdout, device)},
        "holdoutEligible": {"stageOnly": stage_baseline(train, eligible), "scalarsOnly": score(scalars, eligible, device),
                            "full": score(model, eligible, device)},
        "greedyIntent": {str(margin): greedy_policy_value(model, holdout, device, margin) for margin in (0, .1, .2, .4)},
        "margin": args.margin,
    }
    export(model.cpu(), args.margin, header, train["s"].shape[1], holdout, "cpu", OUTPUT / f"{args.name}.json")
    (OUTPUT / f"{args.name}-report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
