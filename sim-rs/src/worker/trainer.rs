//! Direct-action self-play and synchronized gradient shards.
use super::{
    actors::{Actor, Actors},
    lobby,
    schedule::{parallel, shuffle},
    validation,
};
use crate::{
    js::Rng,
    policy::Policy,
    training::{
        Decode, Episode, Learner, TrainOptions, add_gradient, apply_gradient, checkpoint_digest,
        empty_gradient, js_json, train, write_checkpoint,
    },
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

#[derive(Default)]
pub struct Settings {
    seed: i64,
    games: usize,
    workers: usize,
    output: PathBuf,
    base: Option<PathBuf>,
    sparring: Option<PathBuf>,
    opponent: Option<PathBuf>,
    scripted: usize,
    learners: usize,
    worker_gradients: bool,
    only: bool,
    full: bool,
    captures: super::metrics::Options,
    foundation: super::foundation::Settings,
    rl: bool,
    generations: usize,
    validation_games: usize,
    budget_ms: u64,
    decode: Decode,
    optimizer: TrainOptions,
    sparring_best: bool,
    participation: f64,
    late_from: u32,
    late_through: u32,
    round_craft_only: bool,
    frozen_credit: bool,
    craft_credit: bool,
    readouts_only: bool,
    reversal: Option<f64>,
    export_menus: bool,
    expert: Option<super::expert::Settings>,
    /// Residual Craft prior on learner seats (actors.rs choose) and Craft's formation after each turn.
    craft_prior: f64,
    craft_formation: bool,
    game_timing: bool,
    round_outcomes: bool,
    export_episodes: bool,
    /// `--rl-skip-trivial`: network seats advance through trivial town and fight ticks without
    /// consulting the network (see `Actor::skip_trivial`).
    skip_trivial: bool,
    /// `--rl-ppo-save=DIR`: play the shard and keep its episodes in DIR (distributed PPO rollout).
    ppo_save: Option<PathBuf>,
    /// `--rl-ppo-load=DIR`: play nothing; one PPO epoch's gradient of `--rl-checkpoint` on DIR.
    ppo_load: Option<PathBuf>,
    /// `--rl-own=GROUPS` (rerolls, roster, items, choices, positions): ownership-group training. On
    /// learner seats Craft (the `--opponent` policy) plays its preparation through the network's
    /// menus and the network makes only the decisions of these action kinds (control.rs `capped`,
    /// the machinery of the `anchor-loo-*` evaluation arms). Only the network's decisions are
    /// recorded, each with Craft's choice in the same menu as its `craft_target`.
    own: Option<Vec<&'static str>>,
}
#[derive(Default)]
struct Search {
    rows: Vec<Value>,
    ms: f64,
    children: usize,
    failed: usize,
    seconds: f64,
    rounds: Option<Value>,
}
impl Settings {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut c = Settings {
            seed: 8200,
            games: 12,
            workers: 8,
            output: ".full-build/self-play".into(),
            scripted: 2,
            learners: 4,
            participation: 1.,
            generations: 3,
            validation_games: 20,
            ..Default::default()
        };
        for arg in args {
            if matches!(
                arg.as_str(),
                "--capture-finals"
                    | "--final-brackets"
                    | "--stage-matched"
                    | "--capture-opponent-rounds"
                    | "--capture-board-audit"
                    | "--capture-both-board-audits"
                    | "--capture-stages"
                    | "--diagnostics"
                    | "--capture-gold"
                    | "--capture-anchor-boards"
                    | "--anchor-ablation"
                    | "--anchor-graded"
                    | "--item-study"
                    | "--item-effects"
                    | "--context-effects"
                    | "--unit-effects"
            ) && c.captures.argument(arg)
            {
                continue;
            }
            let (key, v) = arg.split_once('=').unwrap_or((arg, ""));
            if c.foundation.argument(key, v)? || super::expert::Settings::argument(&mut c.expert, key, v)? {
                continue;
            }
            let num = || {
                v.parse::<f64>()
                    .ok()
                    .filter(|x| x.is_finite())
                    .ok_or_else(|| format!("invalid number in {arg}"))
            };
            let int = || {
                v.parse::<usize>()
                    .map_err(|_| format!("invalid integer in {arg}"))
            };
            match key {
                "--rl-export-policy-menus" if v.is_empty() => c.export_menus = true,
                "--rl-search-target-weight" => c.optimizer.search_target_weight = num()?,
                "--rl-craft-label-weight" => c.optimizer.craft_label_weight = num()?,
                "--rl-craft-prior" => c.craft_prior = num()?,
                "--rl-craft-formation" if v.is_empty() => c.craft_formation = true,
                "--rl-game-report" if v.is_empty() => c.game_timing = true,
                "--rl-round-outcomes" if v.is_empty() => c.round_outcomes = true,
                "--rl-export-episodes" if v.is_empty() => c.export_episodes = true,
                "--rl-search-critic-weight" => c.optimizer.search_critic_weight = num()?,
                "--rl-test-reroll-reward" => c.optimizer.test_reroll_reward = num()?,
                "--rl-normalize-advantage" if v.is_empty() => c.optimizer.normalize_advantage = true,
                "--rl-own" => c.own = Some(super::control::owned_kinds(v)?),
                "--rl-actor-weight" => c.optimizer.actor_scale = num()?,
                "--rl-ppo-save" if !v.is_empty() => {
                    c.ppo_save = Some(v.into());
                    c.only = true
                }
                "--rl-ppo-load" if !v.is_empty() => {
                    c.ppo_load = Some(v.into());
                    c.only = true;
                    c.optimizer.capture_gradient = true;
                    c.optimizer.ppo = true
                }
                "--rl-hp-reward" => c.optimizer.hp_reward = num()?,
                "--rl" if v.is_empty() => c.rl = true,
                "--rl-full-actions" if v.is_empty() => c.full = true,
                "--rl-only" if v.is_empty() => c.only = true,
                "--rl-gradient-only" if v.is_empty() => {
                    c.only = true;
                    c.optimizer.capture_gradient = true
                }
                "--rl-worker-gradients" if v.is_empty() => c.worker_gradients = true,
                "--rl-prep-reversal-penalty" => {
                    let p = num()?;
                    if !(0.0..=2.).contains(&p) {
                        return Err("invalid reversal penalty".into());
                    }
                    c.reversal = (p != 0.).then_some(p);
                }
                "--capture-prep-reversals" if v.is_empty() => {
                    c.reversal.get_or_insert(0.);
                }
                "--scripted-participation" => c.participation = num()?,
                "--rl-late-learners-from-stage" => {
                    c.late_from = v.parse().map_err(|_| "invalid takeover start")?
                }
                "--rl-late-learners-through-stage" => {
                    c.late_through = v.parse().map_err(|_| "invalid takeover end")?
                }
                "--rl-round-feedback" => c.optimizer.round_feedback = num()?,
                "--rl-round-feedback-craft-only" if v.is_empty() => c.round_craft_only = true,
                "--rl-frozen-placement-credit" if v.is_empty() => c.frozen_credit = true,
                "--rl-craft-placement-credit" if v.is_empty() => c.craft_credit = true,
                "--rl-balance-preparation-states" if v.is_empty() => {
                    c.optimizer.balance_preparation_states = true
                }
                "--expanded-stage20-town-economy" if v.is_empty() => {
                    c.optimizer.stage20_town_economy_only = true
                }
                "--rl-early-market-only" if v.is_empty() => c.optimizer.early_market_only = true,
                "--both-option-readouts-only" if v.is_empty() => c.readouts_only = true,
                "--rl-balance-phases" if v.is_empty() => c.optimizer.balance_phases = true,
                "--rl-skip-trivial" if v.is_empty() => c.skip_trivial = true,
                "--rl-stop-critic-encoder" if v.is_empty() => {
                    c.optimizer.stop_critic_encoder = true
                }
                "--rl-terminal-critic" if v.is_empty() => c.optimizer.terminal_critic = true,
                "--rl-advantage-exponential" if v.is_empty() => {
                    c.optimizer.advantage_exponential = true
                }
                "--rl-train-ranked-targets" if v.is_empty() => c.decode.train_ranked_targets = true,
                "--rl-sparring-best-within-kind" if v.is_empty() => c.sparring_best = true,
                "--validation-games" if int()? > 0 && int()? <= 200 && int()? % 2 == 0 => {
                    c.validation_games = int()?
                }
                "--rl-budget-ms" => c.budget_ms = v.parse().map_err(|_| "invalid RL budget")?,
                "--seed" => c.seed = v.parse().map_err(|_| "invalid seed")?,
                "--games" => c.games = int()?,
                "--workers" => c.workers = int()?,
                "--generations" => c.generations = int()?,
                "--output" => c.output = v.into(),
                "--rl-checkpoint" => c.base = Some(v.into()),
                "--opponent" => c.opponent = Some(v.into()),
                "--rl-sparring" => c.sparring = Some(v.into()),
                "--rl-rate" => c.optimizer.rate = num()?,
                "--rl-epochs" => c.optimizer.epochs = int()?,
                "--rl-trace" => c.optimizer.trace = num()?,
                "--rl-decision-trace" => c.optimizer.decision_trace = num()?,
                "--rl-target-kl" => c.optimizer.target_kl = num()?,
                "--rl-early-terminal-through" => {
                    c.optimizer.early_terminal_through =
                        v.parse().map_err(|_| "invalid terminal stage")?
                }
                "--rl-target-temperature" => c.decode.target_temperature = num()?,
                "--rl-greedy-target-mix" => c.decode.greedy_target_mix = num()?,
                "--rl-learner-seats" => c.learners = int()?,
                "--rl-scripted-seats" => c.scripted = int()?,
                _ => return Err(format!("unsupported native training option {arg}")),
            }
        }
        c.foundation.verify(c.full, true, false)?;
        if !c.rl
            || !c.full
                && (c.worker_gradients
                    || c.sparring_best
                    || c.frozen_credit
                    || c.craft_credit
                    || c.late_from > 0
                    || c.optimizer.decision_trace != 1.)
        {
            return Err("the requested training options require --rl and --rl-full-actions".into());
        }
        if !(1..=200).contains(&c.games)
            || !(1..=24).contains(&c.workers)
            || !(1..=20).contains(&c.generations)
            || !(1..=8).contains(&c.optimizer.epochs)
            || c.scripted > 6
            || !(1..=7).contains(&c.learners)
        {
            return Err("invalid training schedule".into());
        }
        if c.optimizer.capture_gradient && (c.generations != 1 || c.optimizer.epochs != 1)
            || c.worker_gradients && !c.optimizer.capture_gradient
        {
            return Err("synchronized gradients require a single epoch and generation".into());
        }
        if !(0.0..=1.).contains(&c.optimizer.trace)
            || !(0.0..=1.).contains(&c.optimizer.decision_trace)
            || !(0.0..=5000.).contains(&c.optimizer.rate)
            || c.optimizer.rate == 0.
            || !(0.0..=0.2).contains(&c.optimizer.target_kl)
        {
            return Err("invalid optimizer hyperparameters".into());
        }
        if !(0.0..=1.).contains(&c.participation)
            || c.late_from > 60
            || c.late_through > 60
            || c.late_through > 0 && (c.late_from == 0 || c.late_through < c.late_from)
            || c.late_from > 0
                && (c.sparring.is_none() || c.opponent.is_none() || c.participation != 1.)
            || !(0.0..=0.5).contains(&c.optimizer.round_feedback)
            || c.round_craft_only
                && (c.optimizer.round_feedback == 0.
                    || c.opponent.is_none()
                    || c.scripted < 3
                    || c.participation != 1.)
            || c.frozen_credit && (c.sparring.is_none() || c.opponent.is_none())
            || c.craft_credit
                && (!c.readouts_only
                    || c.opponent.is_none()
                    || c.scripted < 3
                    || c.participation != 1.
                    || c.frozen_credit)
            || c.optimizer.balance_preparation_states && !c.optimizer.balance_phases
        {
            return Err("invalid training credit or takeover options".into());
        }
        c.optimizer.scoped_readout_gradients = c.readouts_only
            && (c.worker_gradients || c.optimizer.round_feedback > 0. || c.optimizer.trace != 1.);
        if let Some(e) = &c.expert {
            e.verify()?;
            if !c.full {
                return Err("simulator search targets require --rl-full-actions".into());
            }
        }
        if !(0.0..=10.).contains(&c.optimizer.search_target_weight)
            || !(0.0..=10.).contains(&c.optimizer.search_critic_weight)
        {
            return Err("invalid search target weight".into());
        }
        if !(0.0..=10.).contains(&c.optimizer.craft_label_weight)
            || !(0.0..=20.).contains(&c.craft_prior)
            || (c.optimizer.craft_label_weight > 0. || c.craft_prior > 0. || c.craft_formation) && !c.full
        {
            return Err("Craft labels need --rl-full-actions and a weight from 0 to 10".into());
        }
        if c.own.is_some()
            && (!c.full
                || c.opponent.is_none()
                || c.sparring.is_some()
                || c.generations != 1
                || c.late_from > 0
                || c.participation != 1.
                || c.expert.is_some()
                || c.craft_prior > 0.
                || c.craft_formation
                || c.skip_trivial
                || c.reversal.is_some()
                || c.readouts_only
                || c.optimizer.balance_preparation_states)
        {
            return Err(
                "--rl-own needs --rl-full-actions, --opponent and one generation, without sparring, search, Craft prior or formation".into(),
            );
        }
        if !(0.0..=1.).contains(&c.optimizer.actor_scale) {
            return Err("--rl-actor-weight is a scale from 0 (imitation only) to 1".into());
        }
        if (c.ppo_save.is_some() || c.ppo_load.is_some())
            && (c.ppo_save.is_some() && c.ppo_load.is_some()
                || !c.full
                || c.worker_gradients
                || c.generations != 1
                || c.optimizer.epochs != 1
                || c.optimizer.target_kl != 0.
                || c.export_menus
                || c.readouts_only
                || c.optimizer.stage20_town_economy_only
                || c.optimizer.early_market_only)
        {
            return Err(
                "distributed PPO needs --rl-full-actions, one generation and epoch, and no specialized heads".into(),
            );
        }
        if !(0.0..=5.).contains(&c.optimizer.hp_reward)
            || c.optimizer.hp_reward > 0.
                && (!c.round_outcomes || c.optimizer.trace != 1. || !c.full)
        {
            return Err(
                "--rl-hp-reward needs --rl-round-outcomes, --rl-full-actions and --rl-trace=1".into(),
            );
        }
        if c.export_menus && (!c.full || c.worker_gradients) {
            return Err("policy menu exports require direct learner rollouts".into());
        }
        c.decode.record = true;
        Ok(c)
    }
}
fn telemetry(episodes: &[Episode], town_only: bool) -> Value {
    let mut by_stage = std::collections::BTreeMap::<u32, usize>::new();
    let mut counts = serde_json::Map::new();
    let mut phases = json!({"town":0,"fight":0,"prep":0});
    let mut late = 0usize;
    // Craft-labelled decisions by the kind Craft chose: [network sampled the same option, labelled].
    let mut agreement = std::collections::BTreeMap::<String, [u64; 2]>::new();
    for e in episodes {
        for d in &e.decisions {
            if let Some(o) = d.craft_target.and_then(|t| d.options.get(t).map(|o| (t, o))) {
                let row = agreement.entry(o.1.kind.clone()).or_default();
                row[0] += u64::from(o.0 == d.chosen);
                row[1] += 1;
            }
            let kind = if let Some(v) = &d.draft {
                format!("draft-{v}")
            } else if let Some(i) = d.strategy {
                format!("strategy-{i}")
            } else {
                d.options[d.chosen].kind.clone()
            };
            let count = counts.entry(kind.clone()).or_insert(json!(0));
            *count = json!(count.as_u64().unwrap() + 1);
            let phase = if d.state[16] == 1. {
                "town"
            } else if d.state[16] == -1. {
                "fight"
            } else {
                "prep"
            };
            if town_only
                && phase == "town"
                && d.options.iter().any(|o| o.stage20_town_economy.is_some())
                && let Some(stage) = d.stage
            {
                *by_stage.entry(stage).or_default() += 1;
            }
            let n = phases[phase].as_u64().unwrap() + 1;
            phases[phase] = json!(n);
            if phase == "prep" && d.stage.is_some_and(|s| s >= 17) {
                late += 1;
            }
        }
    }
    let mut t = json!({"actionCounts":counts,"phaseCounts":phases,"latePrepDecisions":late,"openingSeatsReached":episodes.iter().filter(|e|e.actor_start_stage.is_some()&&!e.decisions.is_empty()).count()});
    if town_only {
        t["townEconomyMenusByStage"] = json!(by_stage);
    }
    if !agreement.is_empty() {
        t["craftAgreementSampled"] = json!(agreement);
    }
    t
}

