"""Compare the native Node and Python game APIs to the recorded initial state."""
import gzip
import json
import os
from pathlib import Path
import subprocess
import sys

crate = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(crate / "cabi"))
from pac_sim import GameHandle, run_game

with gzip.open(next(iter(sorted((crate / "game-parity/data/logs").glob("*.gz"))))) as f:
    header = json.loads(f.readline())
ready = header["ready"]
expected = ready["state"]
seats = [
    {k: p[k] for k in ("id", "name", "avatar", "elo", "rank", "role", "isBot")}
    for p in expected["players"].values()
]
config = {"seed": header["seed"], "seats": seats, "seasonalDeerling": "DEERLING_AUTUMN",
          "matterSeed": 0, "matterNextId": 0}
with GameHandle(config) as game:
    assert game.snapshot() == expected
    assert game.status()["rng"] == ready["rng"]
    assert game.status()["uuid"] == ready["uuid"]
    assert game.step(["H", ready["hash"], ready["rng"], ready["uuid"]]) is None
    assert game.step(["T", 125]) is None
    updated = game.step({"t": "snapshot", "label": "after"})
    assert updated["state"]["time"] == 125
try:
    game.snapshot()
except ValueError:
    pass
else:
    raise AssertionError("closed handle accepted")
steps = [{"t": "snapshot", "label": "init"}, ["T", 125], {"t": "snapshot", "label": "after"}]
assert run_game(config, steps) == [expected, updated]
footer = {"end": True, "incomplete": True, "events": 0, "hash": ready["hash"],
          "placements": [[s["id"], s["rank"], True, 100] for s in seats],
          "uuid": ready["uuid"], "rng": ready["rng"]}
log = "\n".join(map(json.dumps, [header, footer]))
assert run_game(config, log) == [expected]
# Live policies and commands both consume the same stream. UUIDs used by external
# constructors must remain ahead of the models subsequently created in the room.
with GameHandle(config) as policy:
    before = policy.status()
    external_draws = [policy.random(), policy.random()]
    policy.step({"t": "rng", "n": 3})
    external_draws.append(policy.random())
    assert policy.status()["rng"] == before["rng"] + 6
    assert policy.next_uuid() == "u%05d" % (before["uuid"] + 1)
    policy.sync_uuid(before["uuid"] + 8)
    for invalid in [before["uuid"], -1, 1.5, 2**32]:
        try:
            policy.sync_uuid(invalid)
        except ValueError:
            pass
        else:
            raise AssertionError("invalid UUID counter accepted")
    commands = [{"t":"cmd", "cmd":"OnBuyPokemonCommand", "player":seat["id"], "payload":{"index":0}} for seat in seats]
    for cmd in commands:
        policy.step(cmd)
    view = policy.policy_observation()
    canonical = policy.snapshot()
    assert policy.policy_state() == view["state"] == canonical["state"]
    assert policy.next_timer_delay() is None or policy.next_timer_delay() >= 0
    assert list(view["players"]) == list(canonical["players"])
    assert policy.status()["uuid"] > before["uuid"] + 8
    for seat_id, player in view["players"].items():
        assert policy.policy_observation(seat_id) == {"state": view["state"], "players": {seat_id:player}}
        for unit_id, unit in player["board"].items():
            source = canonical["players"][seat_id]["board"][unit_id]
            assert {k:unit[k] for k in source} == source
            assert set(unit)-set(source) == {"final","canBePlaced","canBeCloned","canEat","hasEvolution","doesCountForTeamSize"}
    assert sum(len(p["board"]) for p in view["players"].values()) >= len(seats)
    try:
        policy.policy_observation("missing")
    except ValueError:
        pass
    else:
        raise AssertionError("unknown player accepted")
test = r"""
const fs = require("node:fs"), assert = require("node:assert/strict")
const {GameHandle, runGame} = require(process.argv[1])
const {config, expected, steps, updated, log} = JSON.parse(fs.readFileSync(0, "utf8"))
const h = new GameHandle(JSON.stringify(config))
assert.deepEqual(JSON.parse(h.snapshot()), expected)
assert.equal(h.step(JSON.stringify(steps[1])), null)
assert.deepEqual(JSON.parse(h.step(JSON.stringify(steps[2]))), updated)
assert.deepEqual(JSON.parse(runGame(JSON.stringify(config),steps.map(s=>JSON.stringify(s)).join("\n"))), [expected,updated])
assert.deepEqual(JSON.parse(runGame(JSON.stringify(config),log)), [expected])
"""
subprocess.run(["node", "-e", test, os.getenv("PAC_SIM_NODE", str(crate / "node/pac_sim.node"))], check=True, input=json.dumps(
    dict(config=config, expected=expected, updated=updated, steps=steps, log=log)).encode())
upstream = crate.parent / ".full-upstream"
checker = os.getenv("PAC_POLICY_BINDINGS_JS")
command = (["node", checker] if checker else [
    str(upstream / "node_modules/.bin/tsx"), "--tsconfig", str(crate.parent / "tsconfig.full.json"),
    str(crate / "game-parity/room/policy-bindings.ts")
])
subprocess.run(command, check=True, input=json.dumps(
    dict(config=config, ready=ready, commands=commands, externalDraws=external_draws, expectedView=view)).encode())
print("Node and Python whole-game snapshots, recorded inputs, checkpoints and lifecycle agree")
