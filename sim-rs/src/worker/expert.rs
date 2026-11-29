//! Simulator search targets (expert iteration) for preparation-phase economy decisions.
//!
//! At a sampled preparation decision of a direct-action seat whose menu offers a reroll or an XP
//! purchase, the worker forks the process once per (candidate, continuation). Each child forces
//! its candidate (reroll, buy XP, end the turn, optionally the network's top option), reseeds the
//! simulator and the network seats' sampling streams with a continuation seed shared across
//! candidates (common random numbers), plays on with the current policy and Craft opponents to a
//! fixed horizon, writes its score to a pipe and exits without unwinding. The parent never draws
//! from any stream, so the real game is the same with the flag on or off. The mean score of each
//! candidate becomes a target distribution on the recorded decision (`Decision::search_target`)
//! that the optimizer trains toward with `searchTargetWeight`.
//!
//! `--rl-search-kinds` extends the same search to other decision groups. A menu that offers a buy,
//! a sell, a pick (`choice`) or a carousel target (`town`) is searched at that kind's own rate; the
//! candidates are the network's N most probable options of the kind, Craft's choice in the menu,
//! the sampled option and `advance`. Only evaluated options carry a value (`search_values`); the
//! loss renormalizes the policy over them and leaves every other option alone. A forced carousel
//! target is held until the avatar takes it. `--rl-search-critic` adds the critic's value at the
//! horizon to the score, and `--rl-search-full-fraction` plays that share of searches to the end.
//!
//! `--rl-search-probe=3,5` measures which horizon and scoring pick better options. Every
//! continuation then plays to the end and also reports its score after each listed number of
//! fights. For each rule (HP + wealth at a horizon, with or without the critic, the critic alone,
//! final placement) the option it picks on half of the continuations is compared with the sampled
//! option on the final placements of the other half, so the gain is free of selection bias.
use super::actors::Actors;
use crate::{
    game::{Game, Seat, enums::GamePhaseState},
    js::Rng,
    policy::Policy,
    training::{ActionOption, Decision, Learner},
};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

static IN_CHILD: AtomicBool = AtomicBool::new(false);
thread_local! {static CHILD:RefCell<Option<Child>>=const{RefCell::new(None)};}
struct Child {
    fd: i32,
    seat: Seat,
    done_stage: u32,
    wealth: f64,
    critic: f64,
    reseed: Option<i32>,
    /// Carousel target (stage, x, y) this continuation holds until the menu stops offering it.
    hold: Option<(u32, f64, f64)>,
    /// Horizons (fights, stage reached) still to report on the way to the end.
    probes: Vec<(u32, u32)>,
}
/// One continuation's result: its score and, in probe mode, (fights, HP + wealth, critic) readings.
struct Playout {
    score: f64,
    probes: Vec<(u32, f64, f64)>,
}
/// Score units per unit of critic value in the probe rule that blends both.
const PROBE_CRITIC: f64 = 50.;
const ECONOMY: [&str; 3] = ["reroll", "xp", "advance"];
/// Decision groups, in the order a menu eligible for several is assigned (rarest first).
pub const KINDS: [&str; 5] = ["choice", "town", "sell", "buy", "economy"];
const ECONOMY_KIND: usize = 4;

