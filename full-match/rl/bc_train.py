"""Milestone 1: Craft BC/DAgger collector (packed CSR), EntityPolicy trainer, ONNX exporter, and evaluator.

Uses packed CSR (ragged) arrays for variable-length entities and legal actions (~10x less RAM
than dense padded arrays) and action-length bucketed batching for fast GPU/MPS training.

Examples:
  # 1. Collect 4,000 Craft episodes (500 lobbies x 8 seats) via multi-threaded Rust BatchEnv
  python3 full-match/rl/bc_train.py collect \
      --games 4000 --envs 32 --threads 0 --all-seats --out .full-build/m1/bc_4000.npz

  # 2. Train EntityPolicy on CUDA (bf16) or MPS (fp32)
  python3 full-match/rl/bc_train.py train \
      --data .full-build/m1/bc_4000.npz --epochs 12 --batch-size 1024 --out .full-build/m1/bc_model.pt

  # 3. Export to ONNX and verify numerical parity
  python3 full-match/rl/bc_train.py export-onnx \
      --checkpoint .full-build/m1/bc_model.pt --out .full-build/m1/bc_model.onnx

  # 4. Evaluate full-seat neural policy vs Craft on fresh seeds (zero Craft assistance)
  python3 full-match/rl/bc_train.py eval \
      --checkpoint .full-build/m1/bc_model.pt --games 128 --envs 32 --threads 0 --stateless --greedy
"""
from __future__ import annotations

import argparse
import os
from pathlib import Path
import sys
import time
from typing import Dict, List, Optional

import numpy as np
import torch
import torch.nn.functional as F

_THIS_DIR = Path(__file__).resolve().parent
if str(_THIS_DIR) not in sys.path:
    sys.path.insert(0, str(_THIS_DIR))

from batch_env import BatchEnv, BatchObs  # noqa: E402
from entity_model import EntityPolicy, ModelConfig, count_parameters  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]


def resolve_threads(requested: int, num_envs: int) -> int:
    if requested > 0:
        return min(requested, num_envs)
    return max(1, min(os.cpu_count() or 4, num_envs))


def select_device(requested: str = "auto") -> torch.device:
    if requested != "auto":
        dev = torch.device(requested)
    elif torch.cuda.is_available():
        dev = torch.device("cuda")
    elif getattr(torch.backends, "mps", None) and torch.backends.mps.is_available():
        dev = torch.device("mps")
    else:
        dev = torch.device("cpu")
    if dev.type == "cuda":
        # Prevent PyTorch OpenMP from spawning 100+ threads on high-core hosts
        # and starving Rust BatchEnv worker threads.
        torch.set_num_threads(1)
    return dev


def obs_to_tensors(obs: BatchObs, device: torch.device) -> Dict[str, torch.Tensor]:
    max_e = max(1, int(obs.entity_count.max()))
    max_a = max(1, int(obs.action_count.max()))
    return {
        "global_obs": torch.from_numpy(obs.global_obs).to(device),
        "entities": torch.from_numpy(obs.entities[:, :max_e, :]).to(device),
        "entity_group": torch.from_numpy(obs.entity_group[:, :max_e]).to(device=device, dtype=torch.long),
        "entity_mask": torch.from_numpy(obs.entity_mask()[:, :max_e]).to(device),
        "action_feats": torch.from_numpy(obs.action_feats[:, :max_a, :]).to(device),
        "action_kind": torch.from_numpy(obs.action_kind[:, :max_a]).to(device=device, dtype=torch.long),
        "action_entity_idx": torch.from_numpy(obs.action_entity_idx[:, :max_a]).to(device=device, dtype=torch.long),
        "action_target_hex": torch.from_numpy(obs.action_target_hex[:, :max_a]).to(device=device, dtype=torch.long),
        "action_mask": torch.from_numpy(obs.action_mask()[:, :max_a]).to(device),
    }


