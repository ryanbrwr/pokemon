//! Port of reinforcement.ts return estimation and policy-gradient updates.
use super::*;
use std::collections::HashMap;

#[derive(Clone, Debug, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TrainOptions {
    pub rate: f64,
    pub epochs: usize,
    pub trace: f64,
    pub balance_phases: bool,
    pub capture_gradient: bool,
    pub target_kl: f64,
    pub round_feedback: f64,
    pub decision_trace: f64,
    pub early_terminal_through: u32,
    pub terminal_critic: bool,
    pub stop_critic_encoder: bool,
    pub advantage_exponential: bool,
    pub balance_preparation_states: bool,
    pub stage20_town_economy_only: bool,
    pub early_market_only: bool,
    pub scoped_readout_gradients: bool,
    /// Weight of the cross-entropy toward simulator search targets (`Decision::search_target`),
    /// added to the policy gradient of the same decision. 0 ignores the targets.
    pub search_target_weight: f64,
    /// Weight of the cross-entropy toward Craft's choice in the same menu (`Decision::craft_target`),
    /// added to the policy gradient like the search target: a pull toward Craft that can be decayed.
    pub craft_label_weight: f64,
    /// Weight of an extra critic regression toward the chosen option's playout value, for
    /// decisions searched to the end of the game (`search_horizon == 0`).
    pub search_critic_weight: f64,
    /// Pipeline test only: when positive, the reward is the seat's reroll count against this target
    /// (-1 at none, +1 at the target or more) instead of placement. A working learner must then reroll more.
    pub test_reroll_reward: f64,
    /// Centre and scale advantages over the batch before the actor step. Without this, a value estimate that
    /// is off pushes every sampled action the same way, and the policy answers by acting less (or more).
    pub normalize_advantage: bool,
    /// One distributed PPO epoch (`--rl-ppo-load`): the clipped surrogate against the logged
    /// behaviour log-probabilities even with a single epoch, plus KL statistics.
    pub ppo: bool,
    /// Dense reward: each fight round's HP loss, times this weight / 100, is a negative reward at
    /// the last decision before that fight (`Episode::round_outcomes`, `--rl-round-outcomes`).
    pub hp_reward: f64,
    /// Scale of the advantage (policy-gradient) term, `--rl-actor-weight`. 0 with a Craft label
    /// weight fits the recorded decisions by imitation only; the critic still trains.
    pub actor_scale: f64,
}
impl Default for TrainOptions {
    fn default() -> Self {
        Self {
            rate: 0.18,
            epochs: 1,
            trace: 1.,
            balance_phases: false,
            capture_gradient: false,
            target_kl: 0.,
            round_feedback: 0.,
            decision_trace: 1.,
            early_terminal_through: 0,
            terminal_critic: false,
            stop_critic_encoder: false,
            advantage_exponential: false,
            balance_preparation_states: false,
            stage20_town_economy_only: false,
            early_market_only: false,
            scoped_readout_gradients: false,
            search_target_weight: 0.,
            craft_label_weight: 0.,
            search_critic_weight: 0.,
            test_reroll_reward: 0.,
            normalize_advantage: false,
            ppo: false,
            hp_reward: 0.,
            actor_scale: 1.,
        }
    }
}

fn reward_for(e: &Episode, o: &TrainOptions) -> f64 {
    if o.test_reroll_reward > 0. {
        let rerolls = e.decisions.iter().filter(|d| d.options.get(d.chosen).is_some_and(|x| x.kind == "reroll")).count();
        return 2. * (rerolls as f64 / o.test_reroll_reward).min(1.) - 1.;
    }
    reward(e)
}
fn reward(e: &Episode) -> f64 {
    let placement = (4.5 - e.place as f64) / 3.5;
    e.craft_opponent_score
        .or(e.frozen_opponent_score)
        .map_or(placement, |s| (placement + (2. * s - 1.)) / 2.)
}
/// Per-decision rewards from HP lost in each fight round, credited to the last decision at or
/// before that round's stage. All zero unless `hp_reward` is set.
fn step_rewards(e: &Episode, o: &TrainOptions) -> Result<Vec<f64>, String> {
    let ds = &e.decisions;
    let mut r = vec![0.; ds.len()];
    if o.hp_reward == 0. || ds.is_empty() {
        return Ok(r);
    }
    if e.round_outcomes.is_empty() {
        return Err("HP rewards require round outcomes (--rl-round-outcomes)".into());
    }
    for round in &e.round_outcomes {
        if let Some(i) = ds.iter().rposition(|d| d.stage.is_some_and(|s| s <= round.stage)) {
            r[i] -= o.hp_reward * round.hp_lost / 100.;
        }
    }
    Ok(r)
}
fn targets(e: &Episode, o: &TrainOptions) -> Result<Vec<f64>, String> {
    let r = reward_for(e, o);
    let ds = &e.decisions;
    let steps = step_rewards(e, o)?;
    let mut v = vec![r; ds.len()];
    if o.hp_reward != 0. && o.trace < 1. {
        return Err("HP rewards need --rl-trace=1".into());
    }
    if o.decision_trace < 1. && o.trace == 1. {
        let mut next = r;
        let mut advantage = 0.;
        for (i, d) in ds.iter().enumerate().rev() {
            let value = d.value.ok_or("decision trace requires value")?;
            advantage = steps[i] + next - value + o.decision_trace * advantage;
            v[i] = if o.early_terminal_through > 0
                && d.stage.ok_or("missing stage")? <= o.early_terminal_through
            {
                r
            } else {
                value + advantage
            };
            next = value;
        }
    } else if o.hp_reward != 0. {
        // Monte Carlo return: the outcome plus every later round's HP reward.
        let mut to_go = r;
        for i in (0..ds.len()).rev() {
            to_go += steps[i];
            v[i] = to_go;
        }
    } else if o.trace < 1. {
        let mut end = ds.len();
        let mut target = r;
        while end > 0 {
            let stage = ds[end - 1].stage.ok_or("stage trace requires stage")?;
            let mut start = end - 1;
            while start > 0 && ds[start - 1].stage == Some(stage) {
                start -= 1
            }
            v[start..end].fill(target);
            if start > 0 {
                let prev = ds[start - 1].stage.ok_or("missing preceding stage")?;
                if prev >= stage {
                    return Err("unordered training stages".into());
                }
                let w = crate::js::pow(o.trace, (stage - prev) as f64);
                target = (1. - w) * ds[start].value.ok_or("missing rollout value")? + w * target;
            }
            end = start;
        }
        if o.decision_trace < 1. {
            for i in (0..ds.len().saturating_sub(1)).rev() {
                let next = &ds[i + 1];
                if ds[i].state.get(16) == Some(&0.)
                    && next.state.get(16) == Some(&0.)
                    && next.stage == ds[i].stage
                {
                    v[i] = (1. - o.decision_trace) * next.value.ok_or("missing rollout value")?
                        + o.decision_trace * v[i + 1];
                }
            }
        }
    }
    if o.round_feedback != 0. {
        let rounds: HashMap<_, _> = e.rounds.iter().copied().collect();
        for (i, d) in ds.iter().enumerate() {
            if d.state.get(16) == Some(&0.)
                && let Some(x) = d.stage.and_then(|s| rounds.get(&s))
            {
                v[i] += o.round_feedback * (x - v[i]);
            }
        }
    }
    Ok(v)
}
fn weights(ds: &[Decision], o: &TrainOptions) -> Result<Vec<f64>, String> {
    if !o.balance_phases {
        return Ok(vec![1.; ds.len()]);
    }
    let mut windows = vec![];
    let mut counts = HashMap::new();
    let mut groups: HashMap<_, HashMap<u64, usize>> = HashMap::new();
    for d in ds {
        let stage = d.stage.ok_or("phase balancing requires stage")?;
        let phase = if d.draft.is_some() {
            3
        } else if d.strategy.is_some() {
            4
        } else {
            *d.state.get(16).ok_or("invalid training state")? as i32
        };
        let key = (stage, phase);
        windows.push(key);
        *counts.entry(key).or_insert(0usize) += 1;
        if o.balance_preparation_states && phase == 0 {
            *groups
                .entry(key)
                .or_default()
                .entry(d.preparation_state.ok_or("missing preparation group")?)
                .or_default() += 1;
        }
    }
    Ok(windows
        .iter()
        .zip(ds)
        .map(|(key, d)| {
            1. / groups
                .get(key)
                .map_or(counts[key], |g| g.len() * g[&d.preparation_state.unwrap()])
                as f64
        })
        .collect())
}

