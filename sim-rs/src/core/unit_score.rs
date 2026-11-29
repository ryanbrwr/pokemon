//! port of core/unit-score.ts
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::data::data;

// port of unit-score.ts:getUnitScore
pub fn get_unit_score(sim: &Simulation, pokemon: Eid) -> f64 {
    let p = &sim[pokemon];
    100.0 * p.items.size() as f64 + 10.0 * p.stars + data().rarity_cost.get(&p.rarity).copied().unwrap_or(f64::NAN)
}

// port of unit-score.ts:getStrongestUnit
pub fn get_strongest_unit(sim: &mut Simulation, pokemons: &[Eid]) -> Option<Eid> {
    let scores: Vec<f64> = pokemons.iter().map(|p| get_unit_score(sim, *p)).collect();
    let best = scores.iter().copied().fold(f64::NEG_INFINITY, crate::js::max);
    let list: Vec<Eid> = pokemons.iter().zip(scores.iter()).filter(|(_, s)| **s == best).map(|(p, _)| *p).collect();
    sim.pick_random_in(&list)
}
