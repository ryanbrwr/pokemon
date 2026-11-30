//! Fixed-opponent evaluation with craft controlling roster or experience decisions.
use crate::{
    game::{Game, Seat, enums::GamePhaseState},
    js::PolicyRandom,
    policy::{self, Plan, Policy},
};
use serde_json::{Value, json};

#[derive(Clone)]
pub struct Swap {
    pub anchor: bool,
    pub mask: bool,
    pub owned: Vec<&'static str>,
    pub economy: bool,
    pub roster: bool,
    pub levels: Vec<Option<u8>>,
    pub craft: Policy,
    pub plan: Plan,
    /// Ownership-group training (`--rl-own` in the trainer): label every owned decision with Craft's
    /// choice in the same menu (`Decision::craft_target`). Off in evaluation, where nothing reads it.
    pub label: bool,
}
/// The action kinds of `--rl-own=GROUPS` (comma separated): the decisions the network makes while
/// Craft, through the same menus, makes the rest. `rerolls` matches `anchor-loo-rerolls` and so on.
pub fn owned_kinds(groups: &str) -> Result<Vec<&'static str>, String> {
    let mut kinds = vec![];
    for group in groups.split(',') {
        let add: &[&'static str] = match group {
            "rerolls" => &["reroll"],
            "roster" => &["buy", "sell"],
            "items" => &["equip", "combine"],
            "choices" => &["choice", "town"],
            "positions" => &["move", "switch"],
            _ => return Err(format!("unknown ownership group {group:?} (rerolls, roster, items, choices, positions)")),
        };
        for k in add {
            if kinds.contains(k) {
                return Err(format!("ownership group {group} listed twice"));
            }
            kinds.push(*k);
        }
    }
    // Canonical order, so shards of one cohort carry the same metadata however the flag was typed.
    kinds.sort_by_key(|k| crate::training::KINDS.iter().position(|x| x == k));
    Ok(kinds)
}
pub fn seeded<T>(g: &mut Game, seed: i32, f: impl FnOnce(&mut Game) -> T) -> T {
    let original = g
        .world
        .rng
        .swap_policy_random(Some(Box::new(PolicyRandom::Seed { state: seed })));
    let result = f(g);
    g.world.rng.swap_policy_random(original);
    result
}
impl Swap {
    pub fn owns(&self, a: &Value) -> bool {
        a["type"].as_str().is_some_and(|k| self.owned.contains(&k))
    }
    pub fn document(&self) -> Value {
        let mut v = json!({"anchor":self.anchor,"mask":self.mask});
        if !self.owned.is_empty() {
            v["learnerKinds"] = json!(self.owned);
        }
        v.as_object_mut().unwrap().extend(json!({"economy":self.economy,"roster":self.roster,"levels":self.levels,"craft":self.craft.to_value()}).as_object().unwrap().clone());
        v
    }
    pub fn select(&self, g: &mut Game, s: Seat, actions: &mut Vec<Value>) -> Option<Value> {
        actions.retain(|a| !matches!(a["type"].as_str(), Some("move" | "switch")));
        let stage = g.state.stage_level as usize;
        let level = self.levels.get(stage).copied().flatten();
        if self.economy
            && g.state.phase == GamePhaseState::PICK
            && level.is_some_and(|l| g.world.players[s].level < f64::from(l))
        {
            if let Some(xp) = actions.iter().find(|a| a["type"] == "xp") {
                return Some(xp.clone());
            }
        }
        let roster = |a: &Value| {
            matches!(
                a["type"].as_str(),
                Some("buy" | "sell" | "remove" | "move" | "switch")
            )
        };
        if self.roster {
            let menu = actions
                .iter()
                .filter(|a| roster(a))
                .cloned()
                .collect::<Vec<_>>();
            if let Some(i) = seeded(g, stage as i32, |g| {
                policy::choose_roster_action(g, s, &self.plan, &self.craft, &menu)
            }) {
                return Some(menu[i].clone());
            }
        }
        actions.retain(|a| {
            !(self.roster && roster(a) || self.economy && level.is_some() && a["type"] == "xp")
        });
        None
    }
}

pub fn count(counts: &mut serde_json::Map<String, Value>, g: &Game, a: &Value) {
    let row = counts
        .entry((g.state.stage_level as u32).to_string())
        .or_insert_with(|| json!({}));
    let k = a["type"].as_str().unwrap();
    row[k] = json!(row[k].as_u64().unwrap_or(0) + 1);
}

