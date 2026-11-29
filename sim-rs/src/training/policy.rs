use super::*;
#[derive(Clone, Debug)]
pub struct Decode {
    pub record: bool,
    pub best_within_kind: bool,
    pub train_ranked_targets: bool,
    pub target_temperature: f64,
    pub kind_temperature: f64,
    pub greedy_target_mix: f64,
}
impl Default for Decode {
    fn default() -> Self {
        Self {
            record: false,
            best_within_kind: false,
            train_ranked_targets: false,
            target_temperature: 1.,
            kind_temperature: 1.,
            greedy_target_mix: 0.,
        }
    }
}
pub(super) fn dot(x: &[f64], y: &[f64]) -> f64 {
    x.iter().zip(y).fold(0., |s, (a, b)| s + a * b)
}
fn with_padded_tail(prefix: &[f64], extra: &[f64], n: usize) -> Vec<f64> {
    let mut output = Vec::with_capacity(prefix.len() + n);
    output.extend_from_slice(prefix);
    output.extend_from_slice(&extra[..extra.len().min(n)]);
    output.resize(prefix.len() + n, 0.);
    output
}
#[derive(Clone)]
pub(super) struct Row {
    pub kind: usize,
    pub joint: Vec<f64>,
    pub logit: f64,
    pub probability: f64,
    pub kind_mass: f64,
    pub conditional: f64,
    pub original: f64,
    pub sampling_fraction: f64,
}
/// Which option rows keep their joint (context and option) features.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum JointRows {
    /// Rollout selection: only steering rows, whose joint features drive the steering head.
    Steering,
    /// Every row (gradients and search steering).
    All,
    /// Rows of one kind (and steering rows): a gradient whose other rows carry zero weight.
    Kind(usize),
}
#[derive(Clone)]
pub(super) struct Menu {
    pub raw_kind_logits: [f64; 16],
    pub capture: Option<Capture>,
    pub input: Vec<f64>,
    pub context: Vec<f64>,
    pub value_features: Vec<f64>,
    pub evidence: Vec<Vec<f64>>,
    pub kinds: Vec<usize>,
    pub rows: Vec<Row>,
}
impl Learner {
    fn input(&self, state: &[f64], extra: &[f64]) -> Result<Vec<f64>, String> {
        if state.len() != 18 {
            return Err("expected 18 state features".into());
        }
        if let Some(units) = &self.unit_encoder {
            return rich::input(units, state, extra);
        }
        Ok(with_padded_tail(state, extra, self.encoder[0].len() - 18))
    }
    fn context(&self, state: &[f64], input: &[f64]) -> Vec<f64> {
        let mut c = Vec::with_capacity(state.len() + self.encoder.len());
        c.extend_from_slice(state);
        c.extend(self.encoder.iter().map(|r| crate::js::tanh(dot(input, r))));
        c
    }
    fn critic_features(&self, context: &[f64], extra: &[f64]) -> Vec<f64> {
        with_padded_tail(context, extra, self.critic.len() - self.context_width())
    }
    pub fn placement_features(&self, state: &[f64], extra: &[f64]) -> Result<Vec<f64>, String> {
        let c = self.context(state, &self.input(state, extra)?);
        Ok(self.critic_features(&c, extra))
    }
    pub fn placement_estimate(&self, state: &[f64], extra: &[f64]) -> Result<f64, String> {
        Ok(4.5 - 3.5 * crate::js::tanh(dot(&self.placement_features(state, extra)?, &self.critic)))
    }
    pub(super) fn menu(
        &self,
        state: &[f64],
        options: &[ActionOption],
        extra: &[f64],
        temperature: f64,
        mix: f64,
        stage: u32,
    ) -> Result<Menu, String> {
        self.build_menu(state, options, extra, temperature, mix, stage, JointRows::All, None)
    }

