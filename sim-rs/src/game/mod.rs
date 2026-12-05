//! Whole-game port (everything around combat): GameRoom, phase machine, shop/pool, player
//! economy, evolutions, matchmaking, PvE, carousel/town mini-game, side systems.
//! See `sim-rs/GAME.md` for the contract (conventions, lockstep fights, ownership, batches).
//!
//! FROZEN FRAMEWORK FILES (owned by the integrator; porters never edit them, they request changes):
//! `mod.rs`, `state.rs`, `enums.rs`, `lockstep.rs`, `clock.rs`, `commands/mod.rs`, `io/decision.rs`.
//! Every other file is owned by exactly one batch (see `sim-rs/game-batches.json`); the owning
//! batch replaces stub bodies, keeping the public signatures.
//!
//! Conventions (same as PORTING.md): f64 numbers, `crate::js` helpers, one `Math.random()` = one
//! `g.world.rng.next()` in upstream order, insertion-ordered maps, `crypto.randomUUID()` =
//! `g.world.next_uuid()`. Every function takes `g: &mut Game`; players are seat indices
//! (`usize`, the same index in `g.world.players` and `g.state.players`), board Pokemon are `Pid`s
//! into `g.world.pokemons`.
#![allow(dead_code, unused_variables, unused_imports, clippy::new_without_default)]

pub mod clock;
pub mod commands;
pub mod data;
pub mod driver;
pub mod enums;
pub mod evolution;
pub mod fight;
pub mod io;
pub mod lockstep;
pub(crate) mod live_tick;
pub mod matchmaking;
pub mod mini_game;
pub mod models;
pub mod pokemon;
pub mod pools;
pub mod atlas;
pub mod precomputed;
pub mod pve;
pub mod room;
mod room_hooks;
pub mod shop;
pub mod side;
pub mod state;
#[cfg(test)]
mod tests;
pub mod utils;

use crate::core::simulation::{Room, Simulation};
use crate::enums::SpecialGameRule;

pub use clock::Clock;
pub use lockstep::Fight;
pub use state::GameState;

/// Seat index: `g.world.players[i]` (combat-relevant fields, core struct) and
/// `g.state.players[i]` (game-only fields) describe the same upstream `Player`.
pub type Seat = usize;

/// The whole room: upstream `GameRoom` + `room.state` + `room.clock` + `state.simulations`.
pub struct Game {
    /// The arena owner and global process state shared by the game and every fight:
    /// `rng` (Math.random), `uuid_counter` (crypto.randomUUID), `players` (core `Player`, one per
    /// seat, plus temporary PvE pseudo players during a fight round), `pokemons` (board model
    /// arena, never compacted: `Pid`s are stable), `singletons` (module-level effect instances),
    /// `unsupported_features`. Never `update`d itself: fights borrow its shared fields through
    /// `lockstep::with_fight`.
    pub world: Simulation,
    /// `room.state` minus the parts that live in `world` (see state.rs).
    pub state: GameState,
    /// `room.clock` (colyseus ClockTimer semantics, see clock.rs).
    pub clock: Clock,
    /// `state.simulations` in MapSchema insertion order (cleared by initializeFightingPhase).
    pub fights: Vec<Fight>,
    /// GameRoom fields that are not schema state.
    pub room: RoomFields,
}

/// game-room.ts instance fields.
#[derive(Default)]
pub struct RoomFields {
    /// Last full-match policy item-effects table selected for this room.
    pub policy_item_round: f64,
    /// Reusable empty simulation while an active fight calls back into the room.
    spare_sim: Option<Box<Simulation>>,
    /// ReplayRoom.pickChoice ordinals and replacements for the current engine event.
    pub nested_choices: std::collections::HashMap<usize, Vec<(String, String, usize, bool)>>,
    pub nested_ordinal: usize,
    /// game-parity/common.ts clock.fightStart
    pub last_fight_start: f64,
    pub additional_uncommon_pool: Vec<crate::enums::Pkm>,
    pub additional_rare_pool: Vec<crate::enums::Pkm>,
    pub additional_epic_pool: Vec<crate::enums::Pkm>,
    pub mini_game: mini_game::MiniGame,
    /// `pendingGivingInProgress` (recursion guard of givePendingPokemons)
    pub pending_giving_in_progress: Vec<Seat>,
}

impl Game {
    /// An empty room around a seeded world (no players yet). `room::on_create` fills it.
    pub fn blank(seed: i32, special_game_rule: Option<SpecialGameRule>) -> Game {
        let room = Room { stage_level: 0.0, special_game_rule, light_x: 3, light_y: 2 };
        Game {
            world: Simulation::blank(seed, room),
            state: GameState::default(),
            clock: Clock::default(),
            fights: vec![],
            room: RoomFields::default(),
        }
    }

    /// Record that the game reached logic that is not ported yet (`game:<file>:<fn>[:detail]`),
    /// then the caller behaves as a no-op. Never panics.
    pub fn unsupported(&mut self, feature: &str) {
        self.world.unsupported(feature);
    }

    /// `Math.random()`
    pub fn random(&mut self) -> f64 {
        self.world.rng.next()
    }

    /// `crypto.randomUUID()` (counter shared with fights: "u00001", ...)
    pub fn next_uuid(&mut self) -> String {
        self.world.next_uuid()
    }

    /// Number of seats (real players); `world.players` may hold PvE pseudo players after them.
    pub fn seats(&self) -> usize {
        self.state.players.len()
    }

    /// `state.players.get(id)`
    pub fn seat_of(&self, id: &str) -> Option<Seat> {
        (0..self.seats()).find(|&i| self.world.players[i].id == id)
    }
}

impl Default for Game {
    fn default() -> Self {
        Game::blank(0, None)
    }
}
