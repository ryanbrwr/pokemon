//! port of core/abilities/heat-crash.ts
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

pub struct HeatCrashStrategy;

impl AbilityStrategy for HeatCrashStrategy {

    // port of heat-crash.ts:HeatCrashStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let mut damage = by_stars(&[40.0, 60.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        let attack_difference = sim[pokemon].atk - sim[target].atk;
        damage += attack_difference * 2.0;
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        let (px, py, tx, ty) = (sim[pokemon].position_x, sim[pokemon].position_y, sim[target].position_x, sim[target].position_y);
        let o = crate::core::board::orientation(sim, px, py, tx, ty, pokemon, Some(target));
        sim[pokemon].orientation = o;
        let knockback_cell = sim.board.get_knock_back_place(tx, ty, o);
        if let Some((kx, ky)) = knockback_cell {
            target.move_to(sim, kx, ky, true);
            sim[target].cooldown = 500.0;
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HEAT_CRASH, HeatCrashStrategy);
}