use super::{actions::legal_actions, actors::Actor, decision_audit::ActionAudit};
use crate::game::{commands::Command, pokemon, room, utils};
use std::cell::{Cell, RefCell};
type Filter<'a> = &'a dyn Fn(&mut Game, Seat, &Value) -> bool;
scoped_tls_hkt::scoped_thread_local!(static FILTER: for<'a> Filter<'a>);
pub fn command_action(c: &Command) -> Option<(Seat, Value)> {
    use Command::*;
    match c {
        LevelUp { player } => Some((*player, json!({"type":"xp"}))),
        ShopReroll { player } => Some((*player, json!({"type":"reroll"}))),
        BuyPokemon { player, index } => Some((*player, json!({"type":"buy","index":index}))),
        SellPokemon { player, pokemon_id } => {
            Some((*player, json!({"type":"sell","id":pokemon_id})))
        }
        DragDropPokemon { player, id, x, y } => {
            Some((*player, json!({"type":"move","id":id,"x":x,"y":y})))
        }
        DragDropCombine {
            player,
            item_a,
            item_b,
        } => Some((
            *player,
            json!({"type":"combine","item":item_a.as_str(),"other":item_b.as_str()}),
        )),
        DragDropItem {
            player,
            item,
            zone,
            index,
        } if zone == "board" => Some((
            *player,
            json!({"type":"equip","item":item.as_str(),"x":index%8,"y":index/8}),
        )),
        _ => None,
    }
}
pub fn permits_command(g: &mut Game, c: &Command) -> bool {
    if let Some(allowed) = probe(g, c) {
        return allowed;
    }
    !FILTER.is_set() || command_action(c).is_none_or(|(s, a)| FILTER.with(|f| f(g, s, &a)))
}
pub fn permits_choice(g: &mut Game, s: Seat, id: &str, i: usize) -> bool {
    if let Some(allowed) = probe_proposal(g, s, &json!({"type":"choice","id":id,"index":i})) {
        return allowed;
    }
    !FILTER.is_set() || FILTER.with(|f| f(g, s, &json!({"type":"choice","id":id,"index":i})))
}

