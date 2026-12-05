//! port of core/abilities/suction-heal.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct SuctionHealStrategy;

impl AbilityStrategy for SuctionHealStrategy {
    // port of suction-heal.ts:SuctionHealStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let damage = by_stars(&[15.0, 30.0, 60.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        let cells = board::get_cells_in_front(sim, pokemon, target, 2);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[pokemon].team != sim[v].team {
                    let attack = v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    pokemon.handle_heal(sim, attack.taken_damage * 0.5, pokemon, 0.0, false);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SUCTION_HEAL, SuctionHealStrategy);
}