const CORE: [&str; 4] = ["encoder", "actor", "identity", "steering"];
pub const HEADS: [&str; 8] = [
    "unitEncoder",
    "kindOptions",
    "moveIntents",
    "lateBoardEffects",
    "optionReadout",
    "moveVisitReadout",
    "stage20TownEconomy",
    "earlyMarket",
];
fn transform(a: &Value, b: &Value, f: &dyn Fn(f64, f64) -> f64) -> Result<Value, String> {
    if let Some(v) = a.as_f64() {
        let y = f(v, b.as_f64().ok_or("expected finite gradient")?);
        return serde_json::Number::from_f64(y)
            .map(Value::Number)
            .ok_or("nonfinite update".into());
    }
    if let Some(x) = a.as_array() {
        let y = b
            .as_array()
            .filter(|y| y.len() == x.len())
            .ok_or("gradient dimensions differ")?;
        return x
            .iter()
            .zip(y)
            .map(|(a, b)| transform(a, b, f))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array);
    }
    if let Some(x) = a.as_object() {
        let y = b
            .as_object()
            .filter(|y| y.len() == x.len())
            .ok_or("gradient heads differ")?;
        return x
            .iter()
            .map(|(k, v)| {
                Ok((
                    k.clone(),
                    transform(v, y.get(k).ok_or("missing gradient head")?, f)?,
                ))
            })
            .collect::<Result<_, String>>()
            .map(Value::Object);
    }
    Err("invalid gradient parameter".into())
}
pub fn empty_gradient(model: &Learner) -> Result<Value, String> {
    let mut g = json!({"version":5,"updates":0});
    for k in ["encoder", "actor", "critic", "identity", "steering"] {
        g[k] = transform(&model.document[k], &model.document[k], &|_, _| 0.)?;
    }
    for k in HEADS {
        if model.document.get(k).is_some() {
            if k == "kindOptions" {
                g["factorizedActions"] = json!(true);
            }
            g[k] = transform(&model.document[k], &model.document[k], &|_, _| 0.)?;
        }
    }
    if model.document["preparationHistory"] == true {
        g["preparationHistory"] = json!(true)
    }
    Ok(g)
}
pub fn add_gradient(g: &mut Value, part: &Value) -> Result<(), String> {
    let mut sum = g.clone();
    for k in CORE.into_iter().chain(["critic"]).chain(HEADS) {
        if g.get(k).is_some() != part.get(k).is_some() {
            return Err(format!("gradient shape differs for {k}"));
        }
        if g.get(k).is_some() {
            sum[k] = transform(&g[k], &part[k], &|a, b| a + b)?;
        }
    }
    *g = sum;
    Ok(())
}
pub fn apply_gradient(
    m: &Learner,
    g: &Value,
    step: f64,
    actor_scale: f64,
    town_only: bool,
    market_only: bool,
) -> Result<Value, String> {
    let doc = &m.document;
    let mut result = doc.clone();
    result["updates"] = json!(doc["updates"].as_u64().unwrap() + 1);
    let apply = |k: &str, scale: f64, limit: f64| {
        transform(&doc[k], &g[k], &|a, b| {
            (a + step * scale * b).clamp(-limit, limit)
        })
    };
    if market_only || town_only {
        if market_only && town_only {
            return Err("conflicting optimizer scopes".into());
        }
        let (k, b) = if market_only {
            ("earlyMarket", 2.)
        } else {
            ("stage20TownEconomy", 0.2)
        };
        result[k] = apply(k, actor_scale, b)?;
        return Ok(result);
    }
    if m.move_visit_readout.is_some() {
        result["moveVisitReadout"] = apply("moveVisitReadout", actor_scale, 5.)?;
        result["critic"] = apply("critic", 1., 5.)?;
        return Ok(result);
    }
    let mut next = json!({"version":doc["version"],"updates":result["updates"]});
    for k in [
        "richObservation",
        "actionEffects",
        "preparationHistory",
        "factorizedActions",
        "kindOptions",
        "moveIntents",
        "lateBoardEffects",
        "fightActionPrior",
        "preparationActionPrior",
        "optionResidual",
        "unitImitation",
        "stage20TownEconomy",
        "townEconomyFromStage",
        "townEconomyThroughStage",
        "stage20PaidBias",
        "earlyMarket",
        "optionReadout",
        "unitEncoder",
        "encoder",
        "actor",
        "critic",
        "identity",
        "steering",
    ] {
        if doc.get(k).is_some() {
            next[k] = match k {
                "kindOptions" | "moveIntents" | "lateBoardEffects" | "actor" | "identity"
                | "steering" => apply(k, actor_scale, 5.)?,
                "critic" | "encoder" | "unitEncoder" => apply(k, 1., 5.)?,
                "optionReadout" => apply(k, actor_scale, 0.5)?,
                _ => doc[k].clone(),
            };
        }
    }
    Ok(next)
}
struct Grad {
    encoder: Matrix,
    actor: Matrix,
    critic: Vec<f64>,
    identity: Matrix,
    steering: Matrix,
    kind: Option<Matrix>,
    intent: Option<Matrix>,
    late: Option<Matrix>,
    visit: Option<Matrix>,
    units: Option<Matrix>,
}
impl Grad {
    fn new(m: &Learner) -> Self {
        fn zero(m: &Matrix) -> Matrix {
            m.iter().map(|r| vec![0.; r.len()]).collect()
        }
        Self {
            encoder: zero(&m.encoder),
            actor: zero(&m.actor),
            critic: vec![0.; m.critic.len()],
            identity: zero(&m.identity),
            steering: zero(&m.steering),
            kind: m.kind_options.as_ref().map(zero),
            intent: m.move_intents.as_ref().map(zero),
            late: m.late_board_effects.as_ref().map(zero),
            visit: m.move_visit_readout.as_ref().map(zero),
            units: m.unit_encoder.as_ref().map(zero),
        }
    }
    fn export(self, m: &Learner) -> Result<Value, String> {
        let mut v = empty_gradient(m)?;
        for (k, w) in [
            ("encoder", self.encoder),
            ("actor", self.actor),
            ("identity", self.identity),
            ("steering", self.steering),
        ] {
            v[k] = json!(w)
        }
        v["critic"] = json!(self.critic);
        for (k, w) in [
            ("kindOptions", self.kind),
            ("moveIntents", self.intent),
            ("lateBoardEffects", self.late),
            ("moveVisitReadout", self.visit),
            ("unitEncoder", self.units),
        ] {
            if let Some(w) = w {
                v[k] = json!(w)
            }
        }
        Ok(v)
    }
}
fn accumulate(g: &mut [f64], x: &[f64], w: f64) {
    for (v, x) in g.iter_mut().zip(x) {
        *v += w * x;
    }
}
pub fn train(base: &Learner, episodes: &[Episode], o: &TrainOptions) -> Result<Value, String> {
    super::specialized::validate(base, episodes, o)?;
    if o.stage20_town_economy_only || o.early_market_only {
        return super::specialized::head_only(base, episodes, o);
    }
    let samples = if o.target_kl > 0. {
        Some(Samples::from_decisions(
            base,
            &episodes
                .iter()
                .flat_map(|e| e.decisions.iter())
                .collect::<Vec<_>>(),
        )?)
    } else {
        None
    };
    let batches = episodes
        .iter()
        .map(|e| Ok((reward_for(e, o), targets(e, o)?, weights(&e.decisions, o)?)))
        .collect::<Result<Vec<_>, String>>()?;
    let (adv_mean, adv_scale) = if o.normalize_advantage {
        let (mut n, mut sum, mut squares) = (0., 0., 0.);
        for (e, (_, targets, weights)) in episodes.iter().zip(&batches) {
            for (i, d) in e.decisions.iter().enumerate() {
                let a = targets[i] - d.value.unwrap_or(0.);
                n += weights[i];
                sum += weights[i] * a;
                squares += weights[i] * a * a;
            }
        }
        if n > 0. {
            let mean = sum / n;
            (mean, (squares / n - mean * mean).max(0.).sqrt().max(0.05))
        } else {
            (0., 1.)
        }
    } else {
        (0., 1.)
    };
    let mut m = base.clone();
    let mut report = Value::Null;
    let units = m.hidden_units();
    let width = m.context_width();
    for epoch in 0..o.epochs {
        let mut g = Grad::new(&m);
        let mut readout = m
            .residual
            .as_ref()
            .and_then(|r| r.readout.as_ref())
            .map(|_| {
                [0, 1].map(|_| Readout {
                    kind: vec![vec![0.; 64]; 16],
                    target: vec![vec![0.; 64]; 16],
                })
            });
        let mut count = 0usize;
        let mut weight_total = 0.;
        let mut loss = 0.;
        let mut search_loss = 0.;
        let mut search_count = 0usize;
        let mut craft_loss = 0.;
        let mut craft_count = 0usize;
        // By the kind Craft chose: [the network's most likely option is Craft's, labelled decisions].
        let mut craft_agreement = std::collections::BTreeMap::<&'static str, [u64; 2]>::new();
        let mut search_critic = 0usize;
        let mut clipped = 0;
        let mut kl_sum = 0.;
        let mut ratio_sum = 0.;
        let mut scratch = Vec::new();
        for (episode, (reward, targets, weights)) in episodes.iter().zip(&batches) {
            let mut previous_menu: Option<std::sync::Arc<Menu>> = None;
            for (i, d) in episode.decisions.iter().enumerate() {
                let extra = d.critic_input.as_deref().unwrap_or_default();
                let temp = d.target_temperature.unwrap_or(1.);
                let mix = d.greedy_target_mix.unwrap_or(0.);
                // A factorized gradient without actor or search targets weights only the rows of
                // the chosen kind (every other row has zero weight below), so only they need joint
                // features.
                let joint_rows = match d.options.get(d.chosen) {
                    Some(chosen)
                        if m.factorized_actions
                            && d.actor_target.is_none()
                            && (d.search_target.is_none() || !(o.search_target_weight > 0.))
                            && (d.craft_target.is_none() || !(o.craft_label_weight > 0.)) =>
                    {
                        KINDS.iter().position(|k| *k == chosen.kind).map_or(JointRows::All, JointRows::Kind)
                    }
                    _ => JointRows::All,
                };
                // Before the first update the rollout's menu is this menu.
                let reused = if epoch == 0 { base.rollout_menu(d) } else { None };
                let next_menu = match reused {
                    Some(menu) => menu,
                    None => std::sync::Arc::new(m.build_menu(&d.state, &d.options, extra, temp, mix,
                        d.stage.unwrap_or(0), joint_rows, previous_menu.as_deref())?),
                };
                let menu = &**previous_menu.insert(next_menu);
                let selected = menu.rows.get(d.chosen).ok_or("invalid chosen index")?;
                if let Some(t) = &d.actor_target
                    && t.len() != menu.rows.len()
                {
                    return Err("actor target menu differs".into());
                }
                let w = weights[i] * d.target_weight.unwrap_or(1.);
                let target = targets[i];
                count += 1;
                weight_total += w;
                let v = crate::js::tanh(dot(&menu.value_features, &m.critic));
                let err = target - v;
                let critic_err = if episode.craft_opponent_score.is_some() {
                    (4.5 - episode.place as f64) / 3.5 - v
                } else if o.terminal_critic || o.scoped_readout_gradients && o.round_feedback > 0. {
                    reward - v
                } else {
                    err
                };
                loss += w * critic_err.powi(2);
                let mut cw = if d.actor_target.is_some() {
                    0.
                } else {
                    w * critic_err * (1. - v.powi(2))
                };
                // Playouts to the end score the chosen option on the critic's own scale.
                if o.search_critic_weight > 0.
                    && d.search_horizon == Some(0)
                    && let Some(t) = d
                        .search_values
                        .as_ref()
                        .and_then(|s| s.iter().find(|x| x.index == d.chosen))
                {
                    cw += o.search_critic_weight * w * (t.mean - v) * (1. - v.powi(2));
                    search_critic += 1;
                }
                accumulate(&mut g.critic, &menu.value_features, cw);
                if o.scoped_readout_gradients && menu.capture.is_none() {
                    continue;
                }
                let mut hidden = vec![0.; units];
                if !o.stop_critic_encoder {
                    for (j, h) in hidden.iter_mut().enumerate() {
                        *h = cw * m.critic[18 + j];
                    }
                }
                let mut aw = if o.advantage_exponential {
                    0.5 * crate::js::expm1((err / 0.5).clamp(-4., 2.))
                } else {
                    (err - adv_mean) / adv_scale
                };
                if o.epochs > 1 || o.ppo {
                    let mut log = crate::js::log(selected.probability.max(f64::from_bits(1)));
                    if let Some(s) = d.steering {
                        for axis in 0..2 {
                            log -= (s[axis] - dot(&selected.joint, &m.steering[axis])).powi(2) / 2.;
                        }
                    }
                    let adv = (target - d.value.ok_or("PPO requires rollout value")? - adv_mean) / adv_scale;
                    let log_ratio = (log - d.log_probability.ok_or("PPO requires log probability")?)
                        .clamp(-20., 20.);
                    let ratio = crate::js::exp(log_ratio);
                    // KL(behaviour || current) estimated from the sampled action (Schulman's k3).
                    kl_sum += ratio - 1. - log_ratio;
                    ratio_sum += ratio;
                    aw = if (adv >= 0. && ratio > 1.2) || (adv < 0. && ratio < 0.8) {
                        clipped += 1;
                        0.
                    } else {
                        adv * ratio
                    };
                }
                aw *= w * d.actor_weight.unwrap_or(1.);
                if o.actor_scale != 1. {
                    aw *= o.actor_scale;
                }
                let mut kind_weights = [0.; 16];
                let mut intents = [0.; 6];
                let mut masses = [0.; 16];
                if let Some(t) = &d.actor_target {
                    for (r, y) in menu.rows.iter().zip(t) {
                        masses[r.kind] += y;
                    }
                }
                // Expert iteration: cross-entropy toward the simulator's search target, added to
                // this decision's policy gradient (worker/expert.rs).
                let search = d
                    .search_target
                    .as_ref()
                    .filter(|_| o.search_target_weight > 0.);
                let sw = w * o.search_target_weight;
                let mut search_masses = [0.; 16];
                // The search evaluated only some options (`search_values`). The target is a
                // distribution over those, so the term compares it with the policy renormalized
                // over them: `evaluated[j]` is 1 / (their total probability) on an evaluated row
                // and 0 elsewhere, and `policy_masses` is the renormalized policy mass per kind.
                // Options the search never tried get no gradient from this term. Without
                // `search_values` every option counts as evaluated.
                let mut evaluated = vec![];
                let mut policy_masses = [0.; 16];
                if let Some(t) = search {
                    if t.len() != menu.rows.len() {
                        return Err("search target menu differs".into());
                    }
                    evaluated = vec![f64::from(d.search_values.is_none()); t.len()];
                    for v in d.search_values.iter().flatten() {
                        *evaluated.get_mut(v.index).ok_or("search value outside the menu")? = 1.;
                    }
                    let total: f64 = menu.rows.iter().zip(&evaluated).map(|(r, e)| e * r.probability).sum();
                    let total = total.max(f64::from_bits(1));
                    for ((r, y), e) in menu.rows.iter().zip(t).zip(evaluated.iter_mut()) {
                        if *y > 0. && *e == 0. {
                            return Err("search target on an option without a search value".into());
                        }
                        *e /= total;
                        search_masses[r.kind] += y;
                        policy_masses[r.kind] += *e * r.probability;
                        if *y > 0. {
                            search_loss -= y * crate::js::log((*e * r.probability).max(f64::from_bits(1)));
                        }
                    }
                    search_count += 1;
                }
                // Craft anchor: cross-entropy toward Craft's choice in this menu (control.rs craft_choice).
                let craft = d.craft_target.filter(|_| o.craft_label_weight > 0.);
                let cw = w * o.craft_label_weight;
                let craft_kind = match craft {
                    Some(t) => {
                        let r = menu.rows.get(t).ok_or("craft target outside the menu")?;
                        craft_loss -= crate::js::log(r.probability.max(f64::from_bits(1)));
                        craft_count += 1;
                        let best = menu.rows.iter().all(|x| x.probability <= r.probability);
                        let row = craft_agreement.entry(KINDS[r.kind]).or_default();
                        row[0] += u64::from(best);
                        row[1] += 1;
                        Some(r.kind)
                    }
                    None => None,
                };
                for (j, r) in menu.rows.iter().enumerate() {
                    let k = r.kind;
                    let same = k == selected.kind;
                    let hit = f64::from(j == d.chosen);
                    let mut rw;
                    if m.factorized_actions {
                        let mass = if d.actor_target.is_some() {
                            masses[k]
                        } else {
                            f64::from(same)
                        };
                        kind_weights[k] =
                            if d.actor_target.is_some() { w } else { aw } * (mass - r.kind_mass);
                        rw = if let Some(t) = &d.actor_target {
                            w * (t[j] - mass * r.conditional)
                        } else if same {
                            aw * selected.sampling_fraction * (hit - r.conditional) / temp
                        } else {
                            0.
                        };
                        if let Some(t) = search {
                            // d/d(row logit) and d/d(kind logit) of sum_j t_j log(p_j / P), with
                            // p_j = kind_mass * conditional and P the evaluated options' total.
                            let kind_pull = search_masses[k] - policy_masses[k];
                            rw += sw * (t[j] - evaluated[j] * r.probability - kind_pull * r.conditional);
                            kind_weights[k] += sw * kind_pull;
                        }
                        if let (Some(t), Some(ck)) = (craft, craft_kind) {
                            let mass = f64::from(ck == k);
                            rw += cw * (f64::from(j == t) - mass * r.conditional);
                            kind_weights[k] += cw * (mass - r.kind_mass);
                        }
                    } else {
                        let deriv = if temp == 1. && mix == 0. {
                            hit - r.probability
                        } else if !same {
                            -r.original
                        } else {
                            r.original / r.kind_mass - r.original
                                + selected.sampling_fraction * (hit - r.conditional) / temp
                        };
                        rw = d
                            .actor_target
                            .as_ref()
                            .map_or(aw * deriv, |t| w * (t[j] - r.probability));
                        if let Some(t) = search {
                            rw += sw * (t[j] - evaluated[j] * r.probability);
                        }
                        if let Some(t) = craft {
                            rw += cw * (f64::from(j == t) - r.probability);
                        }
                        kind_weights[k] += rw;
                    }
                    if let (Some(c), Some(r)) = (&menu.capture, &mut readout)
                        && rw != 0.
                    {
                        accumulate(&mut r[c.split].target[k], &c.target[j], rw)
                    }
                    if o.scoped_readout_gradients || rw == 0. {
                        continue;
                    }
                    let opt = &d.options[j];
                    // Rows a menu built without joint features get them here, where they are read.
                    let joint: &[f64] = if r.joint.is_empty() {
                        m.joint_into(&mut scratch, &menu.context, opt, k);
                        &scratch
                    } else {
                        &r.joint
                    };
                    for (offset, n, supplied) in [(width, 24, opt.details.len()), (width + 48, 16, opt.entities.len())] {
                        if joint.len() <= offset {
                            continue;
                        }
                        for idx in 0..n.min(supplied) {
                            g.actor[k][offset + idx] += rw * joint[offset + idx];
                            g.actor[k][offset + n + idx] += rw * joint[offset + n + idx];
                            hidden[idx] +=
                                rw * joint[offset + idx] * m.actor[k][offset + n + idx];
                        }
                    }
                    for &t in &opt.tokens {
                        g.identity[k][t] += rw / opt.tokens.len() as f64;
                    }
                    if m.move_intents.is_some()
                        && let Some(idx) = opt.move_intent
                    {
                        intents[idx] += rw;
                    }
                    if let (Some(grad), Some(f), Some(head)) = (
                        &mut g.late,
                        &opt.late_board_effects,
                        [5, 14, 7, 8].iter().position(|&x| x == k),
                    ) {
                        for idx in 0..6 {
                            let sig = rw * f[idx];
                            grad[head][idx] += sig;
                            grad[head][6 + idx] += sig * menu.context[18 + idx];
                            hidden[idx] +=
                                sig * m.late_board_effects.as_ref().unwrap()[head][6 + idx];
                        }
                    }
                    if d.state[16] == 0.
                        && let (Some(grad), Some(f), Some(head)) = (
                            &mut g.visit,
                            &opt.move_visit,
                            [5, 14].iter().position(|&x| x == k),
                        )
                    {
                        accumulate(&mut grad[head], f, rw)
                    }
                }
                if let Some(grad) = &mut g.intent {
                    for (head, &iw) in intents.iter().enumerate() {
                        if iw == 0. {
                            continue;
                        }
                        accumulate(&mut grad[head], &menu.context, iw);
                        for j in 0..units {
                            hidden[j] += iw * m.move_intents.as_ref().unwrap()[head][18 + j];
                        }
                    }
                }
                for &k in &menu.kinds {
                    let kw = kind_weights[k];
                    if let (Some(c), Some(r)) = (&menu.capture, &mut readout)
                        && kw != 0.
                    {
                        accumulate(&mut r[c.split].kind[k], &c.kind[k], kw)
                    }
                    if o.scoped_readout_gradients || kw == 0. {
                        continue;
                    }
                    accumulate(&mut g.actor[k], &menu.context, kw);
                    if let Some(kind) = &mut g.kind {
                        accumulate(&mut kind[k], &menu.evidence[k], kw)
                    }
                    for j in 0..units {
                        let reference = m
                            .preparation_action_prior
                            .as_ref()
                            .filter(|_| d.state[16] == 0.)
                            .map_or(0., |p| p.reference[k][18 + j]);
                        hidden[j] += kw * (m.actor[k][18 + j] - reference);
                    }
                }
                if o.scoped_readout_gradients {
                    continue;
                }
                if let Some(s) = d.steering {
                    for axis in 0..2 {
                        let head = &m.steering[axis];
                        let sw = aw * (s[axis] - dot(&selected.joint, head));
                        accumulate(&mut g.steering[axis], &selected.joint, sw);
                        for j in 0..units {
                            hidden[j] += sw
                                * (head[18 + j]
                                    + if j < 24 {
                                        selected.joint[width + j] * head[width + 24 + j]
                                    } else {
                                        0.
                                    }
                                    + if j < 16 && head.len() > width + 48 {
                                        selected.joint[width + 48 + j] * head[width + 64 + j]
                                    } else {
                                        0.
                                    });
                        }
                    }
                }
                for (j, &h) in hidden.iter().enumerate() {
                    accumulate(
                        &mut g.encoder[j],
                        &menu.input,
                        h * (1. - menu.context[18 + j].powi(2)),
                    );
                }
                if let (Some(units), Some(grad)) = (&m.unit_encoder, &mut g.units) {
                    let start = 18 + rich::GLOBAL;
                    let mut d_pooled = vec![0.; rich::POOLED];
                    for (j, &h) in hidden.iter().enumerate() {
                        let signal = h * (1. - menu.context[18 + j].powi(2));
                        if signal != 0. {
                            for (d, w) in d_pooled.iter_mut().zip(&m.encoder[j][start..]) {
                                *d += signal * w;
                            }
                        }
                    }
                    rich::backward(units, extra, &d_pooled, grad)?;
                }
            }
        }
        if count == 0 {
            return Err("no native RL decisions in self-play".into());
        }
        let mut gradient = g.export(&m)?;
        if let Some(heads) = readout {
            for (split, head) in ["early", "late"].into_iter().zip(heads) {
                gradient["optionReadout"][split] = json!({"kind":head.kind,"target":head.target});
            }
        }
        let mut model;
        report = json!({});
        if let Some(samples) = &samples {
            let (next, kl, scale) = samples.update(
                &m,
                &gradient,
                o.rate / weight_total,
                o.target_kl,
                o.scoped_readout_gradients,
            )?;
            model = next;
            report["policyKl"] = json!(kl);
            report["actorStepScale"] = json!(scale);
        } else {
            model = apply_gradient(&m, &gradient, o.rate / weight_total, 1., false, false)?;
        }
        model["updates"] = json!(base.document["updates"].as_u64().unwrap() + 1);
        report["model"] = model.clone();
        if o.capture_gradient {
            report["gradientBatch"] = json!({"gradient":gradient,"weight":weight_total});
        }
        for (key, value) in [
            ("decisions", json!(count)),
            ("effectiveDecisions", json!(crate::js::round(weight_total))),
            ("episodes", json!(episodes.len())),
            (
                "meanReward",
                json!(batches.iter().map(|b| b.0).sum::<f64>() / episodes.len() as f64),
            ),
            ("baselineLoss", json!(loss / weight_total)),
            ("clipFraction", json!(clipped as f64 / count as f64)),
        ] {
            report[key] = value;
        }
        if o.ppo {
            // Sums, so shards add up: mean KL = sum of klSum / sum of decisions.
            report["klSum"] = json!(kl_sum);
            report["ratioSum"] = json!(ratio_sum);
            report["clipped"] = json!(clipped);
            report["approxKl"] = json!(kl_sum / count as f64);
            report["valueLossSum"] = json!(loss);
            report["weight"] = json!(weight_total);
        }
        if o.search_target_weight > 0. {
            report["searchTargets"] = json!(search_count);
            report["searchCrossEntropy"] = json!(search_loss / search_count.max(1) as f64);
        }
        if o.craft_label_weight > 0. {
            report["craftLabels"] = json!(craft_count);
            report["craftCrossEntropy"] = json!(craft_loss / craft_count.max(1) as f64);
            if !craft_agreement.is_empty() {
                report["craftAgreementGreedy"] = json!(craft_agreement);
            }
        }
        if o.search_critic_weight > 0. {
            report["searchCriticTargets"] = json!(search_critic);
        }
        m = Learner::from_value(model)?;
    }
    Ok(report)
}

