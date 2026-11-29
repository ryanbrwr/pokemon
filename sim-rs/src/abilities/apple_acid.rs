//! port of core/abilities/apple-acid.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::board;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct AppleAcidStrategy;

impl AbilityStrategy for AppleAcidStrategy {
    // port of apple-acid.ts:AppleAcidStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let cells = board::get_cells_in_front(sim, pokemon, target, 1);
        let damage = by_stars(&[15.0, 30.0, 50.0, 100.0], sim[pokemon].stars, 100.0);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    let d = if sim[v].spe_def == 0.0 { damage * 2.0 } else { damage };
                    v.handle_special_damage(sim, d, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::APPLE_ACID, AppleAcidStrategy);
}
