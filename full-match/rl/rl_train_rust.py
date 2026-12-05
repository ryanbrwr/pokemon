#!/usr/bin/env python3
"""Milestone 2 (Pure-Rust Rollouts + L40 GPU Learner): AlphaStar RL.

All game simulation, neural inference, trajectory collection, GAE/UPGO return
computation, and 128-game evaluations run 100% natively in Rust (`rollout_net`)
across all CPU cores with zero Python/GIL overhead. Python only runs the batched
CUDA `bf16` PPO + UPGO + decaying KL-to-BC backward pass.
"""
from __future__ import annotations

import argparse
import re
import shutil
import socket
import struct
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Dict, List, Optional

import numpy as np
import torch
import torch.nn.functional as F

SCRIPT_DIR = Path(__file__).resolve().parent
ROOT = SCRIPT_DIR.parents[1]
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

from bc_train import _bucketed_batches, select_device  # noqa: E402
from entity_model import EntityPolicy, ModelConfig, count_parameters, export_pacnet  # noqa: E402
from rl_train import expected_value_from_logits  # noqa: E402

EVAL_LINE_RE = re.compile(
    r"RUST_EVAL games=(\d+) decisions=(\d+) sec=([\d.]+) games_per_sec=([\d.]+) "
    r"dec_per_sec=(\d+) mean_place=([\d.]+) pairwise_wr=([\d.]+)% top4=([\d.]+)% first=([\d.]+)%"
)
ROLL_LINE_RE = re.compile(
    r"RUST_ROLLOUT episodes=(\d+) lobbies=(\d+) decisions=(\d+) sec=([\d.]+) "
    r"ep_per_sec=([\d.]+) dec_per_sec=(\d+) mean_place=([\d.]+) pairwise_wr=([\d.]+)% mb=([\d.]+)"
)


ROW_KEYS = (
    "global_obs", "entity_offsets", "entity_count", "action_offsets", "action_count", "action",
    "old_log_prob", "returns", "advantages", "upgo_adv", "placement", "round_result",
    "round_hp_delta", "move_capped",
)
FLAT_KEYS = (
    "entities_flat", "entity_group_flat", "action_feats_flat", "action_kind_flat",
    "action_entity_idx_flat", "action_target_hex_flat",
)


def load_rl_shard_to_device(shard_dir: Path, device: torch.device) -> Dict[str, torch.Tensor]:
    """Loads a whole CSR shard straight onto the GPU so minibatch gathers never touch the CPU."""
    return load_merged_rl_shards_to_device([shard_dir], device)


def load_merged_rl_shards_to_device(shard_dirs: List[Path], device: torch.device) -> Dict[str, torch.Tensor]:
    """Concatenates multiple CSR shards into ONE merged GPU batch with globally normalized advantages."""
    parts: Dict[str, List[np.ndarray]] = {k: [] for k in ROW_KEYS + FLAT_KEYS}
    hidden_parts: List[np.ndarray] = []
    ep_parts: List[np.ndarray] = []
    e_off = 0
    a_off = 0
    ep_off = 0
    has_hidden = True
    for sd in shard_dirs:
        if not (sd / "action.npy").is_file() or not (sd / "global_obs.npy").is_file():
            continue
        n_rows = int(np.load(sd / "action.npy").shape[0])
        for k in ROW_KEYS + FLAT_KEYS:
            arr = np.load(sd / f"{k}.npy")
            if k == "entity_offsets":
                arr = arr[:n_rows].astype(np.int64, copy=False) + e_off
            elif k == "action_offsets":
                arr = arr[:n_rows].astype(np.int64, copy=False) + a_off
            parts[k].append(arr)
        e_off += int(parts["entity_group_flat"][-1].shape[0])
        a_off += int(parts["action_kind_flat"][-1].shape[0])
        ep = np.load(sd / "episode_id.npy").astype(np.int64, copy=False)
        ep_parts.append(ep + ep_off)
        ep_off += int(ep.max()) + 1 if ep.size > 0 else 0
        hp = sd / "hidden.npy"
        if has_hidden and hp.exists():
            hidden_parts.append(np.load(hp))
        else:
            has_hidden = False

    out: Dict[str, torch.Tensor] = {}
    for k in ROW_KEYS + FLAT_KEYS:
        merged = parts[k][0] if len(parts[k]) == 1 else np.concatenate(parts[k], axis=0)
        out[k] = torch.from_numpy(merged).to(device)
    if has_hidden and hidden_parts:
        h_merged = hidden_parts[0] if len(hidden_parts) == 1 else np.concatenate(hidden_parts, axis=0)
        out["hidden"] = torch.from_numpy(h_merged).to(device)
    adv = out["advantages"].float()
    out["advantages"] = (adv - adv.mean()) / (adv.std(unbiased=False) + 1e-8)
    out["action_count_np"] = out["action_count"].cpu().numpy()
    out["episode_id_np"] = ep_parts[0] if len(ep_parts) == 1 else np.concatenate(ep_parts, axis=0)
    return out


