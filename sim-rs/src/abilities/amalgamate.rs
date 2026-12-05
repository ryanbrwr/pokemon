//! port of core/abilities/abilities.ts:AmalgamateStrategy
#![allow(unused_imports, unused_variables, unused_mut)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::{Simulation, BOARD_HEIGHT, BOARD_WIDTH};
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, at_least, at_most, by_stars};
use crate::models::status;
use crate::utils::distance::{distance_c, distance_e, distance_m};
use std::rc::Rc;

pub struct AmalgamateStrategy;

impl AbilityStrategy for AmalgamateStrategy {
    // port of abilities.ts:AmalgamateStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        // Merge with the closest other Ditto ally on board, combining their max HP, current HP, ATK, DEF and SPE_DEF.
        let team = sim[pokemon].team;
        let ditto_allies: Vec<Eid> = sim
            .board
            .get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false)
            .into_iter()
            .filter_map(|c| c.value)
            .filter(|v| sim[*v].team == team && sim[*v].name == Pkm::DITTO && *v != pokemon)
            .collect();
        if ditto_allies.is_empty() {
            // performs a regular attack instead
            sim[pokemon].count.attack_count += 1.0;
            let t = crate::core::attacking_state::get_attack_timings(sim, pokemon);
            let Some(target) = target else {
                sim.unsupported("ability:AMALGAMATE:attack-without-target");
                return;
            };
            sim[pokemon].commands.push(SimulationCommand::attack(t.delay_before_shoot + t.travel_time, pokemon, target));
            return;
        }
        let closest_ditto = sim.pick_random_in(&ditto_allies).unwrap();
        let (ditto_absorbing, ditto_merged) = if sim[pokemon].hp > sim[closest_ditto].hp { (pokemon, closest_ditto) } else { (closest_ditto, pokemon) };
        // Perform the amalgamation
        sim[ditto_absorbing].max_hp += sim[ditto_merged].max_hp;
        let hp = sim[ditto_merged].hp;
        ditto_absorbing.handle_heal(sim, hp, ditto_absorbing, 0.0, false);
        let atk = sim[ditto_merged].atk;
        ditto_absorbing.add_attack(sim, atk, pokemon, 0.0, false, false);
        let def = sim[ditto_merged].def;
        ditto_absorbing.add_defense(sim, def, pokemon, 0.0, false, false);
        let spe_def = sim[ditto_merged].spe_def;
        ditto_absorbing.add_special_defense(sim, spe_def, pokemon, 0.0, false, false);
        ditto_merged.handle_special_damage(sim, 9999.0, AttackType::TRUE, None, false, true);
        // if there's another ditto on board with items, try to get them
        while sim[ditto_merged].items.size() > 0 && sim[ditto_absorbing].items.size() < 3 {
            let Some(item_to_transfer) = sim[ditto_merged].items.values().first().copied() else { break };
            ditto_merged.remove_item(sim, item_to_transfer, false);
            ditto_absorbing.add_item(sim, item_to_transfer, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::AMALGAMATE, AmalgamateStrategy);
}
