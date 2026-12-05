//! port of core/abilities/defend-order.ts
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

pub struct DefendOrderStrategy;

impl AbilityStrategy for DefendOrderStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of defend-order.ts:DefendOrderStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let combee = crate::models::pokemon_factory::create_pokemon_from_name(sim, Pkm::COMBEE);
        let coord = crate::core::pokemon_state::get_nearest_available_place_coordinates(sim, pokemon, None);
        if let Some(c) = coord {
            if let Some(p) = pokemon.player(sim) {
                let s = Pkm::COMBEE.as_str().to_string();
                if !sim.players[p].pokemons_played.contains(&s) {
                    sim.players[p].pokemons_played.push(s);
                }
            }
            let team = sim[pokemon].team;
            sim.add_pokemon(combee, c.x, c.y, team, true, false);
        }
        let shield = by_stars(&[10.0, 20.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
        let mut nb_combee_allies = 0.0;
        board_for_each(sim, |sim, _x, _y, p| {
            if let Some(p) = p {
                if sim[p].team == sim[pokemon].team && sim[p].name == Pkm::COMBEE {
                    p.add_shield(sim, shield, pokemon, 1.0, crit);
                    nb_combee_allies += 1.0;
                }
            }
        });
        pokemon.add_shield(sim, shield + nb_combee_allies * shield, pokemon, 1.0, crit);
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
    r.add(Ability::DEFEND_ORDER, DefendOrderStrategy);
}
