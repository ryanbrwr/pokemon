//! Learned choices layered over scripted craft preparation.
use super::{actions::legal_actions, actors::Actor, features::action_features};
use crate::{
    game::{Game, Seat, enums::PlayerChoiceType},
    policy::{LineupProposal, Policy, SpendingIntent, spending_state},
    training::ActionOption,
};
use serde_json::{Value, json};
use std::path::PathBuf;
#[derive(Clone)]
pub struct Settings {
    pub path: Option<PathBuf>,
    pub macros: bool,
    pub draft: bool,
    pub strategy_only: bool,
    pub stage: u32,
    pub weight: f64,
    pub lineup: bool,
    pub selector: bool,
    pub bias: f64,
    pub control: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            path: None,
            macros: false,
            draft: false,
            strategy_only: false,
            stage: 0,
            weight: 1.,
            lineup: false,
            selector: false,
            bias: 0.7,
            control: false,
        }
    }
}
impl Settings {
    pub fn argument(&mut self, k: &str, v: &str) -> Result<bool, String> {
        match k {
            "--rl-foundation" => self.path = Some(v.into()),
            "--rl-spending-macros" => self.macros = true,
            "--rl-draft-policy" => self.draft = true,
            "--rl-foundation-strategy-only" => self.strategy_only = true,
            "--rl-foundation-lineup" => self.lineup = true,
            "--rl-lineup-selector" => self.selector = true,
            "--rl-foundation-strategy-stage" => {
                self.stage = v.parse().map_err(|_| "invalid strategy stage")?
            }
            "--rl-strategy-weight" => {
                self.weight = v.parse().map_err(|_| "invalid strategy weight")?
            }
            "--rl-lineup-bias" => self.bias = v.parse().map_err(|_| "invalid lineup bias")?,
            "--rl-control-foundation" => self.control = true,
            _ => return Ok(false),
        }
        Ok(true)
    }
    pub fn verify(&self, full: bool, training: bool, control: bool) -> Result<(), String> {
        let foundation = self.path.is_some();
        if full && foundation
            || !foundation
                && (self.macros
                    || self.draft
                    || self.strategy_only
                    || self.lineup
                    || self.control
                    || self.stage != 0)
            || self.strategy_only && !training
            || self.control && (training || !control)
            || self.stage > 60
            || self.stage > 0 && (!self.macros || self.draft)
            || self.lineup && (self.macros || self.stage > 0 || self.draft)
            || !self.lineup && (self.selector || self.bias != 0.7)
            || !(1.0..=12.).contains(&self.weight)
            || !(-2.0..=2.).contains(&self.bias)
        {
            Err("invalid RL foundation options".into())
        } else {
            Ok(())
        }
    }
    pub fn load(&self) -> Result<(Policy, Value), String> {
        if let Some(path) = &self.path {
            let (p, v) = super::validation::entrant(path, "craft")?;
            if self.lineup && p.combat_lineup == 0. {
                return Err("lineup policy needs combatLineup".into());
            }
            Ok((p, v["policy"].clone()))
        } else {
            let p = Policy::default();
            let v = p.to_value();
            Ok((p, v))
        }
    }
    pub fn options(&self, v: &mut Value) {
        if self.lineup {
            v["lineupPolicy"] = json!(true);
            v["lineupBias"] = json!(self.bias);
            if self.selector {
                v["lineupSelector"] = json!(true);
            }
        }
        if self.stage != 0 {
            v["strategyStage"] = json!(self.stage);
        }
    }
    pub fn frozen(&self, sparring: bool) -> Self {
        Self {
            path: self.path.clone(),
            macros: self.macros && !sparring,
            ..Default::default()
        }
    }
}
#[derive(Default)]
pub struct Lineups {
    pub proposed: usize,
    pub accepted: usize,
    pub alternatives: usize,
    pub multi: usize,
    pub alternate: usize,
}
impl Lineups {
    pub fn report(&self, selector: bool) -> Value {
        let mut v = json!({"proposed":self.proposed,"accepted":self.accepted});
        if selector {
            v["alternatives"] = json!(self.alternatives);
            v["multiChoice"] = json!(self.multi);
            v["selectedAlternate"] = json!(self.alternate);
        }
        v
    }
}
fn option(details: Vec<f64>, bias: Option<f64>) -> ActionOption {
    ActionOption {
        kind: "advance".into(),
        details,
        bias,
        ..Default::default()
    }
}
pub fn strategy(
    g: &mut Game,
    s: Seat,
    a: &mut Actor,
    base: &Policy,
) -> Result<(Policy, SpendingIntent), String> {
    let f = a.foundation.as_ref().unwrap();
    let mut p = base.clone();
    if f.lineup || f.stage != 0 && f.stage != g.state.stage_level as u32 {
        return Ok((p, SpendingIntent::Craft));
    }
    let weight = f.weight;
    let mut options = (0..5)
        .map(|i| {
            option(
                (1..5).map(|j| f64::from(i == j)).collect(),
                Some(f64::from(i == 0)),
            )
        })
        .collect::<Vec<_>>();
    let mut indices = vec![0, 1, 2, 3, 4];
    if f.macros {
        let state = spending_state(g, s);
        if state.eligible {
            let v = state.features;
            for (i, valid, details) in [
                (0, true, [v[2], v[3], 1. - v[10]]),
                (1, state.can_level, [1. - v[5], v[7], v[2]]),
                (2, state.can_roll, [v[8], v[3], v[10]]),
            ] {
                if valid {
                    let mut d = vec![0.; 7 + i * 3];
                    d[4 + i] = 1.;
                    d.extend(details);
                    options.push(option(d, Some(-0.8)));
                    indices.push(5 + i);
                }
            }
        }
    }
    let idx = indices[a.special(g, s, &options, false)?];
    if a.decode.record {
        let d = a.episode.decisions.last_mut().unwrap();
        d.actor_weight = Some(weight);
        d.strategy = Some(idx as i32);
    }
    match idx {
        1 => {
            p.carousel_preference = 3.;
            p.late_draft = 1.;
            p.draft_roles = 1.;
            p.lineup_progression = 1.;
        }
        2 => {
            p.market_discipline = 1.;
            p.role_lineup = 1.;
            p.lineup_progression = 1.;
            p.vertical_plan = 1.;
        }
        3 => {
            p.market_discipline = 2.;
            p.late_lineup = 1.;
            p.fitted_lineup = 3.;
            p.trait_reward_fit = 1.;
            p.vertical_plan = 1.;
        }
        4 => {
            p.carousel_preference = 3.;
            p.mid_rolls = 11.;
            p.health_to_roll_down = 44.;
            p.pve_tactics = 1.;
            p.tempo_repair = 1.;
        }
        _ => {}
    }
    Ok((
        p,
        match idx {
            5 => SpendingIntent::Bank,
            6 => SpendingIntent::Level,
            7 => SpendingIntent::Roll,
            _ => SpendingIntent::Craft,
        },
    ))
}
pub fn draft(
    g: &mut Game,
    s: Seat,
    id: &str,
    default: usize,
    bypass: bool,
    a: &mut Actor,
) -> Result<Option<usize>, String> {
    if !a.foundation.as_ref().is_some_and(|f| f.draft)
        || !g.state.players[s].choices.iter().any(|c| {
            c.id == id
                && matches!(
                    c.kind,
                    PlayerChoiceType::UNIQUE | PlayerChoiceType::LEGENDARY
                )
        })
    {
        return Ok(None);
    }
    let legal: Vec<_> = legal_actions(g, s)
        .into_iter()
        .filter(|v| v["type"] == "choice" && v["id"] == id)
        .collect();
    if legal.len() < 2 || !legal.iter().any(|v| v["index"] == default) {
        return Ok(None);
    }
    let d = &a.model.document;
    let mut opts = action_features(
        g,
        s,
        &legal,
        a.model.uses_entities(),
        d["actionEffects"] == true,
        !d["moveIntents"].is_null(),
        !d["lateBoardEffects"].is_null(),
    )?;
    for (v, o) in legal.iter().zip(&mut opts) {
        if v["index"] == default {
            o.bias = Some(1.);
        }
    }
    let chosen = legal[a.special(g, s, &opts, false)?]["index"]
        .as_u64()
        .unwrap() as usize;
    if a.decode.record {
        let d = a.episode.decisions.last_mut().unwrap();
        d.actor_weight = Some(a.foundation.as_ref().unwrap().weight);
        d.draft = Some(if chosen == default { "keep" } else { "change" }.into());
    }
    if chosen != default {
        crate::game::room::pick_choice_base(g, s, id, chosen, bypass);
        if !g.state.players[s].choices.iter().any(|c| c.id == id) {
            return Ok(Some(chosen));
        }
    }
    Ok(None)
}
pub fn lineup(
    g: &mut Game,
    s: Seat,
    a: &mut Actor,
    proposals: &[LineupProposal],
    stats: &mut Lineups,
) -> Result<usize, String> {
    let f = a.foundation.as_ref().unwrap();
    let (selector, bias) = (f.selector, f.bias);
    let mut opts = vec![option(vec![], None)];
    for p in proposals {
        let mut d = vec![
            1.,
            p.initial_gain / 12.,
            p.confirmation_gain / 12.,
            p.swap_count as f64 / 3.,
            p.position_change_count as f64 / 8.,
            p.forecast_coverage,
        ];
        if let Some(v) = p.formation {
            d.extend(v)
        }
        opts.push(option(d, Some(bias)));
    }
    let i = a.special(g, s, &opts, !a.decode.record)?;
    stats.proposed += 1;
    stats.accepted += usize::from(i > 0);
    if selector {
        stats.alternatives += proposals.len();
        stats.multi += usize::from(proposals.len() > 1);
        stats.alternate += usize::from(i == 2);
    }
    Ok(i)
}

