//! C ABI of the Rust combat engine, for ctypes (see `cabi/pac_sim.py`).
//!
//! `char* pac_sim_run_fights(const char* cases_json_array, uint32_t threads, uint32_t with_trace)`
//! takes a JSON array of FightCase objects and returns a JSON array of FightSummary objects
//! (caller frees with `pac_sim_free`). Unsafe code is confined to the pointer conversions here.
use std::ffi::{CStr, CString, c_char};

/// # Safety
/// `cases` must be a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pac_sim_run_fights(
    cases: *const c_char,
    threads: u32,
    with_trace: u32,
) -> *mut c_char {
    let input = unsafe { CStr::from_ptr(cases) }.to_string_lossy();
    let out = match serde_json::from_str::<Vec<serde_json::Value>>(&input) {
        Ok(list) => {
            let strings: Vec<String> = list.iter().map(|v| v.to_string()).collect();
            let r =
                pac_sim::trace::run_fights_json(&strings, threads.max(1) as usize, with_trace != 0);
            serde_json::to_string(&r).unwrap()
        }
        Err(e) => format!(
            "{{\"error\":{}}}",
            serde_json::to_string(&e.to_string()).unwrap()
        ),
    };
    CString::new(out).unwrap().into_raw()
}

/// # Safety
/// `ptr` must be a caller-owned JSON string returned by this library and freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pac_sim_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(unsafe { CString::from_raw(ptr) });
    }
}

use pac_sim::game::driver::GameHandle;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_GAME: AtomicU64 = AtomicU64::new(1);
thread_local! {
    // Rc-backed games stay on their creating thread. Cross-thread and stale IDs produce errors.
    static GAMES:RefCell<HashMap<u64,GameHandle>>=RefCell::new(HashMap::new());
}

fn output(value: Result<serde_json::Value, String>) -> *mut c_char {
    let value = value.unwrap_or_else(|error| serde_json::json!({"error":error}));
    CString::new(value.to_string())
        .expect("JSON escapes NUL")
        .into_raw()
}

unsafe fn input<'a>(ptr: *const c_char) -> Result<&'a str, String> {
    if ptr.is_null() {
        return Err("null input string".into());
    }
    unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .map_err(|e| e.to_string())
}

// port of game-room.ts:onCreate (local day determines the seasonal Deerling).
fn local_month_day() -> Option<u32> {
    let mut calendar = std::mem::MaybeUninit::<libc::tm>::uninit();
    // time() and localtime_r() never share a mutable tm buffer with other engine threads.
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    if unsafe { libc::localtime_r(&now, calendar.as_mut_ptr()) }.is_null() {
        return None;
    }
    let day = unsafe { calendar.assume_init() };
    Some(((day.tm_mon + 1) * 100 + day.tm_mday) as u32)
}

fn with_game<T>(
    id: u64,
    f: impl FnOnce(&mut GameHandle) -> Result<T, String>,
) -> Result<T, String> {
    GAMES.with(|games| {
        games
            .borrow_mut()
            .get_mut(&id)
            .ok_or_else(|| "unknown game handle on this thread".to_string())
            .and_then(f)
    })
}

/// # Safety
/// config is a valid NUL-terminated UTF-8 JSON string. Returns JSON {handle} or {error};
/// free the returned string with pac_sim_free. Use the game only on its creating thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pac_game_new(config: *const c_char) -> *mut c_char {
    output((|| {
        let handle = GameHandle::new(unsafe { input(config) }?, local_month_day())?;
        let id = NEXT_GAME.fetch_add(1, Ordering::Relaxed);
        GAMES.with(|games| games.borrow_mut().insert(id, handle));
        Ok(serde_json::json!({"handle":id}))
    })())
}

/// # Safety
/// step is a valid NUL-terminated UTF-8 string. Returned JSON, including null, is owned by caller.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pac_game_step(id: u64, step: *const c_char) -> *mut c_char {
    output(with_game(id, |g| {
        Ok(g.step(unsafe { input(step) }?)?
            .unwrap_or(serde_json::Value::Null))
    }))
}

