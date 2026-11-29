//! port of core/abilities/stone-axe.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType, EffectEnum};
use crate::js::by_stars;

pub struct StoneAxeStrategy;

impl AbilityStrategy for StoneAxeStrategy {
    // port of stone-axe.ts:StoneAxeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let cells = sim.board.get_adjacent_cells(sim[target].position_x, sim[target].position_y, false);
        let damage = by_stars(&[30.0, 40.0, 50.0, 100.0], sim[pokemon].stars, 100.0);
        target.handle_special_damage(sim, damage, AttackType::TRUE, Some(pokemon), crit, true);
        for cell in cells {
            board::add_board_effect(sim, cell.x, cell.y, EffectEnum::STEALTH_ROCKS);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::STONE_AXE, StoneAxeStrategy);
}