#[cfg(test)]
mod search_target_tests {
    use super::*;

    fn episode(target: Option<Vec<f64>>) -> Episode {
        let options: Vec<_> = ["advance", "reroll", "xp"]
            .iter()
            .map(|k| ActionOption {
                kind: k.to_string(),
                ..Default::default()
            })
            .collect();
        let state: Vec<f64> = (0..18).map(|i| 0.1 * i as f64 - 0.5).collect();
        Episode {
            place: 4.,
            decisions: vec![Decision {
                state,
                options,
                chosen: 1,
                stage: Some(5),
                search_target: target,
                ..Default::default()
            }],
            ..Default::default()
        }
    }
    fn xp_probability(model: &Value) -> f64 {
        let m = Learner::from_value(model.clone()).unwrap();
        let e = episode(None);
        let d = &e.decisions[0];
        m.search_priors(&d.state, &d.options, &[], 5).unwrap()[2]
    }

    #[test]
    fn search_targets_are_inert_without_weight_and_pull_toward_the_best_option() {
        let base = Learner::blank();
        let target = Some(vec![0., 0., 1.]);
        let mut o = TrainOptions::default();
        let plain = train(&base, &[episode(None)], &o).unwrap();
        let ignored = train(&base, &[episode(target.clone())], &o).unwrap();
        assert_eq!(plain["model"], ignored["model"]);
        assert!(ignored.get("searchTargets").is_none());
        o.search_target_weight = 1.;
        let pulled = train(&base, &[episode(target)], &o).unwrap();
        assert_eq!(pulled["searchTargets"], 1);
        assert!(xp_probability(&pulled["model"]) > xp_probability(&plain["model"]));
    }

