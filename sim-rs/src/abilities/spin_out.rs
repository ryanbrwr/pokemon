//! port of core/abilities/spin-out.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};
use crate::models::status;

pub struct SpinOutStrategy;

impl AbilityStrategy for SpinOutStrategy {
    // port of spin-out.ts:SpinOutStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = js::round(by_stars(&[0.25, 0.5, 1.0, 2.0], sim[pokemon].stars, f64::NAN) * sim[pokemon].speed);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        status::trigger_blinded(sim, target, 1000.0, Some(pokemon), false);
        // move back to your own backline
        let corner = sim.board.get_teleportation_cell(sim[pokemon].position_x, sim[pokemon].position_y, Some(sim[pokemon].team));
        if let Some(corner) = corner {
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    pokemon.move_to(sim, corner.x, corner.y, false);
                },
                100.0,
            ));
        }
        let acceleration_effect = sim[pokemon].effects_set.values().into_iter().find(|e| crate::effects::downcast::<crate::effects::passives::AccelerationEffect>(e).is_some());
        if let Some(e) = acceleration_effect {
            let a = crate::effects::downcast::<crate::effects::passives::AccelerationEffect>(&e).unwrap();
            let stacks = a.acceleration_stacks.get();
            pokemon.add_speed(sim, -stacks * 15.0, pokemon, 0.0, false, false);
            a.acceleration_stacks.set(0.0);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SPIN_OUT, SpinOutStrategy);
}
