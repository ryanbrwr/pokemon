//! Aggregate paired search rollouts and bootstrap decision-level gains.
use pac_fleet::{bootstrap::Random, process::Result};
use serde_json::{Value, json};
use std::collections::HashSet;
fn n(v: &Value) -> Result<f64> {
    v.as_f64().ok_or("missing numeric search value".into())
}
fn arr(v: &Value) -> Result<&[Value]> {
    v.as_array()
        .map(Vec::as_slice)
        .ok_or("missing search array".into())
}
fn column(rows: &[Value], k: &str) -> Result<Vec<f64>> {
    rows.iter().map(|v| n(&v[k])).collect()
}
fn avg(v: &[f64]) -> f64 {
    sample_mean(v.iter().copied(), v.len())
}
fn sample_mean(values: impl Iterator<Item = f64>, count: usize) -> f64 {
    // statistics.mean sums exact binary ratios. Preserve small addends and the
    // division residual when combining fractional, per-root observations.
    let (mut sum, mut remainder) = (0.0_f64, 0.0);
    for v in values {
        let next = sum + v;
        remainder += if sum.abs() >= v.abs() {
            (sum - next) + v
        } else {
            (v - next) + sum
        };
        sum = next
    }
    let n = count as f64;
    let approx = sum / n;
    approx + ((-approx).mul_add(n, sum) + remainder) / n
}
fn ci(rng: &mut Random, v: &[f64], high: usize) -> Value {
    let size = v.len();
    let mut boot: Vec<_> = (0..4000)
        .map(|_| {
            sample_mean(
                (0..size).map(|_| v[(rng.random() * size as f64) as usize]),
                size,
            )
        })
        .collect();
    boot.sort_by(f64::total_cmp);
    json!([boot[100], boot[high]])
}
fn actions(r: &Value) -> Result<Vec<&Value>> {
    Ok(std::iter::once(&r["best"])
        .chain(arr(&r["alternatives"])?)
        .collect())
}
fn outcomes(a: &Value, key: &str) -> Result<Vec<f64>> {
    arr(&a[key])?.iter().map(n).collect()
}
fn paired(a: &[f64], b: &[f64]) -> Result<f64> {
    if a.len() != b.len() || a.is_empty() {
        return Err("incomplete matched outcomes".into());
    }
    Ok(a.iter().zip(b).map(|(a, b)| a - b).sum::<f64>() / a.len() as f64)
}
fn vote(v: f64) -> i32 {
    if v < 0. {
        -1
    } else if v > 0. {
        1
    } else {
        0
    }
}
fn contrasts(k: &str) -> Result<[(&'static str, &'static str); 2]> {
    match k {
        "economy" => Ok([("xp", "reroll"), ("advance", "reroll")]),
        "field" => Ok([("field", "advance"), ("replace", "advance")]),
        "items" => Ok([("equip", "advance"), ("combine", "advance")]),
        _ => Err("unknown diagnostic category".into()),
    }
}
fn plans(rows: &[Value]) -> Result<Value> {
    let mut seen = HashSet::new();
    if rows.iter().any(|r| !seen.insert(r["rootHash"].as_str())) {
        return Err("duplicate preparation roots".into());
    }
    let v = column(rows, "holdoutPlacementGain")?;
    Ok(
        json!({"roots":rows.len(),"plansPerRoot":arr(&rows[0]["placements"])?.len(),"futuresPerPlan":rows[0]["futuresPerAction"],"meanPlacementGain":avg(&v),"interval95":ci(&mut Random::new(34465),&v,3900),"selectedAlternative":rows.iter().filter(|r|r["selected"]!=0).count()}),
    )
}
fn field(rows: &[Value]) -> Result<Value> {
    let mut seen = HashSet::new();
    let mut roots = vec![];
    let mut total = 0;
    for r in rows {
        let arms = actions(r)?;
        let a = arms
            .iter()
            .find(|v| v["kind"] == "advance")
            .ok_or("missing ordinary arm")?;
        let b = arms
            .iter()
            .find(|v| v["boardChange"] == "field")
            .ok_or("missing field arm")?;
        let count = arr(&r["futureSeeds"])?.len();
        let (ac, bc) = (arr(&a["nextCombat"])?, arr(&b["nextCombat"])?);
        let (ap, bp) = (outcomes(a, "placements")?, outcomes(b, "placements")?);
        if arms.len() != 2
            || count < 2
            || !seen.insert(r["seed"].as_i64())
            || r["commitFieldAudit"] != true
            || a["index"] != r["policyIndex"]
            || [ac.len(), bc.len(), ap.len(), bp.len()]
                .iter()
                .any(|l| *l != count)
        {
            return Err("incomplete field-on-advance audit".into());
        }
        let mut wins = 0.;
        let mut life = 0.;
        for (x, y) in ac.iter().zip(bc) {
            if n(&y["fielded"])? != n(&x["fielded"])? + 1. {
                return Err("field intervention did not add exactly one unit".into());
            }
            wins += f64::from(y["result"] == "WIN") - f64::from(x["result"] == "WIN");
            life += n(&y["life"])? - n(&x["life"])?
        }
        total += count;
        roots.push(json!({"seed":r["seed"],"stage":r["stage"],"rootHash":r["rootHash"],"actions":[a["label"],b["label"]],"futures":count,"winGain":wins/count as f64,"lifeGain":life/count as f64,"placementGain":paired(&ap,&bp)?}));
    }
    let mut rng = Random::new(30257);
    let mut result = json!({});
    for key in ["winGain", "lifeGain", "placementGain"] {
        let v = column(&roots, key)?;
        result[key] = json!({"mean":avg(&v),"interval95":ci(&mut rng,&v,3899)})
    }
    Ok(json!({"rootCount":roots.len(),"pairedFutures":total,"results":result,"roots":roots}))
}
fn diagnostics(reports: &[Value]) -> Result<Value> {
    let mut groups = serde_json::Map::new();
    for r in reports {
        let a = actions(r)?;
        let split = arr(&r["futureSeeds"])?.len() / 2;
        if split == 0 {
            return Err("missing matched holdout futures".into());
        }
        let place = a
            .iter()
            .map(|r| outcomes(r, "placements"))
            .collect::<Result<Vec<_>>>()?;
        let successor = a
            .iter()
            .map(|r| outcomes(r, "successorPlaces"))
            .collect::<Result<Vec<_>>>()?;
        if place.iter().chain(&successor).any(|v| v.len() <= split) {
            return Err("missing continuation outcome".into());
        }
        let prior = a
            .iter()
            .map(|r| n(&r["prior"]))
            .collect::<Result<Vec<_>>>()?;
        let policy = a
            .iter()
            .position(|v| v["index"] == r["policyIndex"])
            .ok_or("missing sampled policy action")?;
        let best = |v: &Vec<Vec<f64>>| {
            (0..v.len())
                .min_by(|&i, &j| avg(&v[i][..split]).total_cmp(&avg(&v[j][..split])))
                .unwrap()
        };
        let ranked = (0..a.len())
            .min_by(|&i, &j| prior[j].total_cmp(&prior[i]))
            .unwrap();
        let rollout = best(&place);
        let critic = best(&successor);
        let k = r["diagnostic"].as_str().ok_or("missing diagnostic")?;
        let mut targeted = json!({});
        for (l, r) in contrasts(k)? {
            let find = |key: &str| {
                (0..a.len())
                    .filter(|&i| a[i]["kind"] == key || a[i]["boardChange"] == key)
                    .min_by(|&i, &j| prior[j].total_cmp(&prior[i]))
            };
            if let (Some(i), Some(j)) = (find(l), find(r)) {
                targeted[format!("{l} vs {r}")] = json!({"action":a[i]["label"],"reference":a[j]["label"],"placementGain":paired(&place[j],&place[i])?,"actorVote":vote(prior[i]-prior[j]),"criticVote":vote(avg(&successor[j])-avg(&successor[i]))})
            }
        }
        let held = |i: usize| paired(&place[policy][split..], &place[i][split..]);
        let row = json!({"seed":r["seed"],"stage":r["stage"],"policyAction":a[policy]["label"],"rolloutAction":a[rollout]["label"],"criticAction":a[critic]["label"],"actorRankedAction":a[ranked]["label"],"rolloutPlacementGain":held(rollout)?,"criticPlacementGain":held(critic)?,"actorRankedPlacementGain":held(ranked)?,"targetedComparisons":targeted});
        groups
            .entry(k)
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .unwrap()
            .push(row);
    }
    let mut rng = Random::new(34465);
    let mut summary = json!({});
    for (k, decisions) in groups {
        let rows = arr(&decisions)?;
        let mut s = json!({"roots":rows.len(),"decisions":rows});
        for metric in [
            "rolloutPlacementGain",
            "criticPlacementGain",
            "actorRankedPlacementGain",
        ] {
            let v = column(rows, metric)?;
            s[metric] = json!(avg(&v));
            if v.len() > 1 {
                s[format!("{metric}Interval95")] = ci(&mut rng, &v, 3900)
            }
        }
        let mut targeted = json!({});
        for (a, b) in contrasts(&k)? {
            let key = format!("{a} vs {b}");
            let v: Vec<_> = rows
                .iter()
                .filter_map(|x| x["targetedComparisons"].get(&key).cloned())
                .collect();
            if v.is_empty() {
                continue;
            }
            let gains = column(&v, "placementGain")?;
            let decisive: Vec<_> = v.iter().zip(&gains).filter(|(_, g)| **g != 0.).collect();
            let agreement = |metric: &str| -> Result<Value> {
                if decisive.is_empty() {
                    return Ok(Value::Null);
                }
                let mut sum = 0.;
                for (x, y) in &decisive {
                    let opinion = n(&x[metric])? as i32;
                    sum += if opinion == 0 {
                        0.5
                    } else {
                        f64::from(opinion == vote(**y))
                    }
                }
                Ok(json!(sum / decisive.len() as f64))
            };
            targeted[key] = json!({"roots":v.len(),"meanPlacementGain":avg(&gains),"decisiveRoots":decisive.len(),"actorAgreement":agreement("actorVote")?,"criticAgreement":agreement("criticVote")?})
        }
        s["targetedComparisons"] = targeted;
        summary[k] = s;
    }
    Ok(summary)
}
pub fn summarize(rows: &[Value], plan: bool, commit: bool) -> Result<Value> {
    if rows.is_empty() {
        return Err("empty search collection".into());
    }
    if plan {
        plans(rows)
    } else if commit {
        field(rows)
    } else {
        diagnostics(rows)
    }
}
