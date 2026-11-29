//! port of core/abilities/sky-attack-shadow.ts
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

pub struct SkyAttackShadowStrategy;

impl AbilityStrategy for SkyAttackShadowStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    fn can_crit_by_default(&self) -> bool {
        true
    }
    // port of sky-attack-shadow.ts:SkyAttackShadowStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let destination = crate::core::board::get_farthest_target_coordinate_available_place(sim, pokemon, false);
        if let Some(d) = destination {
            pokemon.skydive_to(sim, d.x, d.y);
            // first DelayedCommand (500ms) only broadcasts the SKY_ATTACK animation; kept for the command list
            sim[pokemon].commands.push(SimulationCommand::delayed(|_sim| {}, 500.0));
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    if sim[d.target].hp > 0.0 {
                        let damage = by_stars(&[30.0, 60.0, 120.0, 240.0], sim[pokemon].stars, 240.0);
                        d.target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    }
                },
                1000.0,
            ));
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SKY_ATTACK_SHADOW, SkyAttackShadowStrategy);
}
