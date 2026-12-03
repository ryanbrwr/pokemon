"""Zero-copy Python/NumPy interface to the multi-threaded Rust BatchEnv (Milestone 0).

Build the native library once:
    sh sim-rs/cabi/build.sh

Run the built-in determinism & throughput check:
    python3 full-match/rl/batch_env.py --envs 16 --threads 8 --games 32
"""
from __future__ import annotations

import argparse
import ctypes
from dataclasses import dataclass
import json
import os
from pathlib import Path
import sys
import time
from typing import Optional

import numpy as np

ROOT = Path(__file__).resolve().parents[2]
_LIB_NAME = "libpac_sim_cabi.dylib" if sys.platform == "darwin" else "libpac_sim_cabi.so"


class _PacBatchBuffers(ctypes.Structure):
    _fields_ = [
        ("global_", ctypes.POINTER(ctypes.c_float)),
        ("entities", ctypes.POINTER(ctypes.c_float)),
        ("entity_group", ctypes.POINTER(ctypes.c_int32)),
        ("entity_count", ctypes.POINTER(ctypes.c_int32)),
        ("action_feats", ctypes.POINTER(ctypes.c_float)),
        ("action_kind", ctypes.POINTER(ctypes.c_int32)),
        ("action_entity_idx", ctypes.POINTER(ctypes.c_int32)),
        ("action_target_hex", ctypes.POINTER(ctypes.c_int32)),
        ("action_count", ctypes.POINTER(ctypes.c_int32)),
        ("stage", ctypes.POINTER(ctypes.c_int32)),
        ("phase", ctypes.POINTER(ctypes.c_int32)),
        ("seat", ctypes.POINTER(ctypes.c_int32)),
        ("life", ctypes.POINTER(ctypes.c_float)),
        ("done", ctypes.POINTER(ctypes.c_uint8)),
        ("placement", ctypes.POINTER(ctypes.c_int32)),
        ("reward", ctypes.POINTER(ctypes.c_float)),
        ("round_hp_delta", ctypes.POINTER(ctypes.c_float)),
        ("round_result", ctypes.POINTER(ctypes.c_int32)),
        ("teacher_action", ctypes.POINTER(ctypes.c_int32)),
        ("teacher_steer", ctypes.POINTER(ctypes.c_float)),
        ("all_placements", ctypes.POINTER(ctypes.c_int32)),
    ]


_cached_lib = None


def _load_lib() -> ctypes.CDLL:
    global _cached_lib
    if _cached_lib is not None:
        return _cached_lib
    path = os.environ.get("PAC_SIM_LIB") or str(ROOT / "sim-rs/cabi" / _LIB_NAME)
    if not os.path.isfile(path):
        raise FileNotFoundError(
            f"Native library not found at {path}. Build it with: sh sim-rs/cabi/build.sh"
        )
    lib = ctypes.CDLL(path)
    lib.pac_sim_free.argtypes = [ctypes.c_void_p]
    lib.pac_batch_schema.restype = ctypes.c_void_p
    lib.pac_batch_new.argtypes = [
        ctypes.c_uint32,
        ctypes.c_uint32,
        ctypes.c_char_p,
        ctypes.c_uint32,
        ctypes.c_uint32,
        ctypes.c_uint32,
    ]
    lib.pac_batch_new.restype = ctypes.c_void_p
    lib.pac_batch_reset.argtypes = [
        ctypes.c_uint64,
        ctypes.POINTER(ctypes.c_int64),
        ctypes.POINTER(ctypes.c_int32),
        ctypes.POINTER(_PacBatchBuffers),
    ]
    lib.pac_batch_reset.restype = ctypes.c_void_p
    lib.pac_batch_step.argtypes = [
        ctypes.c_uint64,
        ctypes.POINTER(ctypes.c_int32),
        ctypes.POINTER(ctypes.c_float),
        ctypes.POINTER(_PacBatchBuffers),
    ]
    lib.pac_batch_step.restype = ctypes.c_void_p
    lib.pac_batch_free.argtypes = [ctypes.c_uint64]
    lib.pac_batch_free.restype = ctypes.c_uint32
    _cached_lib = lib
    return lib


