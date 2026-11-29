//! port of parity/oracle.ts:runCase — runs one fight exactly like the oracle and renders the
//! trace line in the identical JSON format.

use crate::core::pokemon_entity::Team;
use crate::core::simulation::{Room, Simulation};
use crate::enums::*;
use crate::js::{self, trace_round, write_json_number_bytes as wnum};
use crate::models::player::{make_player, Side};
use crate::models::status::FIGHTING_PHASE_DURATION;
use serde::Deserialize;
use std::fmt::Write;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FightCase {
    pub id: String,
    pub stage: f64,
    pub seed: f64,
    pub blue: Side,
    pub red: Side,
    pub pve: Option<bool>,
    pub ghost: Option<bool>,
    pub rule: Option<String>,
    pub tick_ms: Option<f64>,
}

pub const TICK_MS: f64 = 25.0;

pub struct TraceOut {
    /// the trace line (empty when frames are not recorded)
    pub json: String,
    pub ticks: u32,
    /// "blue" | "red" | "draw"
    pub winner: &'static str,
    pub weather: Weather,
    /// elapsed / 1000
    pub seconds: f64,
    /// [blueTeam.size, redTeam.size] at the end
    pub remaining: [usize; 2],
    /// `roundDamage(team, stage)` = ceil(stage / 2) + surviving non-spawn, non-inanimate units
    pub round_damage: [f64; 2],
    pub stage: f64,
    pub unsupported: Vec<(String, u32)>,
}

fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap()
}

// port of oracle.ts:runCase
pub fn run_case(fc: &FightCase) -> TraceOut {
    run_case_opts(fc, true)
}

/// `runCase(fc, tickMs, recordFrames)`: with `record_frames == false` only the summary fields are filled.
pub fn run_case_opts(fc: &FightCase, record_frames: bool) -> TraceOut {
    simulate_case(fc, record_frames, None)
}

/// Port of engine.ts:simulateFight, used for historical placement-model observations.
pub(crate) fn value_fight(fc: &FightCase, player_is_red: bool) -> TraceOut {
    value_fight_with_life(fc,player_is_red,None)
}

pub(crate) fn value_fight_with_life(fc: &FightCase, player_is_red: bool, life: Option<f64>) -> TraceOut {
    simulate_case(fc, false, Some((player_is_red,life)))
}

