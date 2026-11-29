//! port of core/abilities/draco-meteor.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct DracoMeteorStrategy;

impl AbilityStrategy for DracoMeteorStrategy {
    // port of draco-meteor.ts:DracoMeteorStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 60.0, 120.0, 150.0, 300.0], sim[pokemon].stars, 300.0);
        let (x, y) = (sim[target].position_x, sim[target].position_y);
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                for cell in sim.board.get_adjacent_cells(x, y, true) {
                    if let Some(v) = cell.value {
                        if sim[pokemon].team != sim[v].team {
                            v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        }
                    }
                }
                pokemon.add_ability_power(sim, -20.0, pokemon, 0.0, false, false);
            },
            1000.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DRACO_METEOR, DracoMeteorStrategy);
}