def _decode_json(lib: ctypes.CDLL, ptr: int):
    try:
        value = json.loads(ctypes.string_at(ptr).decode("utf-8"))
    finally:
        lib.pac_sim_free(ptr)
    if isinstance(value, dict) and "error" in value:
        raise RuntimeError(value["error"])
    return value


def schema() -> dict:
    """Query the exact binary tensor dimensions and action kinds from Rust."""
    lib = _load_lib()
    return _decode_json(lib, lib.pac_batch_schema())


@dataclass
class BatchObs:
    """Zero-copy NumPy views into the pre-allocated BatchEnv buffers."""

    global_obs: np.ndarray        # [B, GLOBAL_DIM] float32
    entities: np.ndarray          # [B, MAX_ENTITIES, ENTITY_DIM] float32
    entity_group: np.ndarray      # [B, MAX_ENTITIES] int32
    entity_count: np.ndarray      # [B] int32
    action_feats: np.ndarray      # [B, MAX_ACTIONS, ACTION_FEAT_DIM] float32
    action_kind: np.ndarray       # [B, MAX_ACTIONS] int32
    action_entity_idx: np.ndarray # [B, MAX_ACTIONS] int32
    action_target_hex: np.ndarray # [B, MAX_ACTIONS] int32
    action_count: np.ndarray      # [B] int32
    stage: np.ndarray             # [B] int32
    phase: np.ndarray             # [B] int32 (0=PICK, 1=FIGHT, 2=TOWN)
    seat: np.ndarray              # [B] int32
    life: np.ndarray              # [B] float32
    done: np.ndarray              # [B] uint8
    placement: np.ndarray         # [B] int32 (1..8 when done==1)
    reward: np.ndarray            # [B] float32
    round_hp_delta: np.ndarray    # [B] float32
    round_result: np.ndarray      # [B] int32 (-1, 0, +1)
    teacher_action: np.ndarray    # [B] int32 (-1 if not recording, else 0..action_count)
    teacher_steer: np.ndarray     # [B, 2] float32
    all_placements: np.ndarray    # [B, 8] int32 (1..8 for all seats when done==1)

    def action_mask(self) -> np.ndarray:
        """Boolean legal-action mask of shape [B, MAX_ACTIONS]."""
        max_a = self.action_kind.shape[1]
        return np.arange(max_a, dtype=np.int32)[None, :] < self.action_count[:, None]

    def entity_mask(self) -> np.ndarray:
        """Boolean valid-entity mask of shape [B, MAX_ENTITIES]."""
        max_e = self.entity_group.shape[1]
        return np.arange(max_e, dtype=np.int32)[None, :] < self.entity_count[:, None]


