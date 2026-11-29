//! Lockstep fights on ONE shared Math.random stream (GAME.md §3).
//!
//! FROZEN framework (implemented). In a live room the fights of a round are `Simulation`s that
//! share the process: `Math.random`, `crypto.randomUUID`, the `Player` objects (money, items,
//! board models), module-level effect singletons and `room.clock`. OnUpdateCommand updates them
//! one after the other in `state.simulations` order, tick by tick.
//!
//! The core `Simulation` owns those things by value (`rng`, `uuid_counter`, `players`,
//! `pokemons`, `singletons`, `unsupported_features`). The game keeps the one true copy in
//! `g.world` and, for every call into a fight, swaps them into that fight's `Simulation` and back
//! (`std::mem::swap`: O(1), no copies), so the fight code sees exactly the shared process state
//! and every draw lands on the shared stream in upstream order. No core change is needed for
//! this; GAME.md §3.3 lists what the core must add for room callbacks (spawnOnBench, pickFish,
//! magnetPull, partner lookups) and game mode.
//!
//! After every call the fight's queued `set_timeout`s are moved into the game clock (same order,
//! same remaining delay), because upstream fight timers are `room.clock` timers.

use crate::core::simulation::Simulation;
use crate::game::{Game, Seat};

/// One entry of `state.simulations`.
pub struct Fight {
    /// `simulation.id` (crypto.randomUUID at initializeFightingPhase)
    pub id: String,
    pub sim: Simulation,
    pub blue: Seat,
    /// `None` for PvE
    pub red: Option<Seat>,
    /// `world.players` index whose `board` is the red side (a PvE pseudo player for PvE rounds)
    pub red_board_player: usize,
    pub ghost: bool,
    /// game-side part of `simulation.onFinish` already applied (fight::battle_results)
    pub results_done: bool,
    /// `simulation.stop()` already ran
    pub stopped: bool,
}

/// Swap the process-shared state between the world and a fight (call twice to undo).
pub fn swap_shared(world: &mut Simulation, fight: &mut Simulation) {
    std::mem::swap(&mut world.rng, &mut fight.rng);
    std::mem::swap(&mut world.uuid_counter, &mut fight.uuid_counter);
    std::mem::swap(&mut world.players, &mut fight.players);
    std::mem::swap(&mut world.pokemons, &mut fight.pokemons);
    std::mem::swap(&mut world.singletons, &mut fight.singletons);
    std::mem::swap(&mut world.unsupported_features, &mut fight.unsupported_features);
}

/// Run `f` on fight `idx` with the shared state swapped in; afterwards move its timers to the
/// game clock. `sim.elapsed` follows the game clock (Date.now() = 1.8e12 + clock ms) and
/// `sim.room_time` mirrors `state.time` (both are read by fight code).
pub fn with_fight<R>(g: &mut Game, idx: usize, f: impl FnOnce(&mut Simulation) -> R) -> R {
    let fight = &mut g.fights[idx];
    fight.sim.elapsed = g.clock.current_time - g.room.last_fight_start;
    fight.sim.room_time = g.state.time;
    swap_shared(&mut g.world, &mut fight.sim);
    let result = if fight.sim.hooks.is_some() {
        // Move the active simulation out, so room callbacks can borrow the entire game
        // without aliasing the fight being updated. Reuse the same slot across ticks.
        let mut active = g.room.spare_sim.take().unwrap_or_else(|| Box::new(Simulation::blank(0, fight.sim.room.clone())));
        std::mem::swap(&mut *active, &mut fight.sim);
        let result = super::room_hooks::ACTIVE_GAME.set(g, || f(&mut active));
        std::mem::swap(&mut *active, &mut g.fights[idx].sim);
        g.room.spare_sim = Some(active);
        result
    } else {
        f(&mut fight.sim)
    };
    let fight = &mut g.fights[idx];
    swap_shared(&mut g.world, &mut fight.sim);
    drain_fight_timers(&mut g.clock, fight);
    result
}

/// Move `fight.sim.timers` (pushed by core `set_timeout`, `at` = elapsed + delay) into the game
/// clock in push order with the same remaining delay.
pub fn drain_fight_timers(clock: &mut crate::game::Clock, fight: &mut Fight) {
    if fight.sim.timers.is_empty() {
        return;
    }
    let elapsed = fight.sim.elapsed;
    for t in std::mem::take(&mut fight.sim.timers) {
        clock.set_fight_timeout(&fight.id, t.at - elapsed, t.run);
    }
}

/// A fight timer came due on the game clock. Upstream closures keep running after
/// `simulation.stop()` (they hold the entity), so the fight is looked up by id; once
/// `state.simulations.clear()` dropped it the timer is a no-op (it can only touch dropped entities).
pub fn run_fight_timer(g: &mut Game, fight: &str, run: Box<dyn FnOnce(&mut Simulation)>) {
    if let Some(idx) = g.fights.iter().position(|f| f.id == fight) {
        with_fight(g, idx, move |sim| run(sim));
    }
}

/// OnUpdateCommand, FIGHT branch: `state.simulations.forEach(s => { if (!s.finished) { if
/// (s.started) s.update(dt); everySimulationFinished = false } })`. Returns
/// `everySimulationFinished`. A fight whose `onFinish` ran inside `update` gets the game-side
/// remainder of onFinish right after its update (`fight::battle_results`; none of it draws RNG
/// or ids, so running it after the rest of that update is equivalent).
pub fn update_fights(g: &mut Game, dt: f64) -> bool {
    let mut every_simulation_finished = true;
    let mut i = 0;
    while i < g.fights.len() {
        if !g.fights[i].sim.finished {
            if g.fights[i].sim.started {
                with_fight(g, i, |sim| {
                    sim.tick += 1;
                    sim.update(dt);
                });
                if g.fights[i].sim.finished && !g.fights[i].results_done {
                    crate::game::fight::battle_results(g, i);
                }
            }
            every_simulation_finished = false;
        }
        i += 1;
    }
    every_simulation_finished
}
