//! Spending intervention features and linear decision book.
use super::scoring::active;
use crate::{
    data::data,
    enums::Pkm,
    game::{Game, Seat, commands::{Command, dispatch}, data::game_data, models::experience, pokemon, utils::max_team_size},
};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
#[derive(Clone, Copy, PartialEq, Debug, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpendingIntent {
    #[default]
    Craft,
    Bank,
    Level,
    Roll,
}
pub struct SpendingState {
    pub features: [f64; 12],
    pub can_level: bool,
    pub can_roll: bool,
    pub eligible: bool,
}
pub fn spending_state(g: &Game, s: Seat) -> SpendingState {
    let player = &g.world.players[s];
    let stage = g.state.stage_level;
    let level = player.level;
    let xp = player.experience;
    let rule = g.state.special_game_rule;
    let cost = ((game_data()
        .exp_table
        .get(&(level as i32))
        .copied()
        .unwrap_or(xp)
        - xp)
        / 4.)
        .ceil()
        * experience::get_level_up_cost(rule);
    let units: Vec<_> = player
        .board
        .keys()
        .into_iter()
        .filter(|id| pokemon::can_be_placed(g, *id) && pokemon::does_count_for_team_size(g, *id))
        .collect();
    let field: Vec<_> = units
        .iter()
        .copied()
        .filter(|id| g.world[*id].position_y > 0)
        .collect();
    let bench: Vec<_> = units
        .iter()
        .copied()
        .filter(|id| g.world[*id].position_y == 0)
        .collect();
    let can_level = experience::can_level_up(g, s)
        && max_team_size(level + 1., rule) > max_team_size(level, rule)
        && cost > 0.
        && player.money >= cost + 2.
        && units.len() > active(g, s).len()
        && field.len() as f64 >= max_team_size(level, rule);
    let pairs: HashSet<Pkm> = field
        .iter()
        .filter_map(|id| {
            let u = &g.world[*id];
            let n = data().units.get(&u.name)?.number_required?;
            let count = units.iter().filter(|v| g.world[**v].name == u.name).count() as f64;
            (u.evolution_rule == "count" && count >= n - 1.).then_some(u.name)
        })
        .collect();
    SpendingState {
        can_level,
        can_roll: player.money >= 5. || player.shop_free_rolls > 0.,
        eligible: (12. ..=28.).contains(&stage)
            && game_data()
                .pve_stages
                .get(crate::js::json_number(stage))
                .is_none()
            && field.len() >= 4,
        features: [
            1.,
            stage / 35.,
            player.life / 100.,
            (player.money / 60.).min(1.5),
            level / 9.,
            (cost / 60.).min(1.),
            bench.len() as f64 / 8.,
            bench.iter().map(|id| g.world[*id].stars).fold(0., f64::max) / 3.,
            (pairs.len() as f64 / 4.).min(1.),
            field.iter().map(|id| g.world[*id].stars).sum::<f64>() / 24.,
            f64::from(player.history.last().is_some_and(|h| h.result == "DEFEAT")),
            f64::from(can_level),
        ],
    }
}
#[derive(Deserialize)]
pub struct SpendingBook {
    version: u32,
    margin: f64,
    coefficients: HashMap<String, [f64; 12]>,
}
impl SpendingBook {
    pub fn read(path: &std::path::Path) -> Result<Self, String> {
        let value: Self = serde_json::from_slice(&std::fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        if value.version != 1
            || value.margin < 0.
            || !["bank", "level", "roll"]
                .iter()
                .all(|&k| value.coefficients.contains_key(k))
        {
            return Err("Invalid spending search evaluator.".into());
        }
        Ok(value)
    }
    pub fn choose(&self, state: &SpendingState) -> SpendingIntent {
        let mut best = self.margin;
        let mut choice = SpendingIntent::Craft;
        if state.eligible {
            for (name, intent, allow) in [
                ("bank", SpendingIntent::Bank, true),
                ("level", SpendingIntent::Level, state.can_level),
                ("roll", SpendingIntent::Roll, state.can_roll),
            ] {
                if allow {
                    let value = state
                        .features
                        .iter()
                        .zip(self.coefficients[name])
                        .map(|(a, b)| a * b)
                        .sum::<f64>();
                    if value > best {
                        best = value;
                        choice = intent
                    }
                }
            }
        }
        choice
    }
}

fn env_f64(key: &str, default: f64) -> f64 {
    std::env::var(key).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// Late-game spend-down (`PAC_SPEND_DOWN=1`): from `PAC_SPEND_STAGE` (default 24) it turns banked gold above
/// `PAC_SPEND_RESERVE` (default 10) into XP up to level 9, then into rolls that buy copies of fielded units that
/// can still evolve and hold at least `PAC_SPEND_MIN_ITEMS` items (default 0).
pub fn spend_down(g: &mut Game, s: Seat) {
    static CFG: std::sync::OnceLock<Option<(f64, f64, f64)>> = std::sync::OnceLock::new();
    let Some((from_stage, reserve, min_items)) = *CFG.get_or_init(|| {
        (std::env::var("PAC_SPEND_DOWN").as_deref() == Ok("1")).then(|| {
            (env_f64("PAC_SPEND_STAGE", 24.0), env_f64("PAC_SPEND_RESERVE", 10.0), env_f64("PAC_SPEND_MIN_ITEMS", 0.0))
        })
    }) else {
        return;
    };
    if g.state.stage_level < from_stage || !g.state.players[s].alive {
        return;
    }
    let rule = g.state.special_game_rule;
    for _ in 0..40 {
        let p = &g.world.players[s];
        if p.level >= 9.0 || p.money < experience::get_level_up_cost(rule) + reserve || !experience::can_level_up(g, s) {
            break;
        }
        dispatch(g, Command::LevelUp { player: s });
    }
    for _ in 0..30 {
        let wanted: HashSet<Pkm> = active(g, s)
            .into_iter()
            .filter(|id| {
                let u = &g.world[*id];
                u.evolution != Pkm::DEFAULT && u.evolution_rule == "count" && u.items.len() as f64 >= min_items
            })
            .map(|id| super::scoring::family(g.world[id].name))
            .collect();
        for idx in 0..g.state.players[s].shop.len() {
            let n = g.state.players[s].shop[idx];
            if n != Pkm::DEFAULT && wanted.contains(&super::scoring::family(n)) {
                if g.world.players[s].money < crate::game::shop::get_buy_price(g, n, rule) + reserve {
                    continue;
                }
                dispatch(g, Command::BuyPokemon { player: s, index: idx });
            }
        }
        let p = &g.world.players[s];
        if wanted.is_empty() || (p.shop_free_rolls <= 0.0 && p.money < 2.0 + reserve) {
            break;
        }
        dispatch(g, Command::ShopReroll { player: s });
    }
}
