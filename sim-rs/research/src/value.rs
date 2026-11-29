use crate::common::*;
use anyhow::{Context, Result, ensure};
use candle_core::{D, DType, Device, Module, Tensor};
use candle_nn::{AdamW, Embedding, Linear, Optimizer, VarBuilder, VarMap, embedding, linear};
use rand::{Rng, SeedableRng, rngs::StdRng, seq::SliceRandom};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};
#[derive(Clone, Deserialize, serde::Serialize)]
struct Features {
    s: Vec<f32>,
    u: Vec<Vec<f32>>,
    sh: Vec<u32>,
    r: Vec<Vec<f32>>,
}
#[derive(Deserialize)]
struct State {
    a: u32,
    x: u32,
    e: u32,
    place: u32,
    f: Features,
}
#[derive(Deserialize)]
struct Game {
    seed: i64,
    states: Vec<State>,
}
struct Row {
    seed: i64,
    state: State,
}
fn load(paths: &[PathBuf], keep: f64, rng: &mut StdRng) -> Result<(Vec<Row>, usize)> {
    let mut rows = vec![];
    let mut vocab = None;
    let mut width = None;
    for p in paths {
        let mut lines = BufReader::new(flate2::read::MultiGzDecoder::new(File::open(p)?)).lines();
        let h: Value = serde_json::from_str(&lines.next().context("missing shard header")??)?;
        let v = h["vocabulary"].as_u64().context("invalid vocabulary")? as usize;
        ensure!(vocab.is_none_or(|n| n == v), "shard vocabulary mismatch");
        vocab = Some(v);
        for line in lines {
            let game: Game = serde_json::from_str(&line?)?;
            for mut state in game.states {
                if state.e == 0 && rng.random::<f64>() >= keep {
                    continue;
                }
                state.f.u.truncate(24);
                state.f.sh.truncate(8);
                ensure!(
                    state.a < 4
                        && (1..=8).contains(&state.place)
                        && matches!(state.f.s.len(), 53 | 58)
                        && width.is_none_or(|w| w == state.f.s.len())
                        && state.f.u.iter().all(|u| u.len() == 12
                            && u[0] >= 0.
                            && u[0].fract() == 0.
                            && (u[0] as usize) < v)
                        && state.f.r.len() <= 7
                        && state.f.r.iter().all(|r| r.len() == 7)
                        && state.f.sh.iter().all(|&n| (n as usize) < v),
                    "invalid value state in {}",
                    p.display()
                );
                width = Some(state.f.s.len());
                rows.push(Row {
                    seed: game.seed,
                    state,
                });
            }
        }
    }
    ensure!(!rows.is_empty(), "empty training partition");
    Ok((rows, vocab.unwrap()))
}
struct Net {
    embed: Embedding,
    unit: Linear,
    rival: Linear,
    trunk: [Linear; 3],
    context: bool,
}
impl Net {
    fn new(vocab: usize, n: usize, context: bool, vb: VarBuilder) -> candle_core::Result<Self> {
        Ok(Self {
            embed: embedding(vocab, 16, vb.pp("embedding"))?,
            unit: linear(27, 64, vb.pp("unit"))?,
            rival: linear(7, 32, vb.pp("rival"))?,
            trunk: [
                linear(n + 4 + if context { 336 } else { 0 }, 256, vb.pp("trunk.0"))?,
                linear(256, 128, vb.pp("trunk.2"))?,
                linear(128, 8, vb.pp("trunk.4"))?,
            ],
            context,
        })
    }
    fn forward(&self, rows: &[&Row], action: Option<u32>) -> candle_core::Result<Tensor> {
        let d = &Device::Cpu;
        let batch = rows.len();
        let width = rows[0].state.f.s.len();
        let mut scalars = Vec::with_capacity(batch * width);
        let mut one = vec![0f32; batch * 4];
        for (i, r) in rows.iter().enumerate() {
            scalars.extend_from_slice(&r.state.f.s);
            one[i * 4 + action.unwrap_or(r.state.a) as usize] = 1.;
        }
        let mut parts = vec![Tensor::from_vec(scalars, (batch, width), d)?];
        if self.context {
            let mut names = vec![0u32; batch * 24];
            let mut units = vec![0f32; batch * 24 * 11];
            let mut fm = vec![0u8; batch * 24];
            let mut bm = fm.clone();
            let mut shop = vec![0u32; batch * 8];
            let mut sm = vec![0u8; batch * 8];
            let mut rivals = vec![0f32; batch * 7 * 7];
            let mut rm = vec![0u8; batch * 7];
            for (i, r) in rows.iter().enumerate() {
                let f = &r.state.f;
                for (j, u) in f.u.iter().enumerate() {
                    let at = 24 * i + j;
                    names[at] = u[0] as u32;
                    units[11 * at..11 * at + 11].copy_from_slice(&u[1..]);
                    if u[1] == 1. { fm[at] = 1 } else { bm[at] = 1 }
                }
                for (j, &n) in f.sh.iter().enumerate() {
                    shop[8 * i + j] = n;
                    sm[8 * i + j] = 1
                }
                for (j, r) in f.r.iter().enumerate() {
                    let at = i * 7 + j;
                    rm[at] = 1;
                    rivals[at * 7..at * 7 + 7].copy_from_slice(r)
                }
            }
            let embedded = self
                .embed
                .forward(&Tensor::from_vec(names, (batch, 24), d)?)?;
            let features = Tensor::from_vec(units, (batch, 24, 11), d)?;
            let u = self
                .unit
                .forward(&Tensor::cat(&[embedded, features], 2)?)?
                .relu()?;
            let rival = self
                .rival
                .forward(&Tensor::from_vec(rivals, (batch, 7, 7), d)?)?
                .relu()?;
            let pool = |v: &Tensor, mask: Tensor, peak: bool| -> candle_core::Result<Tensor> {
                let numeric = mask.to_dtype(DType::F32)?;
                let count = numeric.sum_keepdim(1)?;
                let mean = v
                    .broadcast_mul(&numeric.unsqueeze(2)?)?
                    .sum(1)?
                    .broadcast_div(&count.clamp(1f32, f32::MAX)?)?;
                if !peak {
                    return Ok(mean);
                }
                let full = mask.unsqueeze(2)?.broadcast_as(v.shape())?;
                let z = Tensor::full(f32::NEG_INFINITY, v.shape(), d)?;
                let max = full.where_cond(v, &z)?.max(1)?;
                let max = count
                    .gt(0f32)?
                    .broadcast_as(max.shape())?
                    .where_cond(&max, &max.zeros_like()?)?;
                Tensor::cat(&[mean, max], 1)
            };
            parts.push(pool(&u, Tensor::from_vec(fm, (batch, 24), d)?, true)?);
            parts.push(pool(&u, Tensor::from_vec(bm, (batch, 24), d)?, true)?);
            parts.push(pool(
                &self
                    .embed
                    .forward(&Tensor::from_vec(shop, (batch, 8), d)?)?,
                Tensor::from_vec(sm, (batch, 8), d)?,
                false,
            )?);
            parts.push(pool(&rival, Tensor::from_vec(rm, (batch, 7), d)?, true)?);
        }
        parts.push(Tensor::from_vec(one, (batch, 4), d)?);
        let mut x = Tensor::cat(&parts, 1)?;
        for (i, l) in self.trunk.iter().enumerate() {
            x = l.forward(&x)?;
            if i < 2 {
                x = x.relu()?
            }
        }
        Ok(x)
    }
    fn predict(&self, data: &[&Row], a: Option<u32>) -> Result<Vec<Vec<f32>>> {
        let mut p = vec![];
        for batch in data.chunks(1024) {
            p.extend(
                candle_nn::ops::softmax(&self.forward(batch, a)?, D::Minus1)?.to_vec2::<f32>()?,
            );
        }
        Ok(p)
    }
}
fn expected(p: &[f32]) -> f64 {
    p.iter()
        .enumerate()
        .map(|(i, x)| (i + 1) as f64 * *x as f64)
        .sum()
}
fn score(data: &[&Row], probs: &[Vec<f32>]) -> Value {
    let n = data.len() as f64;
    let mut loss = 0.;
    let mut err = 0.;
    for (r, p) in data.iter().zip(probs) {
        let rank = r.state.place as usize;
        loss -= (p[rank - 1] as f64).ln();
        err += (expected(p) - rank as f64).powi(2);
    }
    json!({"crossEntropy":round4(loss/n),"rmse":round4((err/n).sqrt())})
}
fn stage_base(train: &[Row], test: &[&Row]) -> Value {
    let stage = |r: &Row| (r.state.f.s[0] * 35.).round_ties_even().clamp(0., 40.) as usize;
    let mut counts = [[1f32; 8]; 41];
    for r in train {
        counts[stage(r)][(r.state.place - 1) as usize] += 1.;
    }
    let p: Vec<_> = test
        .iter()
        .map(|r| {
            let c = counts[stage(r)];
            let n = c.iter().sum::<f32>();
            c.map(|v| v / n).to_vec()
        })
        .collect();
    score(test, &p)
}
fn fit(data: &[Row], holdout: &[&Row], vocab: usize, epochs: usize, context: bool) -> Result<Net> {
    let vars = VarMap::new();
    let net = Net::new(
        vocab,
        data[0].state.f.s.len(),
        context,
        VarBuilder::from_varmap(&vars, DType::F32, &Device::Cpu),
    )?;
    seed_variables(&vars, 3, &["embedding.weight"], &[])?;
    let steps = epochs * (data.len() / 2048 + 1);
    let mut optim = AdamW::new(vars.all_vars(), cycle(0, steps))?;
    let mut rng = StdRng::seed_from_u64(3);
    let mut order: Vec<_> = data.iter().collect();
    let mut step = 0;
    for epoch in 0..epochs {
        order.shuffle(&mut rng);
        for batch in order.chunks(2048) {
            let logits = net.forward(batch, None)?;
            let targets = Tensor::from_vec(
                batch.iter().map(|r| r.state.place - 1).collect::<Vec<_>>(),
                batch.len(),
                &Device::Cpu,
            )?;
            let loss = candle_nn::loss::cross_entropy(&logits, &targets)?;
            optim.set_params(cycle(step, steps));
            optim.backward_step(&loss)?;
            step += 1;
        }
        eprintln!(
            "{} epoch {} holdout {}",
            if context { "full" } else { "scalars" },
            epoch + 1,
            score(holdout, &net.predict(holdout, None)?)
        );
    }
    Ok(net)
}
fn greedy(subset: &[&Row], pred: &[Vec<f64>], margin: f64) -> Value {
    let n = subset.len();
    let explore = if subset.iter().any(|r| r.state.x == 1) {
        1. - subset.iter().filter(|r| r.state.a == 0).count() as f64 / n as f64
    } else {
        0.
    };
    let mut group = BTreeMap::<i64, [f64; 4]>::new();
    let mut shares = [0usize; 4];
    let mut pred_gain = 0.;
    for (i, r) in subset.iter().enumerate() {
        let legal = [true, true, r.state.f.s[18] == 1., r.state.f.s[19] == 1.];
        let best = (1..4).fold(0, |b, a| {
            if legal[a] && pred[a][i] + margin < pred[b][i] + if b == 0 { 0. } else { margin } {
                a
            } else {
                b
            }
        });
        shares[best] += 1;
        pred_gain += pred[0][i] - pred[best][i];
        let prop = if r.state.a == 0 {
            1. - explore
        } else {
            explore / legal[1..].iter().filter(|v| **v).count().max(1) as f64
        };
        let w = if best == r.state.a as usize {
            1. / prop
        } else {
            0.
        };
        let entry = group.entry(r.seed).or_default();
        let place = r.state.place as f64;
        entry[0] += w * place;
        entry[1] += w;
        entry[2] += place;
        entry[3] += 1.;
    }
    let blocks: Vec<_> = group.values().collect();
    let change = |stats: [f64; 4]| stats[0] / stats[1] - stats[2] / stats[3];
    let mut rng = StdRng::seed_from_u64(7);
    let sum = |indices: Vec<usize>| {
        let mut tot = [0.; 4];
        for i in indices {
            for j in 0..4 {
                tot[j] += blocks[i][j];
            }
        }
        change(tot)
    };
    let mut boot: Vec<_> = (0..2000)
        .map(|_| {
            sum((0..blocks.len())
                .map(|_| rng.random_range(0..blocks.len()))
                .collect())
        })
        .collect();
    boot.sort_by(f64::total_cmp);
    let n = n as f64;
    json!({"eligibleDecisions":subset.len(),"exploration":round4(explore),"changedFraction":round4((n-shares[0] as f64)/n),"choiceShares":shares.map(|x|round4(x as f64/n)),"meanPredictedGain":round4(pred_gain/n),"estimatedPlacementChange":round4(sum((0..blocks.len()).collect())),"interval95":[round4(boot[50]),round4(boot[1949])]})
}
pub fn run(args: &[String]) -> Result<()> {
    let a = opts(
        args,
        &[],
        &[
            "--epochs",
            "--keep-ineligible",
            "--margin",
            "--max-shards",
            "--name",
        ],
    )?;
    let opt = |s: &str, default: &str| a.get(s).cloned().unwrap_or_else(|| default.into());
    let epochs = opt("--epochs", "10").parse::<usize>()?;
    let keep = opt("--keep-ineligible", ".3").parse()?;
    let margin = opt("--margin", ".1").parse::<f64>()?;
    let max = opt("--max-shards", "0").parse::<usize>()?;
    ensure!(
        epochs > 0 && (0. ..=1.).contains(&keep) && margin.is_finite() && margin >= 0.,
        "invalid fit options"
    );
    let root = PathBuf::from(
        std::env::var_os("PAC_VALUE_DIR")
            .unwrap_or_else(|| ".full-build/experiments/value-search".into()),
    );
    let mut files: Vec<_> = std::fs::read_dir(root.join("corpus"))?
        .filter_map(|p| p.ok().map(|p| p.path()))
        .filter(|p| p.to_string_lossy().ends_with(".jsonl.gz"))
        .collect();
    files.sort_by_key(|p| {
        p.file_name()
            .unwrap()
            .to_string_lossy()
            .split('.')
            .next()
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(i64::MAX)
    });
    if max > 0 {
        files.truncate(max)
    }
    ensure!(files.len() >= 10, "collect at least ten shards first");
    let cut = files.len() - (files.len() / 10).max(1);
    let mut rng = StdRng::seed_from_u64(11);
    let (train, v) = load(&files[..cut], keep, &mut rng)?;
    let (test, vtest) = load(&files[cut..], 1., &mut rng)?;
    ensure!(
        v == vtest && train[0].state.f.s.len() == test[0].state.f.s.len(),
        "training and holdout feature schemas differ"
    );
    let hold: Vec<_> = test.iter().collect();
    let eligible: Vec<_> = hold.iter().copied().filter(|r| r.state.e == 1).collect();
    ensure!(!eligible.is_empty(), "no eligible held-out decisions");
    let full = fit(&train, &hold, v, epochs, true)?;
    let scalar = fit(&train, &hold, v, epochs, false)?;
    let measures = |rows: &[&Row]| -> Result<Value> {
        Ok(
            json!({"stageOnly":stage_base(&train,rows),"scalarsOnly":score(rows,&scalar.predict(rows,None)?),"full":score(rows,&full.predict(rows,None)?)}),
        )
    };
    let mut pred = vec![];
    for a in 0..4 {
        pred.push(
            full.predict(&eligible, Some(a))?
                .iter()
                .map(|p| expected(p))
                .collect(),
        );
    }
    let mut greedy_report = json!({});
    for (m, k) in [(0., "0"), (0.1, "0.1"), (0.2, "0.2"), (0.4, "0.4")] {
        greedy_report[k] = greedy(&eligible, &pred, m);
    }
    let report = json!({"shards":{"train":cut,"holdout":files.len()-cut,"firstHoldout":files[cut].file_name().unwrap().to_string_lossy()},"states":{"train":train.len(),"holdout":hold.len()},"holdout":measures(&hold)?,"holdoutEligible":measures(&eligible)?,"greedyIntent":greedy_report,"margin":margin});
    let layer = |l: &Linear| -> Result<Value> {
        Ok(json!({"w":tensor_value(l.weight())?,"b":tensor_value(l.bias().unwrap())?}))
    };
    // Historical shards predate the five combat observations at scalar offset 22.
    // Extend the exported affine map with zero coefficients to preserve its predictions.
    let mut trunk = full.trunk.iter().map(layer).collect::<Result<Vec<_>>>()?;
    let legacy = train[0].state.f.s.len() == 53;
    if legacy {
        for row in trunk[0]["w"]
            .as_array_mut()
            .context("invalid first trunk layer")?
        {
            row.as_array_mut().context("invalid trunk weights")?.splice(
                22..22,
                [json!(0.0), json!(0.0), json!(0.0), json!(0.0), json!(0.0)],
            );
        }
    }
    let mut fixtures = vec![];
    for r in hold.iter().step_by((hold.len() / 6).max(1)).take(6) {
        let mut state = r.state.f.clone();
        if legacy {
            state.s.splice(22..22, [0.; 5]);
        }
        fixtures.push(json!({"state":state,"intent":r.state.a,"expected":expected(&full.predict(&[*r],None)?[0])}));
    }
    let name = opt("--name", "value-model");
    ensure!(
        Path::new(&name).components().count() == 1,
        "invalid model name"
    );
    save(
        &root.join(format!("{name}.json")),
        &json!({"version":2,"kind":"placement-value","margin":margin,"vocabulary":v,"scalarWidth":58,"unitWidth":11,"rivalWidth":7,"embedding":tensor_value(full.embed.embeddings())?,"unit":layer(&full.unit)?,"rival":layer(&full.rival)?,"trunk":trunk,"fixtures":fixtures}),
    )?;
    save(&root.join(format!("{name}-report.json")), &report)?;
    println!("{report}");
    Ok(())
}
