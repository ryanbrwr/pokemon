"""AlphaStar-style Entity Transformer + GRU + Factorized Pointer Policy (Milestone 1).

Architecture:
  1. Global Encoder: MLP over 372 global economy/tempo/trait/lobby features.
  2. Entity Transformer: Pre-norm self-attention over up to 128 structured unit/shop/rival
     entity tokens with learned group embeddings (own board, bench, shop, 7 rivals).
  3. Recurrent Core: GRU over [global_emb, entity_mean_pool, entity_max_pool] to track
     economy plans, roll-down state, and scouting across steps/stages.
  4. Autoregressive Factorized Action Head:
       P(a | s) = P(kind(a) | s) * P(a | s, kind(a))
     - Kind Head: 16-way masked categorical over legal action kinds.
     - Conditional Pointer/Option Head: conditioned on action kind, scores each legal option
       via its entity pointer (gathering the Transformer-encoded entity embedding), 8x4 hex
       pointer embedding, and 40 continuous option/delta features.
     - Continuous Steering Head: tanh 2D mean [dx, dy] for carousel `steer`.
  5. Critic & Auxiliary Heads:
     - 8-way categorical placement distribution (expected placement + distributional value).
     - Next-round PvP outcome (3-way: defeat / none-or-draw / win) + HP delta regression.
"""
from __future__ import annotations

from dataclasses import asdict, dataclass
import math
from typing import Dict, Optional, Tuple

import torch
import torch.nn as nn
import torch.nn.functional as F

NUM_ENTITY_GROUPS = 10
NUM_HEXES = 32  # 8 columns x 4 rows (row 0 = bench, rows 1..3 = board)


@dataclass
class ModelConfig:
    global_dim: int = 372
    entity_dim: int = 91
    action_feat_dim: int = 56
    num_action_kinds: int = 16
    d_model: int = 128
    n_heads: int = 4
    n_layers: int = 2
    dropout: float = 0.05

    def to_dict(self) -> dict:
        return asdict(self)

    @classmethod
    def from_dict(cls, d: dict) -> "ModelConfig":
        return cls(**{k: v for k, v in d.items() if k in cls.__dataclass_fields__})


class EntityTransformerBlock(nn.Module):
    """Pre-norm Transformer encoder block with explicit mask handling (MPS & ONNX safe)."""

    def __init__(self, d_model: int, n_heads: int, dropout: float = 0.05):
        super().__init__()
        self.d_model = d_model
        self.n_heads = n_heads
        self.head_dim = d_model // n_heads
        self.norm1 = nn.LayerNorm(d_model)
        self.qkv = nn.Linear(d_model, 3 * d_model)
        self.proj = nn.Linear(d_model, d_model)
        self.drop = nn.Dropout(dropout)
        self.norm2 = nn.LayerNorm(d_model)
        self.ffn = nn.Sequential(
            nn.Linear(d_model, d_model * 2),
            nn.GELU(),
            nn.Dropout(dropout),
            nn.Linear(d_model * 2, d_model),
            nn.Dropout(dropout),
        )

    def forward(self, x: torch.Tensor, entity_mask: torch.Tensor) -> torch.Tensor:
        # x: [B, E, D], entity_mask: [B, E] bool (True = valid token)
        b, e, d = x.shape
        h = self.norm1(x)
        qkv = self.qkv(h).view(b, e, 3, self.n_heads, self.head_dim)
        q, k, v = qkv.unbind(dim=2)  # each [B, E, H, Dh]
        q = q.transpose(1, 2)        # [B, H, E, Dh]
        k = k.transpose(1, 2)
        v = v.transpose(1, 2)

        scores = torch.matmul(q, k.transpose(-2, -1)) / math.sqrt(self.head_dim)
        # Mask invalid keys; always keep token 0 unmasked if all are invalid to avoid NaN softmax.
        any_valid = entity_mask.any(dim=-1, keepdim=True)
        safe_mask = entity_mask.clone()
        safe_mask[:, 0] = safe_mask[:, 0] | (~any_valid[:, 0])
        scores = scores.masked_fill(~safe_mask[:, None, None, :], -1e4)
        attn = F.softmax(scores, dim=-1)
        attn = self.drop(attn)
        out = torch.matmul(attn, v).transpose(1, 2).contiguous().view(b, e, d)
        x = x + self.drop(self.proj(out))
        x = x + self.ffn(self.norm2(x))
        return x * entity_mask.unsqueeze(-1).to(x.dtype)


