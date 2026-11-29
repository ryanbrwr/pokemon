//! Real-room spending interventions, matched future branches and labeled value-state capture.
use super::{
    lobby::Hooks,
    schedule::MatchResult,
    value::{ValueModel, value_state},
};
use crate::{
    game::{Game, Seat, enums::PkmProposition},
    js::{PolicyRandom, Rng},
    policy::{SpendingBook, SpendingIntent, SpendingState, spending_state},
    training::js_json,
};
use serde_json::{Value, json};
use std::path::Path;
pub const INTENTS: [SpendingIntent; 4] = [
    SpendingIntent::Craft,
    SpendingIntent::Bank,
    SpendingIntent::Level,
    SpendingIntent::Roll,
];
pub fn name(intent: SpendingIntent) -> &'static str {
    match intent {
        SpendingIntent::Craft => "craft",
        SpendingIntent::Bank => "bank",
        SpendingIntent::Level => "level",
        SpendingIntent::Roll => "roll",
    }
}
pub enum Book {
    Linear(SpendingBook),
    Value(ValueModel),
}
impl Book {
    pub fn read(path: &Path) -> Result<(Self, Value), String> {
        let mut v: Value = serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        if v["version"] == 2 {
            v.as_object_mut().unwrap().shift_remove("fixtures");
            Ok((Self::Value(ValueModel::read(path)?), v))
        } else {
            Ok((Self::Linear(SpendingBook::read(path)?), v))
        }
    }
}
pub struct Branch {
    pub stage: u32,
    pub seat: Seat,
    pub find_level: bool,
    pub future: i32,
    pub intent: SpendingIntent,
}
pub struct Spending<'a> {
    pub branch: Option<Branch>,
    pub capture: Option<f64>,
    pub book: Option<&'a Book>,
    pub remaining: [Option<usize>; 8],
    pub seed: i32,
    root: Option<Value>,
    records: Vec<(Seat, Value)>,
    decisions: usize,
    changed: usize,
    gain: f64,
    choices: [usize; 4],
}
impl<'a> Spending<'a> {
    pub fn new(seed: i64) -> Self {
        Self {
            branch: None,
            capture: None,
            book: None,
            remaining: [None; 8],
            seed: seed as i32 ^ 0x2c1b3c6d,
            root: None,
            records: vec![],
            decisions: 0,
            changed: 0,
            gain: 0.,
            choices: [0; 4],
        }
    }
}
fn state_json(s: &SpendingState) -> Value {
    json!({"features":s.features,"canLevel":s.can_level,"canRoll":s.can_roll,"eligible":s.eligible})
}
fn signature(g: &Game, s: Seat, state: &SpendingState) -> Result<String, String> {
    let p = &g.world.players[s];
    let ps = &g.state.players[s];
    let combatant = |id| {
        let u: &crate::models::pokemon::Pokemon = &g.world[id];
        json!([
            u.name.as_str(),
            u.position_x,
            u.position_y,
            u.stars,
            u.max_hp,
            u.skill.as_str(),
            u.items
                .values()
                .iter()
                .map(|i| i.as_str())
                .collect::<Vec<_>>()
        ])
    };
    let public: Vec<_> = (0..g.seats())
        .map(|s| {
            let p = &g.world.players[s];
            json!([
                p.life,
                p.level,
                p.board
                    .keys()
                    .into_iter()
                    .filter(|&id| g.world[id].position_y > 0)
                    .map(combatant)
                    .collect::<Vec<_>>()
            ])
        })
        .collect();
    let choices: Vec<_> = ps
        .choices
        .iter()
        .map(|c| {
            json!([
                c.kind.as_str(),
                c.pokemons
                    .iter()
                    .map(|n| match n {
                        PkmProposition::Pkm(n) => n.as_str(),
                        PkmProposition::Duo(n) => n,
                    })
                    .collect::<Vec<_>>(),
                c.items.iter().map(|i| i.as_str()).collect::<Vec<_>>()
            ])
        })
        .collect();
    let encoded = js_json(
        &json!([
            state_json(state),
            g.state.stage_level,
            p.money,
            p.experience,
            ps.shop.iter().map(|n| n.as_str()).collect::<Vec<_>>(),
            p.items.iter().map(|i| i.as_str()).collect::<Vec<_>>(),
            choices,
            p.board
                .keys()
                .into_iter()
                .map(combatant)
                .collect::<Vec<_>>(),
            public
        ]),
        false,
    )?;
    String::from_utf8(encoded).map_err(|e| e.to_string())
}
impl Hooks for Spending<'_> {
    fn spending(&mut self, g: &mut Game, s: Seat) -> Result<SpendingIntent, String> {
        let stage = g.state.stage_level as u32;
        if let Some(b) = &self.branch
            && s == b.seat
            && self.root.is_none()
            && (stage == b.stage || b.find_level && stage >= b.stage)
        {
            let state = spending_state(g, s);
            if b.find_level && !(state.eligible && state.can_level) {
                return Ok(SpendingIntent::Craft);
            }
            let mut root = state_json(&state);
            root["signature"] = json!(signature(g, s, &state)?);
            root["stage"] = json!(stage);
            self.root = Some(root);
            g.world
                .rng
                .swap_policy_random(Some(Box::new(PolicyRandom::Seed { state: b.future })));
            return Ok(b.intent);
        }
        if let (Some(book), Some(remaining)) = (self.book, &mut self.remaining[s]) {
            let state = spending_state(g, s);
            let mut intent = SpendingIntent::Craft;
            if *remaining > 0 {
                match book {
                    Book::Linear(book) => intent = book.choose(&state),
                    Book::Value(book) => {
                        let (i, gain) = book.choose(g, s, &state)?;
                        intent = i;
                        if state.eligible {
                            self.decisions += 1;
                            self.changed += usize::from(intent != SpendingIntent::Craft);
                            self.gain += gain;
                        }
                    }
                }
            }
            if intent != SpendingIntent::Craft {
                *remaining -= 1;
            }
            if state.eligible {
                self.choices[intent as usize] += 1;
            }
            return Ok(intent);
        }
        if let Some(explore) = self.capture {
            let state = spending_state(g, s);
            let options: Vec<_> = INTENTS[1..]
                .iter()
                .copied()
                .filter(|i| {
                    *i == SpendingIntent::Bank
                        || *i == SpendingIntent::Level && state.can_level
                        || *i == SpendingIntent::Roll && state.can_roll
                })
                .collect();
            let salt = g.world.players[s]
                .id
                .encode_utf16()
                .fold(stage as i32, |x, c| {
                    (x ^ i32::from(c)).wrapping_mul(16777619)
                });
            let mut random = Rng::new(self.seed ^ salt);
            let explore = state.eligible && random.next() < explore;
            let intent = if explore {
                options[(random.next() * options.len() as f64).floor() as usize]
            } else {
                SpendingIntent::Craft
            };
            self.records.push((s,json!({"stage":stage,"a":intent as usize,"x":usize::from(explore),"n":options.len(),"e":usize::from(state.eligible),"f":value_state(g,s,&state)})));
            return Ok(intent);
        }
        Ok(SpendingIntent::Craft)
    }
    fn finish(&mut self, g: &Game, result: &mut MatchResult) -> Result<(), String> {
        if let (Some(root), Some(b)) = (self.root.take(), &self.branch) {
            result.before_order.insert(
                "spending".into(),
                json!({"root":root,"place":g.state.players[b.seat].rank}),
            );
        }
        if self.capture.is_some() {
            let records = self
                .records
                .drain(..)
                .map(|(s, mut r)| {
                    r["place"] = json!(g.state.players[s].rank);
                    r
                })
                .collect::<Vec<_>>();
            result
                .before_order
                .insert("valueStates".into(), json!(records));
        }
        if self.book.is_some() {
            result.before_order.insert(
                "valueGain".into(),
                json!({"decisions":self.decisions,"changed":self.changed,"gain":self.gain}),
            );
            let mut choices = json!({});
            for (i, n) in INTENTS.into_iter().zip(self.choices) {
                choices[name(i)] = json!(n);
            }
            result
                .before_order
                .insert("spendingChoices".into(), choices);
        }
        Ok(())
    }
}

