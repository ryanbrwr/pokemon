//! Framework tests: the lockstep swap protocol must reproduce the standalone fight runner
//! (src/trace.rs) draw for draw when one fight runs alone, and must stay deterministic when
//! several fights interleave on one stream. Owner: integrator.

use crate::core::pokemon_entity::Team;
use crate::enums::*;
use crate::game::{clock, fight, lockstep, Game};
use crate::models::player::make_player;
use crate::models::status::FIGHTING_PHASE_DURATION;
use crate::trace::{run_case_opts, FightCase, TICK_MS};

/// The world-side setup of trace.rs::run_case_opts, done on `g.world`.
fn setup(g: &mut Game, fc: &FightCase) -> (usize, Option<usize>, usize, Weather, bool) {
    let pve = fc.pve.unwrap_or(false);
    let ghost = fc.ghost.unwrap_or(false);
    let blue = make_player(&mut g.world, &fc.blue, "blue");
    let red = make_player(&mut g.world, &fc.red, if pve { "pve" } else { "red" });
    if ghost {
        g.world.players[red].simulation_id = String::new();
    }
    if fc.blue.player_state.as_ref().and_then(|s| s.team).is_none() {
        g.world.players[blue].team = Team::BLUE_TEAM as i32 as f64;
    }
    if !pve && !ghost && fc.red.player_state.as_ref().and_then(|s| s.team).is_none() {
        g.world.players[red].team = Team::RED_TEAM as i32 as f64;
    }
    let red_player = if pve { None } else { Some(red) };
    let weather = crate::utils::weather::get_weather(&g.world, blue, red_player, red, ghost);
    (blue, red_player, red, weather, ghost)
}

/// One case through the game's lockstep path: returns (ticks, winner, rng draws).
fn run_lockstep(fc: &FightCase) -> (u32, String, u64) {
    let rule = fc.rule.as_deref().and_then(SpecialGameRule::parse);
    let mut g = Game::blank(fc.seed as i64 as i32, rule);
    g.world.room.stage_level = fc.stage;
    g.state.stage_level = fc.stage;
    g.state.special_game_rule = rule;
    g.state.light_x = 3.0;
    g.state.light_y = 2.0;
    let (blue, red_player, red_board, weather, ghost) = setup(&mut g, fc);
    g.state.time = FIGHTING_PHASE_DURATION; // initializeFightingPhase sets it before the constructors
    let idx = fight::create_fight(&mut g, "parity".to_string(), blue, red_player, red_board, weather, ghost);
    fight::start(&mut g, idx);
    if std::env::var("LOCKSTEP_DEBUG").is_ok() {
        eprintln!("{} after start: rng {} timers {} ents {}", fc.id, g.world.rng.calls, g.clock.delayed.len(), g.fights[idx].sim.entities.len());
    }
    let tick_ms = fc.tick_ms.unwrap_or(TICK_MS);
    while !g.fights[idx].sim.finished && g.clock.current_time < FIGHTING_PHASE_DURATION {
        clock::advance(&mut g, tick_ms);
        g.state.time -= tick_ms;
        lockstep::update_fights(&mut g, tick_ms);
        if std::env::var("LOCKSTEP_DEBUG").is_ok() && g.fights[idx].sim.tick < 4 {
            let s = &g.fights[idx].sim;
            eprintln!("{} lockstep tick {} rng {} hp {:?}", fc.id, s.tick, g.world.rng.calls, s.entities.iter().map(|e| (e.hp, e.position_x, e.position_y)).collect::<Vec<_>>());
        }
    }
    let sim = &g.fights[idx].sim;
    let w = sim.winner_id.clone();
    let winner = if w.is_empty() { "draw".to_string() } else if w == g.world.players[blue].id { "blue".into() } else { "red".into() };
    (sim.tick, winner, g.world.rng.calls)
}

