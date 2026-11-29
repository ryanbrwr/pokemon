//! port of core/abilities/blizzard.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};
use crate::models::status;

pub struct BlizzardStrategy;

impl AbilityStrategy for BlizzardStrategy {
    // port of blizzard.ts:BlizzardStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let freeze_duration = 1500.0;
        let damage = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        let cells = sim.board.get_cells_in_radius(sim[pokemon].position_x, sim[pokemon].position_y, 4.0, false);
        for cell in cells {
            if let Some(enemy) = cell.value {
                if sim[pokemon].team != sim[enemy].team {
                    let d = if sim[enemy].status.freeze { js::round(damage * 1.3) } else { damage };
                    enemy.handle_special_damage(sim, d, AttackType::SPECIAL, Some(pokemon), crit, true);
                    status::trigger_freeze(sim, enemy, freeze_duration, Some(pokemon));
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BLIZZARD, BlizzardStrategy);
}
