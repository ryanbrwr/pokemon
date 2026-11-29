//! port of core/abilities/terrain-pulse.ts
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

pub struct TerrainPulseStrategy;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Field {
    Fairy,
    Electric,
    Grass,
    Psychic,
}

// getFieldEffect: first of [fairyField, electricField, grassField, psychicField] that is set
fn get_field_effect(sim: &Simulation, pkm: Eid) -> Option<Field> {
    let s = &sim[pkm].status;
    if s.fairy_field {
        Some(Field::Fairy)
    } else if s.electric_field {
        Some(Field::Electric)
    } else if s.grass_field {
        Some(Field::Grass)
    } else if s.psychic_field {
        Some(Field::Psychic)
    } else {
        None
    }
}

impl AbilityStrategy for TerrainPulseStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of terrain-pulse.ts:TerrainPulseStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        if get_field_effect(sim, pokemon).is_none() {
            sim[pokemon].status.grass_field = true;
        }
        // insertion-ordered maps
        let mut adjacent_fields_by_pkm: Vec<(Eid, Vec<Field>)> = vec![];
        let mut pokemons_with_field: Vec<(Eid, Option<Field>)> = vec![];
        fn set_field(m: &mut Vec<(Eid, Option<Field>)>, k: Eid, v: Option<Field>) {
            if let Some(e) = m.iter_mut().find(|e| e.0 == k) {
                e.1 = v;
            } else {
                m.push((k, v));
            }
        }

        // 1. collect adjacent fields
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                let Some(entity) = sim.board.get_entity_on_cell(x, y) else { continue };
                if sim[entity].team != sim[pokemon].team {
                    continue;
                }
                let Some(active_field) = get_field_effect(sim, entity) else { continue };
                set_field(&mut pokemons_with_field, entity, Some(active_field));
                let eteam = sim[entity].team;
                let allies: Vec<Eid> = sim
                    .board
                    .get_adjacent_cells(x, y, false)
                    .into_iter()
                    .filter_map(|c| c.value)
                    .filter(|e| sim[*e].team == eteam && get_field_effect(sim, *e).is_none())
                    .collect();
                for ally in allies {
                    if let Some(e) = adjacent_fields_by_pkm.iter_mut().find(|e| e.0 == ally) {
                        if !e.1.contains(&active_field) {
                            e.1.push(active_field);
                        }
                    } else {
                        adjacent_fields_by_pkm.push((ally, vec![active_field]));
                    }
                }
            }
        }

        // 2. propagate fields
        for (pkm, fields) in adjacent_fields_by_pkm {
            let field = sim.pick_random_in(&fields);
            match field {
                Some(Field::Fairy) => status::add_fairy_field(sim, pkm),
                Some(Field::Electric) => status::add_electric_field(sim, pkm),
                Some(Field::Grass) => status::add_grass_field(sim, pkm),
                Some(Field::Psychic) => status::add_psychic_field(sim, pkm),
                None => {}
            }
            let f = get_field_effect(sim, pkm);
            set_field(&mut pokemons_with_field, pkm, f);
        }

        // 3. trigger additional field effects
        let stars = sim[pokemon].stars;
        for (pkm, field) in pokemons_with_field {
            match field {
                Some(Field::Grass) => {
                    let heal = by_stars(&[0.05, 0.07, 0.1, 0.15], stars, 0.15);
                    let v = heal * sim[pkm].max_hp;
                    pkm.handle_heal(sim, v, pokemon, 1.0, crit);
                }
                Some(Field::Electric) => {
                    let speed_buff = by_stars(&[10.0, 12.0, 15.0, 20.0], stars, 20.0);
                    pkm.add_speed(sim, speed_buff, pokemon, 1.0, crit, false);
                }
                Some(Field::Psychic) => {
                    let pp_gain = by_stars(&[10.0, 12.0, 15.0, 20.0], stars, 20.0);
                    pkm.add_pp(sim, pp_gain, pokemon, 1.0, crit);
                }
                Some(Field::Fairy) => {
                    let shield_percent = by_stars(&[0.05, 0.07, 0.1, 0.15], stars, 0.15);
                    let v = shield_percent * sim[pkm].max_hp;
                    pkm.add_shield(sim, v, pokemon, 1.0, crit);
                }
                None => {}
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TERRAIN_PULSE, TerrainPulseStrategy);
}
