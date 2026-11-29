//! port of core/abilities/magnet-pull.ts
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

pub struct MagnetPullStrategy;

impl AbilityStrategy for MagnetPullStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of magnet-pull.ts:MagnetPullStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        if let Some(player) = pokemon.player(sim) {
            // room.state.shop.magnetPull(pokemon, player) (the oracle's mock returns null, no RNG)
            let random_steel_pkm = crate::core::room_hooks::with_hooks(sim, None, |h, sim| h.magnet_pull(sim, pokemon, player));
            // player.spawnWanderingPokemon({...}) evaluates its default `shiny = chance(0.01)`
            // (one Math.random()), then `const id = crypto.randomUUID()`
            let shiny = sim.chance(0.01, None);
            let id = sim.next_uuid();
            crate::core::room_hooks::with_hooks(sim, (), |h, sim| h.wandering_pokemon_spawned(sim, player, &id, random_steel_pkm, shiny));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MAGNET_PULL, MagnetPullStrategy);
}
