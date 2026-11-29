//! Native full-action seats and interleaved SelfPlayRoom decisions.
use crate::{
    enums::Item,
    game::{
        Game, Seat, clock,
        commands::{self, Command},
        enums::{GamePhaseState, WandererType},
        mini_game, room,
    },
    js::Rng,
    training::{Decode, Episode, Learner},
    worker::{
        actions::{Action, ActionView, legal_action_list, legal_actions},
        annotations::{LayoutHistory, annotate},
        features::action_features,
        observation::{board_observation, observation},
    },
};
use serde_json::{Value, json};

pub struct Actor<'a> {
    pub model: &'a Learner,
    pub residual: Option<&'a super::residual::Residual>,
    pub search: Option<super::rollout_search::Branch>,
    pub plan: Option<super::rollout_search::PlanStreams<'a>>,
    pub expert: Option<super::expert::Expert<'a>>,
    pub decode: Decode,
    rng: Rng,
    pub episode: Episode,
    history: LayoutHistory,
    pub(super) counters: [u32; 8],
    pub(super) counter_stage: u32,
    fight_key: Option<(u32, Timed)>,
    pub last_stage: Option<u32>,
    pub(super) moves: super::history::History,
    pub budget: bool,
    pub formation: bool,
    pub foundation: Option<super::foundation::Settings>,
    pub control: Option<super::control::Swap>,
    pub dagger: Option<super::control::Dagger>,
    /// Moves leave the learner's menu; Craft's lineup and formation position the board after the turn
    /// (lobby.rs), with the plan and policy in `dagger`.
    pub craft_formation: bool,
    pub audited: bool,
    pub critic: bool,
    pub critic_features: bool,
    pub(super) forecasts: Vec<(u32, Value)>,
    pub(super) revisit: super::decision_audit::Revisit,
    pub group_preparations: bool,
    group_stage: u32,
    groups: std::collections::HashMap<String, u64>,
    /// `--rl-skip-trivial`: take `advance` without consulting or recording the network on a
    /// trivial town or fight tick (see [`trivial_tick`]).
    pub skip_trivial: bool,
    /// Stage and timed state at this seat's last network decision in a town phase.
    town_key: Option<(u32, Timed)>,
    /// Ticks taken as `advance` under `skip_trivial`.
    pub skipped: usize,
    /// Ownership-group training: Craft's choice in the next menu this seat is asked about
    /// (control.rs `Swap::label`), recorded on that decision as its `craft_target`.
    pub owned_label: Option<Option<usize>>,
}
impl<'a> Actor<'a> {
    pub fn new(model: &'a Learner, decode: Decode, seed: i64, seat: Seat) -> Self {
        Self {
            model,
            residual: None,
            search: None,
            plan: None,
            expert: None,
            decode,
            rng: Rng::new(seed as i32 ^ (seat as i32 + 1).wrapping_mul(132127)),
            episode: Episode::default(),
            history: LayoutHistory::default(),
            counters: [0; 8],
            counter_stage: 0,
            fight_key: None,
            last_stage: None,
            moves: Default::default(),
            budget: false,
            formation: false,
            foundation: None,
            control: None,
            dagger: None,
            craft_formation: false,
            audited: false,
            critic: false,
            critic_features: false,
            forecasts: vec![],
            revisit: Default::default(),
            group_preparations: false,
            group_stage: 0,
            groups: Default::default(),
            skip_trivial: false,
            town_key: None,
            skipped: 0,
            owned_label: None,
        }
    }
    pub(super) fn reseed(&mut self, seed: i32) {
        self.rng = Rng::new(seed);
    }
    /// The critic's value of this seat's state on the placement credit scale, (4.5 - place) / 3.5.
    pub(super) fn critic_value(&self, g: &mut Game, s: Seat) -> Result<f64, String> {
        let state = observation(g, s);
        let history = self.model.document["preparationHistory"] == true;
        let board = self.board_input(g, s, self.model, true, history);
        Ok((4.5 - self.model.placement_estimate(&state, &board)?) / 3.5)
    }
    /// Records a decision, sharing its observation with the previous decision when they are equal.
    fn record(&mut self, mut d: crate::training::Decision) {
        if let (Some(last), Some(current)) = (
            self.episode.decisions.last().and_then(|p| p.critic_input.as_ref()),
            d.critic_input.as_ref(),
        ) && last.len() == current.len()
            && last.iter().zip(current.iter()).all(|(a, b)| a.to_bits() == b.to_bits())
        {
            d.critic_input = Some(last.clone());
        }
        self.episode.decisions.push(d);
    }
    fn board_input(
        &self,
        g: &mut Game,
        s: Seat,
        model: &Learner,
        extra_required: bool,
        history: bool,
    ) -> Vec<f64> {
        if extra_required && model.uses_rich_observation() {
            return super::observation::rich_observation(g, s);
        }
        let mut extra = if extra_required {
            board_observation(g, s)
        } else {
            vec![]
        };
        if extra_required && history {
            let current = g.state.phase == GamePhaseState::PICK
                && self.counter_stage == g.state.stage_level as u32;
            for (n, scale) in self
                .counters
                .iter()
                .zip([32., 12., 6., 12., 8., 16., 8., 4.])
            {
                extra.push(if current {
                    (*n as f64 / scale).min(1.)
                } else {
                    0.
                });
            }
        }
        extra
    }
    pub(super) fn special(
        &mut self,
        g: &mut Game,
        s: Seat,
        options: &[crate::training::ActionOption],
        greedy: bool,
    ) -> Result<usize, String> {
        let state = observation(g, s);
        let d = &self.model.document;
        let extra = self.board_input(
            g,
            s,
            self.model,
            d["encoder"][0].as_array().is_some_and(|r| r.len() > 18)
                || self.decode.record && d["critic"].as_array().is_some_and(|r| r.len() > 42),
            d["preparationHistory"] == true,
        );
        let mut random = || self.rng.next();
        let (index, _, decision) = self.model.choose(
            &state,
            options,
            &extra,
            g.state.stage_level as u32,
            &self.decode,
            if greedy { None } else { Some(&mut random) },
        )?;
        if let Some(d) = decision {
            self.record(d);
        }
        Ok(index)
    }
    /// DAgger: label this state with Craft's choice in the learner's menu (recorded through the clone
    /// capture), and on Craft's turns (probability beta per seat, stage and phase) return that choice.
    /// Craft's next choice from this state in this menu: in preparation its next non-move action
    /// (control.rs craft_choice), on the carousel its steering target, in fights advance.
    fn craft_label(&mut self, g: &mut Game, s: Seat, actions: &[Value]) -> Option<usize> {
        let stage = g.state.stage_level as u32;
        let advance = actions.iter().position(|a| a["type"] == "advance");
        let d = self.dagger.as_mut().unwrap();
        match g.state.phase {
            GamePhaseState::PICK => {
                let found = if d.plan_stage != stage {
                    // Craft's plan follows its first look at each stage.
                    d.plan_stage = stage;
                    super::control::craft_choice(g, s, actions, &d.craft, &mut d.plan)
                } else {
                    let mut plan = d.plan.clone();
                    super::control::craft_choice(g, s, actions, &d.craft, &mut plan)
                };
                found.or(advance)
            }
            GamePhaseState::TOWN => {
                let plans = vec![d.plan.clone(); s + 1];
                let policies = vec![&d.craft; s + 1];
                super::lobby::steer(g, &[s], &plans, &policies, false)
                    .first()
                    .and_then(|&(_, x, y)| {
                        actions.iter().position(|a| {
                            a["type"] == "town" && a["x"].as_f64() == Some(x) && a["y"].as_f64() == Some(y)
                        })
                    })
                    .or(advance)
            }
            // Craft does nothing while fights run.
            _ => advance,
        }
    }
    fn dagger_label(
        &mut self,
        g: &mut Game,
        s: Seat,
        label: Option<usize>,
        state: &[f64],
        options: &[crate::training::ActionOption],
        extra: &[f64],
    ) -> Result<(Option<usize>, Option<usize>), String> {
        let stage = g.state.stage_level as u32;
        let phase = g.state.phase;
        let draw = self.rng.next();
        let d = self.dagger.as_mut().unwrap();
        let Some(label) = label else { return Ok((None, None)) };
        // The capture labels fight states itself (craft_capture idle).
        if phase == GamePhaseState::FIGHT && d.capture {
            return Ok((Some(label), None));
        }
        let key = (stage, phase as i32);
        if d.turn.is_none_or(|(st, ph, _)| (st, ph) != key) {
            d.turn = Some((stage, phase as i32, draw < d.beta));
        }
        let craft_turn = d.turn.is_some_and(|t| t.2);
        if !d.capture {
            return Ok((Some(label), craft_turn.then_some(label)));
        }
        let mut record = json!({"state":state,"options":options.iter().map(super::trainer::worker_option).collect::<Vec<_>>(),
            "chosen":0,"stage":stage,"source":if phase == GamePhaseState::TOWN {"dagger-town"} else {"dagger"},"seat":s});
        if !extra.is_empty() {
            record["criticInput"] = json!(extra);
        }
        super::craft_capture::record(g, s, record, label);
        Ok((Some(label), craft_turn.then_some(label)))
    }
    pub(super) fn choose<A: ActionView>(
        &mut self,
        g: &mut Game,
        s: Seat,
        actions: &[A],
    ) -> Result<Value, String> {
        if let Some(search) = &self.search {
            if search.closes_preparation(g) {
                if let Some(advance) = actions.iter().find(|a| a.kind() == Some("advance")) {
                    return Ok(advance.to_value());
                }
            }
        }
        // A search continuation forced onto a carousel target keeps going there (expert.rs).
        if let Some(i) = super::expert::held(
            s,
            g.state.stage_level as u32,
            g.state.phase == GamePhaseState::TOWN,
            actions
                .iter()
                .enumerate()
                .filter(|(_, a)| a.kind() == Some("town"))
                .filter_map(|(i, a)| Some((i, a.x()?, a.y()?))),
        ) {
            return Ok(actions[i].to_value());
        }
        let state = observation(g, s);
        let doc = &self.model.document;
        if self.critic
            && g.state.phase == GamePhaseState::PICK
            && [5, 9, 13, 17].contains(&(g.state.stage_level as u32))
            && !self
                .forecasts
                .iter()
                .any(|(n, _)| *n == g.state.stage_level as u32)
        {
            let board = self.board_input(g, s, self.model, true, doc["preparationHistory"] == true);
            let mut forecast =
                json!({"expectedPlace":self.model.placement_estimate(&state,&board)?});
            if self.critic_features {
                forecast["features"] = json!(self.model.placement_features(&state, &board)?);
                forecast["lobbyFeatures"] = json!(super::features::public_lobby_observation(g, s));
            }
            self.forecasts.push((g.state.stage_level as u32, forecast));
        }
        let extra_required = doc["encoder"][0].as_array().is_some_and(|r| r.len() > 18)
            || (self.decode.record || self.search.is_some())
                && doc["critic"].as_array().is_some_and(|r| r.len() > 42);
        let extra =
            self.board_input(g, s, self.model, extra_required, doc["preparationHistory"] == true);
        let mut options = action_features(
            g,
            s,
            actions,
            self.model.uses_entities(),
            doc["actionEffects"] == true,
            !doc["moveIntents"].is_null(),
            !doc["lateBoardEffects"].is_null(),
        )?;
        // `annotate` reads the menu only for these heads; without them it does nothing.
        if ["unitImitation", "moveVisitReadout", "earlyMarket", "stage20TownEconomy"]
            .iter()
            .any(|k| doc.get(k).is_some())
        {
            annotate(
                g,
                s,
                self.model,
                &state,
                &extra,
                &A::values(actions),
                &mut options,
                &mut self.history,
            )?;
        }
        self.moves.annotate(
            g,
            s,
            actions,
            &mut options,
            !doc["moveVisitReadout"].is_null(),
        );
        super::craft_capture::fight_stop(g, s, self.model, &state, &options, &extra)?;
        if self.foundation.is_some() {
            for o in &mut options {
                o.bias = match o.kind.as_str() {
                    "advance" => Some(if state[16] == 1. {
                        6.8
                    } else if state[16] == -1. {
                        5.5
                    } else {
                        4.1
                    }),
                    "lock" | "remove" => Some(-2.5),
                    "move" | "switch" | "sell" => Some(-1.5),
                    _ => o.bias,
                };
            }
        }
        // Craft's choice in this menu, once per decision: the residual prior, the RL anchor label and
        // DAgger all read it.
        let owned_label = self.owned_label.take();
        let early_label = if let Some(label) = owned_label {
            label
        } else if self.dagger.is_some() {
            let menu: Vec<Value> = actions.iter().map(|a| a.to_value()).collect();
            self.craft_label(g, s, &menu)
        } else {
            None
        };
        if let (Some(t), Some(beta)) = (early_label, self.dagger.as_ref().map(|d| d.prior).filter(|b| *b > 0.)) {
            // Residual Craft prior: Craft's option gets +beta on its kind and on its row logit. The
            // bias is stored in the recorded options, so the gradient's forward pass sees it too.
            let kind = options[t].kind.clone();
            for o in options.iter_mut().filter(|o| o.kind == kind) {
                o.kind_bias = Some(o.kind_bias.unwrap_or(0.) + beta);
            }
            options[t].bias = Some(options[t].bias.unwrap_or(0.) + beta);
        }
        let alternate = self
            .plan
            .as_ref()
            .filter(|p| p.at_root(g))
            .and_then(|p| p.alternate);
        let (model, menu, inputs, stage) = if let Some(m) = alternate {
            let d = &m.document;
            let opts = action_features(
                g,
                s,
                actions,
                m.uses_entities(),
                d["actionEffects"] == true,
                !d["moveIntents"].is_null(),
                !d["lateBoardEffects"].is_null(),
            )?;
            let extra = self.board_input(
                g,
                s,
                m,
                d["encoder"][0].as_array().is_some_and(|r| r.len() > 18),
                d["preparationHistory"] == true,
            );
            (m, Some(opts), Some(extra), 0)
        } else {
            (self.model, None, None, g.state.stage_level as u32)
        };
        self.revisit.bias(g, &mut options);
        let rng = self
            .plan
            .as_mut()
            .and_then(|p| p.rng(g))
            .unwrap_or(&mut self.rng);
        let residual = self
            .residual
            .filter(|_| state[16] == 0. && options.len() > 1)
            .and_then(|r| r.at(stage).map(|m| (m, r.target_only)));
        let sampled_model = residual
            .filter(|(_, target)| !*target)
            .map(|(m, _)| m)
            .unwrap_or(model);
        // The target-only readout ranks the sampled kind directly. On an exact
        // tie it retains the sampled target, including when the base head prefers another.
        let mut decode = self.decode.clone();
        if residual.is_some_and(|(_, target_only)| target_only) {
            decode.best_within_kind = false;
        }
        // The recorded decision takes the menu by move when nothing reads it after recording.
        let move_options = menu.is_none() && self.expert.is_none() && self.search.is_none();
        let (mut index, steering, decision) = sampled_model.choose_menu(
            &state,
            menu.as_deref().unwrap_or(&options),
            inputs.as_deref().unwrap_or(&extra),
            stage,
            &decode,
            Some(&mut || rng.next()),
            !move_options,
        )?;
        if let Some((m, true)) = residual {
            let kind = &options[index].kind;
            if options
                .iter()
                .enumerate()
                .any(|(i, o)| i != index && &o.kind == kind)
            {
                let probabilities = m.search_priors(&state, &options, &extra, stage)?;
                index = (0..options.len()).fold(index, |best, i| {
                    if options[i].kind == *kind && probabilities[i] > probabilities[best] {
                        i
                    } else {
                        best
                    }
                });
            }
        }
        super::audit::record(g, || {
            json!(["sample", s, index, actions[index].to_value(), steering, options.len()])
        });
        let mut craft_label = owned_label.flatten();
        if self.dagger.is_some() {
            let menu: Vec<Value> = actions.iter().map(|a| a.to_value()).collect();
            let (label, forced) = self.dagger_label(g, s, early_label, &state, &options, &extra)?;
            if let Some(forced) = forced {
                return Ok(menu[forced].clone());
            }
            craft_label = label;
        }
        actions[index].with_value(|a| self.moves.select(g, s, index, a, &options[index]));
        if let Some(mut d) =
            decision.filter(|_| !self.foundation.as_ref().is_some_and(|f| f.strategy_only))
        {
            if self.group_preparations && g.state.phase == GamePhaseState::PICK {
                let stage = g.state.stage_level as u32;
                if self.group_stage != stage {
                    self.group_stage = stage;
                    self.groups.clear();
                }
                let size = self.groups.len() as u64;
                d.preparation_state = Some(*self.groups.entry(command_state(g, s)).or_insert(size));
            }
            if move_options {
                d.options = std::mem::take(&mut options);
            }
            d.craft_target = craft_label;
            self.record(d);
            if let Some(e) = &mut self.expert {
                match e.label(
                    g,
                    self.model,
                    &state,
                    &options,
                    &extra,
                    stage,
                    index,
                    early_label,
                    self.episode.decisions.last_mut().unwrap(),
                    &mut self.rng,
                )? {
                    super::expert::Outcome::Unsearched => {}
                    super::expert::Outcome::Continue(forced) => {
                        let a = &actions[forced];
                        if let (Some("town"), Some(x), Some(y)) = (a.kind(), a.x(), a.y()) {
                            super::expert::hold(g.state.stage_level as u32, x, y);
                        }
                        return Ok(a.to_value());
                    }
                    super::expert::Outcome::Act(best) => return Ok(actions[best].to_value()),
                }
            }
        }
        let (index, steering) = if let Some(search) = &mut self.search {
            search.choose(
                g, s, self.model, &state, &options, &extra, &A::values(actions), index, steering,
            )?
        } else {
            (index, steering)
        };
        if let Some([dx, dy]) = steering {
            let a = g
                .state
                .avatars
                .iter()
                .find(|a| a.id == g.world.players[s].id)
                .ok_or("missing steering avatar")?;
            return Ok(json!({"type":"town","x":a.x+100.*dx,"y":a.y+100.*dy}));
        }
        Ok(actions[index].to_value())
    }
    fn perform(&mut self, g: &mut Game, s: Seat, a: &Value) -> Result<(), String> {
        if self.foundation.as_ref().is_some_and(|f| f.draft)
            && a["type"] == "choice"
            && super::foundation::draft(
                g,
                s,
                a["id"].as_str().ok_or("invalid choice")?,
                a["index"].as_u64().ok_or("invalid choice index")? as usize,
                false,
                self,
            )?
            .is_some()
        {
            return Ok(());
        }
        perform(g, s, a)
    }
    pub(super) fn execute(
        &mut self,
        g: &mut Game,
        s: Seat,
        selected: &Value,
        visits: &mut serde_json::Map<String, Value>,
    ) -> Result<(), String> {
        let before = self.revisit.before(g, s);
        self.moves.before(g, s, selected);
        super::craft_capture::prelude_history_before(g, s, self);
        self.perform(g, s, selected)?;
        super::craft_capture::prelude_history_after(g, s, self);
        self.revisit.after(g, s, selected, before, visits);
        self.moves.after(g, s);
        if g.state.phase == GamePhaseState::PICK
            && !self.model.document["moveVisitReadout"].is_null()
        {
            self.history.annotate(g, s, &[], &mut []);
        }
        self.count(g, selected["type"].as_str().unwrap());
        Ok(())
    }
    fn count(&mut self, g: &Game, kind: &str) {
        if g.state.phase != GamePhaseState::PICK
            || self.model.document["preparationHistory"] != true
        {
            return;
        }
        if self.counter_stage != g.state.stage_level as u32 {
            self.counters = [0; 8];
            self.counter_stage = g.state.stage_level as u32;
        }
        self.counters[0] += 1;
        let slot = match kind {
            "reroll" => 1,
            "xp" => 2,
            "buy" => 3,
            "sell" => 4,
            "move" | "switch" => 5,
            "equip" | "combine" => 6,
            "lock" => 7,
            _ => return,
        };
        self.counters[slot] += 1;
    }
}
#[derive(Default)]
pub struct Actors<'a> {
    pub seats: [Option<Actor<'a>>; 8],
    pub prep_actions: usize,
    pub prep_cutoffs: usize,
    pub participation: [Option<f64>; 8],
    pub round_feedback: bool,
    pub prefix_hashes: bool,
    pub captures: super::metrics::Options,
    pub lineups: super::foundation::Lineups,
    pub control_actions: serde_json::Map<String, Value>,
    pub interventions: super::interventions::State,
    pub(super) action_audit: super::decision_audit::ActionAudit,
    pub(super) visit_audit: serde_json::Map<String, Value>,
    pub round_craft_only: bool,
    /// Dense per-round outcomes of every seat (`--rl-round-outcomes`), filled by the match loop.
    pub round_outcomes: Option<Box<RoundLog>>,
}
#[derive(Default)]
pub struct RoundLog {
    pub seats: [Vec<crate::training::RoundOutcome>; 8],
    pub(super) life_before: [f64; 8],
    pub(super) history: [usize; 8],
}
impl Actors<'_> {
    pub fn is_active(&self, stage: u32, s: Seat) -> bool {
        self.seats[s].as_ref().is_some_and(|a| {
            !a.foundation
                .as_ref()
                .is_some_and(|f| f.stage > 0 || f.lineup)
                && stage >= a.episode.actor_start_stage.unwrap_or(0)
                && stage <= a.last_stage.unwrap_or(u32::MAX)
        })
    }
    pub fn scripted(&self, g: &Game, seed: i64, s: Seat) -> bool {
        let stage = g.state.stage_level as u32;
        if g.state.phase == GamePhaseState::TOWN
            && self.seats[s]
                .as_ref()
                .and_then(|a| a.control.as_ref())
                .is_some_and(|c| c.anchor && !c.owned.contains(&"town"))
        {
            return true;
        }
        if self.is_active(stage, s) && self.seats[s].as_ref().unwrap().foundation.is_none() {
            return false;
        }
        self.participation[s].is_none_or(|fraction| {
            let salt = (s as i32 + 1).wrapping_mul(0x9e3779b1u32 as i32);
            Rng::new(seed as i32 ^ salt ^ (stage as i32).wrapping_mul(0x27d4eb2d)).next() < fraction
        })
    }
    pub fn active(&self, g: &Game) -> Vec<Seat> {
        (0..g.seats())
            .filter(|&s| self.is_active(g.state.stage_level as u32, s) && g.state.players[s].alive)
            .collect()
    }
    pub fn board(
        &mut self,
        g: &mut Game,
        mut seats: Vec<Seat>,
        limit: usize,
    ) -> Result<(), String> {
        if g.state.phase == GamePhaseState::PICK {
            let mut remaining = Vec::new();
            for s in seats {
                let a = self.seats[s].as_mut().unwrap();
                if a.control.as_ref().is_some_and(|c| c.anchor) {
                    let used = super::control::capped(
                        g,
                        s,
                        a,
                        limit,
                        &mut self.action_audit,
                        &mut self.control_actions,
                        &mut self.visit_audit,
                    )?;
                    self.prep_actions += used;
                    self.prep_cutoffs += usize::from(used == limit);
                } else {
                    remaining.push(s);
                }
            }
            seats = remaining;
        }
        for _ in 0..limit {
            if seats.is_empty() {
                break;
            }
            let mut next = vec![];
            for s in seats {
                let budget = g.state.phase == GamePhaseState::PICK
                    && self.seats[s].as_ref().unwrap().budget;
                let selected = if self.seats[s].as_ref().unwrap().control.is_none() {
                    // Network seats read the typed menu; only the chosen action becomes JSON.
                    let mut actions = legal_action_list(g, s);
                    if self.seats[s].as_ref().unwrap().craft_formation {
                        actions.retain(|a| !matches!(a.kind(), Some("move" | "switch")));
                    }
                    if budget {
                        actions.retain(|a| {
                            !a.with_value(|a| {
                                super::history::History::ordinary_reposition(g, s, a)
                            })
                        });
                    }
                    if actions.is_empty() {
                        continue;
                    }
                    let actor = self.seats[s].as_mut().unwrap();
                    if actor.skip_trivial
                        && g.state.phase == GamePhaseState::FIGHT
                        && trivial_tick(g, s, &actions, None)
                    {
                        actor.skipped += 1;
                        self.prep_actions += 1;
                        continue;
                    }
                    actor.choose(g, s, &actions)?
                } else {
                    let mut actions = legal_actions(g, s);
                    if budget {
                        actions.retain(|a| !super::history::History::ordinary_reposition(g, s, a));
                    }
                    if actions.is_empty() {
                        continue;
                    }
                    let actor = self.seats[s].as_mut().unwrap();
                    if let Some(action) = actor
                        .control
                        .as_ref()
                        .and_then(|c| c.select(g, s, &mut actions))
                    {
                        super::control::count(&mut self.control_actions, g, &action);
                        action
                    } else {
                        actor.choose(g, s, &actions)?
                    }
                };
                let actor = self.seats[s].as_mut().unwrap();
                if actor.audited {
                    self.action_audit.observe(g, s, &selected);
                }
                self.prep_actions += 1;
                if selected["type"] == "advance" {
                    continue;
                }
                actor.execute(g, s, &selected, &mut self.visit_audit)?;
                if actor.foundation.is_none() {
                    next.push(s);
                }
            }
            seats = next;
        }
        self.prep_cutoffs += seats.len();
        Ok(())
    }
    pub fn town(&mut self, g: &mut Game) -> Result<(), String> {
        for s in self.active(g) {
            let control = self.seats[s].as_ref().unwrap().control.as_ref();
            let learner_town = control.is_some_and(|c| c.anchor && c.owned.contains(&"town"));
            if control.is_some_and(|c| c.anchor) && !learner_town {
                continue;
            }
            let action = if control.is_none() {
                let actions = legal_action_list(g, s);
                if actions.is_empty() {
                    continue;
                }
                let actor = self.seats[s].as_mut().unwrap();
                if actor.skip_trivial {
                    let key = (g.state.stage_level as u32, timed(g, s));
                    if trivial_tick(g, s, &actions, actor.town_key.as_ref()) {
                        actor.skipped += 1;
                        continue;
                    }
                    actor.town_key = Some(key);
                }
                actor.choose(g, s, &actions)?
            } else {
                let mut actions = legal_actions(g, s);
                if learner_town {
                    actions.retain(|a| {
                        matches!(
                            a["type"].as_str(),
                            Some("advance" | "town" | "steer" | "choice")
                        )
                    });
                }
                if actions.is_empty() {
                    continue;
                }
                let actor = self.seats[s].as_mut().unwrap();
                if let Some(c) = actor.control.as_ref().filter(|c| learner_town && c.label) {
                    // Craft's carousel target from here, as an entry of this menu (else `advance`).
                    let plans = vec![c.plan.clone(); s + 1];
                    let policies = vec![&c.craft; s + 1];
                    let label = super::lobby::steer(g, &[s], &plans, &policies, false)
                        .first()
                        .and_then(|&(_, x, y)| {
                            actions.iter().position(|a| {
                                a["type"] == "town" && a["x"].as_f64() == Some(x) && a["y"].as_f64() == Some(y)
                            })
                        })
                        .or_else(|| actions.iter().position(|a| a["type"] == "advance"));
                    actor.owned_label = Some(label);
                }
                if let Some(a) = actor
                    .control
                    .as_ref()
                    .filter(|c| !c.anchor)
                    .and_then(|c| c.select(g, s, &mut actions))
                {
                    super::control::count(&mut self.control_actions, g, &a);
                    a
                } else {
                    actor.choose(g, s, &actions)?
                }
            };
            if self.seats[s].as_ref().unwrap().audited {
                self.action_audit.observe(g, s, &action);
            }
            if action["type"] != "advance" {
                self.seats[s].as_mut().unwrap().perform(g, s, &action)?;
            }
        }
        Ok(())
    }
    pub fn fight(&mut self, g: &mut Game) -> Result<(), String> {
        let stage = g.state.stage_level as u32;
        let changed: Vec<_> = self
            .active(g)
            .into_iter()
            .filter(|&s| {
                !self.seats[s]
                    .as_ref()
                    .unwrap()
                    .control
                    .as_ref()
                    .is_some_and(|c| c.anchor)
                    && self.seats[s].as_ref().unwrap().fight_key.as_ref()
                        != Some(&(stage, timed(g, s)))
            })
            .collect();
        self.board(g, changed.clone(), 16)?;
        for s in changed {
            self.seats[s].as_mut().unwrap().fight_key = Some((stage, timed(g, s)));
        }
        Ok(())
    }
    pub fn timers(&mut self, g: &mut Game) -> Result<(), String> {
        if !(0..g.seats()).any(|s| self.is_active(g.state.stage_level as u32, s)) {
            return Ok(());
        }
        while g.state.time > 0. {
            let delay = g
                .clock
                .delayed
                .iter()
                .filter(|t| t.active && !t.paused)
                .map(|t| t.time - t.elapsed_time)
                .fold(f64::INFINITY, f64::min)
                .max(1.);
            if delay >= g.state.time {
                break;
            }
            let seats = self.active(g);
            let before: Vec<_> = seats.iter().map(|&s| timed(g, s)).collect();
            g.state.time -= delay;
            clock::advance(g, delay);
            let changed = seats
                .into_iter()
                .zip(before)
                .filter_map(|(s, b)| (timed(g, s) != b).then_some(s))
                .collect();
            self.board(g, changed, 16)?;
        }
        let remaining = (g.state.time - 1.).max(0.);
        g.state.time -= remaining;
        clock::advance(g, remaining);
        Ok(())
    }
}

