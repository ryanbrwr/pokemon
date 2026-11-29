//! Native learner, rollout records and synchronized gradient updates.
pub mod binary;
mod optimizer;
mod policy;
mod residual;
pub use optimizer::*;
pub use policy::*;
use residual::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

pub const KINDS: [&str; 16] = [
    "advance", "reroll", "xp", "buy", "sell", "move", "choice", "equip", "combine", "town", "lock",
    "remove", "berry", "catch", "switch", "steer",
];
pub(crate) type Matrix = Vec<Vec<f64>>;

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ActionOption {
    pub kind: String,
    pub bias: Option<f64>,
    pub kind_bias: Option<f64>,
    pub details: Vec<f64>,
    pub tokens: Vec<usize>,
    pub entities: Vec<f64>,
    pub move_intent: Option<usize>,
    pub late_board_effects: Option<Vec<f64>>,
    pub move_visit: Option<Vec<f64>>,
    pub stage20_town_economy: Option<Vec<f64>>,
    pub early_market: Option<Vec<f64>>,
    pub imitation_kind: Option<f64>,
    pub imitation_target: Option<f64>,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Decision {
    pub state: Vec<f64>,
    pub options: Vec<ActionOption>,
    pub chosen: usize,
    pub actor_weight: Option<f64>,
    pub actor_target: Option<Vec<f64>>,
    /// Scales a supervised decision's whole weight (behaviour cloning per-kind weights); unset is 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_weight: Option<f64>,
    pub strategy: Option<i32>,
    pub draft: Option<String>,
    pub steering: Option<[f64; 2]>,
    pub log_probability: Option<f64>,
    pub value: Option<f64>,
    pub stage: Option<u32>,
    pub target_temperature: Option<f64>,
    pub greedy_target_mix: Option<f64>,
    pub critic_input: Option<std::sync::Arc<[f64]>>,
    pub preparation_state: Option<u64>,
    /// Simulator search target over this menu (worker/expert.rs); absent unless searched.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_target: Option<Vec<f64>>,
    /// Craft v10's choice at this state, as an index in this menu (control.rs craft_choice); absent
    /// unless the trainer labels states for `craftLabelWeight`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub craft_target: Option<usize>,
    /// Playout value estimate of every searched option (critic and soft-target material).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_values: Option<Vec<SearchValue>>,
    /// Horizon of those playouts in fights; 0 means played to the end and scored as placement
    /// credit on the critic's scale, (4.5 - place) / 3.5.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_horizon: Option<u32>,
    /// The menu the rollout scored, reused by the first gradient epoch (never serialized).
    #[serde(skip)]
    pub rollout_menu: Option<RolloutMenu>,
}
/// A rollout's scored menu and the learner instance that scored it. The gradient reuses it only
/// for that instance, before any update, where `build_menu` would recompute the same values.
#[derive(Clone)]
pub struct RolloutMenu {
    menu: std::sync::Arc<Menu>,
    learner: u64,
}
/// Identifies one in-memory learner. Learners are not modified in place once they play; a
/// clone (which may then be updated) is a different instance.
#[derive(Debug)]
struct Instance(u64);
impl Default for Instance {
    fn default() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Instance(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }
}
impl Clone for Instance {
    fn clone(&self) -> Self {
        Self::default()
    }
}
impl std::fmt::Debug for RolloutMenu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RolloutMenu")
    }
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SearchValue {
    /// Option index in this decision's menu.
    pub index: usize,
    pub mean: f64,
    pub sd: f64,
    pub n: usize,
}
/// One seat's outcome of one fight round (dense auxiliary target, `--rl-round-outcomes`).
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RoundOutcome {
    pub stage: u32,
    /// 1 win, -1 defeat, 0 draw or no fight recorded.
    pub result: f64,
    pub hp_lost: f64,
    pub life: f64,
    pub gold: f64,
    pub level: f64,
    /// Opponent id from the battle history ("pve" for neutral rounds).
    pub opponent: String,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Episode {
    pub place: f64,
    pub frozen_opponent_score: Option<f64>,
    pub craft_opponent_score: Option<f64>,
    pub decisions: Vec<Decision>,
    pub actor_start_stage: Option<u32>,
    pub rounds: Vec<(u32, f64)>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub round_outcomes: Vec<RoundOutcome>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Prior {
    weights: Matrix,
    reference: Matrix,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Learner {
    #[serde(skip)]
    pub document: Value,
    #[serde(skip)]
    instance: Instance,
    #[serde(skip)]
    residual: Option<std::sync::Arc<Residual>>,
    encoder: Matrix,
    actor: Matrix,
    critic: Vec<f64>,
    identity: Matrix,
    steering: Matrix,
    #[serde(default)]
    pub factorized_actions: bool,
    kind_options: Option<Matrix>,
    move_intents: Option<Matrix>,
    late_board_effects: Option<Matrix>,
    move_visit_readout: Option<Matrix>,
    fight_action_prior: Option<Vec<f64>>,
    preparation_action_prior: Option<Prior>,
    stage20_paid_bias: Option<f64>,
    stage20_town_economy: Option<Matrix>,
    town_economy_from_stage: Option<u32>,
    town_economy_through_stage: Option<u32>,
    early_market: Option<std::collections::HashMap<String, MarketHead>>,
    /// Version 6: the encoder reads `worker::observation::rich_observation` (see `rich.rs`)
    /// instead of the 12 board features, through a wider hidden layer.
    rich_observation: Option<u32>,
    unit_encoder: Option<Matrix>,
}
pub mod rich;
pub use rich::RICH_HIDDEN;
#[derive(Clone, Debug, Deserialize)]
struct MarketHead {
    kind: Vec<f64>,
    target: Vec<f64>,
}
impl Learner {
    pub fn uses_expanded_observation(&self) -> bool {
        self.encoder[0].len() > 18
    }
    /// True for version-6 checkpoints, whose extra input is the rich observation.
    pub fn uses_rich_observation(&self) -> bool {
        self.rich_observation.is_some()
    }
    /// Encoder hidden units (24 for versions 3-5).
    pub fn hidden_units(&self) -> usize {
        self.encoder.len()
    }
    /// Width of the policy context: the 18-number state followed by the hidden units.
    pub fn context_width(&self) -> usize {
        18 + self.encoder.len()
    }
    /// Whether option rows carry the 16 entity features after the detail features.
    pub fn uses_entities(&self) -> bool {
        self.actor[0].len() == self.context_width() + 80
    }
    pub fn load(path: &Path) -> Result<Self, String> {
        let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_value(serde_json::from_slice(&data).map_err(|e| e.to_string())?)
    }
    pub fn blank() -> Self {
        let encoder: Matrix = (0..24)
            .map(|r| {
                (0..18)
                    .map(|c| 0.15 * crate::js::sin((r + 1) as f64 * 13.31 + c as f64 * 43.57))
                    .collect()
            })
            .collect();
        Self::from_value(json!({"version":5,"updates":0,"encoder":encoder,"actor":vec![vec![0.;90];16],"critic":vec![0.;42],"identity":vec![vec![0.;512];16],"steering":vec![vec![0.;90];2]})).expect("blank network")
    }
    /// A blank version-6 network: 64 hidden units over the state and the rich observation,
    /// entity features, option action effects and (optionally) the factorized kind-then-target actor.
    pub fn blank_rich_document(factorized: bool) -> Value {
        let width = rich::ENCODER_INPUT;
        let scale = 0.6 / (width as f64).sqrt();
        let unit_scale = 1. / (rich::UNIT as f64).sqrt();
        let units: Matrix = (0..rich::UNIT_HIDDEN)
            .map(|r| {
                (0..rich::UNIT)
                    .map(|c| unit_scale * crate::js::sin((r + 1) as f64 * 7.13 + c as f64 * 29.71))
                    .collect()
            })
            .collect();
        let encoder: Matrix = (0..RICH_HIDDEN)
            .map(|r| {
                (0..width)
                    .map(|c| scale * crate::js::sin((r + 1) as f64 * 13.31 + c as f64 * 43.57))
                    .collect()
            })
            .collect();
        let context = 18 + RICH_HIDDEN;
        let mut doc = json!({"version":6,"updates":0,"richObservation":1,"actionEffects":true});
        if factorized {
            doc["factorizedActions"] = json!(true);
        }
        for (k, v) in [
            ("unitEncoder", json!(units)),
            ("encoder", json!(encoder)),
            ("actor", json!(vec![vec![0.; context + 80]; 16])),
            ("critic", json!(vec![0.; context])),
            ("identity", json!(vec![vec![0.; 512]; 16])),
            ("steering", json!(vec![vec![0.; context + 80]; 2])),
        ] {
            doc[k] = v;
        }
        doc
    }
    pub fn blank_rich(factorized: bool) -> Self {
        Self::from_value(Self::blank_rich_document(factorized)).expect("blank rich network")
    }
    pub fn from_value(mut data: Value) -> Result<Self, String> {
        let version = data["version"]
            .as_u64()
            .ok_or("missing checkpoint version")?;
        if !matches!(version, 3..=6)
            || data["updates"]
                .as_u64()
                .is_none_or(|n| n > 9_007_199_254_740_991)
        {
            return Err("invalid checkpoint version or updates".into());
        }
        for flag in ["actionEffects", "preparationHistory", "factorizedActions"] {
            if data.get(flag).is_some_and(|v| v != true)
                || version < 5 && flag != "actionEffects" && data.get(flag).is_some()
            {
                return Err(format!("invalid learner flag {flag}"));
            }
        }
        if version < 5
            && (["moveIntents", "lateBoardEffects", "optionResidual"]
                .iter()
                .any(|k| data.get(*k).is_some())
                || data["encoder"][0].as_array().map(Vec::len) != Some(18)
                || data["critic"].as_array().map(Vec::len) != Some(42))
        {
            return Err("invalid legacy checkpoint extension".into());
        }
        if (version == 6) != data.get("richObservation").is_some()
            || (version == 6) != data.get("unitEncoder").is_some()
            || version == 6
                && (data["richObservation"] != 1
                    || [
                        "preparationHistory",
                        "moveIntents",
                        "preparationActionPrior",
                        "optionResidual",
                        "optionReadout",
                        "unitImitation",
                    ]
                    .iter()
                    .any(|k| data.get(*k).is_some()))
        {
            return Err("invalid rich-observation checkpoint".into());
        }
        if data["factorizedActions"] != true
            && [
                "kindOptions",
                "fightActionPrior",
                "preparationActionPrior",
                "unitImitation",
                "earlyMarket",
                "stage20TownEconomy",
                "stage20PaidBias",
                "moveVisitReadout",
            ]
            .iter()
            .any(|k| data.get(*k).is_some())
        {
            return Err("head requires factorized actor".into());
        }
        if data.get("preparationActionPrior").is_some() && data["preparationHistory"] != true
            || data.get("optionReadout").is_some() && data.get("optionResidual").is_none()
        {
            return Err("incompatible policy features".into());
        }
        if data
            .get("stage20PaidBias")
            .is_some_and(|v| v.as_f64().is_none_or(|n| n.abs() > 3.))
        {
            return Err("invalid paid-action bias".into());
        }
        if data.get("townEconomyFromStage").is_some()
            || data.get("townEconomyThroughStage").is_some()
        {
            let start = data
                .get("townEconomyFromStage")
                .map_or(Some(20), Value::as_u64);
            let end = data
                .get("townEconomyThroughStage")
                .map_or(Some(20), Value::as_u64);
            if data.get("stage20TownEconomy").is_none()
                || start.zip(end).is_none_or(|(s, e)| s < 1 || e > 60 || s > e)
            {
                return Err("invalid town economy stage range".into());
            }
        }
        if let Some(head) = data.get("unitImitation") {
            if head["version"] != 1
                || ["kind", "target"].iter().any(|k| {
                    head[*k].as_object().is_none_or(|m| {
                        m.values().any(|v| {
                            v.as_array().is_none_or(|r| {
                                r.len() != 1024
                                    || r.iter().any(|v| v.as_f64().is_none_or(|f| f.abs() > 8.))
                            })
                        })
                    })
                })
            {
                return Err("invalid imitation policy".into());
            }
        }
        if version < 5 {
            for key in ["actor", "steering"] {
                if key == "steering" && version == 3 {
                    data[key] = json!(vec![vec![0.; 90]; 2]);
                    continue;
                }
                let rows = data[key].as_array_mut().ok_or("missing matrix")?;
                if rows.len()
                    != if key == "steering" {
                        2
                    } else if version == 3 {
                        14
                    } else {
                        16
                    }
                {
                    return Err("wrong saved row count".into());
                }
                for row in rows.iter_mut() {
                    let row = row
                        .as_array_mut()
                        .filter(|r| r.len() == 74)
                        .ok_or("wrong saved row width")?;
                    row.splice(58..58, vec![json!(0); 8]);
                    row.extend(vec![json!(0); 8]);
                }
            }
            if version == 3 {
                for (key, width) in [("actor", 90), ("identity", 512)] {
                    data[key]
                        .as_array_mut()
                        .ok_or("missing matrix")?
                        .extend(vec![json!(vec![0.; width]); 2]);
                }
            }
            data["version"] = json!(5);
        }
        let m: Self = serde_json::from_value(data.clone()).map_err(|e| e.to_string())?;
        let width = m.actor.first().map(Vec::len).unwrap_or(0);
        let observation = m.encoder.first().map(Vec::len).unwrap_or(0);
        let history = data["preparationHistory"] == true;
        let matrix = |rows: &Matrix, r, c| rows.len() == r && rows.iter().all(|x| x.len() == c);
        if version == 6 {
            let context = 18 + RICH_HIDDEN;
            if !matches!(width, w if w == context + 48 || w == context + 80)
                || !matrix(&m.actor, 16, width)
                || !matrix(&m.steering, 2, width)
                || !matrix(&m.identity, 16, 512)
                || !matrix(&m.encoder, RICH_HIDDEN, rich::ENCODER_INPUT)
                || m.unit_encoder.as_ref().is_none_or(|u| !matrix(u, rich::UNIT_HIDDEN, rich::UNIT))
                || m.critic.len() != context
            {
                return Err("invalid rich learner dimensions".into());
            }
        } else if !matches!(width, 90 | 122)
            || !matrix(&m.actor, 16, width)
            || !matrix(&m.steering, 2, width)
            || !matrix(&m.identity, 16, 512)
            || !(observation == if history { 38 } else { 30 } || !history && observation == 18)
            || !matrix(&m.encoder, 24, observation)
            || !matches!(m.critic.len(), 42 | 54)
        {
            return Err("invalid learner dimensions".into());
        }
        for (rows, r, c) in [
            (&m.move_visit_readout, 2, 11),
            (&m.kind_options, 16, 49),
            (&m.move_intents, 6, 42),
            (&m.late_board_effects, 4, 12),
            (&m.stage20_town_economy, 3, 10),
        ] {
            if rows.as_ref().is_some_and(|x| !matrix(x, r, c)) {
                return Err("invalid learner head dimensions".into());
            }
        }
        if m.fight_action_prior.as_ref().is_some_and(|x| x.len() != 16)
            || m.preparation_action_prior.as_ref().is_some_and(|p| {
                !matrix(&p.weights, 16, observation) || !matrix(&p.reference, 16, 42)
            })
        {
            return Err("invalid action prior".into());
        }
        if m.stage20_town_economy
            .as_ref()
            .is_some_and(|r| r.iter().flatten().any(|n| n.abs() > 0.2))
        {
            return Err("out-of-bounds town economy head".into());
        }
        if let Some(heads) = &m.early_market {
            for key in ["buy", "remove"] {
                if heads.get(key).is_none_or(|h| {
                    h.kind.len() != 9
                        || h.target.len() != 12
                        || h.kind.iter().chain(&h.target).any(|v| v.abs() > 2.)
                }) {
                    return Err("invalid early market head".into());
                }
            }
        }
        let residual = if data.get("optionResidual").is_some() {
            Some(std::sync::Arc::new(Residual::load(&data)?))
        } else {
            None
        };
        Ok(Self {
            residual,
            document: data,
            ..m
        })
    }
}
mod io;
pub use io::*;
mod merge;
pub use merge::merge_cli;
mod specialized;
pub use specialized::Samples;
mod calibrate;
pub use calibrate::calibration_cli;

mod initialize;
pub use initialize::initialize_cli;
mod search;
pub use search::search_cli;
mod spending;
pub use spending::spending_fit_cli;
mod placement;
pub use placement::placement_fit_cli;
mod imitation;
pub use imitation::imitation_cli;
mod clone;
pub use clone::clone_cli;
mod board_rating;
mod board_calibration;
pub use board_calibration::board_calibration_cli;
pub use board_rating::board_rating_cli;
