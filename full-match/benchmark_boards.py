"""Read archived training boards and locate their original game art."""

from functools import lru_cache
import json
import re

from benchmark_data import _Artifacts


def assets(root):
    return root / ".full-upstream/app/public/src/assets"


@lru_cache(maxsize=1)
def _pokemon_indices(root):
    source = (root / ".full-upstream/app/types/enum/Pokemon.ts").read_text(encoding="utf-8")
    mapping = source.split("export const PkmIndex:", 1)[1].split("\n}", 1)[0]
    return dict(re.findall(r'\[Pkm\.([A-Z0-9_]+)\]: "([0-9-]+)"', mapping))


@lru_cache(maxsize=256)
def _sprite(root, index, shiny):
    try:
        atlas = json.loads((assets(root) / "pokemons" / f"{index}.json").read_bytes())
    except (OSError, ValueError):
        return None
    palette = "Shiny" if shiny else "Normal"
    for pose in ("Idle", "Walk"):
        for texture in atlas["textures"]:
            for frame in texture["frames"]:
                if not frame["rotated"] and frame["filename"] == f"{palette}/{pose}/Anim/0/0000":
                    return {
                        "src": "/board-art/pokemon/" + texture["image"],
                        "sheet": texture["size"],
                        "frame": frame["frame"],
                    }
    return None


def _unit(root, unit):
    name = unit["name"]
    index = _pokemon_indices(root).get(name, "0000")
    shiny = unit.get("values", {}).get("shiny", False)
    portrait = index.replace("-", "/")
    if re.fullmatch(r"067[0]-000[1-4]|0669-000[1-4]", index):
        portrait = index.split("-")[0]
    return {
        "name": name, "x": unit["x"], "y": unit["y"],
        "stars": unit["stars"], "items": unit.get("items", []),
        "sprite": _sprite(root, index, shiny),
        "portrait": f"/board-art/portrait/{portrait}/Normal.png",
    }


def training_boards(root, wave):
    directory = root / ".full-build/distributed-rl" / f"wave-{wave}"
    archive, _ = _Artifacts().json(directory / "training-boards.json")
    best_per_game = []
    for match in archive.get("matches", []):
        learners = [board for board in match["finalBoards"] if board["policy"] == "learner"]
        if learners:
            best_per_game.append((min(learners, key=lambda board: board["place"]), match["seed"]))
    best_per_game.sort(key=lambda entry: entry[0]["place"])
    boards = []
    for board, seed in best_per_game[:6]:
        side = board["side"]
        boards.append({
            "seed": seed, "place": board["place"], "stage": board["stage"], "level": side["level"],
            "units": [_unit(root, unit) for unit in side["units"]],
            "items": side.get("items", []),
        })
    return {"replayed": archive.get("replayed", False), "boards": boards}


def art_file(root, path):
    base = assets(root)
    if match := re.fullmatch(r"/board-art/pokemon/([0-9][0-9_-]*\.png)", path):
        return base / "pokemons" / match[1]
    if match := re.fullmatch(r"/board-art/portrait/((?:[0-9]{4}/)+Normal\.png)", path):
        return base / "portraits" / match[1]
    if match := re.fullmatch(r"/board-art/item/([A-Z0-9_]+\.png)", path):
        return base / "item{tps}" / match[1]
    return None