pub fn run(c: Settings) -> Result<(), String> {
    let mut model = if let Some(path) = &c.base {
        Learner::load(path)?
    } else {
        Learner::blank()
    };
    if let Some(dir) = &c.ppo_load {
        return ppo_gradient(&c, &model, dir);
    }
    let (base, base_document) = c.foundation.load()?;
    let has_foundation = c.foundation.path.is_some();
    let sparring = c.sparring.as_ref().map(|p| Learner::load(p)).transpose()?;
    let rival = c
        .opponent
        .as_ref()
        .map(|p| validation::entrant(p, "incumbent"))
        .transpose()?;
    let mut frozen = vec![];
    let mut metrics = vec![];
    fs::create_dir_all(&c.output).map_err(|e| e.to_string())?;
    let cfg = validation::config()?;
    let started = Instant::now();
    let mut longest = std::time::Duration::ZERO;
    for update in 0..c.generations {
        if c.budget_ms > 0
            && update > 0
            && (started.elapsed() + longest).as_millis() >= c.budget_ms as u128
        {
            break;
        }
        let update_started = Instant::now();
        let opponent = sparring
            .as_ref()
            .or_else(|| (!frozen.is_empty()).then(|| &frozen[(update / 2) % frozen.len()]));
        let matches = parallel(c.games, c.workers, &cfg, |i, cfg| {
            let seed = c.seed + (update * c.games + i) as i64;
            let mut ids: [&str; 8] = std::array::from_fn(|s| {
                if c.full && rival.is_some() && s >= 8 - c.scripted {
                    "incumbent"
                } else if c.foundation.lineup && s >= 4 && rival.is_some() {
                    "incumbent"
                } else if has_foundation
                    && (s >= 6 || s >= 4 && (c.foundation.lineup || c.foundation.stage != 0))
                {
                    "craft"
                } else if opponent.is_some()
                    && !(c.foundation.lineup || c.foundation.stage != 0)
                    && s >= if has_foundation {
                        if sparring.is_some() { 4 } else { 5 }
                    } else if c.full {
                        c.learners
                    } else {
                        6
                    }
                {
                    "frozen"
                } else if s < 2 && c.late_from > 0 {
                    "late"
                } else {
                    "learner"
                }
            });
            shuffle(&mut ids, &mut Rng::new(seed as i32 ^ 0x72d5));
            let policies = ids.map(|id| {
                (
                    if id == "late" { "learner" } else { id },
                    if id == "incumbent" || id == "late" {
                        &rival.as_ref().unwrap().0
                    } else {
                        &base
                    },
                )
            });
            let mut actors = Actors {
                seats: std::array::from_fn(|s| match ids[s] {
                    "learner" | "late" => {
                        let mut a = Actor::new(&model, c.decode.clone(), seed, s);
                        if has_foundation {
                            a.foundation = Some(c.foundation.clone());
                        }
                        if ids[s] == "late" {
                            a.episode.actor_start_stage = Some(c.late_from);
                            a.last_stage = (c.late_through != 0).then_some(c.late_through);
                        }
                        a.moves.penalty = c.reversal;
                        a.skip_trivial = c.skip_trivial;
                        a.group_preparations = c.optimizer.balance_preparation_states;
                        a.expert = c.expert.clone().map(|e| {
                            super::expert::Expert::new(e, rival.as_ref().map(|r| &r.0), seed, s)
                        });
                        // Craft anchor: label every recorded decision with Craft's choice in its menu.
                        if c.optimizer.craft_label_weight > 0. || c.craft_prior > 0. || c.craft_formation {
                            a.dagger = Some(super::control::Dagger {
                                craft: rival.as_ref().map_or(&base, |r| &r.0).clone(),
                                plan: super::lobby::deal(seed).remove(s),
                                plan_stage: 0,
                                beta: 0.,
                                turn: None,
                                capture: false,
                                prior: c.craft_prior,
                            });
                        }
                        a.craft_formation = c.craft_formation;
                        if let Some(owned) = &c.own {
                            a.control = Some(super::control::Swap {
                                anchor: true,
                                mask: false,
                                owned: owned.clone(),
                                economy: false,
                                roster: false,
                                levels: vec![],
                                craft: rival.as_ref().unwrap().0.clone(),
                                plan: super::lobby::deal(seed).remove(s),
                                label: true,
                            });
                        }
                        Some(a)
                    }
                    "frozen" => {
                        let mut a = Actor::new(
                            opponent.unwrap(),
                            Decode {
                                best_within_kind: c.sparring_best,
                                ..Decode::default()
                            },
                            seed,
                            s,
                        );
                        if has_foundation {
                            a.foundation = Some(c.foundation.frozen(sparring.is_some()));
                        }
                        a.skip_trivial = c.skip_trivial;
                        Some(a)
                    }
                    _ => None,
                }),
                captures: super::metrics::Options {
                    stage_matched: c.captures.stage_matched,
                    finals: c.captures.finals,
                    final_brackets: c.captures.final_brackets,
                    ..Default::default()
                },
                participation: ids.map(|id| {
                    (id == "incumbent" && c.participation != 1.).then_some(c.participation)
                }),
                round_feedback: c.optimizer.round_feedback > 0.,
                round_craft_only: c.round_craft_only,
                round_outcomes: c.round_outcomes.then(Default::default),
                ..Actors::default()
            };
            let game_started = Instant::now();
            let placements = lobby::run(cfg, seed, policies, &mut actors)?;
            let mut search = Search {
                seconds: game_started.elapsed().as_secs_f64(),
                ..Search::default()
            };
            for e in actors.seats.iter_mut().flatten().filter_map(|a| a.expert.take()) {
                search.rows.extend(e.rows);
                search.ms += e.ms;
                search.children += e.children;
                search.failed += e.failed;
            }
            let credit = |place: f64, both: bool| {
                let eligible = placements.order.iter().enumerate().filter(|(_, id)| {
                    id.as_str() == "incumbent" || both && id.as_str() == "frozen"
                });
                let total = eligible.clone().count();
                eligible.filter(|(i, _)| (*i + 1) as f64 > place).count() as f64 / total as f64
            };
            let rounds = actors.round_outcomes.take();
            if let Some(log) = &rounds {
                search.rounds = Some(json!(
                    (0..8)
                        .map(|s| json!({"seat":s,"id":ids[s],"rounds":log.seats[s]}))
                        .collect::<Vec<_>>()
                ));
            }
            let episodes = actors
                .seats
                .into_iter()
                .enumerate()
                .filter_map(|(s, a)| a.map(|a| (s, a)))
                .filter(|(_, a)| a.decode.record)
                .map(|(s, mut a)| {
                    if let Some(log) = &rounds {
                        a.episode.round_outcomes = log.seats[s].clone();
                    }
                    if c.frozen_credit {
                        a.episode.frozen_opponent_score = Some(credit(a.episode.place, true));
                    }
                    if c.craft_credit {
                        a.episode.craft_opponent_score = Some(credit(a.episode.place, false));
                    }
                    a.episode
                })
                .collect::<Vec<_>>();
            let part = if c.worker_gradients {
                let worker = TrainOptions {
                    rate: 0.18,
                    epochs: 1,
                    target_kl: 0.,
                    capture_gradient: true,
                    ..c.optimizer.clone()
                };
                Some(train(&model, &episodes, &worker)?)
            } else {
                None
            };
            // With worker gradients the rollout menus served this game's gradient. When the gradient was taken here and nothing exports the menus, only the chosen
            // option's kind is read again (telemetry), so free the menus on this thread rather
            // than on the collecting thread after every game.
            let slim = c.worker_gradients
                && !c.export_episodes
                && !c.export_menus
                && !c.optimizer.stage20_town_economy_only;
            let mut episodes = episodes;
            for d in episodes.iter_mut().flat_map(|e| e.decisions.iter_mut()) {
                if c.worker_gradients {
                    d.rollout_menu = None;
                }
                if slim && d.chosen < d.options.len() {
                    let chosen = std::mem::take(&mut d.options[d.chosen]);
                    d.options = vec![crate::training::ActionOption {
                        kind: chosen.kind,
                        ..Default::default()
                    }];
                    d.chosen = 0;
                }
            }
            Ok((placements, episodes, actors.prep_cutoffs, part, search))
        })?;
        if c.captures.finals || c.captures.final_brackets {
            let boards: Vec<_> = matches
                .iter()
                .map(|(m, _, _, _, _)| {
                    let mut v = json!({"seed":m.seed});
                    if let Some(b) = m.extras.get("finalBoards") {
                        v["finalBoards"] = b.clone();
                    }
                    v
                })
                .collect();
            compact(
                &c.output.join("training-boards.json"),
                &json!({"update":model.document["updates"].as_u64().unwrap_or(0)+1,"matches":boards}),
            )?;
        }
        if c.export_menus {
            let lobbies = matches
                .iter()
                .map(|(r, e, _, _, _)| menu_lobby(r.seed, e))
                .collect::<Result<Vec<_>, _>>()?;
            compact(
                &c.output.join("rl-policy-menus.json"),
                &json!({"version":1,"lobbies":lobbies}),
            )?;
            return Ok(());
        }
        let lineup_decisions = merge_counts(
            matches
                .iter()
                .filter_map(|m| m.0.after_order.get("lineupDecisions")),
        );
        let cutoffs = matches.iter().map(|r| r.2).sum::<usize>();
        let move_visits =
            merge_counts(matches.iter().filter_map(|r| r.0.move_visit_audit.as_ref()));
        let reversals = merge_counts(
            matches
                .iter()
                .filter_map(|r| r.0.native_rl.as_ref()?.get("prepReversals")),
        );
        let mut craft_beaten = vec![0usize; c.scripted + 1];
        if c.craft_credit {
            for (r, _, _, _, _) in &matches {
                let mut behind = 0;
                for id in r.order.iter().rev() {
                    if id == "incumbent" {
                        behind += 1;
                    } else if id == "learner" {
                        craft_beaten[behind] += 1;
                    }
                }
            }
        }
        let mut trials = 0;
        let mut wins = 0;
        for (r, _, _, _, _) in &matches {
            for (i, id) in r.order.iter().enumerate() {
                if id == "learner" {
                    trials += r.order.iter().filter(|id| *id == "frozen").count();
                    wins += r.order[i + 1..].iter().filter(|id| *id == "frozen").count();
                }
            }
        }
        // Ownership groups: the learner seats' pair score against the Craft seats of the same games.
        let mut craft_trials = 0;
        let mut craft_wins = 0;
        if c.own.is_some() {
            for (r, _, _, _, _) in &matches {
                for (i, id) in r.order.iter().enumerate() {
                    if id == "learner" {
                        craft_trials += r.order.iter().filter(|id| *id == "incumbent").count();
                        craft_wins += r.order[i + 1..].iter().filter(|id| *id == "incumbent").count();
                    }
                }
            }
        }
        let search_stats = c.expert.as_ref().map(|e| {
            let rows: Vec<Value> = matches.iter().flat_map(|m| m.4.rows.iter().cloned()).collect();
            let mut v = super::expert::summary(
                &rows,
                matches.iter().map(|m| m.4.ms).sum(),
                matches.iter().map(|m| m.4.children).sum(),
                matches.iter().map(|m| m.4.failed).sum(),
                matches.len(),
            );
            v["settings"] = e.describe();
            v
        });
        let game_report: Vec<Value> = matches
            .iter()
            .map(|m| {
                let mut v = json!({"seed":m.0.seed,"seconds":m.4.seconds,"order":m.0.order});
                if let Some(r) = &m.4.rounds {
                    v["roundOutcomes"] = r.clone();
                }
                v
            })
            .collect();
        let mut episodes = vec![];
        let mut parts = vec![];
        for (_, e, _, p, _) in matches {
            episodes.extend(e);
            parts.extend(p);
        }
        if let Some(dir) = &c.ppo_save {
            let header = gradient_header(
                &c,
                &model.document,
                has_foundation,
                &base_document,
                sparring.as_ref(),
                rival.as_ref().map(|r| &r.1),
            )?;
            let played = update_started.elapsed().as_secs_f64();
            save_episodes(dir, &header, &episodes, c.workers)?;
            let mut stats = json!({"lobbies":c.games,"episodes":episodes.len(),"playSeconds":played,
                "decisions":episodes.iter().map(|e| e.decisions.len()).sum::<usize>(),
                "meanReward":episodes.iter().map(|e| (4.5 - e.place) / 3.5).sum::<f64>() / episodes.len().max(1) as f64,
                "seconds":update_started.elapsed().as_secs_f64()});
            stats
                .as_object_mut()
                .unwrap()
                .extend(telemetry(&episodes, false).as_object().unwrap().clone());
            if trials > 0 {
                stats["frozenScore"] = json!(wins as f64 / trials as f64);
            }
            if craft_trials > 0 {
                stats["craftSeatWins"] = json!(craft_wins);
                stats["craftSeatTrials"] = json!(craft_trials);
            }
            if c.game_timing {
                stats["gameReport"] = json!(game_report);
            }
            println!(
                "PAC_RL_UPDATE={}",
                String::from_utf8(js_json(&stats, false)?).unwrap()
            );
            return Ok(());
        }
        if c.export_episodes {
            // The pooled episodes `pac-train IN OUT` consumes, with any search targets, playout
            // values and round outcomes.
            compact(&c.output.join("rl-episodes.json"), &json!(episodes))?;
        }
        let mut report = if !c.worker_gradients {
            train(&model, &episodes, &c.optimizer)?
        } else {
            let mut gradient = empty_gradient(&model)?;
            let mut weight = 0.;
            let mut decisions = 0;
            let mut episode_count = 0;
            let mut reward = 0.;
            let mut loss = 0.;
            for p in parts {
                let b = &p["gradientBatch"];
                let w = b["weight"]
                    .as_f64()
                    .ok_or("missing worker gradient weight")?;
                let n = p["episodes"].as_u64().unwrap();
                weight += w;
                episode_count += n;
                decisions += p["decisions"].as_u64().unwrap();
                reward += p["meanReward"].as_f64().unwrap() * n as f64;
                loss += p["baselineLoss"].as_f64().unwrap() * w;
                add_gradient(&mut gradient, &b["gradient"])?;
            }
            let divisor = if c.optimizer.stage20_town_economy_only || c.optimizer.early_market_only
            {
                weight.max(1.)
            } else {
                weight
            };
            let next = apply_gradient(
                &model,
                &gradient,
                c.optimizer.rate / divisor,
                1.,
                c.optimizer.stage20_town_economy_only,
                c.optimizer.early_market_only,
            )?;
            json!({"model":next,"gradientBatch":{"gradient":gradient,"weight":weight},"decisions":decisions,"effectiveDecisions":crate::js::round(weight),"episodes":episode_count,"meanReward":reward/episode_count as f64,"baselineLoss":loss/divisor,"clipFraction":0})
        };
        let prior = &model.document;
        if let Some(batch) = report
            .as_object_mut()
            .unwrap()
            .shift_remove("gradientBatch")
        {
            let mut g = gradient_header(
                &c,
                prior,
                has_foundation,
                &base_document,
                sparring.as_ref(),
                rival.as_ref().map(|r| &r.1),
            )?;
            g.as_object_mut()
                .unwrap()
                .extend(batch.as_object().unwrap().clone());
            compact(&c.output.join("rl-gradient.json"), &g)?;
        }
        let mut next = report
            .as_object_mut()
            .unwrap()
            .shift_remove("model")
            .ok_or("missing updated model")?;
        if c.readouts_only {
            if model.document["optionReadout"].is_null() {
                return Err("readout-only requires an initialized readout".into());
            }
            let mut limited = model.document.clone();
            for k in ["updates", "critic", "optionReadout"] {
                limited[k] = next[k].clone();
            }
            next = limited;
        }
        let mut stats = json!({"update":next["updates"],"lobbies":c.games});
        if c.craft_credit {
            stats["craftSeatsBeaten"] = json!(craft_beaten);
        }
        if !model.document["moveVisitReadout"].is_null() {
            stats["moveVisitAudit"] = move_visits;
        }
        if c.optimizer.stage20_town_economy_only {
            stats["stage20TownEconomyOnly"] = json!(true);
        }
        if c.optimizer.early_market_only {
            stats["earlyMarketOnly"] = json!(true);
        }
        if c.readouts_only {
            stats["bothOptionReadoutsOnly"] = json!(true);
        }
        stats
            .as_object_mut()
            .unwrap()
            .extend(report.as_object().unwrap().clone());
        stats.as_object_mut().unwrap().extend(
            telemetry(&episodes, c.optimizer.stage20_town_economy_only)
                .as_object()
                .unwrap()
                .clone(),
        );
        put_takeover(&mut stats, &c);
        if c.optimizer.balance_preparation_states {
            stats["balancePreparationStates"] = json!(true);
        }
        if c.foundation.selector {
            stats["lineupDecisions"] = lineup_decisions;
        }
        if let Some(p) = c.reversal {
            stats["prepReversals"] = reversals;
            if p != 0. {
                stats["prepReversalPenalty"] = json!(p);
            }
        }
        if c.full && trials > 0 {
            stats["frozenScore"] = json!(wins as f64 / trials as f64);
            stats["frozenTrials"] = json!(trials);
        }
        if c.full
            && let Some((_, v)) = &rival
        {
            stats["scriptedOpponentHash"] = json!(checkpoint_digest(&v["policy"])?);
            stats["scriptedSeats"] = json!(c.scripted);
        }
        if c.learners != 4 {
            stats["learnerSeats"] = json!(c.learners);
        }
        if craft_trials > 0 {
            stats["craftSeatWins"] = json!(craft_wins);
            stats["craftSeatTrials"] = json!(craft_trials);
        }
        if c.optimizer.round_feedback > 0. {
            let feedback = episodes
                .iter()
                .map(|e| {
                    e.decisions
                        .iter()
                        .filter(|d| {
                            d.state[16] == 0.
                                && d.stage
                                    .is_some_and(|s| e.rounds.iter().any(|(r, _)| *r == s))
                        })
                        .count()
                })
                .sum::<usize>();
            stats["roundFeedback"] = json!(c.optimizer.round_feedback);
            stats["feedbackDecisions"] = json!(feedback);
            stats["pvpRounds"] = json!(episodes.iter().map(|e| e.rounds.len()).sum::<usize>());
            stats["pvpWins"] = json!(
                episodes
                    .iter()
                    .flat_map(|e| &e.rounds)
                    .filter(|(_, v)| *v == 1.)
                    .count()
            );
        }
        if c.decode.train_ranked_targets {
            stats["trainRankedTargets"] = json!(true);
        }
        if c.optimizer.advantage_exponential {
            stats["advantageExponential"] = json!(true);
        }
        if c.round_craft_only {
            stats["roundFeedbackCraftOnly"] = json!(true);
        }
        stats["prepCutoffs"] = json!(cutoffs);
        if let Some(s) = &search_stats {
            stats["searchTargetsReport"] = s.clone();
        }
        if c.optimizer.search_target_weight > 0. {
            stats["searchTargetWeight"] = json!(c.optimizer.search_target_weight);
        }
        if c.game_timing {
            stats["gameReport"] = json!(game_report);
        }
        println!(
            "PAC_RL_UPDATE={}",
            String::from_utf8(js_json(&stats, false)?).unwrap()
        );
        metrics.push(stats);
        write_checkpoint(&c.output.join("rl-checkpoint.json"), &next)?;
        write_checkpoint(&c.output.join("rl-training.json"), &json!(metrics))?;
        frozen.push(model);
        model = Learner::from_value(next)?;
        longest = longest.max(update_started.elapsed());
        // Every game's menus were allocated on its own thread; freeing them here took longer than
        // the update's serial work. Free them off the critical path (or not at all, at exit).
        std::thread::spawn(move || drop(episodes));
    }
    println!(
        "PAC_RL_TIMING={}",
        json!({"elapsedMs":started.elapsed().as_millis(),"updates":metrics.len()})
    );
    if !c.only {
        let baseline = Policy::default();
        let op = if let Some((p, _)) = &rival {
            p
        } else {
            &baseline
        };
        let ov = if let Some((_, v)) = &rival {
            v.clone()
        } else {
            json!({"id":"baseline","policy":baseline.to_value()})
        };
        let mut cv = json!({"id":"challenger","policy":base_document,"foundation":has_foundation,"spendingMacros":c.foundation.macros,"draftPolicy":c.foundation.draft,"learner":model.document});
        if c.decode.train_ranked_targets {
            cv["bestWithinKind"] = json!(true);
        }
        if c.reversal == Some(0.) {
            cv["prepReversalPenalty"] = json!(0);
        }
        let final_foundation = super::foundation::Settings {
            path: c.foundation.path.clone(),
            macros: c.foundation.macros,
            draft: c.foundation.draft,
            lineup: c.foundation.selector,
            selector: c.foundation.selector,
            bias: c.foundation.bias,
            ..Default::default()
        };
        final_foundation.options(&mut cv);
        let result = parallel(c.validation_games, c.workers, &cfg, |index, cfg| {
            let (seed, group) = super::schedule::validation_seats(c.seed, index);
            let entrants = group.map(|b| {
                if b {
                    ("challenger", &base)
                } else {
                    (ov["id"].as_str().unwrap(), op)
                }
            });
            let mut actors = Actors {
                seats: std::array::from_fn(|s| {
                    group[s].then(|| {
                        let mut a = Actor::new(
                            &model,
                            Decode {
                                best_within_kind: c.decode.train_ranked_targets,
                                ..Default::default()
                            },
                            seed,
                            s,
                        );
                        if has_foundation {
                            a.foundation = Some(final_foundation.clone());
                        }
                        a.moves.penalty = c.reversal.filter(|p| *p == 0.);
                        a
                    })
                }),
                captures: c.captures,
                ..Default::default()
            };
            lobby::run(cfg, seed, entrants, &mut actors)
        })?;
        write_checkpoint(
            &c.output.join("validation.json"),
            &super::schedule::validation_report(&cv, &ov, &result)?,
        )?;
    }
    Ok(())
}

