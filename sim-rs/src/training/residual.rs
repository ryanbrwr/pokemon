//! Frozen option-residual heads, ported from full-match/option-residual.ts.
use super::*;
use std::collections::HashMap;
#[derive(Clone, Debug)]
struct Head {
    matrices: HashMap<String, Matrix>,
    vectors: HashMap<String, Vec<f64>>,
}
#[derive(Clone, Debug, Deserialize)]
pub(super) struct Readout {
    pub kind: Matrix,
    pub target: Matrix,
}
#[derive(Clone, Debug)]
pub(super) struct Residual {
    pub reference: Learner,
    heads: [Head; 2],
    pub readout: Option<[Readout; 2]>,
}
#[derive(Clone)]
pub(super) struct Capture {
    pub split: usize,
    pub kind: Matrix,
    pub target: Matrix,
}
const SPLITS: [&str; 2] = ["early", "late"];
const VECTORS: [(&str, usize); 8] = [
    ("kind_scale", 16),
    ("target_scale", 16),
    ("kind_state.bias", 16),
    ("kind_joint.0.bias", 64),
    ("kind_joint.2.bias", 1),
    ("state_proj.bias", 32),
    ("action_proj.bias", 32),
    ("target_joint.0.bias", 64),
];
const MATRICES: [(&str, usize, usize); 12] = [
    ("kind_evidence", 16, 49),
    ("option_linear", 16, 51),
    ("option_cross", 16, 16),
    ("kind_state.weight", 16, 39),
    ("token_score.weight", 514, 16),
    ("kind_embed.weight", 16, 12),
    ("kind_joint.0.weight", 64, 100),
    ("kind_joint.2.weight", 1, 64),
    ("state_proj.weight", 32, 39),
    ("action_proj.weight", 32, 51),
    ("target_joint.0.weight", 64, 108),
    ("target_joint.2.weight", 1, 64),
];
fn canonical(v: &Value) -> Result<String, String> {
    let mut v = v.clone();
    v.sort_all_objects();
    checkpoint_digest(&v)
}
fn hash_string(x: &Value) -> bool {
    x.as_str().is_some_and(|s| {
        s.len() == 64
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}
impl Residual {
    pub fn load(doc: &Value) -> Result<Self, String> {
        let pack = &doc["optionResidual"];
        let reference = &pack["reference"];
        if [
            "optionReadout",
            "optionResidual",
            "moveVisitReadout",
            "earlyMarket",
        ]
        .iter()
        .any(|k| reference.get(*k).is_some())
            || ["actionEffects", "factorizedActions", "preparationHistory"]
                .iter()
                .any(|k| doc[*k] != true)
        {
            return Err("incompatible frozen option residual".into());
        }
        let manifest = &pack["manifest"];
        let legacy = pack["version"] == 1;
        if legacy {
            if checkpoint_digest(reference)
                != (Ok("df70f54b4a198219a5dca710e0329407f1b3b04e8d97f7e8db33701095ea80b5".into()))
            {
                return Err("legacy reference checksum mismatch".into());
            }
        } else if pack["version"] != 2
            || manifest["schemaSha256"]
                != "384f48f3ee6887f00966a3e1bcf4ddb381ae8636ddc861b81359e1fd7998867b"
            || canonical(manifest)? != pack["manifestSha256"]
            || !hash_string(&manifest["reference"]["sourceSha256"])
            || canonical(reference)? != manifest["reference"]["contentSha256"]
        {
            return Err("invalid residual manifest".into());
        }
        let reference = Learner::from_value(reference.clone())?;
        if !reference.factorized_actions
            || reference.document["preparationHistory"] != true
            || reference.document["actionEffects"] != true
        {
            return Err("invalid reference observations".into());
        }
        let mut heads = vec![];
        let mut readouts = vec![];
        for (i, s) in SPLITS.iter().enumerate() {
            let params = &pack[*s]["parameters"];
            let meta = &manifest[*s];
            if legacy {
                let sources = [
                    "f1e3cca1fd82cbcd2aa59f107c6b4500b74e4cdbd17e723332e22318e2e4ddf2",
                    "8b26145125112694e1e9c22e4f67a2b80e3a12630d5efed274955d9f53a5d257",
                ];
                let content = [
                    "7cdb72eb4f3995261a6d0ddb1f4f6e24f5a59c23a2a0b5e26300cde89fe9469a",
                    "2a3cd58c4e9b059d34846ea4663657edf7b60b199b6c0e10c9fbe247e6bbf546",
                ];
                if pack[*s]["sourceSha256"] != sources[i]
                    || checkpoint_digest(params)? != content[i]
                {
                    return Err("legacy head checksum mismatch".into());
                }
            } else if !hash_string(&meta["sourceSha256"])
                || meta["referenceSha256"] != manifest["reference"]["sourceSha256"]
                || meta["fitStageRange"] != [json!([1, 13]), json!([14, 26])][i]
                || canonical(params)? != meta["contentSha256"]
            {
                return Err("residual head checksum mismatch".into());
            }
            heads.push(Head::parameters(params)?);
            if doc.get("optionReadout").is_some() {
                let h: Readout = serde_json::from_value(doc["optionReadout"][*s].clone())
                    .map_err(|e| e.to_string())?;
                if [&h.kind, &h.target].into_iter().any(|m| {
                    m.len() != 16
                        || m.iter()
                            .any(|r| r.len() != 64 || r.iter().any(|v| v.abs() > 0.5))
                }) {
                    return Err("invalid residual readout".into());
                }
                readouts.push(h);
            }
        }
        Ok(Self {
            reference,
            heads: heads.try_into().unwrap(),
            readout: readouts.try_into().ok(),
        })
    }
    pub fn score(
        &self,
        state: &[f64],
        extra: &[f64],
        stage: u32,
        options: &[ActionOption],
        reference: &Menu,
        rows: &mut [Row],
        logits: &mut [f64; 16],
    ) -> Capture {
        let split = usize::from(stage > 13);
        let head = &self.heads[split];
        let readout = self.readout.as_ref().map(|r| &r[split]);
        let mut scenario = state.to_vec();
        scenario.extend((0..20).map(|i| extra.get(i).copied().unwrap_or(0.)));
        scenario.push(stage as f64 / 30.);
        let context = head.linear("state_proj", &scenario);
        let kinds = head.linear("kind_state", &scenario);
        let logs: Vec<_> = reference
            .rows
            .iter()
            .map(|r| crate::js::log(r.probability.max(1e-38)))
            .collect();
        let fused = (options.len() >= 64).then(|| Fused::new(head, &context));
        let mut capture = Capture {
            split,
            kind: vec![vec![]; 16],
            target: vec![vec![]; options.len()],
        };
        for &k in &reference.kinds {
            let ids: Vec<_> = reference
                .rows
                .iter()
                .enumerate()
                .filter_map(|(i, r)| (r.kind == k).then_some(i))
                .collect();
            let log_mass = crate::js::log(
                ids.iter()
                    .map(|&i| crate::js::exp(logs[i]))
                    .sum::<f64>()
                    .max(1e-35),
            );
            let mut max = [f64::NEG_INFINITY; 24];
            let mut min = [f64::INFINITY; 24];
            let embed = &head.matrices["kind_embed.weight"][k];
            for &i in &ids {
                let o = &options[i];
                let mut f = vec![];
                for j in 0..24 {
                    let v = o.details.get(j).copied().unwrap_or(0.);
                    f.push(v);
                    max[j] = max[j].max(v);
                    min[j] = min[j].min(v);
                }
                f.extend((0..16).map(|j| o.entities.get(j).copied().unwrap_or(0.)));
                f.extend((0..6).map(|j| {
                    o.late_board_effects
                        .as_ref()
                        .and_then(|v| v.get(j))
                        .copied()
                        .unwrap_or(0.)
                }));
                f.extend([
                    o.bias.unwrap_or(0.),
                    o.kind_bias.unwrap_or(0.),
                    o.move_intent.map_or(-1., |v| v as f64) / 6.,
                    f64::from(o.move_intent.is_some()),
                    (o.tokens.len() as f64 / 4.).min(1.),
                ]);
                let table = &head.matrices["token_score.weight"];
                let n = o.tokens.len().min(4);
                let token = o.tokens[..n]
                    .iter()
                    .fold((4 - n) as f64 * table[0][k], |s, t| s + table[t + 1][k])
                    / n.max(1) as f64;
                let read = readout.map(|h| h.target[k].as_slice());
                let joint = if let Some(fused) = &fused {
                    fused.eval(head, k, &f, read, &mut capture.target[i])
                } else {
                    let a = head.linear("action_proj", &f);
                    let mut inputs = a.clone();
                    inputs.extend(&context);
                    inputs.extend(a.iter().zip(&context).map(|(x, y)| x * y));
                    inputs.extend(embed);
                    head.mlp("target_joint", &inputs, read, &mut capture.target[i])
                };
                let cross = head.matrices["option_cross"][k]
                    .iter()
                    .enumerate()
                    .fold(0., |s, (j, w)| s + w * f[j] * scenario[j]);
                let target = dot(&head.matrices["option_linear"][k], &f)
                    + cross
                    + token
                    + (1. + head.vectors["target_scale"][k]) * (logs[i] - log_mass)
                    + joint;
                rows[i].logit = rows[i].logit - reference.rows[i].logit + target;
            }
            let mut ev = vec![crate::js::log1p(ids.len() as f64) / 6.];
            ev.extend(max);
            ev.extend(min);
            let mut inputs = scenario.clone();
            inputs.extend(&ev);
            inputs.extend(embed);
            let l = kinds[k]
                + dot(&head.matrices["kind_evidence"][k], &ev)
                + (1. + head.vectors["kind_scale"][k]) * log_mass
                + head.mlp(
                    "kind_joint",
                    &inputs,
                    readout.map(|r| r.kind[k].as_slice()),
                    &mut capture.kind[k],
                );
            logits[k] = logits[k] - reference.raw_kind_logits[k] + l;
        }
        capture
    }
}
fn silu(v: f64) -> f64 {
    v / (1. + crate::js::exp(-v))
}
fn feature(v: f64) -> f64 {
    v / (8. * (1. + v.abs()))
}
impl Head {
    fn linear(&self, key: &str, x: &[f64]) -> Vec<f64> {
        let w = &self.matrices[&format!("{key}.weight")];
        let b = &self.vectors[&format!("{key}.bias")];
        w.iter().zip(b).map(|(r, y)| dot(r, x) + y).collect()
    }
    fn mlp(&self, key: &str, x: &[f64], read: Option<&[f64]>, features: &mut Vec<f64>) -> f64 {
        let hidden: Vec<_> = self
            .linear(&format!("{key}.0"), x)
            .into_iter()
            .map(silu)
            .collect();
        let y = self.linear(&format!("{key}.2"), &hidden)[0];
        if let Some(r) = read {
            features.extend(hidden.into_iter().map(feature));
            y + dot(r, features)
        } else {
            y
        }
    }
}
struct Fused {
    weights: Matrix,
    offsets: Matrix,
}
impl Fused {
    fn new(h: &Head, c: &[f64]) -> Self {
        let first = &h.matrices["target_joint.0.weight"];
        let mut weights = vec![];
        let mut bias = vec![];
        for (i, r) in first.iter().enumerate() {
            let mix: Vec<_> = (0..32).map(|j| r[j] + r[64 + j] * c[j]).collect();
            let mut fused = vec![0.; 51];
            for (w, proj) in mix.iter().zip(&h.matrices["action_proj.weight"]) {
                for (v, p) in fused.iter_mut().zip(proj) {
                    *v += w * p;
                }
            }
            weights.push(fused);
            bias.push(
                h.vectors["target_joint.0.bias"][i]
                    + dot(&r[32..64], c)
                    + dot(&mix, &h.vectors["action_proj.bias"]),
            );
        }
        let offsets = h.matrices["kind_embed.weight"]
            .iter()
            .map(|e| {
                first
                    .iter()
                    .enumerate()
                    .map(|(i, r)| bias[i] + dot(&r[96..], e))
                    .collect()
            })
            .collect();
        Self { weights, offsets }
    }
    fn eval(
        &self,
        h: &Head,
        k: usize,
        f: &[f64],
        read: Option<&[f64]>,
        capture: &mut Vec<f64>,
    ) -> f64 {
        let mut out = h.vectors["target_joint.2.bias"][0];
        let mut correction = 0.;
        for (j, row) in self.weights.iter().enumerate() {
            let v = silu(
                row.iter()
                    .zip(f)
                    .fold(self.offsets[k][j], |s, (x, y)| s + x * y),
            );
            out += h.matrices["target_joint.2.weight"][0][j] * v;
            if let Some(r) = read {
                let z = feature(v);
                correction += r[j] * z;
                capture.push(z);
            }
        }
        out + correction
    }
}

impl Head {
    fn parameters(params: &Value) -> Result<Self, String> {
        let mut matrices = HashMap::new();
        let mut vectors = HashMap::new();
        for (key, n, width) in MATRICES {
            let m: Matrix = serde_json::from_value(params[key].clone())
                .map_err(|_| format!("invalid {key}"))?;
            if m.len() != n || m.iter().any(|r| r.len() != width) {
                return Err(format!("invalid {key} shape"));
            }
            matrices.insert(key.into(), m);
        }
        for (key, n) in VECTORS.into_iter().chain([("target_joint.2.bias", 1)]) {
            let v: Vec<f64> = serde_json::from_value(params[key].clone())
                .map_err(|_| format!("invalid {key}"))?;
            if v.len() != n {
                return Err(format!("invalid {key} shape"));
            }
            vectors.insert(key.into(), v);
        }
        if params
            .as_object()
            .is_none_or(|p| p.len() != matrices.len() + vectors.len())
        {
            return Err("unexpected residual parameters".into());
        }
        Ok(Head { matrices, vectors })
    }
}
impl Learner {
    pub fn with_external_residual(&self, parameters: &Value) -> Result<Self, String> {
        let head = Head::parameters(parameters)?;
        let mut model = self.clone();
        model.residual = Some(std::sync::Arc::new(Residual {
            reference: self.clone(),
            heads: [head.clone(), head],
            readout: None,
        }));
        Ok(model)
    }
}
