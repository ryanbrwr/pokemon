//! The `simulation.room.*` / `room.state.*` callbacks fight code makes into the game room
//! (GAME.md core request R1). `Simulation::hooks == None` is the combat oracle's mock room: every
//! default method below reproduces that mock exactly (no-ops, `null`), so the standalone combat
//! engine is unchanged. The game installs its implementation for the duration of its fight updates.

use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Item, Pkm};

/// `room.spawnOnBench(player, pkm, anim)` animation argument
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnAnim {
    Spawn,
    Fishing,
    Nest,
}

/// upstream `GameMode` (room.state.gameMode)
pub use crate::game::enums::GameMode;

#[allow(unused_variables)]
pub trait RoomHooks {
    /// game-room.ts:spawnOnBench(player, pkm, anim) (order-up, hidden-power F)
    fn spawn_on_bench(&self, sim: &mut Simulation, player: usize, pkm: Option<Pkm>, anim: SpawnAnim) {}
    /// game-room.ts:checkEvolutionsAfterPokemonAcquired(playerId) (hidden-power ?/QM)
    fn check_evolutions_after_pokemon_acquired(&self, sim: &mut Simulation, player: usize) -> bool {
        false
    }
    /// shop.ts:pickFish(player, rod, state) (hidden-power F); the mock returns null
    fn pick_fish(&self, sim: &mut Simulation, player: usize, rod: Item) -> Option<Pkm> {
        None
    }
    /// shop.ts:magnetPull(meltan, player) (magnet-pull); the mock returns null
    fn magnet_pull(&self, sim: &mut Simulation, meltan: Eid, player: usize) -> Option<Pkm> {
        None
    }
    /// `player.spawnWanderingPokemon(...)` from fight code, after the id/shiny draws happened in core
    /// (magnet-pull, completeMissionOrder); the combat engine does not model wanderers
    fn wandering_pokemon_spawned(&self, sim: &mut Simulation, player: usize, id: &str, pkm: Option<Pkm>, shiny: bool) {}
    /// player.ts:transformPokemon uses the trainer's collection and the game's item and acquisition hooks.
    fn transform_pokemon(&self, sim: &mut Simulation, seat: usize, pokemon: crate::models::pokemon::Pid, name: Pkm) -> Option<crate::models::pokemon::Pid> { None }
    /// player.gameStats.rerollCount for REPEAT_BALL. Standalone player states start at zero.
    fn reroll_count(&self, seat: usize) -> f64 { 0.0 }
    /// player.ts:collectMulch from a flora death during combat.
    fn collect_mulch(&self, sim: &mut Simulation, player: usize, amount: f64) {}
    /// `player.goldenEggChance += amount` from fight code (RAINBOW_BEAN with BABY active).
    fn add_golden_egg_chance(&self, sim: &mut Simulation, player: usize, amount: f64) {}
    /// `player.unownReminiscences++` (hidden-power.ts, an Unown casting from the player's board)
    fn add_unown_reminiscence(&self, sim: &mut Simulation, player: usize) {}
    /// player.ts:completeMissionOrder reward timer can outlive the fight.
    fn schedule_mission_reward(&self, _sim: &mut Simulation, _player: usize) -> bool {
        false
    }
    /// `room.state.players.get(player.doubleUpPartnerId)` (time-travel)
    fn double_up_partner(&self, sim: &Simulation, player: usize) -> Option<usize> {
        None
    }
    /// end of core/simulation.ts:onFinish (battle results + `room.rankPlayers()`)
    fn after_on_finish(&self, sim: &mut Simulation) {}
}

/// Call a hook if installed: `with_hooks(sim, |h, sim| h.after_on_finish(sim))`.
pub fn with_hooks<R>(sim: &mut Simulation, default: R, f: impl FnOnce(&dyn RoomHooks, &mut Simulation) -> R) -> R {
    match sim.hooks.clone() {
        Some(h) => f(h.as_ref(), sim),
        None => default,
    }
}
