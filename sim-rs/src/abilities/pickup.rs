//! port of core/abilities/pickup.ts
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
use crate::models::player;

pub struct PickupStrategy;

impl AbilityStrategy for PickupStrategy {
    // port of pickup.ts:PickupStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 60.0, 120.0, 240.0], sim[pokemon].stars, 240.0);
        if sim[target].items.size() > 0 && sim[pokemon].items.size() < 3 {
            if let Some(item) = sim[target].items.values().first().copied() {
                let removed = target.remove_item(sim, item, false);
                if removed {
                    pokemon.add_item(sim, item, false);
                }
            }
        } else if let Some(tp) = target.player(sim) {
            let money_stolen = js::at_most(sim.players[tp].money, sim[pokemon].stars);
            player::add_money(sim, tp, -money_stolen, false, Some(target));
            if let Some(pp) = pokemon.player(sim) {
                player::add_money(sim, pp, money_stolen, true, Some(pokemon));
                sim[pokemon].count.money_count += money_stolen;
            }
        }
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PICKUP, PickupStrategy);
}
