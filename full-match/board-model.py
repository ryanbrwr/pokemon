#!/usr/bin/env python3
"""Fit a board model on board-context measurements and compare it with an additive table on held-out games.

The model scores a whole fielded board at a stage. The predicted effect of an edit is the score of the edited board minus
the score of the board it came from, so the same unit or item can be worth different amounts on different boards.
Runs on a Boat worker (see boat-board-model.py). Inputs: context.jsonl.gz and pokemons-data.csv in the working folder.
"""
import argparse
import csv
import gzip
import json
import math
from time import monotonic

import numpy as np
import torch
from torch import nn

SLOTS, ITEMS = 12, 4
STATS = ("HP", "Attack", "Speed", "Defense", "Special Defense", "Attack Range", "Max PP")


def catalog():
    rows = list(csv.DictReader(open("pokemons-data.csv")))
    types = sorted({row[f"Type {index}"] for row in rows for index in range(1, 5)} - {""})
    units = {}
    for row in rows:
        stats = [math.log1p(float(row[key] or 0)) for key in STATS]
        units[row["Name"]] = {"types": [types.index(row[f"Type {index}"]) for index in range(1, 5) if row[f"Type {index}"]],
                              "stats": stats, "family": row["Family"]}
    return units, types


def edited(board, edits):
    board = [list(unit) for unit in board]
    for edit in edits:
        unit = board[edit[1]]
        if edit[0] == "i":
            unit.append(edit[2])
        elif edit[0] == "s":
            board[edit[1]] = list(edit[2:])
        else:
            unit[:4] = [edit[2], edit[3], edit[4], edit[5]]
    return board


def load(units, types):
    """Every evaluated board becomes one row: its tokens, the board it was edited from, and the measured change."""
    names = {name: index + 1 for index, name in enumerate(sorted(units))}
    items = {}
    boards, parents, labels, halves, kinds, seeds, features, groups = [], [], [], [], [], [], [], []
    with gzip.open("context.jsonl.gz", "rt") as source:
        for line in source:
            record = json.loads(line)
            if len(record["board"]) > SLOTS or any(unit[0] not in names for unit in record["board"]):
                continue
            parent = len(boards)

            def add(board, change, kind, edits=(), group=-1):
                boards.append((record["stage"], board))
                parents.append(parent)
                labels.append((change[0] + change[1]) / 2)
                halves.append(change[:2])
                kinds.append(kind)
                seeds.append(record["seed"])
                features.append([(edit, record["board"][edit[1]][0]) for edit in edits])
                groups.append(group)

            add(record["board"], record["base"], 0)
            for row in record["rows"]:
                edits = row[0]
                if any(edit[0] != "i" and edit[2] not in names for edit in edits):
                    continue
                group = len(boards)
                if len(edits) == 1:
                    add(edited(record["board"], edits), row[1], 4 if edits[0][0] == "s" else 1, edits)
                else:
                    add(edited(record["board"], edits[:1]), row[1], 2, edits[:1], group)
                    add(edited(record["board"], edits[1:]), row[2], 2, edits[1:], group)
                    add(edited(record["board"], edits), row[3], 3, edits, group)
    count = len(boards)
    name = np.zeros((count, SLOTS), np.int64)
    star = np.zeros((count, SLOTS), np.int64)
    place = np.zeros((count, SLOTS), np.int64)
    held = np.zeros((count, SLOTS, ITEMS), np.int64)
    stage = np.zeros(count, np.int64)
    traits = np.zeros((count, len(types)), np.float32)
    for row, (level, board) in enumerate(boards):
        stage[row] = min(level, 39)
        families = set()
        for slot, unit in enumerate(board):
            name[row, slot] = names[unit[0]]
            star[row, slot] = min(int(unit[1]), 4)
            place[row, slot] = 1 + int(unit[2]) + 8 * (int(unit[3]) - 1)
            for index, item in enumerate(unit[4:4 + ITEMS]):
                held[row, slot, index] = items.setdefault(item, len(items) + 1)
            for kind in units[unit[0]]["types"]:
                if (kind, units[unit[0]]["family"]) not in families:
                    families.add((kind, units[unit[0]]["family"]))
                    traits[row, kind] += 1
    data = {"name": name, "star": star, "place": place, "held": held, "stage": stage, "traits": traits,
            "parent": np.array(parents), "label": np.array(labels, np.float32), "halves": np.array(halves, np.float32),
            "kind": np.array(kinds), "seed": np.array(seeds), "group": np.array(groups)}
    return data, names, items, features