type DraftCallback<'a> = &'a dyn Fn(&mut Game, Seat, &str, usize, bool) -> bool;
scoped_tls_hkt::scoped_thread_local!(static DRAFT: for<'a> DraftCallback<'a>);
pub(crate) fn draft_override(g: &mut Game, s: Seat, id: &str, index: usize, bypass: bool) -> bool {
    DRAFT.is_set() && DRAFT.with(|f| f(g, s, id, index, bypass))
}
pub(super) fn during_tick(
    g: &mut Game,
    actors: &mut super::actors::Actors,
    step: impl FnOnce(&mut Game),
) -> Result<(), String> {
    if !actors
        .seats
        .iter()
        .flatten()
        .any(|a| a.foundation.as_ref().is_some_and(|f| f.draft))
    {
        step(g);
        return Ok(());
    }
    let key = g as *const Game;
    let seats = std::cell::RefCell::new(&mut actors.seats);
    let error = std::cell::RefCell::new(None);
    let callback = |g: &mut Game, s: Seat, id: &str, index: usize, bypass: bool| {
        if g as *const Game != key {
            return false;
        }
        let mut slots = seats.borrow_mut();
        let Some(a) = slots[s].as_mut() else {
            return false;
        };
        match draft(g, s, id, index, bypass, a) {
            Ok(v) => v.is_some(),
            Err(e) => {
                error.replace(Some(e));
                false
            }
        }
    };
    DRAFT.set(&callback, || step(g));
    error.into_inner().map_or(Ok(()), Err)
}
