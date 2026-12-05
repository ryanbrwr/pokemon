//! Whole-game entry points shared by the Node and C/Python bindings.
use super::{
    GameConfig, SeatConfig, apply_event, checkpoint_hash, config_from_header, execute, new_game,
    set_nested_choices,
};
use crate::enums::{Pkm, SpecialGameRule};
use crate::game::{
    Game,
    enums::{GameMode, Role},
    io::{decision, snapshot::snapshot},
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::sync::Mutex;

/// Matter's Common counters are shared by handles, as they are across rooms in a worker.
static MATTER: Mutex<(f64, f64)> = Mutex::new((0.0, 0.0));

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
struct ConfigInput {
    seed: i64,
    uuid_start: u32,
    game_mode: Option<String>,
    special_game_rule: Option<String>,
    seats: Option<Vec<SeatInput>>,
    matter_next_id: Option<f64>,
    matter_seed: Option<f64>,
    headless: Option<bool>,
    seasonal_deerling: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SeatInput {
    id: String,
    name: String,
    elo: f64,
    avatar: String,
    #[serde(default)]
    is_bot: bool,
    rank: f64,
    role: String,
}

pub(super) fn season(s: &str) -> Result<Pkm, String> {
    Pkm::parse(s)
        .filter(|p| {
            matches!(
                p,
                Pkm::DEERLING_SPRING
                    | Pkm::DEERLING_SUMMER
                    | Pkm::DEERLING_AUTUMN
                    | Pkm::DEERLING_WINTER
            )
        })
        .ok_or_else(|| format!("invalid seasonalDeerling {s:?}"))
}

fn config(input: &str, local_month_day: Option<u32>) -> Result<(GameConfig, bool), String> {
    let parsed: ConfigInput =
        serde_json::from_str(input).map_err(|e| format!("invalid game config: {e}"))?;
    let mut c = GameConfig::default();
    c.seed = parsed.seed as i32;
    c.uuid_start = parsed.uuid_start;
    if let Some(mode) = parsed.game_mode {
        c.game_mode = GameMode::parse(&mode).ok_or_else(|| format!("invalid gameMode {mode:?}"))?;
    }
    if let Some(rule) = parsed.special_game_rule {
        c.special_game_rule = Some(
            SpecialGameRule::parse(&rule)
                .ok_or_else(|| format!("invalid specialGameRule {rule:?}"))?,
        );
    }
    if let Some(seats) = parsed.seats {
        let mut seen = std::collections::HashSet::new();
        c.seats = seats
            .into_iter()
            .map(|s| {
                if !seen.insert(s.id.clone()) {
                    return Err(format!("duplicate player id {:?}", s.id));
                }
                Ok(SeatConfig {
                    id: s.id,
                    name: s.name,
                    elo: s.elo,
                    avatar: s.avatar,
                    is_bot: s.is_bot,
                    rank: s.rank,
                    role: Role::parse(&s.role)
                        .ok_or_else(|| format!("invalid player role {:?}", s.role))?,
                })
            })
            .collect::<Result<_, String>>()?;
    }
    if let Some(headless) = parsed.headless {
        c.headless = headless;
    }
    if let Some(s) = parsed.seasonal_deerling {
        c.seasonal_deerling = season(&s)?;
    } else if let Some(date) = local_month_day {
        c.seasonal_deerling = match date {
            320..=621 => Pkm::DEERLING_SPRING,
            622..=922 => Pkm::DEERLING_SUMMER,
            923..=1220 => Pkm::DEERLING_AUTUMN,
            _ => Pkm::DEERLING_WINTER,
        };
    }
    let shared = parsed.matter_next_id.is_none() && parsed.matter_seed.is_none();
    c.matter_next_id = parsed.matter_next_id.unwrap_or(0.0);
    c.matter_seed = parsed.matter_seed.unwrap_or(0.0);
    Ok((c, shared))
}

/// A game on its creating thread. Supplying Matter counters isolates a game for replay.
pub struct GameHandle {
    game: Game,
    shared: bool,
    literal: Option<Vec<f64>>,
    events: u64,
    policy_players: Map<String, Value>,
    policy_state: Value,
}

impl GameHandle {
    pub fn new(config_json: &str, local_month_day: Option<u32>) -> Result<Self, String> {
        let (config, shared) = config(config_json, local_month_day)?;
        Ok(Self::from_config(config, shared))
    }

    fn from_config(mut config: GameConfig, shared: bool) -> Self {
        let mut guard = shared.then(|| MATTER.lock().unwrap_or_else(|p| p.into_inner()));
        if let Some(c) = guard.as_deref() {
            (config.matter_next_id, config.matter_seed) = *c;
        }
        let game = new_game(&config);
        if let Some(c) = guard.as_deref_mut() {
            *c = (
                game.room.mini_game.engine.common_next_id,
                game.room.mini_game.engine.common_seed,
            );
        }
        Self {
            game,
            shared,
            literal: None,
            events: 0,
            policy_players: Map::new(),
            policy_state: Value::Null,
        }
    }

    pub fn snapshot(&self) -> Value {
        snapshot(&self.game, "")
    }

    /// port of Math.random shared by TrainingRoom policies and the simulation.
    pub fn random(&mut self) -> f64 {
        self.game.random()
    }

    /// port of crypto.randomUUID shared by models, entities and policy-side constructors.
    pub fn next_uuid(&mut self) -> String {
        self.game.next_uuid()
    }

    /// Account for UUIDs allocated by external policy code since its last observation.
    pub fn sync_uuid(&mut self, counter: u32) -> Result<(), String> {
        if counter < self.game.world.uuid_counter {
            return Err("past UUID counter".into());
        }
        self.game.world.uuid_counter = counter;
        Ok(())
    }

    /// port of SelfPlayRoom.timedOptions: inputs that can unlock a policy command mid-fight.
    pub fn timed_options(&self) -> Value {
        use crate::game::enums::WandererType;
        Value::Object(
            (0..self.game.seats())
                .map(|seat| {
                    let p = &self.game.world.players[seat];
                    let gp = &self.game.state.players[seat];
                    let wanderers: Vec<_> = gp
                        .wanderers
                        .iter()
                        .filter(|w| {
                            matches!(w.kind, WandererType::CATCHABLE | WandererType::OUTLAW)
                        })
                        .map(|w| &w.id)
                        .collect();
                    (
                        p.id.clone(),
                        json!([
                            p.money,
                            &p.items.iter().map(|i| i.as_str()).collect::<Vec<_>>(),
                            gp.choices.first().map(|c| &c.id),
                            wanderers
                        ]),
                    )
                })
                .collect(),
        )
    }

    pub fn policy_state(&self) -> Value {
        crate::game::io::snapshot::room_state(&self.game)
    }

    /// port of SelfPlayRoom.resolvePreparationTimers: nearest active timer's remaining delay.
    pub fn next_timer_delay(&self) -> Option<f64> {
        self.game
            .clock
            .delayed
            .iter()
            .filter(|timer| timer.active && !timer.paused)
            .map(|timer| timer.time - timer.elapsed_time)
            .reduce(f64::min)
    }

    pub fn policy_observation(&self, player_id: Option<&str>) -> Result<Value, String> {
        let seat = player_id
            .map(|id| {
                self.game
                    .seat_of(id)
                    .ok_or_else(|| format!("unknown player {id:?}"))
            })
            .transpose()?;
        Ok(crate::game::io::snapshot::policy_observation(
            &self.game, seat,
        ))
    }

    /// Changes since the last projection of each seat. Board order and model identity
    /// matter to policy code that holds references across several synchronous commands.
    pub fn policy_patch(&mut self, player_id: Option<&str>) -> Result<Value, String> {
        let mut view = self.policy_observation(player_id)?;
        let state = view["state"].take();
        let mut patch = Map::new();
        if !ordered_equal(&self.policy_state, &state) {
            patch.insert("state".into(), state.clone());
            self.policy_state = state;
        }
        let mut players = Map::new();
        for (seat, value) in view["players"].as_object_mut().expect("player table") {
            let previous = self.policy_players.insert(seat.clone(), value.take());
            let current = &self.policy_players[seat];
            let player = changed_player(previous.as_ref().unwrap_or(&Value::Null), current);
            if !player.is_empty() {
                players.insert(seat.clone(), Value::Object(player));
            }
        }
        patch.insert("players".into(), Value::Object(players));
        Ok(Value::Object(patch))
    }

    pub fn status(&self) -> Value {
        let features: Vec<_> = self
            .game
            .world
            .unsupported_features
            .iter()
            .map(|(name, _)| name)
            .chain(self.game.room.mini_game.engine.unsupported_features.iter())
            .collect();
        json!({"rng":self.game.world.rng.calls,"uuid":self.game.world.uuid_counter,"unsupported":features,"gameFinished":self.game.state.game_finished})
    }

    /// Run one native operation inside a lab policy's alternate Math.random stream.
    /// All draws, including draws after a stage transition within a tick, return to JS.
    pub fn step_with_random(
        &mut self,
        line: &str,
        stream: crate::js::PolicyRandom,
    ) -> Result<Value, String> {
        let g = &mut self.game;
        g.world
            .rng
            .set_policy_phase(g.state.stage_level, g.state.phase as i32);
        let previous = g.world.rng.swap_policy_random(Some(Box::new(stream)));
        let result = self.step(line);
        let updated = self
            .game
            .world
            .rng
            .swap_policy_random(previous)
            .expect("active policy stream");
        result.map(|observation| json!({"observation":observation,"stream":updated}))
    }

    /// port of SelfPlayRoom.prepareOpponents: direct experimental resource grants.
    pub fn grant(&mut self, player_id: &str, input: &str) -> Result<(), String> {
        apply_grant(&mut self.game, player_id, input)
    }

    /// A documented Step object or a recorded engine/bookkeeping event. For * blocks return the
    /// last observation, while run_game collects every observation.
    pub fn step(&mut self, line: &str) -> Result<Option<Value>, String> {
        let mut last = None;
        self.drive(line, &mut |value| last = Some(value))?;
        Ok(last)
    }

    fn drive(&mut self, line: &str, emit: &mut impl FnMut(Value)) -> Result<(), String> {
        let ev: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let mut guard = self
            .shared
            .then(|| MATTER.lock().unwrap_or_else(|p| p.into_inner()));
        if let Some(c) = guard.as_deref() {
            let engine = &mut self.game.room.mini_game.engine;
            (engine.common_next_id, engine.common_seed) = *c;
        }
        let result = if ev.is_object() {
            decision::parse_step(line).map(|s| {
                if let Some(state) = decision::apply(&mut self.game, &s) {
                    emit(state);
                }
            })
        } else if ev[0] == "*" {
            (|| {
                let n = ev[1].as_u64().ok_or("invalid repeat count")?;
                let block = ev[2].as_array().ok_or("invalid event block")?;
                for _ in 0..n {
                    for e in block {
                        self.event(e, emit)?;
                    }
                }
                Ok(())
            })()
        } else {
            self.event(&ev, emit)
        };
        if let Some(c) = guard.as_deref_mut() {
            *c = (
                self.game.room.mini_game.engine.common_next_id,
                self.game.room.mini_game.engine.common_seed,
            );
        }
        result
    }

    fn event(&mut self, ev: &Value, emit: &mut impl FnMut(Value)) -> Result<(), String> {
        let g = &mut self.game;
        let tag = ev[0].as_str().ok_or("invalid event")?;
        match tag {
            "S" => {
                let n = ev[1].as_u64().ok_or("invalid RNG counter")?;
                let id = u32::try_from(ev[2].as_u64().ok_or("invalid UUID counter")?)
                    .map_err(|e| e.to_string())?;
                if n < g.world.rng.calls || id < g.world.uuid_counter {
                    return Err("past recorded counters".into());
                }
                while g.world.rng.calls < n {
                    g.random();
                }
                g.world.uuid_counter = id;
            }
            "R" => {
                self.literal =
                    Some(serde_json::from_value(ev[1].clone()).map_err(|e| e.to_string())?)
            }
            "X" => set_nested_choices(g, &ev[1])?,
            "T" => apply_event(g, ev)?,
            "H" => {
                if ev[2].as_u64() != Some(g.world.rng.calls)
                    || ev[3].as_u64() != Some(g.world.uuid_counter.into())
                    || ev[1].as_str() != Some(&checkpoint_hash(&snapshot(g, "")))
                {
                    return Err("recorded checkpoint differs".into());
                }
            }
            _ => {
                let before = (g.state.phase, g.state.stage_level, g.state.game_finished);
                execute(g, ev, &mut self.literal)?;
                self.events += 1;
                if matches!(tag, "P" | "D" | "V" | "G" | "A")
                    || before != (g.state.phase, g.state.stage_level, g.state.game_finished)
                {
                    emit(snapshot(g, ""));
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn apply_grant(g: &mut Game, player_id: &str, input: &str) -> Result<(), String> {
    #[derive(Deserialize, Default)]
    #[serde(default, deny_unknown_fields, rename_all = "camelCase")]
    struct Grant {
        life: f64,
        items: Vec<String>,
        level: bool,
        gold: f64,
        rolls: f64,
        xp: f64,
    }
    let changes: Grant =
        serde_json::from_str(input).map_err(|e| format!("invalid headroom grant: {e}"))?;
    let seat = g
        .seat_of(player_id)
        .ok_or_else(|| format!("unknown player {player_id:?}"))?;
    let items = changes
        .items
        .iter()
        .map(|s| crate::enums::Item::parse(s).ok_or_else(|| format!("unknown item {s:?}")))
        .collect::<Result<Vec<_>, _>>()?;
    g.world.players[seat].life += changes.life;
    g.world.players[seat].items.extend(items);
    use crate::game::models::experience;
    if changes.level && experience::can_level_up(g, seat) {
        let amount =
            g.state.players[seat].experience_manager.exp_needed - g.world.players[seat].experience;
        experience::add_experience(g, seat, amount);
    }
    g.world.players[seat].money += changes.gold;
    g.world.players[seat].shop_free_rolls += changes.rolls;
    if changes.xp != 0.0 && experience::can_level_up(g, seat) {
        experience::add_experience(g, seat, changes.xp);
    }
    Ok(())
}

// JSON object insertion order is observable through JS Map iteration.
fn ordered_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y)
                    .all(|((kx, vx), (ky, vy))| kx == ky && ordered_equal(vx, vy))
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| ordered_equal(a, b))
        }
        _ => a == b,
    }
}

fn changed_player(old: &Value, current: &Value) -> Map<String, Value> {
    let mut patch = Map::new();
    let mut fields = Map::new();
    for (key, value) in current.as_object().expect("player") {
        if key != "board"
            && old
                .get(key)
                .is_none_or(|before| !ordered_equal(before, value))
        {
            fields.insert(key.clone(), value.clone());
        }
    }
    if !fields.is_empty() {
        patch.insert("fields".into(), Value::Object(fields));
    }
    let removed: Vec<_> = old
        .as_object()
        .into_iter()
        .flat_map(|v| v.keys())
        .filter(|k| current.get(*k).is_none())
        .collect();
    if !removed.is_empty() {
        patch.insert("removed".into(), json!(removed));
    }
    let prior = old["board"].as_object();
    let board = current["board"].as_object().expect("player board");
    if prior.is_none_or(|prev| !prev.keys().eq(board.keys())) {
        patch.insert("boardOrder".into(), json!(board.keys().collect::<Vec<_>>()));
    }
    let units: Map<_, _> = board
        .iter()
        .filter(|(key, unit)| {
            prior
                .and_then(|b| b.get(*key))
                .is_none_or(|prev| !ordered_equal(prev, unit))
        })
        .map(|(key, unit)| (key.clone(), unit.clone()))
        .collect();
    if !units.is_empty() {
        patch.insert("units".into(), Value::Object(units));
    }
    patch
}

/// Run either explicit Step objects or a full pac-game-log/1 recording. Return observations in
/// chronological order and report any unsupported engine calls or recorded checkpoint mismatch.
pub fn run_game(
    config_json: &str,
    log: &str,
    local_month_day: Option<u32>,
) -> Result<String, String> {
    let (mut c, shared) = config(config_json, local_month_day)?;
    let mut lines = log.lines().filter(|l| !l.trim().is_empty()).peekable();
    let mut recorded = false;
    if let Some(s) = lines.peek() {
        let v: Value = serde_json::from_str(s).map_err(|e| e.to_string())?;
        if v["format"] == "pac-game-log/1" {
            c = config_from_header(&c, &v)?;
            recorded = true;
        }
    }
    let mut h = GameHandle::from_config(c, shared);
    // A long lobby produces hundreds of MB of observations. Encode each one before its
    // successor so we never retain the complete corpus of expanded serde trees.
    let mut out = vec![b'['];
    let mut emit = |value: Value| {
        if out.len() > 1 {
            out.push(b',');
        }
        serde_json::to_writer(&mut out, &value).expect("writing JSON to Vec");
    };
    if recorded {
        let header: Value =
            serde_json::from_str(lines.next().unwrap()).map_err(|e| e.to_string())?;
        let state = h.snapshot();
        if header["ready"]["rng"].as_u64() != Some(h.game.world.rng.calls)
            || header["ready"]["uuid"].as_u64() != Some(h.game.world.uuid_counter.into())
            || header["ready"]["hash"].as_str() != Some(&checkpoint_hash(&state))
        {
            return Err("room creation differs".into());
        }
        emit(state);
    }
    let mut ended = false;
    for (i, s) in lines.enumerate() {
        if recorded && s.trim_start().starts_with('{') {
            let footer: Value = serde_json::from_str(s).map_err(|e| e.to_string())?;
            if footer["end"] != true {
                return Err("invalid log footer".into());
            }
            if footer["events"].as_u64() != Some(h.events)
                || footer["rng"].as_u64() != Some(h.game.world.rng.calls)
                || footer["uuid"].as_u64() != Some(h.game.world.uuid_counter.into())
                || footer["hash"].as_str() != Some(&checkpoint_hash(&h.snapshot()))
            {
                return Err("final state differs".into());
            }
            if checkpoint_hash(&footer["placements"])
                != checkpoint_hash(&serde_json::json!(super::final_placements(&h.game)))
            {
                return Err("final placements differ".into());
            }
            if !h.game.state.game_finished && footer["incomplete"].is_null() {
                return Err("game did not finish".into());
            }
            ended = true;
            break;
        }
        h.drive(s, &mut emit)
            .map_err(|e| format!("line {}: {e}", i + 1))?;
    }
    if recorded && !ended {
        return Err("recording has no footer".into());
    }
    let status = h.status();
    if let Some(features) = status["unsupported"].as_array()
        && !features.is_empty()
    {
        return Err(format!(
            "unsupported game features: {}",
            status["unsupported"]
        ));
    }
    out.push(b']');
    String::from_utf8(out).map_err(|e| e.to_string())
}