#[derive(Clone, Debug)]
pub struct Settings {
    /// Probability that an economy menu (reroll or XP on offer) is searched.
    pub rate: f64,
    /// Most menus searched per seat and preparation phase.
    pub per_stage: u32,
    /// Continuations per candidate.
    pub k: usize,
    /// Fights played after the decision before scoring; 0 plays to the end and scores placement.
    pub horizon: u32,
    /// Score weight of one gold of wealth (gold, unit sell value, invested XP) against one HP.
    pub wealth: f64,
    /// Softmax temperature over candidate values in score units; 0 is the (tie-split) best option.
    pub temperature: f64,
    /// Also search the network's most probable option when it is not an economy option.
    pub top: bool,
    /// Also ask Craft (the scripted opponent policy) what it spends on from the same state.
    pub craft: bool,
    pub from_stage: u32,
    pub through_stage: u32,
    pub timeout: u32,
    /// Searched decision groups, indexed like [`KINDS`].
    pub kinds: [bool; 5],
    /// Per-kind overrides of `rate` and `per_stage`.
    pub kind_rate: [Option<f64>; 5],
    pub kind_per_stage: [Option<u32>; 5],
    /// Options of the searched kind evaluated, most probable first (buy, sell, choice, town).
    pub options: usize,
    /// Economy searches also evaluate the sampled option and Craft's choice (other kinds always do).
    pub chosen: bool,
    /// Score units added per unit of the critic's value (placement credit scale) at the horizon.
    pub critic: f64,
    /// Share of searched decisions played to the end (horizon 0) instead of `horizon`.
    pub full_fraction: f64,
    /// Continuations per candidate for those; 0 uses `k`.
    pub full_k: usize,
    /// `--rl-search-act`: the real game plays the search's best option at a searched decision
    /// (the sampled option when it ties the best). Implies `chosen`.
    pub act: bool,
    /// Horizons in fights whose scores every continuation reports on its way to the end.
    pub probes: Vec<u32>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            rate: 0.25,
            per_stage: 1,
            k: 4,
            horizon: 3,
            wealth: 0.5,
            temperature: 0.,
            top: false,
            craft: false,
            from_stage: 2,
            through_stage: 40,
            timeout: 300,
            kinds: [false, false, false, false, true],
            kind_rate: [None; 5],
            kind_per_stage: [None; 5],
            options: 4,
            chosen: false,
            critic: 0.,
            full_fraction: 0.,
            full_k: 0,
            act: false,
            probes: vec![],
        }
    }
}
impl Settings {
    /// Parses one `--rl-search-*` worker option; returns false for any other option.
    pub fn argument(this: &mut Option<Self>, key: &str, v: &str) -> Result<bool, String> {
        let num = || {
            v.parse::<f64>()
                .ok()
                .filter(|x| x.is_finite())
                .ok_or_else(|| format!("invalid number in {key}={v}"))
        };
        let int = || {
            v.parse::<u32>()
                .map_err(|_| format!("invalid integer in {key}={v}"))
        };
        if key == "--rl-search-targets" && v.is_empty() {
            this.get_or_insert_with(Self::default);
            return Ok(true);
        }
        if !key.starts_with("--rl-search-") || key == "--rl-search-target-weight" {
            return Ok(false);
        }
        let s = this
            .as_mut()
            .ok_or_else(|| format!("{key} requires --rl-search-targets"))?;
        for (i, kind) in KINDS.iter().enumerate() {
            if key.strip_prefix("--rl-search-rate-") == Some(kind) {
                s.kind_rate[i] = Some(num()?);
                return Ok(true);
            }
            if key.strip_prefix("--rl-search-per-stage-") == Some(kind) {
                s.kind_per_stage[i] = Some(int()?);
                return Ok(true);
            }
        }
        match key {
            "--rl-search-kinds" => {
                s.kinds = [false; 5];
                for name in v.split(',') {
                    let i = KINDS
                        .iter()
                        .position(|k| *k == name)
                        .ok_or_else(|| format!("unknown search kind {name} (of {})", KINDS.join(",")))?;
                    s.kinds[i] = true;
                }
            }
            "--rl-search-options" => s.options = int()? as usize,
            "--rl-search-probe" => {
                s.probes = v
                    .split(',')
                    .map(|x| x.parse::<u32>().map_err(|_| format!("invalid horizon in {key}={v}")))
                    .collect::<Result<_, _>>()?;
                s.chosen = true
            }
            "--rl-search-chosen" if v.is_empty() => s.chosen = true,
            "--rl-search-act" if v.is_empty() => {
                s.act = true;
                s.chosen = true
            }
            "--rl-search-critic" => s.critic = num()?,
            "--rl-search-full-fraction" => s.full_fraction = num()?,
            "--rl-search-full-continuations" => s.full_k = int()? as usize,
            "--rl-search-rate" => s.rate = num()?,
            "--rl-search-per-stage" => s.per_stage = int()?,
            "--rl-search-continuations" => s.k = int()? as usize,
            "--rl-search-horizon" => s.horizon = int()?,
            "--rl-search-wealth" => s.wealth = num()?,
            "--rl-search-temperature" => s.temperature = num()?,
            "--rl-search-top" if v.is_empty() => s.top = true,
            "--rl-search-craft" if v.is_empty() => s.craft = true,
            "--rl-search-from-stage" => s.from_stage = int()?,
            "--rl-search-through-stage" => s.through_stage = int()?,
            "--rl-search-timeout" => s.timeout = int()?,
            _ => return Ok(false),
        }
        Ok(true)
    }
    pub fn verify(&self) -> Result<(), String> {
        if !(0.0..=1.).contains(&self.rate)
            || !(1..=64).contains(&self.per_stage)
            || !(1..=32).contains(&self.k)
            || self.horizon > 40
            || !(0.0..=10.).contains(&self.wealth)
            || !(0.0..=100.).contains(&self.temperature)
            || self.from_stage > self.through_stage
            || !(1..=3600).contains(&self.timeout)
            || !self.kinds.contains(&true)
            || self.kind_rate.iter().flatten().any(|r| !(0.0..=1.).contains(r))
            || self.kind_per_stage.iter().flatten().any(|n| !(1..=64).contains(n))
            || !(1..=16).contains(&self.options)
            || !(0.0..=1000.).contains(&self.critic)
            || !(0.0..=1.).contains(&self.full_fraction)
            || self.full_k > 32
            || self.probes.iter().any(|h| !(1..=40).contains(h))
            || self.probes.windows(2).any(|w| w[0] >= w[1])
            || !self.probes.is_empty() && (self.k < 2 || self.act)
        {
            return Err("invalid simulator search settings".into());
        }
        Ok(())
    }
    pub fn describe(&self) -> Value {
        let mut v = json!({"rate":self.rate,"perStage":self.per_stage,"continuations":self.k,"horizon":self.horizon,"wealth":self.wealth,
            "temperature":self.temperature,"top":self.top,"craft":self.craft,
            "fromStage":self.from_stage,"throughStage":self.through_stage});
        if !self.probes.is_empty() {
            v["probes"] = json!(self.probes);
        }
        if self.kinds != Self::default().kinds || self.chosen || self.critic > 0. || self.full_fraction > 0. {
            let mut kinds = json!({});
            for (i, kind) in KINDS.iter().enumerate().filter(|(i, _)| self.kinds[*i]) {
                kinds[*kind] = json!({"rate":self.kind_rate[i].unwrap_or(self.rate),
                    "perStage":self.kind_per_stage[i].unwrap_or(self.per_stage)});
            }
            v["kinds"] = kinds;
            v["options"] = json!(self.options);
            v["chosen"] = json!(self.chosen);
            v["act"] = json!(self.act);
            v["critic"] = json!(self.critic);
            v["fullFraction"] = json!(self.full_fraction);
            v["fullContinuations"] = json!(if self.full_k > 0 { self.full_k } else { self.k });
        }
        v
    }
}

