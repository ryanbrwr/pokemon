//! port of core/abilities/struggle-bug.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct StruggleBugStrategy;

impl AbilityStrategy for StruggleBugStrategy {
    // port of struggle-bug.ts:StruggleBugStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let (x, y) = (sim[pokemon].position_x, sim[pokemon].position_y);
        for cell in sim.board.get_adjacent_cells(x, y, false) {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    v.add_ability_power(sim, -30.0, pokemon, 0.0, false, false);
                    let damage = by_stars(&[10.0, 20.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::STRUGGLE_BUG, StruggleBugStrategy);
}
