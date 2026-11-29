//! port of core/abilities/burning-jealousy.ts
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

pub struct BurningJealousyStrategy;

impl AbilityStrategy for BurningJealousyStrategy {

    // port of burning-jealousy.ts:BurningJealousyStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 50.0, 70.0, 140.0], sim[pokemon].stars, 140.0);
        let burn_duration = 5000.0;
        let team = sim[pokemon].team;
        let targets: Vec<Eid> = sim.board.get_adjacent_cells(sim[target].position_x, sim[target].position_y, true).into_iter().filter_map(|c| c.value).filter(|v| sim[*v].team != team).collect();
        for enemy in targets {
            enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            if sim[enemy].atk > sim[enemy].base_atk {
                let v = -(sim[enemy].atk - sim[enemy].base_atk);
                enemy.add_attack(sim, v, enemy, 0.0, false, false);
                status::trigger_burn(sim, enemy, burn_duration, Some(pokemon));
            }
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BURNING_JEALOUSY, BurningJealousyStrategy);
}
