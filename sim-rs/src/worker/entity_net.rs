//! Pure-Rust, zero-dependency forward pass for AlphaStar-style `EntityPolicy` (`.pacnet`).
//!
//! Designed for lock-free multi-threaded self-play and evaluation across 32–256 CPU cores
//! without Python, GIL, or ONNX Runtime C++ linking. Uses per-thread scratch buffers so
//! hot-path inference performs zero heap allocations.

use crate::worker::batch_env::{ACTION_FEAT_DIM, ENTITY_DIM, GLOBAL_DIM, MAX_ACTIONS, MAX_ENTITIES, SlotOutput};
use std::collections::HashMap;
use std::path::Path;

const NUM_ENTITY_GROUPS: usize = 10;
const NUM_HEXES: usize = 32;
const PLACEMENT_REWARDS: [f32; 8] = [
    1.0,
    5.0 / 7.0,
    3.0 / 7.0,
    1.0 / 7.0,
    -1.0 / 7.0,
    -3.0 / 7.0,
    -5.0 / 7.0,
    -1.0,
];

#[derive(Clone)]
struct Linear {
    w: Vec<f32>, // [out_dim * in_dim] row-major
    b: Vec<f32>, // [out_dim]
    in_dim: usize,
    out_dim: usize,
}

impl Linear {
    #[inline]
    fn forward(&self, x: &[f32], out: &mut [f32]) {
        let in_d = self.in_dim;
        for o in 0..self.out_dim {
            let row = &self.w[o * in_d..(o + 1) * in_d];
            let mut acc = self.b[o];
            for i in 0..in_d {
                acc += row[i] * x[i];
            }
            out[o] = acc;
        }
    }

    /// Batched `Y[m, out_dim] = X[m, in_dim] @ W[out_dim, in_dim]^T + b` via SIMD SGEMM.
    #[inline]
    fn forward_batch(&self, x: &[f32], m: usize, out: &mut [f32]) {
        if m == 0 {
            return;
        }
        unsafe {
            matrixmultiply::sgemm(
                m,
                self.in_dim,
                self.out_dim,
                1.0,
                x.as_ptr(),
                self.in_dim as isize,
                1,
                self.w.as_ptr(),
                1,
                self.in_dim as isize,
                0.0,
                out.as_mut_ptr(),
                self.out_dim as isize,
                1,
            );
        }
        let od = self.out_dim;
        for row in 0..m {
            let dst = &mut out[row * od..(row + 1) * od];
            for o in 0..od {
                dst[o] += self.b[o];
            }
        }
    }
}

#[derive(Clone)]
struct LayerNorm {
    w: Vec<f32>,
    b: Vec<f32>,
    dim: usize,
}

impl LayerNorm {
    #[inline]
    fn forward_inplace(&self, x: &mut [f32]) {
        let d = self.dim;
        let mut mean = 0.0f32;
        for &v in &x[..d] {
            mean += v;
        }
        mean /= d as f32;
        let mut var = 0.0f32;
        for &v in &x[..d] {
            let diff = v - mean;
            var += diff * diff;
        }
        let inv_std = 1.0f32 / (var / d as f32 + 1e-5f32).sqrt();
        for i in 0..d {
            x[i] = (x[i] - mean) * inv_std * self.w[i] + self.b[i];
        }
    }

    #[inline]
    fn forward(&self, x: &[f32], out: &mut [f32]) {
        out[..self.dim].copy_from_slice(&x[..self.dim]);
        self.forward_inplace(out);
    }
}

#[derive(Clone)]
struct Embedding {
    w: Vec<f32>,
    dim: usize,
    num_embeddings: usize,
}

impl Embedding {
    #[inline]
    fn row(&self, idx: usize) -> &[f32] {
        let i = idx.min(self.num_embeddings - 1);
        &self.w[i * self.dim..(i + 1) * self.dim]
    }
}

#[derive(Clone)]
struct TransformerBlock {
    norm1: LayerNorm,
    qkv: Linear,
    proj: Linear,
    norm2: LayerNorm,
    ffn0: Linear,
    ffn3: Linear,
    n_heads: usize,
    head_dim: usize,
}

#[derive(Clone)]
struct GruCell {
    w_ih: Vec<f32>, // [3*D, D]
    w_hh: Vec<f32>, // [3*D, D]
    b_ih: Vec<f32>, // [3*D]
    b_hh: Vec<f32>, // [3*D]
    d: usize,
}

