"""The scripted baseline that new experiments play against and learn from."""
from hashlib import sha256
import json
from pathlib import Path

BENCHMARK = Path(__file__).resolve().parent / "benchmark"


def baseline():
    """Path of the adopted baseline policy, checked against its registered hash."""
    registry = json.loads((BENCHMARK / "baseline.json").read_text())
    path = BENCHMARK / registry["baseline"]
    if sha256(path.read_bytes()).hexdigest() != registry["baselineSha256"]:
        raise ValueError("The adopted baseline policy changed since it was confirmed.")
    return path
