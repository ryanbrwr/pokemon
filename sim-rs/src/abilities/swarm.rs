//! port of core/abilities/swarm.ts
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

pub struct SwarmStrategy;

impl AbilityStrategy for SwarmStrategy {
    // port of swarm.ts:SwarmStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(player) = pokemon.player(sim) else { return };
        let units: Vec<crate::models::pokemon::Pid> = sim.players[player].board.keys();
        let team = sim[pokemon].team;
        let nest = sim.board.cells.iter().flatten().copied().find(|p| sim[*p].name == Pkm::BUG_NEST && sim[*p].team == team);
        let Some(nest) = nest else { return };

        let d = crate::data::data();
        let mut bugs: Vec<crate::models::pokemon::Pid> = units.into_iter().filter(|p| { let t = &sim.pokemons[p.0 as usize].types; t.has(Synergy::BUG) || t.has(Synergy::STELLAR) }).collect();
        bugs.sort_by(|a, b| {
            let ca = d.rarity_cost.get(&sim.pokemons[a.0 as usize].rarity).copied().unwrap_or(f64::NAN);
            let cb = d.rarity_cost.get(&sim.pokemons[b.0 as usize].rarity).copied().unwrap_or(f64::NAN);
            (ca - cb).partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
        });
        let idx = at_most(bugs.len() as f64 - 1.0, sim[pokemon].count.ult - 1.0);
        let bug_to_spawn = if idx >= 0.0 && (idx as usize) < bugs.len() && idx.fract() == 0.0 { Some(bugs[idx as usize]) } else { bugs.last().copied() };

        let free_cell = sim.get_closest_free_cell_to_pokemon_entity(nest, None);

        if let (Some(bug), Some((fx, fy))) = (bug_to_spawn, free_cell) {
            let name = sim.pokemons[bug.0 as usize].name;
            let pid = crate::models::pokemon_factory::create_pokemon_from_name(sim, name);
            let spawn = sim.add_pokemon(pid, fx, fy, team, true, false);
            sim[spawn].action = "NEST";
            sim[spawn].orientation =
                crate::utils::orientation::get_orientation(sim[nest].position_x as f64, sim[nest].position_y as f64, fx as f64, fy as f64);
            sim[spawn].cooldown = 1000.0;
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SWARM, SwarmStrategy);
}
