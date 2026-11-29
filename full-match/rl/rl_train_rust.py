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
import subprocess
import sys
import time
from pathlib import Path
from typing import Dict, List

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


def load_rl_shard(shard_dir: Path) -> Dict[str, np.ndarray]:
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
        "action",
        "old_log_prob",
        "value",
        "returns",
        "advantages",
        "upgo_adv",
        "placement",
        "round_result",
        "round_hp_delta",
        "move_capped",
        "episode_id",
    ]
    return {k: np.load(shard_dir / f"{k}.npy", mmap_mode="r") for k in keys}


def gather_rl_csr_batch(
    data: Dict[str, np.ndarray], indices: np.ndarray, device: torch.device
) -> Dict[str, torch.Tensor]:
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
    capped = data["move_capped"][indices].astype(bool)
    if np.any(capped):
        is_move = action_kind == 5
        has_other = (a_mask & ~is_move).any(axis=1)
        a_mask = a_mask & ~((capped & has_other)[:, None] & is_move)

    nb = device.type == "cuda"
    return {
        "global_obs": torch.from_numpy(np.array(data["global_obs"][indices], copy=True)).to(device, non_blocking=nb),
        "entities": torch.from_numpy(entities).to(device=device, dtype=torch.float32, non_blocking=nb),
        "entity_group": torch.from_numpy(entity_group.astype(np.int64)).to(device, non_blocking=nb),
        "entity_mask": torch.from_numpy(e_mask).to(device, non_blocking=nb),
        "action_feats": torch.from_numpy(action_feats).to(device=device, dtype=torch.float32, non_blocking=nb),
        "action_kind": torch.from_numpy(action_kind.astype(np.int64)).to(device, non_blocking=nb),
        "action_entity_idx": torch.from_numpy(action_entity_idx.astype(np.int64)).to(device, non_blocking=nb),
        "action_target_hex": torch.from_numpy(action_target_hex.astype(np.int64)).to(device, non_blocking=nb),
        "action_mask": torch.from_numpy(a_mask).to(device, non_blocking=nb),
        "action": torch.from_numpy(np.array(data["action"][indices], dtype=np.int64)).to(device, non_blocking=nb),
        "old_log_prob": torch.from_numpy(np.array(data["old_log_prob"][indices], copy=True)).to(device, non_blocking=nb),
        "returns": torch.from_numpy(np.array(data["returns"][indices], copy=True)).to(device, non_blocking=nb),
        "advantages": torch.from_numpy(np.array(data["advantages"][indices], copy=True)).to(device, non_blocking=nb),
        "upgo_adv": torch.from_numpy(np.array(data["upgo_adv"][indices], copy=True)).to(device, non_blocking=nb),
        "placement": torch.from_numpy(np.array(data["placement"][indices], dtype=np.int64) - 1).to(device, non_blocking=nb),
        "round_result": torch.from_numpy(np.clip(np.array(data["round_result"][indices], dtype=np.int64) + 1, 0, 2)).to(device, non_blocking=nb),
        "round_hp_delta": torch.from_numpy(np.array(data["round_hp_delta"][indices], copy=True)).to(device, non_blocking=nb),
    }


def run_rust_eval(
    bin_path: Path,
    pacnet_path: Path,
    opponent_path: Path,
    games: int,
    threads: int,
    seed: int,
    max_moves: int,
    stateless: bool,
) -> Dict[str, float]:
    cmd = [
        str(bin_path),
        "--mode", "eval",
        "--model", str(pacnet_path),
        "--opponent", str(opponent_path),
        "--games", str(games),
        "--threads", str(threads),
        "--seed", str(seed),
        "--greedy",
        "--max-moves-per-stage", str(max_moves),
    ]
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
    pacnet_path: Path,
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
) -> Dict[str, float]:
    if out_dir.exists():
        shutil.rmtree(out_dir)
    cmd = [
        str(bin_path),
        "--mode", "rollout",
        "--model", str(pacnet_path),
        "--opponent", str(opponent_path),
        "--games", str(games),
        "--threads", str(threads),
        "--seed", str(seed),
        "--temperature", str(temperature),
        "--max-moves-per-stage", str(max_moves),
        "--gamma", str(gamma),
        "--gae-lambda", str(lam),
        "--shape-scale", str(shape_scale),
        "--out", str(out_dir),
    ]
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


