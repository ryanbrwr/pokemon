#!/usr/bin/env python3
"""Milestone 2: Online AlphaStar-style RL (PPO + UPGO + KL-to-BC + Annealed Shaping).

Warm-starts from the Milestone 1 BC/DAgger `EntityPolicy` checkpoint, runs parallel
Rust `BatchEnv` rollouts against both `practice-policy.json` and `craft-v11.json`
with zero disk I/O (pre-allocated contiguous buffers), and updates on CUDA `bf16`
using:
  - Clipped PPO surrogate on GAE advantages
  - AlphaStar UPGO (Upgoing Policy Update) on long-horizon returns
  - Distributional 8-bin placement critic + auxiliary round_result / hp_delta heads
  - Frozen BC reference KL anchor (`kl_coef * KL(pi_bc || pi)`)
  - Linearly annealed per-round HP-delta & combat-win reward shaping
"""
from __future__ import annotations

import argparse
import copy
import os
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from typing import Dict, List, Optional, Tuple

import numpy as np
import torch
import torch.nn.functional as F

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

from batch_env import BatchEnv, BatchObs  # noqa: E402
from bc_train import obs_to_tensors, resolve_threads, select_device  # noqa: E402
from entity_model import EntityPolicy, ModelConfig, count_parameters  # noqa: E402

PLACEMENT_REWARDS = torch.tensor(
    [(4.5 - p) / 3.5 for p in range(1, 9)], dtype=torch.float32
)


def expected_value_from_logits(placement_logits: torch.Tensor) -> torch.Tensor:
    probs = F.softmax(placement_logits.float(), dim=-1)
    weights = PLACEMENT_REWARDS.to(placement_logits.device)
    return (probs * weights).sum(dim=-1)


def apply_move_cap_mask(
    tensors: Dict[str, torch.Tensor],
    move_budget: np.ndarray,
    max_moves: int,
    device: torch.device,
) -> None:
    if max_moves <= 0:
        return
    over = move_budget >= max_moves
    if not np.any(over):
        return
    over_t = torch.from_numpy(over).to(device)
    is_move = tensors["action_kind"] == 5
    has_other = (tensors["action_mask"] & ~is_move).any(dim=1)
    mask_move = over_t & has_other
    tensors["action_mask"] = tensors["action_mask"] & ~(mask_move.unsqueeze(1) & is_move)


def merge_obs(obs_a: BatchObs, obs_b: BatchObs) -> BatchObs:
    return BatchObs(
        global_obs=np.concatenate([obs_a.global_obs, obs_b.global_obs], axis=0),
        entities=np.concatenate([obs_a.entities, obs_b.entities], axis=0),
        entity_group=np.concatenate([obs_a.entity_group, obs_b.entity_group], axis=0),
        entity_count=np.concatenate([obs_a.entity_count, obs_b.entity_count], axis=0),
        action_feats=np.concatenate([obs_a.action_feats, obs_b.action_feats], axis=0),
        action_kind=np.concatenate([obs_a.action_kind, obs_b.action_kind], axis=0),
        action_entity_idx=np.concatenate([obs_a.action_entity_idx, obs_b.action_entity_idx], axis=0),
        action_target_hex=np.concatenate([obs_a.action_target_hex, obs_b.action_target_hex], axis=0),
        action_count=np.concatenate([obs_a.action_count, obs_b.action_count], axis=0),
        stage=np.concatenate([obs_a.stage, obs_b.stage], axis=0),
        phase=np.concatenate([obs_a.phase, obs_b.phase], axis=0),
        seat=np.concatenate([obs_a.seat, obs_b.seat], axis=0),
        life=np.concatenate([obs_a.life, obs_b.life], axis=0),
        done=np.concatenate([obs_a.done, obs_b.done], axis=0),
        placement=np.concatenate([obs_a.placement, obs_b.placement], axis=0),
        reward=np.concatenate([obs_a.reward, obs_b.reward], axis=0),
        round_hp_delta=np.concatenate([obs_a.round_hp_delta, obs_b.round_hp_delta], axis=0),
        round_result=np.concatenate([obs_a.round_result, obs_b.round_result], axis=0),
        teacher_action=np.concatenate([obs_a.teacher_action, obs_b.teacher_action], axis=0),
        teacher_steer=np.concatenate([obs_a.teacher_steer, obs_b.teacher_steer], axis=0),
        all_placements=np.concatenate([obs_a.all_placements, obs_b.all_placements], axis=0),
    )


