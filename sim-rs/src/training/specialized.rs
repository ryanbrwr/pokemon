//! Scoped gradients and rollout KL backtracking, from reinforcement.ts.
use super::*;
pub(super) fn validate(m: &Learner, e: &[Episode], o: &TrainOptions) -> Result<(), String> {
    if o.epochs == 0
        || o.capture_gradient && (o.epochs != 1 || o.target_kl != 0.)
        || o.balance_preparation_states && !o.balance_phases
    {
        return Err("invalid synchronized training options".into());
    }
    let frozen = e.iter().any(|ep| ep.frozen_opponent_score.is_some());
    let craft = e.iter().any(|ep| ep.craft_opponent_score.is_some());
    if o.scoped_readout_gradients
        && (m.document.get("optionReadout").is_none()
            || !m.factorized_actions
            || m.move_visit_readout.is_some()
            || !o.capture_gradient && o.target_kl == 0.
            || o.epochs != 1
            || o.decision_trace != 1.
            || o.trace != 1. && (!o.terminal_critic || o.round_feedback != 0. || craft)
            || o.early_market_only
            || o.stage20_town_economy_only
            || frozen)
    {
        return Err("incompatible scoped readout gradients".into());
    }
    if o.advantage_exponential
        && (o.epochs != 1
            || o.target_kl != 0.
            || o.trace != 1.
            || o.decision_trace != 1.
            || o.round_feedback != 0.
            || o.early_terminal_through != 0
            || frozen)
    {
        return Err("invalid exponential advantage options".into());
    }
    if o.early_market_only || o.stage20_town_economy_only {
        if o.epochs != 1
            || o.trace != 1.
            || o.decision_trace != 1.
            || o.target_kl != 0.
            || o.round_feedback != 0.
            || o.early_terminal_through != 0
            || o.terminal_critic
            || o.stop_critic_encoder
            || o.advantage_exponential
            || o.balance_preparation_states
            || o.early_market_only
                && (m.early_market.is_none() || o.stage20_town_economy_only || frozen)
            || o.stage20_town_economy_only && m.stage20_town_economy.is_none()
        {
            return Err("invalid head-only optimizer".into());
        }
    }
    Ok(())
}
fn add(row: &mut Value, signal: f64, f: &[f64]) {
    for (x, y) in row.as_array_mut().unwrap().iter_mut().zip(f) {
        *x = json!(x.as_f64().unwrap() + signal * y)
    }
}
pub(super) fn head_only(
    m: &Learner,
    episodes: &[Episode],
    o: &TrainOptions,
) -> Result<Value, String> {
    let market = o.early_market_only;
    let mut gradient = empty_gradient(m)?;
    let mut weight = 0usize;
    let mut decisions = 0usize;
    let mut reward_sum = 0.;
    for ep in episodes {
        let placement = (4.5 - ep.place as f64) / 3.5;
        let reward = if market {
            placement
        } else {
            ep.frozen_opponent_score.map_or(placement, |s| 2. * s - 1.)
        };
        reward_sum += reward;
        let eligible: Vec<_> = ep
            .decisions
            .iter()
            .filter(|d| {
                d.stage.is_some_and(|s| {
                    if market {
                        (4..=8).contains(&s)
                            && d.state.get(16) == Some(&-1.)
                            && d.options.iter().any(|x| x.early_market.is_some())
                    } else {
                        (m.town_economy_from_stage.unwrap_or(20)
                            ..=m.town_economy_through_stage.unwrap_or(20))
                            .contains(&s)
                            && d.state.get(16) == Some(&1.)
                            && d.options.iter().any(|x| x.stage20_town_economy.is_some())
                    }
                })
            })
            .collect();
        if eligible.is_empty() {
            continue;
        }
        weight += 1;
        let n = eligible.len();
        decisions += n;
        for d in eligible {
            let temp = if market {
                d.target_temperature.unwrap_or(1.)
            } else {
                1.
            };
            let mix = if market {
                d.greedy_target_mix.unwrap_or(0.)
            } else {
                0.
            };
            if market
                && (d.actor_target.is_some() || !(0. ..1.).contains(&mix) || mix > 0. && temp != 1.)
            {
                return Err("early market requires stochastic targets".into());
            }
            let menu = m.menu(
                &d.state,
                &d.options,
                d.critic_input.as_deref().unwrap_or_default(),
                temp,
                mix,
                d.stage.unwrap(),
            )?;
            let selected = menu.rows.get(d.chosen).ok_or("invalid chosen action")?;
            if market {
                let credit =
                    (reward - crate::js::tanh(dot(&menu.value_features, &m.critic))) / n as f64;
                for k in [3, 11] {
                    let data: Vec<_> = d
                        .options
                        .iter()
                        .filter(|o| o.kind == KINDS[k])
                        .filter_map(|o| o.early_market.as_ref())
                        .collect();
                    if data.is_empty() {
                        continue;
                    }
                    let max =
                        |i: usize| data.iter().map(|f| f[i]).fold(f64::NEG_INFINITY, f64::max);
                    let avg = |i: usize| data.iter().map(|f| f[i]).sum::<f64>() / data.len() as f64;
                    let features = [
                        max(0),
                        max(1),
                        max(2),
                        avg(4),
                        avg(5),
                        avg(7),
                        avg(9),
                        max(10),
                        data[0][11],
                    ];
                    let member = menu.rows.iter().find(|r| r.kind == k).unwrap();
                    add(
                        &mut gradient["earlyMarket"][KINDS[k]]["kind"],
                        credit * (f64::from(k == selected.kind) - member.kind_mass),
                        &features,
                    );
                }
                if [3, 11].contains(&selected.kind) {
                    let target = credit * selected.sampling_fraction / temp;
                    for (j, (row, opt)) in menu.rows.iter().zip(&d.options).enumerate() {
                        if row.kind == selected.kind
                            && let Some(f) = &opt.early_market
                        {
                            add(
                                &mut gradient["earlyMarket"][KINDS[row.kind]]["target"],
                                target * (f64::from(j == d.chosen) - row.conditional),
                                f,
                            )
                        }
                    }
                }
            } else {
                for (i, k) in [3, 1, 2].into_iter().enumerate() {
                    if let Some((j, f)) = d
                        .options
                        .iter()
                        .enumerate()
                        .filter(|(_, x)| x.kind == KINDS[k])
                        .find_map(|(i, o)| o.stage20_town_economy.as_ref().map(|x| (i, x)))
                    {
                        let error = f64::from(selected.kind == k) - menu.rows[j].kind_mass;
                        let scale = reward / n as f64;
                        for (x, y) in gradient["stage20TownEconomy"][i]
                            .as_array_mut()
                            .unwrap()
                            .iter_mut()
                            .zip(f)
                        {
                            *x = json!(x.as_f64().unwrap() + error * y * scale);
                        }
                    }
                }
            }
        }
    }
    let model = apply_gradient(
        m,
        &gradient,
        o.rate / weight.max(1) as f64,
        1.,
        !market,
        market,
    )?;
    let mut report = json!({"model":model});
    if o.capture_gradient {
        report["gradientBatch"] = json!({"gradient":gradient,"weight":weight});
    }
    for (k, v) in [
        ("decisions", json!(decisions)),
        ("effectiveDecisions", json!(weight)),
        ("episodes", json!(episodes.len())),
        (
            "meanReward",
            json!(reward_sum / episodes.len().max(1) as f64),
        ),
        ("baselineLoss", json!(0)),
        ("clipFraction", json!(0)),
    ] {
        report[k] = v;
    }
    Ok(report)
}
struct Sample<'a> {
    d: &'a Decision,
    p: Vec<f64>,
    steering: Vec<Option<[f64; 2]>>,
}
fn scored(m: &Learner, d: &Decision) -> Result<Menu, String> {
    m.menu(
        &d.state,
        &d.options,
        d.critic_input.as_deref().unwrap_or_default(),
        d.target_temperature.unwrap_or(1.),
        d.greedy_target_mix.unwrap_or(0.),
        d.stage.unwrap_or_else(|| {
            crate::js::round(d.state.get(1).copied().unwrap_or(0.) * 35.) as u32
        }),
    )
}
pub struct Samples<'a>(Vec<Sample<'a>>);
impl<'a> Samples<'a> {
    pub fn from_decisions(m: &Learner, ds: &[&'a Decision]) -> Result<Self, String> {
        let count = ds.len().min(512);
        let mut samples = vec![];
        for i in 0..count {
            let d = ds[((2 * i + 1) * ds.len()) / (2 * count)];
            let menu = scored(m, d)?;
            let steering = menu
                .rows
                .iter()
                .map(|r| {
                    (r.kind == 15)
                        .then(|| [dot(&r.joint, &m.steering[0]), dot(&r.joint, &m.steering[1])])
                })
                .collect();
            samples.push(Sample {
                d,
                steering,
                p: menu.rows.iter().map(|r| r.probability).collect(),
            });
        }
        Ok(Self(samples))
    }
    pub fn divergence(&self, m: &Learner) -> Result<f64, String> {
        if self.0.is_empty() {
            return Err("no policy menus for divergence".into());
        }
        let mut div = 0.;
        for s in &self.0 {
            let menu = scored(m, s.d)?;
            for (i, row) in menu.rows.iter().enumerate() {
                if s.p[i] == 0. {
                    continue;
                }
                let mut cond = 0.;
                if let Some(old) = s.steering[i] {
                    for axis in 0..2 {
                        cond += (old[axis] - dot(&row.joint, &m.steering[axis])).powi(2);
                    }
                    cond /= 2.;
                }
                div += s.p[i]
                    * (crate::js::log(s.p[i] / row.probability.max(f64::from_bits(1))) + cond);
            }
        }
        Ok((div / self.0.len() as f64).max(0.))
    }
    pub(super) fn update(
        &self,
        m: &Learner,
        g: &Value,
        step: f64,
        kl: f64,
        scoped: bool,
    ) -> Result<(Value, f64, f64), String> {
        let mut scale: f64 = if scoped { 1048576. } else { 32. };
        while scale >= 1. / 32. {
            let mut next = apply_gradient(m, g, step * scale.min(1.), scale.max(1.), false, false)?;
            if scoped {
                let mut frozen = m.document.clone();
                frozen["optionReadout"] = next["optionReadout"].take();
                next = frozen;
            }
            let v = self.divergence(&Learner::from_value(next.clone())?)?;
            if v <= kl {
                return Ok((next, v, scale));
            }
            scale /= 2.;
        }
        Ok((m.document.clone(), self.divergence(m)?, 0.))
    }
}
