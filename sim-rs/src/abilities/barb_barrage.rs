//! port of core/abilities/barb-barrage.ts
#![allow(unused_imports)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::{Simulation, BOARD_HEIGHT, BOARD_WIDTH};
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, by_stars};
use crate::models::status;

pub struct BarbBarrageStrategy;

impl AbilityStrategy for BarbBarrageStrategy {
    // port of barb-barrage.ts:BarbBarrageStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[15.0, 30.0, 45.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        let opponent_team = if sim[pokemon].team == Team::BLUE_TEAM { Team::RED_TEAM } else { Team::BLUE_TEAM };
        let most_surrounded = pokemon_state::get_most_surrounded_coordinate_available_place(sim, opponent_team);
        let mut enemies_hit: Vec<Eid> = vec![];
        if let Some((x, y)) = most_surrounded {
            pokemon.move_to(sim, x, y, false);
            let team = sim[pokemon].team;
            enemies_hit = sim.board.get_adjacent_cells(x, y, false).iter().filter_map(|v| v.value).filter(|v| sim[*v].team != team).collect();
        }
        if enemies_hit.is_empty() {
            enemies_hit.push(target); // ensure to at least hit current target
        }
        for v in enemies_hit {
            status::trigger_poison(sim, v, 3000.0, Some(pokemon));
            v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BARB_BARRAGE, BarbBarrageStrategy);
}
