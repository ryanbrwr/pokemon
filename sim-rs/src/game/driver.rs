//! Top-level entry: build a room from a config, replay a decision log, collect snapshots.
//! Owner: batch `io` (the config fields mirror what the game-parity oracle records at lobby
//! creation; extend together with it).

mod handle;
pub(crate) use handle::apply_grant;
use crate::enums::SpecialGameRule;
use crate::game::enums::*;
use crate::game::io::decision::{Step, apply, parse_step};
use crate::game::{Game, room};
pub use handle::{GameHandle, run_game};
use serde_json::Value;

/// One seat as created by full-match/room.ts TrainingRoom.onCreate `add(id, name, avatar, rank, role)`.
#[derive(Clone, Debug)]
pub struct SeatConfig {
    pub id: String,
    pub name: String,
    pub elo: f64,
    pub avatar: String,
    pub is_bot: bool,
    pub rank: f64,
    pub role: Role,
}

#[derive(Clone, Debug)]
pub struct GameConfig {
    /// seed of the lobby Math.random stream (self-play: `Math.random = seeded(match.seed)`)
    pub seed: i32,
    /// `crypto.randomUUID` counter value when the room is created (0 for a fresh oracle process)
    pub uuid_start: u32,
    pub game_mode: GameMode,
    pub special_game_rule: Option<SpecialGameRule>,
    pub seats: Vec<SeatConfig>,
    /// matter-js process-global `Common._nextId` / `Common._seed` at room creation
    pub matter_next_id: f64,
    pub matter_seed: f64,
    /// TrainingRoom headless (starts the game in onCreate)
    pub headless: bool,
    /// Northern Hemisphere form active on the date of room creation.
    pub seasonal_deerling: crate::enums::Pkm,
}

impl Default for GameConfig {
    /// The lab's self-play lobby: "local-player" + "seat-0".."seat-6", CLASSIC, no rule.
    fn default() -> Self {
        let mut seats = vec![SeatConfig {
            id: "local-player".into(),
            name: "You".into(),
            elo: 1150.0,
            avatar: "0258/Normal".into(),
            is_bot: false,
            rank: 1.0,
            role: Role::BASIC,
        }];
        for (i, (name, avatar)) in [
            ("Reef", "0007"),
            ("Quarry", "0328"),
            ("Hex", "0092"),
            ("Foundry", "0304"),
            ("Bramble", "0029"),
            ("Trail", "0190"),
            ("Ember", "0155"),
        ]
        .into_iter()
        .enumerate()
        {
            seats.push(SeatConfig {
                id: format!("seat-{i}"),
                name: name.into(),
                elo: 1150.0,
                avatar: format!("{avatar}/Normal"),
                is_bot: false,
                rank: i as f64 + 2.0,
                role: Role::BOT,
            });
        }
        GameConfig {
            seed: 0,
            uuid_start: 0,
            game_mode: GameMode::CLASSIC,
            special_game_rule: None,
            seats,
            matter_next_id: 0.0,
            matter_seed: 0.0,
            headless: true,
            seasonal_deerling: crate::enums::Pkm::DEERLING_AUTUMN,
        }
    }
}

/// `matchMaker.createRoom(...)` for a headless TrainingRoom.
pub fn new_game(config: &GameConfig) -> Game {
    let mut g = Game::blank(config.seed, config.special_game_rule);
    g.world.uuid_counter = config.uuid_start;
    // full-match/self-play.ts:play allocates the room key before matchMaker.createRoom.
    g.next_uuid();
    room::on_create(&mut g, config);
    g
}

/// Replay a decision log (JSONL text); returns the snapshots taken at `snapshot` steps.
pub fn run_log(config: &GameConfig, log: &str) -> Result<Vec<Value>, String> {
    let mut g = new_game(config);
    let mut out = vec![];
    for line in log.lines().filter(|l| !l.trim().is_empty()) {
        let step: Step = parse_step(line)?;
        if let Some(s) = apply(&mut g, &step) {
            out.push(s);
        }
    }
    Ok(out)
}

