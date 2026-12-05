//! port of core/abilities/thunderclap-press.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::board::{self, Cell};
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct ThunderclapPressStrategy;

impl AbilityStrategy for ThunderclapPressStrategy {
    // port of thunderclap-press.ts:ThunderclapPressStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        let duration = 4000.0;
        let mut targets_hit: Vec<Eid> = vec![target]; // Set (insertion order)
        let mut farthest_empty_cell: Option<Cell> = None;
        board::effect_in_orientation(sim, pokemon, Ok(target), None, |_sim, cell| match cell.value {
            None => farthest_empty_cell = Some(cell),
            Some(v) => {
                if _sim[v].team != _sim[pokemon].team && !targets_hit.contains(&v) {
                    targets_hit.push(v);
                }
            }
        });
        if let Some(c) = farthest_empty_cell {
            target.move_to(sim, c.x, c.y, true);
        }
        for enemy in targets_hit {
            status::trigger_paralysis(sim, enemy, duration, Some(pokemon), false);
            enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::THUNDERCLAP_PRESS, ThunderclapPressStrategy);
}