/// The seat's actionable state as JSON `[money, items, choice, wanderers]`, for the clone capture's keys.
pub(super) fn timed_json(g: &Game, s: Seat) -> Value {
    let t = timed(g, s);
    json!([t.money, t.items.iter().map(|i| i.as_str()).collect::<Vec<_>>(), t.choice, t.wanderers])
}
/// A town or fight tick on which a network seat's only sensible choice is `advance`
/// (`--rl-skip-trivial`):
///  - the menu offers nothing beyond `advance`, `lock` and bench-to-bench `move`s (town and fight
///    menus never move a unit onto the board): no town target or steering, choice, catch,
///    purchase, shop removal, reroll, level, sale, berry, item equip or combination; or
///  - in town (`last` is the stage and timed state of the seat's last network decision in town),
///    the avatar has nothing to steer (no `town`, `steer`, `choice` or `catch` option: the carousel
///    timer is running or the avatar has taken a portal) and the seat's gold, items, pending choice
///    and wanderers are unchanged since that decision, as fight ticks already require.
fn trivial_tick(g: &Game, s: Seat, actions: &[Action], last: Option<&(u32, Timed)>) -> bool {
    let substantive = |a: &Action| !matches!(a, Action::Advance | Action::Lock | Action::Move { .. });
    if !actions.iter().any(substantive) {
        return true;
    }
    let Some((stage, state)) = last else {
        return false;
    };
    let steerable = actions.iter().any(|a| {
        matches!(a, Action::Town { .. } | Action::Steer | Action::Choice { .. } | Action::Catch(_))
    });
    !steerable && *stage == g.state.stage_level as u32 && *state == timed(g, s)
}