fn simulate_case(fc: &FightCase, record_frames: bool, legacy: Option<(bool, Option<f64>)>) -> TraceOut {
    let tick_ms = fc.tick_ms.unwrap_or(TICK_MS);
    let rule = fc.rule.as_deref().and_then(SpecialGameRule::parse);
    let room = Room { stage_level: fc.stage, special_game_rule: rule, light_x: 3, light_y: 2 };
    let seed = fc.seed as i64 as i32;
    let mut sim = Simulation::blank(seed, room);
    let pve = fc.pve.unwrap_or(false);
    let ghost = fc.ghost.unwrap_or(false);

    let (blue, red) = if let Some((reversed,life)) = legacy {
        // engine.ts constructs the acting seat first, even when it plays on red.
        // Its practice room omits state.time and leaves updateSynergies' inventory intact.
        sim.room_time = f64::NAN;
        let (mine, opponent) = if reversed { (&fc.red, &fc.blue) } else { (&fc.blue, &fc.red) };
        let a = crate::models::player::make_planning_player(&mut sim, mine, "player");
        if let Some(life) = life { sim.players[a].life = life; }
        let b = crate::models::player::make_planning_player(&mut sim, opponent, if pve { "pve" } else { "opponent" });
        if reversed { (b, a) } else { (a, b) }
    } else {
        (make_player(&mut sim, &fc.blue, "blue"), make_player(&mut sim, &fc.red, if pve { "pve" } else { "red" }))
    };
    if ghost {
        sim.players[red].simulation_id = String::new();
    }
    if legacy.is_none() && fc.blue.player_state.as_ref().and_then(|s| s.team).is_none() {
        sim.players[blue].team = Team::BLUE_TEAM as i32 as f64;
    }
    if legacy.is_none() && !pve && !ghost && fc.red.player_state.as_ref().and_then(|s| s.team).is_none() {
        sim.players[red].team = Team::RED_TEAM as i32 as f64;
    }
    let red_player = if pve { None } else { Some(red) };
    let weather = crate::utils::weather::get_weather(&sim, blue, red_player, red, ghost);
    sim.construct(if legacy.is_some() { "practice" } else { "parity" }, blue, if legacy.is_some() { Some(red) } else { red_player }, red, fc.stage, weather, ghost);
    sim.start();

    // latest name seen per entity index, in first-seen order (JS object key insertion order)
    let mut names: Vec<Option<Pkm>> = vec![];
    let mut name_order: Vec<usize> = vec![];
    let mut frames: Vec<u8> = Vec::with_capacity(if record_frames { 1 << 20 } else { 0 });
    if record_frames {
        snapshot(&sim, &mut names, &mut name_order, &mut frames);
    }
    while !sim.finished && sim.elapsed < FIGHTING_PHASE_DURATION {
        sim.tick += 1;
        sim.elapsed += tick_ms;
        sim.room_time -= tick_ms;
        if !sim.timers.is_empty() {
            let elapsed = sim.elapsed;
            let mut due = vec![];
            let mut i = 0;
            while i < sim.timers.len() {
                if sim.timers[i].at <= elapsed {
                    due.push(sim.timers.remove(i));
                } else {
                    i += 1;
                }
            }
            for t in due {
                (t.run)(&mut sim);
            }
        }
        sim.update(tick_ms);
        if record_frames {
            frames.push(b',');
            snapshot(&sim, &mut names, &mut name_order, &mut frames);
        }
    }
    let winner = if !sim.winner_id.is_empty() && sim.winner_id == sim.players[blue].id {
        "blue"
    } else if !sim.winner_id.is_empty() && sim.winner_id == sim.players[red].id {
        "red"
    } else {
        "draw"
    };
    let round_damage = |team: Team| {
        js::ceil(fc.stage / 2.0) + sim.team_values(team).iter().filter(|p| !sim[**p].is_spawn && sim[**p].passive != Passive::INANIMATE).count() as f64
    };
    let summary = TraceOut {
        json: String::new(),
        ticks: sim.tick,
        winner,
        weather,
        seconds: sim.elapsed / 1000.0,
        remaining: [sim.blue_team.size(), sim.red_team.size()],
        round_damage: [round_damage(Team::BLUE_TEAM), round_damage(Team::RED_TEAM)],
        stage: fc.stage,
        unsupported: sim.unsupported_features.clone(),
    };
    if !record_frames {
        return summary;
    }

    let mut out = String::with_capacity(frames.len() + 1024);
    write!(out, "{{\"id\":{},\"weather\":{},\"winner\":\"{}\",\"ticks\":{},\"names\":{{", js_str(&fc.id), js_str(weather.as_str()), winner, sim.tick).unwrap();
    for (i, e) in name_order.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write!(out, "{}:{}", js_str(&sim.entities[*e].id), js_str(names[*e].unwrap().as_str())).unwrap();
    }
    out.push_str("},\"frames\":[");
    out.push_str(std::str::from_utf8(&frames).unwrap());
    out.push_str("],\"casts\":[");
    for (i, (tick, id, skill)) in sim.casts.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write!(out, "[{},{},{}]", tick, js_str(id), js_str(skill.as_str())).unwrap();
    }
    out.push(']');
    if !sim.unsupported_features.is_empty() {
        out.push_str(",\"unsupported\":[");
        for (i, (f, _)) in sim.unsupported_features.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&js_str(f));
        }
        out.push_str("],\"unsupportedTicks\":[");
        for (i, (_, t)) in sim.unsupported_features.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            write!(out, "{}", t).unwrap();
        }
        out.push(']');
    }
    out.push('}');
    TraceOut { json: out, ..summary }
}

fn snapshot(sim: &Simulation, names: &mut Vec<Option<Pkm>>, name_order: &mut Vec<usize>, out: &mut Vec<u8>) {
    { use std::io::Write as _; write!(out, "{{\"rng\":{},\"units\":[", sim.rng.calls).unwrap(); }
    let mut first = true;
    for team in [Team::BLUE_TEAM, Team::RED_TEAM] {
        let map = sim.team_map(team);
        for slot in 0..map.slot_count() {
            let Some((e, _)) = map.slot(slot) else { continue };
            let p = &sim[e];
            let idx = e.0 as usize;
            if names.len() <= idx {
                names.resize(idx + 1, None);
            }
            if names[idx].is_none() {
                name_order.push(idx);
            }
            names[idx] = Some(p.name);
            if !first {
                out.push(b',');
            }
            first = false;
            out.extend_from_slice(b"[\"");
            out.extend_from_slice(p.id.as_bytes()); // ids are "uNNNNN": no escaping needed
            out.push(b'"');
            out.push(b',');
            out.push(if p.team as i32 == 0 { b'0' } else { b'1' });
            for (i, v) in [p.hp, p.max_hp, p.shield, p.pp].into_iter().enumerate() {
                let _ = i;
                out.push(b',');
                wnum(out, trace_round(v));
            }
            out.push(b',');
            wnum(out, p.position_x as f64);
            out.push(b',');
            wnum(out, p.position_y as f64);
            for v in [p.atk, p.def, p.spe_def, p.ap, p.speed] {
                out.push(b',');
                wnum(out, trace_round(v));
            }
            out.push(b',');
            wnum(out, p.range);
            for v in [p.crit_chance, p.crit_power, p.luck] {
                out.push(b',');
                wnum(out, trace_round(v));
            }
            out.push(b',');
            wnum(out, p.status.trace_bits());
            out.push(b']');
        }
    }
    out.extend_from_slice(b"]}");
}