/// Return caller-owned JSON for the current snapshot.
#[unsafe(no_mangle)]
pub extern "C" fn pac_game_snapshot(id: u64) -> *mut c_char {
    output(with_game(id, |g| Ok(g.snapshot())))
}

/// Return the next draw from the room's Math.random stream as caller-owned JSON.
#[unsafe(no_mangle)]
pub extern "C" fn pac_game_random(id: u64) -> *mut c_char {
    output(with_game(id, |game| Ok(serde_json::json!(game.random()))))
}

#[unsafe(no_mangle)]
pub extern "C" fn pac_game_next_uuid(id: u64) -> *mut c_char {
    output(with_game(id, |game| Ok(serde_json::json!(game.next_uuid()))))
}

#[unsafe(no_mangle)]
pub extern "C" fn pac_game_sync_uuid(id: u64, counter: u32) -> *mut c_char {
    output(with_game(id, |game| {
        game.sync_uuid(counter)?;
        Ok(serde_json::Value::Null)
    }))
}

/// Room fields for town steering or policy reads that do not need player models.
#[unsafe(no_mangle)]
pub extern "C" fn pac_game_policy_state(id: u64) -> *mut c_char {
    output(with_game(id, |game| Ok(game.policy_state())))
}

#[unsafe(no_mangle)]
pub extern "C" fn pac_game_next_timer_delay(id: u64) -> *mut c_char {
    output(with_game(id, |game| Ok(serde_json::json!(game.next_timer_delay()))))
}

/// # Safety
/// Pass NULL for every player, or a valid NUL-terminated UTF-8 player ID.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pac_game_policy_observation(id: u64, player: *const c_char) -> *mut c_char {
    output(with_game(id, |game| {
        let player = if player.is_null() { None } else { Some(unsafe { input(player) }?) };
        game.policy_observation(player)
    }))
}

/// Return caller-owned JSON counters and unsupported markers.
#[unsafe(no_mangle)]
pub extern "C" fn pac_game_status(id: u64) -> *mut c_char {
    output(with_game(id, |g| Ok(g.status())))
}

/// Release a game on its creating thread. Returns 1 on success, 0 for an unknown handle.
#[unsafe(no_mangle)]
pub extern "C" fn pac_game_free(id: u64) -> u32 {
    GAMES.with(|games| games.borrow_mut().remove(&id).is_some() as u32)
}

/// # Safety
/// Both inputs must be valid NUL-terminated UTF-8 strings. Returns caller-owned JSON.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pac_game_run(config: *const c_char, log: *const c_char) -> *mut c_char {
    let result = (|| {
        pac_sim::game::driver::run_game(
            unsafe { input(config) }?,
            unsafe { input(log) }?,
            local_month_day(),
        )
    })();
    match result {
        Ok(encoded) => CString::new(encoded).expect("JSON escapes NUL").into_raw(),
        Err(error) => output(Err(error)),
    }
}

// --- Zero-copy batched binary environment C ABI (Milestone 0) ---

use pac_sim::policy::Policy;
use pac_sim::worker::batch_env::{
    ACTION_FEAT_DIM, BatchBuffers, BatchEnv, ENTITY_DIM, GLOBAL_DIM, MAX_ACTIONS, MAX_ENTITIES,
    NUM_ACTION_KINDS,
};
use std::sync::{LazyLock, Mutex};

static NEXT_BATCH: AtomicU64 = AtomicU64::new(1);
static BATCH_ENVS: LazyLock<Mutex<HashMap<u64, BatchEnv>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[repr(C)]
pub struct PacBatchBuffers {
    pub global: *mut f32,
    pub entities: *mut f32,
    pub entity_group: *mut i32,
    pub entity_count: *mut i32,
    pub action_feats: *mut f32,
    pub action_kind: *mut i32,
    pub action_entity_idx: *mut i32,
    pub action_target_hex: *mut i32,
    pub action_count: *mut i32,
    pub stage: *mut i32,
    pub phase: *mut i32,
    pub seat: *mut i32,
    pub life: *mut f32,
    pub done: *mut u8,
    pub placement: *mut i32,
    pub reward: *mut f32,
    pub round_hp_delta: *mut f32,
    pub round_result: *mut i32,
    pub teacher_action: *mut i32,
    pub teacher_steer: *mut f32,
    pub all_placements: *mut i32,
}

