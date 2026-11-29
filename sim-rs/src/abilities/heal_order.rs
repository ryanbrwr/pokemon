//! port of core/abilities/heal-order.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::pokemon_state;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, Pkm};
use crate::js::by_stars;
use crate::models::pokemon_factory;
use crate::models::status;

pub struct HealOrderStrategy;

impl AbilityStrategy for HealOrderStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of heal-order.ts:HealOrderStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        // Spawn a Combee nearby then user and every Combee heals adjacent allies and clear their negative statuses.
        default_process(sim, pokemon, target, crit, true);
        // createPokemonFromName(Pkm.COMBEE, pokemon.player): player customs only affect shiny/emotion
        let combee = pokemon_factory::create_pokemon_from_name(sim, Pkm::COMBEE);
        let coord = pokemon_state::get_nearest_available_place_coordinates(sim, pokemon, None);
        if let Some(coord) = coord {
            if let Some(p) = pokemon.player(sim) {
                let name = Pkm::COMBEE.as_str().to_string();
                if !sim.players[p].pokemons_played.contains(&name) {
                    sim.players[p].pokemons_played.push(name);
                }
            }
            let team = sim[pokemon].team;
            sim.add_pokemon(combee, coord.x, coord.y, team, true, false);
        }
        let heal = by_stars(&[10.0, 20.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
        // board.forEach reads the cells live
        let (rows, cols) = (sim.board.rows, sim.board.columns);
        for y in 0..rows {
            for x in 0..cols {
                let Some(p) = sim.board.get_entity_on_cell(x, y) else { continue };
                if (sim[p].name == Pkm::COMBEE || p == pokemon) && sim[p].team == sim[pokemon].team {
                    let cells = sim.board.get_adjacent_cells(sim[p].position_x, sim[p].position_y, false);
                    for cell in cells {
                        if let Some(v) = cell.value {
                            if sim[v].team == sim[pokemon].team {
                                v.handle_heal(sim, heal, pokemon, 1.0, crit);
                                status::clear_negative_status(sim, v, Some(pokemon));
                            }
                        }
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HEAL_ORDER, HealOrderStrategy);
}
