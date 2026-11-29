//! port of core/abilities/stealth-rocks.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::board;
use crate::enums::{Ability, AttackType, EffectEnum};
use crate::js::by_stars;

pub struct StealthRocksStrategy;

impl AbilityStrategy for StealthRocksStrategy {
    // port of stealth-rocks.ts:StealthRocksStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let range = sim[pokemon].stars as i32;
        let cells = board::get_cells_in_front(sim, pokemon, target, range);
        let damage = by_stars(&[30.0, 40.0, 50.0, 80.0], sim[pokemon].stars, 80.0);
        for cell in cells {
            board::add_board_effect(sim, cell.x, cell.y, EffectEnum::STEALTH_ROCKS);
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::STEALTH_ROCKS, StealthRocksStrategy);
}