unsafe fn buffers_from_raw<'a>(
    raw: *const PacBatchBuffers,
    b: usize,
) -> Result<BatchBuffers<'a>, String> {
    if raw.is_null() {
        return Err("null PacBatchBuffers pointer".into());
    }
    let p = unsafe { &*raw };
    if p.global.is_null()
        || p.entities.is_null()
        || p.entity_group.is_null()
        || p.entity_count.is_null()
        || p.action_feats.is_null()
        || p.action_kind.is_null()
        || p.action_entity_idx.is_null()
        || p.action_target_hex.is_null()
        || p.action_count.is_null()
        || p.stage.is_null()
        || p.phase.is_null()
        || p.seat.is_null()
        || p.life.is_null()
        || p.done.is_null()
        || p.placement.is_null()
        || p.reward.is_null()
        || p.round_hp_delta.is_null()
        || p.round_result.is_null()
        || p.teacher_action.is_null()
        || p.teacher_steer.is_null()
        || p.all_placements.is_null()
    {
        return Err("one or more buffer pointers in PacBatchBuffers are null".into());
    }
    Ok(unsafe {
        BatchBuffers {
            global: std::slice::from_raw_parts_mut(p.global, b * GLOBAL_DIM),
            entities: std::slice::from_raw_parts_mut(p.entities, b * MAX_ENTITIES * ENTITY_DIM),
            entity_group: std::slice::from_raw_parts_mut(p.entity_group, b * MAX_ENTITIES),
            entity_count: std::slice::from_raw_parts_mut(p.entity_count, b),
            action_feats: std::slice::from_raw_parts_mut(
                p.action_feats,
                b * MAX_ACTIONS * ACTION_FEAT_DIM,
            ),
            action_kind: std::slice::from_raw_parts_mut(p.action_kind, b * MAX_ACTIONS),
            action_entity_idx: std::slice::from_raw_parts_mut(p.action_entity_idx, b * MAX_ACTIONS),
            action_target_hex: std::slice::from_raw_parts_mut(p.action_target_hex, b * MAX_ACTIONS),
            action_count: std::slice::from_raw_parts_mut(p.action_count, b),
            stage: std::slice::from_raw_parts_mut(p.stage, b),
            phase: std::slice::from_raw_parts_mut(p.phase, b),
            seat: std::slice::from_raw_parts_mut(p.seat, b),
            life: std::slice::from_raw_parts_mut(p.life, b),
            done: std::slice::from_raw_parts_mut(p.done, b),
            placement: std::slice::from_raw_parts_mut(p.placement, b),
            reward: std::slice::from_raw_parts_mut(p.reward, b),
            round_hp_delta: std::slice::from_raw_parts_mut(p.round_hp_delta, b),
            round_result: std::slice::from_raw_parts_mut(p.round_result, b),
            teacher_action: std::slice::from_raw_parts_mut(p.teacher_action, b),
            teacher_steer: std::slice::from_raw_parts_mut(p.teacher_steer, b * 2),
            all_placements: std::slice::from_raw_parts_mut(p.all_placements, b * 8),
        }
    })
}

/// Return caller-owned JSON describing the exact binary tensor shapes and action kinds.
#[unsafe(no_mangle)]
pub extern "C" fn pac_batch_schema() -> *mut c_char {
    output(Ok(serde_json::json!({
        "globalDim": GLOBAL_DIM,
        "maxEntities": MAX_ENTITIES,
        "entityDim": ENTITY_DIM,
        "maxActions": MAX_ACTIONS,
        "actionFeatDim": ACTION_FEAT_DIM,
        "numActionKinds": NUM_ACTION_KINDS,
        "actionKinds": pac_sim::training::KINDS,
    })))
}

