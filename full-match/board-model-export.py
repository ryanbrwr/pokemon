#!/usr/bin/env python3
"""Turn a fitted board model (board-model.py, without attention) into the compact file the simulator reads."""
import json
from pathlib import Path
import sys

import numpy as np

source, target = Path(sys.argv[1]), Path(sys.argv[2])
model = json.loads(source.read_text())
weights = {key: np.array(value, np.float64) for key, value in model["weights"].items()}
if model["arguments"]["no_attention"] is not True:
    raise SystemExit("The simulator reads the model without attention.")
# A unit's name embedding and the projection of its fixed stats and types are both per name, so they fold into one row.
unit = weights["name.weight"] + weights["table"] @ weights["static.weight"].T + weights["static.bias"]
unit[0] = 0
layers = model["arguments"]["layers"]
compact = {"source": str(source.parent.name), "width": model["arguments"]["width"], "scale": model["scale"],
           "names": model["names"], "items": model["items"], "types": model["types"],
           "unit": unit, "star": weights["star.weight"], "place": weights["place.weight"], "item": weights["item.weight"],
           "stage": weights["stage.weight"], "traits": [weights["traits.weight"], weights["traits.bias"]],
           "body": [[weights[f"body.{2 * index}.weight"], weights[f"body.{2 * index}.bias"]] for index in range(layers)],
           "head": [[weights["head.0.weight"], weights["head.0.bias"]], [weights["head.2.weight"], weights["head.2.bias"]]]}
rounded = lambda value: np.round(value, 4).tolist() if isinstance(value, np.ndarray) else [rounded(part) for part in value] if isinstance(value, list) else value
target.write_text(json.dumps({key: rounded(value) for key, value in compact.items()}, separators=(",", ":")))
print(target, target.stat().st_size >> 10, "KB")