def cmd_collect(args: argparse.Namespace) -> None:
    """Collect Craft teacher trajectories (pure BC or DAgger, 1-seat or all-8-seats) in packed CSR format."""
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    threads = resolve_threads(args.threads, args.envs)

    policy_model = None
    device = select_device(args.device)
    if args.checkpoint:
        ckpt = torch.load(args.checkpoint, map_location=device, weights_only=False)
        policy_model = EntityPolicy(ModelConfig.from_dict(ckpt["config"])).to(device)
        policy_model.load_state_dict(ckpt["model_state"])
        policy_model.eval()

    rng = np.random.default_rng(args.seed)
    all_seats = bool(args.all_seats)
    ep_steps: List[List[List[dict]]] = [[[] for _ in range(8)] for _ in range(args.envs)]
    completed_records: List[dict] = []
    completed_episodes = 0
    completed_lobbies = 0
    placements: List[int] = []
    t0 = time.perf_counter()

    with BatchEnv(
        args.envs,
        threads,
        opponent_policy=args.teacher,
        auto_reset=True,
        record_teacher=True,
        all_seats=all_seats,
    ) as env:
        obs = env.reset(np.arange(args.seed, args.seed + args.envs, dtype=np.int64))
        hidden = policy_model.init_hidden(args.envs, device) if policy_model is not None else None
        while completed_episodes < args.games:
            t_actions = np.clip(obs.teacher_action, 0, np.maximum(obs.action_count - 1, 0)).astype(np.int32)
            t_steer = obs.teacher_steer.copy()

            if policy_model is not None:
                h_in = None if args.stateless else hidden
                p_act, p_steer, _, hidden = policy_model.act(
                    obs_to_tensors(obs, device), hidden=h_in, greedy=False, temperature=1.0
                )
                p_act_np = p_act.cpu().numpy().astype(np.int32)
                p_steer_np = p_steer.cpu().numpy().astype(np.float32)
                use_teacher = rng.random(args.envs) < args.beta
                actions = np.where(use_teacher, t_actions, p_act_np).astype(np.int32)
                steer = np.where(use_teacher[:, None], t_steer, p_steer_np).astype(np.float32)
            else:
                actions = t_actions
                steer = t_steer

            for i in range(args.envs):
                n_act = int(obs.action_count[i])
                n_ent = int(obs.entity_count[i])
                t_act = int(t_actions[i])
                s_idx = int(obs.seat[i]) if all_seats else 0
                if n_act <= 1:
                    continue
                ep_steps[i][s_idx].append(
                    {
                        "global_obs": obs.global_obs[i].copy(),
                        "entities": obs.entities[i, :n_ent].astype(np.float16, copy=True),
                        "entity_group": obs.entity_group[i, :n_ent].astype(np.int8, copy=True),
                        "action_feats": obs.action_feats[i, :n_act].astype(np.float16, copy=True),
                        "action_kind": obs.action_kind[i, :n_act].astype(np.int8, copy=True),
                        "action_entity_idx": obs.action_entity_idx[i, :n_act].astype(np.int16, copy=True),
                        "action_target_hex": obs.action_target_hex[i, :n_act].astype(np.int8, copy=True),
                        "teacher_action": t_act,
                        "teacher_steer": t_steer[i].copy(),
                        "round_result": int(obs.round_result[i]),
                        "round_hp_delta": float(obs.round_hp_delta[i]),
                    }
                )

            obs = env.step(actions, steer)

            for i in range(args.envs):
                if obs.done[i] == 1:
                    if hidden is not None:
                        hidden[i].zero_()
                    completed_lobbies += 1
                    seats_to_flush = range(8) if all_seats else [0]
                    for s_idx in seats_to_flush:
                        if not ep_steps[i][s_idx]:
                            continue
                        place = int(obs.all_placements[i, s_idx]) if all_seats else int(obs.placement[i])
                        ep_id = completed_episodes
                        placements.append(place)
                        for rec in ep_steps[i][s_idx]:
                            rec["placement"] = place
                            rec["episode_id"] = ep_id
                            completed_records.append(rec)
                        ep_steps[i][s_idx].clear()
                        completed_episodes += 1
                        if completed_episodes >= args.games:
                            break
                    if completed_episodes >= args.games:
                        break

    dt = time.perf_counter() - t0
    n = len(completed_records)
    if n == 0:
        raise RuntimeError("No training decisions collected.")

    # Pack into flat CSR arrays (zero padding waste).
    entity_count = np.array([r["entities"].shape[0] for r in completed_records], dtype=np.int16)
    action_count = np.array([r["action_feats"].shape[0] for r in completed_records], dtype=np.int16)
    entity_offsets = np.zeros(n + 1, dtype=np.int64)
    action_offsets = np.zeros(n + 1, dtype=np.int64)
    np.cumsum(entity_count, out=entity_offsets[1:])
    np.cumsum(action_count, out=action_offsets[1:])

    global_obs = np.stack([r["global_obs"] for r in completed_records], axis=0).astype(np.float32)
    entities_flat = np.concatenate([r["entities"] for r in completed_records], axis=0)
    entity_group_flat = np.concatenate([r["entity_group"] for r in completed_records], axis=0)
    action_feats_flat = np.concatenate([r["action_feats"] for r in completed_records], axis=0)
    action_kind_flat = np.concatenate([r["action_kind"] for r in completed_records], axis=0)
    action_entity_idx_flat = np.concatenate([r["action_entity_idx"] for r in completed_records], axis=0)
    action_target_hex_flat = np.concatenate([r["action_target_hex"] for r in completed_records], axis=0)
    teacher_action = np.array([r["teacher_action"] for r in completed_records], dtype=np.int16)
    teacher_steer = np.stack([r["teacher_steer"] for r in completed_records], axis=0).astype(np.float32)
    placement = np.array([r["placement"] for r in completed_records], dtype=np.int8)
    round_result = np.array([r["round_result"] for r in completed_records], dtype=np.int8)
    round_hp_delta = np.array([r["round_hp_delta"] for r in completed_records], dtype=np.float32)
    episode_id = np.array([r["episode_id"] for r in completed_records], dtype=np.int32)

    np.savez_compressed(
        out_path,
        format_version=np.array(2, dtype=np.int32),
        global_obs=global_obs,
        entities_flat=entities_flat,
        entity_group_flat=entity_group_flat,
        entity_offsets=entity_offsets,
        entity_count=entity_count,
        action_feats_flat=action_feats_flat,
        action_kind_flat=action_kind_flat,
        action_entity_idx_flat=action_entity_idx_flat,
        action_target_hex_flat=action_target_hex_flat,
        action_offsets=action_offsets,
        action_count=action_count,
        teacher_action=teacher_action,
        teacher_steer=teacher_steer,
        placement=placement,
        round_result=round_result,
        round_hp_delta=round_hp_delta,
        episode_id=episode_id,
    )
    size_mb = out_path.stat().st_size / (1024 * 1024)
    avg_a = float(action_count.mean())
    avg_e = float(entity_count.mean())
    print(
        f"Collected {completed_episodes} episodes from {completed_lobbies} lobbies "
        f"({n:,} decisions, avg_e={avg_e:.1f}, avg_a={avg_a:.1f}) in {dt:.2f}s "
        f"({completed_episodes / dt:.2f} ep/s, {threads} threads) | "
        f"mean placement: {np.mean(placements):.2f} | saved {out_path} ({size_mb:.1f} MB CSR)"
    )