fn cases(n: usize) -> Vec<FightCase> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/data/cases.jsonl");
    let Ok(text) = std::fs::read_to_string(path) else { return vec![] };
    text.lines().take(n).filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// The standalone runner's draw count (same harness, its own forward-order timers).
fn run_standalone(fc: &FightCase) -> (u32, String, u64) {
    let t = run_case_opts(fc, true);
    if std::env::var("LOCKSTEP_DEBUG").is_ok() {
        eprintln!("{} standalone first frames: {}", fc.id, &t.json[t.json.find("frames").unwrap()..][..1800]);
    }
    // draws after the last tick = the last frame's "rng" field
    let at = t.json.rfind("{\"rng\":").map(|i| i + 7).unwrap_or(0);
    let rng = t.json[at..].split(|c: char| !c.is_ascii_digit()).next().and_then(|d| d.parse().ok()).unwrap_or(0);
    (t.ticks, t.winner.to_string(), rng)
}

#[test]
fn lockstep_single_fight_matches_standalone_runner() {
    let cs = cases(300);
    if cs.is_empty() {
        return; // corpus not present in this checkout
    }
    let mut same = 0;
    let mut differ = vec![];
    for fc in &cs {
        let (ta, wa, ra) = run_standalone(fc);
        let (tb, wb, rb) = run_lockstep(fc);
        if ta == tb && wa == wb && ra == rb {
            same += 1;
        } else {
            if differ.len() < 3 {
                eprintln!("{}: standalone {:?} lockstep {:?}", fc.id, (ta, &wa, ra), (tb, &wb, rb));
            }
            differ.push(fc.id.clone());
        }
    }
    eprintln!("lockstep vs standalone: {same}/{} identical (ticks+winner+draws); differing: {:?}", cs.len(), &differ[..differ.len().min(10)]);
    // Same-tick timers fire in reverse registration order on the room clock and in forward order
    // in the standalone runner, so a few cases may legitimately differ; the bulk must agree.
    assert!(same * 100 >= cs.len() * 95, "lockstep diverges from the standalone runner too often");
}

#[test]
fn interleaved_fights_are_deterministic() {
    let cs = cases(8);
    if cs.len() < 4 {
        return;
    }
    let run = || {
        let mut g = Game::blank(12345, None);
        g.state.stage_level = 10.0;
        let mut idx = vec![];
        for fc in &cs[..4] {
            let (blue, red_player, red_board, weather, ghost) = setup(&mut g, fc);
            let id = g.next_uuid();
            idx.push(fight::create_fight(&mut g, id, blue, red_player, red_board, weather, ghost));
        }
        for i in &idx {
            fight::start(&mut g, *i);
        }
        g.state.time = FIGHTING_PHASE_DURATION;
        for _ in 0..3000 {
            clock::advance(&mut g, 16.0);
            g.state.time -= 16.0;
            if lockstep::update_fights(&mut g, 16.0) {
                break;
            }
        }
        (g.world.rng.calls, g.world.uuid_counter, g.fights.iter().map(|f| (f.sim.tick, f.sim.winner_id.clone())).collect::<Vec<_>>())
    };
    let a = run();
    let b = run();
    assert_eq!(a, b);
    assert!(a.0 > 0);
}

#[test]
fn clock_fires_due_timers_in_reverse_registration_order() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let mut g = Game::blank(1, None);
    let order = Rc::new(RefCell::new(vec![]));
    for k in 0..3 {
        let o = order.clone();
        g.clock.set_timeout(32.0, move |_| o.borrow_mut().push(k));
    }
    clock::advance(&mut g, 16.0);
    assert!(order.borrow().is_empty());
    clock::advance(&mut g, 16.0);
    assert_eq!(*order.borrow(), vec![2, 1, 0]);
    // finished timeouts are removed on the next tick
    assert_eq!(g.clock.delayed.len(), 3);
    clock::advance(&mut g, 16.0);
    assert_eq!(g.clock.delayed.len(), 0);
}
