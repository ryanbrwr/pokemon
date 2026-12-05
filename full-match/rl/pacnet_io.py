#!/usr/bin/env python3
"""Convert between `.pacnet` (Rust inference) and the `.pt` checkpoints bc_train.py reads and writes.

    python3 full-match/rl/pacnet_io.py to-pt s2_v2.pacnet s2_v2.pt        # warm start for bc_train.py --init-checkpoint
    python3 full-match/rl/pacnet_io.py to-pacnet bc_model.pt bc_model.pacnet
    python3 full-match/rl/pacnet_io.py config s2_v2.pacnet                # d_model / n_heads / n_layers for bc_train flags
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
    elif cmd == "config":
        print(json.dumps(read_pacnet(rest[0])[0]))
    else:
        raise SystemExit(__doc__)


if __name__ == "__main__":
    main()