def _load_csr_dataset(path: str) -> dict:
    """Load a CSR dataset from either a Rust-emitted `.npy` directory or a `.npz` archive."""
    p = Path(path)
    if p.is_dir():
        keys = [
            "global_obs",
            "entities_flat",
            "entity_group_flat",
            "entity_offsets",
            "entity_count",
            "action_feats_flat",
            "action_kind_flat",
            "action_entity_idx_flat",
            "action_target_hex_flat",
            "action_offsets",
            "action_count",
            "teacher_action",
            "teacher_steer",
            "placement",
            "round_result",
            "round_hp_delta",
            "episode_id",
        ]
        return {k: np.load(p / f"{k}.npy", mmap_mode="r") for k in keys}
    raw = np.load(path)
    if "entities_flat" in raw.files:
        return {k: raw[k] for k in raw.files if k != "format_version"}
    # Legacy dense -> CSR conversion
    ec = raw["entity_count"].astype(np.int16)
    ac = raw["action_count"].astype(np.int16)
    n = len(ec)
    e_off = np.zeros(n + 1, dtype=np.int64)
    a_off = np.zeros(n + 1, dtype=np.int64)
    np.cumsum(ec, out=e_off[1:])
    np.cumsum(ac, out=a_off[1:])
    ent = raw["entities"]
    eg = raw["entity_group"]
    af = raw["action_feats"]
    ak = raw["action_kind"]
    ae = raw["action_entity_idx"]
    ah = raw["action_target_hex"]
    e_mask = np.arange(ent.shape[1])[None, :] < ec[:, None]
    a_mask = np.arange(af.shape[1])[None, :] < ac[:, None]
    return {
        "global_obs": raw["global_obs"],
        "entities_flat": ent[e_mask],
        "entity_group_flat": eg[e_mask],
        "entity_offsets": e_off,
        "entity_count": ec,
        "action_feats_flat": af[a_mask],
        "action_kind_flat": ak[a_mask],
        "action_entity_idx_flat": ae[a_mask],
        "action_target_hex_flat": ah[a_mask],
        "action_offsets": a_off,
        "action_count": ac,
        "teacher_action": raw["teacher_action"],
        "teacher_steer": raw["teacher_steer"],
        "placement": raw["placement"],
        "round_result": raw["round_result"],
        "round_hp_delta": raw["round_hp_delta"],
        "episode_id": raw["episode_id"] if "episode_id" in raw.files else np.zeros(n, dtype=np.int32),
    }


def _load_datasets(paths: List[str]) -> dict:
    loaded = [_load_csr_dataset(p) for p in paths]
    if len(loaded) == 1:
        return loaded[0]
    ep_offset = 0
    for d in loaded:
        ep = d["episode_id"].astype(np.int32) + ep_offset
        ep_offset = int(ep.max()) + 1
        d["episode_id"] = ep
    ec = np.concatenate([d["entity_count"] for d in loaded], axis=0)
    ac = np.concatenate([d["action_count"] for d in loaded], axis=0)
    e_off = np.zeros(len(ec) + 1, dtype=np.int64)
    a_off = np.zeros(len(ac) + 1, dtype=np.int64)
    np.cumsum(ec, out=e_off[1:])
    np.cumsum(ac, out=a_off[1:])
    out = {
        "entity_count": ec,
        "action_count": ac,
        "entity_offsets": e_off,
        "action_offsets": a_off,
    }
    for k in loaded[0]:
        if k not in out:
            out[k] = np.concatenate([d[k] for d in loaded], axis=0)
    return out


