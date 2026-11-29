//! Scripted oracle resources and early combat-greedy purchases/fielding.
use super::anchors::fight;
use crate::{
    enums::*,
    game::{
        Game, Seat,
        commands::{Command, dispatch},
        data::game_data,
        pokemon, room, shop, utils,
    },
    js::Rng,
    models::player::{Side, Unit},
    policy::capture_side,
};
use serde_json::{Value, json};
#[derive(Clone, Copy)]
pub struct Config {
    gold: u32,
    xp: u32,
    rolls: u32,
    from: u32,
    through: u32,
    life: u32,
    items: u32,
    level_stage: u32,
    greedy: u32,
    buy: bool,
    field: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            gold: 0,
            xp: 0,
            rolls: 0,
            from: 0,
            through: 60,
            life: 0,
            items: 0,
            level_stage: 0,
            greedy: 0,
            buy: true,
            field: true,
        }
    }
}
impl Config {
    pub fn argument(&mut self, key: &str, v: &str) -> Result<bool, String> {
        if key == "--early-greedy-mode" {
            (self.buy, self.field) = match v {
                "both" => (true, true),
                "buy" => (true, false),
                "field" => (false, true),
                _ => return Err("invalid early-greedy-mode".into()),
            };
            return Ok(true);
        }
        let dest = match key {
            "--early-greedy" => &mut self.greedy,
            "--oracle-gold" => &mut self.gold,
            "--oracle-xp" => &mut self.xp,
            "--oracle-rolls" => &mut self.rolls,
            "--oracle-from" => &mut self.from,
            "--oracle-through" => &mut self.through,
            "--oracle-life" => &mut self.life,
            "--oracle-items" => &mut self.items,
            "--oracle-level-stage" => &mut self.level_stage,
            _ => return Ok(false),
        };
        *dest = v
            .parse::<u32>()
            .ok()
            .filter(|v| *v <= 60)
            .ok_or("invalid experimental grant or early-greedy stage")?;
        Ok(true)
    }
    fn grants(&self) -> bool {
        self.gold + self.xp + self.rolls + self.life + self.items + self.level_stage > 0
    }
    pub fn annotate(&self, cv: &mut Value) {
        if self.grants() {
            cv["oracle"] = json!({"gold":self.gold,"xp":self.xp,"rolls":self.rolls,"from":self.from,"through":self.through,"life":self.life,"items":self.items,"levelStage":self.level_stage});
        }
        if self.greedy > 0 {
            cv["earlyGreedy"] = json!({"through":self.greedy,"buy":self.buy,"field":self.field});
        }
    }
}
#[derive(Default)]
pub struct State {
    pub config: Config,
    pub seats: [bool; 8],
    scouts: [Option<Side>; 8],
    gave_life: [bool; 8],
    purchases: usize,
    swaps: usize,
    preparations: usize,
}
fn square(board: &Side, melee: bool) -> Option<(f64, f64)> {
    for y in if melee { [3, 2, 1] } else { [1, 2, 3] } {
        for x in [3, 4, 2, 5, 1, 6, 0, 7] {
            if !board
                .units
                .iter()
                .any(|u| u.x == x as f64 && u.y == y as f64)
            {
                return Some((x as f64, y as f64));
            }
        }
    }
    None
}
impl State {
    pub fn new(config: Config, seats: [bool; 8]) -> Self {
        Self {
            config,
            seats,
            ..Default::default()
        }
    }
    pub fn start(&mut self, g: &mut Game, active: &[Seat]) -> Result<(), String> {
        let c = self.config;
        let stage = g.state.stage_level as u32;
        if c.greedy > 0 {
            self.scouts = std::array::from_fn(|s| {
                (g.state.players[s].alive
                    && g.world.players[s]
                        .board
                        .keys()
                        .into_iter()
                        .any(|p| g.world[p].position_y > 0))
                .then(|| capture_side(g, s))
            });
        }
        if c.grants() {
            for &s in active {
                if !self.seats[s] {
                    continue;
                }
                let id = g.world.players[s].id.clone();
                let life = if self.gave_life[s] { 0 } else { c.life };
                self.gave_life[s] |= life > 0;
                let mut items = vec![];
                if [6, 12, 18].contains(&stage) {
                    let salt = (id.len() as i32 + i32::from(*id.as_bytes().last().unwrap()))
                        .wrapping_mul(0x9e3779b1u32 as i32);
                    let mut rng = Rng::new(stage as i32 ^ salt);
                    for _ in 0..c.items {
                        items.push(
                            ITEM_COMPONENTS[(rng.next() * ITEM_COMPONENTS.len() as f64) as usize]
                                .as_str(),
                        );
                    }
                }
                let apply = (c.from..=c.through).contains(&stage);
                let grant = json!({"life":life,"items":items,"level":c.level_stage==stage,"gold":if apply{c.gold}else{0},"rolls":if apply{c.rolls}else{0},"xp":if apply{c.xp}else{0}});
                crate::game::driver::apply_grant(g, &id, &grant.to_string())?;
            }
        }
        Ok(())
    }
    fn rivals(&self, g: &Game, s: Seat) -> Vec<&Side> {
        let mut others = (0..8)
            .filter(|&n| n != s && g.state.players[n].alive && self.scouts[n].is_some())
            .collect::<Vec<_>>();
        others.sort_by(|&a, &b| g.world.players[b].life.total_cmp(&g.world.players[a].life));
        others
            .into_iter()
            .take(3)
            .map(|n| self.scouts[n].as_ref().unwrap())
            .collect()
    }
    fn score(g: &Game, mine: &Side, rivals: &[&Side]) -> f64 {
        let stage = g.state.stage_level as u32;
        rivals
            .iter()
            .enumerate()
            .map(|(i, r)| {
                fight(
                    mine,
                    r,
                    stage,
                    (stage * 977 + i as u32) as i32,
                    i % 2 == 1,
                    g.state.special_game_rule,
                )
                .map_or(f64::NEG_INFINITY, |f| f.swing)
            })
            .sum::<f64>()
            / rivals.len() as f64
    }
    fn enabled(&self, g: &Game, s: Seat) -> bool {
        self.seats[s] && self.config.greedy > 0 && g.state.stage_level <= self.config.greedy as f64
    }
    pub fn buy(&mut self, g: &mut Game, s: Seat) {
        if !self.enabled(g, s) || !self.config.buy {
            return;
        }
        self.preparations += 1;
        for _ in 0..3 {
            let rivals = self.rivals(g, s);
            if rivals.is_empty() || utils::get_free_space_on_bench(g, s) < 1. {
                return;
            }
            let base = capture_side(g, s);
            let current = Self::score(g, &base, &rivals);
            let mut best = 0.5;
            let mut choice = None;
            let open = room::get_team_size(g, s)
                < utils::max_team_size(g.world.players[s].level, g.state.special_game_rule);
            for (idx, n) in g.state.players[s].shop.iter().copied().enumerate() {
                if n == Pkm::DEFAULT
                    || shop::get_buy_price(g, n, g.state.special_game_rule)
                        > g.world.players[s].money
                {
                    continue;
                }
                let targets = if open {
                    square(&base, crate::data::data().pokemon_data[&n].range <= 1.)
                        .into_iter()
                        .map(|(x, y)| (None, x, y))
                        .collect()
                } else {
                    base.units
                        .iter()
                        .enumerate()
                        .filter(|(_, u)| u.y > 0.)
                        .map(|(i, u)| (Some(i), u.x, u.y))
                        .collect::<Vec<_>>()
                };
                for (i, x, y) in targets {
                    let mut next = base.clone();
                    let recruit: Unit = serde_json::from_value(
                        json!({"id":"recruit","name":n.as_str(),"x":x,"y":y,"items":[]}),
                    )
                    .unwrap();
                    if let Some(i) = i {
                        next.units[i] = recruit;
                    } else {
                        next.units.push(recruit);
                    }
                    let gain = Self::score(g, &next, &rivals) - current;
                    if gain > best || gain == best && choice.is_none() {
                        best = gain;
                        choice = Some(idx);
                    }
                }
            }
            let Some(index) = choice else { return };
            let before = g.world.players[s].money;
            dispatch(g, Command::BuyPokemon { player: s, index });
            if g.world.players[s].money >= before {
                return;
            }
            self.purchases += 1;
        }
    }
    pub fn field(&mut self, g: &mut Game, s: Seat) {
        if !self.enabled(g, s) || !self.config.field {
            return;
        }
        self.preparations += usize::from(!self.config.buy);
        for _ in 0..3 {
            let rivals = self.rivals(g, s);
            if rivals.is_empty() {
                return;
            }
            let base = capture_side(g, s);
            let current = Self::score(g, &base, &rivals);
            let open = room::get_team_size(g, s)
                < utils::max_team_size(g.world.players[s].level, g.state.special_game_rule);
            let mut best = 0.5;
            let mut choice = None;
            let movable = |i: usize| {
                let id = g.world.players[s].board.keys()[i];
                pokemon::can_be_placed(g, id)
                    && game_data().pokemons[g.world[id].name.as_str()].can_be_benched
                    && pokemon::does_count_for_team_size(g, id)
            };
            for (i, u) in base
                .units
                .iter()
                .enumerate()
                .filter(|(i, u)| u.y == 0. && movable(*i))
            {
                let targets = if open {
                    square(
                        &base,
                        u.stats
                            .as_ref()
                            .and_then(|s| s["range"].as_f64())
                            .unwrap_or(1.)
                            <= 1.,
                    )
                    .into_iter()
                    .map(|(x, y)| (None, x, y))
                    .collect()
                } else {
                    base.units
                        .iter()
                        .enumerate()
                        .filter(|(j, v)| v.y > 0. && movable(*j))
                        .map(|(j, v)| (Some(j), v.x, v.y))
                        .collect::<Vec<_>>()
                };
                for (j, x, y) in targets {
                    let mut next = base.clone();
                    next.units[i].x = x;
                    next.units[i].y = y;
                    if let Some(j) = j {
                        next.units[j].x = u.x;
                        next.units[j].y = u.y;
                    }
                    let gain = Self::score(g, &next, &rivals) - current;
                    if gain > best || gain == best && choice.is_none() {
                        best = gain;
                        choice = Some((u.id.clone(), x as i32, y as i32));
                    }
                }
            }
            let Some((id, x, y)) = choice else { return };
            dispatch(
                g,
                Command::DragDropPokemon {
                    player: s,
                    id,
                    x,
                    y,
                },
            );
            self.swaps += 1;
        }
    }
    pub fn finish(&self, r: &mut super::schedule::MatchResult) {
        if self.config.greedy > 0 {
            r.before_order.insert("greedyStats".into(),json!({"purchases":self.purchases,"swaps":self.swaps,"errors":0,"preparations":self.preparations}));
        }
    }
}
