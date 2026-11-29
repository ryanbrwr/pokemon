//! port of core/abilities/thunder-cage.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct ThunderCageStrategy;

impl AbilityStrategy for ThunderCageStrategy {
    // port of thunder-cage.ts:ThunderCageStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[15.0, 30.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        let (x, y) = (sim[target].position_x, sim[target].position_y);
        for cell in sim.board.get_adjacent_cells(x, y, true) {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    status::trigger_locked(sim, v, 3000.0);
                    status::trigger_paralysis(sim, v, 3000.0, Some(pokemon), false);
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::THUNDER_CAGE, ThunderCageStrategy);
}
