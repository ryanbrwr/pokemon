//! port of core/abilities/time-travel.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
#[allow(unused_imports)]
use crate::core::simulation_command::SimulationCommand;
#[allow(unused_imports)]
use crate::enums::*;
#[allow(unused_imports)]
use crate::js::{self, by_stars};
#[allow(unused_imports)]
use crate::models::status;

pub struct TimeTravelStrategy;

impl AbilityStrategy for TimeTravelStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of time-travel.ts:TimeTravelStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let heal = by_stars(&[25.0, 25.0, 25.0, 50.0], sim[pokemon].stars, 50.0);
        board_for_each(sim, |sim, _x, _y, ally| {
            if let Some(ally) = ally {
                if sim[pokemon].team == sim[ally].team {
                    ally.handle_heal(sim, heal, pokemon, 1.0, crit);
                    status::clear_negative_status(sim, ally, Some(pokemon));
                }
            }
        });
        if let Some(p) = pokemon.player(sim) {
            let has_partner = !sim.players[p].double_up_partner_id.is_empty();
            if !pokemon.is_ghost_opponent(sim) && sim.players[p].life < 100.0 && sim[pokemon].passive == Passive::CELEBI && (!has_partner || sim[pokemon].count.ult == 1.0) {
                sim.players[p].life += 1.0;
                pokemon.add_stack(sim, 1.0);
                if has_partner {
                    // room.state.players.get(player.doubleUpPartnerId)
                    let partner = sim.hooks.clone().and_then(|h| h.double_up_partner(sim, p));
                    if let Some(partner) = partner {
                        let pl = &mut sim.players[partner];
                        pl.life = crate::js::at_most(100.0, pl.life + 1.0);
                    }
                }
            }
        }
    }
}

/// `board.forEach((x, y, value) => ...)`: reads the cells live, row-major.
#[allow(dead_code)]
fn board_for_each(sim: &mut Simulation, mut f: impl FnMut(&mut Simulation, i32, i32, Option<Eid>)) {
    let (rows, cols) = (sim.board.rows, sim.board.columns);
    for y in 0..rows {
        for x in 0..cols {
            let v = sim.board.cells[(cols * y + x) as usize];
            f(sim, x, y, v);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TIME_TRAVEL, TimeTravelStrategy);
}
