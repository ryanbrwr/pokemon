//! port of core/abilities/beat-up.ts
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

pub struct BeatUpStrategy;

impl AbilityStrategy for BeatUpStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of beat-up.ts:BeatUpStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let nb_spawns = by_stars(&[1.0, 2.0, 3.0, 5.0, 7.0], sim[pokemon].stars, 7.0) as i32;
        for _ in 0..nb_spawns {
            let houndour = crate::models::pokemon_factory::create_pokemon_from_name(sim, Pkm::HOUNDOUR);
            let coord = sim.get_closest_free_cell_to_pokemon_entity(pokemon, None);
            if let Some((x, y)) = coord {
                let team = sim[pokemon].team;
                let entity = sim.add_pokemon(houndour, x, y, team, true, false);
                let scale = (1.0 + sim[pokemon].ap / 100.0) * if crit { sim[pokemon].crit_power } else { 1.0 };
                sim[entity].max_hp = at_least(1.0, js::round(sim[entity].max_hp * scale));
                sim[entity].hp = sim[entity].max_hp;
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BEAT_UP, BeatUpStrategy);
}
