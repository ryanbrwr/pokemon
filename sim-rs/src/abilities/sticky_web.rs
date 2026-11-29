//! port of core/abilities/sticky-web.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType, EffectEnum};
use crate::js::by_stars;

pub struct StickyWebStrategy;

impl AbilityStrategy for StickyWebStrategy {
    // port of sticky-web.ts:StickyWebStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[20.0, 35.0, 70.0, 140.0], sim[pokemon].stars, 140.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        let cells = board::get_cells_in_front(sim, pokemon, target, 1);
        for cell in cells {
            board::add_board_effect(sim, cell.x, cell.y, EffectEnum::STICKY_WEB);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::STICKY_WEB, StickyWebStrategy);
}
