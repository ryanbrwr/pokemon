//! Game side of a fight: building the `Simulation`s of a round, the parts of
//! core/simulation.ts:onFinish/stop that the combat core does not do, and the room callbacks
//! fights make (`RoomHooks`, proposed core trait — GAME.md §3.3).
//! Owner: batch `phase` (see game-batches.json).

use crate::core::simulation::{Room, Simulation};
use crate::enums::*;
use crate::game::enums::*;
use crate::game::lockstep::{self, Fight};
use crate::game::{Game, Seat};
use crate::models::pokemon::Pid;

/// `new Simulation(id, room, bluePlayer, redPlayer | {id:"pve", board}, stageLevel, weather,
/// ghost)`: allocates the `Fight` (id = `crypto.randomUUID()` drawn by the caller, in upstream
/// order), appends it to `g.fights` (`state.simulations.set`) and runs the core constructor
/// with the shared state swapped in. Returns the fight index.
pub fn create_fight(g: &mut Game, id: String, blue: Seat, red: Option<Seat>, red_board_player: usize, weather: Weather, ghost: bool) -> usize {
    let stage_level = g.state.stage_level;
    let room = Room { stage_level, special_game_rule: g.state.special_game_rule, light_x: g.state.light_x as i32, light_y: g.state.light_y as i32 };
    let mut sim = Simulation::blank(0, room); // its own rng is never used: the world's is swapped in
    sim.game_mode = g.state.game_mode;
    if g.seats() > 0 {
        sim.hooks = Some(std::rc::Rc::new(super::room_hooks::GameRoomHooks));
    }
    g.fights.push(Fight { id: id.clone(), sim, blue, red, red_board_player, ghost, results_done: false, stopped: false });
    let idx = g.fights.len() - 1;
    lockstep::with_fight(g, idx, |sim| sim.construct(&id, blue, red, red_board_player, stage_level, weather, ghost));
    idx
}

/// `{ id: "pve", board: pveBoard }`: a core `Player` with id "pve" whose `board` holds the PvE
/// models, appended to `world.players` WITHOUT drawing (core `Player::new` replays the
/// constructor's draws, which the PvE object literal does not do). Removed by
/// `clear_pve_pseudo_players` when `state.simulations.clear()` runs.
pub fn pve_pseudo_player(g: &mut Game, board: &[Pid]) -> usize {
    crate::models::player::Player::pseudo(&mut g.world, "pve", board)
}

/// Drop PvE pseudo players (indices >= seats) — part of `state.simulations.clear()`.
pub fn clear_pve_pseudo_players(g: &mut Game) {
    let seats = g.seats();
    g.world.players.truncate(seats);
}

/// `simulation.start()` (also the delayed `setTimeout(() => { simulationPaused = false;
/// simulation.start() }, 2500)` of PvP rounds).
pub fn start(g: &mut Game, idx: usize) {
    g.room.last_fight_start = g.clock.current_time;
    lockstep::with_fight(g, idx, |sim| sim.start());
}

/// The part of core/simulation.ts:onFinish that the combat core skips (it does winner, HOP
/// timers, money and life): addBattleResult, streak, LEADERS_CREST transfer,
/// gameStats.totalPlayerDamageDealt + MISSION_ORDER_RED, weather rock collection,
/// DOUBLE_UP life rule, `room.rankPlayers()`. Sets `results_done`.
pub fn battle_results(g: &mut Game, idx: usize) {
    g.fights[idx].results_done = true;
    crate::game::room::rank_players(g);
}

/// core/simulation.ts:onFinish for a fight still running when the phase timer ends
/// (stopFightingPhase): core `on_finish` + `battle_results`.
pub fn finish(g: &mut Game, idx: usize) {
    lockstep::with_fight(g, idx, |sim| sim.on_finish());
    if !g.fights[idx].results_done {
        battle_results(g, idx);
    }
}

/// core/simulation.ts:stop (teams cleared, weather NEUTRAL, winnerId "")
pub fn stop(g: &mut Game, idx: usize) {
    g.fights[idx].stopped = true;
    lockstep::with_fight(g, idx, |sim| sim.stop());
}

/// player.ts:updateGameStats reads `state.simulations.get(simulationId).entities`.
pub fn fight_of(g: &Game, seat: Seat) -> Option<usize> {
    let sid = &g.world.players[seat].simulation_id;
    g.fights.iter().position(|f| &f.id == sid)
}