/// What a seat can act on between fight ticks: money, items, the first pending choice and the
/// catchable wanderers. Compares as the JSON `[money, items, choice, wanderers]` did.
#[derive(Clone, Debug)]
struct Timed {
    money: f64,
    items: Vec<Item>,
    choice: Option<String>,
    wanderers: Vec<String>,
}
impl PartialEq for Timed {
    fn eq(&self, other: &Self) -> bool {
        // JSON turns a non-finite number into null, so two of them compared equal there.
        (self.money == other.money || !self.money.is_finite() && !other.money.is_finite())
            && self.items == other.items
            && self.choice == other.choice
            && self.wanderers == other.wanderers
    }
}
fn timed(g: &Game, s: Seat) -> Timed {
    let p = &g.world.players[s];
    let state = &g.state.players[s];
    Timed {
        money: p.money,
        items: p.items.clone(),
        choice: state.choices.first().map(|c| c.id.clone()),
        wanderers: state
            .wanderers
            .iter()
            .filter(|w| matches!(w.kind, WandererType::CATCHABLE | WandererType::OUTLAW))
            .map(|w| w.id.clone())
            .collect(),
    }
}

pub(super) fn perform(g: &mut Game, player: Seat, a: &Value) -> Result<(), String> {
    super::audit::record(g, || json!(["action", player, a]));
    let id = || a["id"].as_str().ok_or("missing unit or choice ID");
    let index = || {
        a["index"]
            .as_u64()
            .map(|n| n as usize)
            .ok_or("missing index")
    };
    let item = |key: &str| a[key].as_str().and_then(Item::parse).ok_or("invalid item");
    let coord = |key: &str| a[key].as_f64().ok_or("missing coordinate");
    let cmd = match a["type"].as_str().ok_or("missing action type")? {
        "buy" => Command::BuyPokemon {
            player,
            index: index()?,
        },
        "remove" => Command::RemoveFromShop {
            player,
            index: index()?,
        },
        "lock" => Command::Lock { player },
        "berry" => Command::PickBerry {
            player,
            berry_index: index()?,
        },
        "catch" => Command::PokemonCatch {
            player,
            id: id()?.into(),
        },
        "reroll" => Command::ShopReroll { player },
        "xp" => Command::LevelUp { player },
        "sell" => Command::SellPokemon {
            player,
            pokemon_id: id()?.into(),
        },
        "switch" => Command::SwitchBenchAndBoard {
            player,
            pokemon_id: id()?.into(),
        },
        "move" => Command::DragDropPokemon {
            player,
            id: id()?.into(),
            x: coord("x")? as i32,
            y: coord("y")? as i32,
        },
        "choice" => {
            room::pick_choice(g, player, id()?, index()?, false);
            return Ok(());
        }
        "combine" => Command::DragDropCombine {
            player,
            item_a: item("item")?,
            item_b: item("other")?,
        },
        "equip" => Command::DragDropItem {
            player,
            item: item("item")?,
            zone: a["zone"].as_str().unwrap_or("board").into(),
            index: if a["zone"].is_string() {
                index()? as i32
            } else {
                (coord("x")? + 8. * coord("y")?) as i32
            },
        },
        "town" => {
            let id = g.world.players[player].id.clone();
            if let Some(av) = g.state.avatars.iter().find(|a| a.id == id) {
                let dx = coord("x")? - av.x;
                let dy = av.y - coord("y")?;
                mini_game::apply_vector(g, &id, dx, dy);
            }
            return Ok(());
        }
        other => return Err(format!("unsupported worker action {other}")),
    };
    commands::dispatch(g, cmd);
    Ok(())
}

pub(super) fn command_state(g: &Game, s: Seat) -> String {
    let p = &g.world.players[s];
    let state = &g.state.players[s];
    let board: Vec<_> = p
        .board
        .keys()
        .into_iter()
        .map(|id| {
            let u = &g.world[id];
            json!([
                u.id,
                u.name.as_str(),
                u.position_x,
                u.position_y,
                u.stars,
                u.items
                    .values()
                    .iter()
                    .map(|i| i.as_str())
                    .collect::<Vec<_>>(),
                u.dishes
                    .values()
                    .iter()
                    .map(|i| i.as_str())
                    .collect::<Vec<_>>()
            ])
        })
        .collect();
    json!([
        p.money,
        p.level,
        p.experience,
        p.shop_free_rolls,
        state.game_stats.reroll_count,
        state.shop.iter().map(|n| n.as_str()).collect::<Vec<_>>(),
        state.shop_locked,
        p.items.iter().map(|i| i.as_str()).collect::<Vec<_>>(),
        state.choices.iter().map(|c| &c.id).collect::<Vec<_>>(),
        board
    ])
    .to_string()
}
