//! Choose the trait to favour from the early game, with the model fitted by full-match/rl/trait_choice.py.
use super::Policy;
use crate::{data::data, enums::Synergy, game::{Game, Seat}};
use serde_json::Value;
use std::{collections::HashSet, sync::LazyLock};

const TRAITS: [&str; 31] = ["normal", "flying", "field", "dark", "ground", "psychic", "grass", "bug", "water", "aquatic",
    "poison", "fairy", "fighting", "fire", "ghost", "rock", "monster", "amorphous", "wild", "sound", "flora", "steel",
    "electric", "ice", "baby", "human", "dragon", "light", "gourmet", "fossil", "artificial"];
static MODEL: LazyLock<Vec<(usize, Vec<f64>)>> = LazyLock::new(|| {
    let v: Value = serde_json::from_str(include_str!("../../data/trait-choice.json")).unwrap();
    let weights = |m: &Value| m.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
    TRAITS.iter().enumerate().filter_map(|(i, t)| v["models"].get(*t).map(|m| (i, weights(m)))).collect()
});

/// The same early-game features the fitter reads from the stage-10 capture.
pub fn features(g: &Game, s: Seat) -> Vec<f64> {
    let p = &g.world.players[s];
    let mut owned = [0.; Synergy::ALL.len()];
    let mut shop = [0.; Synergy::ALL.len()];
    let mut names = HashSet::new();
    for id in p.board.keys() {
        let u = &g.world[id];
        if names.insert(u.name) {
            for t in u.types.values() {
                owned[Synergy::ALL.iter().position(|x| *x == t).unwrap()] += 1.;
            }
        }
    }
    for name in &g.state.players[s].shop {
        if let Some(u) = data().units.get(name) {
            for t in &u.types {
                shop[Synergy::ALL.iter().position(|x| x == t).unwrap()] += 0.5;
            }
        }
    }
    let mut out = vec![1.];
    out.extend(owned);
    out.extend(shop);
    out.push(p.money / 10.);
    out.push(p.life / 100.);
    out
}

/// The favoured trait (1-based, as `favorTrait`) whose predicted change in place beats favouring none by the margin.
pub fn choose(g: &Game, s: Seat, pol: &Policy) -> Option<f64> {
    if MODEL.is_empty() {
        return None;
    }
    let x = features(g, s);
    let margin = (pol.trait_choice - 1.).max(0.) * 0.1;
    MODEL
        .iter()
        .map(|(i, w)| (*i, w.iter().zip(&x).map(|(a, b)| a * b).sum::<f64>()))
        .filter(|(_, change)| *change < -margin)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| (i + 1) as f64)
}
