//! port of core/abilities/darkest-lariat.ts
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

pub struct DarkestLariatStrategy;

impl AbilityStrategy for DarkestLariatStrategy {
    // port of darkest-lariat.ts:DarkestLariatStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let hits = js::round((1.0 + 0.01 * sim[pokemon].speed) * 3.0);
        status::trigger_flinch(sim, target, 1000.0, Some(pokemon));
        let mut i = 0.0;
        while i < hits {
            let cmd = SimulationCommand::delayed(
                move |sim: &mut Simulation| {
                    if sim[target].hp > 0.0 {
                        let damage = by_stars(&[1.0, 1.0, 1.0, 2.0], sim[pokemon].stars, 2.0) * sim[pokemon].atk;
                        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        if sim[pokemon].effects.has(EffectEnum::WILDFIRE) {
                            pokemon.add_attack(sim, crate::data::config_at("synergies", "FIRE_ATK_BUFF_PER_SYNERGY_TIER", 2.0), pokemon, 0.0, false, false);
                        } else if sim[pokemon].effects.has(EffectEnum::BLAZE) {
                            pokemon.add_attack(sim, crate::data::config_at("synergies", "FIRE_ATK_BUFF_PER_SYNERGY_TIER", 3.0), pokemon, 0.0, false, false);
                        } else if sim[pokemon].effects.has(EffectEnum::DESOLATE_LAND) {
                            pokemon.add_attack(sim, crate::data::config_at("synergies", "FIRE_ATK_BUFF_PER_SYNERGY_TIER", 4.0), pokemon, 0.0, false, false);
                        }
                    }
                },
                js::round((i * 1000.0) / hits),
            );
            sim[pokemon].commands.push(cmd);
            i += 1.0;
        }
        let dx = sim[target].position_x - sim[pokemon].position_x;
        let dy = sim[target].position_y - sim[pokemon].position_y;
        let free_cell_behind = sim.board.get_closest_available_place(sim[target].position_x + dx, sim[target].position_y + dy);
        if let Some(c) = free_cell_behind {
            pokemon.move_to(sim, c.x, c.y, false);
            pokemon.reset_cooldown(sim, 500.0, None);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DARKEST_LARIAT, DarkestLariatStrategy);
}