/// port of game-oracle.ts:executeKind. Dispatcher payloads use either a bare player id, a
/// playerId field, or a fake client and a nested detail object.
pub fn apply_event(g: &mut Game, ev: &Value) -> Result<(), String> {
    use crate::game::commands::{self, Command};
    let text = |i: usize| {
        ev[i]
            .as_str()
            .ok_or_else(|| format!("expected string at index {i}: {ev}"))
    };
    let num = |i: usize| {
        ev[i]
            .as_f64()
            .ok_or_else(|| format!("expected number at index {i}: {ev}"))
    };
    match text(0)? {
        "U" => commands::dispatch(
            g,
            Command::Update {
                delta_time: num(1)?,
            },
        ),
        "K" => crate::game::clock::advance(g, num(1)?),
        "T" => g.state.time = num(1)?,
        "G" => handle::apply_grant(g, text(1)?, &ev[2].to_string())?,
        "V" => crate::game::mini_game::apply_vector(g, text(1)?, num(2)?, num(3)?),
        "A" => crate::game::atlas::unlock_atlas_node(g, text(1)?, text(2)?),
        "P" => {
            if let Some(seat) = g.seat_of(text(1)?)
                && let Some(index) = ev[3].as_u64()
            {
                room::pick_choice_base(
                    g,
                    seat,
                    text(2)?,
                    index as usize,
                    ev[4].as_bool().unwrap_or(false),
                );
            }
        }
        "D" => {
            let cmd = text(1)?;
            let p = &ev[2];
            let player = p
                .as_str()
                .or_else(|| p["playerId"].as_str())
                .or_else(|| p["client"]["$client"].as_str())
                .ok_or_else(|| format!("missing player in {cmd} payload"))?;
            let detail = p.get("detail").unwrap_or(p);
            let c = crate::game::io::decision::to_command(g, cmd, player, detail)
                .ok_or_else(|| format!("unknown command, player, or item in {ev}"))?;
            commands::dispatch(g, c);
        }
        other => return Err(format!("unknown engine event {other}")),
    }
    Ok(())
}

// port of game-parity/common.ts:diff (preserve map insertion order).
fn diff(a: &Value, b: &Value, path: &mut Vec<Value>, ops: &mut Vec<Value>) {
    use serde_json::json;
    match (a, b) {
        (Value::Object(a), Value::Object(b)) => {
            let kept_a = a.keys().filter(|k| b.contains_key(*k));
            let kept_b = b.keys().filter(|k| a.contains_key(*k));
            let mut new_seen = false;
            if !kept_a.eq(kept_b)
                || b.keys().any(|k| {
                    if a.contains_key(k) {
                        new_seen
                    } else {
                        new_seen = true;
                        false
                    }
                })
            {
                ops.push(json!(["s", path, b]));
                return;
            }
            for k in a.keys().filter(|k| !b.contains_key(*k)) {
                path.push(json!(k));
                ops.push(json!(["d", path]));
                path.pop();
            }
            for (k, v) in b {
                path.push(json!(k));
                if let Some(old) = a.get(k) {
                    diff(old, v, path, ops);
                } else {
                    ops.push(json!(["s", path, v]));
                }
                path.pop();
            }
        }
        (Value::Array(a), Value::Array(b))
            if a.len() == b.len()
                && (a.len() > 8 || a.iter().any(|v| v.is_array() || v.is_object())) =>
        {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                path.push(json!(i));
                diff(x, y, path, ops);
                path.pop();
            }
        }
        _ if a != b => ops.push(json!(["s", path, b])),
        _ => {}
    }
}