/// DAgger labels: Craft's next choice at a state the learner reached, as an index in the learner's menu.
/// Craft plays its preparation against the live game while every command it issues for that seat is
/// refused, so the game is left as it was; the first proposal that matches a menu entry is the label.
struct Probe {
    game: usize,
    seat: Seat,
    menu: Vec<Value>,
    include_moves: bool,
    found: Option<usize>,
}
thread_local! {static PROBE: RefCell<Option<Probe>> = const { RefCell::new(None) };}
fn command_seat(c: &Command) -> Option<Seat> {
    use Command::*;
    match c {
        BuyPokemon { player, .. }
        | RemoveFromShop { player, .. }
        | PokemonCatch { player, .. }
        | DragDropPokemon { player, .. }
        | SwitchBenchAndBoard { player, .. }
        | DragDropCombine { player, .. }
        | DragDropItem { player, .. }
        | SellPokemon { player, .. }
        | UseItem { player, .. }
        | ShopReroll { player }
        | Lock { player }
        | LevelUp { player }
        | PickBerry { player, .. } => Some(*player),
        Update { .. } | UpdatePhase => None,
    }
}
/// The learner's action for a command, including kinds the anchor filter lets through unexamined.
fn probe_action(c: &Command) -> Option<Value> {
    use Command::*;
    command_action(c).map(|(_, a)| a).or_else(|| match c {
        RemoveFromShop { index, .. } => Some(json!({"type":"remove","index":index})),
        PokemonCatch { id, .. } => Some(json!({"type":"catch","id":id})),
        SwitchBenchAndBoard { pokemon_id, .. } => Some(json!({"type":"switch","id":pokemon_id})),
        Lock { .. } => Some(json!({"type":"lock"})),
        PickBerry { berry_index, .. } => Some(json!({"type":"berry","index":berry_index})),
        _ => None,
    })
}
fn probe(g: &Game, c: &Command) -> Option<bool> {
    let s = command_seat(c)?;
    let action = probe_action(c).unwrap_or_else(|| json!({"type":"unmapped"}));
    probe_proposal(g, s, &action)
}
fn probe_proposal(g: &Game, s: Seat, proposal: &Value) -> Option<bool> {
    PROBE.with(|p| {
        let mut p = p.borrow_mut();
        let p = p.as_mut().filter(|p| p.game == g as *const Game as usize)?;
        if s != p.seat {
            return Some(true);
        }
        if p.found.is_none()
            && (p.include_moves || !matches!(proposal["type"].as_str(), Some("move" | "switch")))
        {
            p.found = p.menu.iter().position(|a| {
                proposal.as_object().unwrap().iter().all(|(k, v)| &a[k] == v)
                    || proposal["type"] == "combine"
                        && a["type"] == "combine"
                        && a["item"] == proposal["other"]
                        && a["other"] == proposal["item"]
            });
        }
        Some(false)
    })
}
fn craft_choice_with(
    g: &mut Game,
    s: Seat,
    menu: &[Value],
    craft: &Policy,
    plan: &mut Plan,
    include_moves: bool,
) -> Option<usize> {
    let stage = g.state.stage_level as i32;
    PROBE.with(|p| {
        p.replace(Some(Probe {
            game: g as *const Game as usize,
            seat: s,
            menu: menu.to_vec(),
            include_moves,
            found: None,
        }))
    });
    // Craft's searches may draw on the world's random stream: give them a stand-in so the game is unchanged.
    let world = std::mem::replace(&mut g.world.rng, crate::js::Rng::new(stage ^ 0x0da9));
    let _ = seeded(g, stage, |g| policy::play_prep(g, s, plan, craft));
    g.world.rng = world;
    PROBE.with(|p| p.take()).and_then(|p| p.found)
}
/// Craft's first non-move choice from this state that the menu offers, or None when it would do nothing offered.
pub fn craft_choice(
    g: &mut Game,
    s: Seat,
    menu: &[Value],
    craft: &Policy,
    plan: &mut Plan,
) -> Option<usize> {
    craft_choice_with(g, s, menu, craft, plan, false)
}
/// Craft's first choice (including board moves and swaps) from this state that the menu offers.
pub fn craft_choice_full(
    g: &mut Game,
    s: Seat,
    menu: &[Value],
    craft: &Policy,
    plan: &mut Plan,
) -> Option<usize> {
    craft_choice_with(g, s, menu, craft, plan, true)
}

fn probe_run<F: FnOnce(&mut Game)>(
    g: &mut Game,
    s: Seat,
    menu: &[Value],
    include_moves: bool,
    f: F,
) -> Option<usize> {
    let stage = g.state.stage_level as i32;
    PROBE.with(|p| {
        p.replace(Some(Probe {
            game: g as *const Game as usize,
            seat: s,
            menu: menu.to_vec(),
            include_moves,
            found: None,
        }))
    });
    let world = std::mem::replace(&mut g.world.rng, crate::js::Rng::new(stage ^ 0x0da9));
    seeded(g, stage, f);
    g.world.rng = world;
    PROBE.with(|p| p.take()).and_then(|p| p.found)
}