class EntityPolicy(nn.Module):
    def __init__(self, cfg: ModelConfig):
        super().__init__()
        self.cfg = cfg
        d = cfg.d_model

        # 1. Global encoder
        self.global_enc = nn.Sequential(
            nn.Linear(cfg.global_dim, d),
            nn.LayerNorm(d),
            nn.GELU(),
            nn.Linear(d, d),
            nn.LayerNorm(d),
            nn.GELU(),
        )

        # 2. Entity encoder + Transformer
        self.entity_in = nn.Sequential(
            nn.Linear(cfg.entity_dim, d),
            nn.LayerNorm(d),
            nn.GELU(),
        )
        self.group_emb = nn.Embedding(NUM_ENTITY_GROUPS + 1, d)  # index 10 = padding
        self.blocks = nn.ModuleList(
            [EntityTransformerBlock(d, cfg.n_heads, cfg.dropout) for _ in range(cfg.n_layers)]
        )
        self.entity_norm = nn.LayerNorm(d)

        # 3. Recurrent core (GRU over [global, entity_mean, entity_max])
        self.core_in = nn.Sequential(
            nn.Linear(d * 3, d),
            nn.LayerNorm(d),
            nn.GELU(),
        )
        self.gru = nn.GRUCell(d, d)
        self.core_norm = nn.LayerNorm(d)

        # 4. Autoregressive Factorized Action Head
        self.kind_head = nn.Linear(d, cfg.num_action_kinds)
        self.kind_emb = nn.Embedding(cfg.num_action_kinds + 1, d)  # index 16 = padding
        self.hex_emb = nn.Embedding(NUM_HEXES + 1, d)              # index 32 = none
        self.action_feat_enc = nn.Sequential(
            nn.Linear(cfg.action_feat_dim, d),
            nn.LayerNorm(d),
            nn.GELU(),
        )
        # Scores each legal option conditioned on [core_h, kind_emb, action_feat, entity_ptr, hex_ptr]
        self.option_query = nn.Linear(d, d)
        self.option_key = nn.Sequential(
            nn.Linear(d * 4, d),
            nn.LayerNorm(d),
            nn.GELU(),
            nn.Linear(d, d),
        )
        self.option_bias = nn.Linear(d, 1)

        # Continuous carousel steering head
        self.steer_head = nn.Sequential(
            nn.Linear(d, d // 2),
            nn.GELU(),
            nn.Linear(d // 2, 2),
        )

        # 5. Distributional critic (8-way placement) & auxiliary heads
        self.placement_head = nn.Linear(d, 8)
        self.round_result_head = nn.Linear(d, 3)  # classes: 0=defeat(-1), 1=none/draw(0), 2=win(+1)
        self.hp_delta_head = nn.Linear(d, 1)

    def init_hidden(self, batch_size: int, device: torch.device) -> torch.Tensor:
        return torch.zeros(batch_size, self.cfg.d_model, device=device)

    def forward(
        self,
        global_obs: torch.Tensor,        # [B, G]
        entities: torch.Tensor,          # [B, E, De]
        entity_group: torch.Tensor,      # [B, E] int64 (-1 for pad)
        entity_mask: torch.Tensor,       # [B, E] bool
        action_feats: torch.Tensor,      # [B, A, Da]
        action_kind: torch.Tensor,       # [B, A] int64 (-1 for pad)
        action_entity_idx: torch.Tensor, # [B, A] int64 (-1 for none)
        action_target_hex: torch.Tensor, # [B, A] int64 (-1 for none)
        action_mask: torch.Tensor,       # [B, A] bool
        hidden: Optional[torch.Tensor] = None,  # [B, D] (or [B_seq, D] when seq_len > 1)
        seq_len: int = 1,
    ) -> Dict[str, torch.Tensor]:
        b, e, _ = entities.shape
        _, a, _ = action_feats.shape
        d = self.cfg.d_model

        # 1. Encode global
        g_emb = self.global_enc(global_obs)  # [B, D]

        # 2. Encode entities with Transformer
        safe_group = torch.where(entity_mask, entity_group.clamp(0, NUM_ENTITY_GROUPS - 1), NUM_ENTITY_GROUPS)
        ent = self.entity_in(entities) + self.group_emb(safe_group)
        ent = ent * entity_mask.unsqueeze(-1).to(ent.dtype)
        for blk in self.blocks:
            ent = blk(ent, entity_mask)
        ent = self.entity_norm(ent) * entity_mask.unsqueeze(-1).to(ent.dtype)  # [B, E, D]

        # Masked mean + max pooling over entities
        denom = entity_mask.sum(dim=1, keepdim=True).clamp(min=1).to(ent.dtype)
        ent_mean = ent.sum(dim=1) / denom  # [B, D]
        ent_for_max = ent.masked_fill(~entity_mask.unsqueeze(-1), -1e4)
        ent_max = torch.where(
            entity_mask.any(dim=1, keepdim=True),
            ent_for_max.max(dim=1).values,
            torch.zeros_like(ent_mean),
        )

        # 3. Recurrent core
        core_in = self.core_in(torch.cat([g_emb, ent_mean, ent_max], dim=-1))
        if seq_len > 1:
            n_seq = b // seq_len
            core_seq = core_in.view(n_seq, seq_len, d)
            h_cur = self.init_hidden(n_seq, global_obs.device).to(core_in.dtype) if hidden is None else hidden.to(core_in.dtype)
            hs = []
            for t in range(seq_len):
                h_cur = self.gru(core_seq[:, t], h_cur)
                hs.append(h_cur)
            next_hidden = torch.stack(hs, dim=1).reshape(b, d)
        else:
            if hidden is None:
                hidden = self.init_hidden(b, global_obs.device)
            next_hidden = self.gru(core_in, hidden)
        h = self.core_norm(next_hidden)  # [B, D]

        # 4a. Action Kind logits (masked to legal kinds)
        raw_kind_logits = self.kind_head(h)  # [B, K]
        # Build [B, K] legal-kind mask from action_kind & action_mask
        safe_kind = torch.where(
            action_mask,
            action_kind.clamp(0, self.cfg.num_action_kinds - 1),
            self.cfg.num_action_kinds,
        )
        kind_one_hot = F.one_hot(safe_kind, num_classes=self.cfg.num_action_kinds + 1)[..., : self.cfg.num_action_kinds]
        kind_legal_mask = (kind_one_hot.sum(dim=1) > 0)  # [B, K] bool
        kind_logits = raw_kind_logits.masked_fill(~kind_legal_mask, -1e4)
        kind_log_probs = F.log_softmax(kind_logits, dim=-1)  # [B, K]

        # 4b. Conditional Option/Pointer logits
        a_feat_emb = self.action_feat_enc(action_feats)  # [B, A, D]
        a_kind_emb = self.kind_emb(safe_kind)            # [B, A, D]

        # Gather entity embeddings via pointer index
        has_ent_ptr = action_mask & (action_entity_idx >= 0) & (action_entity_idx < e)
        safe_ent_idx = torch.where(has_ent_ptr, action_entity_idx.clamp(0, e - 1), 0)
        gathered_ent = torch.gather(
            ent, dim=1, index=safe_ent_idx.unsqueeze(-1).expand(-1, -1, d)
        )
        gathered_ent = gathered_ent * has_ent_ptr.unsqueeze(-1).to(ent.dtype)

        # Hex pointer embedding
        has_hex_ptr = action_mask & (action_target_hex >= 0) & (action_target_hex < NUM_HEXES)
        safe_hex = torch.where(has_hex_ptr, action_target_hex.clamp(0, NUM_HEXES - 1), NUM_HEXES)
        a_hex_emb = self.hex_emb(safe_hex) * has_hex_ptr.unsqueeze(-1).to(ent.dtype)

        opt_key = self.option_key(
            torch.cat([a_kind_emb, a_feat_emb, gathered_ent, a_hex_emb], dim=-1)
        )  # [B, A, D]
        q = self.option_query(h).unsqueeze(1)  # [B, 1, D]
        option_logits = (q * opt_key).sum(dim=-1) / math.sqrt(d) + self.option_bias(opt_key).squeeze(-1)
        option_logits = option_logits.masked_fill(~action_mask, -1e4)  # [B, A]

        # Exact factorized joint log-probability:
        #   log P(a | s) = log P(kind(a) | s) + log P(a | s, kind(a))
        # Compute per-kind log-sum-exp over legal options belonging to each kind.
        # kind_one_hot: [B, A, K]
        per_kind_logits = option_logits.unsqueeze(-1).masked_fill(kind_one_hot == 0, -1e4)  # [B, A, K]
        per_kind_lse = torch.logsumexp(per_kind_logits, dim=1)  # [B, K]
        action_kind_clamped = action_kind.clamp(0, self.cfg.num_action_kinds - 1)
        opt_lse = torch.gather(per_kind_lse, dim=1, index=action_kind_clamped)  # [B, A]
        within_kind_log_probs = (option_logits - opt_lse).masked_fill(~action_mask, -1e4)
        chosen_kind_log_prob = torch.gather(kind_log_probs, dim=1, index=action_kind_clamped)
        joint_log_probs = (chosen_kind_log_prob + within_kind_log_probs).masked_fill(~action_mask, -1e4)

        # 4c. Continuous steering
        steer_mean = torch.tanh(self.steer_head(h))  # [B, 2]

        # 5. Critic & auxiliary heads
        placement_logits = self.placement_head(h)        # [B, 8]
        round_result_logits = self.round_result_head(h)  # [B, 3]
        hp_delta_pred = self.hp_delta_head(h).squeeze(-1)  # [B]

        return {
            "joint_log_probs": joint_log_probs,
            "kind_logits": kind_logits,
            "kind_log_probs": kind_log_probs,
            "kind_legal_mask": kind_legal_mask,
            "within_kind_log_probs": within_kind_log_probs,
            "option_logits": option_logits,
            "steer_mean": steer_mean,
            "placement_logits": placement_logits,
            "round_result_logits": round_result_logits,
            "hp_delta_pred": hp_delta_pred,
            "next_hidden": next_hidden,
        }

    @torch.no_grad()
    def act(
        self,
        obs_tensors: Dict[str, torch.Tensor],
        hidden: Optional[torch.Tensor] = None,
        greedy: bool = False,
        temperature: float = 1.0,
    ) -> Tuple[torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor]:
        """Select actions for a batch of environments.
        Returns: (action_idx [B], steer [B, 2], log_prob [B], next_hidden [B, D]).
        """
        out = self.forward(
            global_obs=obs_tensors["global_obs"],
            entities=obs_tensors["entities"],
            entity_group=obs_tensors["entity_group"],
            entity_mask=obs_tensors["entity_mask"],
            action_feats=obs_tensors["action_feats"],
            action_kind=obs_tensors["action_kind"],
            action_entity_idx=obs_tensors["action_entity_idx"],
            action_target_hex=obs_tensors["action_target_hex"],
            action_mask=obs_tensors["action_mask"],
            hidden=hidden,
        )
        joint_lp = out["joint_log_probs"]
        if greedy:
            action = joint_lp.argmax(dim=-1)
        else:
            probs = F.softmax(joint_lp / max(temperature, 1e-4), dim=-1)
            action = torch.multinomial(probs, num_samples=1).squeeze(-1)
        log_prob = torch.gather(joint_lp, dim=1, index=action.unsqueeze(-1)).squeeze(-1)
        return action, out["steer_mean"], log_prob, out["next_hidden"]


def count_parameters(model: nn.Module) -> int:
    return sum(p.numel() for p in model.parameters() if p.requires_grad)


def export_pacnet(model: EntityPolicy, out_path: str | "os.PathLike[str]") -> None:
    """Export EntityPolicy weights to a flat little-endian `.pacnet` binary for pure-Rust inference."""
    import json
    import struct
    from pathlib import Path

    path = Path(out_path)
    path.parent.mkdir(parents=True, exist_ok=True)
    state = model.state_dict()
    tensors_meta = []
    chunks = []
    offset = 0
    for name, tensor in state.items():
        arr = tensor.detach().cpu().contiguous().to(torch.float32).numpy()
        raw = arr.tobytes()
        tensors_meta.append(
            {
                "name": name,
                "shape": list(arr.shape),
                "offset": offset,
                "len": int(arr.size),
            }
        )
        chunks.append(raw)
        offset += int(arr.size)
    header = json.dumps({"config": model.cfg.to_dict(), "tensors": tensors_meta}).encode("utf-8")
    tmp = path.with_suffix(path.suffix + ".tmp")
    with open(tmp, "wb") as f:
        f.write(b"PACNET01")
        f.write(struct.pack("<I", len(header)))
        f.write(header)
        for c in chunks:
            f.write(c)
    tmp.replace(path)


def import_pacnet(path: str | "os.PathLike[str]") -> EntityPolicy:
    """Load an EntityPolicy from a `.pacnet` written by `export_pacnet`."""
    import json
    import struct

    import numpy as np

    raw = open(path, "rb").read()
    assert raw[:8] == b"PACNET01", "not a .pacnet file"
    (hlen,) = struct.unpack("<I", raw[8:12])
    header = json.loads(raw[12 : 12 + hlen])
    data = np.frombuffer(raw, dtype="<f4", offset=12 + hlen)
    model = EntityPolicy(ModelConfig(**header["config"]))
    state = model.state_dict()
    for t in header["tensors"]:
        arr = data[t["offset"] : t["offset"] + t["len"]].reshape(t["shape"])
        state[t["name"]] = torch.from_numpy(arr.copy()).to(state[t["name"]].dtype)
    model.load_state_dict(state)
    return model



class _ActorExport(nn.Module):
    """Inference-only actor signature for the Rust GPU batcher: dense padded tensors in, tuple out."""

    def __init__(self, model: EntityPolicy):
        super().__init__()
        self.model = model

    def forward(
        self,
        global_obs: torch.Tensor,
        entities: torch.Tensor,
        entity_group: torch.Tensor,
        entity_mask: torch.Tensor,
        action_feats: torch.Tensor,
        action_kind: torch.Tensor,
        action_entity_idx: torch.Tensor,
        action_target_hex: torch.Tensor,
        action_mask: torch.Tensor,
    ) -> Tuple[torch.Tensor, torch.Tensor, torch.Tensor]:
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
            hidden=None,
        )
        probs = F.softmax(out["placement_logits"].float(), dim=-1)
        rewards = torch.linspace(1.0, -1.0, 8, device=probs.device, dtype=probs.dtype)
        value = (probs * rewards).sum(dim=-1)
        return out["joint_log_probs"].float(), out["steer_mean"].float(), value


def _actor_example_inputs(cfg: ModelConfig, b: int, e: int, a: int, device: torch.device):
    g = torch.Generator().manual_seed(b * 1000 + e * 10 + a)
    ec = torch.randint(1, e + 1, (b,), generator=g)
    ac = torch.randint(1, a + 1, (b,), generator=g)
    entity_mask = torch.arange(e)[None, :] < ec[:, None]
    action_mask = torch.arange(a)[None, :] < ac[:, None]
    akind = torch.randint(0, cfg.num_action_kinds, (b, a), generator=g).masked_fill(~action_mask, -1)
    return [
        t.to(device)
        for t in (
            torch.randn(b, cfg.global_dim, generator=g),
            torch.randn(b, e, cfg.entity_dim, generator=g) * entity_mask[..., None],
            torch.randint(0, NUM_ENTITY_GROUPS, (b, e), generator=g).masked_fill(~entity_mask, -1),
            entity_mask,
            torch.randn(b, a, cfg.action_feat_dim, generator=g) * action_mask[..., None],
            akind,
            torch.randint(-1, e, (b, a), generator=g).masked_fill(~action_mask, -1),
            torch.randint(-1, NUM_HEXES, (b, a), generator=g).masked_fill(~action_mask, -1),
            action_mask,
        )
    ]


def export_actor_torchscript(model: EntityPolicy, out_path: str | "os.PathLike[str]") -> None:
    """Trace a CPU fp32 copy of the actor to TorchScript for the Rust (`tch`) GPU inference batcher."""
    import copy
    from pathlib import Path

    path = Path(out_path)
    path.parent.mkdir(parents=True, exist_ok=True)
    actor = _ActorExport(copy.deepcopy(model).float().cpu().eval())
    with torch.no_grad():
        traced = torch.jit.trace(actor, tuple(_actor_example_inputs(model.cfg, 3, 17, 29, torch.device("cpu"))))
    tmp = path.with_suffix(path.suffix + ".tmp")
    traced.save(str(tmp))
    tmp.replace(path)