def main() -> None:
    parser = argparse.ArgumentParser(description="Milestone 2: Pure-Rust Rollout + L40 GPU RL.")
    parser.add_argument("--init-checkpoint", type=str, required=True)
    parser.add_argument("--bc-ref-checkpoint", type=str, default=None)
    parser.add_argument("--out-dir", type=str, default=".full-build/runpod-m2-rust")
    parser.add_argument("--rollout-bin", type=str, default="sim-rs/target/release/rollout_net")
    parser.add_argument("--updates", type=int, default=40)
    parser.add_argument("--selfplay-games", type=int, default=128, help="8-seat neural self-play episodes per update.")
    parser.add_argument("--craft-games", type=int, default=32, help="1-seat vs craft-v11 episodes per update.")
    parser.add_argument("--threads", type=int, default=32)
    parser.add_argument("--ppo-epochs", type=int, default=2)
    parser.add_argument("--batch-size", type=int, default=1024)
    parser.add_argument("--lr", type=float, default=6e-5)
    parser.add_argument("--gamma", type=float, default=0.999)
    parser.add_argument("--gae-lambda", type=float, default=0.95)
    parser.add_argument("--clip-eps", type=float, default=0.15)
    parser.add_argument("--upgo-coef", type=float, default=0.25)
    parser.add_argument("--vf-coef", type=float, default=0.5)
    parser.add_argument("--ent-coef", type=float, default=0.002)
    parser.add_argument("--kl-start", type=float, default=0.12)
    parser.add_argument("--kl-end", type=float, default=0.015)
    parser.add_argument("--temperature", type=float, default=0.75)
    parser.add_argument("--max-moves-per-stage", type=int, default=4)
    parser.add_argument("--stateless", action="store_true")
    parser.add_argument("--eval-every", type=int, default=5)
    parser.add_argument("--eval-games", type=int, default=128)
    parser.add_argument("--seed", type=int, default=800001)
    parser.add_argument("--device", type=str, default="auto")
    args = parser.parse_args()

    device = select_device(args.device)
    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    bin_path = Path(args.rollout_bin)
    prac_opp = ROOT / "full-match/benchmark/practice-policy.json"
    craft_opp = ROOT / "full-match/benchmark/craft-v11.json"

    ckpt = torch.load(args.init_checkpoint, map_location=device, weights_only=False)
    cfg = ModelConfig.from_dict(ckpt["config"])
    model = EntityPolicy(cfg).to(device)
    model.load_state_dict(ckpt["model_state"])

    ref_path = args.bc_ref_checkpoint or args.init_checkpoint
    ref_ckpt = torch.load(ref_path, map_location=device, weights_only=False)
    bc_ref = EntityPolicy(ModelConfig.from_dict(ref_ckpt["config"])).to(device).eval()
    bc_ref.load_state_dict(ref_ckpt["model_state"])
    for p in bc_ref.parameters():
        p.requires_grad_(False)

    optimizer = torch.optim.AdamW(model.parameters(), lr=args.lr, weight_decay=1e-4)
    scheduler = torch.optim.lr_scheduler.CosineAnnealingLR(
        optimizer, T_max=args.updates, eta_min=args.lr * 0.1
    )
    use_amp = device.type == "cuda"
    amp_dtype = torch.bfloat16 if use_amp else torch.float32
    rng = np.random.default_rng(args.seed)

    print(
        f"Milestone 2 Pure-Rust RL | params={count_parameters(model):,} device={device} "
        f"| selfplay={args.selfplay_games} + craft={args.craft_games} eps/upd | threads={args.threads} "
        f"| updates={args.updates} lr={args.lr} kl={args.kl_start}->{args.kl_end} stateless={args.stateless}"
    )

    pacnet_path = out_dir / "policy.pacnet"
    best_avg_wr = -1.0
    total_episodes = 0
    total_decisions = 0
    t_start = time.perf_counter()

    for update in range(1, args.updates + 1):
        frac = (update - 1) / max(1, args.updates - 1)
        kl_coef = args.kl_start + (args.kl_end - args.kl_start) * frac
        shape_scale = max(0.05, 1.0 - 0.95 * frac)

        # 1. Export current weights to .pacnet (instant) & collect full episodes in pure Rust
        export_pacnet(model, pacnet_path)
        t_r0 = time.perf_counter()
        shards: List[Dict[str, np.ndarray]] = []
        sp_stats = None
        cr_stats = None
        if args.selfplay_games > 0:
            sp_dir = out_dir / "shard_sp"
            sp_stats = run_rust_rollout(
                bin_path, pacnet_path, craft_opp, args.selfplay_games, args.threads,
                args.seed + update * 1000, True, args.temperature, args.max_moves_per_stage,
                args.stateless, args.gamma, args.gae_lambda, shape_scale, sp_dir,
            )
            shards.append(load_rl_shard(sp_dir))
            total_episodes += int(sp_stats["episodes"])
            total_decisions += int(sp_stats["decisions"])
        if args.craft_games > 0:
            cr_dir = out_dir / "shard_craft"
            cr_stats = run_rust_rollout(
                bin_path, pacnet_path, craft_opp, args.craft_games, args.threads,
                args.seed + 500000 + update * 1000, False, args.temperature, args.max_moves_per_stage,
                args.stateless, args.gamma, args.gae_lambda, shape_scale, cr_dir,
            )
            shards.append(load_rl_shard(cr_dir))
            total_episodes += int(cr_stats["episodes"])
            total_decisions += int(cr_stats["decisions"])
        t_roll = time.perf_counter() - t_r0

        # 2. GPU PPO + UPGO + decaying KL-to-BC update
        t_l0 = time.perf_counter()
        model.train()
        stats = {"pg": [], "upgo": [], "vf": [], "kl": [], "ent": [], "clip": []}
        step_decisions = sum(len(s["action"]) for s in shards)

        for shard in shards:
            n = len(shard["action"])
            adv_raw = np.array(shard["advantages"], dtype=np.float32)
            adv_mean = float(adv_raw.mean())
            adv_std = float(adv_raw.std()) + 1e-8
            shard_norm = dict(shard)
            shard_norm["advantages"] = (adv_raw - adv_mean) / adv_std
            all_idx = np.arange(n, dtype=np.int64)
            ac = np.array(shard["action_count"], dtype=np.int16)

            for _ in range(args.ppo_epochs):
                batches = _bucketed_batches(all_idx, ac, args.batch_size, rng, shuffle=True)
                for mb_idx in batches:
                    if len(mb_idx) < 16:
                        continue
                    mb = gather_rl_csr_batch(shard_norm, mb_idx, device)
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

                        adv = mb["advantages"]
                        s1 = ratio * adv
                        s2 = torch.clamp(ratio, 1.0 - args.clip_eps, 1.0 + args.clip_eps) * adv
                        pg_loss = -torch.min(s1, s2).mean()

                        upgo_w = torch.clamp(ratio, 0.0, 1.0 + args.clip_eps)
                        upgo_loss = -(upgo_w * mb["upgo_adv"]).mean()

                        v_pred = expected_value_from_logits(out["placement_logits"])
                        vf_loss = F.smooth_l1_loss(v_pred, mb["returns"]) + 0.25 * F.cross_entropy(
                            out["placement_logits"].float(), mb["placement"].clamp(0, 7)
                        )
                        aux_loss = 0.05 * F.cross_entropy(
                            out["round_result_logits"].float(), mb["round_result"]
                        ) + 0.02 * F.smooth_l1_loss(
                            out["hp_delta_pred"].float(), mb["round_hp_delta"] / 20.0
                        )

                        ref_jlp = ref_out["joint_log_probs"].float()
                        ref_probs = F.softmax(ref_jlp, dim=-1) * mb["action_mask"].float()
                        kl = (ref_probs * (ref_jlp - jlp)).sum(dim=-1).clamp(min=0.0).mean()

                        cur_probs = F.softmax(jlp, dim=-1) * mb["action_mask"].float()
                        ent = -(cur_probs * jlp.clamp(min=-20.0)).sum(dim=-1).mean()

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

                    stats["pg"].append(pg_loss.item())
                    stats["upgo"].append(upgo_loss.item())
                    stats["vf"].append(vf_loss.item())
                    stats["kl"].append(kl.item())
                    stats["ent"].append(ent.item())
                    stats["clip"].append(((ratio - 1.0).abs() > args.clip_eps).float().mean().item())

        scheduler.step()
        t_learn = time.perf_counter() - t_l0
        dps = step_decisions / max(t_roll + t_learn, 1e-6)
        wr_cr = cr_stats["winrate"] * 100.0 if cr_stats else 50.0
        sp_wr = sp_stats["winrate"] * 100.0 if sp_stats else 50.0
        print(
            f"Upd {update:03d}/{args.updates} | roll={t_roll:.1f}s lrn={t_learn:.1f}s ({dps:.0f} dec/s) "
            f"| wr_prac={sp_wr:4.1f}%(n={total_episodes}) wr_craft={wr_cr:4.1f}%(n={args.craft_games}) "
            f"| kl={np.mean(stats['kl']):.3f} ent={np.mean(stats['ent']):.2f} vf={np.mean(stats['vf']):.3f} "
            f"clip={100*np.mean(stats['clip']):.1f}% shp={shape_scale:.2f}"
        )

        if update % args.eval_every == 0 or update == args.updates:
            export_pacnet(model, pacnet_path)
            ev_p = run_rust_eval(
                bin_path, pacnet_path, prac_opp, args.eval_games, args.threads,
                args.seed + 900000, args.max_moves_per_stage, args.stateless,
            )
            ev_c = run_rust_eval(
                bin_path, pacnet_path, craft_opp, args.eval_games, args.threads,
                args.seed + 950000, args.max_moves_per_stage, args.stateless,
            )
            avg_wr = 0.5 * (ev_p["winrate"] + ev_c["winrate"])
            print(
                f"[EVAL upd={update:03d} n={args.eval_games}] "
                f"vs practice-policy.json: wr={ev_p['winrate']*100:.1f}% place={ev_p['mean_place']:.2f} 1st={ev_p['first']*100:.1f}% ({ev_p['sec']:.1f}s) | "
                f"vs craft-v11.json: wr={ev_c['winrate']*100:.1f}% place={ev_c['mean_place']:.2f} 1st={ev_c['first']*100:.1f}% ({ev_c['sec']:.1f}s)"
            )
            payload = {
                "config": cfg.to_dict(),
                "model_state": model.state_dict(),
                "update": update,
                "eval_practice": ev_p,
                "eval_craft": ev_c,
            }
            torch.save(payload, out_dir / "latest_rl.pt")
            if avg_wr > best_avg_wr:
                best_avg_wr = avg_wr
                torch.save(payload, out_dir / "best_rl.pt")
                export_pacnet(model, out_dir / "best_rl.pacnet")
                print(f"  -> Saved new best_rl.pt (avg_wr={avg_wr*100:.1f}%)")

    total_min = (time.perf_counter() - t_start) / 60.0
    print(
        f"Milestone 2 Pure-Rust RL complete in {total_min:.1f} min "
        f"({total_episodes:,} episodes, {total_decisions:,} decisions) | best avg_wr={best_avg_wr*100:.1f}%"
    )


if __name__ == "__main__":
    main()