class RolloutBuffer:
    """Contiguous pre-allocated [T, B, ...] rollout storage (zero Python dicts)."""

    def __init__(self, horizon: int, num_envs: int, cfg: ModelConfig):
        self.T = horizon
        self.B = num_envs
        self.global_obs = np.zeros((horizon, num_envs, cfg.global_dim), dtype=np.float32)
        self.entities = np.zeros((horizon, num_envs, 128, cfg.entity_dim), dtype=np.float32)
        self.entity_group = np.full((horizon, num_envs, 128), -1, dtype=np.int8)
        self.entity_count = np.zeros((horizon, num_envs), dtype=np.int16)
        self.action_feats = np.zeros((horizon, num_envs, 384, cfg.action_feat_dim), dtype=np.float32)
        self.action_kind = np.full((horizon, num_envs, 384), -1, dtype=np.int8)
        self.action_entity_idx = np.full((horizon, num_envs, 384), -1, dtype=np.int16)
        self.action_target_hex = np.full((horizon, num_envs, 384), -1, dtype=np.int8)
        self.action_count = np.zeros((horizon, num_envs), dtype=np.int16)

        self.action = np.zeros((horizon, num_envs), dtype=np.int64)
        self.old_log_prob = np.zeros((horizon, num_envs), dtype=np.float32)
        self.value = np.zeros((horizon, num_envs), dtype=np.float32)
        self.reward = np.zeros((horizon, num_envs), dtype=np.float32)
        self.done = np.zeros((horizon, num_envs), dtype=np.float32)
        self.placement = np.zeros((horizon, num_envs), dtype=np.int64)
        self.round_result = np.zeros((horizon, num_envs), dtype=np.int64)
        self.round_hp_delta = np.zeros((horizon, num_envs), dtype=np.float32)
        self.move_capped = np.zeros((horizon, num_envs), dtype=np.bool_)

        self.returns = np.zeros((horizon, num_envs), dtype=np.float32)
        self.advantages = np.zeros((horizon, num_envs), dtype=np.float32)
        self.upgo_adv = np.zeros((horizon, num_envs), dtype=np.float32)

    def store(
        self,
        t: int,
        obs: BatchObs,
        act: np.ndarray,
        log_prob: np.ndarray,
        value: np.ndarray,
        move_capped: np.ndarray,
    ) -> None:
        max_e = max(1, int(obs.entity_count.max()))
        max_a = max(1, int(obs.action_count.max()))
        self.global_obs[t] = obs.global_obs
        self.entities[t, :, :max_e, :] = obs.entities[:, :max_e, :]
        self.entity_group[t, :, :max_e] = obs.entity_group[:, :max_e]
        self.entity_count[t] = obs.entity_count
        self.action_feats[t, :, :max_a, :] = obs.action_feats[:, :max_a, :]
        self.action_kind[t, :, :max_a] = obs.action_kind[:, :max_a]
        self.action_entity_idx[t, :, :max_a] = obs.action_entity_idx[:, :max_a]
        self.action_target_hex[t, :, :max_a] = obs.action_target_hex[:, :max_a]
        self.action_count[t] = obs.action_count
        self.action[t] = act
        self.old_log_prob[t] = log_prob
        self.value[t] = value
        self.move_capped[t] = move_capped

    def store_outcome(
        self,
        t: int,
        next_obs: BatchObs,
        shape_scale: float,
    ) -> Tuple[List[int], List[int]]:
        term_r = np.where(next_obs.done == 1, next_obs.reward, 0.0).astype(np.float32)
        shaping = shape_scale * (
            0.003 * np.clip(next_obs.round_hp_delta, -30.0, 30.0)
            + 0.01 * next_obs.round_result.astype(np.float32)
        )
        self.reward[t] = term_r + shaping.astype(np.float32)
        self.done[t] = next_obs.done.astype(np.float32)
        self.placement[t] = np.where(next_obs.done == 1, next_obs.placement - 1, -1)
        self.round_result[t] = np.clip(next_obs.round_result + 1, 0, 2)
        self.round_hp_delta[t] = next_obs.round_hp_delta.astype(np.float32)
        finished_places: List[int] = []
        finished_indices: List[int] = []
        for idx in np.where(next_obs.done == 1)[0]:
            finished_places.append(int(next_obs.placement[idx]))
            finished_indices.append(int(idx))
        return finished_places, finished_indices

    def compute_gae_and_upgo(self, last_value: np.ndarray, gamma: float, lam: float) -> None:
        gae = np.zeros(self.B, dtype=np.float32)
        upgo_g = last_value.copy()
        for t in reversed(range(self.T)):
            non_term = 1.0 - self.done[t]
            next_v = last_value if t == self.T - 1 else self.value[t + 1]
            delta = self.reward[t] + gamma * next_v * non_term - self.value[t]
            gae = delta + gamma * lam * non_term * gae
            self.advantages[t] = gae
            self.returns[t] = gae + self.value[t]
            # UPGO: bootstrap from max(V(s_{t+1}), G_{t+1}) so better-than-expected outcomes propagate
            upgo_next = np.maximum(next_v, upgo_g) * non_term
            upgo_g = self.reward[t] + gamma * upgo_next
            self.upgo_adv[t] = np.maximum(0.0, upgo_g - self.value[t])

    def gather_flat_batch(
        self, flat_idx: np.ndarray, device: torch.device
    ) -> Dict[str, torch.Tensor]:
        t_idx = flat_idx // self.B
        b_idx = flat_idx % self.B
        ec = self.entity_count[t_idx, b_idx].astype(np.int64)
        ac = self.action_count[t_idx, b_idx].astype(np.int64)
        max_e = max(1, int(ec.max()))
        max_a = max(1, int(ac.max()))
        e_mask = np.arange(max_e, dtype=np.int64)[None, :] < ec[:, None]
        a_mask = np.arange(max_a, dtype=np.int64)[None, :] < ac[:, None]
        ak = self.action_kind[t_idx, b_idx, :max_a].astype(np.int64)
        capped = self.move_capped[t_idx, b_idx]
        if np.any(capped):
            is_move = ak == 5
            has_other = (a_mask & ~is_move).any(axis=1)
            a_mask = a_mask & ~((capped & has_other)[:, None] & is_move)

        nb = device.type == "cuda"
        return {
            "global_obs": torch.from_numpy(self.global_obs[t_idx, b_idx]).to(device, non_blocking=nb),
            "entities": torch.from_numpy(self.entities[t_idx, b_idx, :max_e]).to(
                device=device, dtype=torch.float32, non_blocking=nb
            ),
            "entity_group": torch.from_numpy(
                self.entity_group[t_idx, b_idx, :max_e].astype(np.int64)
            ).to(device, non_blocking=nb),
            "entity_mask": torch.from_numpy(e_mask).to(device, non_blocking=nb),
            "action_feats": torch.from_numpy(self.action_feats[t_idx, b_idx, :max_a]).to(
                device=device, dtype=torch.float32, non_blocking=nb
            ),
            "action_kind": torch.from_numpy(ak).to(device, non_blocking=nb),
            "action_entity_idx": torch.from_numpy(
                self.action_entity_idx[t_idx, b_idx, :max_a].astype(np.int64)
            ).to(device, non_blocking=nb),
            "action_target_hex": torch.from_numpy(
                self.action_target_hex[t_idx, b_idx, :max_a].astype(np.int64)
            ).to(device, non_blocking=nb),
            "action_mask": torch.from_numpy(a_mask).to(device, non_blocking=nb),
            "action": torch.from_numpy(self.action[t_idx, b_idx]).to(device, non_blocking=nb),
            "old_log_prob": torch.from_numpy(self.old_log_prob[t_idx, b_idx]).to(device, non_blocking=nb),
            "returns": torch.from_numpy(self.returns[t_idx, b_idx]).to(device, non_blocking=nb),
            "advantages": torch.from_numpy(self.advantages[t_idx, b_idx]).to(device, non_blocking=nb),
            "upgo_adv": torch.from_numpy(self.upgo_adv[t_idx, b_idx]).to(device, non_blocking=nb),
            "placement": torch.from_numpy(self.placement[t_idx, b_idx]).to(device, non_blocking=nb),
            "round_result": torch.from_numpy(self.round_result[t_idx, b_idx]).to(device, non_blocking=nb),
            "round_hp_delta": torch.from_numpy(self.round_hp_delta[t_idx, b_idx]).to(device, non_blocking=nb),
        }