pub struct Expert<'a> {
    cfg: Settings,
    craft: Option<&'a Policy>,
    seed: i64,
    seat: Seat,
    stage: u32,
    /// Eligible and searched menus of each kind in the current stage.
    menus: [u32; 5],
    searched: [u32; 5],
    pub rows: Vec<Value>,
    pub ms: f64,
    pub children: usize,
    pub failed: usize,
}
fn mix(seed: i64, seat: Seat, stage: u32, salt: i32) -> i32 {
    (seed as i32)
        ^ (seat as i32 + 1).wrapping_mul(0x9e3779b1u32 as i32)
        ^ (stage as i32).wrapping_mul(0x85ebca6bu32 as i32)
        ^ salt.wrapping_mul(0x27d4eb2d)
}
impl<'a> Expert<'a> {
    pub fn new(cfg: Settings, craft: Option<&'a Policy>, seed: i64, seat: Seat) -> Self {
        Self {
            cfg,
            craft,
            seed,
            seat,
            stage: 0,
            menus: [0; 5],
            searched: [0; 5],
            rows: vec![],
            ms: 0.,
            children: 0,
            failed: 0,
        }
    }
    /// Labels the decision just recorded. Returns the forced option in a continuation child.
    /// `craft_choice` is Craft's choice in this menu when the caller knows it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn label(
        &mut self,
        g: &mut Game,
        model: &Learner,
        state: &[f64],
        options: &[ActionOption],
        extra: &[f64],
        model_stage: u32,
        sampled: usize,
        craft_choice: Option<usize>,
        decision: &mut Decision,
        rng: &mut Rng,
    ) -> Result<Outcome, String> {
        let stage = g.state.stage_level as u32;
        if IN_CHILD.load(Ordering::Relaxed) || stage < self.cfg.from_stage || stage > self.cfg.through_stage {
            return Ok(Outcome::Unsearched);
        }
        let phase = g.state.phase;
        let has = |kind: &str| options.iter().any(|o| o.kind == kind);
        let pick = phase == GamePhaseState::PICK;
        let eligible = [
            has("choice"),
            phase == GamePhaseState::TOWN && options.iter().filter(|o| o.kind == "town").count() > 1,
            pick && has("sell"),
            pick && has("buy"),
            pick && (has("reroll") || has("xp")),
        ];
        if !(0..5).any(|i| eligible[i] && self.cfg.kinds[i]) {
            return Ok(Outcome::Unsearched);
        }
        // Every eligible menu of a kind is searched with probability `rate`, at most `per_stage`
        // per seat and stage. The draw is a hash of (seed, seat, stage, kind, menu ordinal), so
        // sampling never touches a stream the game reads. A menu drawn for several kinds goes to
        // the first in `KINDS`.
        if stage != self.stage {
            self.stage = stage;
            self.menus = [0; 5];
            self.searched = [0; 5];
        }
        let mut found = None;
        for i in 0..5 {
            if !(eligible[i] && self.cfg.kinds[i]) {
                continue;
            }
            let ordinal = self.menus[i];
            self.menus[i] += 1;
            // The economy salt is the one this search has always used.
            let salt = 0x5eac + ordinal as i32 + (ECONOMY_KIND - i) as i32 * 0x10000;
            if found.is_none()
                && self.searched[i] < self.cfg.kind_per_stage[i].unwrap_or(self.cfg.per_stage)
                && Rng::new(mix(self.seed, self.seat, stage, salt)).next()
                    < self.cfg.kind_rate[i].unwrap_or(self.cfg.rate)
            {
                found = Some((i, salt));
            }
        }
        let Some((kind, salt)) = found else {
            return Ok(Outcome::Unsearched);
        };
        let started = Instant::now();
        let priors = model.search_priors(state, options, extra, model_stage)?;
        // A steering row needs its continuous direction and cannot be forced as a menu option.
        let forcible = |i: usize| options[i].kind != "steer";
        let top = (0..priors.len()).fold(0, |b, i| if priors[i] > priors[b] { i } else { b });
        let mut candidates: Vec<usize> = if kind == ECONOMY_KIND {
            ECONOMY
                .iter()
                .filter_map(|k| options.iter().position(|o| o.kind == *k))
                .collect()
        } else {
            let mut of_kind: Vec<usize> =
                (0..options.len()).filter(|&i| options[i].kind == KINDS[kind]).collect();
            of_kind.sort_by(|a, b| priors[*b].total_cmp(&priors[*a]).then(a.cmp(b)));
            of_kind.truncate(self.cfg.options);
            of_kind
        };
        let mut add = |c: Option<usize>| {
            if let Some(c) = c.filter(|c| forcible(*c) && !candidates.contains(c)) {
                candidates.push(c)
            }
        };
        if kind != ECONOMY_KIND || self.cfg.chosen {
            add(craft_choice);
            add(Some(sampled));
            add(options.iter().position(|o| o.kind == "advance"));
        }
        if self.cfg.top {
            add(Some(top));
        }
        if candidates.len() < 2 {
            return Ok(Outcome::Unsearched);
        }
        self.searched[kind] += 1;
        let full = self.cfg.horizon == 0
            || !self.cfg.probes.is_empty()
            || self.cfg.full_fraction > 0.
                && Rng::new(mix(self.seed, self.seat, stage, salt ^ 0x00f1_0000)).next() < self.cfg.full_fraction;
        let horizon = if full { 0 } else { self.cfg.horizon };
        let continuations = if full && self.cfg.full_k > 0 { self.cfg.full_k } else { self.cfg.k };
        let before = self.children;
        let mut values = vec![];
        let mut traces = vec![];
        for &c in &candidates {
            let mut scores = vec![];
            let mut trace = vec![];
            for k in 0..continuations {
                self.children += 1;
                match self.fork(g, rng, k as i32 + 1, false, horizon)? {
                    Fork::Child => return Ok(Outcome::Continue(c)),
                    Fork::Parent(Some(text)) => match playout(&text, self.cfg.probes.len()) {
                        Some(p) => {
                            scores.push(p.score);
                            trace.push(p)
                        }
                        None => self.failed += 1,
                    },
                    Fork::Parent(None) => self.failed += 1,
                }
            }
            values.push(scores);
            traces.push(trace);
        }
        let craft = if self.cfg.craft && self.craft.is_some() {
            match self.fork(g, rng, 0, true, horizon)? {
                Fork::Child => unreachable!("craft readout child returned"),
                Fork::Parent(line) => line.map(|l| {
                    let f: Vec<&str> = l.split_whitespace().collect();
                    let mut kinds = vec![];
                    if f.get(1) == Some(&"1") {
                        kinds.push("reroll")
                    }
                    if f.get(2) == Some(&"1") {
                        kinds.push("xp")
                    }
                    if kinds.is_empty() {
                        kinds.push("advance")
                    }
                    kinds
                }),
            }
        } else {
            None
        };
        self.ms += started.elapsed().as_secs_f64() * 1000.;
        if values.iter().any(Vec::is_empty) {
            return Ok(Outcome::Unsearched);
        }
        let means: Vec<f64> = values
            .iter()
            .map(|v| v.iter().sum::<f64>() / v.len() as f64)
            .collect();
        let best_value = means.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let weights: Vec<f64> = if self.cfg.temperature > 0. {
            means
                .iter()
                .map(|m| crate::js::exp((m - best_value) / self.cfg.temperature))
                .collect()
        } else {
            means
                .iter()
                .map(|m| f64::from(*m >= best_value - 1e-9))
                .collect()
        };
        let total = weights.iter().sum::<f64>();
        let mut target = vec![0.; options.len()];
        for (&c, w) in candidates.iter().zip(&weights) {
            target[c] = w / total;
        }
        let best = candidates[(0..means.len()).fold(0, |b, i| if means[i] > means[b] { i } else { b })];
        decision.search_target = Some(target);
        decision.search_horizon = Some(horizon);
        decision.search_values = Some(
            candidates
                .iter()
                .zip(&values)
                .zip(&means)
                .map(|((&index, v), &mean)| crate::training::SearchValue {
                    index,
                    mean,
                    sd: (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / v.len() as f64).sqrt(),
                    n: v.len(),
                })
                .collect(),
        );
        let mean_of = |i: usize| candidates.iter().position(|c| *c == i).map(|p| means[p]);
        // Against another option: is it as good as the best, and how much value does it give up?
        let compare = |i: Option<usize>| match i.and_then(mean_of) {
            Some(m) => json!({"best":m >= best_value - 1e-9,"gap":best_value - m}),
            None => Value::Null,
        };
        // Acting keeps the sampled option unless the search found a strictly better one.
        let act = (self.cfg.act && forcible(sampled)).then(|| {
            if mean_of(sampled).is_some_and(|m| m >= best_value - 1e-9) { sampled } else { best }
        });
        if let Some(a) = act.filter(|a| *a != sampled) {
            decision.chosen = a;
            decision.steering = None;
            decision.log_probability = Some(crate::js::log(priors[a].max(f64::from_bits(1))));
        }
        let rules = candidates
            .iter()
            .position(|c| *c == sampled)
            .filter(|_| !self.cfg.probes.is_empty() && traces.iter().all(|t| t.len() == continuations))
            .map(|at| rules(&self.cfg, &traces, at));
        let name = KINDS[kind];
        let kind = |i: usize| options[i].kind.as_str();
        self.rows.push(json!({
            "stage":stage,"kind":name,"horizon":horizon,"children":self.children-before,"options":options.len(),
            "againstSampled":compare(Some(sampled)),"againstTop":compare(Some(top)),"againstCraft":compare(craft_choice),
            "rules":rules,
            "craftChoice":craft_choice.map(kind),"acted":act.map(kind),"actedDiffers":act.map(|a| a != sampled),
            "candidates":candidates.iter().zip(&values).map(|(&c,v)|{
                let m=v.iter().sum::<f64>()/v.len() as f64;
                let sd=(v.iter().map(|x|(x-m).powi(2)).sum::<f64>()/v.len() as f64).sqrt();
                json!({"kind":kind(c),"index":c,"prior":priors[c],"mean":m,"sd":sd,"n":v.len()})
            }).collect::<Vec<_>>(),
            "best":kind(best),"tied":weights.iter().filter(|w|**w==1.).count()>1&&self.cfg.temperature==0.,
            "sampled":kind(sampled),"top":kind(top),"craft":craft,
            "ms":started.elapsed().as_secs_f64()*1000.,
        }));
        Ok(act.map_or(Outcome::Unsearched, Outcome::Act))
    }
    fn fork(
        &self,
        g: &mut Game,
        rng: &mut Rng,
        salt: i32,
        craft: bool,
        horizon: u32,
    ) -> Result<Fork, String> {
        let mut fds = [0i32; 2];
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            return Err(format!("search pipe: {}", std::io::Error::last_os_error()));
        }
        let pid = unsafe { libc::fork() };
        if pid < 0 {
            unsafe {
                libc::close(fds[0]);
                libc::close(fds[1]);
            }
            return Err(format!("search fork: {}", std::io::Error::last_os_error()));
        }
        if pid == 0 {
            unsafe {
                libc::close(fds[0]);
                libc::alarm(self.cfg.timeout);
            }
            IN_CHILD.store(true, Ordering::Relaxed);
            if craft {
                craft_readout(g, self.seat, self.seed, self.craft.unwrap(), fds[1]);
            }
            let stage = g.state.stage_level as u32;
            let seed = mix(self.seed, self.seat, stage, salt);
            g.world.rng.reseed(seed);
            *rng = Rng::new(seed ^ 0x3c6ef372);
            CHILD.with(|c| {
                *c.borrow_mut() = Some(Child {
                    fd: fds[1],
                    seat: self.seat,
                    done_stage: if horizon == 0 { u32::MAX } else { stage + horizon },
                    wealth: self.cfg.wealth,
                    critic: self.cfg.critic,
                    reseed: Some(seed),
                    hold: None,
                    probes: self.cfg.probes.iter().map(|h| (*h, stage + h)).collect(),
                })
            });
            return Ok(Fork::Child);
        }
        unsafe { libc::close(fds[1]) };
        let mut out = vec![];
        let mut buf = [0u8; 256];
        loop {
            let n = unsafe { libc::read(fds[0], buf.as_mut_ptr().cast(), buf.len()) };
            if n > 0 {
                out.extend_from_slice(&buf[..n as usize]);
            } else if n == 0
                || std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted
            {
                break;
            }
        }
        unsafe { libc::close(fds[0]) };
        let mut status = 0;
        while unsafe { libc::waitpid(pid, &mut status, 0) } < 0
            && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
        {}
        let line = String::from_utf8_lossy(&out).trim().to_string();
        Ok(Fork::Parent(
            (libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0 && !line.is_empty())
                .then_some(line),
        ))
    }
}
/// What the caller does after [`Expert::label`].
pub(super) enum Outcome {
    /// Play the sampled option.
    Unsearched,
    /// A continuation child: play this option, then the policy.
    Continue(usize),
    /// The real game plays this option (`--rl-search-act`); the decision already records it.
    Act(usize),
}
enum Fork {
    Child,
    Parent(Option<String>),
}

