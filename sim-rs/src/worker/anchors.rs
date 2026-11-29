//! Reserved training-band fights, item-share experiments and placement brackets.
use super::metrics::Options;
use crate::{
    data::data,
    enums::{Item, Pkm, SpecialGameRule},
    game::Game,
    models::player::Side,
    policy::{Policy, capture_side},
    trace::{FightCase, value_fight},
};
use serde_json::{Value, json};
use std::collections::HashSet;
type Seats<'a> = [(&'a str, &'a Policy); 8];
const STAGES: [u32; 3] = [20, 24, 28];

pub(crate) fn records(placed: bool) -> Result<Vec<(Side, usize)>, String> {
    let path = std::env::var("PAC_TRAINING_ANCHORS")
        .unwrap_or_else(|_| "full-match/benchmark/elite-coach-lineups.json".into());
    let band = std::env::var("PAC_ANCHOR_BAND").unwrap_or_else(|_| "1400,1450".into());
    let (lo, hi) = band.split_once(',').ok_or("invalid anchor band")?;
    let lo: f64 = lo.parse().map_err(|_| "invalid anchor band")?;
    let hi: f64 = hi.parse().map_err(|_| "invalid anchor band")?;
    read_boards(&path, placed, lo, hi, false)
}

pub(crate) fn human_finals(path: &str, lo: f64, hi: f64) -> Result<Vec<(Side, usize)>, String> {
    read_boards(path, true, lo, hi, true)
}