    pub(super) fn build_menu(
        &self,
        state: &[f64],
        options: &[ActionOption],
        extra: &[f64],
        temperature: f64,
        mix: f64,
        stage: u32,
        joint_rows: JointRows,
        previous: Option<&Menu>,
    ) -> Result<Menu, String> {
        if options.is_empty()
            || !temperature.is_finite()
            || temperature <= 0.
            || !(0. ..=1.).contains(&mix)
        {
            return Err("invalid policy distribution".into());
        }
        let input = self.input(state, extra)?;
        // Consecutive carousel decisions often share the entire encoder input.
        // Compare bit patterns so signed zeros retain their original semantics.
        let context = match previous {
            Some(menu) if menu.input.len() == input.len() && menu.input.iter().zip(&input)
                .all(|(a, b)| a.to_bits() == b.to_bits()) => menu.context.clone(),
            _ => self.context(state, &input),
        };
        let value_features = self.critic_features(&context, extra);
        let mut kinds = vec![];
        let mut counts = [0usize; 16];
        let mut logits = [0.; 16];
        let mut biases = [0.; 16];
        let mut targets = Vec::with_capacity(options.len());
        for o in options {
            let k = KINDS
                .iter()
                .position(|s| *s == o.kind)
                .ok_or("unknown action kind")?;
            if counts[k] == 0 {
                kinds.push(k)
            }
            counts[k] += 1;
            targets.push(k);
            if let Some(v) = o.kind_bias {
                biases[k] = v
            }
        }
        let mut evidence = Vec::new();
        if self.kind_options.is_some() {
            evidence.resize_with(16, Vec::new);
            for &k in &kinds {
                let mut f = vec![(crate::js::log1p(counts[k] as f64) / 6.).clamp(-1., 1.)];
                f.extend([-1.; 24]);
                f.extend([1.; 24]);
                evidence[k] = f;
            }
            for (o, &k) in options.iter().zip(&targets) {
                for i in 0..24 {
                    let v = o.details.get(i).copied().unwrap_or(0.).clamp(-1., 1.);
                    evidence[k][1 + i] = evidence[k][1 + i].max(v);
                    evidence[k][25 + i] = evidence[k][25 + i].min(v);
                }
            }
        }
        let observed_stage = crate::js::round(state[1] * 35.) as u32;
        for &k in &kinds {
            let prior = self
                .preparation_action_prior
                .as_ref()
                .filter(|_| state[16] == 0.)
                .map_or(0., |p| {
                    dot(&input, &p.weights[k]) - dot(&context, &p.reference[k])
                });
            let fight = self
                .fight_action_prior
                .as_ref()
                .filter(|_| state[16] == -1.)
                .map_or(0., |p| p[k]);
            if state[16] == 1.
                && observed_stage == 20
                && options
                    .iter()
                    .any(|o| o.kind == KINDS[k] && o.stage20_town_economy.is_some())
            {
                biases[k] += self.stage20_paid_bias.unwrap_or(0.)
            }
            logits[k] = dot(&context, &self.actor[k])
                + prior
                + self
                    .kind_options
                    .as_ref()
                    .map_or(0., |m| dot(&evidence[k], &m[k]))
                + fight
                - if self.factorized_actions {
                    0.
                } else {
                    crate::js::log(counts[k] as f64)
                }
                + biases[k];
        }
        let mut rows = Vec::with_capacity(options.len());
        let width = self.context_width();
        for (o, &k) in options.iter().zip(&targets) {
            let a = &self.actor[k];
            // Rollout selection only reads joint features for steering. Training reads every row.
            let keep_joint = k == 15
                || match joint_rows {
                    JointRows::All => true,
                    JointRows::Kind(j) => k == j,
                    JointRows::Steering => false,
                };
            let mut joint = Vec::new();
            if keep_joint {
                let extra_len = a.len().saturating_sub(width);
                joint.reserve_exact(context.len() + extra_len);
                joint.extend_from_slice(&context);
            }
            let mut l = logits[k] + o.bias.unwrap_or(0.);
            for (features, n, offset) in [(&o.details, 24, width), (&o.entities, 16, width + 48)] {
                if a.len() <= offset {
                    continue;
                }
                let start = joint.len();
                if keep_joint {
                    joint.resize(start + 2 * n, 0.);
                }
                for (i, feature) in features.iter().take(n).enumerate() {
                    let v = feature.clamp(-1., 1.);
                    let product = v * context[18 + i];
                    l += v * a[offset + i];
                    l += product * a[offset + n + i];
                    if keep_joint {
                        joint[start + i] = v;
                        joint[start + n + i] = product;
                    }
                }
            }
            let mut token_score = 0.;
            for &t in &o.tokens {
                token_score += self.identity[k].get(t).ok_or("invalid token")?;
            }
            l += token_score / o.tokens.len().max(1) as f64;
            if let (Some(head), Some(i)) = (&self.move_intents, o.move_intent) {
                l += dot(&context, head.get(i).ok_or("invalid move intent")?)
            }
            if let (Some(m), Some(f), Some(head)) = (
                &self.late_board_effects,
                &o.late_board_effects,
                [5, 14, 7, 8].iter().position(|&j| j == k),
            ) {
                if f.len() != 6 {
                    return Err("invalid late effects".into());
                }
                for i in 0..6 {
                    l += f[i] * (m[head][i] + context[18 + i] * m[head][6 + i]);
                }
            }
            if let (Some(m), Some(f), Some(head)) = (
                &self.move_visit_readout,
                &o.move_visit,
                [5, 14].iter().position(|&j| j == k),
            ) {
                if state[16] == 0. {
                    if f.len() != 11 || f.iter().any(|v| !(0. ..=1.).contains(v)) {
                        return Err("invalid move visit".into());
                    }
                    l += dot(f, &m[head]);
                }
            }
            rows.push(Row {
                kind: k,
                joint,
                logit: l,
                probability: 0.,
                kind_mass: 0.,
                conditional: 0.,
                original: 0.,
                sampling_fraction: 1.,
            });
        }
        let raw_kind_logits = logits;
        let capture = if let Some(pack) = self
            .residual
            .as_ref()
            .filter(|_| options.len() > 1 && state[16] == 0. && (1..=26).contains(&stage))
        {
            let reference = pack.reference.menu(state, options, extra, 1., 0., stage)?;
            Some(pack.score(
                state,
                extra,
                stage,
                options,
                &reference,
                &mut rows,
                &mut logits,
            ))
        } else {
            None
        };
        if let Some(m) = self.stage20_town_economy.as_ref().filter(|_| {
            state[16] == 1.
                && (self.town_economy_from_stage.unwrap_or(20)
                    ..=self.town_economy_through_stage.unwrap_or(20))
                    .contains(&observed_stage)
        }) {
            for (i, k) in [3, 1, 2].into_iter().enumerate() {
                if let Some(f) = options
                    .iter()
                    .filter(|o| o.kind == KINDS[k])
                    .find_map(|o| o.stage20_town_economy.as_ref())
                {
                    if f.len() != 10 {
                        return Err("invalid economy features".into());
                    }
                    logits[k] += dot(f, &m[i]);
                }
            }
        }
        if let Some(m) = self
            .early_market
            .as_ref()
            .filter(|_| state[16] == -1. && (4..=8).contains(&observed_stage))
        {
            for k in [3, 11] {
                let mut data = vec![];
                for (r, o) in rows.iter_mut().zip(options) {
                    if r.kind == k
                        && let Some(f) = &o.early_market
                    {
                        if f.len() != 12 {
                            return Err("invalid market features".into());
                        }
                        r.logit += dot(f, &m[KINDS[k]].target);
                        data.push(f);
                    }
                }
                if !data.is_empty() {
                    let max =
                        |i: usize| data.iter().map(|f| f[i]).fold(f64::NEG_INFINITY, f64::max);
                    let avg = |i: usize| data.iter().map(|f| f[i]).sum::<f64>() / data.len() as f64;
                    logits[k] += dot(
                        &[
                            max(0),
                            max(1),
                            max(2),
                            avg(4),
                            avg(5),
                            avg(7),
                            avg(9),
                            max(10),
                            data[0][11],
                        ],
                        &m[KINDS[k]].kind,
                    );
                }
            }
        }
        if !self.document["unitImitation"].is_null() {
            for &k in &kinds {
                logits[k] += options[targets.iter().position(|&i| i == k).unwrap()]
                    .imitation_kind
                    .unwrap_or(0.)
            }
            for (r, o) in rows.iter_mut().zip(options) {
                r.logit += o.imitation_target.unwrap_or(0.)
            }
        }
        let mut mass = [0.; 16];
        if self.factorized_actions {
            let peak = kinds
                .iter()
                .map(|&k| logits[k])
                .fold(f64::NEG_INFINITY, f64::max);
            let mut total = 0.;
            for &k in &kinds {
                mass[k] = crate::js::exp(logits[k] - peak);
                total += mass[k]
            }
            for &k in &kinds {
                mass[k] /= total
            }
        } else {
            let peak = rows
                .iter()
                .map(|r| r.logit)
                .fold(f64::NEG_INFINITY, f64::max);
            let mut total = 0.;
            for r in &mut rows {
                r.original = crate::js::exp(r.logit - peak);
                total += r.original
            }
            for r in &mut rows {
                r.original /= total;
                mass[r.kind] += r.original;
            }
        }
        let mut peaks = [f64::NEG_INFINITY; 16];
        let mut best = [0; 16];
        let mut totals = [0.; 16];
        for (i, r) in rows.iter().enumerate() {
            if r.logit > peaks[r.kind] {
                peaks[r.kind] = r.logit;
                best[r.kind] = i
            }
        }
        for r in &mut rows {
            r.conditional = crate::js::exp((r.logit - peaks[r.kind]) / temperature);
            totals[r.kind] += r.conditional;
        }
        for (i, r) in rows.iter_mut().enumerate() {
            r.conditional /= totals[r.kind];
            r.kind_mass = mass[r.kind];
            let sampled = (1. - mix) * r.conditional;
            let p = sampled + if best[r.kind] == i { mix } else { 0. };
            r.probability = if !self.factorized_actions && temperature == 1. && mix == 0. {
                r.original
            } else {
                p * r.kind_mass
            };
            if mix != 0. {
                r.sampling_fraction = if p > 0. { sampled / p } else { 0. }
            }
            if !r.probability.is_finite() {
                return Err("non-finite action probability".into());
            }
        }
        Ok(Menu {
            raw_kind_logits,
            capture,
            input,
            context,
            value_features,
            evidence,
            kinds,
            rows,
        })
    }
    /// Writes to `out` the joint features `build_menu` gives option `o` in a row of kind `k`
    /// (bit for bit), for rows whose menu left them out.
    pub(super) fn joint_into(&self, out: &mut Vec<f64>, context: &[f64], o: &ActionOption, k: usize) {
        let a = &self.actor[k];
        let width = self.context_width();
        out.clear();
        out.extend_from_slice(context);
        for (features, n, offset) in [(&o.details, 24, width), (&o.entities, 16, width + 48)] {
            if a.len() <= offset {
                continue;
            }
            let start = out.len();
            out.resize(start + 2 * n, 0.);
            for (i, feature) in features.iter().take(n).enumerate() {
                let v = feature.clamp(-1., 1.);
                out[start + i] = v;
                out[start + n + i] = v * context[18 + i];
            }
        }
    }
    /// The menu the rollout scored for `d` (joint features only on steering rows), when `d` was
    /// sampled from this very learner instance with the inputs `build_menu` would now get.
    pub(super) fn rollout_menu(&self, d: &Decision) -> Option<std::sync::Arc<Menu>> {
        d.rollout_menu
            .as_ref()
            .filter(|c| c.learner == self.instance.0)
            .map(|c| c.menu.clone())
    }
    pub fn search_priors(
        &self,
        state: &[f64],
        options: &[ActionOption],
        extra: &[f64],
        stage: u32,
    ) -> Result<Vec<f64>, String> {
        Ok(self
            .menu(state, options, extra, 1., 0., stage)?
            .rows
            .iter()
            .map(|r| r.probability)
            .collect())
    }
    pub fn search_steering(
        &self,
        state: &[f64],
        options: &[ActionOption],
        extra: &[f64],
        index: usize,
    ) -> Result<[f64; 2], String> {
        let m = self.menu(state, options, extra, 1., 0., 0)?;
        let row = m.rows.get(index).ok_or("invalid search steering action")?;
        Ok([
            dot(&row.joint, &self.steering[0]),
            dot(&row.joint, &self.steering[1]),
        ])
    }
    pub fn choose(
        &self,
        state: &[f64],
        options: &[ActionOption],
        extra: &[f64],
        stage: u32,
        decode: &Decode,
        random: Option<&mut dyn FnMut() -> f64>,
    ) -> Result<(usize, Option<[f64; 2]>, Option<Decision>), String> {
        self.choose_menu(state, options, extra, stage, decode, random, true)
    }
    /// [`Learner::choose`]; with `copy_options` false a recorded decision leaves `options` empty
    /// for the caller to move the menu in.
    pub fn choose_menu(
        &self,
        state: &[f64],
        options: &[ActionOption],
        extra: &[f64],
        stage: u32,
        decode: &Decode,
        mut random: Option<&mut dyn FnMut() -> f64>,
        copy_options: bool,
    ) -> Result<(usize, Option<[f64; 2]>, Option<Decision>), String> {
        if options.len() == 1 && options[0].kind != "steer" {
            return Ok((0, None, None));
        }
        if (decode.best_within_kind || decode.kind_temperature != 1.) && decode.record {
            return Err("evaluation-only decoder".into());
        }
        if decode.train_ranked_targets
            && (!decode.record
                || random.is_none()
                || !self.factorized_actions
                || decode.target_temperature != 1.
                || decode.greedy_target_mix != 0.)
        {
            return Err("invalid ranked training decoder".into());
        }
        let m = self.build_menu(
            state,
            options,
            extra,
            decode.target_temperature,
            decode.greedy_target_mix,
            stage,
            JointRows::Steering,
            None,
        )?;
        let mut probabilities: Vec<_> = m.rows.iter().map(|r| r.probability).collect();
        if decode.kind_temperature != 1. {
            let mut masses = [0.; 16];
            for r in &m.rows {
                masses[r.kind] += r.probability
            }
            let tempered = masses.map(|v| crate::js::pow(v, 1. / decode.kind_temperature));
            let total = tempered.iter().sum::<f64>();
            for (p, r) in probabilities.iter_mut().zip(&m.rows) {
                *p = if masses[r.kind] > 0. {
                    *p / masses[r.kind] * tempered[r.kind] / total
                } else {
                    0.
                }
            }
        }
        let mut chosen = 0;
        if let Some(rand) = random.as_mut() {
            let mut pick = rand();
            chosen = probabilities.len() - 1;
            for (i, p) in probabilities.iter().enumerate() {
                pick -= p;
                if pick < 0. {
                    chosen = i;
                    break;
                }
            }
        } else {
            for i in 1..probabilities.len() {
                if probabilities[i] > probabilities[chosen] {
                    chosen = i
                }
            }
        }
        if decode.best_within_kind || decode.train_ranked_targets {
            for (i, r) in m.rows.iter().enumerate() {
                if r.kind == m.rows[chosen].kind && r.probability > m.rows[chosen].probability {
                    chosen = i
                }
            }
        }
        let row = &m.rows[chosen];
        let mut log = crate::js::log(
            (if decode.train_ranked_targets {
                row.kind_mass
            } else {
                row.probability
            })
            .max(f64::from_bits(1)),
        );
        let steering = if row.kind == 15 {
            let mean = [
                dot(&row.joint, &self.steering[0]),
                dot(&row.joint, &self.steering[1]),
            ];
            let mut sample = mean;
            if let Some(rand) = random {
                let radius = (-2. * crate::js::log(rand().max(f64::EPSILON))).sqrt();
                let a = 2. * std::f64::consts::PI * rand();
                sample[0] += radius * crate::js::cos(a);
                sample[1] += radius * crate::js::sin(a);
            }
            for i in 0..2 {
                log -= (sample[i] - mean[i]).powi(2) / 2.;
            }
            Some(sample)
        } else {
            None
        };
        let value = crate::js::tanh(dot(&m.value_features, &self.critic));
        // Ranked-target training scores the menu with a greedy mix the rollout did not use.
        let rollout_menu = (decode.record && !decode.train_ranked_targets).then(|| RolloutMenu {
            menu: std::sync::Arc::new(m),
            learner: self.instance.0,
        });
        let decision = decode.record.then(|| Decision {
            rollout_menu,
            state: state.to_vec(),
            options: if copy_options { options.to_vec() } else { Vec::new() },
            chosen,
            steering,
            stage: Some(stage),
            critic_input: (!extra.is_empty()).then(|| extra.into()),
            value: Some(value),
            log_probability: Some(log),
            target_temperature: (decode.target_temperature != 1.)
                .then_some(decode.target_temperature),
            greedy_target_mix: if decode.train_ranked_targets {
                Some(1.)
            } else {
                (decode.greedy_target_mix != 0.).then_some(decode.greedy_target_mix)
            },
            ..Default::default()
        });
        Ok((chosen, steering, decision))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_move_menus_saturate_native_kind_evidence() {
        let mut model = Learner::blank();
        let mut weights = vec![vec![0.; 49]; KINDS.len()];
        let kind = KINDS.iter().position(|&name| name == "move").unwrap();
        weights[kind][0] = 1.;
        model.kind_options = Some(weights);
        model.factorized_actions = true;
        let moves = vec![
            ActionOption {
                kind: "move".into(),
                ..Default::default()
            };
            403
        ];
        for (count, expected) in [(402, crate::js::log1p(402.) / 6.), (403, 1.)] {
            let scores = model
                .menu(&[0.; 18], &moves[..count], &[], 1., 0., 16)
                .unwrap();
            assert_eq!(scores.raw_kind_logits[kind], expected);
        }
    }
}
