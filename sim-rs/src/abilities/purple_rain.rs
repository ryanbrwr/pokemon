//! port of core/abilities/purple-rain.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::{Simulation, BOARD_HEIGHT, BOARD_WIDTH};
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, Pkm};
use crate::js::{self, by_stars};
use crate::models::pokemon_factory::create_pokemon_from_name;

pub struct PurpleRainStrategy;

impl AbilityStrategy for PurpleRainStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of purple-rain.ts:PurpleRainStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let p = &sim[pokemon];
        let nb_dittos = js::round(by_stars(&[4.0, 6.0, 8.0, 10.0, 12.0], p.stars, f64::NAN) * (1.0 + p.ap / 100.0) * if crit { p.crit_power } else { 1.0 });
        let total_duration = 3000.0;
        let delay_between_dittos = js::round(total_duration / nb_dittos);
        let mut i = 0.0;
        while i < nb_dittos {
            sim.commands.push(SimulationCommand::delayed(
                move |sim| {
                    let mut empty_cells: Vec<(i32, i32)> = vec![];
                    for x in 0..BOARD_WIDTH {
                        for y in 0..BOARD_HEIGHT {
                            if sim.board.get_entity_on_cell(x, y).is_none() {
                                empty_cells.push((x, y));
                            }
                        }
                    }
                    if empty_cells.is_empty() {
                        return;
                    }
                    let (spawn_x, spawn_y) = sim.pick_random_in(&empty_cells).unwrap();
                    // createPokemonFromName(Pkm.DITTO, player): player customs only change shiny/emotion (cosmetic)
                    let ditto_pokemon = create_pokemon_from_name(sim, Pkm::DITTO);
                    sim.pokemons[ditto_pokemon.0 as usize].skill = Ability::AMALGAMATE;
                    let team = sim[pokemon].team;
                    sim.add_pokemon(ditto_pokemon, spawn_x, spawn_y, team, true, false);
                },
                i * delay_between_dittos,
            ));
            i += 1.0;
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PURPLE_RAIN, PurpleRainStrategy);
}