/// Full `prepare` teacher matching `lobby.rs::prepare`:
/// phase 0 = `play_prep`, phase 1 = `improve_formation_with`, phase 2 = `combat_lineup`,
/// phase 3 = `improve_carry_transition`, phase 4 = done (`Advance`).
pub fn craft_choice_stage(
    g: &mut Game,
    s: Seat,
    menu: &[Value],
    craft: &Policy,
    plan: &mut Plan,
    phase: &mut u8,
) -> Option<usize> {
    let stage = g.state.stage_level;
    let neutral = crate::game::pve::pve_stage(g, stage).is_some();

    if *phase == 0 {
        if let Some(idx) = probe_run(g, s, menu, true, |g| {
            let _ = policy::play_prep(g, s, plan, craft);
        }) {
            return Some(idx);
        }
        *phase = 1;
    }

    if *phase == 1 {
        let found = if craft.pve_tactics != 0. && neutral {
            probe_run(g, s, menu, true, |g| {
                let _ = policy::prepare_neutral_encounter(g, s);
            })
        } else if craft.formation_trials < 2. && (!neutral || craft.formation_trials == 0.) {
            probe_run(g, s, menu, true, |g| {
                policy::improve_formation_with(g, s, craft.search_depth as u32, false);
            })
        } else {
            None
        };
        if let Some(idx) = found {
            return Some(idx);
        }
        *phase = 2;
    }

    if *phase == 2 {
        if stage >= 13. && craft.combat_lineup != 0. {
            let mode = craft.combat_lineup as u32;
            let found = probe_run(g, s, menu, true, |g| {
                let scouts = policy::freeze_lineup_scouts(g);
                let forecast = if craft.combat_lineup >= 2. {
                    let alive = (0..g.seats())
                        .filter(|&i| g.state.players[i].alive)
                        .collect::<Vec<_>>();
                    policy::forecast_opponents(g, &alive)
                } else {
                    vec![vec![]; g.seats()]
                };
                if let Some(lp) =
                    policy::plan_combat_lineup_with(g, s, &scouts, mode, &forecast[s], false, false)
                {
                    policy::apply_combat_lineup(g, s, &lp, 1);
                }
            });
            if let Some(idx) = found {
                return Some(idx);
            }
        }
        *phase = 3;
    }

    if *phase == 3 {
        if !neutral && stage >= 17. && craft.carry_transition != 0. {
            let found = probe_run(g, s, menu, true, |g| {
                let scouts = policy::freeze_lineup_scouts(g);
                let alive = (0..g.seats())
                    .filter(|&i| g.state.players[i].alive)
                    .collect::<Vec<_>>();
                let forecast = policy::forecast_opponents(g, &alive);
                policy::improve_carry_transition(g, s, &scouts, &forecast[s]);
            });
            if let Some(idx) = found {
                return Some(idx);
            }
        }
        *phase = 4;
    }

    None
}