/// # Safety
/// `opponent_policy_json` may be NULL (uses default Policy) or a valid NUL-terminated JSON string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pac_batch_new(
    num_envs: u32,
    num_threads: u32,
    opponent_policy_json: *const c_char,
    auto_reset: u32,
    record_teacher: u32,
    all_seats: u32,
) -> *mut c_char {
    output((|| {
        let policy = if opponent_policy_json.is_null() {
            Policy::default()
        } else {
            let text = unsafe { input(opponent_policy_json) }?;
            if text.trim().is_empty() {
                Policy::default()
            } else {
                let val: serde_json::Value =
                    serde_json::from_str(text).map_err(|e| format!("invalid policy JSON: {e}"))?;
                Policy::from_value(&val)?
            }
        };
        let env = BatchEnv::new(
            num_envs as usize,
            num_threads as usize,
            policy,
            auto_reset != 0,
            record_teacher != 0,
            all_seats != 0,
        )?;
        let id = NEXT_BATCH.fetch_add(1, Ordering::Relaxed);
        BATCH_ENVS
            .lock()
            .map_err(|_| "batch env lock poisoned".to_string())?
            .insert(id, env);
        Ok(serde_json::json!({ "handle": id }))
    })())
}

/// # Safety
/// `seeds` (len `num_envs`), `seats` (len `num_envs`), and `out` buffers must be valid writable memory.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pac_batch_reset(
    handle: u64,
    seeds: *const i64,
    seats: *const i32,
    out: *const PacBatchBuffers,
) -> *mut c_char {
    output((|| {
        if seeds.is_null() || seats.is_null() {
            return Err("null seeds or seats pointer".into());
        }
        let guard = BATCH_ENVS
            .lock()
            .map_err(|_| "batch env lock poisoned".to_string())?;
        let env = guard
            .get(&handle)
            .ok_or_else(|| "unknown batch env handle".to_string())?;
        let b = env.num_envs();
        let seeds_slice = unsafe { std::slice::from_raw_parts(seeds, b) };
        let seats_slice = unsafe { std::slice::from_raw_parts(seats, b) };
        let mut buffers = unsafe { buffers_from_raw(out, b) }?;
        env.reset(seeds_slice, seats_slice, &mut buffers)?;
        Ok(serde_json::Value::Null)
    })())
}

/// # Safety
/// `actions` (len `num_envs`), `steer` (len `num_envs * 2`), and `out` buffers must be valid memory.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pac_batch_step(
    handle: u64,
    actions: *const i32,
    steer: *const f32,
    out: *const PacBatchBuffers,
) -> *mut c_char {
    output((|| {
        if actions.is_null() || steer.is_null() {
            return Err("null actions or steer pointer".into());
        }
        let guard = BATCH_ENVS
            .lock()
            .map_err(|_| "batch env lock poisoned".to_string())?;
        let env = guard
            .get(&handle)
            .ok_or_else(|| "unknown batch env handle".to_string())?;
        let b = env.num_envs();
        let actions_slice = unsafe { std::slice::from_raw_parts(actions, b) };
        let steer_flat = unsafe { std::slice::from_raw_parts(steer, b * 2) };
        let steer_pairs: Vec<[f32; 2]> = steer_flat.chunks_exact(2).map(|c| [c[0], c[1]]).collect();
        let mut buffers = unsafe { buffers_from_raw(out, b) }?;
        env.step(actions_slice, &steer_pairs, &mut buffers)?;
        Ok(serde_json::Value::Null)
    })())
}

/// Free a BatchEnv handle and join its worker threads. Returns 1 on success, 0 if unknown.
#[unsafe(no_mangle)]
pub extern "C" fn pac_batch_free(handle: u64) -> u32 {
    BATCH_ENVS
        .lock()
        .ok()
        .and_then(|mut map| map.remove(&handle))
        .is_some() as u32
}