// port of common.ts:hashOf (SHA-1 of JSON.stringify, first 16 hex digits).
pub fn checkpoint_hash(state: &Value) -> String {
    use sha1::{Digest, Sha1};
    fn write(value: &Value, out: &mut Vec<u8>) {
        match value {
            Value::Object(obj) => {
                out.push(b'{');
                for (i, (key, v)) in obj.iter().enumerate() {
                    if i > 0 {
                        out.push(b',');
                    }
                    serde_json::to_writer(&mut *out, key).expect("writing to Vec");
                    out.push(b':');
                    write(v, out);
                }
                out.push(b'}');
            }
            Value::Array(arr) => {
                out.push(b'[');
                for (i, v) in arr.iter().enumerate() {
                    if i > 0 {
                        out.push(b',');
                    }
                    write(v, out);
                }
                out.push(b']');
            }
            Value::Number(n) => {
                let mut buf = ryu_js::Buffer::new();
                out.extend_from_slice(buf.format(n.as_f64().expect("JSON number")).as_bytes());
            }
            other => {
                serde_json::to_writer(out, other).expect("writing to Vec");
            }
        }
    }
    let mut buf = Vec::new();
    write(state, &mut buf);
    format!("{:x}", Sha1::digest(&buf))[..16].to_owned()
}

// port of game-oracle.ts:replay (room-creation inputs external to the simulation).
fn config_from_header(base: &GameConfig, header: &Value) -> Result<GameConfig, String> {
    let mut cfg = base.clone();
    cfg.seed = header["seed"].as_i64().ok_or("missing room seed")? as i32;
    if let Some(seat) = cfg.seats.iter_mut().find(|s| s.id == "local-player") {
        seat.elo = header["ready"]["state"]["players"]["local-player"]["elo"]
            .as_f64()
            .ok_or("missing recorded account rating")?;
    }
    // Legacy corpus was recorded in November 2026, before the season was logged.
    cfg.seasonal_deerling = if let Some(form) = header["seasonalDeerling"].as_str() {
        handle::season(form)?
    } else {
        crate::enums::Pkm::DEERLING_AUTUMN
    };
    Ok(cfg)
}

// port of game-oracle.ts:replay (X nested choice plan).
fn set_nested_choices(g: &mut Game, plans: &Value) -> Result<(), String> {
    let mut choices = std::collections::HashMap::new();
    for plan in plans.as_array().ok_or("invalid nested picks")? {
        let ordinal = plan[0].as_u64().ok_or("invalid pick ordinal")? as usize;
        let mut picks = vec![];
        for args in plan[1].as_array().ok_or("invalid nested pick list")? {
            picks.push((
                args[0].as_str().ok_or("missing player id")?.to_owned(),
                args[1].as_str().ok_or("missing choice id")?.to_owned(),
                args[2].as_u64().ok_or("invalid choice index")? as usize,
                args[3].as_bool().unwrap_or(false),
            ));
        }
        choices.insert(ordinal, picks);
    }
    g.room.nested_choices = choices;
    Ok(())
}

// port of game-oracle.ts:runEvent (temporary random stream and nested choice override).
fn execute(g: &mut Game, ev: &Value, literal: &mut Option<Vec<f64>>) -> Result<(), String> {
    g.room.nested_ordinal = 0;
    if let Some(values) = literal.take() {
        g.world.rng.begin_literal_draws(values);
    }
    let result = apply_event(g, ev);
    let draws = g.world.rng.end_literal_draws();
    g.room.nested_choices.clear();
    result.and(draws)
}

/// port of game-oracle.ts:replay. Stream a decision log into an oracle-format trace. This
/// never imports state from a checkpoint. The human account rating is a room-creation input.
pub fn replay(
    reader: impl std::io::BufRead,
    writer: impl std::io::Write,
    game_name: &str,
    base: &GameConfig,
) -> Result<(bool, f64, f64), String> {
    replay_with_trace(reader, writer, game_name, base, true)
}