/// The settings a gradient shard carries for `pac-train --merge-gradients` (its cohort checks).
fn gradient_header(
    c: &Settings,
    prior: &Value,
    has_foundation: bool,
    base_document: &Value,
    sparring: Option<&Learner>,
    rival: Option<&Value>,
) -> Result<Value, String> {
    let mut g = json!({"baseHash":checkpoint_digest(prior)?,"baseUpdates":prior["updates"],"seed":c.seed,"games":c.games,"trace":c.optimizer.trace,"balancePhases":c.optimizer.balance_phases});
    if c.optimizer.balance_preparation_states {
        g["balancePreparationStates"] = json!(true);
    }
    g["foundation"] = json!(has_foundation);
    g["policy"] = base_document.clone();
    g["strategyWeight"] = json!(c.foundation.weight);
    if let Some(m) = sparring {
        g["sparringHash"] = json!(checkpoint_digest(&m.document)?);
    }
    g["sparringBestWithinKind"] = json!(c.sparring_best);
    if c.full
        && let Some(v) = rival
    {
        g["scriptedOpponentHash"] = json!(checkpoint_digest(&v["policy"])?);
    }
    if c.scripted != 2 {
        g["scriptedSeats"] = json!(c.scripted);
    }
    if c.learners != 4 {
        g["learnerSeats"] = json!(c.learners);
    }
    if c.participation != 1. {
        g["scriptedParticipation"] = json!(c.participation);
    }
    put_takeover(&mut g, &c);
    if c.frozen_credit {
        g["frozenPlacementCredit"] = json!(true);
    }
    if c.craft_credit {
        g["craftPlacementCredit"] = json!(true);
    }
    g["targetTemperature"] = json!(c.decode.target_temperature);
    g["decisionTrace"] = json!(c.optimizer.decision_trace);
    if c.optimizer.early_terminal_through > 0 {
        g["earlyTerminalThrough"] = json!(c.optimizer.early_terminal_through);
    }
    if c.optimizer.terminal_critic {
        g["terminalCritic"] = json!(true);
    }
    if c.optimizer.stop_critic_encoder {
        g["stopCriticEncoder"] = json!(true);
    }
    if c.decode.greedy_target_mix != 0. {
        g["greedyTargetMix"] = json!(c.decode.greedy_target_mix);
    }
    if c.decode.train_ranked_targets {
        g["trainRankedTargets"] = json!(true);
    }
    if c.optimizer.advantage_exponential {
        g["advantageExponential"] = json!(true);
    }
    c.foundation.options(&mut g);
    if c.foundation.strategy_only {
        g["strategyOnly"] = json!(true);
    }
    g["spendingMacros"] = json!(c.foundation.macros);
    g["draftPolicy"] = json!(c.foundation.draft);
    g["fullActions"] = json!(c.full);
    g["roundFeedback"] = json!(c.optimizer.round_feedback);
    if c.optimizer.stage20_town_economy_only {
        g["stage20TownEconomyOnly"] = json!(true);
    }
    if c.optimizer.early_market_only {
        g["earlyMarketOnly"] = json!(true);
    }
    if c.readouts_only {
        g["bothOptionReadoutsOnly"] = json!(true);
        if c.worker_gradients {
            g["scopedReadoutGradients"] = json!(true);
        }
    }
    if c.round_craft_only {
        g["roundFeedbackCraftOnly"] = json!(true);
    }
    if let Some(p) = c.reversal.filter(|p| *p != 0.) {
        g["prepReversalPenalty"] = json!(p);
    }
    if c.optimizer.search_target_weight > 0. {
        g["searchTargetWeight"] = json!(c.optimizer.search_target_weight);
    }
    if c.optimizer.craft_label_weight > 0. {
        g["craftLabelWeight"] = json!(c.optimizer.craft_label_weight);
    }
    if c.craft_prior > 0. {
        g["craftPrior"] = json!(c.craft_prior);
    }
    if c.craft_formation {
        g["craftFormation"] = json!(true);
    }
    if c.optimizer.search_critic_weight > 0. {
        g["searchCriticWeight"] = json!(c.optimizer.search_critic_weight);
    }
    if c.optimizer.normalize_advantage {
        g["normalizeAdvantage"] = json!(1);
    }
    if c.optimizer.test_reroll_reward > 0. {
        g["testRerollReward"] = json!(c.optimizer.test_reroll_reward);
    }
    if c.optimizer.hp_reward > 0. {
        g["hpReward"] = json!(c.optimizer.hp_reward);
    }
    if let Some(owned) = &c.own {
        g["own"] = json!(owned.join(","));
    }
    if c.optimizer.actor_scale != 1. {
        g["actorWeight"] = json!(c.optimizer.actor_scale);
    }
    Ok(g)
}

