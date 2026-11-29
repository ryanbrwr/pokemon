//! port of core/abilities/waterfall.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;
use crate::models::status;

pub struct WaterfallStrategy;

impl AbilityStrategy for WaterfallStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of waterfall.ts:WaterfallStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let shield = by_stars(&[50.0, 100.0, 150.0, 300.0], sim[pokemon].stars, 300.0);
        pokemon.add_shield(sim, shield, pokemon, 1.0, crit);
        status::clear_negative_status(sim, pokemon, Some(pokemon));
        let (x, y) = (sim[pokemon].position_x, sim[pokemon].position_y);
        board::clear_board_effect(sim, x, y, None);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::WATERFALL, WaterfallStrategy);
}
