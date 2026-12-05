//! port of core/abilities/dark-void.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct DarkVoidStrategy;

impl AbilityStrategy for DarkVoidStrategy {
    // port of dark-void.ts:DarkVoidStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[10.0, 20.0, 30.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        let cells = sim.board.get_cells_in_radius(sim[target].position_x, sim[target].position_y, 4.0, true);
        for cell in cells {
            if let Some(enemy) = cell.value {
                if sim[enemy].team != sim[pokemon].team {
                    enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    if sim.chance(0.8, Some(pokemon)) {
                        status::trigger_sleep(sim, enemy, 2000.0);
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DARK_VOID, DarkVoidStrategy);
}