/// Writes a PPO rollout shard: `header.json` (the shard's gradient header) and the episodes in
/// the binary format of `training::binary`, as one file per `--workers` slice written in parallel.
/// Behaviour log-probabilities and values travel inside the episodes.
fn save_episodes(dir: &Path, header: &Value, episodes: &[Episode], parts: usize) -> Result<(), String> {
    let _ = fs::remove_dir_all(dir);
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let size = episodes.len().div_ceil(parts.max(1)).max(1);
    std::thread::scope(|scope| {
        let jobs: Vec<_> = episodes
            .chunks(size)
            .enumerate()
            .map(|(k, part)| {
                scope.spawn(move || {
                    let path = dir.join(format!("episodes-{k}.bin"));
                    let file = fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                    crate::training::binary::write_episodes(std::io::BufWriter::with_capacity(1 << 20, file), part)
                })
            })
            .collect();
        jobs.into_iter()
            .map(|j| j.join().map_err(|_| "episode writer panicked".to_string())?)
            .collect::<Result<Vec<_>, String>>()
    })?;
    compact(&dir.join("header.json"), header)
}

/// The header and the episode slices of a saved shard, in their saved order.
fn load_episodes(dir: &Path) -> Result<(Value, Vec<Vec<Episode>>), String> {
    let header: Value = serde_json::from_slice(
        &fs::read(dir.join("header.json")).map_err(|e| format!("{}: {e}", dir.display()))?,
    )
    .map_err(|e| e.to_string())?;
    let mut parts = 0;
    while dir.join(format!("episodes-{parts}.bin")).is_file() {
        parts += 1;
    }
    let slices = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..parts)
            .map(|k| {
                scope.spawn(move || {
                    let path = dir.join(format!("episodes-{k}.bin"));
                    let file = fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                    crate::training::binary::read_episodes(std::io::BufReader::with_capacity(1 << 20, file))
                })
            })
            .collect();
        jobs.into_iter()
            .map(|j| j.join().map_err(|_| "episode reader panicked".to_string())?)
            .collect::<Result<Vec<_>, String>>()
    })?;
    Ok((header, slices))
}

