//! port of core/abilities/feather-dance.ts
#![allow(unused_imports)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, at_least, at_most, by_stars};
use crate::models::status;

pub struct FeatherDanceStrategy;

#[derive(Clone, Copy, PartialEq)]
enum Feather {
    Health,
    Muscle,
    Resist,
    Genius,
    Clever,
    Swift,
    Pretty,
}

const FEATHERS: [Feather; 7] = [Feather::Health, Feather::Muscle, Feather::Resist, Feather::Genius, Feather::Clever, Feather::Swift, Feather::Pretty];

impl AbilityStrategy for FeatherDanceStrategy {
    // port of feather-dance.ts:FeatherDanceStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let feather_count = by_stars(&[8.0, 10.0, 12.0, 24.0], sim[pokemon].stars, 24.0) as i32;
        let (px, py, team) = (sim[pokemon].position_x, sim[pokemon].position_y, sim[pokemon].team);
        let landing_place = match board::get_farthest_target_coordinate_available_place(sim, pokemon, true) {
            Some(t) => Some((t.x, t.y)),
            None => sim.board.get_safe_place_away_from(px, py, Some(team), None).map(|c| (c.x, c.y)),
        };
        if let Some((lx, ly)) = landing_place {
            let path_cells = sim.board.get_cells_between(px, py, lx, ly);
            pokemon.move_to(sim, lx, ly, false);
            // Distribute feathers to allies on the identified cells
            for _ in 0..feather_count {
                let feather = sim.pick_random_in(&FEATHERS).unwrap();
                let cell = sim.pick_random_in(&path_cells).unwrap();
                // Find entity on this cell to apply the effect
                if let Some(ft) = cell.value {
                    let cmd = SimulationCommand::delayed(
                        move |sim: &mut Simulation| {
                            let sign = if sim[ft].team == sim[pokemon].team { 1.0 } else { -1.0 };
                            match feather {
                                Feather::Health => {
                                    if sign == 1.0 {
                                        ft.handle_heal(sim, sign * 20.0, pokemon, 1.0, crit);
                                    } else {
                                        ft.handle_special_damage(sim, 20.0, AttackType::SPECIAL, Some(pokemon), crit, true);
                                    }
                                }
                                Feather::Muscle => ft.add_attack(sim, sign * 4.0, pokemon, 1.0, crit, false),
                                Feather::Resist => ft.add_defense(sim, sign * 4.0, pokemon, 1.0, crit, false),
                                Feather::Genius => ft.add_ability_power(sim, sign * 10.0, pokemon, 1.0, crit, false),
                                Feather::Clever => ft.add_special_defense(sim, sign * 4.0, pokemon, 1.0, crit, false),
                                Feather::Swift => ft.add_speed(sim, sign * 10.0, pokemon, 1.0, crit, false),
                                Feather::Pretty => ft.add_luck(sim, sign * 10.0, pokemon, 1.0, crit, false),
                            }
                        },
                        1000.0,
                    );
                    sim[pokemon].commands.push(cmd);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FEATHER_DANCE, FeatherDanceStrategy);
}
