//! port of core/abilities/sky-attack.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct SkyAttackStrategy;

impl AbilityStrategy for SkyAttackStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of sky-attack.ts:SkyAttackStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(destination) = board::get_farthest_target_coordinate_available_place(sim, pokemon, false) else { return };
        pokemon.skydive_to(sim, destination.x, destination.y);
        // 500 ms command only broadcasts the SKY_ATTACK animation (visual)
        sim[pokemon].commands.push(SimulationCommand::delayed(|_| {}, 500.0));
        let dt = destination.target;
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                if sim[dt].hp > 0.0 {
                    let damage = by_stars(&[30.0, 60.0, 120.0, 240.0], sim[pokemon].stars, 240.0);
                    dt.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            },
            1000.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SKY_ATTACK, SkyAttackStrategy);
}
