//! Port of full-match/reinforcement.ts worker observations.
use crate::enums::{ITEM_COMPONENTS, Pkm};
use crate::game::{Game, Seat, enums::GamePhaseState, pokemon, shop, utils};
use crate::models::pokemon::Pid;
use std::collections::HashMap;

fn clamp(v: f64) -> f64 {
    v.clamp(-1.0, 1.0)
}

fn units(g: &Game, seat: Seat) -> (Vec<Pid>, Vec<Pid>) {
    let mut field = Vec::new();
    let mut bench = Vec::new();
    for id in g.world.players[seat].board.keys() {
        let unit = &g.world[id];
        if pokemon::does_count_for_team_size(g, id) {
            if unit.position_y > 0 {
                field.push(id)
            } else if unit.position_y == 0 && pokemon::can_be_placed(g, id) {
                bench.push(id)
            }
        }
    }
    (field, bench)
}
fn tiers(g: &Game, seat: Seat) -> f64 {
    g.world.players[seat]
        .synergies
        .entries()
        .into_iter()
        .map(|(synergy, count)| {
            crate::data::data()
                .synergy_thresholds
                .get(&synergy)
                .into_iter()
                .flatten()
                .filter(|&&step| step <= count)
                .count() as f64
        })
        .sum()
}

/// Port of reinforcement.ts:observation.
pub fn observation(g: &Game, seat: Seat) -> Vec<f64> {
    let p = &g.world.players[seat];
    let (field, bench) = units(g, seat);
    let alive: Vec<_> = (0..g.seats())
        .filter(|&s| g.state.players[s].alive)
        .collect();
    let total_life: f64 = alive.iter().map(|&s| g.world.players[s].life).sum();
    let threshold = crate::data::data().config["experience"]["ExpTable"]
        [crate::js::json_number(p.level)]
    .as_f64()
    .unwrap_or(p.experience);
    vec![
        1.0,
        clamp(g.state.stage_level / 35.0),
        p.life / 100.,
        clamp(p.money / 70.),
        p.level / 9.,
        clamp((threshold - p.experience) / 72.),
        field.len() as f64 / 9.,
        bench.len() as f64 / 8.,
        clamp(field.iter().map(|&id| g.world[id].stars).sum::<f64>() / 24.),
        clamp(
            field
                .iter()
                .map(|&id| g.world[id].items.size() as f64)
                .sum::<f64>()
                / 18.,
        ),
        clamp(tiers(g, seat) / 12.),
        clamp(p.streak / 8.),
        clamp(p.shop_free_rolls / 6.),
        alive.len() as f64 / 8.,
        clamp((p.life - total_life / alive.len() as f64) / 65.),
        clamp(
            p.items
                .iter()
                .filter(|i| !ITEM_COMPONENTS.contains(i))
                .count() as f64
                / 5.,
        ),
        match g.state.phase {
            GamePhaseState::TOWN => 1.,
            GamePhaseState::FIGHT => -1.,
            _ => 0.,
        },
        g.state.players[seat].shop_locked as u8 as f64,
    ]
}

/// Port of reinforcement.ts:boardObservation.
pub fn board_observation(g: &mut Game, seat: Seat) -> Vec<f64> {
    let (field, bench) = units(g, seat);
    let p = &g.world.players[seat];
    let mut copies = HashMap::new();
    for id in p.board.keys() {
        *copies.entry(g.world[id].name).or_insert(0usize) += 1;
    }
    let money = p.money;
    let level = p.level;
    let rule = g.state.special_game_rule;
    let rivals: Vec<_> = (0..g.seats())
        .filter(|&s| s != seat && g.state.players[s].alive)
        .collect();
    let mut rival_level = 0.;
    let mut rival_stars = 0.;
    for &rival in &rivals {
        rival_level += g.world.players[rival].level;
        for id in units(g, rival).0 {
            rival_stars += g.world[id].stars;
        }
    }
    let own_stars: f64 = field.iter().map(|&id| g.world[id].stars).sum();
    let accessible: Vec<_> = g.state.players[seat]
        .shop
        .clone()
        .into_iter()
        .filter(|&name| name != Pkm::DEFAULT && shop::get_buy_price(g, name, rule) <= money)
        .collect();
    vec![
        clamp((utils::max_team_size(level, rule) - field.len() as f64) / 9.),
        clamp(bench.iter().map(|&id| g.world[id].stars).sum::<f64>() / 16.),
        clamp(bench.iter().fold(0.0f64, |v, &id| v.max(g.world[id].stars)) / 3.),
        clamp(field.iter().map(|&id| g.world[id].max_hp).sum::<f64>() / 1800.),
        clamp(field.iter().fold(0.0f64, |v, &id| v.max(g.world[id].atk)) / 40.),
        clamp(field.iter().filter(|&&id| g.world[id].range <= 1.).count() as f64 / 9.),
        clamp(accessible.len() as f64 / 8.),
        clamp(
            accessible
                .iter()
                .filter(|name| copies.get(name).copied().unwrap_or(0) >= 2)
                .count() as f64
                / 4.,
        ),
        clamp(copies.values().filter(|&&n| n >= 2).count() as f64 / 5.),
        clamp(
            g.world.players[seat]
                .items
                .iter()
                .filter(|i| ITEM_COMPONENTS.contains(i))
                .count() as f64
                / 8.,
        ),
        if rivals.is_empty() {
            0.
        } else {
            clamp((level - rival_level / rivals.len() as f64) / 9.)
        },
        if rivals.is_empty() {
            0.
        } else {
            clamp((own_stars - rival_stars / rivals.len() as f64) / 24.)
        },
    ]
}

pub use super::rich_observation::rich_observation;

/// The extra encoder input a learner reads: the rich observation for version 6,
/// otherwise the 12 board features.
pub fn learner_board(g: &mut Game, seat: Seat, model: &crate::training::Learner) -> Vec<f64> {
    if model.uses_rich_observation() {
        rich_observation(g, seat)
    } else {
        board_observation(g, seat)
    }
}
