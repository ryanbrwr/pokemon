//! port of core/abilities/schooling.ts
#![allow(unused_imports)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, at_least, at_most, by_stars};
use crate::models::status;

pub struct SchoolingStrategy;

impl AbilityStrategy for SchoolingStrategy {
    // port of schooling.ts:SchoolingStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let pct_dmg = by_stars(&[0.15, 0.15, 0.15, 0.30], sim[pokemon].stars, 0.30);
        let damage = pct_dmg * sim[pokemon].max_hp;
        let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
        if let Some(player) = pokemon.player(sim) {
            if !pokemon.is_ghost_opponent(sim) {
                let mut i = 0;
                while i < sim.players[player].board.slot_count() {
                    if let Some((id, _)) = sim.players[player].board.slot(i) {
                        let ally = &sim.pokemons[id.0 as usize];
                        if ally.name == Pkm::WISHIWASHI && crate::utils::is_on_bench(ally) {
                            pokemon.add_max_hp(sim, 50.0, pokemon, 0.0, false, true);
                            sim.players[player].board.delete(id);
                        }
                    }
                    i += 1;
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SCHOOLING, SchoolingStrategy);
}
