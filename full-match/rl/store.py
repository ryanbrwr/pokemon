"""One Parquet file per experiment arm, queried together with DuckDB.

  from rl import store
  store.query("select experiment, arm, avg(score) from games group by all order by 1, 2")
"""
from pathlib import Path

import duckdb
import pandas as pd

ROOT = Path(__file__).resolve().parents[2]
FOLDER = ROOT / ".full-build/results"


def write_games(experiment, arm, games, challenger="challenger", rival="incumbent", **extra):
    """One row per game: who finished where, and the challenger's share of placement pairs won."""
    rows = []
    for index, game in enumerate(games):
        order = game["order"]
        places = [place + 1 for place, seat in enumerate(order) if seat == challenger]
        wins = sum(order[position + 1:].count(rival) for position, seat in enumerate(order) if seat == challenger)
        rows.append({"experiment": experiment, "arm": arm, "seed": game["seed"], "game": index, "order": order,
                     "challenger_places": places, "mean_place": sum(places) / max(1, len(places)),
                     "score": wins / max(1, len(places) * order.count(rival)), **extra})
    target = FOLDER / "games" / f"{experiment}--{arm}.parquet"
    target.parent.mkdir(parents=True, exist_ok=True)
    pd.DataFrame(rows).to_parquet(target, index=False)
    return target


def write_rows(table, name, rows):
    target = FOLDER / table / f"{name}.parquet"
    target.parent.mkdir(parents=True, exist_ok=True)
    pd.DataFrame(rows).to_parquet(target, index=False)
    return target


def query(sql):
    """Tables are the folders under .full-build/results: games, epochs, decisions, waves, speed."""
    connection = duckdb.connect()
    for folder in FOLDER.iterdir() if FOLDER.is_dir() else []:
        if any(folder.glob("*.parquet")):
            connection.execute(f"create view {folder.name} as select * from read_parquet('{folder}/*.parquet', union_by_name=true)")
    return connection.execute(sql).df()