def _gather_csr_batch(data: dict, indices: np.ndarray, device: torch.device) -> Dict[str, torch.Tensor]:
    """Pack a batch of CSR samples into dense [B, max_e, ...] and [B, max_a, ...] tensors."""
    b = len(indices)
    ec = data["entity_count"][indices].astype(np.int64)
    ac = data["action_count"][indices].astype(np.int64)
    max_e = max(1, int(ec.max()))
    max_a = max(1, int(ac.max()))
    e_dim = data["entities_flat"].shape[1]
    a_dim = data["action_feats_flat"].shape[1]

    e_starts = data["entity_offsets"][indices]
    a_starts = data["action_offsets"][indices]

    entities = np.zeros((b, max_e, e_dim), dtype=np.float16)
    entity_group = np.full((b, max_e), -1, dtype=np.int8)
    action_feats = np.zeros((b, max_a, a_dim), dtype=np.float16)
    action_kind = np.full((b, max_a), -1, dtype=np.int8)
    action_entity_idx = np.full((b, max_a), -1, dtype=np.int16)
    action_target_hex = np.full((b, max_a), -1, dtype=np.int8)

    ef = data["entities_flat"]
    eg = data["entity_group_flat"]
    af = data["action_feats_flat"]
    ak = data["action_kind_flat"]
    ae = data["action_entity_idx_flat"]
    ah = data["action_target_hex_flat"]

    for row in range(b):
        ne = int(ec[row])
        if ne > 0:
            s = int(e_starts[row])
            entities[row, :ne] = ef[s : s + ne]
            entity_group[row, :ne] = eg[s : s + ne]
        na = int(ac[row])
        if na > 0:
            s = int(a_starts[row])
            action_feats[row, :na] = af[s : s + na]
            action_kind[row, :na] = ak[s : s + na]
            action_entity_idx[row, :na] = ae[s : s + na]
            action_target_hex[row, :na] = ah[s : s + na]

    e_mask = np.arange(max_e, dtype=np.int64)[None, :] < ec[:, None]
    a_mask = np.arange(max_a, dtype=np.int64)[None, :] < ac[:, None]

    nb = device.type == "cuda"
    return {
        "global_obs": torch.from_numpy(data["global_obs"][indices]).to(device, non_blocking=nb),
        "entities": torch.from_numpy(entities).to(device=device, dtype=torch.float32, non_blocking=nb),
        "entity_group": torch.from_numpy(entity_group).to(device=device, dtype=torch.long, non_blocking=nb),
        "entity_mask": torch.from_numpy(e_mask).to(device, non_blocking=nb),
        "action_feats": torch.from_numpy(action_feats).to(device=device, dtype=torch.float32, non_blocking=nb),
        "action_kind": torch.from_numpy(action_kind).to(device=device, dtype=torch.long, non_blocking=nb),
        "action_entity_idx": torch.from_numpy(action_entity_idx).to(device=device, dtype=torch.long, non_blocking=nb),
        "action_target_hex": torch.from_numpy(action_target_hex).to(device=device, dtype=torch.long, non_blocking=nb),
        "action_mask": torch.from_numpy(a_mask).to(device, non_blocking=nb),
        "teacher_action": torch.from_numpy(data["teacher_action"][indices].astype(np.int64)).to(device, non_blocking=nb),
        "teacher_steer": torch.from_numpy(data["teacher_steer"][indices]).to(device, non_blocking=nb),
        "placement": torch.from_numpy((data["placement"][indices] - 1).astype(np.int64)).to(device, non_blocking=nb),
        "round_result": torch.from_numpy((data["round_result"][indices] + 1).astype(np.int64)).to(device, non_blocking=nb),
        "round_hp_delta": torch.from_numpy(data["round_hp_delta"][indices]).to(device, non_blocking=nb),
    }


def _bucketed_batches(
    indices: np.ndarray,
    action_counts: np.ndarray,
    batch_size: int,
    rng: np.random.Generator,
    shuffle: bool = True,
) -> List[np.ndarray]:
    if shuffle:
        keys = action_counts[indices].astype(np.float32) + rng.uniform(-6.0, 6.0, size=len(indices))
        ordered = indices[np.argsort(keys, kind="mergesort")]
    else:
        ordered = indices[np.argsort(action_counts[indices], kind="mergesort")]
    batches = [ordered[start : start + batch_size] for start in range(0, len(ordered), batch_size)]
    if shuffle:
        perm = rng.permutation(len(batches))
        batches = [batches[i] for i in perm]
    return batches


def _compute_bc_loss(
    model: EntityPolicy,
    batch: Dict[str, torch.Tensor],
    hidden: Optional[torch.Tensor] = None,
    label_smoothing: float = 0.0,
):
    out = model(
        global_obs=batch["global_obs"],
        entities=batch["entities"],
        entity_group=batch["entity_group"],
        entity_mask=batch["entity_mask"],
        action_feats=batch["action_feats"],
        action_kind=batch["action_kind"],
        action_entity_idx=batch["action_entity_idx"],
        action_target_hex=batch["action_target_hex"],
        action_mask=batch["action_mask"],
        hidden=hidden,
    )
    target_act = batch["teacher_action"]
    target_kind = torch.gather(batch["action_kind"], 1, target_act.unsqueeze(1)).squeeze(1).clamp(
        0, model.cfg.num_action_kinds - 1
    )

    kind_nll = -torch.gather(out["kind_log_probs"], 1, target_kind.unsqueeze(1)).squeeze(1)
    if label_smoothing > 0.0:
        kmask = out["kind_legal_mask"].float()
        klp = out["kind_log_probs"].clamp(min=-20.0)
        kind_uniform = -(klp * kmask).sum(dim=-1) / kmask.sum(dim=-1).clamp(min=1.0)
        kind_nll = ((1.0 - label_smoothing) * kind_nll + label_smoothing * kind_uniform).mean()
    else:
        kind_nll = kind_nll.mean()
    within_nll = -torch.gather(out["within_kind_log_probs"], 1, target_act.unsqueeze(1)).squeeze(1).mean()

    is_steer = target_kind == 15
    if is_steer.any():
        steer_loss = F.mse_loss(out["steer_mean"][is_steer], batch["teacher_steer"][is_steer])
    else:
        steer_loss = torch.zeros((), device=kind_nll.device)

    place_loss = F.cross_entropy(out["placement_logits"], batch["placement"].clamp(0, 7))
    round_loss = F.cross_entropy(out["round_result_logits"], batch["round_result"].clamp(0, 2))
    hp_loss = F.smooth_l1_loss(out["hp_delta_pred"], batch["round_hp_delta"] / 20.0)

    loss = kind_nll + within_nll + 0.2 * steer_loss + 0.25 * place_loss + 0.1 * round_loss + 0.05 * hp_loss

    with torch.no_grad():
        pred_joint = out["joint_log_probs"].argmax(dim=-1)
        pred_kind = out["kind_log_probs"].argmax(dim=-1)
        joint_acc = (pred_joint == target_act).float().mean().item()
        kind_acc = (pred_kind == target_kind).float().mean().item()
        same_kind_mask = batch["action_mask"] & (batch["action_kind"] == target_kind.unsqueeze(1))
        multi_opt = same_kind_mask.sum(dim=1) > 1
        if multi_opt.any():
            masked_opt = out["within_kind_log_probs"].masked_fill(~same_kind_mask, -1e4)
            cond_acc = (masked_opt.argmax(dim=-1)[multi_opt] == target_act[multi_opt]).float().mean().item()
        else:
            cond_acc = 1.0

    return loss, out["next_hidden"], {
        "loss": loss.item(),
        "kind_nll": kind_nll.item(),
        "within_nll": within_nll.item(),
        "place_loss": place_loss.item(),
        "joint_acc": joint_acc,
        "kind_acc": kind_acc,
        "cond_acc": cond_acc,
    }


