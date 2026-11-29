//! port of core/abilities/ear-dig.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation::BOARD_WIDTH;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct EarDigStrategy;

impl AbilityStrategy for EarDigStrategy {
    // port of ear-dig.ts:EarDigStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let board_player = sim.blue_player;
        let index = (sim[target].position_y * BOARD_WIDTH + sim[target].position_x) as usize;
        let hole_level = board_player.and_then(|p| sim.players[p].ground_holes.get(index).copied()).unwrap_or(0.0);
        let damage = by_stars(&[30.0, 60.0, 120.0, 240.0], sim[pokemon].stars, 240.0) + hole_level * by_stars(&[5.0, 10.0, 20.0, 40.0], sim[pokemon].stars, 40.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        if let Some(p) = board_player {
            if hole_level == 0.0 {
                if let Some(h) = sim.players[p].ground_holes.get_mut(index) {
                    *h = 1.0;
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::EAR_DIG, EarDigStrategy);
}