/// Parses a continuation's output: probe lines `p fights score critic`, then the final line.
fn playout(text: &str, probes: usize) -> Option<Playout> {
    let mut out = Playout { score: f64::NAN, probes: vec![] };
    for line in text.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.first() == Some(&"p") {
            out.probes.push((f.get(1)?.parse().ok()?, f.get(2)?.parse().ok()?, f.get(3)?.parse().ok()?));
        } else {
            out.score = f.first()?.parse().ok()?;
        }
    }
    (out.score.is_finite() && out.probes.len() == probes).then_some(out)
}
/// Held-out gain of each selection rule over the sampled option (candidate `sampled`), in
/// placement credit: the rule picks on one half of the continuations (keeping the sampled option
/// unless another is strictly better) and is scored on the final placements of the other half.
fn rules(cfg: &Settings, traces: &[Vec<Playout>], sampled: usize) -> Value {
    let k = traces[0].len();
    let mut readers: Vec<(String, Box<dyn Fn(&Playout) -> f64>)> = vec![];
    for (i, h) in cfg.probes.iter().enumerate() {
        readers.push((format!("h{h}"), Box::new(move |p| p.probes[i].1)));
        readers.push((format!("h{h}+critic"), Box::new(move |p| p.probes[i].1 + PROBE_CRITIC * p.probes[i].2)));
        readers.push((format!("h{h}:critic"), Box::new(move |p| p.probes[i].2)));
    }
    readers.push(("end".into(), Box::new(|p| p.score)));
    let mean = |c: usize, half: usize, read: &dyn Fn(&Playout) -> f64| {
        let rows: Vec<f64> = (0..k).filter(|i| i % 2 == half).map(|i| read(&traces[c][i])).collect();
        rows.iter().sum::<f64>() / rows.len() as f64
    };
    let mut out = json!({});
    for (name, read) in &readers {
        let (mut gain, mut differs) = (0., 0.);
        for half in 0..2 {
            let scores: Vec<f64> = (0..traces.len()).map(|c| mean(c, half, read)).collect();
            let best = (0..scores.len()).fold(0, |b, i| if scores[i] > scores[b] { i } else { b });
            let pick = if scores[sampled] >= scores[best] - 1e-9 { sampled } else { best };
            let end = |c: usize| mean(c, 1 - half, &|p: &Playout| p.score);
            gain += (end(pick) - end(sampled)) / 2.;
            differs += f64::from(pick != sampled) / 2.;
        }
        out[name.as_str()] = json!({"gain":gain,"differs":differs});
    }
    out
}

