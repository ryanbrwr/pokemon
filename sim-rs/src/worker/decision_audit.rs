//! SelfPlayRoom policy action and preparation-state diagnostics.
use super::actors::command_state;
use crate::{
    game::{Game, Seat, enums::GamePhaseState, pokemon, room::get_team_size, utils::max_team_size},
    training::ActionOption,
};
use serde_json::{Map, Value, json};
#[derive(Default)]
pub(super) struct ActionAudit {
    rows: Map<String, Value>,
    previous: [Option<(String, u32, GamePhaseState, Vec<crate::enums::Pkm>)>; 8],
}
impl ActionAudit {
    pub fn observe(&mut self, g: &mut Game, s: Seat, action: &Value) {
        let stage = g.state.stage_level as u32;
        let phase = g.state.phase;
        let player = &g.world.players[s];
        let state = &g.state.players[s];
        let mut kind = action["type"].as_str().unwrap_or("");
        if phase == GamePhaseState::PICK && matches!(kind, "switch" | "move") {
            let source = player
                .board
                .keys()
                .into_iter()
                .find(|&id| action["id"] == g.world[id].id);
            let target = player.board.keys().into_iter().any(|id| {
                action["x"] == g.world[id].position_x && action["y"] == g.world[id].position_y
            });
            if let Some(source) = source {
                let y = g.world[source].position_y;
                let to = action["y"].as_i64().unwrap_or(0);
                if y == 0 && to > 0 {
                    kind = if target { "replace" } else { "field" };
                } else if y > 0 {
                    kind = if to > 0 {
                        "reposition"
                    } else if target {
                        "replace"
                    } else {
                        "bench"
                    };
                }
            }
        }
        let row = self.rows.entry(format!("{stage}/{phase:?}")).or_insert(
            json!({"actions":{},"consecutiveShopUnlocks":0,"shopAdvanceWhileFillable":0}),
        );
        let count = row["actions"][kind].as_u64().unwrap_or(0) + 1;
        row["actions"][kind] = json!(count);
        let shop = if kind == "lock" {
            state.shop.clone()
        } else {
            vec![]
        };
        if kind == "lock"
            && state.shop_locked
            && self.previous[s].as_ref().is_some_and(|(k, n, p, old)| {
                k == "lock" && *n == stage && *p == phase && old == &shop
            })
        {
            row["consecutiveShopUnlocks"] =
                json!(row["consecutiveShopUnlocks"].as_u64().unwrap() + 1);
        }
        if kind == "advance"
            && phase == GamePhaseState::PICK
            && player.board.keys().into_iter().any(|id| {
                g.world[id].position_y == 0
                    && pokemon::can_be_placed(g, id)
                    && pokemon::does_count_for_team_size(g, id)
            })
            && get_team_size(g, s)
                < max_team_size(g.world.players[s].level, g.state.special_game_rule)
        {
            row["shopAdvanceWhileFillable"] =
                json!(row["shopAdvanceWhileFillable"].as_u64().unwrap() + 1);
        }
        self.previous[s] = Some((kind.into(), stage, phase, shop));
    }
    pub fn finish(&mut self) -> Value {
        Value::Object(std::mem::take(&mut self.rows))
    }
}
#[derive(Default)]
pub(super) struct Revisit {
    pub enabled: bool,
    pub penalty: f64,
    stage: u32,
    streak: usize,
    states: std::collections::HashSet<String>,
}
impl Revisit {
    pub fn bias(&self, g: &Game, options: &mut [ActionOption]) {
        if self.penalty == 0.
            || g.state.phase != GamePhaseState::PICK
            || self.stage != g.state.stage_level as u32
            || self.streak == 0
        {
            return;
        }
        let bias = -self.penalty * self.streak.min(2) as f64;
        for o in options {
            if matches!(o.kind.as_str(), "move" | "switch") {
                o.kind_bias = Some(o.kind_bias.unwrap_or(0.) + bias)
            }
        }
    }
    pub fn before(&mut self, g: &Game, s: Seat) -> Option<String> {
        if !self.enabled || g.state.phase != GamePhaseState::PICK {
            return None;
        }
        let stage = g.state.stage_level as u32;
        if self.stage != stage {
            self.stage = stage;
            self.states.clear();
            self.streak = 0;
        }
        let before = command_state(g, s);
        self.states.insert(before.clone());
        Some(before)
    }
    pub fn after(
        &mut self,
        g: &Game,
        s: Seat,
        a: &Value,
        before: Option<String>,
        counts: &mut Map<String, Value>,
    ) {
        let Some(before) = before else {
            return;
        };
        let after = command_state(g, s);
        let mut repeat = false;
        if matches!(a["type"].as_str(), Some("move" | "switch")) {
            let row = counts
                .entry(self.stage.to_string())
                .or_insert(json!({"moves":0,"unchanged":0,"revisits":0}));
            row["moves"] = json!(row["moves"].as_u64().unwrap() + 1);
            if before == after {
                row["unchanged"] = json!(row["unchanged"].as_u64().unwrap() + 1);
            } else if self.states.contains(&after) {
                row["revisits"] = json!(row["revisits"].as_u64().unwrap() + 1);
                repeat = true;
            }
        }
        self.streak = if repeat { self.streak + 1 } else { 0 };
        self.states.insert(after);
    }
}
