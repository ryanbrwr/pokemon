//! Native full-match policy and its persistent per-seat decisions.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub traits: Vec<String>,
    pub reserve: f64,
    pub leveling: String,
    pub pick: i32,
    pub style: String,
    #[serde(default)]
    pub shop_priorities: Vec<String>,
    #[serde(default)]
    pub vertical_target: Option<VerticalTarget>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerticalTarget {
    #[serde(rename = "trait")]
    pub trait_name: String,
    pub tier: f64,
}

// The policy schema supplies field names, bounds, defaults and legacy-file compatibility.
macro_rules! define_policy {
    ($(($field:ident, $key:literal, $min:expr, $max:expr, $default:expr, $required:expr)),+ $(,)?) => {
        #[derive(Debug,Clone)]
        pub struct Policy { $(pub $field: f64,)+ }
        pub(crate) const POLICY_BOUNDS: &[(&str,i64,i64)] = &[$(($key,$min,$max)),+];
        impl Default for Policy {
            fn default() -> Self { Self { $($field:$default as f64,)+ } }
        }
        impl Policy {
            pub(crate) fn optional_settings() -> serde_json::Map<String, Value> {
                let mut values = serde_json::Map::new();
                $(if !$required { values.insert($key.into(), Value::from($default)); })+
                values
            }
            pub fn to_value(&self) -> Value {
                let mut values = serde_json::Map::new();
                $(values.insert($key.into(), Value::from(self.$field as i64));)+
                Value::Object(values)
            }
            pub fn from_value(value: &Value) -> Result<Self,String> {
                let settings=value.as_object().ok_or("policy must be an object")?;
                let read=|name:&str, min:f64, max:f64, default:f64, required:bool| {
                    let val=match settings.get(name) {
                        Some(v)=>v.as_f64(),
                        None if !required=>Some(default),
                        _=>None,
                    };
                    val.filter(|v|v.fract()==0. && (min..=max).contains(v))
                        .ok_or_else(|| format!("Invalid opponent policy setting {name}"))
                };
                Ok(Self { $($field:read($key,$min as f64,$max as f64,$default as f64,$required)?,)+ })
            }
        }
    };
}

include!(concat!(env!("OUT_DIR"), "/policy_registry.rs"));
mod scoring;
pub mod l9roll;
pub mod atlas;
pub mod v7fix;
pub mod trait_choice;
pub use scoring::{assemble_meta_items, deploy_craft_lineup, deploy_lineup, item_pick_value, item_picker_enabled, item_planner_enabled};
mod craft;
pub use craft::carousel_item_value;
mod vertical;
pub use vertical::{apply_vertical_plan, apply_vertical_plan_with};
mod prep;
pub use prep::{choose_roster_action, play_prep};
mod forecast;
pub use forecast::{OpponentForecast, forecast_opponents};
pub(crate) mod tactics;
pub use tactics::{
    capture_side, freeze_lineup_scouts, improve_formation, prepare_neutral_encounter,
};
mod combat_lineup;
pub use combat_lineup::{LineupPlan, LineupProposal, apply_combat_lineup, plan_combat_lineup};
pub mod board_model;
#[cfg(test)]
mod oracle_tests;
mod roles;
pub(crate) use roles::board_features;
mod transition;
pub use transition::improve_carry_transition;
mod spending;
pub use prep::{play_prep_with_spending,play_prep_with_choice};
pub use spending::{SpendingBook, SpendingIntent, SpendingState, spend_down, spending_state};
mod archetype;
pub mod archetype_commit;
pub mod route;
pub mod mplan;
mod late_combat;
mod market;
mod progression;
pub use progression::Progression;
mod economy;
mod preparation;

pub(crate) use tactics::improve_formation_with;
pub(crate) use combat_lineup::plan_combat_lineup_with;
