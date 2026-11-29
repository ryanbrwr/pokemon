"""Weights & Biases runs for every experiment. Records offline until `wandb login` has been run, then uploads."""
import os
from pathlib import Path
import subprocess

import wandb

ROOT = Path(__file__).resolve().parents[2]
PROJECT = "pokemon-auto-chess"
FOLDER = ROOT / ".full-build/wandb"


def logged_in():
    """True once `wandb login` has stored a key for the tracker host this client uses."""
    if os.environ.get("WANDB_API_KEY"):
        return True
    try:
        return bool(wandb.login(prompt=False))
    except Exception:
        return False


def code_version():
    try:
        return subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT, capture_output=True, text=True).stdout.strip() or "uncommitted"
    except OSError:
        return "unknown"


def start(name, job_type, config=None, group=None, tags=(), concurrent=False):
    """Open a run. `group` ties related runs together in the UI. `concurrent` keeps earlier runs open alongside it."""
    FOLDER.mkdir(parents=True, exist_ok=True)
    return wandb.init(project=PROJECT, name=name, job_type=job_type, group=group, tags=list(tags), dir=str(FOLDER),
                      config={"code": code_version(), **(config or {})}, mode="online" if logged_in() else "offline",
                      reinit="create_new" if concurrent else "finish_previous")


def table(columns, rows):
    return wandb.Table(columns=list(columns), data=[list(row) for row in rows])


def bar(run, key, columns, rows, label, value, title):
    run.log({key: wandb.plot.bar(table(columns, rows), label, value, title=title)})


def final(run, values):
    """End-of-run numbers. Logged as one history point so every run gets a comparable chart, not an empty panel;
    anything that is not a number goes to the summary only."""
    numbers = {key: float(value) for key, value in values.items() if isinstance(value, (int, float)) and not isinstance(value, bool)}
    if numbers:
        run.log(numbers)
    run.summary.update({key: value for key, value in values.items() if key not in numbers and value is not None})