    #[test]
    fn craft_labels_are_inert_without_weight_and_pull_toward_craft() {
        let base = Learner::blank();
        let labelled = || {
            let mut e = episode(None);
            e.decisions[0].craft_target = Some(2);
            e
        };
        let mut o = TrainOptions::default();
        let plain = train(&base, &[episode(None)], &o).unwrap();
        let ignored = train(&base, &[labelled()], &o).unwrap();
        assert_eq!(plain["model"], ignored["model"]);
        o.craft_label_weight = 1.;
        let pulled = train(&base, &[labelled()], &o).unwrap();
        assert_eq!(pulled["craftLabels"], 1);
        assert!(xp_probability(&pulled["model"]) > xp_probability(&plain["model"]));
    }
}

#[cfg(test)]
mod rich_tests {
    use super::*;

    fn wave(i: usize, k: f64) -> f64 {
        crate::js::sin(i as f64 * k + 0.3)
    }
    fn decision() -> Decision {
        let mut state: Vec<f64> = (0..18).map(|i| 0.5 * wave(i, 1.7)).collect();
        state[16] = 0.;
        let counts = [3., 2., 4., 2., 1., 0., 0., 3., 0., 1.];
        let mut extra: Vec<f64> = (0..rich::GLOBAL).map(|i| 0.8 * wave(i, 2.3)).collect();
        extra.extend(counts);
        let units = counts.iter().sum::<f64>() as usize;
        extra.extend((0..units * rich::UNIT).map(|i| 0.9 * wave(i, 0.61)));
        let options = (0..6)
            .map(|j| ActionOption {
                kind: ["buy", "buy", "reroll", "advance", "sell", "sell"][j].into(),
                details: (0..24).map(|i| 0.7 * wave(i + 31 * j, 0.9)).collect(),
                entities: (0..16).map(|i| 0.6 * wave(i + 17 * j, 1.3)).collect(),
                tokens: vec![j * 7 + 1],
                ..Default::default()
            })
            .collect();
        Decision {
            state,
            options,
            chosen: 1,
            stage: Some(9),
            critic_input: Some(extra.into()),
            ..Default::default()
        }
    }
    fn model() -> Learner {
        let mut doc = Learner::blank_rich_document(true);
        for (key, scale) in [("actor", 0.4), ("steering", 0.1)] {
            for (r, row) in doc[key].as_array_mut().unwrap().iter_mut().enumerate() {
                for (c, v) in row.as_array_mut().unwrap().iter_mut().enumerate() {
                    *v = json!(scale * wave(r * 1000 + c, 0.77));
                }
            }
        }
        Learner::from_value(doc).unwrap()
    }
    fn log_probability(m: &Learner, d: &Decision) -> f64 {
        let menu = m
            .menu(&d.state, &d.options, d.critic_input.as_deref().unwrap(), 1., 0., 9)
            .unwrap();
        crate::js::log(menu.rows[d.chosen].probability)
    }

