"""Milestone 1: Craft BC dataset collector, EntityPolicy trainer, ONNX exporter, and evaluator.

Examples:
  # 1. Collect Craft demonstrations via multi-threaded Rust BatchEnv
  .venv-rl/bin/python full-match/rl/bc_train.py collect \
      --games 256 --envs 16 --threads 8 --out .full-build/m1/bc_data.npz

  # 2. Train AlphaStar-style EntityPolicy (Transformer + GRU + Factorized Pointer Head)
  .venv-rl/bin/python full-match/rl/bc_train.py train \
      --data .full-build/m1/bc_data.npz --epochs 12 --batch-size 256 --out .full-build/m1/bc_model.pt

  # 3. Export to ONNX and verify parity with ONNX Runtime
  .venv-rl/bin/python full-match/rl/bc_train.py export-onnx \
      --checkpoint .full-build/m1/bc_model.pt --out .full-build/m1/bc_model.onnx

  # 4. Evaluate full-seat neural policy vs Craft on fresh seeds (zero Craft assistance)
  .venv-rl/bin/python full-match/rl/bc_train.py eval \
      --checkpoint .full-build/m1/bc_model.pt --games 64 --envs 16 --threads 8 --seed 900001
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import sys
import time
from typing import Dict, List

import numpy as np
import torch
import torch.nn.functional as F

# Allow running either as `python full-match/rl/bc_train.py` or `python -m rl.bc_train`.
_THIS_DIR = Path(__file__).resolve().parent
if str(_THIS_DIR) not in sys.path:
    sys.path.insert(0, str(_THIS_DIR))

from batch_env import BatchEnv, BatchObs  # noqa: E402
from entity_model import EntityPolicy, ModelConfig, count_parameters  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]


def select_device(requested: str = "auto") -> torch.device:
    if requested != "auto":
        return torch.device(requested)
    if torch.cuda.is_available():
        return torch.device("cuda")
    if getattr(torch.backends, "mps", None) and torch.backends.mps.is_available():
        return torch.device("mps")
    return torch.device("cpu")


def obs_to_tensors(obs: BatchObs, device: torch.device) -> Dict[str, torch.Tensor]:
    # Trim dynamic sequence lengths to the batch's actual max entities/actions for speed.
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
    """Collect Craft teacher trajectories (pure BC or DAgger) into a compact compressed .npz dataset."""
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)

    policy_model = None
    device = select_device(args.device)
    if args.checkpoint:
        ckpt = torch.load(args.checkpoint, map_location=device, weights_only=False)
        policy_model = EntityPolicy(ModelConfig.from_dict(ckpt["config"])).to(device)
        policy_model.load_state_dict(ckpt["model_state"])
        policy_model.eval()

    rng = np.random.default_rng(args.seed)
    # Buffers per active env slot; flushed with final placement once each episode completes.
    ep_steps: List[List[dict]] = [[] for _ in range(args.envs)]
    completed_records: List[dict] = []
    completed_games = 0
    placements: List[int] = []
    t0 = time.perf_counter()

    with BatchEnv(
        args.envs,
        args.threads,
        opponent_policy=args.teacher,
        auto_reset=True,
        record_teacher=True,
    ) as env:
        obs = env.reset(np.arange(args.seed, args.seed + args.envs, dtype=np.int64))
        hidden = policy_model.init_hidden(args.envs, device) if policy_model is not None else None
        while completed_games < args.games:
            # Teacher labels are always recorded at the current state.
            t_actions = np.clip(obs.teacher_action, 0, np.maximum(obs.action_count - 1, 0)).astype(np.int32)
            t_steer = obs.teacher_steer.copy()

            if policy_model is not None:
                p_act, p_steer, _, hidden = policy_model.act(
                    obs_to_tensors(obs, device), hidden=hidden, greedy=False, temperature=1.0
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
                if n_act <= 1:
                    continue
                ep_steps[i].append(
                    {
                        "global_obs": obs.global_obs[i].copy(),
                        "entities": obs.entities[i, :n_ent].copy(),
                        "entity_group": obs.entity_group[i, :n_ent].copy(),
                        "action_feats": obs.action_feats[i, :n_act].copy(),
                        "action_kind": obs.action_kind[i, :n_act].copy(),
                        "action_entity_idx": obs.action_entity_idx[i, :n_act].copy(),
                        "action_target_hex": obs.action_target_hex[i, :n_act].copy(),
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
                    place = int(obs.placement[i])
                    ep_id = completed_games
                    placements.append(place)
                    for rec in ep_steps[i]:
                        rec["placement"] = place
                        rec["episode_id"] = ep_id
                        completed_records.append(rec)
                    ep_steps[i].clear()
                    completed_games += 1
                    if completed_games >= args.games:
                        break

    dt = time.perf_counter() - t0
    n = len(completed_records)
    if n == 0:
        raise RuntimeError("No training decisions collected.")

    max_e = max(r["entities"].shape[0] for r in completed_records)
    max_a = max(r["action_feats"].shape[0] for r in completed_records)
    g_dim = completed_records[0]["global_obs"].shape[0]
    e_dim = completed_records[0]["entities"].shape[1]
    a_dim = completed_records[0]["action_feats"].shape[1]

    global_obs = np.zeros((n, g_dim), dtype=np.float32)
    entities = np.zeros((n, max_e, e_dim), dtype=np.float16)
    entity_group = np.full((n, max_e), -1, dtype=np.int8)
    entity_count = np.zeros(n, dtype=np.int16)
    action_feats = np.zeros((n, max_a, a_dim), dtype=np.float16)
    action_kind = np.full((n, max_a), -1, dtype=np.int8)
    action_entity_idx = np.full((n, max_a), -1, dtype=np.int16)
    action_target_hex = np.full((n, max_a), -1, dtype=np.int8)
    action_count = np.zeros(n, dtype=np.int16)
    teacher_action = np.zeros(n, dtype=np.int16)
    teacher_steer = np.zeros((n, 2), dtype=np.float32)
    placement = np.zeros(n, dtype=np.int8)
    round_result = np.zeros(n, dtype=np.int8)
    round_hp_delta = np.zeros(n, dtype=np.float32)
    episode_id = np.zeros(n, dtype=np.int32)

    for idx, r in enumerate(completed_records):
        ne = r["entities"].shape[0]
        na = r["action_feats"].shape[0]
        global_obs[idx] = r["global_obs"]
        entities[idx, :ne] = r["entities"].astype(np.float16)
        entity_group[idx, :ne] = r["entity_group"].astype(np.int8)
        entity_count[idx] = ne
        action_feats[idx, :na] = r["action_feats"].astype(np.float16)
        action_kind[idx, :na] = r["action_kind"].astype(np.int8)
        action_entity_idx[idx, :na] = r["action_entity_idx"].astype(np.int16)
        action_target_hex[idx, :na] = r["action_target_hex"].astype(np.int8)
        action_count[idx] = na
        teacher_action[idx] = r["teacher_action"]
        teacher_steer[idx] = r["teacher_steer"]
        placement[idx] = r["placement"]
        round_result[idx] = r["round_result"]
        round_hp_delta[idx] = r["round_hp_delta"]
        episode_id[idx] = r["episode_id"]

    np.savez_compressed(
        out_path,
        global_obs=global_obs,
        entities=entities,
        entity_group=entity_group,
        entity_count=entity_count,
        action_feats=action_feats,
        action_kind=action_kind,
        action_entity_idx=action_entity_idx,
        action_target_hex=action_target_hex,
        action_count=action_count,
        teacher_action=teacher_action,
        teacher_steer=teacher_steer,
        placement=placement,
        round_result=round_result,
        round_hp_delta=round_hp_delta,
        episode_id=episode_id,
    )
    size_mb = out_path.stat().st_size / (1024 * 1024)
    print(
        f"Collected {completed_games} games ({n} decisions, max_e={max_e}, max_a={max_a}) "
        f"in {dt:.2f}s ({completed_games / dt:.2f} games/s) | "
        f"teacher mean placement: {np.mean(placements):.2f} | saved {out_path} ({size_mb:.1f} MB)"
    )


def _batch_slice(data: dict, indices: np.ndarray, device: torch.device) -> Dict[str, torch.Tensor]:
    ec = data["entity_count"][indices]
    ac = data["action_count"][indices]
    max_e = max(1, int(ec.max()))
    max_a = max(1, int(ac.max()))

    e_mask = np.arange(max_e, dtype=np.int32)[None, :] < ec[:, None]
    a_mask = np.arange(max_a, dtype=np.int32)[None, :] < ac[:, None]

    return {
        "global_obs": torch.from_numpy(data["global_obs"][indices]).to(device),
        "entities": torch.from_numpy(data["entities"][indices, :max_e].astype(np.float32)).to(device),
        "entity_group": torch.from_numpy(data["entity_group"][indices, :max_e].astype(np.int64)).to(device),
        "entity_mask": torch.from_numpy(e_mask).to(device),
        "action_feats": torch.from_numpy(data["action_feats"][indices, :max_a].astype(np.float32)).to(device),
        "action_kind": torch.from_numpy(data["action_kind"][indices, :max_a].astype(np.int64)).to(device),
        "action_entity_idx": torch.from_numpy(data["action_entity_idx"][indices, :max_a].astype(np.int64)).to(device),
        "action_target_hex": torch.from_numpy(data["action_target_hex"][indices, :max_a].astype(np.int64)).to(device),
        "action_mask": torch.from_numpy(a_mask).to(device),
        "teacher_action": torch.from_numpy(data["teacher_action"][indices].astype(np.int64)).to(device),
        "teacher_steer": torch.from_numpy(data["teacher_steer"][indices]).to(device),
        "placement": torch.from_numpy((data["placement"][indices] - 1).astype(np.int64)).to(device),
        "round_result": torch.from_numpy((data["round_result"][indices] + 1).astype(np.int64)).to(device),
        "round_hp_delta": torch.from_numpy(data["round_hp_delta"][indices]).to(device),
    }


def _compute_bc_loss(
    model: EntityPolicy,
    batch: Dict[str, torch.Tensor],
    hidden: torch.Tensor | None = None,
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
    target_kind = torch.gather(batch["action_kind"], 1, target_act.unsqueeze(1)).squeeze(1).clamp(0, model.cfg.num_action_kinds - 1)

    # Factorized action loss: macro kind NLL + micro within-kind pointer NLL.
    kind_nll = -torch.gather(out["kind_log_probs"], 1, target_kind.unsqueeze(1)).squeeze(1).mean()
    within_nll = -torch.gather(out["within_kind_log_probs"], 1, target_act.unsqueeze(1)).squeeze(1).mean()

    # Steering MSE (only where teacher selected steer kind=15)
    is_steer = (target_kind == 15)
    if is_steer.any():
        steer_loss = F.mse_loss(out["steer_mean"][is_steer], batch["teacher_steer"][is_steer])
    else:
        steer_loss = torch.zeros((), device=kind_nll.device)

    # Distributional placement + auxiliary round-outcome losses
    place_loss = F.cross_entropy(out["placement_logits"], batch["placement"].clamp(0, 7))
    round_loss = F.cross_entropy(out["round_result_logits"], batch["round_result"].clamp(0, 2))
    hp_loss = F.smooth_l1_loss(out["hp_delta_pred"], batch["round_hp_delta"] / 20.0)

    loss = kind_nll + within_nll + 0.2 * steer_loss + 0.25 * place_loss + 0.1 * round_loss + 0.05 * hp_loss

    with torch.no_grad():
        pred_joint = out["joint_log_probs"].argmax(dim=-1)
        pred_kind = out["kind_log_probs"].argmax(dim=-1)
        joint_acc = (pred_joint == target_act).float().mean().item()
        kind_acc = (pred_kind == target_kind).float().mean().item()
        # Conditional within-kind accuracy on samples where multiple options exist for target_kind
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
    """Build contiguous [N_chunks, seq_len] index windows strictly inside single episodes."""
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
                    # Back-align tail window to keep full seq_len without crossing episodes.
                    chunks.append(np.arange(end - seq_len, end, dtype=np.int64))
        i = j
    return np.asarray(chunks, dtype=np.int64)


def _load_datasets(paths: List[str]) -> dict:
    loaded = [{k: raw[k] for k in raw.files} for raw in (np.load(p) for p in paths)]
    if len(loaded) == 1:
        return loaded[0]
    max_e = max(d["entities"].shape[1] for d in loaded)
    max_a = max(d["action_feats"].shape[1] for d in loaded)
    ep_offset = 0
    for d in loaded:
        if d["entities"].shape[1] < max_e:
            pad = max_e - d["entities"].shape[1]
            d["entities"] = np.pad(d["entities"], ((0, 0), (0, pad), (0, 0)))
            d["entity_group"] = np.pad(d["entity_group"], ((0, 0), (0, pad)), constant_values=-1)
        if d["action_feats"].shape[1] < max_a:
            pad = max_a - d["action_feats"].shape[1]
            d["action_feats"] = np.pad(d["action_feats"], ((0, 0), (0, pad), (0, 0)))
            d["action_kind"] = np.pad(d["action_kind"], ((0, 0), (0, pad)), constant_values=-1)
            d["action_entity_idx"] = np.pad(d["action_entity_idx"], ((0, 0), (0, pad)), constant_values=-1)
            d["action_target_hex"] = np.pad(d["action_target_hex"], ((0, 0), (0, pad)), constant_values=-1)
        ep = d["episode_id"].astype(np.int32) + ep_offset
        ep_offset = int(ep.max()) + 1
        d["episode_id"] = ep
    return {k: np.concatenate([d[k] for d in loaded], axis=0) for k in loaded[0]}


def cmd_train(args: argparse.Namespace) -> None:
    device = select_device(args.device)
    data = _load_datasets(args.data)
    n = data["global_obs"].shape[0]
    ep_ids = data["episode_id"] if "episode_id" in data else np.zeros(n, dtype=np.int32)
    unique_eps = np.unique(ep_ids)

    rng = np.random.default_rng(args.seed)
    perm_eps = rng.permutation(unique_eps)
    val_ep_count = max(1, int(len(unique_eps) * 0.12))
    val_eps = set(int(e) for e in perm_eps[:val_ep_count])
    train_eps = set(int(e) for e in perm_eps[val_ep_count:])
    if not train_eps:
        train_eps = val_eps

    seq_len = max(1, args.seq_len)
    train_chunks = _build_chunks(ep_ids, train_eps, seq_len)
    val_chunks = _build_chunks(ep_ids, val_eps, seq_len)
    chunk_bs = max(1, args.batch_size // seq_len)

    cfg = ModelConfig(
        global_dim=int(data["global_obs"].shape[1]),
        entity_dim=int(data["entities"].shape[2]),
        action_feat_dim=int(data["action_feats"].shape[2]),
        d_model=args.d_model,
        n_heads=args.n_heads,
        n_layers=args.n_layers,
    )
    torch.manual_seed(args.seed)
    model = EntityPolicy(cfg).to(device)
    if args.init_checkpoint:
        init_ckpt = torch.load(args.init_checkpoint, map_location=device, weights_only=False)
        model.load_state_dict(init_ckpt["model_state"])
        print(f"Initialized weights from {args.init_checkpoint}")
    print(
        f"Training EntityPolicy ({count_parameters(model):,} params) on {device} | "
        f"eps={len(train_eps)}/{len(val_eps)} chunks={len(train_chunks)}/{len(val_chunks)} "
        f"seq_len={seq_len} chunk_bs={chunk_bs} epochs={args.epochs}"
    )

    opt = torch.optim.AdamW(model.parameters(), lr=args.lr, weight_decay=1e-4)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=args.epochs, eta_min=args.lr * 0.05)

    best_val_acc = -1.0
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    history = []

    for epoch in range(1, args.epochs + 1):
        t0 = time.perf_counter()
        model.train()
        order = rng.permutation(len(train_chunks))
        tr_metrics: Dict[str, List[float]] = {k: [] for k in ("loss", "joint_acc", "kind_acc", "cond_acc", "place_loss")}

        for start in range(0, len(order), chunk_bs):
            win = train_chunks[order[start : start + chunk_bs]]  # [B_c, T]
            opt.zero_grad(set_to_none=True)
            hidden = model.init_hidden(len(win), device)
            total_loss = torch.zeros((), device=device)
            for t in range(seq_len):
                batch = _batch_slice(data, win[:, t], device)
                step_loss, hidden, m = _compute_bc_loss(model, batch, hidden=hidden)
                total_loss = total_loss + step_loss
                for k in tr_metrics:
                    tr_metrics[k].append(m[k])
            (total_loss / seq_len).backward()
            torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0)
            opt.step()
        sched.step()

        model.eval()
        va_metrics: Dict[str, List[float]] = {k: [] for k in ("loss", "joint_acc", "kind_acc", "cond_acc", "place_loss")}
        with torch.no_grad():
            for start in range(0, len(val_chunks), chunk_bs):
                win = val_chunks[start : start + chunk_bs]
                hidden = model.init_hidden(len(win), device)
                for t in range(seq_len):
                    batch = _batch_slice(data, win[:, t], device)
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
        if row["val_joint_acc"] > best_val_acc:
            best_val_acc = row["val_joint_acc"]
            torch.save(
                {
                    "config": cfg.to_dict(),
                    "model_state": model.state_dict(),
                    "best_val_acc": best_val_acc,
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
    # Compare valid (unmasked) outputs; masked entries sit near -1e4.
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
        args.threads,
        opponent_policy=args.opponent,
        auto_reset=True,
        record_teacher=False,
    ) as env:
        obs = env.reset(np.arange(args.seed, args.seed + args.envs, dtype=np.int64))
        hidden = model.init_hidden(args.envs, device)
        while completed < args.games:
            tensors = obs_to_tensors(obs, device)
            h_in = None if args.stateless else hidden
            act, steer, _, hidden = model.act(
                tensors, hidden=h_in, greedy=args.greedy, temperature=args.temperature
            )
            obs = env.step(act.cpu().numpy().astype(np.int32), steer.cpu().numpy().astype(np.float32))
            decisions += args.envs
            done_mask = obs.done == 1
            if np.any(done_mask):
                for idx in np.where(done_mask)[0]:
                    placements.append(int(obs.placement[idx]))
                    hidden[idx].zero_()
                    completed += 1
                    if completed >= args.games:
                        break

    dt = time.perf_counter() - t0
    p_arr = np.array(placements[: args.games], dtype=np.float32)
    # Pairwise placement winrate vs the 7 Craft seats in the lobby: (8 - place) / 7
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
    parser = argparse.ArgumentParser(description="Milestone 1: EntityPolicy BC collect/train/export/eval.")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_col = sub.add_parser("collect")
    p_col.add_argument("--games", type=int, default=256)
    p_col.add_argument("--envs", type=int, default=16)
    p_col.add_argument("--threads", type=int, default=8)
    p_col.add_argument("--seed", type=int, default=200001)
    p_col.add_argument("--teacher", type=str, default="craft-v11.json")
    p_col.add_argument("--checkpoint", type=str, default=None, help="Optional policy for DAgger rollouts.")
    p_col.add_argument("--beta", type=float, default=0.0, help="DAgger teacher-action mix probability.")
    p_col.add_argument("--device", type=str, default="auto")
    p_col.add_argument("--out", type=str, default=".full-build/m1/bc_data.npz")

    p_tr = sub.add_parser("train")
    p_tr.add_argument("--data", type=str, nargs="+", required=True)
    p_tr.add_argument("--init-checkpoint", type=str, default=None)
    p_tr.add_argument("--out", type=str, default=".full-build/m1/bc_model.pt")
    p_tr.add_argument("--epochs", type=int, default=12)
    p_tr.add_argument("--batch-size", type=int, default=256)
    p_tr.add_argument("--seq-len", type=int, default=16)
    p_tr.add_argument("--lr", type=float, default=1e-3)
    p_tr.add_argument("--d-model", type=int, default=128)
    p_tr.add_argument("--n-heads", type=int, default=4)
    p_tr.add_argument("--n-layers", type=int, default=2)
    p_tr.add_argument("--seed", type=int, default=42)
    p_tr.add_argument("--device", type=str, default="auto")

    p_ox = sub.add_parser("export-onnx")
    p_ox.add_argument("--checkpoint", type=str, required=True)
    p_ox.add_argument("--out", type=str, default=".full-build/m1/bc_model.onnx")

    p_ev = sub.add_parser("eval")
    p_ev.add_argument("--checkpoint", type=str, required=True)
    p_ev.add_argument("--games", type=int, default=64)
    p_ev.add_argument("--envs", type=int, default=16)
    p_ev.add_argument("--threads", type=int, default=8)
    p_ev.add_argument("--seed", type=int, default=900001)
    p_ev.add_argument("--opponent", type=str, default="craft-v11.json")
    p_ev.add_argument("--greedy", action="store_true")
    p_ev.add_argument("--stateless", action="store_true", help="Zero GRU hidden state every step (matches --seq-len 1).")
    p_ev.add_argument("--temperature", type=float, default=1.0)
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