impl GruCell {
    fn step(&self, x: &[f32], h: &[f32], out: &mut [f32]) {
        let d = self.d;
        let mut gi = [0.0f32; 3 * 512];
        let mut gh = [0.0f32; 3 * 512];
        let n3 = 3 * d;
        for o in 0..n3 {
            let row_i = &self.w_ih[o * d..(o + 1) * d];
            let row_h = &self.w_hh[o * d..(o + 1) * d];
            let mut ai = self.b_ih[o];
            let mut ah = self.b_hh[o];
            for k in 0..d {
                ai += row_i[k] * x[k];
                ah += row_h[k] * h[k];
            }
            gi[o] = ai;
            gh[o] = ah;
        }
        for j in 0..d {
            let r = sigmoid(gi[j] + gh[j]);
            let z = sigmoid(gi[d + j] + gh[d + j]);
            let n = (gi[2 * d + j] + r * gh[2 * d + j]).tanh();
            out[j] = (1.0 - z) * n + z * h[j];
        }
    }
}

#[inline]
fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

/// Branch-free, auto-vectorizable `exp` (Cephes polynomial, ~1 ulp on the clamped range).
#[inline(always)]
fn fast_exp(x: f32) -> f32 {
    let x = x.clamp(-87.3, 88.7);
    let n = (x * std::f32::consts::LOG2_E).round();
    let r = x - n * 0.693_359_4 + n * 2.121_944_4e-4;
    let p = 1.987_569_1e-4f32;
    let p = p * r + 1.398_199_9e-3;
    let p = p * r + 8.333_452e-3;
    let p = p * r + 4.166_579_6e-2;
    let p = p * r + 1.666_666_5e-1;
    let p = p * r + 5.000_000_1e-1;
    let y = p * r * r + r + 1.0;
    f32::from_bits(((n as i32 + 127) << 23) as u32) * y
}

/// Exact GELU using Abramowitz & Stegun 7.1.26 erf approximation (max error < 1.5e-7).
#[inline(always)]
fn gelu(x: f32) -> f32 {
    let z = x * std::f32::consts::FRAC_1_SQRT_2;
    let sign = if z < 0.0 { -1.0 } else { 1.0 };
    let az = z.abs();
    let t = 1.0 / (1.0 + 0.3275911 * az);
    let poly = t
        * (0.254829592
            + t * (-0.284496736 + t * (1.421413741 + t * (-1.453152027 + t * 1.061405429))));
    let erf = sign * (1.0 - poly * fast_exp(-az * az));
    0.5 * x * (1.0 + erf)
}

#[inline]
fn gelu_inplace(x: &mut [f32]) {
    for v in x.iter_mut() {
        *v = gelu(*v);
    }
}

/// Read-only weights of `EntityPolicy`, safely shareable across worker threads via `Arc`.
pub struct EntityNet {
    pub d_model: usize,
    pub n_heads: usize,
    pub num_action_kinds: usize,
    global_0: Linear,
    global_1: LayerNorm,
    global_3: Linear,
    global_4: LayerNorm,
    entity_0: Linear,
    entity_1: LayerNorm,
    group_emb: Embedding,
    blocks: Vec<TransformerBlock>,
    entity_norm: LayerNorm,
    core_0: Linear,
    core_1: LayerNorm,
    gru: GruCell,
    core_norm: LayerNorm,
    kind_head: Linear,
    action_feat_0: Linear,
    action_feat_1: LayerNorm,
    option_query: Linear,
    // option_key.0 (Linear 4d->d) split by input block: kind/hex rows are precomputed tables
    // (bias folded into kind_tab); action-feat and entity blocks run as d->d SGEMMs.
    ok_kind_tab: Vec<f32>,
    ok_hex_tab: Vec<f32>,
    ok_af: Linear,
    ok_ent: Linear,
    option_key_1: LayerNorm,
    option_key_3: Linear,
    option_bias: Linear,
    steer_0: Linear,
    steer_2: Linear,
    placement_head: Linear,
}

/// Per-thread reusable scratch buffers (zero heap allocation during rollouts).
pub struct NetScratch {
    pub ent: Vec<f32>,
    pub ent_norm: Vec<f32>,
    pub qkv: Vec<f32>,
    pub attn_out: Vec<f32>,
    pub scores: Vec<f32>, // [MAX_ENTITIES * MAX_ENTITIES] attention matrix
    pub ffn_mid: Vec<f32>,
    pub ffn_out: Vec<f32>,
    pub af_emb: Vec<f32>,
    pub ent_proj: Vec<f32>,
    pub opt_mid: Vec<f32>,
    pub opt_key: Vec<f32>,
    pub option_logits: Vec<f32>,
    pub joint_log_probs: Vec<f32>,
}

