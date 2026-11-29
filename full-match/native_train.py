"""Launch the native offline trainer from a historical Python command name."""
import os
from pathlib import Path
import shutil
import sys


def launch(command):
    if os.environ.get("PAC_TRAIN_REFERENCE") == "1":
        return
    root = Path(__file__).resolve().parents[1]
    binary = Path(os.environ.get("PAC_TRAIN_BIN", root / "sim-rs/target/release/pac-train"))
    if binary.is_file():
        os.execv(binary, [str(binary), command, *sys.argv[1:]])
    cargo = shutil.which("cargo") or str(Path.home() / ".cargo/bin/cargo")
    os.execv(cargo, [cargo, "run", "--quiet", "--release", "--manifest-path",
                     str(root / "sim-rs/Cargo.toml"), "--bin", "pac-train",
                     "--", command, *sys.argv[1:]])