fn read_boards(
    path: &str,
    placed: bool,
    lo: f64,
    hi: f64,
    public: bool,
) -> Result<Vec<(Side, usize)>, String> {
    let rows: Vec<Value> =
        serde_json::from_slice(&std::fs::read(path).map_err(|e| format!("{path}: {e}"))?)
            .map_err(|e| e.to_string())?;
    let key = |units: &[Value]| {
        let mut names = units
            .iter()
            .map(|u| {
                let mut items: Vec<_> = u["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                items.sort();
                format!("{}/{}", u["name"].as_str().unwrap_or(""), items.join(","))
            })
            .collect::<Vec<_>>();
        names.sort();
        names.join(";")
    };
    let excluded: HashSet<_> = rows
        .iter()
        .filter(|r| r["elo"].as_f64().unwrap_or(0.) >= 1450.)
        .filter_map(|r| r["units"].as_array())
        .map(|u| key(u))
        .collect();
    let mut seen = HashSet::new();
    let mut out = vec![];
    for row in &rows {
        let elo = row["elo"].as_f64().unwrap_or(0.);
        let place = row["place"]
            .as_u64()
            .or(row["placement"].as_u64())
            .unwrap_or(0) as usize;
        if elo < lo
            || (if public {
                elo > hi || place > 8
            } else {
                elo >= hi
            })
            || placed && place == 0
        {
            continue;
        }
        let Some(raw) = row["units"].as_array() else {
            continue;
        };
        if !(5..=10).contains(&raw.len())
            || raw.iter().any(|u| {
                u["name"].as_str().and_then(Pkm::parse).is_none()
                    || u["items"].as_array().is_none_or(|v| {
                        v.iter().any(|i| i.as_str().and_then(Item::parse).is_none())
                    })
            })
        {
            continue;
        }
        if !placed {
            let k = key(raw);
            if excluded.contains(&k) || !seen.insert(k) {
                continue;
            }
        }
        let mut mons = raw
            .iter()
            .map(|u| {
                (
                    u,
                    &data().units[&Pkm::parse(u["name"].as_str().unwrap()).unwrap()],
                )
            })
            .collect::<Vec<_>>();
        mons.sort_by(|a, b| b.1.max_hp.total_cmp(&a.1.max_hp));
        let mut count = [0usize; 4];
        let units=mons.into_iter().enumerate().map(|(i,(u,model))|{
            let row=if model.range<=1.{3}else{1};let offset=count[row];count[row]+=1;
            json!({"id":i.to_string(),"name":u["name"],"items":u["items"],"stars":model.stars,"x":([3,4,2,5,1,6,0,7][offset%8]),"y":if offset<8{row}else{2}})
        }).collect::<Vec<_>>();
        let name = if public {
            format!("Public final {}", out.len())
        } else {
            format!(
                "{} {}",
                if placed {
                    "Placed lineup"
                } else {
                    "Training anchor"
                },
                out.len() + 1
            )
        };
        out.push((
            serde_json::from_value(
                json!({"name":name,"elo":elo,"units":units,"items":[],"level":units.len()}),
            )
            .map_err(|e| e.to_string())?,
            place,
        ));
    }
    if !placed && out.len() < 2 {
        return Err("Need two distinct lineups in the requested band".into());
    }
    Ok(out)
}
pub(super) fn offset(seed: i64, n: u32) -> usize {
    (seed as i32).wrapping_mul(17).wrapping_add((n * 31) as i32) as u32 as usize
}
pub(super) struct Trial {
    pub swing: f64,
    pub win: bool,
    pub draw: bool,
    pub remaining: usize,
}
pub(super) fn fight(
    mine: &Side,
    theirs: &Side,
    stage: u32,
    seed: i32,
    red: bool,
    rule: Option<SpecialGameRule>,
) -> Option<Trial> {
    let case = FightCase {
        id: "anchor".into(),
        stage: stage as f64,
        seed: seed as f64,
        blue: if red { theirs } else { mine }.clone(),
        red: if red { mine } else { theirs }.clone(),
        pve: None,
        ghost: None,
        rule: rule.map(|r| r.as_str().into()),
        tick_ms: None,
    };
    let t = value_fight(&case, red);
    if !t.unsupported.is_empty() {
        return None;
    }
    let win = t.winner == if red { "red" } else { "blue" };
    let draw = t.winner == "draw";
    let remaining = t.remaining[usize::from(!red)];
    Some(Trial {
        win,
        draw,
        remaining,
        swing: if win {
            t.round_damage[usize::from(red)]
        } else if draw {
            -((stage as f64) / 2.).ceil()
        } else {
            -t.round_damage[usize::from(!red)]
        },
    })
}
pub(super) fn bare(s: &Side) -> Side {
    let mut s = s.clone();
    for u in &mut s.units {
        u.items.clear()
    }
    s
}
pub(super) fn transfer(target: &Side, donor: &Side) -> Side {
    let mut s = target.clone();
    let mut sets = donor
        .units
        .iter()
        .filter(|u| u.y > 0.)
        .map(|u| &u.items)
        .collect::<Vec<_>>();
    sets.sort_by_key(|v| std::cmp::Reverse(v.len()));
    let mut indices = s
        .units
        .iter()
        .enumerate()
        .filter(|(_, u)| u.y > 0.)
        .map(|(i, _)| i)
        .collect::<Vec<_>>();
    indices.sort_by_key(|&i| std::cmp::Reverse(s.units[i].items.len()));
    for (i, n) in indices.into_iter().enumerate() {
        s.units[n].items = sets.get(i).map_or_else(Vec::new, |a| (*a).clone());
    }
    s
}
pub(super) fn clean(s: &Side) -> Side {
    let mut s = s.clone();
    for u in &mut s.units {
        u.skill = None;
        u.types = None;
        u.passive = None;
        u.stats = None;
        u.values = None;
        u.dishes = None;
    }
    s
}
fn evolved(s: &Side) -> Side {
    let mut s = s.clone();
    for u in s.units.iter_mut().filter(|u| u.y > 0.) {
        let mut name = Pkm::parse(&u.name).unwrap();
        for _ in 0..3 {
            let n = data().units[&name].evolution;
            if n == Pkm::DEFAULT {
                break;
            }
            name = n;
        }
        u.name = name.as_str().into();
        u.stars = Some(data().units[&name].stars);
    }
    s
}
fn score(
    pool: &[(Side, usize)],
    mine: &Side,
    stage: u32,
    seed: i64,
    rule: Option<SpecialGameRule>,
    sample: usize,
    variant: &str,
    share: f64,
) -> Value {
    let start = offset(seed, stage);
    let stride = 1 + (start >> 8) % (pool.len() - 1);
    let mut score = 0.;
    let mut wins = 0;
    let mut fights = 0;
    for i in 0..sample {
        let a = &pool[(start + i * stride) % pool.len()].0;
        let (mine, a) = match variant {
            "rebuiltBaseline" => (clean(mine), a.clone()),
            "humanBoardWithoutItems" => (mine.clone(), bare(a)),
            "bothWithoutItems" => (bare(&clean(mine)), bare(a)),
            "craftUnitsWithHumanItems" => (transfer(&clean(mine), a), a.clone()),
            "humanUnitsWithCraftItems" => (mine.clone(), transfer(a, mine)),
            "humanBoardCappedToCraftSize" => {
                let mut a = a.clone();
                a.units
                    .truncate(mine.units.iter().filter(|u| u.y > 0.).count());
                a.level = Some(a.units.len() as f64);
                (mine.clone(), a)
            }
            "craftFullyEvolved" => (evolved(&clean(mine)), a.clone()),
            "craftFullyEvolvedBothWithoutItems" => (bare(&evolved(&clean(mine))), bare(a)),
            "graded" => {
                let mut a = a.clone();
                for u in &mut a.units {
                    u.items
                        .truncate((u.items.len() as f64 * share).round() as usize)
                }
                (mine.clone(), a)
            }
            _ => (mine.clone(), a.clone()),
        };
        if let Some(result) = fight(
            &mine,
            &a,
            stage,
            seed as i32 ^ (stage * 797 + i as u32 * 1337) as i32,
            i == 1,
            rule,
        ) {
            fights += 1;
            wins += usize::from(result.win);
            score += if result.win {
                1.
            } else if result.draw {
                0.5
            } else {
                (1. - (result.remaining as f64 / a.units.len().max(1) as f64).min(1.)) * 0.4
            };
        }
    }
    let mut v = json!({});
    if !variant.is_empty() && variant != "graded" {
        v["variant"] = json!(variant);
    }
    v["score"] = json!(if fights > 0 {
        score / fights as f64
    } else {
        0.
    });
    v["wins"] = json!(wins);
    v["fights"] = json!(fights);
    v
}
pub(super) struct Anchors {
    pool: Vec<(Side, usize)>,
    scores: [Option<[f64; 8]>; 3],
    boards: Vec<Value>,
    placed: Vec<(Side, usize)>,
    finals: [Option<(u32, Side)>; 8],
}
impl Anchors {
    pub fn load(o: &Options) -> Result<Option<Self>, String> {
        if !o.anchor_training && !o.anchor_boards && !o.final_brackets {
            return Ok(None);
        }
        Ok(Some(Self {
            pool: if o.anchor_boards || o.anchor_training {
                records(false)?
            } else {
                vec![]
            },
            scores: [None; 3],
            boards: vec![],
            placed: if o.final_brackets {
                records(true)?
            } else {
                vec![]
            },
            finals: Default::default(),
        }))
    }
    pub fn capture(&mut self, g: &mut Game, seed: i64, ids: &Seats, o: &Options) {
        let stage = g.state.stage_level as u32;
        if o.final_brackets {
            for s in 0..8 {
                if g.state.players[s].alive
                    && !self.finals[s].as_ref().is_some_and(|r| r.0 == stage)
                {
                    self.finals[s] = Some((stage, capture_side(g, s)));
                }
            }
        }
        let Some(i) = STAGES.iter().position(|n| *n == stage) else {
            return;
        };
        if self.scores[i].is_some() {
            return;
        }
        self.sample(g, i, seed, ids, o, true);
    }
    fn sample(
        &mut self,
        g: &mut Game,
        i: usize,
        seed: i64,
        ids: &Seats,
        o: &Options,
        capture: bool,
    ) {
        let stage = STAGES[i];
        let rule = g.state.special_game_rule;
        let mut scores = [0.; 8];
        for (s, (id, _)) in ids.iter().enumerate() {
            if !g.state.players[s].alive {
                continue;
            }
            let side = capture_side(g, s);
            if o.anchor_training {
                scores[s] = score(&self.pool, &side, stage, seed, rule, 2, "", 1.)["score"]
                    .as_f64()
                    .unwrap();
            }
            if capture && o.anchor_boards {
                let field = side.units.iter().filter(|u| u.y > 0.).collect::<Vec<_>>();
                let mut row = super::metrics::board(g, s, id);
                for key in ["seat", "countedField", "capacity"] {
                    row.as_object_mut().unwrap().shift_remove(key);
                }
                row["stage"] = json!(stage);
                row["score"] =
                    json!(
                        (0..3)
                            .map(|n| score(
                                &self.pool,
                                &side,
                                stage,
                                seed + n * 7919,
                                rule,
                                2,
                                "",
                                1.
                            )["score"]
                                .as_f64()
                                .unwrap()
                                / 3.)
                            .sum::<f64>()
                    );
                row["maxItems"] = json!(field.iter().map(|u| u.items.len()).max().unwrap_or(0));
                row["threeItemUnits"] = json!(field.iter().filter(|u| u.items.len() >= 3).count());
                row["unitsWithItems"] = json!(field.iter().filter(|u| !u.items.is_empty()).count());
                if o.ablation {
                    row["profile"] = super::stage::side_profile(g, &side);
                }
                if o.graded && stage >= 24 {
                    row["graded"] = json!([0., 1. / 3., 2. / 3., 1.].map(|share| score(
                        &self.pool, &side, stage, seed, rule, 3, "graded", share
                    )));
                    row["profile"] = super::stage::side_profile(g, &side);
                }
                if o.ablation && stage >= 24 {
                    row["ablation"] = json!(
                        [
                            "asPlayed",
                            "rebuiltBaseline",
                            "humanBoardWithoutItems",
                            "bothWithoutItems",
                            "craftUnitsWithHumanItems",
                            "humanUnitsWithCraftItems",
                            "humanBoardCappedToCraftSize",
                            "craftFullyEvolved",
                            "craftFullyEvolvedBothWithoutItems"
                        ]
                        .map(|v| score(&self.pool, &side, stage, seed, rule, 3, v, 1.))
                    );
                }
                self.boards.push(row);
            }
        }
        self.scores[i] = Some(scores);
    }
    pub fn finish(
        mut self,
        g: &mut Game,
        seed: i64,
        ids: &Seats,
        o: &Options,
        r: &mut super::schedule::MatchResult,
    ) {
        if o.anchor_boards {
            r.before_order
                .insert("anchorBoards".into(), json!(self.boards));
        }
        if o.ablation {
            r.before_order.insert(
                "anchorProfiles".into(),
                json!(
                    self.pool
                        .iter()
                        .map(|(s, _)| super::stage::side_profile(g, s))
                        .collect::<Vec<_>>()
                ),
            );
        }
        if o.final_brackets {
            let bracket = |n| {
                if n == 1 {
                    "first"
                } else if n <= 4 {
                    "second-to-fourth"
                } else {
                    "fifth-to-eighth"
                }
            };
            let mut rows = vec![];
            for (s, info) in self.finals.iter().enumerate() {
                let Some((stage, mine)) = info else { continue };
                let place = g.state.players[s].rank as usize;
                let pool = self
                    .placed
                    .iter()
                    .filter(|(_, p)| bracket(*p) == bracket(place))
                    .collect::<Vec<_>>();
                let start = offset(seed, place as u32);
                let (mut fights, mut wins, mut none) = (0, 0, 0);
                for i in 0..4.min(pool.len()) {
                    let a = &pool[(start + i) % pool.len()].0;
                    let seed = seed as i32 ^ (*stage * 797 + i as u32 * 1337) as i32;
                    if let (Some(full), Some(stripped)) = (
                        fight(mine, a, *stage, seed, i % 2 == 1, g.state.special_game_rule),
                        fight(
                            mine,
                            &bare(a),
                            *stage,
                            seed,
                            i % 2 == 1,
                            g.state.special_game_rule,
                        ),
                    ) {
                        fights += 1;
                        wins += usize::from(full.win);
                        none += usize::from(stripped.win);
                    }
                }
                rows.push(json!({"policy":ids[s].0,"place":place,"stage":stage,"bracket":bracket(place),"fights":fights,"wins":wins,"winsWithoutItems":none,"profile":super::stage::side_profile(g,mine),"items":mine.units.iter().filter(|u|u.y>0.).map(|u|u.items.len()).sum::<usize>()}));
            }
            r.extras.insert("finalBracket".into(), json!(rows));
        }
        if o.anchor_training {
            for i in 0..3 {
                if self.scores[i].is_none() {
                    self.sample(g, i, seed, ids, o, false);
                }
            }
            r.extras.insert("anchorScores".into(),json!((0..8).map(|s|json!({"policy":ids[s].0,"score":(0..3).map(|i|(i+1) as f64*self.scores[i].unwrap()[s]).sum::<f64>()/6.})).collect::<Vec<_>>()));
        }
    }
}