impl NetScratch {
    pub fn new(d: usize) -> Self {
        Self {
            ent: vec![0.0; MAX_ENTITIES * d],
            ent_norm: vec![0.0; MAX_ENTITIES * d],
            qkv: vec![0.0; MAX_ENTITIES * 3 * d],
            attn_out: vec![0.0; MAX_ENTITIES * d],
            scores: vec![0.0; MAX_ENTITIES * MAX_ENTITIES],
            ffn_mid: vec![0.0; MAX_ENTITIES * d * 2],
            ffn_out: vec![0.0; MAX_ENTITIES * d],
            af_emb: vec![0.0; MAX_ACTIONS * d],
            ent_proj: vec![0.0; MAX_ENTITIES * d],
            opt_mid: vec![0.0; MAX_ACTIONS * d],
            opt_key: vec![0.0; MAX_ACTIONS * d],
            option_logits: vec![0.0; MAX_ACTIONS],
            joint_log_probs: vec![0.0; MAX_ACTIONS],
        }
    }
}

pub struct NetOutput {
    pub steer: [f32; 2],
    pub value: f32,
    pub placement_logits: [f32; 8],
}

/// Insert zero input columns into a `[out, in]` row-major weight at `(index, count)` positions of the old input.
fn insert_input_columns(shape: &mut [usize], w: &mut Vec<f32>, inserts: &[(usize, usize)]) {
    let (out, old_in) = (shape[0], shape[1]);
    let add: usize = inserts.iter().map(|x| x.1).sum();
    let new_in = old_in + add;
    let mut nw = Vec::with_capacity(out * new_in);
    for o in 0..out {
        let row = &w[o * old_in..(o + 1) * old_in];
        let mut prev = 0;
        for &(at, n) in inserts {
            nw.extend_from_slice(&row[prev..at]);
            nw.extend(std::iter::repeat_n(0.0, n));
            prev = at;
        }
        nw.extend_from_slice(&row[prev..]);
    }
    shape[1] = new_in;
    *w = nw;
}

/// Checkpoints trained on 6.11.2 read 31 traits; v7 adds STELLAR as trait 32. Widen their first
/// global and entity layers with zero weights at the new trait positions, so the net computes
/// exactly what it did before for every input without STELLAR (warm start for the new features).
fn upgrade_v6_inputs(map: &mut HashMap<String, (Vec<usize>, Vec<f32>)>) {
    use crate::training::rich::{V6_GLOBAL, V6_UNIT, v6_global_inserts, v6_unit_inserts};
    if V6_UNIT == ENTITY_DIM {
        return;
    }
    if let Some((shape, w)) = map.get_mut("global_enc.0.weight") {
        if shape[1] == 18 + V6_GLOBAL {
            let inserts: Vec<(usize, usize)> = v6_global_inserts().iter().map(|&(i, n)| (18 + i, n)).collect();
            insert_input_columns(shape, w, &inserts);
        }
    }
    if let Some((shape, w)) = map.get_mut("entity_in.0.weight") {
        if shape[1] == V6_UNIT {
            insert_input_columns(shape, w, &v6_unit_inserts());
        }
    }
}