@torch.inference_mode()
def evaluate_policy(
    model: EntityPolicy,
    device: torch.device,
    opponent: str,
    games: int,
    envs: int,
    threads: int,
    seed: int,
    max_moves: int,
    greedy: bool = True,
    temperature: float = 1.0,
) -> Dict[str, float]:
    model.eval()
    placements: List[int] = []
    decisions = 0
    t0 = time.perf_counter()
    with BatchEnv(
        envs, threads, opponent_policy=opponent, auto_reset=True, record_teacher=False
    ) as env:
        obs = env.reset(np.arange(seed, seed + envs, dtype=np.int64))
        move_budget = np.zeros(envs, dtype=np.int32)
        last_stage = obs.stage.copy()
        env_arange = np.arange(envs)
        while len(placements) < games:
            changed = obs.stage != last_stage
            if np.any(changed):
                move_budget[changed] = 0
                last_stage[:] = obs.stage
            tensors = obs_to_tensors(obs, device)
            apply_move_cap_mask(tensors, move_budget, max_moves, device)
            act, steer, _, _ = model.act(tensors, hidden=None, greedy=greedy, temperature=temperature)
            act_np = act.cpu().numpy().astype(np.int32)
            if max_moves > 0:
                move_budget[obs.action_kind[env_arange, act_np] == 5] += 1
            obs = env.step(act_np, steer.cpu().numpy().astype(np.float32))
            decisions += envs
            for idx in np.where(obs.done == 1)[0]:
                placements.append(int(obs.placement[idx]))
                move_budget[idx] = 0
                if len(placements) >= games:
                    break
    dt = time.perf_counter() - t0
    p = np.array(placements[:games], dtype=np.float32)
    return {
        "games": len(p),
        "mean_place": float(p.mean()),
        "winrate": float(np.mean((8.0 - p) / 7.0)),
        "top4": float(np.mean(p <= 4)),
        "first": float(np.mean(p == 1)),
        "sec": dt,
        "decisions": decisions,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description="Milestone 2: Online AlphaStar RL (PPO + UPGO + KL-to-BC).")
    parser.add_argument("--init-checkpoint", type=str, required=True, help="Checkpoint to load weights from (M1 BC or M2 resume).")
    parser.add_argument("--bc-ref-checkpoint", type=str, default=None, help="Frozen BC reference for KL anchor (defaults to --init-checkpoint).")
    parser.add_argument("--start-update", type=int, default=1, help="Starting update number when resuming.")
    parser.add_argument("--out-dir", type=str, default=".full-build/runpod-m2")
    parser.add_argument("--updates", type=int, default=200)
    parser.add_argument("--envs", type=int, default=128, help="Total parallel envs (split 50/50 across opponents).")
    parser.add_argument("--threads", type=int, default=32)
    parser.add_argument("--horizon", type=int, default=64, help="Rollout steps per env per update.")
    parser.add_argument("--ppo-epochs", type=int, default=3)
    parser.add_argument("--minibatch-size", type=int, default=512)
    parser.add_argument("--lr", type=float, default=3e-5)
    parser.add_argument("--gamma", type=float, default=0.999)
    parser.add_argument("--gae-lambda", type=float, default=0.95)
    parser.add_argument("--clip-eps", type=float, default=0.15)
    parser.add_argument("--upgo-coef", type=float, default=0.25)
    parser.add_argument("--vf-coef", type=float, default=0.5)
    parser.add_argument("--ent-coef", type=float, default=0.001)
    parser.add_argument("--kl-coef", type=float, default=0.25, help="KL(pi_bc || pi) anchor weight.")
    parser.add_argument("--critic-warmup", type=int, default=15, help="Updates to train value/aux heads before actor.")
    parser.add_argument("--temperature", type=float, default=0.7, help="Rollout sampling temperature.")
    parser.add_argument("--max-moves-per-stage", type=int, default=4)
    parser.add_argument("--opponent-a", type=str, default="practice-policy.json")
    parser.add_argument("--opponent-b", type=str, default="craft-v11.json")
    parser.add_argument("--eval-every", type=int, default=25)
    parser.add_argument("--eval-games", type=int, default=64)
    parser.add_argument("--final-eval-games", type=int, default=128)
    parser.add_argument("--seed", type=int, default=700001)
    parser.add_argument("--device", type=str, default="auto")
    args = parser.parse_args()

    device = select_device(args.device)
    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    ckpt = torch.load(args.init_checkpoint, map_location=device, weights_only=False)
    cfg = ModelConfig.from_dict(ckpt["config"])
    model = EntityPolicy(cfg).to(device)
    model.load_state_dict(ckpt["model_state"])

    if args.bc_ref_checkpoint:
        ref_ckpt = torch.load(args.bc_ref_checkpoint, map_location=device, weights_only=False)
        bc_ref = EntityPolicy(ModelConfig.from_dict(ref_ckpt["config"])).to(device).eval()
        bc_ref.load_state_dict(ref_ckpt["model_state"])
    else:
        bc_ref = copy.deepcopy(model).to(device).eval()
    for p in bc_ref.parameters():
        p.requires_grad_(False)

    start_update = max(1, int(args.start_update))
    remaining_updates = max(1, args.updates - start_update + 1)
    optimizer = torch.optim.AdamW(model.parameters(), lr=args.lr, weight_decay=1e-4)
    scheduler = torch.optim.lr_scheduler.CosineAnnealingLR(
        optimizer, T_max=remaining_updates, eta_min=args.lr * 0.1
    )
    use_amp = device.type == "cuda"
    amp_dtype = torch.bfloat16 if use_amp else torch.float32

    envs_a = args.envs // 2
    envs_b = args.envs - envs_a
    threads_a = max(1, args.threads // 2)
    threads_b = max(1, args.threads - threads_a)
    buf = RolloutBuffer(args.horizon, args.envs, cfg)

    print(
        f"Milestone 2 RL | params={count_parameters(model):,} device={device} amp={use_amp} "
        f"| envs={envs_a}({args.opponent_a})+{envs_b}({args.opponent_b}) threads={args.threads} "
        f"| horizon={args.horizon} batch={args.horizon * args.envs:,} updates={start_update}..{args.updates} "
        f"| lr={args.lr} kl={args.kl_coef} upgo={args.upgo_coef}"
    )

    recent_places_a: List[int] = []
    recent_places_b: List[int] = []
    best_eval_wr = -1.0
    best_path = out_dir / "best_rl.pt"
    if best_path.exists():
        try:
            prev_best = torch.load(best_path, map_location="cpu", weights_only=False)
            if "eval_practice" in prev_best and "eval_craft" in prev_best:
                best_eval_wr = 0.5 * (
                    prev_best["eval_practice"]["winrate"] + prev_best["eval_craft"]["winrate"]
                )
        except Exception:
            pass
    rng = np.random.default_rng(args.seed + start_update)
    total_decisions = 0
    t_start = time.perf_counter()
    step_pool = ThreadPoolExecutor(max_workers=2)

    with BatchEnv(
        envs_a, threads_a, opponent_policy=args.opponent_a, auto_reset=True, record_teacher=False
    ) as env_a, BatchEnv(
        envs_b, threads_b, opponent_policy=args.opponent_b, auto_reset=True, record_teacher=False
    ) as env_b:
        fa = step_pool.submit(env_a.reset, np.arange(args.seed, args.seed + envs_a, dtype=np.int64))
        fb = step_pool.submit(
            env_b.reset, np.arange(args.seed + 100000, args.seed + 100000 + envs_b, dtype=np.int64)
        )
        obs = merge_obs(fa.result(), fb.result())
        move_budget = np.zeros(args.envs, dtype=np.int32)
        last_stage = obs.stage.copy()
        env_arange = np.arange(args.envs)

        for update in range(start_update, args.updates + 1):
            t_u0 = time.perf_counter()
            shape_scale = max(0.1, 1.0 - 0.9 * (update - 1) / max(1, args.updates - 1))

            # 1. Rollout phase
            model.eval()
            with torch.inference_mode():
                for t in range(args.horizon):
                    changed = obs.stage != last_stage
                    if np.any(changed):
                        move_budget[changed] = 0
                        last_stage[:] = obs.stage
                    capped = move_budget >= args.max_moves_per_stage if args.max_moves_per_stage > 0 else np.zeros(args.envs, dtype=np.bool_)
                    tensors = obs_to_tensors(obs, device)
                    apply_move_cap_mask(tensors, move_budget, args.max_moves_per_stage, device)
                    out = model(
                        global_obs=tensors["global_obs"],
                        entities=tensors["entities"],
                        entity_group=tensors["entity_group"],
                        entity_mask=tensors["entity_mask"],
                        action_feats=tensors["action_feats"],
                        action_kind=tensors["action_kind"],
                        action_entity_idx=tensors["action_entity_idx"],
                        action_target_hex=tensors["action_target_hex"],
                        action_mask=tensors["action_mask"],
                        hidden=None,
                    )
                    jlp = out["joint_log_probs"]
                    probs = F.softmax(jlp / max(args.temperature, 1e-4), dim=-1)
                    act = torch.multinomial(probs, num_samples=1).squeeze(-1)
                    lp = torch.gather(jlp, 1, act.unsqueeze(1)).squeeze(1)
                    val = expected_value_from_logits(out["placement_logits"])

                    act_np = act.cpu().numpy().astype(np.int32)
                    steer_np = out["steer_mean"].cpu().numpy().astype(np.float32)
                    buf.store(t, obs, act_np, lp.cpu().numpy(), val.cpu().numpy(), capped)

                    if args.max_moves_per_stage > 0:
                        move_budget[obs.action_kind[env_arange, act_np] == 5] += 1

                    fa = step_pool.submit(env_a.step, act_np[:envs_a], steer_np[:envs_a])
                    fb = step_pool.submit(env_b.step, act_np[envs_a:], steer_np[envs_a:])
                    obs = merge_obs(fa.result(), fb.result())
                    total_decisions += args.envs

                    fin_p, fin_idx = buf.store_outcome(t, obs, shape_scale)
                    for p_val, idx in zip(fin_p, fin_idx):
                        move_budget[idx] = 0
                        if idx < envs_a:
                            recent_places_a.append(p_val)
                        else:
                            recent_places_b.append(p_val)

                # Bootstrap value for last state
                tensors = obs_to_tensors(obs, device)
                apply_move_cap_mask(tensors, move_budget, args.max_moves_per_stage, device)
                last_out = model(
                    global_obs=tensors["global_obs"],
                    entities=tensors["entities"],
                    entity_group=tensors["entity_group"],
                    entity_mask=tensors["entity_mask"],
                    action_feats=tensors["action_feats"],
                    action_kind=tensors["action_kind"],
                    action_entity_idx=tensors["action_entity_idx"],
                    action_target_hex=tensors["action_target_hex"],
                    action_mask=tensors["action_mask"],
                    hidden=None,
                )
                last_val = expected_value_from_logits(last_out["placement_logits"]).cpu().numpy()

            buf.compute_gae_and_upgo(last_val, args.gamma, args.gae_lambda)
            t_roll = time.perf_counter() - t_u0

            # 2. PPO + UPGO + KL-to-BC learner phase
            t_l0 = time.perf_counter()
            model.train()
            flat_n = args.horizon * args.envs
            adv_flat = buf.advantages.reshape(-1)
            adv_std = float(adv_flat.std()) + 1e-8
            adv_mean = float(adv_flat.mean())
            buf.advantages = (buf.advantages - adv_mean) / adv_std

            stats = {"pg": [], "upgo": [], "vf": [], "kl": [], "ent": [], "clip": []}
            for _ in range(args.ppo_epochs):
                perm = rng.permutation(flat_n)
                for start in range(0, flat_n, args.minibatch_size):
                    mb_idx = perm[start : start + args.minibatch_size]
                    if len(mb_idx) < 16:
                        continue
                    mb = buf.gather_flat_batch(mb_idx, device)
                    with torch.no_grad(), torch.amp.autocast(device_type=device.type, dtype=amp_dtype, enabled=use_amp):
                        ref_out = bc_ref(
                            global_obs=mb["global_obs"],
                            entities=mb["entities"],
                            entity_group=mb["entity_group"],
                            entity_mask=mb["entity_mask"],
                            action_feats=mb["action_feats"],
                            action_kind=mb["action_kind"],
                            action_entity_idx=mb["action_entity_idx"],
                            action_target_hex=mb["action_target_hex"],
                            action_mask=mb["action_mask"],
                            hidden=None,
                        )
                    with torch.amp.autocast(device_type=device.type, dtype=amp_dtype, enabled=use_amp):
                        out = model(
                            global_obs=mb["global_obs"],
                            entities=mb["entities"],
                            entity_group=mb["entity_group"],
                            entity_mask=mb["entity_mask"],
                            action_feats=mb["action_feats"],
                            action_kind=mb["action_kind"],
                            action_entity_idx=mb["action_entity_idx"],
                            action_target_hex=mb["action_target_hex"],
                            action_mask=mb["action_mask"],
                            hidden=None,
                        )
                        jlp = out["joint_log_probs"].float()
                        new_lp = torch.gather(jlp, 1, mb["action"].unsqueeze(1)).squeeze(1)
                        log_ratio = (new_lp - mb["old_log_prob"]).clamp(-5.0, 5.0)
                        ratio = torch.exp(log_ratio)

                        # PPO clipped surrogate
                        adv = mb["advantages"]
                        s1 = ratio * adv
                        s2 = torch.clamp(ratio, 1.0 - args.clip_eps, 1.0 + args.clip_eps) * adv
                        pg_loss = -torch.min(s1, s2).mean()

                        # UPGO clipped upward surrogate
                        upgo_w = torch.clamp(ratio, 0.0, 1.0 + args.clip_eps)
                        upgo_loss = -(upgo_w * mb["upgo_adv"]).mean()

                        # Value + distributional placement + auxiliary heads
                        v_pred = expected_value_from_logits(out["placement_logits"])
                        vf_loss = F.smooth_l1_loss(v_pred, mb["returns"])
                        has_term = mb["placement"] >= 0
                        if has_term.any():
                            vf_loss = vf_loss + 0.5 * F.cross_entropy(
                                out["placement_logits"][has_term].float(),
                                mb["placement"][has_term].clamp(0, 7),
                            )
                        aux_loss = 0.05 * F.cross_entropy(
                            out["round_result_logits"].float(), mb["round_result"]
                        ) + 0.02 * F.smooth_l1_loss(
                            out["hp_delta_pred"].float(), mb["round_hp_delta"] / 20.0
                        )

                        # KL(pi_bc || pi) over legal actions
                        ref_jlp = ref_out["joint_log_probs"].float()
                        ref_probs = F.softmax(ref_jlp, dim=-1) * mb["action_mask"].float()
                        kl = (ref_probs * (ref_jlp - jlp)).sum(dim=-1).clamp(min=0.0).mean()

                        # Policy entropy over legal actions
                        cur_probs = F.softmax(jlp, dim=-1) * mb["action_mask"].float()
                        ent = -(cur_probs * jlp.clamp(min=-20.0)).sum(dim=-1).mean()

                        if update <= args.critic_warmup:
                            loss = args.vf_coef * vf_loss + aux_loss
                        else:
                            loss = (
                                pg_loss
                                + args.upgo_coef * upgo_loss
                                + args.vf_coef * vf_loss
                                + aux_loss
                                + args.kl_coef * kl
                                - args.ent_coef * ent
                            )

                    optimizer.zero_grad(set_to_none=True)
                    loss.backward()
                    torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0)
                    optimizer.step()

                    stats["pg"].append(pg_loss.item())
                    stats["upgo"].append(upgo_loss.item())
                    stats["vf"].append(vf_loss.item())
                    stats["kl"].append(kl.item())
                    stats["ent"].append(ent.item())
                    stats["clip"].append(((ratio - 1.0).abs() > args.clip_eps).float().mean().item())

            scheduler.step()
            t_learn = time.perf_counter() - t_l0

            if update % 5 == 0 or update == 1:
                pa = np.array(recent_places_a[-64:], dtype=np.float32) if recent_places_a else np.array([4.5])
                pb = np.array(recent_places_b[-64:], dtype=np.float32) if recent_places_b else np.array([4.5])
                wra = float(np.mean((8.0 - pa) / 7.0)) * 100.0
                wrb = float(np.mean((8.0 - pb) / 7.0)) * 100.0
                dps = (args.horizon * args.envs) / max(t_roll + t_learn, 1e-6)
                print(
                    f"Upd {update:03d}/{args.updates} | roll={t_roll:.1f}s lrn={t_learn:.1f}s ({dps:.0f} dec/s) "
                    f"| wr_prac={wra:4.1f}%(n={len(recent_places_a)}) wr_craft={wrb:4.1f}%(n={len(recent_places_b)}) "
                    f"| kl={np.mean(stats['kl']):.3f} ent={np.mean(stats['ent']):.2f} vf={np.mean(stats['vf']):.3f} "
                    f"clip={100*np.mean(stats['clip']):.1f}% shp={shape_scale:.2f}"
                )

            if update % args.eval_every == 0 or update == args.updates:
                n_ev = args.final_eval_games if update == args.updates else args.eval_games
                ev_envs = min(64, n_ev)
                ev_threads_a = max(1, args.threads // 2)
                ev_threads_b = max(1, args.threads - ev_threads_a)
                fe_p = step_pool.submit(
                    evaluate_policy,
                    model, device, args.opponent_a, n_ev, ev_envs, ev_threads_a,
                    args.seed + 500000, args.max_moves_per_stage, True,
                )
                fe_c = step_pool.submit(
                    evaluate_policy,
                    model, device, args.opponent_b, n_ev, ev_envs, ev_threads_b,
                    args.seed + 600000, args.max_moves_per_stage, True,
                )
                ev_p = fe_p.result()
                ev_c = fe_c.result()
                avg_wr = 0.5 * (ev_p["winrate"] + ev_c["winrate"])
                print(
                    f"[EVAL upd={update:03d} n={n_ev}] "
                    f"vs {args.opponent_a}: wr={ev_p['winrate']*100:.1f}% place={ev_p['mean_place']:.2f} 1st={ev_p['first']*100:.1f}% ({ev_p['sec']:.1f}s) | "
                    f"vs {args.opponent_b}: wr={ev_c['winrate']*100:.1f}% place={ev_c['mean_place']:.2f} 1st={ev_c['first']*100:.1f}% ({ev_c['sec']:.1f}s)"
                )
                save_payload = {
                    "config": cfg.to_dict(),
                    "model_state": model.state_dict(),
                    "update": update,
                    "eval_practice": ev_p,
                    "eval_craft": ev_c,
                }
                torch.save(save_payload, out_dir / "latest_rl.pt")
                if avg_wr > best_eval_wr:
                    best_eval_wr = avg_wr
                    torch.save(save_payload, out_dir / "best_rl.pt")
                    print(f"  -> Saved new best_rl.pt (avg_wr={avg_wr*100:.1f}%)")

    step_pool.shutdown(wait=False)
    total_min = (time.perf_counter() - t_start) / 60.0
    print(f"Milestone 2 complete in {total_min:.1f} min ({total_decisions:,} decisions) | best avg_wr={best_eval_wr*100:.1f}%")


if __name__ == "__main__":
    main()
