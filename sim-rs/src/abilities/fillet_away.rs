//! port of core/abilities/fillet-away.ts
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

pub struct FilletAwayStrategy;

impl AbilityStrategy for FilletAwayStrategy {

    // port of fillet-away.ts:FilletAwayStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let lost_max_hp = js::floor(sim[pokemon].max_hp * 0.3);
        pokemon.add_max_hp(sim, -lost_max_hp, pokemon, 0.0, false, false);
        let atk_buff = by_stars(&[5.0, 8.0, 10.0, 20.0], sim[pokemon].stars, 20.0);
        let speed_buff = by_stars(&[10.0, 15.0, 20.0, 40.0], sim[pokemon].stars, 40.0);
        pokemon.add_attack(sim, atk_buff, pokemon, 1.0, crit, false);
        pokemon.add_speed(sim, speed_buff, pokemon, 1.0, crit, false);
        status::trigger_protect(sim, pokemon, 1000.0);
        // move to backline
        let corner = sim.board.get_teleportation_cell(sim[pokemon].position_x, sim[pokemon].position_y, Some(sim[pokemon].team));
        if let Some(corner) = corner {
            pokemon.move_to(sim, corner.x, corner.y, false);
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FILLET_AWAY, FilletAwayStrategy);
}