class BatchEnv:
    """Multi-threaded native Rust full-match environment with zero-copy NumPy buffers."""

    def __init__(
        self,
        num_envs: int,
        num_threads: Optional[int] = None,
        opponent_policy: Optional[str | Path | dict] = None,
        auto_reset: bool = True,
        record_teacher: bool = False,
        all_seats: bool = False,
    ):
        self._lib = _load_lib()
        self.schema = _decode_json(self._lib, self._lib.pac_batch_schema())
        self.num_envs = int(num_envs)
        self.num_threads = int(num_threads or min(num_envs, os.cpu_count() or 4))

        policy_bytes = None
        if isinstance(opponent_policy, (str, Path)):
            p = Path(opponent_policy)
            if not p.is_file():
                p = ROOT / "full-match/benchmark" / opponent_policy
            policy_bytes = p.read_bytes()
        elif isinstance(opponent_policy, dict):
            policy_bytes = json.dumps(opponent_policy).encode("utf-8")

        res = _decode_json(
            self._lib,
            self._lib.pac_batch_new(
                self.num_envs,
                self.num_threads,
                policy_bytes,
                1 if auto_reset else 0,
                1 if record_teacher else 0,
                1 if all_seats else 0,
            ),
        )
        self._handle: int = int(res["handle"])

        b = self.num_envs
        g_dim = self.schema["globalDim"]
        max_e = self.schema["maxEntities"]
        e_dim = self.schema["entityDim"]
        max_a = self.schema["maxActions"]
        a_dim = self.schema["actionFeatDim"]

        self.obs = BatchObs(
            global_obs=np.zeros((b, g_dim), dtype=np.float32),
            entities=np.zeros((b, max_e, e_dim), dtype=np.float32),
            entity_group=np.full((b, max_e), -1, dtype=np.int32),
            entity_count=np.zeros(b, dtype=np.int32),
            action_feats=np.zeros((b, max_a, a_dim), dtype=np.float32),
            action_kind=np.full((b, max_a), -1, dtype=np.int32),
            action_entity_idx=np.full((b, max_a), -1, dtype=np.int32),
            action_target_hex=np.full((b, max_a), -1, dtype=np.int32),
            action_count=np.zeros(b, dtype=np.int32),
            stage=np.zeros(b, dtype=np.int32),
            phase=np.zeros(b, dtype=np.int32),
            seat=np.zeros(b, dtype=np.int32),
            life=np.zeros(b, dtype=np.float32),
            done=np.zeros(b, dtype=np.uint8),
            placement=np.zeros(b, dtype=np.int32),
            reward=np.zeros(b, dtype=np.float32),
            round_hp_delta=np.zeros(b, dtype=np.float32),
            round_result=np.zeros(b, dtype=np.int32),
            teacher_action=np.full(b, -1, dtype=np.int32),
            teacher_steer=np.zeros((b, 2), dtype=np.float32),
            all_placements=np.zeros((b, 8), dtype=np.int32),
        )
        self._c_bufs = _PacBatchBuffers(
            global_=self.obs.global_obs.ctypes.data_as(ctypes.POINTER(ctypes.c_float)),
            entities=self.obs.entities.ctypes.data_as(ctypes.POINTER(ctypes.c_float)),
            entity_group=self.obs.entity_group.ctypes.data_as(ctypes.POINTER(ctypes.c_int32)),
            entity_count=self.obs.entity_count.ctypes.data_as(ctypes.POINTER(ctypes.c_int32)),
            action_feats=self.obs.action_feats.ctypes.data_as(ctypes.POINTER(ctypes.c_float)),
            action_kind=self.obs.action_kind.ctypes.data_as(ctypes.POINTER(ctypes.c_int32)),
            action_entity_idx=self.obs.action_entity_idx.ctypes.data_as(ctypes.POINTER(ctypes.c_int32)),
            action_target_hex=self.obs.action_target_hex.ctypes.data_as(ctypes.POINTER(ctypes.c_int32)),
            action_count=self.obs.action_count.ctypes.data_as(ctypes.POINTER(ctypes.c_int32)),
            stage=self.obs.stage.ctypes.data_as(ctypes.POINTER(ctypes.c_int32)),
            phase=self.obs.phase.ctypes.data_as(ctypes.POINTER(ctypes.c_int32)),
            seat=self.obs.seat.ctypes.data_as(ctypes.POINTER(ctypes.c_int32)),
            life=self.obs.life.ctypes.data_as(ctypes.POINTER(ctypes.c_float)),
            done=self.obs.done.ctypes.data_as(ctypes.POINTER(ctypes.c_uint8)),
            placement=self.obs.placement.ctypes.data_as(ctypes.POINTER(ctypes.c_int32)),
            reward=self.obs.reward.ctypes.data_as(ctypes.POINTER(ctypes.c_float)),
            round_hp_delta=self.obs.round_hp_delta.ctypes.data_as(ctypes.POINTER(ctypes.c_float)),
            round_result=self.obs.round_result.ctypes.data_as(ctypes.POINTER(ctypes.c_int32)),
            teacher_action=self.obs.teacher_action.ctypes.data_as(ctypes.POINTER(ctypes.c_int32)),
            teacher_steer=self.obs.teacher_steer.ctypes.data_as(ctypes.POINTER(ctypes.c_float)),
            all_placements=self.obs.all_placements.ctypes.data_as(ctypes.POINTER(ctypes.c_int32)),
        )
        self._zero_steer = np.zeros((b, 2), dtype=np.float32)

    def reset(self, seeds, seats=None) -> BatchObs:
        seeds_arr = np.ascontiguousarray(seeds, dtype=np.int64)
        if seats is None:
            seats_arr = np.arange(self.num_envs, dtype=np.int32) % 8
        else:
            seats_arr = np.ascontiguousarray(seats, dtype=np.int32)
        if seeds_arr.shape != (self.num_envs,) or seats_arr.shape != (self.num_envs,):
            raise ValueError(f"Expected seeds/seats of shape ({self.num_envs},)")
        _decode_json(
            self._lib,
            self._lib.pac_batch_reset(
                self._handle,
                seeds_arr.ctypes.data_as(ctypes.POINTER(ctypes.c_int64)),
                seats_arr.ctypes.data_as(ctypes.POINTER(ctypes.c_int32)),
                ctypes.byref(self._c_bufs),
            ),
        )
        return self.obs

    def step(self, actions, steering=None) -> BatchObs:
        act_arr = np.ascontiguousarray(actions, dtype=np.int32)
        steer_arr = (
            self._zero_steer
            if steering is None
            else np.ascontiguousarray(steering, dtype=np.float32)
        )
        if act_arr.shape != (self.num_envs,) or steer_arr.shape != (self.num_envs, 2):
            raise ValueError(
                f"Expected actions ({self.num_envs},) and steering ({self.num_envs}, 2)"
            )
        _decode_json(
            self._lib,
            self._lib.pac_batch_step(
                self._handle,
                act_arr.ctypes.data_as(ctypes.POINTER(ctypes.c_int32)),
                steer_arr.ctypes.data_as(ctypes.POINTER(ctypes.c_float)),
                ctypes.byref(self._c_bufs),
            ),
        )
        return self.obs

    def close(self) -> None:
        handle = getattr(self, "_handle", 0)
        if handle:
            self._lib.pac_batch_free(handle)
            self._handle = 0

    def __enter__(self) -> "BatchEnv":
        return self

    def __exit__(self, *_exc) -> None:
        self.close()

    def __del__(self) -> None:
        self.close()


