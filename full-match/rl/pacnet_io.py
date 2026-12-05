#!/usr/bin/env python3
"""Convert between `.pacnet` (Rust inference) and the `.pt` checkpoints bc_train.py reads and writes.

    python3 full-match/rl/pacnet_io.py to-pt s2_v2.pacnet s2_v2.pt        # warm start for bc_train.py --init-checkpoint
    python3 full-match/rl/pacnet_io.py to-pacnet bc_model.pt bc_model.pacnet
    python3 full-match/rl/pacnet_io.py config s2_v2.pacnet                # d_model / n_heads / n_layers for bc_train flags
    python3 full-match/rl/pacnet_io.py upgrade-v7 s2_v2.pacnet s2_v2_v7.pacnet  # 31-trait (6.11.2) inputs -> 32 traits (v7 STELLAR)
"""
from __future__ import annotations

import json
import struct
import sys
from pathlib import Path

import numpy as np
import torch

sys.path.insert(0, str(Path(__file__).resolve().parent))
from entity_model import EntityPolicy, ModelConfig, export_pacnet  # noqa: E402


def read_pacnet(path) -> tuple[dict, dict]:
    raw = Path(path).read_bytes()
    if raw[:8] != b"PACNET01":
        raise ValueError(f"{path} is not a PACNET01 file")
    (hlen,) = struct.unpack("<I", raw[8:12])
    header = json.loads(raw[12 : 12 + hlen])
    body = np.frombuffer(raw, dtype="<f4", offset=12 + hlen)
    state = {}
    for t in header["tensors"]:
        arr = body[t["offset"] : t["offset"] + t["len"]].reshape(t["shape"])
        state[t["name"]] = torch.from_numpy(arr.copy())
    return header["config"], state


def import_pacnet(path) -> EntityPolicy:
    cfg, state = read_pacnet(path)
    model = EntityPolicy(ModelConfig.from_dict(cfg))
    model.load_state_dict(state)
    return model


V6_TRAITS, V7_TRAITS = 31, 32


def v6_inserts():
    """(index in the 6.11.2 input, zero columns to insert) for global_enc.0 and entity_in.0.

    Mirrors sim-rs/src/training/rich.rs v6_global_inserts / v6_unit_inserts. The global input is
    18 core numbers followed by the rich global block, whose own-trait block (traits x 6) starts at
    18 + 10 + 22 and is followed by the next-opponent block (traits x 2). Unit rows carry the type
    one-hot at 23..23 + traits.
    """
    extra = V7_TRAITS - V6_TRAITS
    own_end = 18 + 18 + 10 + 22 + V6_TRAITS * 6
    return {
        "global_enc.0.weight": [(own_end, extra * 6), (own_end + V6_TRAITS * 2, extra * 2)],
        "entity_in.0.weight": [(23 + V6_TRAITS, extra)],
    }


def upgrade_v7(src, dst) -> None:
    cfg, state = read_pacnet(src)
    v6_global = 18 + 18 + 10 + 22 + V6_TRAITS * 8 + 7 * 8
    v6_entity = 30 + V6_TRAITS + 30
    if cfg["global_dim"] != v6_global or cfg["entity_dim"] != v6_entity:
        raise SystemExit(f"{src}: global_dim {cfg['global_dim']} / entity_dim {cfg['entity_dim']} is not the 6.11.2 layout")
    for name, inserts in v6_inserts().items():
        w = state[name]
        parts, prev = [], 0
        for at, n in inserts:
            parts += [w[:, prev:at], torch.zeros(w.shape[0], n, dtype=w.dtype)]
            prev = at
        parts.append(w[:, prev:])
        state[name] = torch.cat(parts, dim=1)
    extra = V7_TRAITS - V6_TRAITS
    cfg = dict(cfg, global_dim=cfg["global_dim"] + extra * 8, entity_dim=cfg["entity_dim"] + extra)
    model = EntityPolicy(ModelConfig.from_dict(cfg))
    model.load_state_dict(state)
    export_pacnet(model, dst)


def main() -> None:
    cmd, *rest = sys.argv[1:]
    if cmd == "to-pt":
        model = import_pacnet(rest[0])
        torch.save({"config": model.cfg.to_dict(), "model_state": model.state_dict()}, rest[1])
    elif cmd == "to-pacnet":
        ckpt = torch.load(rest[0], map_location="cpu", weights_only=False)
        model = EntityPolicy(ModelConfig.from_dict(ckpt["config"]))
        model.load_state_dict(ckpt["model_state"])
        export_pacnet(model, rest[1])
    elif cmd == "upgrade-v7":
        upgrade_v7(rest[0], rest[1])
    elif cmd == "config":
        print(json.dumps(read_pacnet(rest[0])[0]))
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main()