fn final_placements(g: &Game) -> Vec<Value> {
    (0..g.seats())
        .map(|i| {
            serde_json::json!([
                g.world.players[i].id,
                g.state.players[i].rank,
                g.state.players[i].alive,
                g.world.players[i].life
            ])
        })
        .collect()
}

/// Replay the same events for profiling with optional intermediate state hashes and trace deltas.
/// Initial and final state, placements, unsupported markers and counters are checked in both modes.
pub fn replay_with_trace(
    reader: impl std::io::BufRead,
    mut writer: impl std::io::Write,
    game_name: &str,
    base: &GameConfig,
    capture_trace: bool,
) -> Result<(bool, f64, f64), String> {
    use crate::game::io::snapshot::snapshot;
    use serde_json::json;
    let mut lines = reader.lines();
    let parse = |s: std::io::Result<String>| -> Result<Value, String> {
        serde_json::from_str(&s.map_err(|e| e.to_string())?).map_err(|e| e.to_string())
    };
    let header = parse(lines.next().ok_or("empty log")?)?;
    if header["format"] != "pac-game-log/1" {
        return Err("unsupported log format".into());
    }
    let cfg = config_from_header(base, &header)?;
    let mut g = new_game(&cfg);
    let mut prev = snapshot(&g, "");
    let mut step = 0;
    let mut events = 0u64;
    // PAC_TRACE_EVENTS=from:to: also write a step after every event in that range (debugging)
    let trace_window: Option<(u64, u64)> = std::env::var("PAC_TRACE_EVENTS").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse().ok()?, b.parse().ok()?))
    });
    let mut errors = vec![];
    let mut fail = |msg: String| {
        if errors.len() < 20 {
            errors.push(msg);
        }
    };
    let mut write = |line: Value| -> Result<(), String> {
        serde_json::to_writer(&mut writer, &line).map_err(|e| e.to_string())?;
        writer.write_all(b"\n").map_err(|e| e.to_string())
    };
    if capture_trace {
        write(
            json!({"format":"pac-game-trace/1","game":game_name,"seed":header["seed"],"seats":header["seats"]}),
        )?;
        write(
            json!({"step":0,"ev":-1,"kind":"init","stage":g.state.stage_level,"phase":g.state.phase as i32,
            "rng":g.world.rng.calls,"uuid":g.world.uuid_counter,"state":prev}),
        )?;
    }
    if header["ready"]["rng"].as_u64() != Some(g.world.rng.calls)
        || header["ready"]["uuid"].as_u64() != Some(g.world.uuid_counter.into())
    {
        fail("room creation counters differ".into());
    }
    if header["ready"]["hash"].as_str() != Some(&checkpoint_hash(&prev))
        || header["ready"]["time"].as_f64() != Some(g.state.time)
    {
        fail("room creation state differs".into());
    }
    let mut fresh = true;
    let mut literal = None;
    let mut footer = Value::Null;
    for line in lines.by_ref() {
        let line = parse(line)?;
        if line.is_object() {
            footer = line;
            break;
        }
        let (repetitions, block) = if line[0] == "*" {
            (
                line[1].as_u64().ok_or("invalid repeat count")?,
                line[2]
                    .as_array()
                    .ok_or("invalid repeated block")?
                    .as_slice(),
            )
        } else {
            (1, std::slice::from_ref(&line))
        };
        for _ in 0..repetitions {
            for ev in block {
                let tag = ev[0].as_str().ok_or("invalid event tag")?;
                match tag {
                    "S" => {
                        let rng = ev[1].as_u64().ok_or("invalid RNG counter")?;
                        let uuid = u32::try_from(ev[2].as_u64().ok_or("invalid UUID counter")?)
                            .map_err(|e| e.to_string())?;
                        if g.world.rng.calls > rng || g.world.uuid_counter > uuid {
                            fail(format!("event {events}: past recorded counters"));
                        }
                        while g.world.rng.calls < rng {
                            g.random();
                        }
                        g.world.uuid_counter = uuid;
                        continue;
                    }
                    "H" => {
                        if ev[2].as_u64() != Some(g.world.rng.calls)
                            || ev[3].as_u64() != Some(g.world.uuid_counter.into())
                        {
                            fail(format!("checkpoint after {events} events: counters differ"));
                        } else if capture_trace {
                            let hash = if fresh {
                                checkpoint_hash(&prev)
                            } else {
                                checkpoint_hash(&snapshot(&g, ""))
                            };
                            if ev[1].as_str() != Some(&hash) {
                                fail(format!(
                                    "checkpoint after {events} events: state hash differs"
                                ));
                            }
                        }
                        continue;
                    }
                    "R" => {
                        literal = Some(
                            serde_json::from_value::<Vec<f64>>(ev[1].clone())
                                .map_err(|e| e.to_string())?,
                        );
                        continue;
                    }
                    "X" => {
                        set_nested_choices(&mut g, &ev[1])?;
                        continue;
                    }
                    "T" => {
                        apply_event(&mut g, ev)?;
                        continue;
                    }
                    _ => {}
                }
                let before = (g.state.phase, g.state.stage_level, g.state.game_finished);
                fresh = false;
                execute(&mut g, ev, &mut literal).map_err(|e| format!("event {events}: {e}"))?;
                let command = matches!(tag, "D" | "P" | "V" | "G" | "A");
                let transition =
                    before != (g.state.phase, g.state.stage_level, g.state.game_finished);
                if capture_trace && (transition || command || trace_window.is_some_and(|(a, b)| events >= a && events <= b)) {
                    step += 1;
                    let kind = if tag == "D" {
                        ev[1].as_str().ok_or("missing command name")?
                    } else if transition && !command {
                        "phase"
                    } else {
                        tag
                    };
                    let current = snapshot(&g, "");
                    let mut ops = vec![];
                    diff(&prev, &current, &mut vec![], &mut ops);
                    write(
                        json!({"step":step,"ev":events,"kind":kind,"stage":g.state.stage_level,"phase":g.state.phase as i32,
                        "rng":g.world.rng.calls,"uuid":g.world.uuid_counter,"d":ops}),
                    )?;
                    prev = current;
                    fresh = true;
                }
                events += 1;
            }
        }
    }
    if lines.next().transpose().map_err(|e| e.to_string())?.is_some() {
        return Err("unexpected data after game footer".into());
    }
    if footer["end"] != true {
        return Err("log has no footer".into());
    }
    let placements = final_placements(&g);
    if footer["events"].as_u64() != Some(events)
        || footer["rng"].as_u64() != Some(g.world.rng.calls)
        || footer["uuid"].as_u64() != Some(g.world.uuid_counter.into())
    {
        fail("final event count or counters differ".into());
    }
    if footer["hash"].as_str() != Some(&checkpoint_hash(&snapshot(&g, ""))) {
        fail("final state hash differs".into());
    }
    if checkpoint_hash(&footer["placements"]) != checkpoint_hash(&serde_json::json!(placements)) {
        fail("final placements differ".into());
    }
    for (marker, _) in &g.world.unsupported_features {
        fail(format!("unsupported {marker}"));
    }
    for marker in &g.room.mini_game.engine.unsupported_features {
        fail(format!("unsupported {marker}"));
    }
    if !g.state.game_finished && footer["incomplete"].is_null() {
        fail("game did not finish".into());
    }
    let ok = errors.is_empty();
    let mut summary = json!({"end":true,"events":events,"rng":g.world.rng.calls,"uuid":g.world.uuid_counter,"placements":placements,"ok":ok,"errors":errors});
    if !capture_trace { summary["game"] = game_name.into(); }
    write(summary)?;
    Ok((
        ok,
        g.room.mini_game.engine.common_next_id,
        g.room.mini_game.engine.common_seed,
    ))
}