/// One epoch of distributed PPO on a saved shard: the clipped-surrogate gradient of the current
/// checkpoint against the shard's behaviour log-probabilities, in the shard format
/// `pac-train --merge-gradients` sums (normalised there by the total decision weight).
fn ppo_gradient(c: &Settings, model: &Learner, dir: &Path) -> Result<(), String> {
    let started = Instant::now();
    let (mut header, slices) = load_episodes(dir)?;
    let loaded = started.elapsed().as_secs_f64();
    let episodes = slices.iter().map(Vec::len).sum::<usize>();
    // Gradients add over episodes, so each saved slice is trained on its own thread.
    let reports = std::thread::scope(|scope| {
        let jobs: Vec<_> = slices
            .iter()
            .filter(|part| !part.is_empty())
            .map(|part| scope.spawn(|| train(model, part, &c.optimizer)))
            .collect();
        jobs.into_iter()
            .map(|j| j.join().map_err(|_| "PPO gradient thread panicked".to_string())?)
            .collect::<Result<Vec<_>, String>>()
    })?;
    let mut gradient = empty_gradient(model)?;
    let mut stats = json!({"loadSeconds":loaded,"episodes":episodes});
    let mut reward = 0.;
    for r in &reports {
        add_gradient(&mut gradient, &r["gradientBatch"]["gradient"])?;
        for key in ["decisions", "klSum", "ratioSum", "clipped", "valueLossSum", "weight", "craftLabels", "searchTargets"] {
            if let Some(v) = r.get(key).and_then(Value::as_f64) {
                stats[key] = json!(stats[key].as_f64().unwrap_or(0.) + v);
            }
        }
        reward += r["meanReward"].as_f64().unwrap_or(0.) * r["episodes"].as_f64().unwrap_or(0.);
        if let Some(rows) = r.get("craftAgreementGreedy").and_then(Value::as_object) {
            for (kind, row) in rows {
                if stats["craftAgreementGreedy"][kind].is_null() {
                    stats["craftAgreementGreedy"][kind] = json!([0, 0]);
                }
                for i in 0..2 {
                    let sum = stats["craftAgreementGreedy"][kind][i].as_u64().unwrap_or(0) + row[i].as_u64().unwrap_or(0);
                    stats["craftAgreementGreedy"][kind][i] = json!(sum);
                }
            }
        }
        if let Some(x) = r.get("craftCrossEntropy").and_then(Value::as_f64) {
            stats["craftCrossEntropySum"] = json!(stats["craftCrossEntropySum"].as_f64().unwrap_or(0.)
                + x * r["craftLabels"].as_f64().unwrap_or(0.));
        }
    }
    let n = stats["decisions"].as_f64().unwrap_or(0.).max(1.);
    let weight = stats["weight"].as_f64().unwrap_or(0.);
    stats["meanReward"] = json!(reward / episodes.max(1) as f64);
    stats["approxKl"] = json!(stats["klSum"].as_f64().unwrap_or(0.) / n);
    stats["clipFraction"] = json!(stats["clipped"].as_f64().unwrap_or(0.) / n);
    stats["baselineLoss"] = json!(stats["valueLossSum"].as_f64().unwrap_or(0.) / weight.max(1e-12));
    header["baseHash"] = json!(checkpoint_digest(&model.document)?);
    header["baseUpdates"] = model.document["updates"].clone();
    header["gradient"] = gradient;
    header["weight"] = json!(weight);
    fs::create_dir_all(&c.output).map_err(|e| e.to_string())?;
    compact(&c.output.join("rl-gradient.json"), &header)?;
    stats["seconds"] = json!(started.elapsed().as_secs_f64());
    println!(
        "PAC_RL_UPDATE={}",
        String::from_utf8(js_json(&stats, false)?).unwrap()
    );
    Ok(())
}

