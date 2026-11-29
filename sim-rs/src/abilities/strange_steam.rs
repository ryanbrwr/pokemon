//! port of core/abilities/strange-steam.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, EffectEnum};
use crate::js::by_stars;
use crate::models::status;

pub struct StrangeSteamStrategy;

impl AbilityStrategy for StrangeSteamStrategy {
    // port of strange-steam.ts:StrangeSteamStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
        let cells = sim.board.get_cells_in_radius(px, py, sim[pokemon].count.ult, true);
        for cell in cells {
            board::add_board_effect(sim, cell.x, cell.y, EffectEnum::STRANGE_STEAM_BOARD_EFFECT);
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    let p = by_stars(&[0.3, 0.3, 1.0, 1.0], sim[pokemon].stars, 1.0);
                    if sim.chance(p, Some(pokemon)) {
                        status::trigger_confusion(sim, v, 3000.0, Some(pokemon), true);
                    }
                } else {
                    status::add_fairy_field(sim, v);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::STRANGE_STEAM, StrangeSteamStrategy);
}
