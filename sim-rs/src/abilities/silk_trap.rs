//! port of core/abilities/silk-trap.ts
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

pub struct SilkTrapStrategy;

impl AbilityStrategy for SilkTrapStrategy {

    // port of silk-trap.ts:SilkTrapStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let speed_nerf = by_stars(&[5.0, 10.0, 15.0, 30.0], sim[pokemon].stars, 30.0);
        let trap_effect = crate::effects::OnAttackReceivedEffect::new(None, move |sim, args| {
            let (attacker, pokemon) = (args.attacker, args.pokemon);
            if crate::utils::distance::distance_c(sim[attacker].position_x, sim[attacker].position_y, sim[pokemon].position_x, sim[pokemon].position_y) == 1 {
                attacker.add_speed(sim, -speed_nerf, pokemon, 1.0, crit, false);
                status::trigger_paralysis(sim, attacker, 1500.0, Some(pokemon), false);
            }
        });
        status::trigger_protect(sim, pokemon, 1500.0);
        sim[pokemon].effects_set.add(trap_effect.clone());
        sim[pokemon].commands.push(crate::core::simulation_command::SimulationCommand::delayed(
            move |sim| {
                sim[pokemon].effects_set.delete(&trap_effect);
            },
            1500.0,
        ));
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SILK_TRAP, SilkTrapStrategy);
}
