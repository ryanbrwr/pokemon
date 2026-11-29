//! Port of calibrate-late-readout.ts against stratified rollout menus.
use super::*;
#[derive(Deserialize)]
struct Lobby {
    seed: i64,
    strata: Vec<Stratum>,
}
#[derive(Deserialize)]
struct Stratum {
    population: usize,
    samples: Vec<Fixture>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fixture {
    stage: u32,
    phase: Option<u32>,
    observation: Vec<f64>,
    options: Option<Vec<ActionOption>>,
    legal_options: Option<Vec<Value>>,
    critic_input: Option<Vec<f64>>,
}
struct Group {
    kind: usize,
    mass: f64,
    features: Vec<f64>,
    targets: Vec<(f64, Vec<f64>)>,
}
struct Prepared {
    weight: f64,
    groups: Vec<Group>,
}
fn difference(before: &[f64], after: &[f64], features: &[f64]) -> f64 {
    features
        .iter()
        .enumerate()
        .fold(0., |s, (i, x)| s + (after[i] - before[i]) * x)
}
fn divergence(menus: &[Prepared], prior: &Readout, next: &Readout) -> f64 {
    let mut sum = 0.;
    let mut total = 0.;
    for m in menus {
        let mut mass = 0.;
        let mut mean = 0.;
        let mut conditional = 0.;
        for g in &m.groups {
            let k = g.kind;
            let change = difference(&prior.kind[k], &next.kind[k], &g.features);
            mass += g.mass * crate::js::exp(change);
            mean += g.mass * change;
            let mut weight = 0.;
            let mut avg = 0.;
            for (p, features) in &g.targets {
                let z = difference(&prior.target[k], &next.target[k], features);
                weight += p * crate::js::exp(z);
                avg += p * z;
            }
            conditional += g.mass * (crate::js::log(weight) - avg);
        }
        let kl = if m.groups.is_empty() {
            0.
        } else {
            (crate::js::log(mass) - mean + conditional).max(0.)
        };
        sum += kl * m.weight;
        total += m.weight;
    }
    (sum / total).max(0.)
}
fn calibrate(
    parent: &Learner,
    proposal: &Learner,
    lobbies: &[Lobby],
    split: usize,
    target: f64,
    project: bool,
    both: bool,
) -> Result<(Value, Value), String> {
    let get = |m: &Learner| {
        m.residual
            .as_ref()
            .and_then(|r| r.readout.as_ref())
            .map(|r| r[split].clone())
            .ok_or("missing readout")
    };
    let prior = get(parent)?;
    let next = get(proposal)?;
    let mut upper = f64::INFINITY;
    for (before, after) in [(&prior.kind, &next.kind), (&prior.target, &next.target)] {
        for (x, y) in before.iter().flatten().zip(after.iter().flatten()) {
            let dir = y - x;
            if dir != 0. {
                upper = upper.min((dir.signum() * 0.5 - x) / dir)
            }
        }
    }
    if !upper.is_finite() || !project && upper <= 0. {
        return Err("readout update has no usable direction".into());
    }
    let mut calibration = vec![];
    let mut holdout = vec![];
    for (index, lobby) in lobbies.iter().enumerate() {
        for s in &lobby.strata {
            for f in &s.samples {
                let Some(options) = &f.options else { continue };
                if !(if split == 0 { 1..=13 } else { 14..=26 }).contains(&f.stage) {
                    continue;
                }
                if both {
                    if f.observation.get(16) != Some(&0.) {
                        continue;
                    }
                    if f.phase != Some(0)
                        || s.population < s.samples.len()
                        || f.legal_options.as_ref().is_none_or(|a| {
                            a.len() != options.len()
                                || a.iter()
                                    .zip(options)
                                    .any(|(action, o)| action["type"] != o.kind)
                        })
                    {
                        return Err("calibration menu or stratum order mismatch".into());
                    }
                    if options.len() < 2 {
                        continue;
                    }
                }
                let mut groups = vec![];
                if options.len() >= 2 && f.observation.get(16) == Some(&0.) {
                    let menu = parent.menu(
                        &f.observation,
                        options,
                        f.critic_input.as_deref().unwrap_or_default(),
                        1.,
                        0.,
                        f.stage,
                    )?;
                    let capture = menu.capture.ok_or("missing frozen readout features")?;
                    for k in menu.kinds {
                        let mut group = Group {
                            kind: k,
                            mass: 0.,
                            features: capture.kind[k].clone(),
                            targets: vec![],
                        };
                        for (i, r) in menu.rows.iter().enumerate() {
                            if r.kind == k {
                                group.mass = r.kind_mass;
                                group
                                    .targets
                                    .push((r.conditional, capture.target[i].clone()));
                            }
                        }
                        groups.push(group);
                    }
                }
                let p = Prepared {
                    weight: s.population as f64 / s.samples.len() as f64,
                    groups,
                };
                if index % 4 == 3 {
                    holdout.push(p)
                } else {
                    calibration.push(p)
                }
            }
        }
    }
    if holdout.is_empty() || calibration.is_empty() {
        return Err("missing calibration or confirmation menus".into());
    }
    let scale = |v: f64| {
        let mix = |a: &Matrix, b: &Matrix| {
            a.iter()
                .zip(b)
                .map(|(a, b)| {
                    a.iter()
                        .zip(b)
                        .map(|(x, y)| {
                            let z = x + v * (y - x);
                            if project { z.clamp(-0.5, 0.5) } else { z }
                        })
                        .collect()
                })
                .collect()
        };
        Readout {
            kind: mix(&prior.kind, &next.kind),
            target: mix(&prior.target, &next.target),
        }
    };
    let ceiling = if project {
        67108864.
    } else {
        upper * (1. - 1e-10)
    };
    let mut low = 0.;
    let mut high = ceiling.min(1.);
    while high < ceiling && divergence(&calibration, &prior, &scale(high)) <= target {
        low = high;
        high = ceiling.min(high * 2.);
    }
    if divergence(&calibration, &prior, &scale(high)) <= target {
        low = high
    } else {
        for _ in 0..12 {
            let middle = (low + high) / 2.;
            if divergence(&calibration, &prior, &scale(middle)) <= target {
                low = middle
            } else {
                high = middle
            }
        }
    }
    let fitted = scale(low);
    Ok((
        json!({"kind":fitted.kind,"target":fitted.target}),
        json!({"scale":low,"target":target,"ceiling":ceiling,"project":project,"lobbies":lobbies.len(),"calibrationMenus":calibration.len(),"confirmationMenus":holdout.len(),"initialKl":divergence(&calibration,&prior,&next),"calibrationKl":divergence(&calibration,&prior,&fitted),"confirmationKl":divergence(&holdout,&prior,&fitted)}),
    ))
}
pub fn calibration_cli(args: &[String]) -> Result<Value, String> {
    let mut both = false;
    let mut project = false;
    let mut early = None;
    let mut paths = vec![];
    for a in args {
        match a.as_str() {
            "--project-coefficients" => project = true,
            "--both-option-readouts-only" => both = true,
            s if s.starts_with("--early-target-kl=") => {
                early = Some(
                    s["--early-target-kl=".len()..]
                        .parse::<f64>()
                        .map_err(|_| "invalid early target KL")?,
                )
            }
            s if s.starts_with("--") => return Err(format!("unknown calibration argument {s}")),
            s => paths.push(s),
        }
    }
    if paths.len() < 8 || both != early.is_some() {
        return Err(
            "expected parent, proposal, output, target and four or more lobby menus".into(),
        );
    }
    let target = paths[3].parse::<f64>().map_err(|_| "invalid target KL")?;
    if [target, early.unwrap_or(target)]
        .iter()
        .any(|t| !t.is_finite() || *t <= 0. || *t > 0.05)
    {
        return Err("target KL outside range".into());
    }
    let parent = Learner::load(Path::new(paths[0]))?;
    let proposal = Learner::load(Path::new(paths[1]))?;
    let anchor = |m: &Learner| {
        let mut v = m.document.clone();
        let map = v.as_object_mut().unwrap();
        for k in ["updates", "critic", "optionReadout"] {
            map.shift_remove(k);
        }
        if !both {
            v = json!([v, m.document["optionReadout"]["early"]]);
        }
        checkpoint_digest(&v)
    };
    if anchor(&parent)? != anchor(&proposal)? {
        return Err("calibration anchor differs".into());
    }
    let mut lobbies = paths[4..]
        .iter()
        .map(|p| {
            serde_json::from_slice::<Lobby>(&std::fs::read(p).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    lobbies.sort_by_key(|l| l.seed);
    if lobbies.windows(2).any(|l| l[0].seed == l[1].seed) {
        return Err("duplicate calibration seed".into());
    }
    let (late, report) = calibrate(&parent, &proposal, &lobbies, 1, target, project, both)?;
    let mut candidate = proposal.document.clone();
    candidate["optionReadout"]["late"] = late;
    let output = if let Some(target) = early {
        let (e, early_report) = calibrate(&parent, &proposal, &lobbies, 0, target, project, true)?;
        candidate["optionReadout"]["early"] = e;
        json!({"early":early_report,"late":report,"calibrationSeeds":lobbies.iter().enumerate().filter(|(i,_)|i%4!=3).map(|(_,l)|l.seed).collect::<Vec<_>>(),"confirmationSeeds":lobbies.iter().skip(3).step_by(4).map(|l|l.seed).collect::<Vec<_>>()})
    } else {
        candidate["optionReadout"]["early"] = parent.document["optionReadout"]["early"].clone();
        report
    };
    Learner::from_value(candidate.clone())?;
    write_checkpoint(Path::new(paths[2]), &candidate)?;
    Ok(output)
}