    #[test]
    fn rich_checkpoint_shapes_and_versions() {
        let m = Learner::blank_rich(true);
        assert!(m.uses_rich_observation() && m.uses_entities());
        assert_eq!((m.hidden_units(), m.context_width()), (RICH_HIDDEN, 18 + RICH_HIDDEN));
        let old = Learner::blank();
        assert!(!old.uses_rich_observation() && !old.uses_entities());
        assert_eq!(old.context_width(), 42);
        let mut bad = Learner::blank_rich_document(true);
        bad["version"] = json!(5);
        assert!(Learner::from_value(bad).is_err());
        let mut bad = old.document.clone();
        bad["richObservation"] = json!(1);
        assert!(Learner::from_value(bad).is_err());
        let mut bad = Learner::blank_rich_document(true);
        bad["preparationHistory"] = json!(true);
        assert!(Learner::from_value(bad).is_err());
        assert_eq!(m.document["unitEncoder"].as_array().unwrap().len(), rich::UNIT_HIDDEN);
    }

    #[test]
    fn rich_gradient_matches_finite_differences() {
        let m = model();
        let d = decision();
        let episode = Episode {
            place: 1.,
            decisions: vec![d.clone()],
            ..Default::default()
        };
        let o = TrainOptions {
            capture_gradient: true,
            ..Default::default()
        };
        let report = train(&m, &[episode], &o).unwrap();
        let g = &report["gradientBatch"]["gradient"];
        // The critic is zero, so the value is zero and the actor weight is the reward (1).
        let width = m.context_width();
        for (key, r, c) in [
            ("encoder", 3, 5),
            ("encoder", 40, 100),
            ("encoder", 127, rich::ENCODER_INPUT - 1),
            ("encoder", 90, 18 + rich::GLOBAL + 5),
            ("unitEncoder", 0, 0),
            ("unitEncoder", 7, 40),
            ("unitEncoder", 31, rich::UNIT - 1),
            ("actor", 3, 70),
            ("actor", 3, width + 5),
            ("actor", 3, width + 30),
            ("actor", 3, width + 60),
            ("actor", 4, width + 75),
        ] {
            let eps = 1e-6;
            let shifted = |delta: f64| {
                let mut doc = m.document.clone();
                let v = doc[key][r][c].as_f64().unwrap();
                doc[key][r][c] = json!(v + delta);
                log_probability(&Learner::from_value(doc).unwrap(), &d)
            };
            let numeric = (shifted(eps) - shifted(-eps)) / (2. * eps);
            let analytic = g[key][r][c].as_f64().unwrap();
            assert!(
                (numeric - analytic).abs() < 1e-6 * (1. + numeric.abs()),
                "{key}[{r}][{c}]: numeric {numeric} analytic {analytic}"
            );
        }
        let next = Learner::from_value(report["model"].clone()).unwrap();
        assert_eq!(next.document["version"], 6);
        assert_eq!(next.document["richObservation"], 1);
        assert!(log_probability(&next, &d) > log_probability(&m, &d));
        // Two shards merge through the generic gradient sum.
        let mut sum = empty_gradient(&m).unwrap();
        add_gradient(&mut sum, g).unwrap();
        add_gradient(&mut sum, g).unwrap();
        let merged = apply_gradient(&m, &sum, 0.1, 1., false, false).unwrap();
        Learner::from_value(merged).unwrap();
    }

