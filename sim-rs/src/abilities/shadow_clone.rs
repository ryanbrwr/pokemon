//! port of core/abilities/shadow-clone.ts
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

pub struct ShadowCloneStrategy;

impl AbilityStrategy for ShadowCloneStrategy {
    // port of shadow-clone.ts:ShadowCloneStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let spawn_position = sim.board.get_closest_available_place(sim[pokemon].position_x, sim[pokemon].position_y);
        if let Some(sp) = spawn_position {
            let emotion = sim.pokemons[sim[pokemon].ref_to_board_pokemon.0 as usize].emotion.clone();
            let (name, shiny) = (sim[pokemon].name, sim[pokemon].shiny);
            let p = crate::models::pokemon_factory::create_pokemon_from_name_custom(sim, name, shiny, &emotion);
            let mut item_stolen: Option<Item> = None;
            if sim[target].items.size() > 0 {
                let items: Vec<Item> = sim[target].items.values().into_iter().filter(|i| !ABSORBED_ITEMS.contains(i)).collect();
                item_stolen = sim.pick_random_in(&items);
                if let Some(it) = item_stolen {
                    target.remove_item(sim, it, false);
                } else {
                    sim.unsupported("ability:SHADOW_CLONE:removeItem(undefined)");
                }
            }
            let team = sim[pokemon].team;
            let clone = sim.add_pokemon(p, sp.x, sp.y, team, true, false);
            let hp_pct = by_stars(&[0.5, 0.5, 0.9, 1.2], sim[pokemon].stars, 1.2);
            sim[clone].max_hp = at_least(
                1.0,
                js::ceil(hp_pct * sim[pokemon].max_hp * (1.0 + sim[pokemon].ap / 100.0) * if crit { sim[pokemon].crit_power } else { 1.0 }),
            );
            sim[clone].hp = sim[clone].max_hp;
            if let Some(it) = item_stolen {
                clone.add_item(sim, it, false);
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SHADOW_CLONE, ShadowCloneStrategy);
}
