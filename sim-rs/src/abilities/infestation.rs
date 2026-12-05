//! port of core/abilities/infestation.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
#[allow(unused_imports)]
use crate::core::simulation_command::SimulationCommand;
#[allow(unused_imports)]
use crate::enums::*;
#[allow(unused_imports)]
use crate::js::{self, by_stars};
#[allow(unused_imports)]
use crate::models::status;

pub struct InfestationStrategy;

impl AbilityStrategy for InfestationStrategy {

    // port of infestation.ts:InfestationStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let team = sim[pokemon].team;
        let number_of_bug_allies = sim.board.cells.iter().flatten().filter(|e| sim[**e].team == team && e.has_synergy(sim, Synergy::BUG)).count() as f64;
        let damage = number_of_bug_allies * by_stars(&[10.0, 10.0, 10.0, 20.0], sim[pokemon].stars, 20.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        if let Some(p) = pokemon.player(sim) {
            if sim[pokemon].count.ult == 1.0 {
                let bugs_on_bench: Vec<crate::models::pokemon::Pid> = sim.players[p].board.keys().into_iter().filter(|pid| (sim[*pid].types.has(Synergy::BUG) || sim[*pid].types.has(Synergy::STELLAR)) && sim[*pid].position_y == 0).collect();
                let most_powerful_bug = get_strongest_pokemon(sim, &bugs_on_bench);
                if let Some(bug) = most_powerful_bug {
                    let delay = crate::utils::distance::distance_m(sim[pokemon].position_x, sim[pokemon].position_y, sim[bug].position_x, sim[bug].position_y) as f64 * 150.0 - 30.0;
                    sim[pokemon].commands.push(SimulationCommand::delayed(
                        move |sim| {
                            let coord = crate::core::pokemon_state::get_nearest_available_place_coordinates(sim, pokemon, None);
                            if let Some(c) = coord {
                                let team = sim[pokemon].team;
                                sim.add_pokemon(bug, c.x, c.y, team, true, false);
                            }
                        },
                        delay,
                    ));
                }
            }
        }
    }
}

// port of unit-score.ts:getStrongestUnit for board models (`IPokemon`)
fn get_strongest_pokemon(sim: &mut Simulation, pokemons: &[crate::models::pokemon::Pid]) -> Option<crate::models::pokemon::Pid> {
    let cost = &crate::data::data().rarity_cost;
    let scores: Vec<f64> = pokemons.iter().map(|p| 100.0 * sim[*p].items.size() as f64 + 10.0 * sim[*p].stars + cost.get(&sim[*p].rarity).copied().unwrap_or(f64::NAN)).collect();
    let best = scores.iter().copied().fold(f64::NEG_INFINITY, js::max);
    let list: Vec<crate::models::pokemon::Pid> = pokemons.iter().zip(scores.iter()).filter(|(_, s)| **s == best).map(|(p, _)| *p).collect();
    sim.pick_random_in(&list)
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::INFESTATION, InfestationStrategy);
}