def _sequence_batches(
    episode_ids: np.ndarray,
    seq_len: int,
    batch_size: int,
    rng: np.random.Generator,
) -> List[tuple[np.ndarray, np.ndarray]]:
    """Build shuffled minibatches of contiguous `seq_len`-step chunks within episodes."""
    n = len(episode_ids)
    starts: List[int] = []
    # Walk episode spans so every chunk stays strictly within one episode.
    boundaries = np.flatnonzero(episode_ids[1:] != episode_ids[:-1]) + 1
    ep_starts = np.concatenate(([0], boundaries))
    ep_ends = np.concatenate((boundaries, [n]))
    for s, e in zip(ep_starts, ep_ends):
        pos = int(s)
        while pos + seq_len <= int(e):
            starts.append(pos)
            pos += seq_len
    if not starts:
        return []
    starts_arr = np.asarray(starts, dtype=np.int64)
    rng.shuffle(starts_arr)
    batch_seqs = max(1, batch_size // seq_len)
    offsets = np.arange(seq_len, dtype=np.int64)[None, :]
    out: List[tuple[np.ndarray, np.ndarray]] = []
    for i in range(0, len(starts_arr), batch_seqs):
        init_idx = starts_arr[i : i + batch_seqs]
        flat_idx = (init_idx[:, None] + offsets).reshape(-1)
        out.append((flat_idx, init_idx))
    return out


def _csr_rows(
    offsets: torch.Tensor,
    counts: torch.Tensor,
    total: int,
    buckets: Optional[tuple[int, ...]] = None,
) -> tuple[torch.Tensor, torch.Tensor]:
    width = max(1, int(counts.max()))
    if buckets:
        for bkt in buckets:
            if width <= bkt:
                width = bkt
                break
    ar = torch.arange(width, device=offsets.device)
    mask = ar.unsqueeze(0) < counts.unsqueeze(1)
    pos = torch.where(mask, offsets.unsqueeze(1) + ar.unsqueeze(0), torch.zeros_like(ar).unsqueeze(0))
    return pos.clamp_(0, max(total - 1, 0)), mask


def gather_rl_csr_batch(
    data: Dict[str, torch.Tensor],
    idx: torch.Tensor,
    bucket_shapes: bool = False,
) -> Dict[str, torch.Tensor]:
    ec = data["entity_count"][idx].long()
    ac = data["action_count"][idx].long()
    e_bkt = (64, 128) if bucket_shapes else None
    a_bkt = (128, 256, 384) if bucket_shapes else None
    e_pos, e_mask = _csr_rows(data["entity_offsets"][idx], ec, data["entity_group_flat"].shape[0], e_bkt)
    a_pos, a_valid = _csr_rows(data["action_offsets"][idx], ac, data["action_kind_flat"].shape[0], a_bkt)

    neg = torch.tensor(-1, device=idx.device, dtype=torch.long)
    action_kind = torch.where(a_valid, data["action_kind_flat"][a_pos].long(), neg)
    a_mask = a_valid
    capped = data["move_capped"][idx].bool()
    if bool(capped.any()):
        is_move = action_kind == 5
        has_other = (a_mask & ~is_move).any(dim=1)
        a_mask = a_mask & ~((capped & has_other).unsqueeze(1) & is_move)

    return {
        "global_obs": data["global_obs"][idx].float(),
        "entities": data["entities_flat"][e_pos].float() * e_mask.unsqueeze(-1),
        "entity_group": torch.where(e_mask, data["entity_group_flat"][e_pos].long(), neg),
        "entity_mask": e_mask,
        "action_feats": data["action_feats_flat"][a_pos].float() * a_valid.unsqueeze(-1),
        "action_kind": action_kind,
        "action_entity_idx": torch.where(a_valid, data["action_entity_idx_flat"][a_pos].long(), neg),
        "action_target_hex": torch.where(a_valid, data["action_target_hex_flat"][a_pos].long(), neg),
        "action_mask": a_mask,
        "action": data["action"][idx].long(),
        "old_log_prob": data["old_log_prob"][idx].float(),
        "returns": data["returns"][idx].float(),
        "advantages": data["advantages"][idx],
        "upgo_adv": data["upgo_adv"][idx].float(),
        "placement": data["placement"][idx].long() - 1,
        "round_result": (data["round_result"][idx].long() + 1).clamp(0, 2),
        "round_hp_delta": data["round_hp_delta"][idx].float(),
    }


class GpuInferPool:
    """Manages one or more local /dev/shm GPU inference servers for pure-Rust rollout_net."""

    REQ_HDR = struct.Struct("<IIIIIf")

    def __init__(self, devices: List[str], init_ckpt: Path, shm_root: Path) -> None:
        self.procs: List[subprocess.Popen] = []
        self.pairs: List[tuple[Path, Path]] = []
        srv_script = SCRIPT_DIR / "gpu_infer_server.py"
        for i, dev in enumerate(devices):
            sock = shm_root / f"inf_{i}.sock"
            shm = shm_root / f"inf_{i}.bin"
            for p in (sock, shm):
                if p.exists():
                    p.unlink()
            cmd = [
                sys.executable, "-u", str(srv_script),
                "--checkpoint", str(init_ckpt),
                "--sock", str(sock),
                "--shm", str(shm),
                "--device", dev,
                "--compile",
            ]
            self.procs.append(subprocess.Popen(cmd))
            self.pairs.append((sock, shm))

        deadline = time.perf_counter() + 60.0
        for proc, (sock, _) in zip(self.procs, self.pairs):
            while not sock.exists():
                if proc.poll() is not None:
                    self.close()
                    raise RuntimeError(f"gpu_infer_server exited early with code {proc.returncode}")
                if time.perf_counter() > deadline:
                    self.close()
                    raise RuntimeError(f"Timed out waiting for GPU inference socket {sock}")
                time.sleep(0.1)

    @property
    def spec(self) -> str:
        return ",".join(f"{sock}:{shm}" for sock, shm in self.pairs)

    def reload(self, ckpt_path: Path) -> None:
        raw = str(ckpt_path).encode("utf-8")
        hdr = self.REQ_HDR.pack(2, len(raw), 0, 0, 0, 0.0)
        for sock, _ in self.pairs:
            with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
                s.connect(str(sock))
                s.sendall(hdr + raw)
                ack = s.recv(4)
                if len(ack) != 4 or struct.unpack("<I", ack)[0] != 0:
                    raise RuntimeError(f"GPU server {sock} failed to reload {ckpt_path}")

    def close(self) -> None:
        hdr = self.REQ_HDR.pack(3, 0, 0, 0, 0, 0.0)
        for sock, _ in self.pairs:
            if sock.exists():
                try:
                    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
                        s.settimeout(2.0)
                        s.connect(str(sock))
                        s.sendall(hdr)
                        s.recv(4)
                except OSError:
                    pass
        for p in self.procs:
            try:
                p.wait(timeout=5.0)
            except subprocess.TimeoutExpired:
                p.kill()
        for sock, shm in self.pairs:
            for p in (sock, shm):
                try:
                    if p.exists():
                        p.unlink()
                except OSError:
                    pass


def run_rust_eval(
    bin_path: Path,
    pacnet_path: Optional[Path],
    opponent_path: Path,
    games: int,
    threads: int,
    seed: int,
    max_moves: int,
    stateless: bool,
    gpu_servers: Optional[str] = None,
    envs_per_thread: int = 8,
    max_batch: int = 512,
) -> Dict[str, float]:
    cmd = [
        str(bin_path),
        "--mode", "eval",
        "--opponent", str(opponent_path),
        "--games", str(games),
        "--threads", str(threads),
        "--seed", str(seed),
        "--greedy",
        "--max-moves-per-stage", str(max_moves),
    ]
    if gpu_servers:
        cmd.extend([
            "--gpu-servers", gpu_servers,
            "--envs-per-thread", str(envs_per_thread),
            "--max-batch", str(max_batch),
        ])
    else:
        cmd.extend(["--model", str(pacnet_path)])
    if stateless:
        cmd.append("--stateless")
    res = subprocess.run(cmd, capture_output=True, text=True, check=True)
    m = EVAL_LINE_RE.search(res.stdout)
    if not m:
        raise RuntimeError(f"Unexpected rollout_net eval output:\n{res.stdout}\n{res.stderr}")
    return {
        "games": int(m.group(1)),
        "decisions": int(m.group(2)),
        "sec": float(m.group(3)),
        "gps": float(m.group(4)),
        "dps": int(m.group(5)),
        "mean_place": float(m.group(6)),
        "winrate": float(m.group(7)) / 100.0,
        "top4": float(m.group(8)) / 100.0,
        "first": float(m.group(9)) / 100.0,
    }


def run_rust_rollout(
    bin_path: Path,
    pacnet_path: Optional[Path],
    opponent_path: Path,
    games: int,
    threads: int,
    seed: int,
    all_seats: bool,
    temperature: float,
    max_moves: int,
    stateless: bool,
    gamma: float,
    lam: float,
    shape_scale: float,
    out_dir: Path,
    step_penalty: float = 0.0,
    gpu_servers: Optional[str] = None,
    envs_per_thread: int = 8,
    max_batch: int = 512,
) -> Dict[str, float]:
    if out_dir.exists():
        shutil.rmtree(out_dir)
    cmd = [
        str(bin_path),
        "--mode", "rollout",
        "--opponent", str(opponent_path),
        "--games", str(games),
        "--threads", str(threads),
        "--seed", str(seed),
        "--temperature", str(temperature),
        "--max-moves-per-stage", str(max_moves),
        "--gamma", str(gamma),
        "--gae-lambda", str(lam),
        "--shape-scale", str(shape_scale),
        "--step-penalty", str(step_penalty),
        "--out", str(out_dir),
    ]
    if gpu_servers:
        cmd.extend([
            "--gpu-servers", gpu_servers,
            "--envs-per-thread", str(envs_per_thread),
            "--max-batch", str(max_batch),
        ])
    else:
        cmd.extend(["--model", str(pacnet_path)])
    if all_seats:
        cmd.append("--all-seats")
    if stateless:
        cmd.append("--stateless")
    res = subprocess.run(cmd, capture_output=True, text=True, check=True)
    m = ROLL_LINE_RE.search(res.stdout)
    if not m:
        raise RuntimeError(f"Unexpected rollout_net output:\n{res.stdout}\n{res.stderr}")
    return {
        "episodes": int(m.group(1)),
        "lobbies": int(m.group(2)),
        "decisions": int(m.group(3)),
        "sec": float(m.group(4)),
        "eps": float(m.group(5)),
        "dps": int(m.group(6)),
        "mean_place": float(m.group(7)),
        "winrate": float(m.group(8)) / 100.0,
        "mb": float(m.group(9)),
    }


def ppo_update(
    model: EntityPolicy,
    bc_ref: EntityPolicy,
    optimizer: torch.optim.Optimizer,
    shards: List[Dict[str, torch.Tensor]],
    args: argparse.Namespace,
    kl_coef: float,
    rng: np.random.Generator,
    device: torch.device,
    compiled_model=None,
    compiled_ref=None,
) -> Dict[str, List[float]]:
    use_amp = device.type == "cuda"
    amp_dtype = torch.bfloat16 if use_amp else torch.float32
    model.train()
    stats: Dict[str, List[torch.Tensor]] = {"pg": [], "upgo": [], "vf": [], "kl": [], "ent": [], "clip": []}
    for shard in shards:
        ac = shard["action_count_np"]
        all_idx = np.arange(len(ac), dtype=np.int64)
        use_seq = args.seq_len > 1 and "hidden" in shard
        target_bs = (args.batch_size // args.seq_len) * args.seq_len if use_seq else args.batch_size
        for _ in range(args.ppo_epochs):
            if use_seq:
                batch_iter = _sequence_batches(shard["episode_id_np"], args.seq_len, args.batch_size, rng)
            else:
                batch_iter = [(b, None) for b in _bucketed_batches(all_idx, ac, args.batch_size, rng, shuffle=True)]
            for mb_idx, init_idx in batch_iter:
                if len(mb_idx) < 16:
                    continue
                use_c = compiled_model is not None and len(mb_idx) == target_bs
                mb = gather_rl_csr_batch(shard, torch.from_numpy(mb_idx).to(device), bucket_shapes=use_c)
                if mb["action_feats"].shape[-1] > model.cfg.action_feat_dim:
                    mb["action_feats"] = mb["action_feats"][..., :model.cfg.action_feat_dim]
                inputs = {k: mb[k] for k in (
                    "global_obs", "entities", "entity_group", "entity_mask", "action_feats",
                    "action_kind", "action_entity_idx", "action_target_hex", "action_mask",
                )}
                fn_ref = compiled_ref if use_c and compiled_ref is not None else bc_ref
                fn_mod = compiled_model if use_c else model
                init_h = (
                    shard["hidden"][torch.from_numpy(init_idx).to(device)].float()
                    if init_idx is not None
                    else None
                )
                with torch.no_grad(), torch.amp.autocast(device_type=device.type, dtype=amp_dtype, enabled=use_amp):
                    ref_jlp = fn_ref(**inputs, hidden=init_h, seq_len=args.seq_len if use_seq else 1)["joint_log_probs"].float()
                with torch.amp.autocast(device_type=device.type, dtype=amp_dtype, enabled=use_amp):
                    out = fn_mod(**inputs, hidden=init_h, seq_len=args.seq_len if use_seq else 1)
                    jlp = out["joint_log_probs"].float()
                    new_lp = torch.gather(jlp, 1, mb["action"].unsqueeze(1)).squeeze(1)
                    ratio = torch.exp((new_lp - mb["old_log_prob"]).clamp(-5.0, 5.0))

                    adv = mb["advantages"]
                    s1 = ratio * adv
                    s2 = torch.clamp(ratio, 1.0 - args.clip_eps, 1.0 + args.clip_eps) * adv
                    pg_loss = -torch.min(s1, s2).mean()
                    upgo_loss = -(torch.clamp(ratio, 0.0, 1.0 + args.clip_eps) * mb["upgo_adv"]).mean()

                    v_pred = expected_value_from_logits(out["placement_logits"])
                    vf_loss = F.smooth_l1_loss(v_pred, mb["returns"]) + 0.25 * F.cross_entropy(
                        out["placement_logits"].float(), mb["placement"].clamp(0, 7)
                    )
                    aux_loss = 0.05 * F.cross_entropy(
                        out["round_result_logits"].float(), mb["round_result"]
                    ) + 0.02 * F.smooth_l1_loss(out["hp_delta_pred"].float(), mb["round_hp_delta"] / 20.0)

                    amask = mb["action_mask"].float()
                    ref_probs = F.softmax(ref_jlp, dim=-1) * amask
                    kl = (ref_probs * (ref_jlp - jlp)).sum(dim=-1).clamp(min=0.0).mean()
                    # Kind-only entropy H(K): prevents joint entropy from bribing high-branching kinds like `move` (~180 opts) over `advance`/`xp`/`reroll` (1 opt).
                    kmask = out["kind_legal_mask"].float()
                    klp = out["kind_log_probs"].float()
                    kprobs = F.softmax(klp, dim=-1) * kmask
                    ent = -(kprobs * klp.clamp(min=-20.0)).sum(dim=-1).mean()

                    loss = (
                        pg_loss
                        + args.upgo_coef * upgo_loss
                        + args.vf_coef * vf_loss
                        + aux_loss
                        + kl_coef * kl
                        - args.ent_coef * ent
                    )

                optimizer.zero_grad(set_to_none=True)
                loss.backward()
                torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0)
                optimizer.step()

                for k, v in (("pg", pg_loss), ("upgo", upgo_loss), ("vf", vf_loss), ("kl", kl), ("ent", ent)):
                    stats[k].append(v.detach())
                stats["clip"].append(((ratio - 1.0).abs() > args.clip_eps).float().mean().detach())
    return {k: torch.stack(v).float().cpu().tolist() if v else [0.0] for k, v in stats.items()}


def main() -> None:
    parser = argparse.ArgumentParser(description="Milestone 2: Pure-Rust Rollout + L40 GPU RL.")
    parser.add_argument("--init-checkpoint", type=str, required=True)
    parser.add_argument("--bc-ref-checkpoint", type=str, default=None)
    parser.add_argument("--resume", action="store_true", help="Resume model/optimizer/update from <out-dir>/latest_rl.pt.")
    parser.add_argument("--out-dir", type=str, default=".full-build/runpod-m2-rust")
    parser.add_argument("--shm-dir", type=str, default="/dev/shm/pac_rl")
    parser.add_argument("--rollout-bin", type=str, default="sim-rs/target/release/rollout_net")
    parser.add_argument("--updates", type=int, default=40)
    parser.add_argument("--selfplay-games", type=int, default=128, help="8-seat neural self-play episodes per update.")
    parser.add_argument("--practice-games", type=int, default=0, help="1-seat vs practice-policy episodes per update.")
    parser.add_argument("--craft-games", type=int, default=32, help="1-seat vs craft-v11 episodes per update.")
    parser.add_argument("--pfsp", action="store_true", help="Dynamically reweight practice vs craft games via PFSP (1 - wr)^p.")
    parser.add_argument("--pfsp-power", type=float, default=2.0, help="PFSP exponent p on (1 - winrate)^p.")
    parser.add_argument("--snapshot-every", type=int, default=0, help="Save a frozen league snapshot every N updates (0=off).")
    parser.add_argument("--ghost-games", type=int, default=0, help="Target episodes per update in ghost lobbies (Boat mode; workers need PAC_GHOST boards).")
    parser.add_argument("--league-games", type=int, default=0, help="Target episodes per update vs frozen .pacnet league opponents (Boat mode).")
    parser.add_argument("--league-seed-pacnets", type=str, default="", help="Comma-separated initial .pacnet paths to seed into the league pool.")
    parser.add_argument("--opp-temperature", type=float, default=0.5, help="Sampling temperature for frozen .pacnet league opponents.")
    parser.add_argument("--board-quality-bonus", type=float, default=0.0, help="Terminal reward weight * (2*wr - 1), wr = final-board combat win rate vs 8 deduped elite top-4 boards.")
    parser.add_argument("--ckpt", type=str, default="", help="Boat workers' PAC_CKPT weights 'wL,wU,wH,wG' for the stage 16-20 checkpoint potential (empty = off).")
    parser.add_argument("--ckpt-hold", action="store_true", help="Boat workers' PAC_CKPT_HOLD: keep the stage-20 potential instead of returning it to 0.")
    parser.add_argument("--value-shape", type=float, default=0.0, help="Boat workers' PAC_VALUE_SHAPE: potential-based reward w * delta(fielded unit gold) / 100 per step.")
    parser.add_argument("--elite-board-bonus", type=float, default=0.0, help="Terminal reward bonus * combat WR vs public-elite-boards.json (top-4 human boards).")
    parser.add_argument("--macro-mode", type=int, default=2, help="PAC_MACRO_ONLY mode published to Boat workers (1=macro-only, 2=macro+fielding).")
    parser.add_argument("--threads", type=int, default=32)
    parser.add_argument("--ppo-epochs", type=int, default=2)
    parser.add_argument("--batch-size", type=int, default=1024)
    parser.add_argument("--lr", type=float, default=6e-5)
    parser.add_argument("--gamma", type=float, default=0.999)
    parser.add_argument("--gae-lambda", type=float, default=0.95)
    parser.add_argument("--step-penalty", type=float, default=0.0, help="Per-prep-action penalty to prune zero-cost buy/sell/move/lock churn.")
    parser.add_argument("--clip-eps", type=float, default=0.15)
    parser.add_argument("--upgo-coef", type=float, default=0.25)
    parser.add_argument("--vf-coef", type=float, default=0.5)
    parser.add_argument("--ent-coef", type=float, default=0.005)
    parser.add_argument("--kl-start", type=float, default=0.03)
    parser.add_argument("--kl-end", type=float, default=0.0)
    parser.add_argument("--kl-decay-updates", type=int, default=0, help="Reach --kl-end at this update and hold it (0 = linear over --updates).")
    parser.add_argument("--shape-start", type=float, default=0.25)
    parser.add_argument("--shape-end", type=float, default=0.0)
    parser.add_argument("--temperature", type=float, default=0.75)
    parser.add_argument("--max-moves-per-stage", type=int, default=4)
    parser.add_argument("--stateless", action="store_true")
    parser.add_argument("--seq-len", type=int, default=1, help="Truncated BPTT sequence length for recurrent GRU training (use >1 without --stateless).")
    parser.add_argument("--init-recurrent", action="store_true", help="Zero gru.weight_hh and bias update gate closed when warming up recurrent RL from a stateless checkpoint.")
    parser.add_argument("--eval-every", type=int, default=5)
    parser.add_argument("--eval-games", type=int, default=128)
    parser.add_argument("--seed", type=int, default=800001)
    parser.add_argument("--device", type=str, default="auto")
    parser.add_argument(
        "--gpu-infer-devices",
        type=str,
        default="",
        help="Comma-separated torch devices for batched GPU inference servers (e.g. 'cuda:1,cuda:2,cuda:3'). Empty uses CPU EntityNet.",
    )
    parser.add_argument("--envs-per-thread", type=int, default=8)
    parser.add_argument("--max-batch", type=int, default=512)
    parser.add_argument("--compile", action="store_true", help="Use torch.compile with bucketed (E, A) shapes on the GPU learner.")
    parser.add_argument("--boat-inbox", type=str, default="", help="Directory where remote Boat workers drop <ver>_<kind>_<eps>_*.tar.zst shards; enables decoupled CPU-fleet actor mode.")
    parser.add_argument("--boat-max-lag", type=int, default=3, help="Max policy version lag accepted from remote Boat workers.")
    args = parser.parse_args()
    import os
    os.environ["PAC_MACRO_ONLY"] = str(args.macro_mode)

    device = select_device(args.device)
    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    use_shm = Path("/dev/shm").is_dir() or not args.shm_dir.startswith("/dev/shm")
    shm_root = Path(args.shm_dir) if use_shm else out_dir / "shm"
    shm_root.mkdir(parents=True, exist_ok=True)
    bin_path = Path(args.rollout_bin)
    prac_opp = ROOT / "full-match/benchmark/practice-policy.json"
    craft_opp = ROOT / "full-match/benchmark/craft-v11.json"

    latest_path = out_dir / "latest_rl.pt"
    resume_ckpt = (
        torch.load(latest_path, map_location=device, weights_only=False)
        if args.resume and latest_path.exists()
        else None
    )
    init_ckpt = resume_ckpt or torch.load(args.init_checkpoint, map_location=device, weights_only=False)
    cfg = ModelConfig.from_dict(init_ckpt["config"])
    model = EntityPolicy(cfg).to(device)
    model.load_state_dict(init_ckpt["model_state"])
    if args.init_recurrent and resume_ckpt is None:
        with torch.no_grad():
            d = cfg.d_model
            model.gru.weight_hh.zero_()
            model.gru.bias_hh[d : 2 * d].fill_(-4.0)
        print("Initialized GRU recurrence cleanly from stateless checkpoint (weight_hh=0, z_bias=-4.0)")

    ref_path = args.bc_ref_checkpoint or args.init_checkpoint
    ref_ckpt = torch.load(ref_path, map_location=device, weights_only=False)
    bc_ref = EntityPolicy(ModelConfig.from_dict(ref_ckpt["config"])).to(device).eval()
    bc_ref.load_state_dict(ref_ckpt["model_state"])
    for p in bc_ref.parameters():
        p.requires_grad_(False)

    compiled_model = torch.compile(model) if args.compile and device.type == "cuda" else None
    compiled_ref = torch.compile(bc_ref) if args.compile and device.type == "cuda" else None

    optimizer = torch.optim.AdamW(model.parameters(), lr=args.lr, weight_decay=1e-4)
    scheduler = torch.optim.lr_scheduler.CosineAnnealingLR(optimizer, T_max=args.updates, eta_min=args.lr * 0.1)
    start_update = 1
    best_avg_wr = -1.0
    if resume_ckpt is not None:
        start_update = int(resume_ckpt.get("update", 0)) + 1
        if "optimizer_state" in resume_ckpt:
            optimizer.load_state_dict(resume_ckpt["optimizer_state"])
        for _ in range(start_update - 1):
            scheduler.step()
        best_avg_wr = float(resume_ckpt.get("best_avg_wr", -1.0))
        print(f"Resumed from {latest_path} at update {start_update} (best_avg_wr={best_avg_wr*100:.1f}%)")
    rng = np.random.default_rng(args.seed + start_update)

    gpu_devices = [d.strip() for d in args.gpu_infer_devices.split(",") if d.strip()]
    gpu_pool: Optional[GpuInferPool] = None
    if gpu_devices:
        init_weights_path = shm_root / "actor_init.pt"
        torch.save({"config": cfg.to_dict(), "model_state": model.state_dict()}, init_weights_path)
        gpu_pool = GpuInferPool(gpu_devices, init_weights_path, shm_root)

    actor_mode = f"gpu_infer={','.join(gpu_devices)} (K={args.envs_per_thread}, B={args.max_batch})" if gpu_pool else "cpu_entity_net"
    print(
        f"Milestone 2 Pure-Rust RL (async actors, {actor_mode}) | params={count_parameters(model):,} device={device} "
        f"| selfplay={args.selfplay_games} + prac={args.practice_games} + craft={args.craft_games} (pfsp={args.pfsp}) eps/upd | threads={args.threads} "
        f"| updates={start_update}..{args.updates} lr={args.lr} kl={args.kl_start}->{args.kl_end} "
        f"stateless={args.stateless} shm={shm_root}"
    )

    pfsp_wr = {"prac": 0.5, "craft": 0.35}

    def opponent_budget() -> tuple[int, int]:
        total = args.practice_games + args.craft_games
        if not args.pfsp or args.practice_games <= 0 or args.craft_games <= 0:
            return args.practice_games, args.craft_games
        wp = max(0.05, 1.0 - pfsp_wr["prac"]) ** args.pfsp_power
        wc = max(0.05, 1.0 - pfsp_wr["craft"]) ** args.pfsp_power
        frac_p = min(0.8, max(0.2, wp / (wp + wc)))
        n_prac = int(round(total * frac_p))
        return n_prac, total - n_prac

    def schedule(update: int) -> tuple[float, float]:
        frac = (update - 1) / max(1, args.updates - 1)
        kl_frac = min(1.0, (update - 1) / max(1, args.kl_decay_updates - 1)) if args.kl_decay_updates > 0 else frac
        kl = args.kl_start + (args.kl_end - args.kl_start) * kl_frac
        shp = args.shape_start + (args.shape_end - args.shape_start) * frac
        return kl, shp

    boat_inbox = Path(args.boat_inbox) if args.boat_inbox else None
    league_shm = shm_root / "league"
    league_wr_ema: Dict[str, float] = {}
    if boat_inbox is not None:
        boat_inbox.mkdir(parents=True, exist_ok=True)
        league_shm.mkdir(parents=True, exist_ok=True)
        for raw_p in [p.strip() for p in args.league_seed_pacnets.split(",") if p.strip()]:
            src_p = Path(raw_p)
            if src_p.is_file():
                dst_p = league_shm / src_p.name
                shutil.copy2(src_p, dst_p)
                league_wr_ema[dst_p.name] = 0.5
    boat_version = [start_update]

    def publish_boat_manifest(update: int, stop: bool = False) -> None:
        if boat_inbox is None:
            return
        _, shape_scale = schedule(min(update, args.updates))
        n_prac, n_craft = opponent_budget()
        lg_names = sorted(league_wr_ema.keys())
        n_lg = args.league_games if lg_names else 0
        tot = max(1, args.selfplay_games + n_prac + n_craft + n_lg + args.ghost_games)
        gh_f = args.ghost_games / tot
        sp_f = args.selfplay_games / tot
        pr_f = n_prac / tot
        cr_f = n_craft / tot
        lg_f = n_lg / tot
        if lg_names:
            raw_w = [max(0.05, 1.0 - league_wr_ema[n]) ** args.pfsp_power for n in lg_names]
            sw = sum(raw_w)
            lg_weights = ",".join(f"{w / sw:.4f}" for w in raw_w)
            lg_list = ",".join(lg_names)
        else:
            lg_list = ""
            lg_weights = ""
        manifest = (
            f"VERSION={update}\n"
            f"SP_FRAC={sp_f:.4f}\n"
            f"PRAC_FRAC={pr_f:.4f}\n"
            f"CRAFT_FRAC={cr_f:.4f}\n"
            f"LEAGUE_FRAC={lg_f:.4f}\n"
            f"GHOST_FRAC={gh_f:.4f}\n"
            f"LEAGUE_LIST=\"{lg_list}\"\n"
            f"LEAGUE_WEIGHTS=\"{lg_weights}\"\n"
            f"OPP_TEMP={args.opp_temperature}\n"
            f"ELITE_BONUS={args.elite_board_bonus}\n"
            f"BQ_BONUS={args.board_quality_bonus}\n"
            f"VALUE_SHAPE={args.value_shape}\n"
            f"CKPT=\"{args.ckpt}\"\n"
            f"CKPT_HOLD={1 if args.ckpt_hold else 0}\n"
            f"MACRO_MODE={args.macro_mode}\n"
            f"META_DEPLOY={os.environ.get('PAC_META_DEPLOY', '0')}\n"
            f"GAMMA={args.gamma}\n"
            f"LAM={args.gae_lambda}\n"
            f"SHAPE={shape_scale:.5f}\n"
            f"STEP_PEN={args.step_penalty}\n"
            f"TEMP={args.temperature}\n"
            f"MAX_MOVES={args.max_moves_per_stage}\n"
            f"STATELESS={1 if args.stateless else 0}\n"
            f"STOP={1 if stop else 0}\n"
        )
        m_tmp = shm_root / "version.txt.tmp"
        m_tmp.write_text(manifest)
        m_tmp.replace(shm_root / "version.txt")

    def sync_actor_weights(slot_name: str, update_ver: Optional[int] = None) -> Optional[Path]:
        if boat_inbox is not None and slot_name != "eval":
            p_path = shm_root / "actor.pacnet"
            p_tmp = shm_root / "actor.pacnet.tmp"
            export_pacnet(model, p_tmp)
            p_tmp.replace(p_path)
            if update_ver is not None:
                boat_version[0] = update_ver
                publish_boat_manifest(update_ver, stop=False)
            return p_path
        if gpu_pool is not None:
            w_path = shm_root / f"actor_{slot_name}.pt"
            tmp = w_path.with_suffix(".pt.tmp")
            torch.save({"model_state": model.state_dict()}, tmp)
            tmp.replace(w_path)
            gpu_pool.reload(w_path)
            return None
        p_path = shm_root / f"actor_{slot_name}.pacnet"
        export_pacnet(model, p_path)
        return p_path

    def collect_from_boat(update: int, buf: Path) -> Dict[str, object]:
        """Drain completed .tar.zst shards dropped by remote Boat CPU workers into boat_inbox."""
        assert boat_inbox is not None
        t0 = time.perf_counter()
        n_prac, n_craft = opponent_budget()
        n_lg = args.league_games if league_wr_ema else 0
        target_eps = max(1, args.selfplay_games + n_prac + n_craft + n_lg + args.ghost_games)
        min_ver = max(1, update - args.boat_max_lag)
        res: Dict[str, object] = {"dirs": []}
        ep_counts = {"sp": 0, "prac": 0, "craft": 0, "league": 0, "ghost": 0}
        wr_sums = {"sp": 0.0, "prac": 0.0, "craft": 0.0, "league": 0.0, "ghost": 0.0}
        place_sums = {"sp": 0.0, "prac": 0.0, "craft": 0.0, "league": 0.0, "ghost": 0.0}
        collected = 0
        shard_i = 0
        bq_sum, bq_n = 0.0, 0
        if buf.exists():
            shutil.rmtree(buf, ignore_errors=True)
        buf.mkdir(parents=True, exist_ok=True)
        while collected < target_eps:
            files = sorted(boat_inbox.glob("*.tar.zst"))
            if not files:
                time.sleep(0.25)
                continue
            for f in files:
                if collected >= target_eps:
                    break
                parts = f.name.split("_")
                try:
                    ver = int(parts[0].lstrip("v"))
                    kind = parts[1]
                    eps = int(parts[2])
                    mp = float(parts[3]) / 100.0 if len(parts) > 3 else 4.5
                    wr = float(parts[4]) / 1000.0 if len(parts) > 4 else 0.5
                except Exception:
                    f.unlink(missing_ok=True)
                    continue
                if ver < min_ver or ver > update:
                    f.unlink(missing_ok=True)
                    continue
                dst = buf / f"s_{shard_i:04d}"
                dst.mkdir(parents=True, exist_ok=True)
                rc = subprocess.run(["tar", "--zstd", "-xf", str(f), "-C", str(dst)], capture_output=True)
                f.unlink(missing_ok=True)
                if rc.returncode != 0 or not (dst / "action.npy").is_file():
                    shutil.rmtree(dst, ignore_errors=True)
                    continue
                res["dirs"].append(dst)
                bq_file = dst / "bq.txt"
                if bq_file.is_file():
                    b_sum, b_n = bq_file.read_text().split()
                    bq_sum += float(b_sum)
                    bq_n += int(b_n)
                if kind.startswith("lg"):
                    k = "league"
                    snap_tag = kind[3:] if kind.startswith("lg-") else ""
                    if snap_tag and snap_tag in league_wr_ema:
                        league_wr_ema[snap_tag] = 0.8 * league_wr_ema[snap_tag] + 0.2 * wr
                else:
                    k = kind if kind in ep_counts else "craft"
                ep_counts[k] += eps
                wr_sums[k] += wr * eps
                place_sums[k] += mp * eps
                collected += eps
                shard_i += 1
        for k in ("sp", "prac", "craft", "league", "ghost"):
            if ep_counts[k] > 0:
                res[k] = {
                    "episodes": ep_counts[k],
                    "mean_place": place_sums[k] / ep_counts[k],
                    "winrate": wr_sums[k] / ep_counts[k],
                }
        if bq_n > 0:
            res["bq"] = {"score": bq_sum / bq_n, "boards": bq_n}
        res["sec"] = time.perf_counter() - t0
        return res

    def collect(update: int, pacnet: Optional[Path], buf: Path) -> Dict[str, object]:
        """Runs in a background thread: Rust actors write shards for `update` into /dev/shm."""
        if boat_inbox is not None:
            return collect_from_boat(update, buf)
        _, shape_scale = schedule(update)
        t0 = time.perf_counter()
        res: Dict[str, object] = {"dirs": []}
        srv_spec = gpu_pool.spec if gpu_pool is not None else None
        if args.selfplay_games > 0:
            res["sp"] = run_rust_rollout(
                bin_path, pacnet, craft_opp, args.selfplay_games, args.threads,
                args.seed + update * 1000, True, args.temperature, args.max_moves_per_stage,
                args.stateless, args.gamma, args.gae_lambda, shape_scale, buf / "sp",
                step_penalty=args.step_penalty,
                gpu_servers=srv_spec, envs_per_thread=args.envs_per_thread, max_batch=args.max_batch,
            )
            res["dirs"].append(buf / "sp")
        n_prac, n_craft = opponent_budget()
        if n_prac > 0:
            res["prac"] = run_rust_rollout(
                bin_path, pacnet, prac_opp, n_prac, args.threads,
                args.seed + 250000 + update * 1000, False, args.temperature, args.max_moves_per_stage,
                args.stateless, args.gamma, args.gae_lambda, shape_scale, buf / "prac",
                step_penalty=args.step_penalty,
                gpu_servers=srv_spec, envs_per_thread=args.envs_per_thread, max_batch=args.max_batch,
            )
            res["dirs"].append(buf / "prac")
        if n_craft > 0:
            res["craft"] = run_rust_rollout(
                bin_path, pacnet, craft_opp, n_craft, args.threads,
                args.seed + 500000 + update * 1000, False, args.temperature, args.max_moves_per_stage,
                args.stateless, args.gamma, args.gae_lambda, shape_scale, buf / "craft",
                step_penalty=args.step_penalty,
                gpu_servers=srv_spec, envs_per_thread=args.envs_per_thread, max_batch=args.max_batch,
            )
            res["dirs"].append(buf / "craft")
        res["sec"] = time.perf_counter() - t0
        return res

    def save(update: int, ev_p=None, ev_c=None) -> None:
        payload = {
            "config": cfg.to_dict(),
            "model_state": model.state_dict(),
            "optimizer_state": optimizer.state_dict(),
            "update": update,
            "best_avg_wr": best_avg_wr,
            "eval_practice": ev_p,
            "eval_craft": ev_c,
        }
        tmp = out_dir / "latest_rl.pt.tmp"
        torch.save(payload, tmp)
        tmp.replace(latest_path)

    total_episodes = 0
    total_decisions = 0
    t_start = time.perf_counter()
    pool = ThreadPoolExecutor(max_workers=1)

    try:
        # Behaviour policy for update u is the weights after update u-2 (one update stale);
        # PPO ratios use the stored behaviour log-probs, so this stays on-policy-corrected.
        actor_0 = sync_actor_weights("0", update_ver=start_update)
        pending = pool.submit(collect, start_update, actor_0, shm_root / "buf_0")

        for update in range(start_update, args.updates + 1):
            kl_coef, shape_scale = schedule(update)
            t_w0 = time.perf_counter()
            roll = pending.result()
            t_wait = time.perf_counter() - t_w0
            shards = [load_merged_rl_shards_to_device(roll["dirs"], device)] if roll["dirs"] else []
            for d in roll["dirs"]:
                shutil.rmtree(d, ignore_errors=True)
            step_decisions = sum(int(s["action"].shape[0]) for s in shards)
            total_decisions += step_decisions
            sp_stats, pr_stats, cr_stats = roll.get("sp"), roll.get("prac"), roll.get("craft")
            total_episodes += sum(int(st["episodes"]) for st in (sp_stats, pr_stats, cr_stats, roll.get("league"), roll.get("ghost")) if st)
            if pr_stats:
                pfsp_wr["prac"] = 0.7 * pfsp_wr["prac"] + 0.3 * float(pr_stats["winrate"])
            if cr_stats:
                pfsp_wr["craft"] = 0.7 * pfsp_wr["craft"] + 0.3 * float(cr_stats["winrate"])

            if update < args.updates:
                slot = update % 2
                actor_net = sync_actor_weights(str(slot), update_ver=update + 1)
                pending = pool.submit(collect, update + 1, actor_net, shm_root / f"buf_{slot}")

            t_l0 = time.perf_counter()
            stats = ppo_update(
                model, bc_ref, optimizer, shards, args, kl_coef, rng, device,
                compiled_model=compiled_model, compiled_ref=compiled_ref,
            )
            scheduler.step()
            del shards
            t_learn = time.perf_counter() - t_l0
            wall = time.perf_counter() - t_w0
            wr_cr = cr_stats["winrate"] * 100.0 if cr_stats else 0.0
            n_cr_ep = int(cr_stats["episodes"]) if cr_stats else 0
            lg_stats = roll.get("league")
            prac_str = f" wr_prac={pr_stats['winrate']*100.0:4.1f}%(n={int(pr_stats['episodes'])})" if pr_stats else ""
            bq_stats = roll.get("bq")
            bq_str = f" bq={bq_stats['score']*100.0:4.1f}%(n={bq_stats['boards']})" if bq_stats else ""
            lg_str = f" wr_lg={lg_stats['winrate']*100.0:4.1f}%(n={int(lg_stats['episodes'])})" if lg_stats else ""
            gh_stats = roll.get("ghost")
            lg_str += f" gh_place={gh_stats['mean_place']:.2f}(n={int(gh_stats['episodes'])})" if gh_stats else ""
            sp_place = sp_stats["mean_place"] if sp_stats else 0.0
            print(
                f"Upd {update:03d}/{args.updates} | roll={roll['sec']:.1f}s lrn={t_learn:.1f}s wait={t_wait:.1f}s "
                f"wall={wall:.1f}s ({step_decisions / max(wall, 1e-6):.0f} dec/s) "
                f"| sp_place={sp_place:.2f}(eps={total_episodes}){prac_str} wr_craft={wr_cr:4.1f}%(n={n_cr_ep}){lg_str}{bq_str} "
                f"| kl={np.mean(stats['kl']):.3f} ent={np.mean(stats['ent']):.2f} vf={np.mean(stats['vf']):.3f} "
                f"clip={100*np.mean(stats['clip']):.1f}% shp={shape_scale:.2f}",
                flush=True,
            )
            if args.snapshot_every > 0 and update % args.snapshot_every == 0:
                snap_dir = out_dir / "snapshots"
                snap_dir.mkdir(parents=True, exist_ok=True)
                torch.save({"config": cfg.to_dict(), "model_state": model.state_dict(), "update": update}, snap_dir / f"upd_{update:03d}.pt")
                if boat_inbox is not None:
                    sname = f"snap{update:03d}.pacnet"
                    stmp = league_shm / f"{sname}.tmp"
                    export_pacnet(model, stmp)
                    stmp.replace(league_shm / sname)
                    league_wr_ema[sname] = 0.5
                    # Keep pool bounded to newest 10 snapshots (never evict seeded exploiters)
                    auto_snaps = sorted(k for k in league_wr_ema if k.startswith("snap"))
                    while len(auto_snaps) > 8:
                        old = auto_snaps.pop(0)
                        league_wr_ema.pop(old, None)
                        (league_shm / old).unlink(missing_ok=True)

            if update % args.eval_every == 0 or update == args.updates:
                if update < args.updates:
                    pending.result()
                eval_net = sync_actor_weights("eval")
                srv_spec = gpu_pool.spec if gpu_pool is not None else None
                ev_p = run_rust_eval(
                    bin_path, eval_net, prac_opp, args.eval_games, args.threads,
                    args.seed + 900000, args.max_moves_per_stage, args.stateless,
                    gpu_servers=srv_spec, envs_per_thread=args.envs_per_thread, max_batch=args.max_batch,
                )
                ev_c = run_rust_eval(
                    bin_path, eval_net, craft_opp, args.eval_games, args.threads,
                    args.seed + 950000, args.max_moves_per_stage, args.stateless,
                    gpu_servers=srv_spec, envs_per_thread=args.envs_per_thread, max_batch=args.max_batch,
                )
                avg_wr = 0.5 * (ev_p["winrate"] + ev_c["winrate"])
                print(
                    f"[EVAL upd={update:03d} n={args.eval_games}] "
                    f"vs practice-policy.json: wr={ev_p['winrate']*100:.1f}% place={ev_p['mean_place']:.2f} 1st={ev_p['first']*100:.1f}% ({ev_p['sec']:.1f}s) | "
                    f"vs craft-v11.json: wr={ev_c['winrate']*100:.1f}% place={ev_c['mean_place']:.2f} 1st={ev_c['first']*100:.1f}% ({ev_c['sec']:.1f}s)",
                    flush=True,
                )
                if avg_wr > best_avg_wr:
                    best_avg_wr = avg_wr
                    torch.save(
                        {"config": cfg.to_dict(), "model_state": model.state_dict(), "update": update,
                         "eval_practice": ev_p, "eval_craft": ev_c},
                        out_dir / "best_rl.pt",
                    )
                    export_pacnet(model, out_dir / "best_rl.pacnet")
                    print(f"  -> Saved new best_rl.pt (avg_wr={avg_wr*100:.1f}%)", flush=True)
                save(update, ev_p, ev_c)
            else:
                save(update)
    finally:
        publish_boat_manifest(args.updates, stop=True)
        pool.shutdown()
        if gpu_pool is not None:
            gpu_pool.close()
    total_min = (time.perf_counter() - t_start) / 60.0
    print(
        f"Milestone 2 Pure-Rust RL complete in {total_min:.1f} min "
        f"({total_episodes:,} episodes, {total_decisions:,} decisions) | best avg_wr={best_avg_wr*100:.1f}%"
    )


if __name__ == "__main__":
    main()