    /// A search that evaluated three of six options: the term's gradient is that of the target's
    /// log-likelihood under the policy renormalized over those three, so the rest are not pushed down.
    #[test]
    fn partial_search_target_gradient_matches_finite_differences() {
        let m = model();
        let mut d = decision();
        let target = vec![0.7, 0., 0., 0., 0.3, 0.];
        let evaluated = [0, 2, 4];
        d.search_target = Some(target.clone());
        d.search_values = Some(
            evaluated
                .iter()
                .map(|&index| SearchValue { index, n: 4, ..Default::default() })
                .collect(),
        );
        let gradient = |weight: f64| {
            let o = TrainOptions {
                capture_gradient: true,
                search_target_weight: weight,
                ..Default::default()
            };
            let episode = Episode {
                place: 1.,
                decisions: vec![d.clone()],
                ..Default::default()
            };
            train(&m, &[episode], &o).unwrap()["gradientBatch"]["gradient"].clone()
        };
        let (with, without) = (gradient(1.), gradient(0.));
        let likelihood = |m: &Learner| {
            let menu = m
                .menu(&d.state, &d.options, d.critic_input.as_deref().unwrap(), 1., 0., 9)
                .unwrap();
            let total: f64 = evaluated.iter().map(|&j| menu.rows[j].probability).sum();
            evaluated
                .iter()
                .map(|&j| target[j] * crate::js::log(menu.rows[j].probability / total))
                .sum::<f64>()
        };
        let width = m.context_width();
        for (key, r, c) in [
            ("encoder", 3, 5),
            ("encoder", 40, 100),
            ("unitEncoder", 7, 40),
            ("actor", 3, 70),
            ("actor", 3, width + 5),
            ("actor", 4, width + 75),
            ("actor", 0, 20),
            ("actor", 1, 20),
            ("actor", 4, 20),
        ] {
            let eps = 1e-6;
            let shifted = |delta: f64| {
                let mut doc = m.document.clone();
                let v = doc[key][r][c].as_f64().unwrap();
                doc[key][r][c] = json!(v + delta);
                likelihood(&Learner::from_value(doc).unwrap())
            };
            let numeric = (shifted(eps) - shifted(-eps)) / (2. * eps);
            let analytic = with[key][r][c].as_f64().unwrap() - without[key][r][c].as_f64().unwrap();
            assert!(
                (numeric - analytic).abs() < 1e-6 * (1. + numeric.abs()),
                "{key}[{r}][{c}]: numeric {numeric} analytic {analytic}"
            );
        }
        // A search that evaluated one option says nothing about the others: no gradient.
        d.search_target = Some(vec![1., 0., 0., 0., 0., 0.]);
        d.search_values = Some(vec![SearchValue { index: 0, n: 4, ..Default::default() }]);
        let o = TrainOptions { capture_gradient: true, search_target_weight: 1., ..Default::default() };
        let episode = Episode { place: 1., decisions: vec![d.clone()], ..Default::default() };
        let single = train(&m, &[episode], &o).unwrap()["gradientBatch"]["gradient"].clone();
        for row in [0, 3, 4] {
            for c in [20, width + 5] {
                let (a, b) = (single["actor"][row][c].as_f64().unwrap(), without["actor"][row][c].as_f64().unwrap());
                assert!((a - b).abs() < 1e-12, "actor[{row}][{c}]: {a} {b}");
            }
        }
    }
}

