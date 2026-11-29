//! Split each sparring group into independent alternating halves, as in gradient_audit.py.
use super::process::{Result, write_atomic};
use serde_json::{Value, json};
use std::{collections::HashSet, fs, path::Path};
const ACTIONS: [&str; 16] = [
    "advance", "reroll", "xp", "buy", "sell", "move", "choice", "equip", "combine", "town", "lock",
    "remove", "berry", "catch", "switch", "steer",
];
const HEADS: [(&str, &str); 4] = [
    ("early", "kind"),
    ("early", "target"),
    ("late", "kind"),
    ("late", "target"),
];
fn read(p: &Path) -> Result<Value> {
    serde_json::from_slice(&fs::read(p).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}
fn flatten(
    half: &[&Value],
    idx: usize,
    town: bool,
    head: Option<(&str, &str)>,
) -> Result<Vec<f64>> {
    let mut sum = None::<Vec<f64>>;
    let mut weight = half
        .iter()
        .map(|r| r["weight"].as_f64().unwrap_or(0.))
        .sum::<f64>();
    for shard in half {
        let grad = &shard["gradient"];
        let mut row = vec![];
        let slices = if let Some((phase, head)) = head {
            vec![&grad["optionReadout"][phase][head][idx]]
        } else if town {
            let Some(kind) = ["buy", "reroll", "xp"]
                .iter()
                .position(|n| *n == ACTIONS[idx])
            else {
                return Ok(vec![]);
            };
            weight = weight.max(1.);
            vec![&grad["stage20TownEconomy"][kind]]
        } else {
            vec![&grad["actor"][idx], &grad["identity"][idx]]
        };
        for slice in slices {
            for n in slice.as_array().ok_or("gradient row missing")? {
                row.push(n.as_f64().ok_or("invalid gradient coefficient")?);
            }
        }
        if let Some(sums) = &mut sum {
            if row.len() != sums.len() {
                return Err("gradient dimensions differ within one update".into());
            }
            for (v, x) in sums.iter_mut().zip(row) {
                *v += x;
            }
        } else {
            sum = Some(row);
        }
    }
    let mut sums = sum.unwrap_or_default();
    for n in &mut sums {
        *n /= if weight == 0. { 1. } else { weight };
    }
    Ok(sums)
}
fn cosine(v: [f64; 3]) -> Value {
    if v[1] != 0. && v[2] != 0. {
        json!(v[0] / (v[1] * v[2]).sqrt())
    } else {
        Value::Null
    }
}
fn comparison(halves: &[Vec<&Value>; 2], town: bool, head: Option<(&str, &str)>) -> Result<Value> {
    let mut total = [0.; 3];
    let mut actions = json!({});
    for (i, kind) in ACTIONS.iter().enumerate() {
        let l = flatten(&halves[0], i, town, head)?;
        let r = flatten(&halves[1], i, town, head)?;
        if l.len() != r.len() {
            return Err("gradient dimensions differ between halves".into());
        }
        let parts = [
            l.iter().zip(&r).map(|(a, b)| a * b).sum(),
            l.iter().map(|a| a * a).sum(),
            r.iter().map(|b| b * b).sum(),
        ];
        for j in 0..3 {
            total[j] += parts[j];
        }
        actions[*kind] = cosine(parts);
    }
    Ok(json!({"cosine":cosine(total),"byAction":actions}))
}
fn update(p: &Path) -> Result<Value> {
    let report = read(&p.join("report.json"))?;
    let mut shards = vec![];
    for entry in fs::read_dir(p).map_err(|e| e.to_string())? {
        let dir = entry.map_err(|e| e.to_string())?.path();
        let grad = dir.join("rl-gradient.json");
        if dir
            .file_name()
            .is_some_and(|s| s.to_string_lossy().starts_with("seed-"))
            && grad.is_file()
        {
            shards.push(read(&grad)?);
        }
    }
    shards.sort_by_key(|r| r["seed"].as_u64());
    let games = shards
        .iter()
        .map(|r| r["games"].as_u64().unwrap_or(0))
        .sum::<u64>();
    let mut seen = HashSet::new();
    if report["shards"] != shards.len()
        || report["games"] != games
        || shards
            .iter()
            .any(|s| s["baseHash"] != report["baseHash"] || !seen.insert(s["seed"].as_u64()))
    {
        return Err("inconsistent or incomplete gradients".into());
    }
    let mut groups: Vec<(&Value, Vec<&Value>)> = vec![];
    for s in &shards {
        let key = &s["sparringHash"];
        if let Some((_, rows)) = groups.iter_mut().find(|(h, _)| *h == key) {
            rows.push(s)
        } else {
            groups.push((key, vec![s]));
        }
    }
    if groups.iter().any(|(_, g)| g.len() % 2 != 0) || groups.is_empty() {
        return Err(
            "independent halves require an even shard count per sparring checkpoint".into(),
        );
    }
    let halves = std::array::from_fn(|i| {
        groups
            .iter()
            .flat_map(|(_, rows)| rows.iter().skip(i).step_by(2).copied())
            .collect()
    });
    let town = report["stage20TownEconomyOnly"] == true;
    let a = comparison(&halves, town, None)?;
    let mut value = json!({"update":report["update"],"games":games,"actorCosine":a["cosine"],"byAction":a["byAction"]});
    if shards
        .iter()
        .any(|s| s["gradient"].get("optionReadout").is_some())
    {
        for head in HEADS {
            value["optionReadout"][format!("{}.{}", head.0, head.1)] =
                comparison(&halves, town, Some(head))?;
        }
    }
    Ok(value)
}
fn median(values: impl Iterator<Item = Option<f64>>) -> Value {
    let mut n = values.flatten().collect::<Vec<_>>();
    if n.is_empty() {
        return Value::Null;
    }
    n.sort_unstable_by(f64::total_cmp);
    if n.len() % 2 == 1 {
        json!(n[n.len() / 2])
    } else {
        json!((n[n.len() / 2 - 1] + n[n.len() / 2]) / 2.)
    }
}
pub fn run(dir: &Path) -> Result<Value> {
    let mut dirs = vec![];
    for e in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let p = e.map_err(|e| e.to_string())?.path();
        if p.file_name()
            .is_some_and(|s| s.to_string_lossy().starts_with("update-"))
            && p.join("report.json").is_file()
        {
            dirs.push(p);
        }
    }
    dirs.sort();
    if dirs.is_empty() {
        return Err("no completed updates to audit".into());
    }
    let updates = dirs.iter().map(|p| update(p)).collect::<Result<Vec<_>>>()?;
    let mut result = json!({"trainingGames":updates.iter().map(|v|v["games"].as_u64().unwrap()).sum::<u64>(),"medianActorCosine":median(updates.iter().map(|v|v["actorCosine"].as_f64())),"medianCosineByAction":{},"updates":updates});
    for kind in ACTIONS {
        result["medianCosineByAction"][kind] =
            median(updates.iter().map(|v| v["byAction"][kind].as_f64()));
    }
    if updates.iter().any(|v| v.get("optionReadout").is_some()) {
        for (phase, head) in HEADS {
            let key = format!("{phase}.{head}");
            result["medianReadoutCosine"][&key] = median(
                updates
                    .iter()
                    .map(|v| v["optionReadout"][&key]["cosine"].as_f64()),
            );
        }
    }
    let mut bytes = serde_json::to_vec_pretty(&result).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    write_atomic(&dir.join("gradient-audit.json"), &bytes)?;
    Ok(result)
}
