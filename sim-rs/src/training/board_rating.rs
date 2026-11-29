//! Fit board-rating logistic weights against separately held-out captured lobbies.
use super::*;
use crate::{
    enums::*,
    game::{Game, data::game_data, pokemon},
    js::OrderedMap,
    models::{player::Side, pokemon_factory::create_pokemon_from_name},
    trace::{FightCase, value_fight},
};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};
const NAMES: [&str; 13] = [
    "slots",
    "stars",
    "completed items",
    "components",
    "frontline",
    "secondary frontline",
    "carry",
    "secondary damage",
    "support",
    "diversity",
    "combined tiers",
    "third tiers",
    "high rarity",
];
#[derive(Deserialize)]
struct Capture {
    seed: i64,
    boards: Vec<(u32, Vec<Side>)>,
}
struct Sample {
    seed: i64,
    diff: [f64; 13],
    win: f64,
}
fn features(side: &Side) -> Result<[f64; 13], String> {
    let mut g = Game::blank(0, None);
    let mut team = vec![];
    let mut counts = OrderedMap::new();
    for (name, n) in side.bonuses.as_deref().unwrap_or(&[]) {
        if let Some(t) = Synergy::parse(name) {
            counts.set(t, *n)
        }
    }
    let mut families: HashMap<String, HashSet<Synergy>> = HashMap::new();
    for u in &side.units {
        if u.y == 0. {
            continue;
        }
        let n = Pkm::parse(&u.name).ok_or("unknown board unit")?;
        let id = create_pokemon_from_name(&mut g.world, n);
        let model = &mut g.world[id];
        model.stars = u.stars.unwrap_or(model.stars);
        if let Some(stats) = &u.stats {
            for (k, v) in stats {
                let Some(v) = v.as_f64() else { continue };
                match k.as_str() {
                    "atk" => model.atk = v,
                    "def" => model.def = v,
                    "speDef" => model.spe_def = v,
                    "range" => model.range = v,
                    "speed" => model.speed = v,
                    "maxPP" => model.max_pp = v,
                    "maxHP" => model.max_hp = v,
                    "stars" => model.stars = u.stars.unwrap_or(v),
                    _ => {}
                }
            }
        }
        let family = game_data().pokemons[&u.name]
            .family
            .as_ref()
            .unwrap_or(&u.name);
        let entry = families.entry(family.clone()).or_default();
        if let Some(types) = &u.types {
            entry.extend(types.iter().filter_map(|s| Synergy::parse(s)))
        } else {
            entry.extend(model.types.values())
        }
        for item in &u.items {
            if let Some(i) = Item::parse(item) {
                model.items.add(i);
                if let Some(t) = synergy_given_by_item(i) {
                    entry.insert(t);
                }
            }
        }
        team.push(id)
    }
    for values in families.values() {
        for &t in values {
            counts.set(t, counts.get(t).unwrap_or(0.) + 1.)
        }
    }
    Ok(crate::policy::board_features(&g, &team, &counts))
}
fn diff(a: [f64; 13], b: [f64; 13]) -> [f64; 13] {
    std::array::from_fn(|i| a[i] - b[i])
}
pub(super) fn fight(a: &Side, b: &Side, seed: i32, stage: u32, red: bool) -> (f64, f64) {
    let (blue, right) = if red { (b, a) } else { (a, b) };
    let case = FightCase {
        id: "board-rating".into(),
        seed: seed as f64,
        stage: stage as f64,
        blue: blue.clone(),
        red: right.clone(),
        ghost: None,
        pve: None,
        rule: None,
        tick_ms: Some(25.),
    };
    let out = value_fight(&case, red);
    match (out.winner, red) {
        ("blue", false) => (1., out.round_damage[0]),
        ("red", true) => (1., out.round_damage[1]),
        ("red", false) => (0., -out.round_damage[1]),
        ("blue", true) => (0., -out.round_damage[0]),
        _ => (0.5, -(stage as f64 / 2.).ceil()),
    }
}
fn legal(name: &str, enter: bool) -> bool {
    let Some(n) = Pkm::parse(name) else {
        return false;
    };
    let mut g = Game::blank(0, None);
    let id = create_pokemon_from_name(&mut g.world, n);
    pokemon::does_count_for_team_size(&g, id)
        && if enter {
            pokemon::can_be_placed(&g, id)
        } else {
            game_data().pokemons[name].can_be_benched
        }
}
fn probability(w: &[f64; 13], x: &[f64; 13]) -> f64 {
    1. / (1. + crate::js::exp(-w.iter().zip(x).fold(0., |s, (w, x)| s + w * x)))
}
fn fit(rows: &[&Sample], width: usize) -> [f64; 13] {
    let mut w = [0.; 13];
    for _ in 0..250 {
        let mut total = [0.; 13];
        for r in rows {
            let e = probability(&w, &r.diff) - r.win;
            for i in 0..width {
                total[i] += e * r.diff[i]
            }
        }
        for i in 0..width {
            w[i] -= 0.08 * (total[i] / rows.len() as f64 + 0.04 * w[i])
        }
    }
    w
}
fn score(w: [f64; 13], rows: &[&Sample]) -> Value {
    let mut loss = 0.;
    let mut correct = 0.;
    for r in rows {
        let p = probability(&w, &r.diff).clamp(1e-7, 1. - 1e-7);
        loss -= r.win * crate::js::log(p) + (1. - r.win) * crate::js::log(1. - p);
        correct += if r.win == 0.5 {
            0.5
        } else {
            f64::from((p > 0.5) == (r.win > 0.5))
        }
    }
    json!({"logLoss":loss/rows.len() as f64,"accuracy":correct/rows.len() as f64,"bouts":rows.len()})
}
pub fn board_rating_cli(args: &[String]) -> Result<Value, String> {
    let swap = args.iter().any(|s| s == "--counterfactual");
    let files: Vec<_> = args
        .iter()
        .filter(|s| s.as_str() != "--counterfactual")
        .collect();
    if files.len() < 5 {
        return Err("provide output and four capture files".into());
    }
    let anchors = crate::worker::anchors::records(false)?;
    let mut seeds = vec![];
    let mut rows = vec![];
    for f in &files[1..] {
        let capture: Capture =
            serde_json::from_slice(&std::fs::read(f).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        let seed = capture.seed;
        if !seeds.contains(&seed) {
            seeds.push(seed)
        }
        for (stage, sides) in capture.boards {
            for (i, player) in sides.iter().enumerate() {
                let base = features(player)?;
                let mut comparisons: Vec<_> = (0..anchors.len().min(9))
                    .map(|j| {
                        &anchors
                            [(seed + i as i64 + j as i64).rem_euclid(anchors.len() as i64) as usize]
                            .0
                    })
                    .collect();
                comparisons.extend(&sides[i + 1..]);
                let roll =
                    |j: usize| (seed + stage as i64 * 29 + i as i64 * 67 + j as i64 * 139) as i32;
                if swap {
                    let mut moves = vec![];
                    for (ix, x) in
                        player.units.iter().enumerate().filter(|(_, u)| {
                            u.y == 0. && u.items.is_empty() && legal(&u.name, true)
                        })
                    {
                        for (iy, y) in player.units.iter().enumerate().filter(|(_, u)| {
                            u.y > 0. && u.items.is_empty() && legal(&u.name, false)
                        }) {
                            let mut new = player.clone();
                            new.units[ix].x = y.x;
                            new.units[ix].y = y.y;
                            new.units[iy].x = x.x;
                            new.units[iy].y = 0.;
                            let delta = diff(features(&new)?, base);
                            moves.push((new, delta))
                        }
                    }
                    moves.sort_by(|a, b| b.1[1].total_cmp(&a.1[1]));
                    let n = moves.len();
                    let mut pick = vec![];
                    for j in [0, n / 3, n * 2 / 3, n.saturating_sub(1)] {
                        if j < n && !pick.contains(&j) {
                            pick.push(j)
                        }
                    }
                    for (j, b) in sides
                        .iter()
                        .enumerate()
                        .filter(|(k, _)| *k != i)
                        .map(|(_, s)| s)
                        .take(2)
                        .chain([comparisons[0]])
                        .enumerate()
                    {
                        for red in [true, false] {
                            let old = fight(player, b, roll(j), stage, red).1;
                            for &k in &pick {
                                let (new, delta) = &moves[k];
                                let gain = fight(new, b, roll(j), stage, red).1 - old;
                                rows.push(Sample {
                                    seed,
                                    diff: *delta,
                                    win: if gain > 0. {
                                        1.
                                    } else if gain < 0. {
                                        0.
                                    } else {
                                        0.5
                                    },
                                })
                            }
                        }
                    }
                } else {
                    for (j, b) in comparisons.iter().enumerate() {
                        let delta = diff(base, features(b)?);
                        for red in [true, false] {
                            rows.push(Sample {
                                seed,
                                diff: delta,
                                win: fight(player, b, roll(j), stage, red).0,
                            })
                        }
                    }
                }
            }
        }
    }
    if seeds.len() < 4 || rows.is_empty() {
        return Err("need four distinct capture lobbies and combat samples".into());
    }
    let mut folds = vec![];
    for seed in seeds {
        let (train, test): (Vec<_>, Vec<_>) = rows.iter().partition(|r| r.seed != seed);
        folds.push(json!({"seed":seed,"reference":score(fit(&train,3),&test),"model":score(fit(&train,13),&test)}))
    }
    let mut weights = json!({});
    for (name, w) in NAMES.iter().zip(fit(&rows.iter().collect::<Vec<_>>(), 13)) {
        weights[*name] = json!(w)
    }
    let result = json!({"method":"Leave one capture lobby seed out. No 1450+ benchmark lineups are used.","target":if swap{"Change in HP swing after a legal empty-item bench swap."}else{"Winner of a native combat matchup."},"rows":rows.len(),"folds":folds,"weights":weights});
    write_checkpoint(Path::new(files[0]), &result)?;
    Ok(result)
}
