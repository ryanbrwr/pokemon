//! port of core/abilities/origin-pulse.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct OriginPulseStrategy;

impl AbilityStrategy for OriginPulseStrategy {
    // port of origin-pulse.ts:OriginPulseStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[50.0, 75.0, 100.0, 120.0, 150.0], sim[pokemon].stars, 150.0);
        // board.forEach reads the cells live
        let (rows, cols) = (sim.board.rows, sim.board.columns);
        for y in 0..rows {
            for x in 0..cols {
                if let Some(tg) = sim.board.get_entity_on_cell(x, y) {
                    if sim[pokemon].team != sim[tg].team && sim[target].position_y == y {
                        tg.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ORIGIN_PULSE, OriginPulseStrategy);
}