class BoardModel(nn.Module):
    def __init__(self, names, items, types, static, width, layers, attention):
        super().__init__()
        self.name = nn.Embedding(names + 1, width, padding_idx=0)
        self.star = nn.Embedding(5, width)
        self.place = nn.Embedding(33, width)
        self.item = nn.Embedding(items + 1, width, padding_idx=0)
        self.static = nn.Linear(static.shape[1], width)
        self.register_buffer("table", static)
        self.stage = nn.Embedding(40, width)
        self.traits = nn.Linear(types, width)
        self.attention = attention
        if attention:
            layer = nn.TransformerEncoderLayer(width, 4, 2 * width, dropout=0.0, batch_first=True, norm_first=True)
            self.body = nn.TransformerEncoder(layer, layers, enable_nested_tensor=False)
        else:
            self.body = nn.Sequential(*[part for _ in range(layers) for part in (nn.Linear(width, width), nn.GELU())])
        self.head = nn.Sequential(nn.Linear(2 * width, 2 * width), nn.GELU(), nn.Linear(2 * width, 1))

    def forward(self, name, star, place, held, stage, traits):
        tokens = self.name(name) + self.star(star) + self.place(place) + self.item(held).sum(2) + self.static(self.table[name])
        context = self.stage(stage) + self.traits(traits)
        empty = name == 0
        if self.attention:
            tokens = torch.cat([context[:, None], tokens], 1)
            mask = torch.cat([torch.zeros_like(empty[:, :1]), empty], 1)
            tokens = self.body(tokens, src_key_padding_mask=mask)
            context, tokens = tokens[:, 0], tokens[:, 1:]
        else:
            tokens = self.body(tokens + context[:, None])
        keep = (~empty).float()[..., None]
        pooled = (tokens * keep).sum(1) / keep.sum(1).clamp(min=1)
        return self.head(torch.cat([pooled, context], 1)).squeeze(1)


def correlation(a, b):
    return float(np.corrcoef(a, b)[0, 1]) if len(a) > 2 and np.std(a) > 0 and np.std(b) > 0 else 0.0


def table_fit(features, data, names, items, train, ridge=20.0):
    """The additive table: one value per unit and per item, fitted on the same rows the network sees."""
    size = len(names) + 1 + len(items) + 1
    offset = len(names) + 1

    def vector(row):
        entries = {}
        for edit, outgoing in features[row]:
            if edit[0] == "i":
                entries[offset + items[edit[2]]] = entries.get(offset + items[edit[2]], 0) + 1
            else:
                entries[names[edit[2]]] = entries.get(names[edit[2]], 0) + 1
                entries[names[outgoing]] = entries.get(names[outgoing], 0) - 1
        return entries

    gram, moment = np.zeros((size, size)), np.zeros(size)
    for row in np.flatnonzero(train & (data["kind"] > 0)):
        entries = vector(row)
        keys, values = list(entries), np.array(list(entries.values()), float)
        gram[np.ix_(keys, keys)] += np.outer(values, values)
        moment[keys] += values * data["label"][row]
    weights = np.linalg.solve(gram + ridge * np.eye(size), moment)
    prediction = np.zeros(len(features), np.float32)
    for row in np.flatnonzero(data["kind"] > 0):
        prediction[row] = sum(weights[key] * value for key, value in vector(row).items())
    return prediction