fn write_all(fd: i32, line: &str) {
    let bytes = line.as_bytes();
    let mut done = 0;
    while done < bytes.len() {
        let n = unsafe { libc::write(fd, bytes[done..].as_ptr().cast(), bytes.len() - done) };
        if n <= 0 {
            break;
        }
        done += n as usize;
    }
}
fn write_and_exit(fd: i32, line: &str) -> ! {
    let bytes = line.as_bytes();
    let mut done = 0;
    while done < bytes.len() {
        let n = unsafe { libc::write(fd, bytes[done..].as_ptr().cast(), bytes.len() - done) };
        if n <= 0 {
            break;
        }
        done += n as usize;
    }
    // _exit skips atexit handlers and never flushes the parent's buffered stdout a second time.
    unsafe { libc::_exit(0) }
}

/// Craft's spending from the decision state: did it reroll, did it buy XP?
fn craft_readout(g: &mut Game, s: Seat, seed: i64, craft: &Policy, fd: i32) -> ! {
    let rolls = g.state.players[s].game_stats.reroll_count;
    let xp = (g.world.players[s].level, g.world.players[s].experience);
    let mut plan = super::lobby::deal(seed)[s].clone();
    let ok = crate::policy::play_prep_with_choice(
        g,
        s,
        &mut plan,
        craft,
        crate::policy::SpendingIntent::Craft,
        &mut |_, _, _, _| Ok(None),
    )
    .is_ok();
    let p = &g.world.players[s];
    let leveled = (p.level, p.experience) != xp;
    let rerolled = g.state.players[s].game_stats.reroll_count > rolls;
    if !ok {
        unsafe { libc::_exit(1) }
    }
    write_and_exit(
        fd,
        &format!("craft {} {}\n", u8::from(rerolled), u8::from(leveled)),
    )
}

