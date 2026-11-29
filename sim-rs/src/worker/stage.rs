//! Stage-matched evaluation on real ranked replay boards.
use crate::{
    enums::{Item, Pkm},
    game::{
        Game, Seat,
        pokemon::factory::{self, Custom},
    },
    models::{player::Side, synergies::compute_synergies},
    policy::capture_side,
    trace::{FightCase, value_fight},
};
use serde_json::{Value, json};
use std::collections::HashMap;
pub(super) struct StageLineups {
    pool: HashMap<u32, Vec<Side>>,
    seen: std::collections::HashSet<u32>,
    rows: Vec<Value>,
}
impl StageLineups {
    pub fn load() -> Result<Self, String> {
        let path = std::env::var_os("PAC_STAGE_LINEUPS")
            .ok_or("--stage-matched requires PAC_STAGE_LINEUPS")?;
        let records: Vec<Value> =
            serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        let mut pool = HashMap::<u32, Vec<Side>>::new();
        for record in records {
            let stage = record["stage"]
                .as_u64()
                .ok_or("replay board missing stage")? as u32;
            let units = record["units"]
                .as_array()
                .ok_or("replay board missing units")?;
            if units.iter().any(|u| {
                u["name"].as_str().and_then(Pkm::parse).is_none()
                    || u["items"].as_array().is_none_or(|items| {
                        items
                            .iter()
                            .any(|i| i.as_str().and_then(Item::parse).is_none())
                    })
            }) {
                continue;
            }
            let units = units
                .iter()
                .enumerate()
                .map(|(i, u)| {
                    let mut x = json!({"id":i.to_string()});
                    x.as_object_mut()
                        .unwrap()
                        .extend(u.as_object().unwrap().clone());
                    x
                })
                .collect::<Vec<_>>();
            let side=serde_json::from_value(json!({"name":"Replay board","elo":record["elo"],"units":units,"items":[],"level":units.len()})).map_err(|e|e.to_string())?;
            pool.entry(stage).or_default().push(side);
        }
        Ok(Self {
            pool,
            seen: Default::default(),
            rows: vec![],
        })
    }
    pub fn capture(
        &mut self,
        g: &mut Game,
        seed: i64,
        ids: &[(&str, &crate::policy::Policy); 8],
        opt: &super::metrics::Options,
    ) {
        let stage = g.state.stage_level as u32;
        if opt.matched_stages != 0 && (stage >= 64 || opt.matched_stages & (1 << stage) == 0) {
            return;
        }
        if !self.seen.insert(stage) {
            return;
        }
        let Some(pool) = self.pool.get(&stage) else {
            return;
        };
        let start = (seed as i32)
            .wrapping_mul(17)
            .wrapping_add((stage * 31) as i32) as u32 as usize;
        for (s, (id, _)) in ids.iter().enumerate() {
            if !g.state.players[s].alive {
                continue;
            }
            let mine = capture_side(g, s);
            let mut row = json!({"policy":id,"stage":stage,"life":g.world.players[s].life});
            if stage == 22 {
                row["profile"] = profile(g, s);
            }
            // The early game a trait choice is made from: what the seat owns, its economy and its shop.
            if stage == 10 {
                row["seat"] = json!(s);
                row["early"] = early(g, s);
            }
            let mut wins = 0;
            let mut draws = 0;
            let fights = pool.len().min(4);
            for i in 0..fights {
                let red = i % 2 == 1;
                let opponent = &pool[(start + i * 5) % pool.len()];
                let case = FightCase {
                    id: "stage-lineup".into(),
                    stage: stage as f64,
                    seed: ((seed as i32) ^ (stage * 797 + i as u32 * 1337) as i32) as f64,
                    blue: if red { opponent } else { &mine }.clone(),
                    red: if red { &mine } else { opponent }.clone(),
                    pve: None,
                    ghost: None,
                    rule: g.state.special_game_rule.map(|r| r.as_str().into()),
                    tick_ms: None,
                };
                let out = value_fight(&case, red);
                wins += usize::from(out.winner == if red { "red" } else { "blue" });
                draws += usize::from(out.winner == "draw");
            }
            row["fights"] = json!(fights);
            row["wins"] = json!(wins);
            row["draws"] = json!(draws);
            super::studies::capture(g, &mut row, pool, &mine, stage, seed, opt);
            self.rows.push(row);
        }
    }
    /// Finishing place of each seat that has an early-game record, for fitting a trait choice.
    pub fn place(&mut self, g: &Game) {
        for row in &mut self.rows {
            if let Some(s) = row["seat"].as_u64() {
                row["place"] = json!(g.state.players[s as usize].rank);
            }
        }
    }
    pub fn finish(&mut self) -> Value {
        Value::Array(std::mem::take(&mut self.rows))
    }
}
fn profile(g: &mut Game, s: Seat) -> Value {
    let side = capture_side(g, s);
    side_profile(g, &side)
}
pub(super) fn side_profile(g: &mut Game, side: &Side) -> Value {
    let mut stars = [0; 3];
    let mut rarity = json!({});
    let mut finished = 0;
    let mut mons = vec![];
    for unit in side.units.iter().filter(|u| u.y > 0.) {
        let items = unit.items.iter().filter_map(|i| Item::parse(i));
        let name = Pkm::parse(&unit.name).unwrap();
        let id = factory::create_pokemon_from_name(g, name, Custom::None);
        let u = &mut g.world[id];
        stars[u.stars.clamp(1., 3.) as usize - 1] += 1;
        let key = u.rarity.as_str();
        rarity[key] = json!(rarity[key].as_u64().unwrap_or(0) + 1);
        finished += usize::from(u.evolution == Pkm::DEFAULT && u.evolutions.is_empty());
        u.position_y = 1;
        for i in items {
            u.items.add(i);
        }
        mons.push(id);
    }
    let syn = compute_synergies(&mut g.world, &mons, &[]);
    let mut tiers = 0;
    let mut deep = 0;
    for (s, n) in syn.entries() {
        let d = crate::data::data()
            .synergy_thresholds
            .get(&s)
            .map_or(0, |v| v.iter().filter(|t| **t <= n).count());
        tiers += d;
        deep += usize::from(d >= 3);
    }
    json!({"units":mons.len(),"oneStar":stars[0],"twoStar":stars[1],"threeStar":stars[2],"finished":finished,"tiers":tiers,"deepTraits":deep,"rarity":rarity})
}

fn early(g: &mut Game, s: Seat) -> Value {
    let p = &g.world.players[s];
    let mut families = std::collections::HashSet::new();
    let mut traits = serde_json::Map::new();
    let mut units = 0;
    let mut items = 0;
    let ids: Vec<_> = p.board.keys().into_iter().collect();
    for id in ids {
        let u = &g.world[id];
        items += u.items.len();
        units += 1;
        if !families.insert(u.name) {
            continue;
        }
        for t in u.types.values() {
            let n = traits.get(t.as_str()).and_then(Value::as_u64).unwrap_or(0);
            traits.insert(t.as_str().into(), json!(n + 1));
        }
    }
    let shop: Vec<_> = g.state.players[s].shop.iter().map(|n| n.as_str()).collect();
    json!({"traits":traits,"units":units,"items":items + p.items.len(),"gold":p.money,"level":p.level,"life":p.life,"shop":shop})
}