def _build_chunks(ep_ids: np.ndarray, allowed_eps: set, seq_len: int) -> np.ndarray:
    chunks = []
    n = len(ep_ids)
    i = 0
    while i < n:
        ep = int(ep_ids[i])
        j = i
        while j < n and int(ep_ids[j]) == ep:
            j += 1
        if ep in allowed_eps:
            for start in range(i, j, seq_len):
                end = min(start + seq_len, j)
                if end - start == seq_len:
                    chunks.append(np.arange(start, end, dtype=np.int64))
                elif end - start >= max(2, seq_len // 2):
                    chunks.append(np.arange(end - seq_len, end, dtype=np.int64))
        i = j
    return np.asarray(chunks, dtype=np.int64)


def cmd_train(args: argparse.Namespace) -> None:
    device = select_device(args.device)
    data = _load_datasets(args.data)
    n = data["global_obs"].shape[0]
    ep_ids = data["episode_id"]
    unique_eps = np.unique(ep_ids)

    rng = np.random.default_rng(args.seed)
    perm_eps = rng.permutation(unique_eps)
    val_ep_count = max(1, int(len(unique_eps) * 0.10))
    val_eps = set(int(e) for e in perm_eps[:val_ep_count])
    train_eps = set(int(e) for e in perm_eps[val_ep_count:])
    if not train_eps:
        train_eps = val_eps

    seq_len = max(1, args.seq_len)
    action_counts = data["action_count"]
    if seq_len == 1:
        train_idx = np.where(np.isin(ep_ids, list(train_eps)))[0].astype(np.int64)
        val_idx = np.where(np.isin(ep_ids, list(val_eps)))[0].astype(np.int64)
        val_batches = _bucketed_batches(val_idx, action_counts, args.batch_size, rng, shuffle=False)
        train_chunks = None
        val_chunks = None
        chunk_bs = args.batch_size
    else:
        train_chunks = _build_chunks(ep_ids, train_eps, seq_len)
        val_chunks = _build_chunks(ep_ids, val_eps, seq_len)
        train_idx = None
        val_batches = None
        chunk_bs = max(1, args.batch_size // seq_len)

    cfg = ModelConfig(
        global_dim=int(data["global_obs"].shape[1]),
        entity_dim=int(data["entities_flat"].shape[1]),
        action_feat_dim=int(data["action_feats_flat"].shape[1]),
        d_model=args.d_model,
        n_heads=args.n_heads,
        n_layers=args.n_layers,
    )
    torch.manual_seed(args.seed)
    model = EntityPolicy(cfg).to(device)
    if args.init_checkpoint:
        init_ckpt = torch.load(args.init_checkpoint, map_location=device, weights_only=False)
        src_sd = init_ckpt["model_state"]
        dst_sd = model.state_dict()
        for k, v in list(src_sd.items()):
            if k in dst_sd and v.ndim == 2 and dst_sd[k].ndim == 2 and v.shape[0] == dst_sd[k].shape[0] and v.shape[1] < dst_sd[k].shape[1]:
                padded = torch.zeros_like(dst_sd[k])
                padded[:, :v.shape[1]] = v
                src_sd[k] = padded
                print(f"  Zero-padded {k}: {tuple(v.shape)} -> {tuple(padded.shape)}")
        model.load_state_dict(src_sd)
        print(f"Initialized weights from {args.init_checkpoint}")

    # Enable bf16 autocast on CUDA by default (MPS runs faster in fp32 for masked logsumexp).
    use_amp = (not args.no_amp) and device.type == "cuda"
    amp_dtype = torch.bfloat16
    raw_model = model
    if args.compile and device.type == "cuda":
        model = torch.compile(model)

    ram_mb = sum(v.nbytes for v in data.values()) / (1024 * 1024)
    n_train_items = len(train_idx) if seq_len == 1 else len(train_chunks)
    n_val_items = len(val_idx) if seq_len == 1 else len(val_chunks)
    print(
        f"Training EntityPolicy ({count_parameters(raw_model):,} params) on {device} "
        f"(amp={use_amp}, csr_ram={ram_mb:.0f} MB) | eps={len(train_eps)}/{len(val_eps)} "
        f"items={n_train_items:,}/{n_val_items:,} seq_len={seq_len} bs={args.batch_size} epochs={args.epochs}"
    )

    opt = torch.optim.AdamW(raw_model.parameters(), lr=args.lr, weight_decay=args.weight_decay)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=args.epochs, eta_min=args.lr * 0.05)

    best_val_acc = -1.0
    best_val_loss = float("inf")
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    history = []

    for epoch in range(1, args.epochs + 1):
        t0 = time.perf_counter()
        model.train()
        tr_metrics: Dict[str, List[float]] = {k: [] for k in ("loss", "joint_acc", "kind_acc", "cond_acc", "place_loss")}

        if seq_len == 1:
            train_batches = _bucketed_batches(train_idx, action_counts, args.batch_size, rng, shuffle=True)
            for idx_arr in train_batches:
                batch = _gather_csr_batch(data, idx_arr, device)
                opt.zero_grad(set_to_none=True)
                with torch.amp.autocast(device_type=device.type, dtype=amp_dtype, enabled=use_amp):
                    step_loss, _, m = _compute_bc_loss(model, batch, hidden=None, label_smoothing=args.label_smoothing)
                step_loss.backward()
                torch.nn.utils.clip_grad_norm_(raw_model.parameters(), 1.0)
                opt.step()
                for k in tr_metrics:
                    tr_metrics[k].append(m[k])
        else:
            order = rng.permutation(len(train_chunks))
            for start in range(0, len(order), chunk_bs):
                win = train_chunks[order[start : start + chunk_bs]]
                opt.zero_grad(set_to_none=True)
                hidden = raw_model.init_hidden(len(win), device)
                total_loss = torch.zeros((), device=device)
                with torch.amp.autocast(device_type=device.type, dtype=amp_dtype, enabled=use_amp):
                    for t in range(seq_len):
                        batch = _gather_csr_batch(data, win[:, t], device)
                        step_loss, hidden, m = _compute_bc_loss(model, batch, hidden=hidden, label_smoothing=args.label_smoothing)
                        total_loss = total_loss + step_loss
                        for k in tr_metrics:
                            tr_metrics[k].append(m[k])
                (total_loss / seq_len).backward()
                torch.nn.utils.clip_grad_norm_(raw_model.parameters(), 1.0)
                opt.step()
        sched.step()

        model.eval()
        va_metrics: Dict[str, List[float]] = {k: [] for k in ("loss", "joint_acc", "kind_acc", "cond_acc", "place_loss")}
        with torch.no_grad(), torch.amp.autocast(device_type=device.type, dtype=amp_dtype, enabled=use_amp):
            if seq_len == 1:
                for idx_arr in val_batches:
                    batch = _gather_csr_batch(data, idx_arr, device)
                    _, _, m = _compute_bc_loss(model, batch, hidden=None)
                    for k in va_metrics:
                        va_metrics[k].append(m[k])
            else:
                for start in range(0, len(val_chunks), chunk_bs):
                    win = val_chunks[start : start + chunk_bs]
                    hidden = raw_model.init_hidden(len(win), device)
                    for t in range(seq_len):
                        batch = _gather_csr_batch(data, win[:, t], device)
                        _, hidden, m = _compute_bc_loss(model, batch, hidden=hidden)
                        for k in va_metrics:
                            va_metrics[k].append(m[k])

        row = {
            "epoch": epoch,
            "sec": round(time.perf_counter() - t0, 2),
            "train_loss": float(np.mean(tr_metrics["loss"])),
            "train_joint_acc": float(np.mean(tr_metrics["joint_acc"])),
            "val_loss": float(np.mean(va_metrics["loss"])),
            "val_joint_acc": float(np.mean(va_metrics["joint_acc"])),
            "val_kind_acc": float(np.mean(va_metrics["kind_acc"])),
            "val_cond_acc": float(np.mean(va_metrics["cond_acc"])),
            "val_place_loss": float(np.mean(va_metrics["place_loss"])),
        }
        history.append(row)
        print(
            f"Epoch {epoch:02d}/{args.epochs} ({row['sec']:.1f}s) | "
            f"tr_loss={row['train_loss']:.3f} tr_acc={row['train_joint_acc']*100:.1f}% | "
            f"val_loss={row['val_loss']:.3f} val_acc={row['val_joint_acc']*100:.1f}% "
            f"(kind={row['val_kind_acc']*100:.1f}%, ptr={row['val_cond_acc']*100:.1f}%)"
        )
        improved = (row["val_loss"] < best_val_loss) if args.save_by_loss else (row["val_joint_acc"] > best_val_acc)
        if improved:
            best_val_acc = max(best_val_acc, row["val_joint_acc"])
            best_val_loss = min(best_val_loss, row["val_loss"])
            torch.save(
                {
                    "config": cfg.to_dict(),
                    "model_state": raw_model.state_dict(),
                    "best_val_acc": best_val_acc,
                    "best_val_loss": best_val_loss,
                    "history": history,
                },
                out_path,
            )

    print(f"Saved best checkpoint (val_joint_acc={best_val_acc*100:.1f}%) to {out_path}")


class _OnnxWrapper(torch.nn.Module):
    def __init__(self, model: EntityPolicy):
        super().__init__()
        self.model = model

    def forward(
        self,
        global_obs,
        entities,
        entity_group,
        entity_mask,
        action_feats,
        action_kind,
        action_entity_idx,
        action_target_hex,
        action_mask,
        hidden,
    ):
        out = self.model(
            global_obs=global_obs,
            entities=entities,
            entity_group=entity_group,
            entity_mask=entity_mask,
            action_feats=action_feats,
            action_kind=action_kind,
            action_entity_idx=action_entity_idx,
            action_target_hex=action_target_hex,
            action_mask=action_mask,
            hidden=hidden,
        )
        return out["joint_log_probs"], out["steer_mean"], out["placement_logits"], out["next_hidden"]


def cmd_export_onnx(args: argparse.Namespace) -> None:
    import onnxruntime as ort

    ckpt = torch.load(args.checkpoint, map_location="cpu", weights_only=False)
    cfg = ModelConfig.from_dict(ckpt["config"])
    model = EntityPolicy(cfg)
    model.load_state_dict(ckpt["model_state"])
    model.eval()
    wrapper = _OnnxWrapper(model)

    b, e, a = 4, 32, 64
    dummy = (
        torch.randn(b, cfg.global_dim),
        torch.randn(b, e, cfg.entity_dim),
        torch.zeros(b, e, dtype=torch.long),
        torch.ones(b, e, dtype=torch.bool),
        torch.randn(b, a, cfg.action_feat_dim),
        torch.arange(a, dtype=torch.long).remainder(cfg.num_action_kinds).unsqueeze(0).expand(b, a).clone(),
        torch.zeros(b, a, dtype=torch.long),
        torch.zeros(b, a, dtype=torch.long),
        torch.ones(b, a, dtype=torch.bool),
        torch.zeros(b, cfg.d_model),
    )
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    input_names = [
        "global_obs", "entities", "entity_group", "entity_mask",
        "action_feats", "action_kind", "action_entity_idx", "action_target_hex",
        "action_mask", "hidden",
    ]
    output_names = ["joint_log_probs", "steer_mean", "placement_logits", "next_hidden"]
    torch.onnx.export(
        wrapper,
        dummy,
        str(out_path),
        input_names=input_names,
        output_names=output_names,
        dynamic_axes={
            "global_obs": {0: "B"},
            "entities": {0: "B", 1: "E"},
            "entity_group": {0: "B", 1: "E"},
            "entity_mask": {0: "B", 1: "E"},
            "action_feats": {0: "B", 1: "A"},
            "action_kind": {0: "B", 1: "A"},
            "action_entity_idx": {0: "B", 1: "A"},
            "action_target_hex": {0: "B", 1: "A"},
            "action_mask": {0: "B", 1: "A"},
            "hidden": {0: "B"},
            "joint_log_probs": {0: "B", 1: "A"},
            "steer_mean": {0: "B"},
            "placement_logits": {0: "B"},
            "next_hidden": {0: "B"},
        },
        opset_version=18,
        dynamo=False,
    )

    with torch.no_grad():
        pt_out = wrapper(*dummy)
    sess = ort.InferenceSession(str(out_path), providers=["CPUExecutionProvider"])
    ort_out = sess.run(output_names, {k: v.numpy() for k, v in zip(input_names, dummy)})
    a_mask = dummy[8].numpy()
    diffs = [
        float(np.max(np.abs(pt_out[0].numpy()[a_mask] - ort_out[0][a_mask]))),
        float(np.max(np.abs(pt_out[1].numpy() - ort_out[1]))),
        float(np.max(np.abs(pt_out[2].numpy() - ort_out[2]))),
        float(np.max(np.abs(pt_out[3].numpy() - ort_out[3]))),
    ]
    max_diff = max(diffs)
    size_mb = out_path.stat().st_size / (1024 * 1024)
    print(f"Exported ONNX to {out_path} ({size_mb:.2f} MB) | max abs diff vs PyTorch: {max_diff:.2e}")


def cmd_eval(args: argparse.Namespace) -> None:
    """Evaluate a trained EntityPolicy playing a full seat end-to-end against Craft."""
    device = select_device(args.device)
    threads = resolve_threads(args.threads, args.envs)
    ckpt = torch.load(args.checkpoint, map_location=device, weights_only=False)
    cfg = ModelConfig.from_dict(ckpt["config"])
    model = EntityPolicy(cfg).to(device)
    model.load_state_dict(ckpt["model_state"])
    model.eval()

    placements: List[int] = []
    completed = 0
    decisions = 0
    t0 = time.perf_counter()

    with BatchEnv(
        args.envs,
        threads,
        opponent_policy=args.opponent,
        auto_reset=True,
        record_teacher=False,
    ) as env:
        obs = env.reset(np.arange(args.seed, args.seed + args.envs, dtype=np.int64))
        hidden = model.init_hidden(args.envs, device)
        max_moves = int(getattr(args, "max_moves_per_stage", 4))
        move_budget = np.zeros(args.envs, dtype=np.int32)
        last_stage = obs.stage.copy()
        env_arange = np.arange(args.envs)
        with torch.inference_mode():
            while completed < args.games:
                changed = obs.stage != last_stage
                if np.any(changed):
                    move_budget[changed] = 0
                    last_stage[:] = obs.stage
                tensors = obs_to_tensors(obs, device)
                if max_moves > 0:
                    over = move_budget >= max_moves
                    if np.any(over):
                        over_t = torch.from_numpy(over).to(device)
                        is_move = tensors["action_kind"] == 5
                        has_other = (tensors["action_mask"] & ~is_move).any(dim=1)
                        mask_move = over_t & has_other
                        tensors["action_mask"] = tensors["action_mask"] & ~(mask_move.unsqueeze(1) & is_move)
                h_in = None if args.stateless else hidden
                act, steer, _, hidden = model.act(
                    tensors, hidden=h_in, greedy=args.greedy, temperature=args.temperature
                )
                act_np = act.cpu().numpy().astype(np.int32)
                if max_moves > 0:
                    move_budget[obs.action_kind[env_arange, act_np] == 5] += 1
                obs = env.step(act_np, steer.cpu().numpy().astype(np.float32))
                decisions += args.envs
                done_mask = obs.done == 1
                if np.any(done_mask):
                    for idx in np.where(done_mask)[0]:
                        placements.append(int(obs.placement[idx]))
                        hidden[idx].zero_()
                        move_budget[idx] = 0
                        completed += 1
                        if completed >= args.games:
                            break

    dt = time.perf_counter() - t0
    p_arr = np.array(placements[: args.games], dtype=np.float32)
    winrate = float(np.mean((8.0 - p_arr) / 7.0))
    top4 = float(np.mean(p_arr <= 4))
    first = float(np.mean(p_arr == 1))
    print(
        f"Eval {len(p_arr)} full-seat games ({decisions} decisions) in {dt:.2f}s "
        f"({len(p_arr)/dt:.2f} games/s) vs {args.opponent} | "
        f"mean_place={p_arr.mean():.2f} | pairwise_winrate={winrate*100:.1f}% | "
        f"top4={top4*100:.1f}% | 1st={first*100:.1f}%"
    )


def main() -> None:
    parser = argparse.ArgumentParser(description="Milestone 1: EntityPolicy BC/DAgger/ONNX/Eval.")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_col = sub.add_parser("collect")
    p_col.add_argument("--games", type=int, default=1000)
    p_col.add_argument("--envs", type=int, default=32)
    p_col.add_argument("--threads", type=int, default=0, help="0 = auto-detect CPU cores.")
    p_col.add_argument("--seed", type=int, default=200001)
    p_col.add_argument("--teacher", type=str, default="craft-v11.json")
    p_col.add_argument("--checkpoint", type=str, default=None, help="Optional policy for DAgger rollouts.")
    p_col.add_argument("--beta", type=float, default=0.0, help="DAgger teacher-action mix probability.")
    p_col.add_argument("--stateless", action="store_true")
    p_col.add_argument("--all-seats", action="store_true", help="Record all 8 seats per lobby (8x episodes/lobby).")
    p_col.add_argument("--device", type=str, default="auto")
    p_col.add_argument("--out", type=str, default=".full-build/m1/bc_data.npz")

    p_tr = sub.add_parser("train")
    p_tr.add_argument("--data", type=str, nargs="+", required=True)
    p_tr.add_argument("--init-checkpoint", type=str, default=None)
    p_tr.add_argument("--out", type=str, default=".full-build/m1/bc_model.pt")
    p_tr.add_argument("--epochs", type=int, default=12)
    p_tr.add_argument("--batch-size", type=int, default=1024)
    p_tr.add_argument("--seq-len", type=int, default=1)
    p_tr.add_argument("--lr", type=float, default=1e-3)
    p_tr.add_argument("--weight-decay", type=float, default=1e-4)
    p_tr.add_argument("--label-smoothing", type=float, default=0.0)
    p_tr.add_argument("--save-by-loss", action="store_true", help="Select best BC checkpoint by lowest val_loss instead of highest val_joint_acc (prevents overconfident logits before RL).")
    p_tr.add_argument("--d-model", type=int, default=128)
    p_tr.add_argument("--n-heads", type=int, default=4)
    p_tr.add_argument("--n-layers", type=int, default=2)
    p_tr.add_argument("--seed", type=int, default=42)
    p_tr.add_argument("--no-amp", action="store_true")
    p_tr.add_argument("--compile", action="store_true", help="Use torch.compile on CUDA.")
    p_tr.add_argument("--device", type=str, default="auto")

    p_ox = sub.add_parser("export-onnx")
    p_ox.add_argument("--checkpoint", type=str, required=True)
    p_ox.add_argument("--out", type=str, default=".full-build/m1/bc_model.onnx")

    p_ev = sub.add_parser("eval")
    p_ev.add_argument("--checkpoint", type=str, required=True)
    p_ev.add_argument("--games", type=int, default=128)
    p_ev.add_argument("--envs", type=int, default=32)
    p_ev.add_argument("--threads", type=int, default=0, help="0 = auto-detect CPU cores.")
    p_ev.add_argument("--seed", type=int, default=900001)
    p_ev.add_argument("--opponent", type=str, default="craft-v11.json")
    p_ev.add_argument("--greedy", action="store_true")
    p_ev.add_argument("--stateless", action="store_true")
    p_ev.add_argument("--temperature", type=float, default=1.0)
    p_ev.add_argument("--max-moves-per-stage", type=int, default=4, help="Cap moves/stage to prevent 2-cycles (0=off).")
    p_ev.add_argument("--device", type=str, default="auto")

    args = parser.parse_args()
    if args.cmd == "collect":
        cmd_collect(args)
    elif args.cmd == "train":
        cmd_train(args)
    elif args.cmd == "export-onnx":
        cmd_export_onnx(args)
    elif args.cmd == "eval":
        cmd_eval(args)


if __name__ == "__main__":
    main()
