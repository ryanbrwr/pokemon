//! Streaming sparse unit imitation fitting from fit-craft-unit-policy.ts.
use super::*;
use crate::worker::annotations::Sparse;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};
fn strings(v: &Value) -> impl Iterator<Item = &str> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str)
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}
fn describe(f: &mut Sparse, role: &str, u: &Value, scale: f64) {
    let Some(name) = u["name"].as_str() else {
        return;
    };
    let x = u["x"].as_i64().unwrap_or(0);
    let y = u["y"].as_i64().unwrap_or(0);
    let slot = format!("{role}/{}", if y == 0 { "bench" } else { "field" });
    let lane = if x < 3 {
        "left"
    } else if x > 4 {
        "right"
    } else {
        "center"
    };
    for key in [
        format!("species/{name}"),
        format!("species-stars/{name}/{}", u["stars"]),
        format!(
            "role-row/{}/{y}",
            u8::from(u["range"].as_f64().unwrap_or(0.) > 1.)
        ),
        format!("position/{x}/{y}"),
        format!("species-lane-row/{name}/{lane}/{y}"),
    ] {
        f.hash(&format!("{slot}/{key}"), scale)
    }
    for item in strings(&u["items"]) {
        f.hash(&format!("{slot}/item/{item}"), scale);
        f.hash(&format!("{slot}/species-item/{name}/{item}"), scale)
    }
    for t in strings(&u["traits"]) {
        f.hash(&format!("{slot}/trait/{t}"), scale)
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Sample {
    #[serde(flatten)]
    d: Decision,
    unit_context: Value,
    actions: Vec<Value>,
    #[serde(default)]
    reposition_indices: Vec<usize>,
}
impl Sample {
    fn features(&self) -> Sparse {
        let ctx = &self.unit_context;
        let mut numbers = self.d.state.clone();
        numbers.extend(self.d.critic_input.as_deref().unwrap_or_default());
        let mut f = Sparse::numeric(&numbers);
        let board = list(&ctx["board"]);
        let scale = 1. / (board.len().max(1) as f64).sqrt();
        for u in board {
            describe(&mut f, "own", u, scale)
        }
        for offer in list(&ctx["shop"]) {
            if offer["cost"].as_f64().unwrap_or(0.) != 0. {
                f.hash(
                    &format!("shop/{}", offer["name"].as_str().unwrap_or("")),
                    0.5,
                );
                for t in strings(&offer["traits"]) {
                    f.hash(&format!("shop-trait/{t}"), 0.25)
                }
            }
        }
        for i in strings(&ctx["items"]) {
            f.hash(&format!("inventory/{i}"), 0.5)
        }
        f
    }
    fn target(&self, i: usize) -> Sparse {
        let ctx = &self.unit_context;
        let a = &self.actions[i];
        let mut f = Sparse::numeric(&self.d.options[i].details);
        let board = list(&ctx["board"]);
        let source = board
            .iter()
            .find(|u| !a["id"].is_null() && u["id"] == a["id"]);
        if let Some(u) = source {
            describe(&mut f, "source", u, 0.5)
        }
        if !a["x"].is_null() && !a["y"].is_null() {
            if let Some(u) = board
                .iter()
                .find(|u| u["x"].as_f64() == a["x"].as_f64() && u["y"].as_f64() == a["y"].as_f64())
            {
                describe(&mut f, "target", u, 0.5)
            }
        }
        for k in ["item", "other"] {
            if let Some(v) = a[k].as_str() {
                f.hash(&format!("action-item/{v}"), 1.)
            }
        }
        let idx = a["index"].as_u64().unwrap_or(0) as usize;
        if matches!(a["type"].as_str(), Some("buy" | "remove")) {
            if let Some(offer) = list(&ctx["shop"]).get(idx) {
                let name = offer["name"].as_str().unwrap_or("");
                f.hash(&format!("offer/{name}"), 1.);
                let copies: Vec<_> = board.iter().filter(|u| u["name"] == name).collect();
                f.hash(&format!("offer-copies/{}", copies.len().min(3)), 1.);
                for u in copies {
                    describe(&mut f, "owned-offer", u, 0.5)
                }
            }
        }
        if a["type"] == "choice" {
            if let Some(c) = list(&ctx["choices"]).iter().find(|c| c["id"] == a["id"]) {
                if let Some(v) = c["pokemon"]
                    .get(idx)
                    .or_else(|| c["items"].get(idx))
                    .and_then(Value::as_str)
                {
                    f.hash(&format!("reward/{v}"), 1.)
                }
            }
        }
        if let (Some(u), Some(y)) = (source, a["y"].as_i64()) {
            f.hash(
                &format!("placement/{}/{y}", u["name"].as_str().unwrap_or("")),
                1.,
            );
            f.hash(
                &format!(
                    "range-row/{}/{y}",
                    u8::from(u["range"].as_f64().unwrap_or(0.) > 1.)
                ),
                1.,
            )
        }
        f
    }
}
struct Menu {
    groups: Vec<(String, Vec<usize>)>,
    chosen: usize,
    target: usize,
}
impl Menu {
    fn new(s: &Sample) -> Result<Self, String> {
        if s.actions.len() != s.d.options.len() || s.d.chosen >= s.d.options.len() {
            return Err("invalid teacher menu".into());
        }
        let mut groups: Vec<(String, Vec<usize>)> = vec![];
        for (i, o) in s.d.options.iter().enumerate() {
            if let Some((_, idx)) = groups.iter_mut().find(|(k, _)| k == &o.kind) {
                idx.push(i)
            } else {
                groups.push((o.kind.clone(), vec![i]))
            }
        }
        let chosen = groups
            .iter()
            .position(|(_, v)| v.contains(&s.d.chosen))
            .unwrap();
        let target = groups[chosen]
            .1
            .iter()
            .position(|i| *i == s.d.chosen)
            .unwrap();
        Ok(Self {
            groups,
            chosen,
            target,
        })
    }
    fn logits(
        &self,
        m: &Learner,
        s: &Sample,
        opts: &[ActionOption],
    ) -> Result<(Vec<f64>, Vec<f64>), String> {
        if !m.factorized_actions {
            return Err("imitation fitting requires factorized actions".into());
        }
        let menu = m.menu(
            &s.d.state,
            opts,
            s.d.critic_input.as_deref().unwrap_or_default(),
            1.,
            0.,
            s.d.stage.unwrap_or(0),
        )?;
        Ok((
            self.groups
                .iter()
                .map(|(_, v)| crate::js::log(menu.rows[v[0]].kind_mass.max(1e-30)))
                .collect(),
            self.groups[self.chosen]
                .1
                .iter()
                .map(|i| crate::js::log(menu.rows[*i].conditional.max(1e-30)))
                .collect(),
        ))
    }
}
#[derive(Default)]
struct Weights(Vec<(String, Vec<f64>)>);
impl Weights {
    fn dot(&self, k: &str, f: &Sparse) -> f64 {
        self.0.iter().find(|(s, _)| s == k).map_or(0., |(_, w)| {
            f.0.iter().fold(0., |sum, (i, v)| sum + w[*i] * v)
        })
    }
    fn update(&mut self, k: &str, f: &Sparse, error: f64, rate: f64) {
        let i = self.0.iter().position(|(s, _)| s == k).unwrap_or_else(|| {
            self.0.push((k.into(), vec![0.; 1024]));
            self.0.len() - 1
        });
        let w = &mut self.0[i].1;
        for (col, v) in &f.0 {
            w[*col] = (w[*col] + rate * (error * v - 0.0004 * w[*col])).clamp(-8., 8.)
        }
    }
    fn json(&self) -> Value {
        let mut v = json!({});
        for (k, w) in &self.0 {
            v[k] = json!(w)
        }
        v
    }
}
fn distribution(x: Vec<f64>) -> Vec<f64> {
    let peak = x.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let w: Vec<_> = x.iter().map(|v| crate::js::exp(v - peak)).collect();
    let total = w.iter().sum::<f64>();
    w.iter().map(|v| v / total).collect()
}
fn train_one(
    base: &Learner,
    s: &Sample,
    kind: &mut Weights,
    target: &mut Weights,
    rate: f64,
) -> Result<(), String> {
    let m = Menu::new(s)?;
    let (k, t) = m.logits(base, s, &s.d.options)?;
    let feat = s.features();
    let (chosen, indices) = &m.groups[m.chosen];
    let ts: Vec<_> = indices.iter().map(|i| s.target(*i)).collect();
    let kinds = distribution(
        k.iter()
            .enumerate()
            .map(|(i, x)| x + kind.dot(&m.groups[i].0, &feat))
            .collect(),
    );
    let targets = distribution(
        t.iter()
            .zip(&ts)
            .map(|(x, f)| x + target.dot(chosen, f))
            .collect(),
    );
    for (i, (k, _)) in m.groups.iter().enumerate() {
        kind.update(k, &feat, f64::from(i == m.chosen) - kinds[i], rate)
    }
    if ts.len() > 1 {
        for (i, f) in ts.iter().enumerate() {
            target.update(chosen, f, f64::from(i == m.target) - targets[i], rate)
        }
    }
    Ok(())
}
#[derive(Default)]
struct Metrics(Vec<(String, [f64; 5])>);
impl Metrics {
    fn assess(
        &mut self,
        model: &Learner,
        s: &Sample,
        head: Option<(&Weights, &Weights)>,
    ) -> Result<(), String> {
        let m = Menu::new(s)?;
        let mut opts = s.d.options.clone();
        let label = &m.groups[m.chosen].0;
        if let Some((k, t)) = head {
            let f = s.features();
            for (i, o) in opts.iter_mut().enumerate() {
                o.imitation_kind = Some(k.dot(&o.kind, &f));
                if &o.kind == label && t.0.iter().any(|(k, _)| k == label) {
                    o.imitation_target = Some(t.dot(label, &s.target(i)))
                }
            }
        }
        let (k, t) = m.logits(model, s, &opts)?;
        let best = |v: &[f64]| (0..v.len()).min_by(|&a, &b| v[b].total_cmp(&v[a])).unwrap();
        let i = self
            .0
            .iter()
            .position(|(l, _)| l == label)
            .unwrap_or_else(|| {
                self.0.push((label.clone(), [0.; 5]));
                self.0.len() - 1
            });
        let metric = &mut self.0[i].1;
        metric[0] += 1.;
        metric[1] += f64::from(best(&k) == m.chosen);
        metric[2] += f64::from(best(&t) == m.target);
        metric[3] -= k[m.chosen];
        metric[4] -= t[m.target];
        Ok(())
    }
    fn json(&self) -> Result<Value, String> {
        let count = self.0.iter().map(|(_, v)| v[0]).sum::<f64>();
        if count == 0. {
            return Err("empty held-out menus".into());
        }
        let mut by = json!({});
        for (k, v) in &self.0 {
            by[k] = json!({"decisions":v[0],"kindAgreement":v[1]/v[0],"conditionalTargetAgreement":v[2]/v[0],"jointLoss":(v[3]+v[4])/v[0]})
        }
        Ok(
            json!({"decisions":count,"byKind":by,"macroKindAgreement":self.0.iter().map(|(_,v)|v[1]/v[0]).sum::<f64>()/self.0.len() as f64,"jointLoss":self.0.iter().fold(0.,|sum,(_,v)|sum+v[3]+v[4])/count}),
        )
    }
}
fn raw(p: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))
}
fn parse(b: &[u8]) -> Result<Value, String> {
    serde_json::from_slice(b).map_err(|e| e.to_string())
}
fn hash(b: &[u8]) -> String {
    format!("{:x}", Sha256::digest(b))
}
struct Shard {
    path: PathBuf,
    seeds: Vec<i64>,
    train: bool,
}
impl Shard {
    fn visit(
        &self,
        budget: bool,
        mut callback: impl FnMut(&Sample) -> Result<(), String>,
    ) -> Result<(), String> {
        let receipt = parse(&raw(&self.path.with_extension("receipt.json"))?)?;
        let file = std::fs::File::open(&self.path).map_err(|e| e.to_string())?;
        let mut sha = Sha256::new();
        std::io::copy(&mut BufReader::new(file), &mut sha).map_err(|e| e.to_string())?;
        if receipt["archiveSha256"] != format!("{:x}", sha.finalize())
            || receipt["seeds"] != json!(self.seeds)
        {
            return Err("corpus shard differs from receipt".into());
        }
        let file = std::fs::File::open(&self.path).map_err(|e| e.to_string())?;
        let mut lines = BufReader::new(flate2::read::MultiGzDecoder::new(file)).lines();
        let head = parse(
            lines
                .next()
                .ok_or("missing header")?
                .map_err(|e| e.to_string())?
                .as_bytes(),
        )?;
        if head["format"] != 1
            || list(&head["results"])
                .iter()
                .map(|r| r["seed"].as_i64())
                .ne(self.seeds.iter().flat_map(|s| [Some(*s), Some(*s)]))
        {
            return Err("invalid mirrored corpus schedule".into());
        }
        for line in lines {
            let mut v = parse(line.map_err(|e| e.to_string())?.as_bytes())?;
            let mut s: Sample =
                serde_json::from_value(v["decision"].take()).map_err(|e| e.to_string())?;
            if s.actions.len() != s.d.options.len() {
                return Err("invalid action count".into());
            }
            if budget && !s.reposition_indices.is_empty() {
                if s.reposition_indices.contains(&s.d.chosen) {
                    continue;
                }
                let remove: HashSet<_> = s.reposition_indices.iter().copied().collect();
                s.d.chosen -= remove.iter().filter(|i| **i < s.d.chosen).count();
                s.actions = s
                    .actions
                    .into_iter()
                    .enumerate()
                    .filter_map(|(i, v)| (!remove.contains(&i)).then_some(v))
                    .collect();
                s.d.options =
                    s.d.options
                        .into_iter()
                        .enumerate()
                        .filter_map(|(i, v)| (!remove.contains(&i)).then_some(v))
                        .collect()
            }
            callback(&s)?
        }
        Ok(())
    }
}
pub fn imitation_cli(args: &[String]) -> Result<Value, String> {
    let mut decoder = None;
    let mut files = vec![];
    for a in args {
        if let Some(d) = a.strip_prefix("--decoder=") {
            decoder = Some(match d {
                "A" => Value::Null,
                "B" => json!("budget"),
                "C" => json!("formation"),
                "D" => json!("both"),
                _ => return Err("invalid decoder".into()),
            })
        } else {
            files.push(Path::new(a))
        }
    }
    if files.len() < 4 {
        return Err("provide output, two frozen checkpoints and at least one corpus".into());
    }
    let base = Learner::load(files[1])?;
    let residual = Learner::load(files[2])?;
    if [&base, &residual]
        .iter()
        .any(|m| !m.document["unitImitation"].is_null())
    {
        return Err("provide frozen checkpoints without imitation".into());
    }
    let mut sources = vec![];
    let mut shards = vec![];
    let mut seeds = HashSet::new();
    let mut full = false;
    let budget = |v: &Value| matches!(v.as_str(), Some("budget" | "both"));
    for corpus in &files[3..] {
        let bytes = raw(&corpus.join("manifest.json"))?;
        let manifest = parse(&bytes)?;
        let report = parse(&raw(&corpus.join("report.json"))?)?;
        if report["manifestSha256"] != hash(&bytes) {
            return Err("report and manifest disagree".into());
        }
        let d = decoder.get_or_insert_with(|| manifest["intervention"].clone());
        if manifest["phase"]
            .as_str()
            .unwrap_or("")
            .starts_with("recovery")
            && *d != manifest["intervention"]
            || budget(&manifest["intervention"]) && !budget(d)
        {
            return Err("incompatible recovery decoder".into());
        }
        let mut games = 0;
        for entry in list(&manifest["schedule"]) {
            let start = entry[0].as_i64().ok_or("bad start")?;
            let count = entry[1].as_i64().ok_or("bad count")?;
            let split = entry[2].as_str().ok_or("bad split")?;
            if count <= 0 || !matches!(split, "train" | "holdout") {
                return Err("invalid shard schedule".into());
            }
            games += count * 2;
            let range: Vec<_> = (start..start + count).collect();
            if range.iter().any(|s| !seeds.insert(*s)) {
                return Err("duplicate mirrored seed".into());
            }
            shards.push(Shard {
                seeds: range,
                path: corpus.join(split).join(format!("{start}.jsonl.gz")),
                train: split == "train",
            })
        }
        if report["games"] != games {
            return Err("corpus game count differs".into());
        }
        full |= manifest["phase"] == "teacher" && games == 2000;
        sources.push(report["manifestSha256"].clone())
    }
    let train: Vec<_> = shards.iter().filter(|s| s.train).collect();
    let hold: Vec<_> = shards.iter().filter(|s| !s.train).collect();
    if train.is_empty() || hold.is_empty() {
        return Err("training and holdout partitions required".into());
    }
    let decoder = decoder.unwrap_or(Value::Null);
    let masking = budget(&decoder);
    let (mut kind, mut target) = (Weights::default(), Weights::default());
    let mut training_menus = 0;
    for epoch in 0..2 {
        for i in 0..train.len() {
            let shard = train[if epoch == 0 { i } else { train.len() - 1 - i }];
            shard.visit(masking, |s| {
                training_menus += usize::from(epoch == 0);
                train_one(&base, s, &mut kind, &mut target, 0.022 / (epoch + 1) as f64)
            })?
        }
    }
    let mut candidate = base.clone();
    candidate.document["unitImitation"] =
        json!({"version":1,"kind":kind.json(),"target":target.json()});
    let mut metrics = [Metrics::default(), Metrics::default(), Metrics::default()];
    for shard in &hold {
        shard.visit(masking, |s| {
            metrics[0].assess(&base, s, None)?;
            metrics[1].assess(&residual, s, None)?;
            metrics[2].assess(&candidate, s, Some((&kind, &target)))
        })?
    }
    let held = json!({"Wave122":metrics[0].json()?,"existingResidual":metrics[1].json()?,"candidate":metrics[2].json()?});
    let passed = ["Wave122", "existingResidual"].iter().all(|c| {
        held["candidate"]["macroKindAgreement"].as_f64() > held[*c]["macroKindAgreement"].as_f64()
            && held["candidate"]["jointLoss"].as_f64() < held[*c]["jointLoss"].as_f64()
    });
    let out = files[0];
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let checkpoint = out.join("checkpoint.json");
    write_json_file(&checkpoint, &candidate.document, false)?;
    let report = json!({"checkpointSha256":hash(&raw(&checkpoint)?),"sources":sources,"intervention":decoder,"fullTeacherCorpus":full,"epochs":2,"trainingMenus":training_menus,"trainingSeeds":train.iter().flat_map(|s|&s.seeds).collect::<Vec<_>>(),"holdoutSeeds":hold.iter().flat_map(|s|&s.seeds).collect::<Vec<_>>(),"heldOut":held,"heldOutGatePassed":passed});
    write_json_file(&out.join("fit.json"), &report, false)?;
    Ok(report)
}