impl EntityNet {
    pub fn load(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        if raw.len() < 12 || &raw[0..8] != b"PACNET01" {
            return Err(format!("invalid .pacnet header in {}", path.display()));
        }
        let hlen = u32::from_le_bytes(raw[8..12].try_into().unwrap()) as usize;
        if raw.len() < 12 + hlen {
            return Err("truncated .pacnet header".into());
        }
        let meta: serde_json::Value = serde_json::from_slice(&raw[12..12 + hlen])
            .map_err(|e| format!("parse .pacnet header JSON: {e}"))?;
        let data_bytes = &raw[12 + hlen..];
        let mut floats = Vec::with_capacity(data_bytes.len() / 4);
        for chunk in data_bytes.chunks_exact(4) {
            floats.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
        }

        let mut map: HashMap<String, (Vec<usize>, Vec<f32>)> = HashMap::new();
        for t in meta["tensors"]
            .as_array()
            .ok_or("missing tensors array in .pacnet")?
        {
            let name = t["name"].as_str().ok_or("missing tensor name")?.to_string();
            let shape: Vec<usize> = t["shape"]
                .as_array()
                .ok_or("missing shape")?
                .iter()
                .map(|v| v.as_u64().unwrap_or(0) as usize)
                .collect();
            let offset = t["offset"].as_u64().ok_or("missing offset")? as usize;
            let len = t["len"].as_u64().ok_or("missing len")? as usize;
            if offset + len > floats.len() {
                return Err(format!("tensor {name} out of bounds"));
            }
            map.insert(name, (shape, floats[offset..offset + len].to_vec()));
        }
        upgrade_v6_inputs(&mut map);
        for (tensor, want) in [("global_enc.0.weight", GLOBAL_DIM), ("entity_in.0.weight", ENTITY_DIM)] {
            if let Some((shape, _)) = map.get(tensor) {
                if shape.get(1) != Some(&want) {
                    return Err(format!("{tensor} reads {:?} inputs; this build's observation has {want}", shape.get(1)));
                }
            }
        }

        let cfg = &meta["config"];
        let d_model = cfg["d_model"].as_u64().unwrap_or(128) as usize;
        let n_heads = cfg["n_heads"].as_u64().unwrap_or(4) as usize;
        let n_layers = cfg["n_layers"].as_u64().unwrap_or(2) as usize;
        let num_action_kinds = cfg["num_action_kinds"].as_u64().unwrap_or(16) as usize;

        let take_linear = |m: &mut HashMap<String, (Vec<usize>, Vec<f32>)>, prefix: &str| -> Result<Linear, String> {
            let (ws, w) = m.remove(&format!("{prefix}.weight")).ok_or_else(|| format!("missing {prefix}.weight"))?;
            let (_, b) = m.remove(&format!("{prefix}.bias")).ok_or_else(|| format!("missing {prefix}.bias"))?;
            Ok(Linear { w, b, out_dim: ws[0], in_dim: ws[1] })
        };
        let take_ln = |m: &mut HashMap<String, (Vec<usize>, Vec<f32>)>, prefix: &str| -> Result<LayerNorm, String> {
            let (ws, w) = m.remove(&format!("{prefix}.weight")).ok_or_else(|| format!("missing {prefix}.weight"))?;
            let (_, b) = m.remove(&format!("{prefix}.bias")).ok_or_else(|| format!("missing {prefix}.bias"))?;
            Ok(LayerNorm { w, b, dim: ws[0] })
        };
        let take_emb = |m: &mut HashMap<String, (Vec<usize>, Vec<f32>)>, prefix: &str| -> Result<Embedding, String> {
            let (ws, w) = m.remove(&format!("{prefix}.weight")).ok_or_else(|| format!("missing {prefix}.weight"))?;
            Ok(Embedding { w, num_embeddings: ws[0], dim: ws[1] })
        };

        let mut blocks = Vec::with_capacity(n_layers);
        for i in 0..n_layers {
            blocks.push(TransformerBlock {
                norm1: take_ln(&mut map, &format!("blocks.{i}.norm1"))?,
                qkv: take_linear(&mut map, &format!("blocks.{i}.qkv"))?,
                proj: take_linear(&mut map, &format!("blocks.{i}.proj"))?,
                norm2: take_ln(&mut map, &format!("blocks.{i}.norm2"))?,
                ffn0: take_linear(&mut map, &format!("blocks.{i}.ffn.0"))?,
                ffn3: take_linear(&mut map, &format!("blocks.{i}.ffn.3"))?,
                n_heads,
                head_dim: d_model / n_heads,
            });
        }

        let gru = GruCell {
            w_ih: map.remove("gru.weight_ih").ok_or("missing gru.weight_ih")?.1,
            w_hh: map.remove("gru.weight_hh").ok_or("missing gru.weight_hh")?.1,
            b_ih: map.remove("gru.bias_ih").ok_or("missing gru.bias_ih")?.1,
            b_hh: map.remove("gru.bias_hh").ok_or("missing gru.bias_hh")?.1,
            d: d_model,
        };

        let kind_emb = take_emb(&mut map, "kind_emb")?;
        let hex_emb = take_emb(&mut map, "hex_emb")?;
        let ok0 = take_linear(&mut map, "option_key.0")?;
        if ok0.in_dim != 4 * d_model || ok0.out_dim != d_model {
            return Err("option_key.0 must be Linear(4d -> d)".into());
        }
        let block = |blk: usize| -> Vec<f32> {
            let mut w = vec![0.0f32; d_model * d_model];
            for o in 0..d_model {
                let src = &ok0.w[o * 4 * d_model + blk * d_model..o * 4 * d_model + (blk + 1) * d_model];
                w[o * d_model..(o + 1) * d_model].copy_from_slice(src);
            }
            w
        };
        let table = |emb: &Embedding, w: &[f32], bias: Option<&[f32]>| -> Vec<f32> {
            let mut out = vec![0.0f32; emb.num_embeddings * d_model];
            for r in 0..emb.num_embeddings {
                let x = emb.row(r);
                for o in 0..d_model {
                    let row = &w[o * d_model..(o + 1) * d_model];
                    let mut acc = bias.map_or(0.0, |b| b[o]);
                    for i in 0..d_model {
                        acc += row[i] * x[i];
                    }
                    out[r * d_model + o] = acc;
                }
            }
            out
        };
        let ok_kind_tab = table(&kind_emb, &block(0), Some(&ok0.b));
        let ok_hex_tab = table(&hex_emb, &block(3), None);
        let ok_af = Linear { w: block(1), b: vec![0.0; d_model], in_dim: d_model, out_dim: d_model };
        let ok_ent = Linear { w: block(2), b: vec![0.0; d_model], in_dim: d_model, out_dim: d_model };

        Ok(Self {
            d_model,
            n_heads,
            num_action_kinds,
            global_0: take_linear(&mut map, "global_enc.0")?,
            global_1: take_ln(&mut map, "global_enc.1")?,
            global_3: take_linear(&mut map, "global_enc.3")?,
            global_4: take_ln(&mut map, "global_enc.4")?,
            entity_0: take_linear(&mut map, "entity_in.0")?,
            entity_1: take_ln(&mut map, "entity_in.1")?,
            group_emb: take_emb(&mut map, "group_emb")?,
            blocks,
            entity_norm: take_ln(&mut map, "entity_norm")?,
            core_0: take_linear(&mut map, "core_in.0")?,
            core_1: take_ln(&mut map, "core_in.1")?,
            gru,
            core_norm: take_ln(&mut map, "core_norm")?,
            kind_head: take_linear(&mut map, "kind_head")?,
            action_feat_0: take_linear(&mut map, "action_feat_enc.0")?,
            action_feat_1: take_ln(&mut map, "action_feat_enc.1")?,
            option_query: take_linear(&mut map, "option_query")?,
            ok_kind_tab,
            ok_hex_tab,
            ok_af,
            ok_ent,
            option_key_1: take_ln(&mut map, "option_key.1")?,
            option_key_3: take_linear(&mut map, "option_key.3")?,
            option_bias: take_linear(&mut map, "option_bias")?,
            steer_0: take_linear(&mut map, "steer_head.0")?,
            steer_2: take_linear(&mut map, "steer_head.2")?,
            placement_head: take_linear(&mut map, "placement_head")?,
        })
    }

