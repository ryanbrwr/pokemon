use super::{
    board_data::{Data, Row},
    board_net::Net,
    common::*,
};
use anyhow::{Context, Result, ensure};
use candle_core::{DType, Device, Tensor};
use candle_nn::{AdamW, Optimizer, VarBuilder, VarMap};
use rand::{SeedableRng, rngs::StdRng, seq::SliceRandom};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    time::Instant,
};

fn mean(v: &[f64]) -> f64 {
    if v.is_empty() {
        0.
    } else {
        v.iter().sum::<f64>() / v.len() as f64
    }
}
fn sd(v: &[f64]) -> f64 {
    let m = mean(v);
    if v.is_empty() {
        0.
    } else {
        (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len() as f64).sqrt()
    }
}
fn correlation(a: &[f64], b: &[f64]) -> f64 {
    let scale = sd(a) * sd(b);
    if a.len() < 3 || scale == 0. {
        return 0.;
    }
    let m = mean(a);
    let n = mean(b);
    a.iter().zip(b).map(|(x, y)| (x - m) * (y - n)).sum::<f64>() / a.len() as f64 / scale
}
fn predict(net: &Net, data: &Data, ids: &[usize], scale: f64) -> Result<Vec<f64>> {
    let mut p = vec![0.; data.rows.len()];
    for chunk in ids.chunks(512) {
        let rows = chunk.iter().map(|&i| &data.rows[i]).collect::<Vec<_>>();
        let parents = rows
            .iter()
            .map(|r| &data.rows[r.parent])
            .collect::<Vec<_>>();
        let y = net
            .score(&rows)?
            .sub(&net.score(&parents)?)?
            .to_vec1::<f32>()?;
        for (&i, v) in chunk.iter().zip(y) {
            p[i] = v as f64 * scale;
        }
    }
    Ok(p)
}
fn table_fit(data: &Data, train: &[usize]) -> Vec<f64> {
    let keys: BTreeSet<_> = train
        .iter()
        .flat_map(|&i| data.rows[i].edits.iter().map(|&(k, _)| k))
        .collect();
    let columns: BTreeMap<_, _> = keys.into_iter().enumerate().map(|(i, k)| (k, i)).collect();
    let n = columns.len();
    let mut gram = vec![vec![0.; n]; n];
    let mut moment = vec![0.; n];
    for i in 0..n {
        gram[i][i] = 20.;
    }
    for &id in train {
        let r = &data.rows[id];
        for &(k, a) in &r.edits {
            let i = columns[&k];
            moment[i] += a * r.label as f64;
            for &(k, b) in &r.edits {
                gram[i][columns[&k]] += a * b;
            }
        }
    }
    // Ridge makes the normal matrix symmetric positive definite.
    for i in 0..n {
        for j in 0..=i {
            let t = gram[i][j] - (0..j).map(|k| gram[i][k] * gram[j][k]).sum::<f64>();
            gram[i][j] = if i == j { t.sqrt() } else { t / gram[j][j] };
        }
    }
    for i in 0..n {
        moment[i] = (moment[i] - (0..i).map(|j| gram[i][j] * moment[j]).sum::<f64>()) / gram[i][i];
    }
    for i in (0..n).rev() {
        moment[i] =
            (moment[i] - (i + 1..n).map(|j| gram[j][i] * moment[j]).sum::<f64>()) / gram[i][i];
    }
    data.rows
        .iter()
        .map(|r| {
            r.edits
                .iter()
                .map(|(k, v)| columns.get(k).map_or(0., |&i| moment[i] * v))
                .sum()
        })
        .collect()
}
fn report(data: &Data, test: &[usize], predictions: &[(&str, Vec<f64>)]) -> Value {
    let rows = &data.rows;
    let edits: Vec<_> = test.iter().copied().filter(|&i| rows[i].kind > 0).collect();
    let joint: Vec<_> = edits
        .iter()
        .copied()
        .filter(|&i| rows[i].kind == 3)
        .collect();
    let subset =
        |ids: &[usize], f: &dyn Fn(usize) -> f64| ids.iter().map(|&i| f(i)).collect::<Vec<_>>();
    let labels = |i: usize| rows[i].label as f64;
    let h1 = |i: usize| rows[i].halves[0] as f64;
    let h2 = |i: usize| rows[i].halves[1] as f64;
    let half = correlation(&subset(&edits, &h1), &subset(&edits, &h2));
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut swap_groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for &i in &edits {
        groups.entry(rows[i].parent).or_default().push(i);
        if rows[i].kind == 4 {
            swap_groups.entry(rows[i].parent).or_default().push(i);
        }
    }
    let sets: Vec<_> = groups.values().filter(|s| s.len() >= 4).collect();
    let swaps: Vec<_> = swap_groups.values().flatten().copied().collect();
    let halfdiff = |f: &dyn Fn(usize) -> f64| subset(&joint, &|i| f(i) - f(i - 1) - f(i - 2));
    let measured = halfdiff(&labels);
    let best = |set: &[usize], f: &dyn Fn(usize) -> f64| {
        set.iter()
            .copied()
            .fold(set[0], |a, b| if f(b) > f(a) { b } else { a })
    };
    let mut predictors = json!({});
    let mut sp = json!({});
    for (name, p) in predictions {
        let pred = |i| p[i];
        let mut by_kind = json!({});
        for (k, label) in [
            (1, "single"),
            (2, "pairMember"),
            (3, "pairJoint"),
            (4, "swap"),
        ] {
            let ix = edits
                .iter()
                .copied()
                .filter(|&i| rows[i].kind == k)
                .collect::<Vec<_>>();
            by_kind[label] = json!(correlation(&subset(&ix, &pred), &subset(&ix, &labels)));
        }
        predictors[*name] = json!({"correlation":correlation(&subset(&edits,&pred),&subset(&edits,&labels)),"mse":mean(&subset(&edits,&|i|(p[i]-labels(i)).powi(2))),"correlationByKind":by_kind,"pickedEditGain":mean(&sets.iter().map(|s|labels(best(s,&pred))).collect::<Vec<_>>()),"interactionCorrelation":correlation(&halfdiff(&pred),&measured)});
        let mut margins = json!({});
        for m in [0., 0.5, 1.5, 3.] {
            let mut gains = vec![];
            let mut taken = 0;
            for s in swap_groups.values() {
                let i = best(s, &pred);
                if p[i] > m {
                    taken += 1;
                    gains.push(labels(i));
                } else {
                    gains.push(0.);
                }
            }
            margins[m.to_string()] = json!({"gainPerBoard":mean(&gains),"shareOfBoardsSwapped":taken as f64/swap_groups.len().max(1)as f64});
        }
        sp[*name] = json!({"correlation":correlation(&subset(&swaps,&pred),&subset(&swaps,&labels)),"byMargin":margins});
    }
    json!({"heldOutEdits":edits.len(),"labelSd":sd(&subset(&edits,&labels)),"halfCorrelation":half,"ceilingCorrelation":(2.*half/(1.+half)).max(0.).sqrt(),"predictors":predictors,
        "interaction":{"pairs":joint.len(),"sd":sd(&measured),"halfCorrelation":correlation(&halfdiff(&h1),&halfdiff(&h2)),"singleEffectSd":sd(&edits.iter().filter(|&&i|rows[i].kind==2).map(|&i|labels(i)).collect::<Vec<_>>())},
        "swaps":{"rows":swaps.len(),"boards":swap_groups.len(),"meanSwap":mean(&subset(&swaps,&labels)),"shareHelpful":mean(&subset(&swaps,&|i|f64::from(labels(i)>0.))),"halfCorrelation":correlation(&subset(&swaps,&h1),&subset(&swaps,&h2)),"bestByOtherHalfGainPerBoard":mean(&swap_groups.values().map(|s|{let i=best(s,&h1);if h1(i)>0.{h2(i).max(0.)}else{0.}}).collect::<Vec<_>>()),"predictors":sp},
        "choice":{"boards":sets.len(),"randomEditGain":mean(&sets.iter().map(|s|mean(&subset(s,&labels))).collect::<Vec<_>>()),"bestByOtherHalfGain":mean(&sets.iter().map(|s|h2(best(s,&h1))).collect::<Vec<_>>())}})
}
pub fn run(args: &[String]) -> Result<()> {
    let a = opts(
        args,
        &["--no-attention", "--without-swaps"],
        &["--width", "--layers", "--epochs", "--minutes", "--seed"],
    )?;
    let opt = |k: &str, v: &str| a.get(k).cloned().unwrap_or_else(|| v.into());
    let w = opt("--width", "96").parse::<usize>()?;
    let layers = opt("--layers", "3").parse::<usize>()?;
    let epochs = opt("--epochs", "30").parse::<usize>()?;
    let minutes = opt("--minutes", "20").parse::<f64>()?;
    let seed = opt("--seed", "1").parse::<u64>()?;
    let attention = !a.contains_key("--no-attention");
    let no_swaps = a.contains_key("--without-swaps");
    ensure!(
        w > 0
            && (!attention || w % 4 == 0)
            && layers > 0
            && epochs > 0
            && minutes.is_finite()
            && minutes >= 0.,
        "invalid board training options"
    );
    let data = Data::load()?;
    let split = |r: &Row| r.seed.rem_euclid(10);
    let train: Vec<_> = (0..data.rows.len())
        .filter(|&i| split(&data.rows[i]) > 1 && !(no_swaps && data.rows[i].kind == 4))
        .collect();
    let valid: Vec<_> = (0..data.rows.len())
        .filter(|&i| split(&data.rows[i]) == 1 && data.rows[i].kind > 0)
        .collect();
    let test: Vec<_> = (0..data.rows.len())
        .filter(|&i| split(&data.rows[i]) == 0)
        .collect();
    let labels = train
        .iter()
        .filter(|&&i| data.rows[i].kind > 0)
        .map(|&i| data.rows[i].label as f64)
        .collect::<Vec<_>>();
    let scale = sd(&labels);
    ensure!(
        scale > 0. && !valid.is_empty() && !test.is_empty(),
        "board fitting requires measured edits and all three seed partitions"
    );
    let vars = VarMap::new();
    let net = Net::new(
        &data,
        w,
        layers,
        attention,
        VarBuilder::from_varmap(&vars, DType::F32, &Device::Cpu),
    )?;
    seed_variables(
        &vars,
        seed,
        &[
            "name.weight",
            "star.weight",
            "item.weight",
            "place.weight",
            "stage.weight",
        ],
        &["item.weight", "name.weight"],
    )?;
    let steps = epochs * train.len().div_ceil(1024);
    let mut optimizer = AdamW::new(vars.all_vars(), cycle(0, steps))?;
    let mut rng = StdRng::seed_from_u64(seed);
    let mut order = train.clone();
    let mut best = None;
    let mut history = vec![];
    let start = Instant::now();
    let mut step = 0;
    for epoch in 0..epochs {
        order.shuffle(&mut rng);
        let mut total = 0.;
        for b in order.chunks(1024) {
            let rows = b.iter().map(|&i| &data.rows[i]).collect::<Vec<_>>();
            let parents = rows
                .iter()
                .map(|r| &data.rows[r.parent])
                .collect::<Vec<_>>();
            let v = net.score(&rows)?;
            let origin = net.score(&parents)?;
            let target = Tensor::from_vec(
                rows.iter()
                    .map(|r| (r.label as f64 / scale) as f32)
                    .collect::<Vec<_>>(),
                b.len(),
                &Device::Cpu,
            )?;
            let edit = Tensor::from_vec(
                rows.iter()
                    .map(|r| u8::from(r.kind > 0))
                    .collect::<Vec<_>>(),
                b.len(),
                &Device::Cpu,
            )?;
            let err = (v - target)?;
            let loss = edit
                .where_cond(&err.sub(&origin)?.sqr()?, &(err.sqr()? * 0.25)?)?
                .mean_all()?;
            let mut grads = loss.backward()?;
            let vs = vars.all_vars();
            let norm = vs
                .iter()
                .filter_map(|v| grads.get(v))
                .map(|g| g.sqr()?.sum_all()?.to_scalar::<f32>())
                .collect::<candle_core::Result<Vec<_>>>()?
                .iter()
                .map(|v| *v as f64)
                .sum::<f64>()
                .sqrt();
            let clip = 1. / (norm + 1e-6);
            if clip < 1. {
                for v in vs {
                    if let Some(g) = grads.remove(&v) {
                        grads.insert(&v, (g * clip)?);
                    }
                }
            }
            optimizer.set_params(cycle(step, steps));
            optimizer.step(&grads)?;
            step += 1;
            total += loss.to_scalar::<f32>()? as f64 * b.len() as f64;
        }
        let p = predict(&net, &data, &valid, scale)?;
        let score = correlation(
            &valid.iter().map(|&i| p[i]).collect::<Vec<_>>(),
            &valid
                .iter()
                .map(|&i| data.rows[i].label as f64)
                .collect::<Vec<_>>(),
        );
        let row = json!({"epoch":epoch+1,"loss":total/train.len() as f64,"validCorrelation":score,"seconds":start.elapsed().as_secs_f64().round_ties_even()});
        eprintln!("{row}");
        history.push(row);
        if best.as_ref().is_none_or(|(old, _)| score > *old) {
            let saved = vars
                .data()
                .lock()
                .unwrap()
                .iter()
                .map(|(k, v)| Ok((k.clone(), v.as_tensor().copy()?)))
                .collect::<candle_core::Result<Vec<_>>>()?;
            best = Some((score, saved));
        }
        if start.elapsed().as_secs_f64() > 60. * minutes {
            break;
        }
    }
    let mut vars = vars;
    vars.set(best.context("no valid board state")?.1.into_iter())?;
    let network = predict(&net, &data, &test, scale)?;
    let table = table_fit(&data, &train);
    let mixed = table
        .iter()
        .zip(&network)
        .map(|(a, b)| (a + b) / 2.)
        .collect();
    let preds = [
        ("network", network),
        ("table", table),
        ("zero", vec![0.; data.rows.len()]),
        ("tablePlusNetwork", mixed),
    ];
    let arguments = json!({"width":w,"layers":layers,"no_attention":!attention,"minutes":minutes,"epochs":epochs,"seed":seed,"without_swaps":no_swaps});
    let summary = json!({"arguments":arguments,"rows":{"train":train.len(),"valid":data.rows.iter().filter(|r|split(r)==1).count(),"test":test.len()},"parameters":vars.all_vars().iter().map(|v|v.elem_count()).sum::<usize>(),"history":history,"heldOut":report(&data,&test,&preds)});
    let mut weights = json!({"table":data.table});
    for (k, v) in vars.data().lock().unwrap().iter() {
        weights[k.replace("self_attn.in_proj.", "self_attn.in_proj_")] = tensor_value(v)?;
    }
    save(
        Path::new("board-model.json"),
        &json!({"names":data.names,"items":data.items,"types":data.types,"scale":scale,"arguments":arguments,"weights":weights}),
    )?;
    save(Path::new("board-model-report.json"), &summary)?;
    println!("{summary}");
    Ok(())
}
