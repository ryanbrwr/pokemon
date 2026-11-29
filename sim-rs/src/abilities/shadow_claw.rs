//! port of core/abilities/shadow-claw.ts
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

pub struct ShadowClawStrategy;

impl AbilityStrategy for ShadowClawStrategy {

    // port of shadow-claw.ts:ShadowClawStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let base_damage = by_stars(&[20.0, 40.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        let single_target_damage = by_stars(&[60.0, 100.0, 140.0, 280.0], sim[pokemon].stars, 280.0);
        let team = sim[pokemon].team;
        let enemies: Vec<Eid> = crate::core::board::get_cells_in_front(sim, pokemon, target, 1).into_iter().filter_map(|c| c.value).filter(|v| sim[*v].team != team).collect();
        let (px, py, tx, ty) = (sim[pokemon].position_x, sim[pokemon].position_y, sim[target].position_x, sim[target].position_y);
        let _orientation = crate::core::board::orientation(sim, px, py, tx, ty, pokemon, Some(target)); // only used by broadcastAbility
        let damage = if enemies.len() == 1 { single_target_damage } else { base_damage };
        let mut damage_done = 0.0;
        for enemy in enemies {
            let report = enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            damage_done += report.taken_damage;
        }
        pokemon.handle_heal(sim, damage_done * 0.25, pokemon, 0.0, false);
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SHADOW_CLAW, ShadowClawStrategy);
}
