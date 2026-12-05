//! Decision log = everything the lab harness does to a headless room, in order (GAME.md §4).
//! FROZEN (integrator; changes are coordinated with sim-rs/game-parity).
//!
//! One JSON object per line, discriminated by `t`:
//!   {"t":"tick","dt":16}            one TrainingRoom.tick loop iteration:
//!                                   advanceSimulationClock(dt) (clock.tick) then OnUpdateCommand
//!   {"t":"clock","dt":250}          advanceSimulationClock(dt) alone (resolvePreparationTimers)
//!   {"t":"time","value":-1}         state.time = value (requestedAdvance / timer resolution)
//!   {"t":"cmd","cmd":"OnBuyPokemonCommand","player":"seat-0","payload":{"index":2}}
//!                                   room.dispatcher.dispatch(new <cmd>(), payload) — payload keys
//!                                   are the TS ones (index, id, x, y, pokemonId, itemA, itemB,
//!                                   zone, item, berryIndex); `client`/`playerId` = "player"
//!   {"t":"choice","player":"seat-0","choiceId":"u00123","index":1}   room.pickChoice(...)
//!   {"t":"vector","player":"seat-0","x":3,"y":-2}                    miniGame.applyVector(...)
//!   {"t":"botScenario","player":"bot-id","steps":[{"roundsRequired":0,"board":[]}]}  host bot lookup completes
//!   {"t":"atlas","player":"seat-0","node":"lapras"}   v7 Transfer.ATLAS_NODE / TrainingRoom.unlockAtlasNode
//!   {"t":"rng","n":3}               Math.random() draws taken by harness code on the lobby stream
//!   {"t":"snapshot","label":"..."}  emit a snapshot here (oracle and Rust snapshot at the same point)

use crate::enums::Item;
use crate::game::commands::{self, Command};
use crate::game::{clock, mini_game, room, Game};
use serde_json::Value;

#[derive(Clone, Debug)]
pub enum Step {
    BotScenario { player: String, steps: Vec<crate::game::side::bots::BotStep> },
    Tick { dt: f64 },
    FleetTick { dt: f64, fast_fight: bool, requested_advance: bool, town_ticks: f64 },
    Clock { dt: f64 },
    Atlas { player: String, node: String },
    SetTime { value: f64 },
    Cmd { cmd: String, player: String, payload: Value },
    Choice { player: String, choice_id: String, index: usize },
    Vector { player: String, x: f64, y: f64 },
    Rng { n: u64 },
    Snapshot { label: String },
}

fn num(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}
fn text(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

/// Parse one decision-log line.
pub fn parse_step(line: &str) -> Result<Step, String> {
    let v: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
    Ok(match v.get("t").and_then(Value::as_str).unwrap_or("") {
        "botScenario" => Step::BotScenario { player: text(&v, "player"), steps: crate::game::side::bots::parse_steps(&v["steps"])? },
        "tick" => Step::Tick { dt: num(&v, "dt") },
        "fleetTick" => Step::FleetTick { dt: num(&v, "dt"),
            fast_fight: v["fastFight"] == true, requested_advance: v["requestedAdvance"] == true,
            town_ticks: num(&v, "townTicks") },
        "clock" => Step::Clock { dt: num(&v, "dt") },
        "time" => Step::SetTime { value: num(&v, "value") },
        "cmd" => Step::Cmd { cmd: text(&v, "cmd"), player: text(&v, "player"), payload: v.get("payload").cloned().unwrap_or(Value::Null) },
        "choice" => Step::Choice { player: text(&v, "player"), choice_id: text(&v, "choiceId"), index: num(&v, "index") as usize },
        "vector" => Step::Vector { player: text(&v, "player"), x: num(&v, "x"), y: num(&v, "y") },
        "atlas" => Step::Atlas { player: text(&v, "player"), node: text(&v, "node") },
        "rng" => Step::Rng { n: num(&v, "n") as u64 },
        "snapshot" => Step::Snapshot { label: text(&v, "label") },
        other => return Err(format!("unknown step type {other:?}")),
    })
}

/// Map a `cmd` step to the Command it dispatches (None for unknown names / players).
pub fn to_command(g: &Game, cmd: &str, player: &str, p: &Value) -> Option<Command> {
    let seat = g.seat_of(player)?;
    let item = |k: &str| Item::parse(&text(p, k));
    Some(match cmd {
        "OnBuyPokemonCommand" => Command::BuyPokemon { player: seat, index: num(p, "index") as usize },
        "OnRemoveFromShopCommand" => Command::RemoveFromShop { player: seat, index: num(p, "index") as usize },
        "OnPokemonCatchCommand" => Command::PokemonCatch { player: seat, id: text(p, "id") },
        "OnDragDropPokemonCommand" => Command::DragDropPokemon { player: seat, id: text(p, "id"), x: num(p, "x") as i32, y: num(p, "y") as i32 },
        "OnSwitchBenchAndBoardCommand" => Command::SwitchBenchAndBoard { player: seat, pokemon_id: text(p, "pokemonId") },
        "OnDragDropCombineCommand" => Command::DragDropCombine { player: seat, item_a: item("itemA")?, item_b: item("itemB")? },
        "OnDragDropItemCommand" => Command::DragDropItem { player: seat, item: item("id")?, zone: text(p, "zone"), index: num(p, "index") as i32 },
        "OnSellPokemonCommand" => Command::SellPokemon { player: seat, pokemon_id: text(p, "pokemonId") },
        "OnUseItemCommand" => Command::UseItem { player: seat, item: item("item")? },
        "OnShopRerollCommand" => Command::ShopReroll { player: seat },
        "OnLockCommand" => Command::Lock { player: seat },
        "OnLevelUpCommand" => Command::LevelUp { player: seat },
        "OnPickBerryCommand" => Command::PickBerry { player: seat, berry_index: num(p, "berryIndex") as usize },
        _ => return None,
    })
}

/// Apply one step. Returns the snapshot for `Snapshot` steps.
pub fn apply(g: &mut Game, step: &Step) -> Option<Value> {
    match step {
        Step::BotScenario { player, steps } => match g.seat_of(player) {
            Some(seat) => crate::game::side::bots::initialize(g, seat, steps),
            None => g.unsupported("game:decision:botScenario.player"),
        },
        Step::Tick { dt } => {
            clock::advance(g, *dt);
            commands::dispatch(g, Command::Update { delta_time: *dt });
        }
        Step::FleetTick { dt, fast_fight, requested_advance, town_ticks } =>
            return Some(crate::game::live_tick::tick(g, *dt, *fast_fight, *requested_advance, *town_ticks)),
        Step::Clock { dt } => clock::advance(g, *dt),
        Step::SetTime { value } => g.state.time = *value,
        Step::Cmd { cmd, player, payload } => match to_command(g, cmd, player, payload) {
            Some(c) => commands::dispatch(g, c),
            None => g.unsupported(&format!("game:decision:{cmd}")),
        },
        Step::Choice { player, choice_id, index } => match g.seat_of(player) {
            Some(seat) => room::pick_choice(g, seat, choice_id, *index, false),
            None => g.unsupported("game:decision:choice.player"),
        },
        Step::Vector { player, x, y } => mini_game::apply_vector(g, player, *x, *y),
        Step::Atlas { player, node } => crate::game::atlas::unlock_atlas_node(g, player, node),
        Step::Rng { n } => {
            for _ in 0..*n {
                g.random();
            }
        }
        Step::Snapshot { label } => return Some(crate::game::io::snapshot::snapshot(g, label)),
    }
    None
}
