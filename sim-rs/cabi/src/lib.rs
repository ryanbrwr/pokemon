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
