//! port of @colyseus/timer ClockTimer + Delayed (room.clock), as driven by the lab's
//! SelfPlayRoom (`useSimulationClock`: `clock.now()` = simulationTime, advanced by
//! `advanceSimulationClock(dt)` then `clock.tick()`).
//!
//! FROZEN framework (implemented). Exact upstream semantics that matter for RNG order:
//! * `tick` walks `delayed` from the LAST entry to the first (`while (i--)`), so timers that come
//!   due on the same tick fire in reverse registration order;
//! * a finished timeout stays in the list (inactive) until the next `tick` reaches it;
//! * timers added during a tick are appended and not visited until the next tick;
//! * an interval fires at most once per tick (`elapsedTime -= time`).
//! In live rooms (and self-play, which patches `globalThis.setTimeout` to `room.clock.setTimeout`)
//! every fight's `setTimeout` goes through this one clock: fight timers are queued here by
//! `lockstep::drain_fight_timers`, tagged with the fight they belong to.

use crate::core::simulation::Simulation;
use crate::game::Game;

pub enum Job {
    /// game-level callback (`this.clock.setTimeout(() => ..)` in rooms/commands/models)
    Game(Box<dyn FnOnce(&mut Game)>),
    /// game-level interval
    Interval(Box<dyn FnMut(&mut Game)>),
    /// a fight's `setTimeout` (core `Simulation::set_timeout` closure), run with that fight's
    /// shared state swapped in (`lockstep::with_fight`). `fight` = `Fight::id`.
    Fight { fight: String, run: Option<Box<dyn FnOnce(&mut Simulation)>> },
}

pub struct Delayed {
    pub id: u64,
    pub active: bool,
    pub paused: bool,
    pub elapsed_time: f64,
    pub time: f64,
    pub job: Job,
}

pub struct Clock {
    /// `clock.currentTime` (= SelfPlayRoom.simulationTime, ms)
    pub current_time: f64,
    /// `clock.deltaTime` of the last tick
    pub delta_time: f64,
    /// `clock.elapsedTime`
    pub elapsed_time: f64,
    pub delayed: Vec<Delayed>,
    next_id: u64,
    /// `elapsedTime` of intervals already dropped from `delayed` (inactive), for snapshots of
    /// handles the game still holds (`pokemon.cook.cookingProcess`)
    pub retired: std::collections::HashMap<u64, (f64, f64)>,
}

impl Default for Clock {
    fn default() -> Self {
        Clock { current_time: 0.0, delta_time: 0.0, elapsed_time: 0.0, delayed: vec![], next_id: 0, retired: Default::default() }
    }
}

impl Clock {
    fn push(&mut self, time: f64, job: Job) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.delayed.push(Delayed { id, active: true, paused: false, elapsed_time: 0.0, time, job });
        id
    }

    /// `clock.setTimeout(handler, time)` → handle for `clear`
    pub fn set_timeout(&mut self, time: f64, run: impl FnOnce(&mut Game) + 'static) -> u64 {
        self.push(time, Job::Game(Box::new(run)))
    }

    /// `clock.setInterval(handler, time)`
    pub fn set_interval(&mut self, time: f64, run: impl FnMut(&mut Game) + 'static) -> u64 {
        self.push(time, Job::Interval(Box::new(run)))
    }

    /// a fight timer (see `lockstep::drain_fight_timers`)
    pub fn set_fight_timeout(&mut self, fight: &str, time: f64, run: Box<dyn FnOnce(&mut Simulation)>) -> u64 {
        self.push(time, Job::Fight { fight: fight.to_string(), run: Some(run) })
    }

    /// `delayed.clear()`
    pub fn clear(&mut self, id: u64) {
        if let Some(d) = self.delayed.iter_mut().find(|d| d.id == id) {
            d.active = false;
        }
    }

    /// `(active, paused, elapsedTime, time)` of a timer handle, if known
    pub fn handle_state(&self, id: u64) -> Option<(bool, bool, f64, f64)> {
        match self.delayed.iter().find(|d| d.id == id) {
            Some(d) => Some((d.active, d.paused, d.elapsed_time, d.time)),
            None => self.retired.get(&id).map(|&(e, t)| (false, false, e, t)),
        }
    }

    /// `delayed.time - delayed.elapsedTime` of the soonest active, unpaused timer
    /// (used by SelfPlayRoom.resolvePreparationTimers).
    pub fn next_due_in(&self) -> Option<f64> {
        self.delayed.iter().filter(|d| d.active && !d.paused).map(|d| d.time - d.elapsed_time).reduce(crate::js::min)
    }
}

/// `advanceSimulationClock(dt)`: `simulationTime += dt; clock.tick()` — fires due timers in
/// ClockTimer order. Handlers run with `&mut Game`; fight handlers through `lockstep`.
pub fn advance(g: &mut Game, dt: f64) {
    g.clock.current_time += dt;
    g.clock.delta_time = dt;
    g.clock.elapsed_time += dt;
    let mut i = g.clock.delayed.len();
    while i > 0 {
        i -= 1;
        if i >= g.clock.delayed.len() {
            continue;
        }
        if !g.clock.delayed[i].active {
            let d = g.clock.delayed.remove(i);
            if matches!(d.job, Job::Interval(_)) {
                g.clock.retired.insert(d.id, (d.elapsed_time, d.time));
            }
            continue;
        }
        // Delayed.tick
        let d = &mut g.clock.delayed[i];
        if d.paused {
            continue;
        }
        d.elapsed_time += dt;
        if d.elapsed_time < d.time {
            continue;
        }
        // Delayed.execute: take the handler out so it can borrow the whole game
        let id = d.id;
        let time = d.time;
        match &mut d.job {
            Job::Game(_) => {
                d.active = false;
                let Job::Game(run) = std::mem::replace(&mut d.job, Job::Fight { fight: String::new(), run: None }) else { unreachable!() };
                run(g);
            }
            Job::Fight { .. } => {
                d.active = false;
                let Job::Fight { fight, run } = std::mem::replace(&mut d.job, Job::Fight { fight: String::new(), run: None }) else { unreachable!() };
                if let Some(run) = run {
                    crate::game::lockstep::run_fight_timer(g, &fight, run);
                }
            }
            Job::Interval(_) => {
                d.elapsed_time -= time;
                let Job::Interval(mut run) = std::mem::replace(&mut d.job, Job::Fight { fight: String::new(), run: None }) else { unreachable!() };
                run(g);
                // put the interval back unless it was cleared meanwhile
                if let Some(d) = g.clock.delayed.iter_mut().find(|d| d.id == id) {
                    d.job = Job::Interval(run);
                }
            }
        }
    }
}