/// Fight summary (engine.ts FightSummary semantics, from blue's point of view) plus diagnostics.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FightSummary {
    pub id: String,
    /// "win" | "loss" | "draw" from blue's view
    pub outcome: &'static str,
    pub weather: &'static str,
    pub seconds: f64,
    /// win: roundDamage(blueTeam); loss: -roundDamage(redTeam); draw: -ceil(stage / 2)
    pub hp_swing: f64,
    /// [blueTeam.size, redTeam.size]
    pub remaining: [usize; 2],
    pub ticks: u32,
    /// roundDamage of each surviving team (to re-derive hpSwing from red's view)
    pub round_damage: [f64; 2],
    /// unported features the fight touched (empty = fully supported, bit-exact with upstream)
    pub unsupported: Vec<String>,
    /// the full oracle-format trace line, when requested
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl FightSummary {
    pub fn from_trace(id: &str, t: TraceOut, with_trace: bool) -> FightSummary {
        let outcome = match t.winner {
            "blue" => "win",
            "red" => "loss",
            _ => "draw",
        };
        let hp_swing = match outcome {
            "win" => t.round_damage[0],
            "loss" => -t.round_damage[1],
            _ => -js::ceil(t.stage / 2.0),
        };
        FightSummary {
            id: id.to_string(),
            outcome,
            weather: t.weather.as_str(),
            seconds: t.seconds,
            hp_swing,
            remaining: t.remaining,
            ticks: t.ticks,
            round_damage: t.round_damage,
            unsupported: t.unsupported.into_iter().map(|(f, _)| f).collect(),
            trace: if with_trace { serde_json::from_str(&t.json).ok() } else { None },
            error: None,
        }
    }

    pub fn error(id: &str, e: String) -> FightSummary {
        FightSummary {
            id: id.to_string(),
            outcome: "draw",
            weather: "",
            seconds: 0.0,
            hp_swing: 0.0,
            remaining: [0, 0],
            ticks: 0,
            round_damage: [0.0, 0.0],
            unsupported: vec![],
            trace: None,
            error: Some(e),
        }
    }
}

/// Run one case given as JSON (FightCase format of parity/oracle.ts). Never panics.
pub fn run_fight_json(case_json: &str, with_trace: bool) -> FightSummary {
    let fc: FightCase = match serde_json::from_str(case_json) {
        Ok(f) => f,
        Err(e) => return FightSummary::error("", format!("bad case: {}", e)),
    };
    match std::panic::catch_unwind(|| run_case_opts(&fc, with_trace)) {
        Ok(t) => FightSummary::from_trace(&fc.id, t, with_trace),
        Err(_) => FightSummary::error(&fc.id, "rust panic".to_string()),
    }
}

/// Run many cases on `threads` worker threads (each fight single-threaded); results keep input order.
pub fn run_fights_json(cases: &[String], threads: usize, with_trace: bool) -> Vec<FightSummary> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    crate::data::data();
    let next = AtomicUsize::new(0);
    let results: Vec<std::sync::Mutex<Option<FightSummary>>> = cases.iter().map(|_| std::sync::Mutex::new(None)).collect();
    let threads = threads.max(1).min(cases.len().max(1));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            std::thread::Builder::new()
                .stack_size(64 << 20)
                .spawn_scoped(scope, || loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= cases.len() {
                        break;
                    }
                    let r = run_fight_json(&cases[i], with_trace);
                    *results[i].lock().unwrap() = Some(r);
                })
                .unwrap();
        }
    });
    results.into_iter().map(|m| m.into_inner().unwrap().unwrap()).collect()
}