    /// Run a single-slot forward pass, populating `scratch.joint_log_probs[..n_act]` and
    /// updating `hidden` in-place (pass `stateless = true` to feed zeros into the GRU).
    pub fn forward(
        &self,
        slot: &SlotOutput,
        hidden: &mut [f32],
        stateless: bool,
        mask_move: bool,
        scratch: &mut NetScratch,
    ) -> NetOutput {
        let d = self.d_model;
        let n_ent = (slot.entity_count.max(0) as usize).min(MAX_ENTITIES);
        let n_act = (slot.action_count.max(0) as usize).min(MAX_ACTIONS);

        // 1. Global encoder
        let mut g_tmp = [0.0f32; 512];
        let mut g_emb = [0.0f32; 512];
        self.global_0.forward(&slot.global[..GLOBAL_DIM], &mut g_tmp[..d]);
        self.global_1.forward_inplace(&mut g_tmp[..d]);
        gelu_inplace(&mut g_tmp[..d]);
        self.global_3.forward(&g_tmp[..d], &mut g_emb[..d]);
        self.global_4.forward_inplace(&mut g_emb[..d]);
        gelu_inplace(&mut g_emb[..d]);

        // 2. Entity encoder + Transformer (batched SIMD SGEMM)
        if n_ent > 0 {
            self.entity_0
                .forward_batch(&slot.entities[..n_ent * ENTITY_DIM], n_ent, &mut scratch.ent[..n_ent * d]);
            for i in 0..n_ent {
                let dst = &mut scratch.ent[i * d..(i + 1) * d];
                self.entity_1.forward_inplace(dst);
                gelu_inplace(dst);
                let grp = slot.entity_group[i].clamp(0, (NUM_ENTITY_GROUPS - 1) as i32) as usize;
                let ge = self.group_emb.row(grp);
                for j in 0..d {
                    dst[j] += ge[j];
                }
            }

            for blk in &self.blocks {
                // Pre-LN + batched QKV projection
                for i in 0..n_ent {
                    blk.norm1.forward(
                        &scratch.ent[i * d..(i + 1) * d],
                        &mut scratch.ent_norm[i * d..(i + 1) * d],
                    );
                }
                blk.qkv.forward_batch(
                    &scratch.ent_norm[..n_ent * d],
                    n_ent,
                    &mut scratch.qkv[..n_ent * 3 * d],
                );
                // Multi-head self-attention: S = QK^T and O = PV as strided SGEMMs per head
                let scale = 1.0f32 / (blk.head_dim as f32).sqrt();
                let hd = blk.head_dim;
                let ld = 3 * d;
                for h_idx in 0..blk.n_heads {
                    let qkv = scratch.qkv.as_ptr();
                    let scores = &mut scratch.scores[..n_ent * n_ent];
                    unsafe {
                        matrixmultiply::sgemm(
                            n_ent, hd, n_ent, scale,
                            qkv.add(h_idx * hd), ld as isize, 1,
                            qkv.add(d + h_idx * hd), 1, ld as isize,
                            0.0, scores.as_mut_ptr(), n_ent as isize, 1,
                        );
                    }
                    for row in scores.chunks_exact_mut(n_ent) {
                        let max_s = row.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                        let mut sum_e = 0.0f32;
                        for v in row.iter_mut() {
                            *v = fast_exp(*v - max_s);
                            sum_e += *v;
                        }
                        let inv_sum = 1.0 / sum_e;
                        for v in row.iter_mut() {
                            *v *= inv_sum;
                        }
                    }
                    unsafe {
                        matrixmultiply::sgemm(
                            n_ent, n_ent, hd, 1.0,
                            scores.as_ptr(), n_ent as isize, 1,
                            qkv.add(2 * d + h_idx * hd), ld as isize, 1,
                            0.0, scratch.attn_out.as_mut_ptr().add(h_idx * hd), d as isize, 1,
                        );
                    }
                }
                // Batched output proj + residual + Pre-LN + batched FFN
                blk.proj.forward_batch(
                    &scratch.attn_out[..n_ent * d],
                    n_ent,
                    &mut scratch.ffn_out[..n_ent * d],
                );
                for i in 0..n_ent * d {
                    scratch.ent[i] += scratch.ffn_out[i];
                }
                for i in 0..n_ent {
                    blk.norm2.forward(
                        &scratch.ent[i * d..(i + 1) * d],
                        &mut scratch.ent_norm[i * d..(i + 1) * d],
                    );
                }
                blk.ffn0.forward_batch(
                    &scratch.ent_norm[..n_ent * d],
                    n_ent,
                    &mut scratch.ffn_mid[..n_ent * d * 2],
                );
                gelu_inplace(&mut scratch.ffn_mid[..n_ent * d * 2]);
                blk.ffn3.forward_batch(
                    &scratch.ffn_mid[..n_ent * d * 2],
                    n_ent,
                    &mut scratch.ffn_out[..n_ent * d],
                );
                for i in 0..n_ent * d {
                    scratch.ent[i] += scratch.ffn_out[i];
                }
            }
            for i in 0..n_ent {
                self.entity_norm
                    .forward_inplace(&mut scratch.ent[i * d..(i + 1) * d]);
            }
        }

        // Mean + Max pooling over entities
        let mut ent_mean = [0.0f32; 512];
        let mut ent_max = [0.0f32; 512];
        if n_ent > 0 {
            for j in 0..d {
                ent_max[j] = f32::NEG_INFINITY;
            }
            for i in 0..n_ent {
                let row = &scratch.ent[i * d..(i + 1) * d];
                for j in 0..d {
                    let v = row[j];
                    ent_mean[j] += v;
                    if v > ent_max[j] {
                        ent_max[j] = v;
                    }
                }
            }
            let inv_n = 1.0 / (n_ent as f32);
            for j in 0..d {
                ent_mean[j] *= inv_n;
            }
        }

        // 3. Recurrent core
        let mut core_cat = [0.0f32; 3 * 512];
        core_cat[..d].copy_from_slice(&g_emb[..d]);
        core_cat[d..2 * d].copy_from_slice(&ent_mean[..d]);
        core_cat[2 * d..3 * d].copy_from_slice(&ent_max[..d]);
        let mut core_in = [0.0f32; 512];
        self.core_0.forward(&core_cat[..3 * d], &mut core_in[..d]);
        self.core_1.forward_inplace(&mut core_in[..d]);
        gelu_inplace(&mut core_in[..d]);

        let zero_h = [0.0f32; 512];
        let h_in = if stateless { &zero_h[..d] } else { &hidden[..d] };
        let mut next_h = [0.0f32; 512];
        self.gru.step(&core_in[..d], h_in, &mut next_h[..d]);
        hidden[..d].copy_from_slice(&next_h[..d]);
        let mut h = [0.0f32; 512];
        self.core_norm.forward(&next_h[..d], &mut h[..d]);

        // Determine if any non-move action exists when mask_move is requested
        let has_other_than_move = mask_move
            && (0..n_act).any(|a| slot.action_kind[a] != 5);
        let suppress_move = mask_move && has_other_than_move;

        // 4a. Action kind log-probs
        let k_n = self.num_action_kinds;
        let mut kind_logits = [0.0f32; 32];
        self.kind_head.forward(&h[..d], &mut kind_logits[..k_n]);
        let mut kind_legal = [false; 32];
        for a in 0..n_act {
            let k = slot.action_kind[a];
            if suppress_move && k == 5 {
                continue;
            }
            if k >= 0 && (k as usize) < k_n {
                kind_legal[k as usize] = true;
            }
        }
        let mut max_kl = f32::NEG_INFINITY;
        for k in 0..k_n {
            if !kind_legal[k] {
                kind_logits[k] = -1e4;
            }
            if kind_logits[k] > max_kl {
                max_kl = kind_logits[k];
            }
        }
        let mut sum_kl = 0.0f32;
        for k in 0..k_n {
            sum_kl += (kind_logits[k] - max_kl).exp();
        }
        let lse_kl = max_kl + sum_kl.ln();
        let mut kind_log_probs = [0.0f32; 32];
        for k in 0..k_n {
            kind_log_probs[k] = kind_logits[k] - lse_kl;
        }

        // 4b. Option / pointer logits (batched SIMD SGEMM across all n_act options)
        let mut q = [0.0f32; 512];
        self.option_query.forward(&h[..d], &mut q[..d]);
        let inv_sqrt_d = 1.0f32 / (d as f32).sqrt();

        let mut per_kind_max = [f32::NEG_INFINITY; 32];
        if n_act > 0 {
            let af_in = self.action_feat_0.in_dim;
            if af_in == ACTION_FEAT_DIM {
                self.action_feat_0.forward_batch(
                    &slot.action_feats[..n_act * ACTION_FEAT_DIM],
                    n_act,
                    &mut scratch.af_emb[..n_act * d],
                );
            } else {
                let mut packed = vec![0.0f32; n_act * af_in];
                let copy_d = af_in.min(ACTION_FEAT_DIM);
                for a in 0..n_act {
                    packed[a * af_in..a * af_in + copy_d].copy_from_slice(
                        &slot.action_feats[a * ACTION_FEAT_DIM..a * ACTION_FEAT_DIM + copy_d],
                    );
                }
                self.action_feat_0.forward_batch(&packed, n_act, &mut scratch.af_emb[..n_act * d]);
            }
            for a in 0..n_act {
                let af = &mut scratch.af_emb[a * d..(a + 1) * d];
                self.action_feat_1.forward_inplace(af);
                gelu_inplace(af);
            }
            self.ok_af.forward_batch(&scratch.af_emb[..n_act * d], n_act, &mut scratch.opt_mid[..n_act * d]);
            if n_ent > 0 {
                self.ok_ent.forward_batch(&scratch.ent[..n_ent * d], n_ent, &mut scratch.ent_proj[..n_ent * d]);
            }
            let n_hex_rows = self.ok_hex_tab.len() / d;
            for a in 0..n_act {
                let mid = &mut scratch.opt_mid[a * d..(a + 1) * d];
                let k = slot.action_kind[a].clamp(0, (k_n - 1) as i32) as usize;
                let kt = &self.ok_kind_tab[k * d..(k + 1) * d];
                for j in 0..d {
                    mid[j] += kt[j];
                }
                let e_idx = slot.action_entity_idx[a];
                if e_idx >= 0 && (e_idx as usize) < n_ent {
                    let ep = &scratch.ent_proj[e_idx as usize * d..(e_idx as usize + 1) * d];
                    for j in 0..d {
                        mid[j] += ep[j];
                    }
                }
                let h_idx = slot.action_target_hex[a];
                if h_idx >= 0 && (h_idx as usize) < NUM_HEXES {
                    let hr = (h_idx as usize).min(n_hex_rows - 1);
                    let ht = &self.ok_hex_tab[hr * d..(hr + 1) * d];
                    for j in 0..d {
                        mid[j] += ht[j];
                    }
                }
            }

            for a in 0..n_act {
                let mid = &mut scratch.opt_mid[a * d..(a + 1) * d];
                self.option_key_1.forward_inplace(mid);
                gelu_inplace(mid);
            }
            self.option_key_3.forward_batch(
                &scratch.opt_mid[..n_act * d],
                n_act,
                &mut scratch.opt_key[..n_act * d],
            );

            let bias_w = &self.option_bias.w[..d];
            let bias_b = self.option_bias.b[0];
            for a in 0..n_act {
                let k_raw = slot.action_kind[a];
                if suppress_move && k_raw == 5 {
                    scratch.option_logits[a] = -1e4;
                    continue;
                }
                let k = k_raw.clamp(0, (k_n - 1) as i32) as usize;
                let key = &scratch.opt_key[a * d..(a + 1) * d];
                let mut dot = 0.0f32;
                let mut b_acc = bias_b;
                for j in 0..d {
                    dot += q[j] * key[j];
                    b_acc += bias_w[j] * key[j];
                }
                let logit = dot * inv_sqrt_d + b_acc;
                scratch.option_logits[a] = logit;
                if logit > per_kind_max[k] {
                    per_kind_max[k] = logit;
                }
            }
        }

        let mut per_kind_sum = [0.0f32; 32];
        for a in 0..n_act {
            let k_raw = slot.action_kind[a];
            if suppress_move && k_raw == 5 {
                continue;
            }
            let k = k_raw.clamp(0, (k_n - 1) as i32) as usize;
            per_kind_sum[k] += (scratch.option_logits[a] - per_kind_max[k]).exp();
        }
        let mut per_kind_lse = [-1e4f32; 32];
        for k in 0..k_n {
            if kind_legal[k] && per_kind_sum[k] > 0.0 {
                per_kind_lse[k] = per_kind_max[k] + per_kind_sum[k].ln();
            }
        }

        for a in 0..n_act {
            let k_raw = slot.action_kind[a];
            if suppress_move && k_raw == 5 {
                scratch.joint_log_probs[a] = -1e4;
                continue;
            }
            let k = k_raw.clamp(0, (k_n - 1) as i32) as usize;
            scratch.joint_log_probs[a] =
                kind_log_probs[k] + (scratch.option_logits[a] - per_kind_lse[k]);
        }

        // 4c. Continuous steering
        let mut s_mid = [0.0f32; 256];
        let mut s_out = [0.0f32; 2];
        self.steer_0.forward(&h[..d], &mut s_mid[..d / 2]);
        gelu_inplace(&mut s_mid[..d / 2]);
        self.steer_2.forward(&s_mid[..d / 2], &mut s_out);
        let steer = [s_out[0].tanh(), s_out[1].tanh()];

        // 5. Placement critic
        let mut p_logits = [0.0f32; 8];
        self.placement_head.forward(&h[..d], &mut p_logits);
        let mut max_p = f32::NEG_INFINITY;
        for &v in &p_logits {
            if v > max_p {
                max_p = v;
            }
        }
        let mut sum_p = 0.0f32;
        let mut p_probs = [0.0f32; 8];
        for i in 0..8 {
            let e = (p_logits[i] - max_p).exp();
            p_probs[i] = e;
            sum_p += e;
        }
        let mut value = 0.0f32;
        for i in 0..8 {
            value += (p_probs[i] / sum_p) * PLACEMENT_REWARDS[i];
        }

        NetOutput {
            steer,
            value,
            placement_logits: p_logits,
        }
    }
}

#[cfg(test)]
mod v7_upgrade_tests {
    use super::insert_input_columns;

    #[test]
    fn inserted_columns_are_zero_and_keep_old_weights_in_place() {
        let mut shape = vec![2, 4];
        let mut w: Vec<f32> = (1..=8).map(|v| v as f32).collect();
        insert_input_columns(&mut shape, &mut w, &[(1, 2), (3, 1)]);
        assert_eq!(shape, vec![2, 7]);
        assert_eq!(w, vec![1., 0., 0., 2., 3., 0., 4., 5., 0., 0., 6., 7., 0., 8.]);
    }
}
