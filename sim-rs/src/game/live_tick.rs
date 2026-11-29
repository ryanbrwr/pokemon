//! Fleet-side timing of an explicitly advanced headless TrainingRoom.
use crate::game::{
    Game, clock,
    commands::{self, Command},
    enums::GamePhaseState,
};
use serde_json::{Value, json};

// port of full-match/room.ts:TrainingRoom.tick after preparation and town policy actions.
pub fn tick(
    g: &mut Game,
    dt: f64,
    fast_fight: bool,
    requested_advance: bool,
    mut town_ticks: f64,
) -> Value {
    let phase = g.state.phase;
    let stage = g.state.stage_level;
    let mut transition = false;
    let waiting = !requested_advance
        && (phase == GamePhaseState::PICK || (phase == GamePhaseState::TOWN && town_ticks <= 0.));
    if requested_advance {
        g.state.time = -1.;
    }
    if !waiting {
        let tempo = if fast_fight { 22 } else { 12 };
        for i in 0..tempo {
            if g.state.phase == GamePhaseState::TOWN {
                if town_ticks > 0. {
                    town_ticks -= dt;
                } else if i > 0 {
                    break;
                }
            }
            clock::advance(g, dt);
            if g.state.simulation_paused {
                break;
            }
            commands::dispatch(g, Command::Update { delta_time: dt });
            if phase != g.state.phase
                || stage != g.state.stage_level
                || g.state.simulation_paused
                || g.state.game_finished
            {
                transition = true;
                break;
            }
        }
    }
    json!({"phase": g.state.phase as i32, "stage": g.state.stage_level, "time": g.state.time,
           "gameFinished": g.state.game_finished, "paused": g.state.simulation_paused,
           "townTicks": town_ticks, "transition": transition})
}
