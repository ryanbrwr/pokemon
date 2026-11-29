//! port of core/abilities/electrify.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
#[allow(unused_imports)]
use crate::enums::*;
#[allow(unused_imports)]
use crate::js::{self, by_stars};
#[allow(unused_imports)]
use crate::models::status;

pub struct ElectrifyStrategy;

impl AbilityStrategy for ElectrifyStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of electrify.ts:ElectrifyStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let team = sim[pokemon].team;
        let non_electric_allies: Vec<Eid> = sim
            .board
            .cells
            .iter()
            .flatten()
            .copied()
            .filter(|e| sim[*e].team == team && *e != pokemon && !sim[*e].types.has(Synergy::ELECTRIC) && !sim[*e].status.electric_field)
            .collect();
        let strongest_ally = crate::core::unit_score::get_strongest_unit(sim, &non_electric_allies);
        let buffed_unit = strongest_ally.unwrap_or(pokemon); // If no ally is found, self-cast instead.
        let shield = by_stars(&[15.0, 30.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        status::add_electric_field(sim, buffed_unit);
        buffed_unit.add_shield(sim, shield, pokemon, 1.0, crit);
        if !sim[buffed_unit].types.has(Synergy::ELECTRIC) {
            sim[buffed_unit].types.add(Synergy::ELECTRIC);
            sim.apply_synergy_effects(buffed_unit, Some(Synergy::ELECTRIC));
            if let Some(p) = pokemon.player(sim) {
                let nb_cell_batteries = sim.players[p].items.iter().filter(|i| **i == Item::CELL_BATTERY).count() as f64;
                if nb_cell_batteries > 0.0 {
                    buffed_unit.add_speed(sim, 2.0 * nb_cell_batteries, pokemon, 0.0, false, false);
                }
            }
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ELECTRIFY, ElectrifyStrategy);
}