pub struct Search {
    policy: std::path::PathBuf,
    seed: i64,
    count: usize,
    futures: usize,
    offset: usize,
    workers: usize,
    output: std::path::PathBuf,
    input: Option<std::path::PathBuf>,
    find_level: bool,
}
impl Search {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut c = Self {
            policy: Default::default(),
            seed: 9475031,
            count: 12,
            futures: 4,
            offset: 0,
            workers: 12,
            output: ".full-build/spending-search".into(),
            input: None,
            find_level: false,
        };
        for a in args {
            let (k, v) = a.split_once('=').unwrap_or((a, ""));
            match k {
                "--spending-search" => c.policy = v.into(),
                "--seed" => c.seed = v.parse().map_err(|_| "invalid search seed")?,
                "--roots" => c.count = v.parse().map_err(|_| "invalid roots")?,
                "--futures" => c.futures = v.parse().map_err(|_| "invalid futures")?,
                "--future-offset" => c.offset = v.parse().map_err(|_| "invalid future offset")?,
                "--workers" => c.workers = v.parse().map_err(|_| "invalid search workers")?,
                "--output" => c.output = v.into(),
                "--search-roots-input" => c.input = Some(v.into()),
                "--search-fieldable-level" if v.is_empty() => c.find_level = true,
                _ => return Err(format!("invalid spending search argument {a}")),
            }
        }
        if c.policy.as_os_str().is_empty()
            || !(1..=128).contains(&c.count)
            || !(2..=32).contains(&c.futures)
            || !(1..=24).contains(&c.workers)
            || c.offset > 1000
            || c.find_level && c.input.is_some()
        {
            return Err("invalid spending search size".into());
        }
        Ok(c)
    }
}
#[derive(Clone, serde::Deserialize)]
struct Position {
    seed: i64,
    seat: usize,
    stage: u32,
    alternative: Option<SpendingIntent>,
}
pub fn search(c: Search) -> Result<Value, String> {
    use super::{actors::Actors, lobby, schedule::parallel, validation};
    let (policy, _) = validation::entrant(&c.policy, "craft")?;
    let stages: Vec<u32> = [13, 15, 16, 18, 21, 22, 23, 24, 25, 26]
        .into_iter()
        .filter(|n| {
            crate::game::data::game_data()
                .pve_stages
                .get(n.to_string())
                .is_none()
        })
        .collect();
    let positions: Vec<Position> = if let Some(path) = c.input {
        serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?
    } else {
        (0..c.count)
            .map(|i| {
                let seed = c.seed + i as i64;
                let mut r = Rng::new(seed as i32 ^ 0x77d6);
                Position {
                    seed,
                    seat: (r.next() * 8.) as usize,
                    stage: if c.find_level {
                        12
                    } else {
                        stages[(r.next() * stages.len() as f64) as usize]
                    },
                    alternative: None,
                }
            })
            .collect()
    };
    if positions.is_empty()
        || positions.len() > 128
        || positions.iter().any(|p| {
            p.seat >= 8
                || !(12..=28).contains(&p.stage)
                || p.alternative == Some(SpendingIntent::Craft)
        })
    {
        return Err("invalid spending search roots".into());
    }
    let cfg = validation::config()?;
    let run = |cfg: &mut crate::game::driver::GameConfig,
               p: &Position,
               stage: u32,
               intent: SpendingIntent,
               sample: usize,
               find_level: bool| {
        let future = (p.seed as i32)
            .wrapping_mul(0x57a678ff)
            .wrapping_add(((sample + c.offset + 1) as i32).wrapping_mul(0x576987f1));
        let mut hook = Spending::new(p.seed);
        hook.branch = Some(Branch {
            stage,
            seat: p.seat,
            find_level,
            future,
            intent,
        });
        lobby::run_with_hooks(
            cfg,
            p.seed,
            [("craft", &policy); 8],
            &mut Actors::default(),
            &mut hook,
        )
    };
    let discoveries = parallel(positions.len(), c.workers, &cfg, |i, cfg| {
        run(
            cfg,
            &positions[i],
            positions[i].stage,
            SpendingIntent::Craft,
            0,
            c.find_level,
        )
    })?;
    let mut roots = vec![];
    for (p, r) in positions.iter().zip(discoveries) {
        let Some(found) = r.before_order.get("spending") else {
            continue;
        };
        if found["root"]["eligible"] != true {
            continue;
        }
        let mut out = json!({"seed":p.seed,"seat":p.seat,"stage":found["root"]["stage"]});
        if let Some(a) = p.alternative {
            out["alternative"] = json!(name(a));
        }
        out["ranks"] = json!({"craft":[found["place"].clone()]});
        roots.push((p, found["root"].clone(), out));
    }
    let mut jobs = vec![];
    for (i, (p, root, _)) in roots.iter().enumerate() {
        for intent in INTENTS {
            if p.alternative
                .is_some_and(|a| intent != SpendingIntent::Craft && a != intent)
                || intent == SpendingIntent::Level && root["canLevel"] != true
                || intent == SpendingIntent::Roll && root["canRoll"] != true
            {
                continue;
            }
            for sample in 0..c.futures {
                if sample > 0 || intent != SpendingIntent::Craft {
                    jobs.push((i, intent, sample));
                }
            }
        }
    }
    let branches = parallel(jobs.len(), c.workers, &cfg, |n, cfg| {
        let (i, intent, sample) = jobs[n];
        let (p, root, _) = &roots[i];
        run(
            cfg,
            p,
            root["stage"].as_u64().unwrap() as u32,
            intent,
            sample,
            false,
        )
    })?;
    for ((i, intent, _), r) in jobs.iter().zip(branches) {
        let (p, root, out) = &mut roots[*i];
        let found = r
            .before_order
            .get("spending")
            .ok_or("spending root missing")?;
        if found["root"]["signature"] != root["signature"] {
            return Err(format!("spending replay diverged at {}", p.seed));
        }
        let v = out["ranks"]
            .as_object_mut()
            .unwrap()
            .entry(name(*intent))
            .or_insert(json!([]));
        v.as_array_mut().unwrap().push(found["place"].clone());
    }
    let rows = roots
        .into_iter()
        .map(|(_, root, mut out)| {
            out["features"] = root["features"].clone();
            out
        })
        .collect::<Vec<_>>();
    let result = json!({"version":1,"positions":positions.len(),"requestedFutures":c.futures,"futureOffset":c.offset,"games":jobs.len()+positions.len(),"roots":rows});
    std::fs::create_dir_all(&c.output).map_err(|e| e.to_string())?;
    crate::training::write_checkpoint(&c.output.join("spending-search.json"), &result)?;
    Ok(result)
}