def report(data, test, predictions):
    """Held-out accuracy, the noise ceiling, how well each predictor chooses an edit, and how well it sees interactions."""
    label, halves, kind, parent, group = (data[key] for key in ("label", "halves", "kind", "parent", "group"))
    edits = test & (kind > 0)
    half = correlation(halves[edits, 0], halves[edits, 1])
    out = {"heldOutEdits": int(edits.sum()), "labelSd": float(label[edits].std()),
           "halfCorrelation": half, "ceilingCorrelation": math.sqrt(max(0.0, 2 * half / (1 + half))), "predictors": {}}
    rows = np.flatnonzero(edits)
    order = rows[np.argsort(parent[rows], kind="stable")]
    starts = np.flatnonzero(np.r_[True, parent[order][1:] != parent[order][:-1]])
    sets = [order[a:b] for a, b in zip(starts, np.r_[starts[1:], len(order)]) if b - a >= 4]
    # Interaction of a pair: the joint effect minus the two single effects, measured independently in each half.
    joint = np.flatnonzero(test & (kind == 3))
    measured = label[joint] - label[joint - 1] - label[joint - 2]
    first = halves[joint, 0] - halves[joint - 1, 0] - halves[joint - 2, 0]
    second = halves[joint, 1] - halves[joint - 1, 1] - halves[joint - 2, 1]
    out["interaction"] = {"pairs": int(len(joint)), "sd": float(measured.std()), "halfCorrelation": correlation(first, second),
                          "singleEffectSd": float(label[test & (kind == 2)].std())}
    for title, prediction in predictions.items():
        picked = [label[group_rows[np.argmax(prediction[group_rows])]] for group_rows in sets]
        out["predictors"][title] = {
            "correlation": correlation(prediction[edits], label[edits]),
            "mse": float(((prediction[edits] - label[edits]) ** 2).mean()),
            "correlationByKind": {name: correlation(prediction[test & (kind == code)], label[test & (kind == code)])
                                  for name, code in (("single", 1), ("pairMember", 2), ("pairJoint", 3), ("swap", 4))},
            "pickedEditGain": float(np.mean(picked)),
            "interactionCorrelation": correlation(prediction[joint] - prediction[joint - 1] - prediction[joint - 2], measured)}
    swap_rows = np.flatnonzero(test & (kind == 4))
    swap_order = swap_rows[np.argsort(parent[swap_rows], kind="stable")]
    swap_starts = np.flatnonzero(np.r_[True, parent[swap_order][1:] != parent[swap_order][:-1]]) if len(swap_order) else []
    swap_sets = [swap_order[a:b] for a, b in zip(swap_starts, np.r_[swap_starts[1:], len(swap_order)])]
    # Real bench-for-field swaps: what a predictor gains if it makes its favourite swap whenever it predicts a gain.
    out["swaps"] = {"rows": int(len(swap_rows)), "boards": len(swap_sets), "meanSwap": float(label[swap_rows].mean()) if len(swap_rows) else 0,
                    "shareHelpful": float((label[swap_rows] > 0).mean()) if len(swap_rows) else 0,
                    "halfCorrelation": correlation(halves[swap_rows, 0], halves[swap_rows, 1]),
                    "bestByOtherHalfGainPerBoard": float(np.mean([max(0, halves[rows_[np.argmax(halves[rows_, 0])], 1])
                                                                   if halves[rows_, 0].max() > 0 else 0 for rows_ in swap_sets])) if swap_sets else 0,
                    "predictors": {}}
    for title, prediction in predictions.items():
        gains = {}
        for margin in (0, 0.5, 1.5, 3):
            taken = [label[rows_[np.argmax(prediction[rows_])]] if prediction[rows_].max() > margin else 0.0 for rows_ in swap_sets]
            gains[str(margin)] = {"gainPerBoard": float(np.mean(taken)) if taken else 0,
                                  "shareOfBoardsSwapped": float(np.mean([prediction[rows_].max() > margin for rows_ in swap_sets])) if swap_sets else 0}
        out["swaps"]["predictors"][title] = {"correlation": correlation(prediction[swap_rows], label[swap_rows]), "byMargin": gains}
    out["choice"] = {"boards": len(sets), "randomEditGain": float(np.mean([label[rows_].mean() for rows_ in sets])),
                     # Chosen on one half of the fights and scored on the other, so luck does not count as skill.
                     "bestByOtherHalfGain": float(np.mean([halves[rows_[np.argmax(halves[rows_, 0])], 1] for rows_ in sets]))}
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--width", type=int, default=96)
    parser.add_argument("--layers", type=int, default=3)
    parser.add_argument("--no-attention", action="store_true")
    parser.add_argument("--minutes", type=float, default=20)
    parser.add_argument("--epochs", type=int, default=30)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--without-swaps", action="store_true", help="Fit without the real swaps, to see how the model transfers to them.")
    args = parser.parse_args()
    torch.manual_seed(args.seed)
    units, types = catalog()
    data, names, items, features = load(units, types)
    static = np.zeros((len(names) + 1, len(STATS) + len(types)), np.float32)
    for name, index in names.items():
        static[index, :len(STATS)] = units[name]["stats"]
        static[index, [len(STATS) + kind for kind in units[name]["types"]]] = 1
    static[1:, :len(STATS)] = (static[1:, :len(STATS)] - static[1:, :len(STATS)].mean(0)) / (static[1:, :len(STATS)].std(0) + 1e-6)
    bucket = data["seed"] % 10
    test, valid, train = bucket == 0, bucket == 1, (bucket > 1) & ~((data["kind"] == 4) & args.without_swaps)
    scale = float(data["label"][train & (data["kind"] > 0)].std())
    tensors = {key: torch.from_numpy(data[key]) for key in ("name", "star", "place", "held", "stage", "traits")}
    label = torch.from_numpy(data["label"]) / scale
    parent = torch.from_numpy(data["parent"])
    model = BoardModel(len(names), len(items), len(types), torch.from_numpy(static), args.width, args.layers, not args.no_attention)
    optimizer = torch.optim.AdamW(model.parameters(), 1e-3, weight_decay=1e-4)
    rows = torch.from_numpy(np.flatnonzero(train))
    steps = args.epochs * math.ceil(len(rows) / 1024)
    schedule = torch.optim.lr_scheduler.OneCycleLR(optimizer, 2e-3, total_steps=steps)
    score = lambda index: model(*(tensors[key][index] for key in ("name", "star", "place", "held", "stage", "traits")))

    def predict(mask):
        model.eval()
        index = torch.from_numpy(np.flatnonzero(mask))
        out = np.zeros(len(mask), np.float32)
        with torch.no_grad():
            for part in index.split(8192):
                out[part.numpy()] = ((score(part) - score(parent[part])) * scale).numpy()
        model.train()
        return out

    started, history, best, state, step = monotonic(), [], -1.0, None, 0
    for epoch in range(args.epochs):
        total = 0.0
        for part in rows[torch.randperm(len(rows))].split(1024):
            value, origin = score(part), score(parent[part])
            edit = (parent[part] != part).float()
            # Edited boards learn the measured change from their own board; base boards learn their own result.
            loss = (edit * (value - origin - label[part]) ** 2 + (1 - edit) * 0.25 * (value - label[part]) ** 2).mean()
            optimizer.zero_grad()
            loss.backward()
            nn.utils.clip_grad_norm_(model.parameters(), 1.0)
            optimizer.step()
            step += 1
            if step < steps:
                schedule.step()
            total += float(loss) * len(part)
        mask = valid & (data["kind"] > 0)
        fit = correlation(predict(mask)[mask], data["label"][mask])
        history.append({"epoch": epoch + 1, "loss": total / len(rows), "validCorrelation": fit, "seconds": round(monotonic() - started)})
        print(json.dumps(history[-1]), flush=True)
        if fit > best:
            best, state = fit, {key: value.clone() for key, value in model.state_dict().items()}
        if monotonic() - started > 60 * args.minutes:
            break
    model.load_state_dict(state)
    predictions = {"network": predict(test), "table": table_fit(features, data, names, items, train),
                   "zero": np.zeros(len(test), np.float32)}
    predictions["tablePlusNetwork"] = (predictions["network"] + predictions["table"]) / 2
    summary = {"arguments": vars(args), "rows": {"train": int(train.sum()), "valid": int(valid.sum()), "test": int(test.sum())},
               "parameters": sum(parameter.numel() for parameter in model.parameters()), "history": history,
               "heldOut": report(data, test, predictions)}
    json.dump(summary, open("board-model-report.json", "w"), indent=1)
    json.dump({"names": names, "items": items, "types": types, "scale": scale, "arguments": vars(args),
               "weights": {key: value.tolist() for key, value in state.items()}}, open("board-model.json", "w"))


if __name__ == "__main__":
    main()