/// Per-seat DAgger state: Craft labels the learner's states, and with probability `beta` per turn
/// Craft's choice is also the one played.
#[derive(Clone)]
pub struct Dagger {
    pub craft: Policy,
    pub plan: Plan,
    pub plan_stage: u32,
    pub beta: f64,
    pub turn: Option<(u32, i32, bool)>,
    /// Write labelled states to the clone capture (DAgger collection); off in the RL trainer, where
    /// the label rides on the recorded decision as `craft_target`.
    pub capture: bool,
    /// Residual Craft prior: added to the logit of Craft's choice (and its kind) at every decision.
    pub prior: f64,
}
struct Window<'a, 'm> {
    actor: &'a mut Actor<'m>,
    swap: &'a Swap,
    used: usize,
    limit: usize,
    audit: &'a mut ActionAudit,
    counts: &'a mut serde_json::Map<String, Value>,
    visits: &'a mut serde_json::Map<String, Value>,
    /// Craft's plan as of its last pass, for labelling owned decisions (`Swap::label`).
    plan: Option<Plan>,
}
impl Window<'_, '_> {
    fn learner(&mut self, g: &mut Game, s: Seat) -> Result<bool, String> {
        while self.used < self.limit {
            let menu: Vec<_> = legal_actions(g, s)
                .into_iter()
                .filter(|a| a["type"] == "advance" || self.swap.owns(a))
                .collect();
            if menu.len() < 2 {
                break;
            }
            if let Some(plan) = &self.plan {
                // Craft's next choice among the owned actions from this very state, or `advance` when
                // it would take none of them: an exact imitation label for this menu.
                let label = craft_choice(g, s, &menu, &self.swap.craft, &mut plan.clone())
                    .or_else(|| menu.iter().position(|a| a["type"] == "advance"));
                self.actor.owned_label = Some(label);
            }
            let a = self.actor.choose(g, s, &menu)?;
            if self.actor.audited {
                self.audit.observe(g, s, &a);
            }
            self.used += 1;
            if a["type"] == "advance" {
                break;
            }
            self.actor.execute(g, s, &a, self.visits)?;
            if a["type"] == "reroll" {
                return Ok(true);
            }
        }
        Ok(false)
    }
    fn accepts(&mut self, g: &mut Game, s: Seat, proposal: &Value) -> Result<bool, String> {
        if self.swap.owns(proposal) {
            return Ok(false);
        }
        if proposal["type"] == "reroll" && self.swap.owned.contains(&"buy") {
            self.learner(g, s)?;
        }
        if self.used >= self.limit {
            return Ok(false);
        }
        let mut menu = legal_actions(g, s);
        if self.swap.mask {
            let capacity =
                utils::max_team_size(g.world.players[s].level, g.state.special_game_rule);
            let can_field =
                g.state.phase == GamePhaseState::PICK && room::get_team_size(g, s) < capacity;
            menu.retain(|a| {
                if !matches!(a["type"].as_str(), Some("move" | "switch")) {
                    return true;
                }
                if !can_field {
                    return false;
                }
                let Some(y) = a["y"].as_i64().filter(|y| *y != 0) else {
                    return false;
                };
                let Some(x) = a["x"].as_i64() else {
                    return false;
                };
                g.world.players[s]
                    .board
                    .keys()
                    .into_iter()
                    .find(|&p| g.world[p].id == a["id"].as_str().unwrap_or(""))
                    .is_some_and(|p| {
                        g.world[p].position_y == 0
                            && pokemon::can_be_placed(g, p)
                            && pokemon::does_count_for_team_size(g, p)
                            && utils::is_position_empty(g, s, x as i32, y as i32)
                    })
            });
        }
        let legal = menu
            .iter()
            .find(|a| {
                proposal
                    .as_object()
                    .unwrap()
                    .iter()
                    .all(|(k, v)| &a[k] == v)
            })
            .or_else(|| {
                (proposal["type"] == "combine")
                    .then(|| {
                        menu.iter().find(|a| {
                            a["type"] == "combine"
                                && a["item"] == proposal["other"]
                                && a["other"] == proposal["item"]
                        })
                    })
                    .flatten()
            });
        let Some(a) = legal else { return Ok(false) };
        self.used += 1;
        count(self.counts, g, a);
        if self.actor.audited {
            self.audit.observe(g, s, a);
        }
        Ok(true)
    }
}
pub(super) fn capped(
    g: &mut Game,
    s: Seat,
    actor: &mut Actor,
    limit: usize,
    audit: &mut ActionAudit,
    counts: &mut serde_json::Map<String, Value>,
    visits: &mut serde_json::Map<String, Value>,
) -> Result<usize, String> {
    let mut swap = actor.control.take().unwrap();
    let mut plan = swap.plan.clone();
    let key = g as *const Game;
    let window = RefCell::new(Window {
        actor,
        swap: &swap,
        used: 0,
        limit,
        audit,
        counts,
        visits,
        plan: swap.label.then(|| plan.clone()),
    });
    let busy = Cell::new(false);
    let error = RefCell::new(None);
    let filter = |g: &mut Game, p: Seat, a: &Value| {
        if key != g as *const Game || p != s || busy.replace(true) {
            return true;
        }
        let result = window.borrow_mut().accepts(g, p, a).unwrap_or_else(|e| {
            error.replace(Some(e));
            false
        });
        busy.set(false);
        result
    };
    let pass = |g: &mut Game, plan: &mut Plan| -> Result<(), String> {
        FILTER.set(&filter, || policy::play_prep(g, s, plan, &swap.craft))?;
        if swap.label {
            window.borrow_mut().plan = Some(plan.clone());
        }
        error.take().map_or(Ok(()), Err)
    };
    pass(g, &mut plan)?;
    if !swap.owned.is_empty() {
        while window.borrow_mut().learner(g, s)? && window.borrow().used < limit {
            pass(g, &mut plan)?;
        }
        if swap.owned.contains(&"buy") {
            policy::deploy_craft_lineup(g, s, &plan, &swap.craft);
        }
    }
    let used = window.into_inner().used;
    swap.plan = plan;
    actor.control = Some(swap);
    Ok(used)
}

#[cfg(test)]
mod ownership_tests {
    use super::owned_kinds;

    #[test]
    fn ownership_groups_name_action_kinds_in_canonical_order() {
        assert_eq!(owned_kinds("rerolls").unwrap(), ["reroll"]);
        assert_eq!(owned_kinds("items,rerolls").unwrap(), ["reroll", "equip", "combine"]);
        assert_eq!(owned_kinds("rerolls,items").unwrap(), owned_kinds("items,rerolls").unwrap());
        assert_eq!(
            owned_kinds("choices,roster,positions").unwrap(),
            ["buy", "sell", "move", "choice", "town", "switch"]
        );
        assert!(owned_kinds("rerolls,rerolls").is_err());
        assert!(owned_kinds("economy").is_err());
        assert!(owned_kinds("").is_err());
    }
}
