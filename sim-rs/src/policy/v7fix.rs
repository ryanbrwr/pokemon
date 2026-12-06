//! `PAC_V7FIX` heuristics for v7 mechanics the learned policy does not cover, on learner seats only
//! (`GamePlayer::v7fix`, set by `BatchEnv` reset). Bits: 1 Exchange Ticket, 2 Recycle Ticket, 4 scored Atlas.
//!
//! - Exchange Ticket (game-commands.ts OnDragDropCombineCommand): swaps a bench component, synergy stone or
//!   craftable item for a random other one of the same pool. Used on the bench item whose value is furthest
//!   below its pool's mean value.
//! - Recycle Ticket: splits a crafted bench item, or every crafted item a unit holds, into components on the
//!   bench. Used from stage 10, before items are assembled, on the weakest crafted item below the average
//!   craftable value (bench first, then the fielded unit holding it), so the assembly pass can rebuild them.
//! - Atlas (`PAC_ATLAS_TARGETS`, comma-separated node ids in priority order; default `ATLAS_TARGETS`):
//!   spend Emera along the shortest unlockable path to the first reachable target, then the next; once no
//!   target is reachable, fall back to the first-unlockable lab rule.
use super::scoring::{RECIPES, item_value};
use crate::enums::*;
use crate::game::atlas::{can_unlock_node, neighbors, passable, unlock_node};
use crate::game::commands::{Command, dispatch};
use crate::game::{Game, Seat};
use std::collections::{HashMap, VecDeque};
use std::sync::OnceLock;

pub const EXCHANGE: u32 = 1;
pub const RECYCLE: u32 = 2;
pub const ATLAS: u32 = 4;

/// Measured on update 300 of the v7 adaptation run (512 paired games per arm, v6 ranked fresh holdout under v7
/// rules): best of 57 single-target arms and 10 orderings. Gold Mask (`atlas_item10`) and the legendary nodes
/// carry the gain.
const ATLAS_TARGETS: &[&str] = &["legendary1", "atlas_item10", "legendary2", "legendary5", "legendary4"];

pub fn mask() -> u32 {
    static M: OnceLock<u32> = OnceLock::new();
    *M.get_or_init(|| std::env::var("PAC_V7FIX").ok().and_then(|v| v.parse().ok()).unwrap_or(0))
}

fn atlas_targets() -> &'static [String] {
    static T: OnceLock<Vec<String>> = OnceLock::new();
    T.get_or_init(|| match std::env::var("PAC_ATLAS_TARGETS") {
        Ok(v) => v.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect(),
        Err(_) => ATLAS_TARGETS.iter().map(|s| s.to_string()).collect(),
    })
}

/// Next node to unlock on a shortest path of passable nodes from the unlocked set to `target`.
fn first_step(g: &mut Game, seat: Seat, target: &str) -> Option<&'static str> {
    let atlas = &g.world.players[seat].atlas;
    if atlas.has(target) {
        return None;
    }
    let mut prev: HashMap<&'static str, Option<&'static str>> = HashMap::new();
    let mut queue = VecDeque::new();
    for id in crate::game::atlas::node_ids() {
        if g.world.players[seat].atlas.has(id) {
            for n in neighbors(id) {
                if !prev.contains_key(n) && passable(g, seat, n) {
                    prev.insert(n, None);
                    queue.push_back(n);
                }
            }
        }
    }
    while let Some(id) = queue.pop_front() {
        if id == target {
            let mut step = id;
            while let Some(Some(p)) = prev.get(step) {
                step = p;
            }
            return can_unlock_node(g, seat, step).then_some(step);
        }
        for n in neighbors(id) {
            if !prev.contains_key(n) && passable(g, seat, n) {
                prev.insert(n, Some(id));
                queue.push_back(n);
            }
        }
    }
    None
}

pub fn spend_atlas(g: &mut Game, seat: Seat) {
    loop {
        let step = atlas_targets().iter().find_map(|t| first_step(g, seat, t));
        match step.or_else(|| super::atlas::choice(g, seat)) {
            Some(id) => unlock_node(g, seat, id),
            None => break,
        }
    }
}

