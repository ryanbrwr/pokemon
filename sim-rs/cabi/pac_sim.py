"""ctypes binding of the Rust combat engine.

Build: sh sim-rs/cabi/build.sh   (produces sim-rs/cabi/libpac_sim_cabi.{dylib,so})

    from pac_sim import run_fights, run_fight
    summaries = run_fights([case_dict, ...], threads=18)

Each case is a FightCase dict (parity/oracle.ts format: id, stage, seed, blue, red, pve?, ghost?,
rule?, tickMs?). Each summary: id, outcome (win/loss/draw from blue's view), weather, seconds,
hpSwing, remaining [blue, red], ticks, roundDamage [blue, red], unsupported [features], trace?,
error?. `unsupported == []` means the fight only used ported logic (bit-exact with upstream).
"""
import ctypes, json, os, sys

_here = os.path.dirname(os.path.abspath(__file__))
_name = "libpac_sim_cabi.dylib" if sys.platform == "darwin" else "libpac_sim_cabi.so"
_lib = ctypes.CDLL(os.environ.get("PAC_SIM_LIB", os.path.join(_here, _name)))
_lib.pac_sim_run_fights.restype = ctypes.c_void_p
_lib.pac_sim_run_fights.argtypes = [ctypes.c_char_p, ctypes.c_uint32, ctypes.c_uint32]
_lib.pac_sim_free.argtypes = [ctypes.c_void_p]


def run_fights(cases, threads=None, with_trace=False):
    threads = threads or os.cpu_count() or 4
    ptr = _lib.pac_sim_run_fights(json.dumps(cases).encode(), threads, 1 if with_trace else 0)
    try:
        out = json.loads(ctypes.string_at(ptr).decode())
    finally:
        _lib.pac_sim_free(ptr)
    if isinstance(out, dict) and "error" in out:
        raise ValueError(out["error"])
    return out


def run_fight(case, with_trace=False):
    return run_fights([case], 1, with_trace)[0]

# Game handles stay on their creating thread. Native strings are released after decoding.
_lib.pac_game_new.argtypes = [ctypes.c_char_p]
_lib.pac_game_step.argtypes = [ctypes.c_uint64, ctypes.c_char_p]
_lib.pac_game_snapshot.argtypes = [ctypes.c_uint64]
_lib.pac_game_policy_state.argtypes = [ctypes.c_uint64]
_lib.pac_game_next_timer_delay.argtypes = [ctypes.c_uint64]
_lib.pac_game_random.argtypes = [ctypes.c_uint64]
_lib.pac_game_next_uuid.argtypes = [ctypes.c_uint64]
_lib.pac_game_sync_uuid.argtypes = [ctypes.c_uint64, ctypes.c_uint32]
_lib.pac_game_policy_observation.argtypes = [ctypes.c_uint64, ctypes.c_char_p]
_lib.pac_game_status.argtypes = [ctypes.c_uint64]
_lib.pac_game_free.argtypes = [ctypes.c_uint64]
_lib.pac_game_free.restype = ctypes.c_uint32
_lib.pac_game_run.argtypes = [ctypes.c_char_p, ctypes.c_char_p]
for _name in ("pac_game_new", "pac_game_step", "pac_game_snapshot", "pac_game_status", "pac_game_run",
              "pac_game_random", "pac_game_next_uuid", "pac_game_sync_uuid", "pac_game_policy_observation",
              "pac_game_policy_state", "pac_game_next_timer_delay"):
    getattr(_lib, _name).restype = ctypes.c_void_p


def _game_result(ptr):
    try:
        value = json.loads(ctypes.string_at(ptr))
    finally:
        _lib.pac_sim_free(ptr)
    if isinstance(value, dict) and "error" in value:
        raise ValueError(value["error"])
    return value


class GameHandle:
    """Step a headless room with recording events or driver Step dictionaries."""

    def __init__(self, config=None):
        self._handle = _game_result(_lib.pac_game_new(json.dumps(config or {}).encode()))["handle"]

    def step(self, event):
        line = event if isinstance(event, str) else json.dumps(event)
        return _game_result(_lib.pac_game_step(self._handle, line.encode()))

    def snapshot(self):
        return _game_result(_lib.pac_game_snapshot(self._handle))

    def random(self):
        return _game_result(_lib.pac_game_random(self._handle))

    def next_uuid(self):
        return _game_result(_lib.pac_game_next_uuid(self._handle))

    def sync_uuid(self, counter):
        if type(counter) is not int or not 0 <= counter <= 0xffffffff:
            raise ValueError("UUID counter must be an unsigned 32-bit integer")
        return _game_result(_lib.pac_game_sync_uuid(self._handle, counter))

    def policy_state(self):
        return _game_result(_lib.pac_game_policy_state(self._handle))

    def next_timer_delay(self):
        return _game_result(_lib.pac_game_next_timer_delay(self._handle))

    def policy_observation(self, player=None):
        return _game_result(_lib.pac_game_policy_observation(self._handle, None if player is None else player.encode()))

    def status(self):
        return _game_result(_lib.pac_game_status(self._handle))

    def close(self):
        handle = getattr(self, "_handle", 0)
        if handle:
            if not _lib.pac_game_free(handle):
                raise RuntimeError("close the game on its creating thread")
            self._handle = 0

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def __del__(self):
        handle = getattr(self, "_handle", 0)
        if handle:
            _lib.pac_game_free(handle)


def run_game(config, log):
    """Replay JSONL text or an iterable of event dictionaries/arrays and return snapshots."""
    if not isinstance(log, str):
        log = "\n".join(json.dumps(event) for event in log)
    return _game_result(_lib.pac_game_run(json.dumps(config or {}).encode(), log.encode()))