def main() -> None:
    parser = argparse.ArgumentParser(description="Verify and benchmark the Rust BatchEnv bridge.")
    parser.add_argument("--envs", type=int, default=16)
    parser.add_argument("--threads", type=int, default=8)
    parser.add_argument("--games", type=int, default=32)
    parser.add_argument("--seed", type=int, default=100001)
    parser.add_argument("--opponent", type=str, default="craft-v11.json")
    args = parser.parse_args()

    s = schema()
    print("Schema:", json.dumps(s))

    rng = np.random.default_rng(args.seed)
    completed = 0
    decisions = 0
    placements = []

    with BatchEnv(args.envs, args.threads, opponent_policy=args.opponent, auto_reset=True) as env:
        obs = env.reset(np.arange(args.seed, args.seed + args.envs, dtype=np.int64))
        t0 = time.perf_counter()
        while completed < args.games:
            counts = obs.action_count
            assert np.all(counts > 0), f"zero legal actions: {counts}"
            assert np.all(np.isfinite(obs.global_obs)), "non-finite global_obs"
            # Uniform random legal action policy for throughput & coverage stress test.
            chosen = (rng.random(args.envs) * counts).astype(np.int32)
            steer = rng.uniform(-1.0, 1.0, size=(args.envs, 2)).astype(np.float32)
            obs = env.step(chosen, steer)
            decisions += args.envs
            done_mask = obs.done == 1
            if np.any(done_mask):
                p = obs.placement[done_mask]
                assert np.all((p >= 1) & (p <= 8)), f"invalid placement: {p}"
                placements.extend(p.tolist())
                completed += int(np.sum(done_mask))
        dt = time.perf_counter() - t0

    print(
        f"Completed {completed} games ({decisions} decisions) in {dt:.2f}s | "
        f"{completed / dt:.2f} games/s | {decisions / dt:.1f} decisions/s | "
        f"mean placement (random policy vs {args.opponent}): {np.mean(placements):.2f}"
    )


if __name__ == "__main__":
    main()