pub fn in_child() -> bool {
    IN_CHILD.load(Ordering::Relaxed)
}

/// A continuation forced onto a carousel target keeps steering to it (see [`held`]).
pub(super) fn hold(stage: u32, x: f64, y: f64) {
    CHILD.with(|c| {
        if let Some(c) = c.borrow_mut().as_mut() {
            c.hold = Some((stage, x, y))
        }
    })
}
/// The held carousel target among `targets` (index, x, y) for this seat, while the carousel of
/// the forced decision still offers it; the hold ends when it does not.
pub(super) fn held(
    seat: Seat,
    stage: u32,
    town: bool,
    targets: impl Iterator<Item = (usize, f64, f64)>,
) -> Option<usize> {
    if !in_child() {
        return None;
    }
    CHILD.with(|c| {
        let mut c = c.borrow_mut();
        let c = c.as_mut()?;
        let (at, x, y) = c.hold?;
        if c.seat != seat {
            return None;
        }
        let mut targets = targets;
        let found = (town && at == stage)
            .then(|| targets.find(|t| t.1 == x && t.2 == y).map(|t| t.0))
            .flatten();
        if found.is_none() {
            c.hold = None;
        }
        found
    })
}

fn wealth(g: &mut Game, s: Seat) -> f64 {
    let table = &crate::data::data().config["experience"]["ExpTable"];
    let p = &g.world.players[s];
    let mut xp = p.experience;
    let mut level = 1.;
    while level < p.level {
        xp += table[crate::js::json_number(level)].as_f64().unwrap_or(0.);
        level += 1.;
    }
    let money = p.money;
    let units = p.board.keys();
    let rule = g.state.special_game_rule;
    money
        + xp
        + units
            .into_iter()
            .map(|id| crate::game::shop::get_sell_price(g, id, rule))
            .sum::<f64>()
}

