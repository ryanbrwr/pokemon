//! port of core/abilities/fusion-bolt.ts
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

pub struct FusionBoltStrategy;

impl AbilityStrategy for FusionBoltStrategy {
    // port of fusion-bolt.ts:FusionBoltStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let electric_level = pokemon.player(sim).map(|p| sim.players[p].synergy(Synergy::ELECTRIC)).unwrap_or(0.0);
        let stars = sim[pokemon].stars;
        let damage = by_stars(&[30.0, 40.0, 50.0, 100.0], stars, 100.0) + electric_level * by_stars(&[10.0, 10.0, 10.0, 20.0], stars, 20.0);
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                let cells = sim.board.get_adjacent_cells(sim[target].position_x, sim[target].position_y, true);
                for cell in cells {
                    if let Some(v) = cell.value {
                        if sim[v].team != sim[pokemon].team {
                            v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        }
                    }
                }
            },
            250.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FUSION_BOLT, FusionBoltStrategy);
}
