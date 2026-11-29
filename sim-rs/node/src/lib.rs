//! Node binding of the Rust combat engine (napi-rs). Built by `node/build.sh` into `node/pac_sim.node`.
//!
//! - `runFight(caseJson: string, withTrace?: boolean): string` — one fight, synchronous; returns a
//!   FightSummary JSON string (see pac_sim::trace::FightSummary).
//! - `runFights(casesJson: string[], threads?: number, withTrace?: boolean): Promise<string>` —
//!   many fights in parallel on a worker pool off the JS thread; resolves to a JSON array string.
//! - `runFightsSync(casesJson: string[], threads?: number, withTrace?: boolean): string` — same, but blocks
//!   the JS thread (default 1 thread); used by the lab planners (full-match/rust-combat.ts).
use napi::bindgen_prelude::*;
use napi_derive::napi;

#[napi(js_name = "runFight")]
pub fn run_fight(case_json: String, with_trace: Option<bool>) -> String {
    let s = pac_sim::trace::run_fight_json(&case_json, with_trace.unwrap_or(false));
    serde_json::to_string(&s).unwrap()
}

pub struct FightsTask {
    cases: Vec<String>,
    threads: usize,
    with_trace: bool,
}

impl Task for FightsTask {
    type Output = String;
    type JsValue = String;
    fn compute(&mut self) -> Result<String> {
        let cases = std::mem::take(&mut self.cases);
        let out = pac_sim::trace::run_fights_json(&cases, self.threads, self.with_trace);
        Ok(serde_json::to_string(&out).unwrap())
    }
    fn resolve(&mut self, _env: Env, output: String) -> Result<String> {
        Ok(output)
    }
}

#[napi(js_name = "runFights")]
pub fn run_fights(
    cases_json: Vec<String>,
    threads: Option<u32>,
    with_trace: Option<bool>,
) -> AsyncTask<FightsTask> {
    let threads = threads.map(|t| t as usize).unwrap_or_else(|| {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
    });
    AsyncTask::new(FightsTask {
        cases: cases_json,
        threads,
        with_trace: with_trace.unwrap_or(false),
    })
}

/// Synchronous batch. One thread runs directly on the calling JS thread. Wider batches
/// use scoped workers and return a JSON array string in input order.
/// For callers that cannot await (planners inside self-play workers that already run one process per core).
#[napi(js_name = "runFightsSync")]
pub fn run_fights_sync(
    cases_json: Vec<String>,
    threads: Option<u32>,
    with_trace: Option<bool>,
) -> String {
    let threads = threads.map(|t| t as usize).unwrap_or(1);
    let capture = with_trace.unwrap_or(false);
    let out = if threads <= 1 || cases_json.len() <= 1 {
        cases_json.iter().map(|s| pac_sim::trace::run_fight_json(s, capture)).collect()
    } else {
        pac_sim::trace::run_fights_json(&cases_json, threads, capture)
    };
    serde_json::to_string(&out).unwrap()
}

// port of game-room.ts:onCreate (the live game's local calendar selects seasonal Deerling).
fn local_month_day(env: &Env) -> Result<u32> {
    env.run_script("(()=>{const d=new Date();return (d.getMonth()+1)*100+d.getDate()})()")
}

/// Score the fleet's base formations in a single native call. An unsupported fight
/// returns no winner so the fleet can use its normal per-fight fallback.
#[napi(js_name = "chooseFormation")]
pub fn choose_formation(request_json: String) -> Result<Option<u32>> {
    let input = serde_json::from_str(&request_json).map_err(|e| Error::from_reason(format!("formation: {e}")))?;
    Ok(std::panic::catch_unwind(|| pac_sim::formation::choose(&input)).ok().flatten())
}

/// Score lineup trials and return confirmed proposals in their TypeScript selector order.
#[napi(js_name = "chooseLineup")]
pub fn choose_lineup(request_json: String) -> Result<Option<String>> {
    let input = serde_json::from_str(&request_json).map_err(|e| Error::from_reason(format!("lineup: {e}")))?;
    std::panic::catch_unwind(|| pac_sim::lineup::choose(&input)).ok().flatten()
        .map(|decision| serde_json::to_string(&decision).map_err(|e| Error::from_reason(e.to_string())))
        .transpose()
}

/// Run explicit Step JSON lines or a pac-game-log/1 recording. Returns a JSON snapshot array.
#[napi(js_name = "runGame")]
pub fn run_game(env: Env, config_json: String, log_jsonl: String) -> Result<String> {
    pac_sim::game::driver::run_game(&config_json, &log_jsonl, Some(local_month_day(&env)?))
        .map_err(Error::from_reason)
}

/// Per-worker game handle. Methods run synchronously on the owning JS thread.
#[napi]
pub struct GameHandle {
    inner: pac_sim::game::driver::GameHandle,
}

#[napi]
impl GameHandle {
    #[napi(constructor)]
    pub fn new(env: Env, config_json: String) -> Result<Self> {
        let inner =
            pac_sim::game::driver::GameHandle::new(&config_json, Some(local_month_day(&env)?))
                .map_err(Error::from_reason)?;
        Ok(Self { inner })
    }
    #[napi]
    pub fn step(&mut self, line_json: String) -> Result<Option<String>> {
        self.inner
            .step(&line_json)
            .map(|v| v.map(|s| s.to_string()))
            .map_err(Error::from_reason)
    }
    #[napi]
    pub fn snapshot(&self) -> String {
        self.inner.snapshot().to_string()
    }
    #[napi]
    pub fn random(&mut self) -> f64 {
        self.inner.random()
    }
    #[napi]
    pub fn next_uuid(&mut self) -> String {
        self.inner.next_uuid()
    }
    #[napi]
    pub fn sync_uuid(&mut self, counter: f64) -> Result<()> {
        if !counter.is_finite() || counter.fract() != 0.0 || !(0.0..=u32::MAX as f64).contains(&counter) {
            return Err(Error::from_reason("UUID counter must be an unsigned 32-bit integer"));
        }
        self.inner.sync_uuid(counter as u32).map_err(Error::from_reason)
    }
    #[napi]
    pub fn policy_state(&self) -> String {
        self.inner.policy_state().to_string()
    }
    #[napi]
    pub fn timed_options(&self) -> String {
        self.inner.timed_options().to_string()
    }
    #[napi]
    pub fn next_timer_delay(&self) -> Option<f64> {
        self.inner.next_timer_delay()
    }
    #[napi]
    pub fn step_with_random(&mut self, line: String, stream: String) -> Result<String> {
        let scope = serde_json::from_str(&stream).map_err(|e| Error::from_reason(format!("invalid policy random stream: {e}")))?;
        self.inner.step_with_random(&line, scope).map(|v| v.to_string()).map_err(Error::from_reason)
    }
    #[napi]
    pub fn grant(&mut self, player_id: String, input: String) -> Result<()> {
        self.inner.grant(&player_id, &input).map_err(Error::from_reason)
    }
    #[napi]
    pub fn policy_patch(&mut self, player_id: Option<String>) -> Result<String> {
        self.inner.policy_patch(player_id.as_deref()).map(|v| v.to_string()).map_err(Error::from_reason)
    }
    #[napi]
    pub fn policy_observation(&self, player_id: Option<String>) -> Result<String> {
        self.inner.policy_observation(player_id.as_deref()).map(|o| o.to_string()).map_err(Error::from_reason)
    }
    #[napi]
    pub fn status(&self) -> String {
        self.inner.status().to_string()
    }
}