fn tickets(g: &Game, s: Seat, t: Item) -> usize {
    g.world.players[s].items.iter().filter(|i| **i == t).count()
}

fn value(i: Item) -> f64 {
    if ITEM_COMPONENTS.contains(&i) {
        let made: Vec<f64> = RECIPES.iter().filter(|(_, a, b)| *a == i || *b == i).map(|r| item_value(r.0)).collect();
        if made.is_empty() { item_value(i) } else { made.iter().sum::<f64>() / made.len() as f64 }
    } else {
        item_value(i)
    }
}

fn exchange_pool(old: Item) -> Option<&'static [Item]> {
    if ITEM_COMPONENTS_NO_FOSSIL_OR_SCARF.contains(&old) || FOSSIL_STONES.contains(&old) {
        Some(&ITEM_COMPONENTS_NO_FOSSIL_OR_SCARF)
    } else if SYNERGY_STONES.contains(&old) {
        Some(&SYNERGY_STONES)
    } else if CRAFTABLE_ITEMS_NO_SCARVES.contains(&old) {
        Some(&CRAFTABLE_NO_STONES_OR_SCARVES)
    } else {
        None
    }
}

pub fn exchange(g: &mut Game, s: Seat) {
    if g.state.players[s].v7fix & EXCHANGE == 0 {
        return;
    }
    while g.world.players[s].items.contains(&Item::EXCHANGE_TICKET) {
        let best = g.world.players[s]
            .items
            .iter()
            .filter_map(|&i| {
                let pool = exchange_pool(i)?;
                let others: Vec<f64> = pool.iter().filter(|x| **x != i).map(|x| value(*x)).collect();
                let gain = others.iter().sum::<f64>() / others.len().max(1) as f64 - value(i);
                Some((i, gain))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let Some((item, _)) = best.filter(|b| b.1 > 0.5) else { break };
        let before = tickets(g, s, Item::EXCHANGE_TICKET);
        dispatch(g, Command::DragDropCombine { player: s, item_a: Item::EXCHANGE_TICKET, item_b: item });
        if tickets(g, s, Item::EXCHANGE_TICKET) >= before {
            break;
        }
    }
}

pub fn recycle(g: &mut Game, s: Seat) {
    if g.state.players[s].v7fix & RECYCLE == 0 || g.state.stage_level < 10. {
        return;
    }
    let mean = CRAFTABLE_NO_STONES_OR_SCARVES.iter().map(|i| item_value(*i)).sum::<f64>()
        / CRAFTABLE_NO_STONES_OR_SCARVES.len() as f64;
    while g.world.players[s].items.contains(&Item::RECYCLE_TICKET) {
        let worst = g.world.players[s]
            .items
            .iter()
            .copied()
            .filter(|i| CRAFTABLE_NO_STONES_OR_SCARVES.contains(i) && item_value(*i) < mean)
            .min_by(|a, b| item_value(*a).total_cmp(&item_value(*b)));
        let Some(item) = worst else {
            let unit = super::scoring::active(g, s)
                .into_iter()
                .filter_map(|id| {
                    let held = g.world[id].items.values();
                    let weak = held
                        .iter()
                        .filter(|i| CRAFTABLE_NO_STONES_OR_SCARVES.contains(i))
                        .map(|i| item_value(*i))
                        .fold(f64::INFINITY, f64::min);
                    (weak < mean).then_some((id, weak))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1));
            let Some((id, _)) = unit else { break };
            let before = tickets(g, s, Item::RECYCLE_TICKET);
            super::scoring::equip(g, s, Item::RECYCLE_TICKET, id);
            if tickets(g, s, Item::RECYCLE_TICKET) >= before {
                break;
            }
            continue;
        };
        let before = tickets(g, s, Item::RECYCLE_TICKET);
        dispatch(g, Command::DragDropCombine { player: s, item_a: Item::RECYCLE_TICKET, item_b: item });
        if tickets(g, s, Item::RECYCLE_TICKET) >= before {
            break;
        }
    }
}
