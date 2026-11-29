//! Compare reconstructed ranked final boards within each recorded placement.
use super::{board_rating::fight, write_json_file};
use crate::{
    data::data,
    enums::{Item, Pkm},
    js::Rng,
    models::player::Side,
};
use serde_json::{Value, json};
use std::{collections::HashSet, fs, path::Path};
struct Board {
    id: String,
    place: u64,
    side: Side,
}
fn load(file: &str, prefix: &str) -> Result<Vec<Board>, String> {
    let rows: Vec<Value> = serde_json::from_slice(
        &fs::read(Path::new("full-match/benchmark").join(file)).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let mut boards = vec![];
    let mut seen = HashSet::new();
    for (i, row) in rows.iter().enumerate() {
        let Some(place) = row["place"].as_u64().or_else(|| row["placement"].as_u64()) else {
            continue;
        };
        let Some(units) = row["units"].as_array() else {
            continue;
        };
        if !(1..=8).contains(&place)
            || !(5..=10).contains(&units.len())
            || row["elo"].as_f64().is_none()
        {
            continue;
        }
        let mut roster = vec![];
        let mut key = vec![];
        for (id, u) in units.iter().enumerate() {
            let Some(p) = u["name"].as_str().and_then(Pkm::parse) else {
                break;
            };
            let Some(items) = u["items"].as_array() else {
                break;
            };
            if items
                .iter()
                .any(|item| item.as_str().and_then(Item::parse).is_none())
            {
                break;
            }
            let mut names = items
                .iter()
                .map(|x| x.as_str().unwrap())
                .collect::<Vec<_>>();
            names.sort();
            key.push((p.as_str(), names));
            let m = &data().units[&p];
            roster.push((m.max_hp, m.range <= 1., id, u));
        }
        if roster.len() != units.len() {
            continue;
        }
        key.sort_by_cached_key(|(n, items)| format!("{n},{}", items.join(",")));
        if !seen.insert(key) {
            continue;
        }
        roster.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut counters = [0; 4];
        let columns = [3, 4, 2, 5, 1, 6, 0, 7];
        let mut team = vec![];
        for (_, front, id, u) in roster {
            let y = if front { 3 } else { 1 };
            let k = counters[y];
            counters[y] += 1;
            let mut unit = u.clone();
            unit["id"] = id.to_string().into();
            unit["x"] = columns[k % 8].into();
            unit["y"] = (if k >= 8 { 2 } else { y }).into();
            team.push(unit);
        }
        let id = format!("{prefix}{i}");
        let side = serde_json::from_value(
            json!({"name":id,"elo":row["elo"],"units":team,"items":[],"level":team.len()}),
        )
        .map_err(|e| e.to_string())?;
        boards.push(Board { id, place, side });
    }
    Ok(boards)
}
struct Row {
    high: usize,
    low: usize,
    score: f64,
    same_size: bool,
}
fn estimate(rows: &[&Row]) -> Value {
    if rows.is_empty() {
        return Value::Null;
    }
    let mut high = vec![];
    let mut low = vec![];
    let mut pairs = vec![];
    for r in rows {
        let position = |keys: &mut Vec<usize>, k: usize| {
            keys.iter().position(|v| *v == k).unwrap_or_else(|| {
                keys.push(k);
                keys.len() - 1
            })
        };
        pairs.push((
            position(&mut high, r.high),
            position(&mut low, r.low),
            r.score,
        ));
    }
    let mut rng = Rng::new(69816);
    let mut samples = vec![];
    for _ in 0..3500 {
        let mut frequency = |n: usize| {
            let mut weights = vec![0; n];
            for _ in 0..n {
                weights[(rng.next() * n as f64) as usize] += 1;
            }
            weights
        };
        let a = frequency(high.len());
        let b = frequency(low.len());
        let mut weight = 0;
        let mut sum = 0.;
        for &(h, l, score) in &pairs {
            let count = a[h] * b[l];
            weight += count;
            sum += count as f64 * score;
        }
        if weight > 0 {
            samples.push(sum / weight as f64);
        }
    }
    samples.sort_by(f64::total_cmp);
    json!({"score":rows.iter().map(|r|r.score).sum::<f64>()/rows.len() as f64,"interval95":[samples[(samples.len() as f64*0.025) as usize],samples[(samples.len() as f64*0.975) as usize]],"highBoards":high.len(),"lowBoards":low.len(),"boardPairs":rows.len(),"bouts":rows.len()*4})
}
pub fn board_calibration_cli(args: &[String]) -> Result<Value, String> {
    let [output] = args else {
        return Err("provide calibration output JSON filename".into());
    };
    let low = load("ranked-finish-lineups.json", "reference-")?;
    let mut high = load("elite-coach-lineups.json", "archive-")?;
    high.extend(load("fresh-ranked-elite-finishes.json", "fresh-")?);
    let mut jobs = vec![];
    for (h, board) in high.iter().enumerate() {
        for (i, (l, _)) in low
            .iter()
            .enumerate()
            .filter(|(_, v)| v.place == board.place)
            .enumerate()
        {
            jobs.push((h, l, ((h + 1) * 31819 + i * 4217) as i32));
        }
    }
    // The reference collects its twelve worker replies in submission order. The resulting
    // insertion order determines which boards each bootstrap draw resamples.
    let rows = std::thread::scope(|scope| {
        let mut handles = vec![];
        for lane in 0..12 {
            let (jobs, high, low) = (&jobs, &high, &low);
            handles.push(scope.spawn(move || {
                jobs.iter()
                    .skip(lane)
                    .step_by(12)
                    .map(|&(h, l, seed)| {
                        let (a, b) = (&high[h].side, &low[l].side);
                        let mut score = 0.;
                        for offset in [0, 68111] {
                            for red in [false, true] {
                                score += fight(a, b, seed.wrapping_add(offset), 28, red).0;
                            }
                        }
                        Row {
                            high: h,
                            low: l,
                            score: score / 4.,
                            same_size: a.level == b.level,
                        }
                    })
                    .collect::<Vec<_>>()
            }));
        }
        let mut rows = vec![];
        for t in handles {
            rows.extend(t.join().map_err(|_| "board calibration failed")?);
        }
        Ok::<_, String>(rows)
    })?;
    let mut comparisons = vec![];
    for (id, label) in [
        ("archive", "1400–1495 archive vs 1100–1195"),
        ("fresh", "1451–1500 held-out boards vs 1100–1195"),
    ] {
        let matches = rows
            .iter()
            .filter(|r| high[r.high].id.starts_with(id))
            .collect::<Vec<_>>();
        let mut summary = json!({"id":id,"label":label});
        if let Value::Object(view) = estimate(&matches) {
            summary.as_object_mut().unwrap().extend(view);
        }
        summary["sameTeamSize"] = estimate(
            &matches
                .into_iter()
                .filter(|r| r.same_size)
                .collect::<Vec<_>>(),
        );
        comparisons.push(summary);
    }
    let report = json!({"stage":28,"comparisons":comparisons,"method":"Matched final placement, standard reconstructed positions, two seeds in both orientations. Resampled distinct boards separately on both sides. The archive records do not identify players, lobbies, original positions or match stages."});
    write_json_file(Path::new(output), &report, true)?;
    Ok(report)
}
