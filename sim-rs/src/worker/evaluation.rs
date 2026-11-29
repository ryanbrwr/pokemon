//! Standalone fixed-opponent checkpoint validation.
use super::{
    actors::{Actor, Actors},
    lobby,
    schedule::{parallel, validation_report, validation_seats},
    validation,
};
use crate::{
    policy::Policy,
    training::{Decode, Learner},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
pub struct Settings {
    seed: i64,
    workers: usize,
    games: usize,
    output: PathBuf,
    challenger: String,
    control: Option<String>,
    opponent: Option<String>,
    decode: Decode,
    control_best: bool,
    first: u32,
    foundation: super::foundation::Settings,
    last: u32,
    participation: f64,
    penalty: Option<f64>,
    intervention: Option<String>,
    revisit: f64,
    dagger_beta: f64,
    craft_prior: f64,
    craft_formation: bool,
    residual: super::residual::Settings,
    arm: Option<String>,
    curve: Option<String>,
    /// `--rl-own=GROUPS`: the network owns these decision groups and Craft (the opponent policy),
    /// through the same menus, plays the rest; the evaluation side of ownership-group training.
    own: Option<Vec<&'static str>>,
    captures: super::metrics::Options,
}
impl Settings {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut s = Self {
            seed: 8200,
            workers: 8,
            games: 20,
            output: ".full-build/self-play".into(),
            challenger: String::new(),
            control: None,
            opponent: None,
            decode: Decode::default(),
            control_best: false,
            first: 0,
            foundation: Default::default(),
            last: 0,
            participation: 1.,
            penalty: None,
            intervention: None,
            revisit: 0.,
            dagger_beta: 0.,
            craft_prior: 0.,
            craft_formation: false,
            residual: Default::default(),
            arm: None,
            curve: None,
            own: None,
            captures: Default::default(),
        };
        let mut full = false;
        for a in args {
            if s.captures.argument(a) {
                continue;
            }
            let (k, v) = a.split_once('=').unwrap_or((a, ""));
            if s.residual.argument(k, v) {
                continue;
            }
            if s.foundation.argument(k, v)? {
                continue;
            }
            match k {
                "--rl-craft-prior" => {
                    s.craft_prior = v.parse().map_err(|_| "invalid Craft prior")?
                }
                "--rl-craft-formation" if v.is_empty() => s.craft_formation = true,
                "--dagger-beta" => {
                    s.dagger_beta = v.parse().map_err(|_| "invalid DAgger beta")?
                }
                "--rl-eval-prep-state-revisit-penalty" => {
                    s.revisit = v
                        .parse()
                        .map_err(|_| "invalid preparation revisit penalty")?
                }
                "--rl-eval-preparation-control"
                    if [
                        "learner",
                        "both",
                        "economy",
                        "roster",
                        "anchor",
                        "anchor-unmasked",
                        "anchor-loo-rerolls",
                        "anchor-loo-roster",
                        "anchor-loo-items",
                        "anchor-loo-choices",
                    ]
                    .contains(&v) =>
                {
                    s.arm = Some(v.into())
                }
                "--rl-eval-craft-level-curve" => s.curve = Some(v.into()),
                "--rl-own" => s.own = Some(super::control::owned_kinds(v)?),
                "--rl-eval-start-stage" => {
                    s.first = v.parse().map_err(|_| "invalid first stage")?
                }
                "--rl-eval-last-stage" => s.last = v.parse().map_err(|_| "invalid last stage")?,
                "--rl-eval-preparation-intervention"
                    if ["budget", "formation", "both"].contains(&v) =>
                {
                    s.intervention = Some(v.into())
                }
                "--scripted-participation" => {
                    s.participation = v.parse().map_err(|_| "invalid participation")?
                }
                "--rl-prep-reversal-penalty" => {
                    s.penalty = Some(v.parse().map_err(|_| "invalid penalty")?)
                }
                "--capture-prep-reversals" if v.is_empty() => {
                    s.penalty.get_or_insert(0.);
                }
                "--rl-eval" => s.challenger = v.into(),
                "--rl-control" => s.control = Some(v.into()),
                "--opponent" => s.opponent = Some(v.into()),
                "--rl-full-actions" if v.is_empty() => full = true,
                "--rl-eval-best-within-kind" if v.is_empty() => s.decode.best_within_kind = true,
                "--rl-control-best-within-kind" if v.is_empty() => s.control_best = true,
                "--rl-eval-kind-temperature" => {
                    s.decode.kind_temperature = v.parse().map_err(|_| "invalid kind temperature")?
                }
                "--rl-eval-target-temperature" => {
                    s.decode.target_temperature =
                        v.parse().map_err(|_| "invalid target temperature")?
                }
                "--rl-eval-greedy-target-mix" => {
                    s.decode.greedy_target_mix = v.parse().map_err(|_| "invalid target mixing")?
                }
                "--validation-games" => {
                    s.games = v.parse().map_err(|_| "invalid validation-games")?
                }
                "--workers" => s.workers = v.parse().map_err(|_| "invalid workers")?,
                "--seed" => s.seed = v.parse().map_err(|_| "invalid seed")?,
                "--output" => s.output = v.into(),
                _ => return Err(format!("unsupported native evaluation option {a}")),
            }
        }
        s.residual.verify()?;
        if s.residual.enabled()
            && (!full
                || s.challenger == "blank"
                || !s.decode.best_within_kind
                || s.first != 0
                || s.decode.kind_temperature != 1.
                || s.decode.target_temperature != 1.
                || s.decode.greedy_target_mix != 0.)
        {
            return Err("external residual needs ranked direct-action evaluation".into());
        }
        s.foundation.verify(full, false, s.control.is_some())?;
        if !full
            && (s.first != 0
                || s.arm.is_some()
                || s.intervention.is_some()
                || s.decode.best_within_kind
                || s.participation != 1.
                || s.captures.visits)
            || s.challenger.is_empty()
            || s.control.is_some() && s.opponent.is_some()
            || s.control_best && s.control.is_none()
        {
            return Err("invalid evaluation control".into());
        }
        if !(1..=24).contains(&s.workers) || !(2..=200).contains(&s.games) || s.games % 2 != 0 {
            return Err("invalid validation schedule".into());
        }
        if !(0.25..=2.).contains(&s.decode.kind_temperature)
            || !(0.1..=1.).contains(&s.decode.target_temperature)
            || !(0.0..1.).contains(&s.decode.greedy_target_mix)
            || s.decode.target_temperature != 1.
                && (s.decode.best_within_kind || s.decode.greedy_target_mix != 0.)
            || s.decode.best_within_kind && s.decode.greedy_target_mix != 0.
        {
            return Err("invalid evaluation decoder".into());
        }
        s.captures
            .validate_craft(full, s.opponent.is_some(), s.participation, s.first)?;
        if s.first > 60
            || s.last > 60
            || s.last > 0 && (s.first == 0 || s.last < s.first)
            || (s.first != 0 || s.intervention.is_some() || s.participation != 1.)
                && s.opponent.is_none()
            || s.first != 0 && s.participation != 1.
            || !(0.0..=1.).contains(&s.participation)
        {
            return Err("invalid preparation takeover".into());
        }
        if s.arm.is_some() != s.curve.is_some()
            || s.arm.is_some() && (s.opponent.is_none() || s.intervention.is_some())
        {
            return Err("invalid preparation controls".into());
        }
        if s.own.is_some()
            && (!full
                || s.arm.is_some()
                || s.opponent.is_none()
                || s.intervention.is_some()
                || s.first != 0
                || s.foundation.path.is_some()
                || s.captures.dagger
                || s.craft_prior > 0.
                || s.craft_formation)
        {
            return Err("--rl-own needs --rl-full-actions and --opponent, without other controls".into());
        }
        if !(0.0..=2.).contains(&s.revisit) {
            return Err("invalid preparation revisit penalty".into());
        }
        s.captures.visits |= s.revisit > 0.;
        Ok(s)
    }
}
fn load(path: &str) -> Result<Learner, String> {
    if path == "blank" {
        Ok(Learner::blank())
    } else if path == "blank-rich" {
        Ok(Learner::blank_rich(true))
    } else {
        Learner::load(Path::new(path))
    }
}
pub fn run(c: Settings) -> Result<Value, String> {
    let model = load(&c.challenger)?;
    let control = c.control.as_deref().map(load).transpose()?;
    let residual = c.residual.load(Path::new(&c.challenger), &model)?;
    let baseline = Policy::default();
    let (base, base_document) = c.foundation.load()?;
    let has_foundation = c.foundation.path.is_some();
    let mut cv = json!({"id":"challenger","policy":base_document,"foundation":has_foundation,"spendingMacros":c.foundation.macros,"draftPolicy":c.foundation.draft});
    if let Some(p) = c.penalty {
        cv["prepReversalPenalty"] = json!(p);
    }
    if c.revisit != 0. {
        cv["prepStateRevisitPenalty"] = json!(c.revisit);
    }
    c.foundation.options(&mut cv);
    if c.first > 0 {
        cv["actorStartStage"] = json!(c.first);
    }
    if c.last > 0 {
        cv["actorLastStage"] = json!(c.last);
    }
    if let Some(i) = &c.intervention {
        cv["preparationIntervention"] = json!(i);
    }
    let (op, mut ov) = if let Some(m) = &control {
        (
            if c.foundation.control {
                base.clone()
            } else {
                baseline.clone()
            },
            json!({"id":"incumbent","policy":if c.foundation.control{base_document.clone()}else{baseline.to_value()},"foundation":c.foundation.control,"bestWithinKind":c.control_best,"learner":m.document}),
        )
    } else if let Some(path) = &c.opponent {
        validation::entrant(Path::new(path), "incumbent")?
    } else {
        (
            Policy::default(),
            json!({"id":"baseline","policy":baseline.to_value()}),
        )
    };
    let swap = if let Some(owned) = &c.own {
        // The level curve only drives the non-anchor arms; an anchor seat's levels are Craft's own.
        let swap = super::control::Swap {
            anchor: true,
            mask: false,
            owned: owned.clone(),
            economy: false,
            roster: false,
            levels: vec![],
            craft: op.clone(),
            plan: lobby::deal(c.seed).remove(0),
            label: false,
        };
        cv["controlSwap"] = swap.document();
        cv["controlSwap"]["craft"] = ov["policy"].clone();
        Some(swap)
    } else if let Some(path) = &c.curve {
        let levels: Vec<Option<u8>> =
            serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        if levels.len() < 24 || levels.iter().flatten().any(|l| !(1..=9).contains(l)) {
            return Err("invalid craft level curve".into());
        }
        let swap = super::control::Swap {
            anchor: c.arm.as_deref().unwrap().starts_with("anchor"),
            mask: c.arm.as_deref() == Some("anchor"),
            owned: match c.arm.as_deref() {
                Some("anchor-loo-rerolls") => vec!["reroll"],
                Some("anchor-loo-roster") => vec!["buy", "sell"],
                Some("anchor-loo-items") => vec!["equip", "combine"],
                Some("anchor-loo-choices") => vec!["choice", "town"],
                _ => vec![],
            },
            economy: matches!(c.arm.as_deref(), Some("economy" | "both")),
            roster: matches!(c.arm.as_deref(), Some("roster" | "both")),
            levels,
            craft: op.clone(),
            plan: lobby::deal(c.seed).remove(0),
            label: false,
        };
        cv["controlSwap"] = swap.document();
        cv["controlSwap"]["craft"] = ov["policy"].clone();
        Some(swap)
    } else {
        None
    };
    cv["bestWithinKind"] = json!(c.decode.best_within_kind);
    if let Some(r) = &residual {
        cv["optionResidual"] = r.document.clone();
    }
    if c.decode.kind_temperature != 1. {
        cv["kindTemperature"] = json!(c.decode.kind_temperature);
    }
    if c.decode.target_temperature != 1. {
        cv["targetTemperature"] = json!(c.decode.target_temperature);
    }
    if c.decode.greedy_target_mix != 0. {
        cv["greedyTargetMix"] = json!(c.decode.greedy_target_mix);
    }
    cv["learner"] = model.document.clone();
    if c.first > 0 {
        cv["policy"] = ov["policy"].clone();
    }
    if c.participation != 1. {
        ov["scriptedParticipation"] = json!(c.participation);
    }
    if c.captures.craft_clone {
        fs::create_dir_all(&c.output).map_err(|e| e.to_string())?;
        super::craft_capture::set_output(&c.output);
    }
    let mut rows = parallel(c.games, c.workers, &validation::config()?, |i, cfg| {
        let (seed, groups) = validation_seats(c.seed, i);
        let seats = groups.map(|b| {
            if b {
                ("challenger", if c.first > 0 { &op } else { &base })
            } else {
                (ov["id"].as_str().unwrap(), &op)
            }
        });
        let mut actors = Actors {
            seats: std::array::from_fn(|s| {
                if groups[s] {
                    let mut a = Actor::new(&model, c.decode.clone(), seed, s);
                    if has_foundation {
                        a.foundation = Some(c.foundation.clone());
                    }
                    a.residual = residual.as_ref();
                    a.control = swap.clone().map(|mut v| {
                        v.plan = lobby::deal(seed).remove(s);
                        v
                    });
                    a.audited = c.captures.actions;
                    a.critic = c.captures.critic;
                    a.critic_features = c.captures.critic_features;
                    a.revisit.enabled = c.captures.visits;
                    a.revisit.penalty = c.revisit;
                    if c.captures.dagger || c.craft_prior > 0. || c.craft_formation {
                        a.dagger = Some(super::control::Dagger {
                            craft: op.clone(),
                            plan: lobby::deal(seed).remove(s),
                            plan_stage: 0,
                            beta: c.dagger_beta,
                            turn: None,
                            capture: c.captures.dagger,
                            prior: c.craft_prior,
                        });
                    }
                    a.craft_formation = c.craft_formation;
                    a.moves.penalty = c.penalty;
                    a.episode.actor_start_stage = (c.first > 0).then_some(c.first);
                    a.last_stage = (c.last > 0).then_some(c.last);
                    a.budget = matches!(c.intervention.as_deref(), Some("budget" | "both"));
                    a.formation = matches!(c.intervention.as_deref(), Some("formation" | "both"));
                    Some(a)
                } else {
                    control.as_ref().map(|m| {
                        let mut a = Actor::new(
                            m,
                            Decode {
                                best_within_kind: c.control_best,
                                ..Decode::default()
                            },
                            seed,
                            s,
                        );
                        if c.foundation.control {
                            a.foundation = Some(c.foundation.frozen(true));
                        }
                        a
                    })
                }
            }),
            prefix_hashes: c.first != 0,
            captures: c.captures,
            participation: groups.map(|b| (!b && c.participation != 1.).then_some(c.participation)),
            ..Actors::default()
        };
        lobby::run(cfg, seed, seats, &mut actors)
    })?;
    fs::create_dir_all(&c.output).map_err(|e| e.to_string())?;
    if c.captures.craft_units {
        super::craft_capture::write_units(&c.output, &cv, &mut rows)?;
    }
    let report = validation_report(&cv, &ov, &rows)?;
    if !c.captures.craft_units {
        crate::training::write_json_file(
            &c.output.join("validation.json"),
            &report,
            !c.captures.craft_trajectory,
        )?;
    }
    Ok(
        json!({"games":c.games,"pairScore":report["validation"][0]["pairScore"],"promoted":report["promoted"]}),
    )
}