/// Continuation children: reseed every network seat once, then score and exit at the horizon.
pub(super) fn poll(g: &mut Game, actors: &mut Actors) {
    let Some((fd, seat, done_stage, w, critic, reseed)) = CHILD.with(|c| {
        let mut c = c.borrow_mut();
        let c = c.as_mut()?;
        Some((c.fd, c.seat, c.done_stage, c.wealth, c.critic, c.reseed.take()))
    }) else {
        return;
    };
    if let Some(seed) = reseed {
        for (s, a) in actors.seats.iter_mut().enumerate() {
            if let Some(a) = a
                && s != seat
            {
                a.reseed(seed ^ (s as i32 + 1).wrapping_mul(132127));
            }
        }
    }
    let alive = g.state.players[seat].alive;
    let over = g.state.game_finished || !alive;
    // Probe readings fall due as their stages are reached; a seat that is out reports the rest.
    while let Some((fights, _)) = CHILD.with(|c| {
        let mut c = c.borrow_mut();
        let c = c.as_mut()?;
        let due = c.probes.first().copied().filter(|p| over || g.state.stage_level as u32 >= p.1)?;
        c.probes.remove(0);
        Some(due)
    }) {
        let (score, outlook) = if over {
            let worth = if alive { wealth(g, seat) } else { 0. };
            let life = g.world.players[seat].life.max(0.);
            (if alive { life + w * worth } else { 0. }, (4.5 - g.state.players[seat].rank) / 3.5)
        } else {
            let life = g.world.players[seat].life.max(0.);
            let worth = wealth(g, seat);
            match actors.seats[seat].as_ref().map(|a| a.critic_value(g, seat)) {
                Some(Ok(v)) => (life + w * worth, v),
                _ => unsafe { libc::_exit(3) },
            }
        };
        write_all(fd, &format!("p {fights} {score} {outlook}\n"));
    }
    if !(over || g.state.stage_level as u32 >= done_stage) {
        return;
    }
    let rank = g.state.players[seat].rank;
    let life = g.world.players[seat].life;
    let worth = if alive { wealth(g, seat) } else { 0. };
    // The critic's view of the rest of the game on the placement credit scale; a seat that is out
    // has its placement.
    let outlook = if done_stage == u32::MAX || !(critic > 0.) {
        0.
    } else if alive && !g.state.game_finished {
        match actors.seats[seat].as_ref().map(|a| a.critic_value(g, seat)) {
            Some(Ok(v)) => v,
            _ => unsafe { libc::_exit(3) },
        }
    } else {
        (4.5 - rank) / 3.5
    };
    let score = if done_stage == u32::MAX {
        // Placement credit on the trainer's scale.
        (4.5 - rank) / 3.5
    } else if alive {
        life.max(0.) + w * worth + critic * outlook
    } else {
        critic * outlook
    };
    write_and_exit(fd, &format!("{score} {life} {worth} {rank} {} {outlook}\n", u8::from(alive)))
}

