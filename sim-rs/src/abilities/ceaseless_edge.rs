//! port of core/abilities/ceaseless-edge.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType, EffectEnum};
use crate::js::by_stars;

pub struct CeaselessEdgeStrategy;

impl AbilityStrategy for CeaselessEdgeStrategy {
    fn can_crit_by_default(&self) -> bool {
        true
    }
    // port of ceaseless-edge.ts:CeaselessEdgeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let damage = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
        let cells = board::get_cells_in_front(sim, pokemon, target, 1);
        for cell in cells {
            board::add_board_effect(sim, cell.x, cell.y, EffectEnum::SPIKES);
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CEASELESS_EDGE, CeaselessEdgeStrategy);
}