fn compact(path: &Path, v: &Value) -> Result<(), String> {
    let mut b = js_json(v, false)?;
    b.push(b'\n');
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, b)
        .and_then(|_| fs::rename(&tmp, path))
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn put_takeover(v: &mut Value, c: &Settings) {
    if c.late_from > 0 {
        v["lateLearnersFromStage"] = json!(c.late_from);
    }
    if c.late_through > 0 {
        v["lateLearnersThroughStage"] = json!(c.late_through);
    }
}

fn merge_counts<'a>(values: impl Iterator<Item = &'a Value>) -> Value {
    let mut counts = json!({});
    for v in values {
        for (k, n) in v.as_object().unwrap() {
            counts[k] = json!(counts[k].as_u64().unwrap_or(0) + n.as_u64().unwrap());
        }
    }
    counts
}

fn menu_lobby(seed: i64, episodes: &[Episode]) -> Result<Value, String> {
    let mut strata = serde_json::Map::new();
    let mut groups: Vec<Vec<&crate::training::Decision>> = vec![];
    for e in episodes {
        for d in &e.decisions {
            let Some(stage) = d.stage else {
                continue;
            };
            if d.options.len() < 2 {
                continue;
            }
            let key = format!(
                "{}/{}/{}",
                crate::js::json_number(d.state[16]),
                stage.saturating_sub(1) / 8,
                d.options[d.chosen].kind
            );
            let n = groups.len();
            let i = *strata
                .entry(key)
                .or_insert(json!(n))
                .as_u64()
                .as_ref()
                .unwrap() as usize;
            if i == n {
                groups.push(vec![]);
            }
            groups[i].push(d);
        }
    }
    if groups.is_empty() {
        return Err("calibration lobby has no action menus".into());
    }
    let mut rows = vec![];
    for ((k, _), g) in strata.into_iter().zip(groups) {
        let n = g.len().min(2);
        let mut samples = vec![];
        for i in 0..n {
            let d = g[((i as f64 + 0.5) * g.len() as f64 / n as f64).floor() as usize];
            let mut m = json!({"state":d.state,"options":d.options.iter().map(worker_option).collect::<Vec<_>>(),"stage":d.stage});
            if let Some(extra) = &d.critic_input {
                m["criticInput"] = json!(extra);
            }
            samples.push(m);
        }
        rows.push(json!({"key":k,"population":g.len(),"samples":samples}));
    }
    Ok(json!({"seed":seed,"strata":rows}))
}
pub(super) fn worker_option(o: &crate::training::ActionOption) -> Value {
    let mut v = json!({"kind":o.kind,"details":o.details});
    if !o.tokens.is_empty() {
        v["tokens"] = json!(o.tokens);
    }
    if !o.entities.is_empty() {
        v["entities"] = json!(o.entities);
    }
    if let Some(x) = o.move_intent {
        v["moveIntent"] = json!(x);
    }
    if let Some(x) = &o.late_board_effects {
        v["lateBoardEffects"] = json!(x);
    }
    if let Some(x) = o.imitation_kind {
        v["imitationKind"] = json!(x);
    }
    if let Some(x) = o.imitation_target {
        v["imitationTarget"] = json!(x);
    }
    if let Some(x) = &o.early_market {
        v["earlyMarket"] = json!(x);
    }
    if let Some(x) = &o.stage20_town_economy {
        v["stage20TownEconomy"] = json!(x);
    }
    if let Some(x) = &o.move_visit {
        v["moveVisit"] = json!(x);
    }
    if let Some(x) = o.bias {
        v["bias"] = json!(x);
    }
    if let Some(x) = o.kind_bias {
        v["kindBias"] = json!(x);
    }
    v
}

#[cfg(test)]
mod ppo_tests {
    use super::*;

    #[test]
    fn saved_ppo_episodes_round_trip() {
        let decision = crate::training::Decision {
            state: vec![0.1, -0.3, 1. / 3.],
            options: vec![crate::training::ActionOption {
                kind: "buy".into(),
                details: vec![0.7, 1e-17],
                tokens: vec![4],
                ..Default::default()
            }],
            log_probability: Some(-0.123456789012345),
            value: Some(0.3),
            stage: Some(7),
            critic_input: Some(vec![0.25, std::f64::consts::PI].into()),
            craft_target: Some(0),
            ..Default::default()
        };
        let episodes = vec![Episode {
            place: 3.,
            decisions: vec![decision],
            rounds: vec![(7, 1.)],
            ..Default::default()
        }];
        let dir = std::env::temp_dir().join(format!("pac-ppo-test-{}", std::process::id()));
        let header = json!({"seed":5,"games":1});
        save_episodes(&dir, &header, &episodes, 4).unwrap();
        let (h, back) = load_episodes(&dir).unwrap();
        let back: Vec<_> = back.into_iter().flatten().collect();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(h, header);
        assert_eq!(json!(back), json!(episodes));
    }
}
