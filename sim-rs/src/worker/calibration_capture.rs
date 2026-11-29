//! Headless TrainingRoom collector used by the finish-sweep campaign.
use super::{actors::Actors, lobby, metrics::side, validation};
use crate::{
    game::{
        Game,
        clock::Job,
        commands::{Command, dispatch},
        driver::new_game,
        enums::GamePhaseState,
        room::get_team_size,
    },
    training::js_json,
};
use serde_json::{Value, json};
use std::path::Path;
pub fn settings(args: &[String]) -> Result<(&str, i64, &str), String> {
    let arg = |name: &str| args.iter().find_map(|a| a.strip_prefix(name));
    if args.len() != 4 {
        return Err(
            "Usage: --calibration-capture --policy=FILE --seed=N --collect-file=FILE".into(),
        );
    }
    Ok((
        arg("--policy=").ok_or("Missing --policy")?,
        arg("--seed=")
            .and_then(|v| v.parse().ok())
            .ok_or("Missing or invalid --seed")?,
        arg("--collect-file=").ok_or("Missing --collect-file")?,
    ))
}

// collect() yields to microtasks after each outer tick. Native timers with a 2500ms
// animation delay are intercepted by calibrate.ts and execute in registration order.
fn microtasks(g: &mut Game) {
    let mut i = 0;
    while i < g.clock.delayed.len() {
        if g.clock.delayed[i].active && g.clock.delayed[i].time == 2500. {
            let job = g.clock.delayed.remove(i).job;
            match job {
                Job::Game(run) => run(g),
                Job::Fight {
                    fight,
                    run: Some(run),
                } => crate::game::lockstep::run_fight_timer(g, &fight, run),
                _ => {}
            }
        } else {
            i += 1
        }
    }
}
pub fn run(args: &[String]) -> Result<(), String> {
    if std::env::var("PAC_RUST_COMBAT").as_deref() == Ok("1") { capture(args, false) } else {
        crate::core::simulation::with_practice_uuids(|| capture(args, true))
    }
}
fn capture(args: &[String], legacy: bool) -> Result<(), String> {
    let (path, seed, out) = settings(args)?;
    let (policy, _) = validation::entrant(Path::new(path), "practice")?;
    let mut config = validation::config()?;
    config.seed = seed as i32;
    let mut g = new_game(&config);
    let mut plans = lobby::practice_plans();
    plans.insert(0, plans[0].clone());
    let base = [&policy; 8];
    let mut policies = base.map(Clone::clone);
    let mut actors = Actors::default();
    let mut boards = Vec::new();
    super::audit::begin(seed,&[("practice",&policy);8])?;
    let mut claims = serde_json::Map::new();
    let mut last_prep = 0.;
    let mut last_town = None;
    let mut fast = false;
    for _ in 0..8000 {
        let phase = g.state.phase;
        let stage = g.state.stage_level;
        if g.state.game_finished || stage > 28. {
            break;
        }
        let seats = (1..g.seats())
            .filter(|&s| g.state.players[s].alive)
            .collect::<Vec<_>>();
        if phase == GamePhaseState::PICK && stage != last_prep {
            last_prep = stage;
            fast = false;
            lobby::prepare(
                &mut g,
                &seats,
                &mut plans,
                &base,
                &mut policies,
                &mut (),
                &mut actors,
                legacy,
            )?;
            super::audit::record(&g,||json!(["prepared", seats.iter().map(|&s| side(&g,s)).collect::<Vec<_>>() ]));
            if [24., 28.].contains(&stage) {
                let mut captured = Vec::new();
                for &s in &seats {
                    if get_team_size(&mut g, s) >= 3. {
                        captured.push(side(&g, s))
                    }
                }
                boards.push(json!([stage, captured]));
            }
        }
        if phase == GamePhaseState::TOWN {
            let claimed = seats
                .iter()
                .filter(|&&s| {
                    g.state
                        .avatars
                        .iter()
                        .find(|a| a.id == g.world.players[s].id)
                        .is_some_and(|a| !a.item_id.is_empty() || !a.portal_id.is_empty())
                })
                .count();
            let key = (stage as u32).to_string();
            let prev = claims.get(&key).and_then(Value::as_u64).unwrap_or(0);
            claims.insert(key, json!(prev.max(claimed as u64)));
            let key = (stage as i32, (g.state.time / 500.).floor() as i64);
            if last_town != Some(key) {
                last_town = Some(key);
                lobby::drive(&mut g, &seats, &plans, &base);
            }
        } else if phase == GamePhaseState::FIGHT {
            fast = true
        } else {
            g.state.time = -1.;
        }
        for _ in 0..if fast { 22 } else { 12 } {
            if g.state.simulation_paused {
                break;
            }
            dispatch(&mut g, Command::Update { delta_time: 16. });
            if phase != g.state.phase
                || stage != g.state.stage_level
                || g.state.simulation_paused
                || g.state.game_finished
            {
                break;
            }
        }
        microtasks(&mut g);
    }
    super::audit::finish();
    std::fs::write(out,js_json(&json!({"boards":boards,"codexStages":[],"fallbackStages":[],"townClaims":claims,"seed":seed}),false)?).map_err(|e|format!("{out}: {e}"))
}