#[cfg(test)]
mod ppo_tests {
    use super::*;

    fn episode(m: &Learner, shift: f64) -> Episode {
        let options: Vec<_> = ["advance", "reroll", "xp"]
            .iter()
            .map(|k| ActionOption {
                kind: k.to_string(),
                ..Default::default()
            })
            .collect();
        let state: Vec<f64> = (0..18).map(|i| 0.1 * i as f64 - 0.5).collect();
        let p = m.search_priors(&state, &options, &[], 5).unwrap()[1];
        Episode {
            place: 2.,
            decisions: vec![Decision {
                state,
                options,
                chosen: 1,
                stage: Some(5),
                log_probability: Some(crate::js::log(p) + shift),
                value: Some(0.),
                ..Default::default()
            }],
            round_outcomes: vec![RoundOutcome {
                stage: 5,
                hp_lost: 20.,
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn ppo_epoch_at_the_behaviour_policy_is_the_policy_gradient() {
        let base = Learner::blank();
        let plain = TrainOptions {
            capture_gradient: true,
            ..Default::default()
        };
        let ppo = TrainOptions {
            ppo: true,
            ..plain.clone()
        };
        let a = train(&base, &[episode(&base, 0.)], &plain).unwrap();
        let b = train(&base, &[episode(&base, 0.)], &ppo).unwrap();
        assert_eq!(a["gradientBatch"], b["gradientBatch"]);
        assert!(a.get("klSum").is_none());
        assert!(b["klSum"].as_f64().unwrap().abs() < 1e-12);
        assert_eq!(b["clipped"], 0);
        // The behaviour policy was much less likely to choose this: the ratio is clipped and the
        // positive advantage no longer moves the actor.
        let c = train(&base, &[episode(&base, -1.)], &ppo).unwrap();
        assert_eq!(c["clipped"], 1);
        assert!(c["klSum"].as_f64().unwrap() > 0.5);
        let actor = &c["gradientBatch"]["gradient"]["actor"];
        assert!(
            actor
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|r| r.as_array().unwrap())
                .all(|v| v.as_f64() == Some(0.))
        );
    }

    #[test]
    fn hp_reward_lowers_the_return_before_the_lost_round() {
        let base = Learner::blank();
        let e = episode(&base, 0.);
        assert_eq!(targets(&e, &TrainOptions::default()).unwrap(), vec![reward(&e)]);
        for decision_trace in [1., 0.9] {
            let o = TrainOptions {
                hp_reward: 1.,
                decision_trace,
                ..Default::default()
            };
            assert!((targets(&e, &o).unwrap()[0] - (reward(&e) - 0.2)).abs() < 1e-12);
        }
    }
}