/// A continuation that leaves the match loop (finished, failed or timed out) never returns.
pub(super) fn abort() {
    if in_child() {
        unsafe { libc::_exit(2) }
    }
}

/// Aggregates per-seat search rows into the update statistics.
pub fn summary(rows: &[Value], ms: f64, children: usize, failed: usize, games: usize) -> Value {
    let mut best = json!({});
    let (mut vs_sampled, mut vs_top, mut vs_craft, mut craft_n, mut tied) = (0, 0, 0, 0, 0);
    let mut gaps = vec![];
    for r in rows {
        let b = r["best"].as_str().unwrap_or("");
        best[b] = json!(best[b].as_u64().unwrap_or(0) + 1);
        vs_sampled += usize::from(r["sampled"] != r["best"]);
        vs_top += usize::from(r["top"] != r["best"]);
        tied += usize::from(r["tied"] == true);
        if let Some(c) = r["craft"].as_array() {
            craft_n += 1;
            vs_craft += usize::from(!c.contains(&r["best"]));
        }
        let mut means: Vec<f64> = r["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c["mean"].as_f64())
            .collect();
        means.sort_by(|a, b| b.total_cmp(a));
        if means.len() > 1 {
            gaps.push(means[0] - means[1]);
        }
    }
    // Per decision group: counts and sums, so shard reports pool by addition. `against*` count
    // the searches that evaluated that option, how often the best option beat it, and the summed
    // value gap (the estimated headroom of following the search there).
    let mut kinds = json!({});
    let add = |v: &mut Value, x: f64| *v = json!(v.as_f64().unwrap_or(0.) + x);
    for r in rows {
        let k = &mut kinds[r["kind"].as_str().unwrap_or("economy")];
        let seconds = r["ms"].as_f64().unwrap_or(0.) / 1000.;
        let children = r["children"].as_f64().unwrap_or(0.);
        add(&mut k["targets"], 1.);
        add(&mut k["seconds"], seconds);
        add(&mut k["children"], children);
        add(&mut k["candidates"], r["candidates"].as_array().map_or(0, Vec::len) as f64);
        for against in ["againstSampled", "againstTop", "againstCraft"] {
            if let Some(gap) = r[against]["gap"].as_f64() {
                let a = &mut k[against];
                add(&mut a["n"], 1.);
                add(&mut a["differs"], f64::from(r[against]["best"] != true));
                add(&mut a["gap"], gap);
            }
        }
        for (name, rule) in r["rules"].as_object().into_iter().flatten() {
            let (gain, total) = (rule["gain"].as_f64().unwrap_or(0.), &mut k["rules"][name.as_str()]);
            add(&mut total["n"], 1.);
            add(&mut total["gain"], gain);
            add(&mut total["gainSquares"], gain * gain);
            add(&mut total["differs"], rule["differs"].as_f64().unwrap_or(0.));
        }
        let h = &mut k["horizons"][r["horizon"].as_u64().unwrap_or(0).to_string()];
        // Scores at horizon 0 are placement credit, otherwise HP + wealth: gaps are kept apart.
        for against in ["againstSampled", "againstTop", "againstCraft"] {
            if let Some(gap) = r[against]["gap"].as_f64() {
                let a = &mut h[against];
                add(&mut a["n"], 1.);
                add(&mut a["differs"], f64::from(r[against]["best"] != true));
                add(&mut a["gap"], gap);
            }
        }
        add(&mut h["targets"], 1.);
        add(&mut h["seconds"], seconds);
        add(&mut h["children"], children);
    }
    let n = rows.len().max(1) as f64;
    json!({
        "kinds":kinds,
        "targets":rows.len(),"targetsPerGame":rows.len() as f64/games.max(1) as f64,
        "best":best,"tied":tied,
        "bestDiffersFromSampled":vs_sampled as f64/n,"bestDiffersFromNetworkTop":vs_top as f64/n,
        "craftCompared":craft_n,"bestDiffersFromCraft":if craft_n>0{json!(vs_craft as f64/craft_n as f64)}else{Value::Null},
        "meanTopGap":gaps.iter().sum::<f64>()/gaps.len().max(1) as f64,
        "searchSeconds":ms/1000.,"searchSecondsPerGame":ms/1000./games.max(1) as f64,
        "secondsPerSearchedDecision":ms/1000./n,"childrenPerSearchedDecision":children as f64/n,
        "children":children,"failedChildren":failed,
    })
}
