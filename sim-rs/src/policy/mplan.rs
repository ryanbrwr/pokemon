//! Scripted macro plans for the hero seat (`PAC_MPLAN`). A plan overlays the policy's economy: it can forbid the
//! policy's own `xp` and `reroll` actions below a gold floor or above a level cap, and it levels and rolls on its
//! own at the end of each pick phase.
//! Buying, selling, items and fielding stay with the policy. Rolls buy copies of families the hero already
//! holds (fielded evolvable units and pairs), so every plan reacts to the shop it actually sees.
use super::scoring::{active, family};
use crate::{
    enums::Pkm,
    game::{Game, Seat, commands::{Command, dispatch}, models::experience},
};
use std::collections::HashMap;

pub struct Plan {
    pub name: &'static str,
    /// (stage, level): reach `level` once `stage` arrives, spending down to `lvl_floor`.
    sched: &'static [(f64, f64)],
    lvl_floor: f64,
    /// Above this bank, surplus gold also buys XP (towards level 9).
    lvl_surplus: f64,
    /// From `roll_stage`, roll down to `roll_reserve` for held families.
    roll_stage: f64,
    roll_reserve: f64,
    /// Before `roll_stage`, slow-roll gold above `slow_bank` for pairs only.
    slow_bank: f64,
    /// Rolling only once the hero has at least this level.
    roll_min_level: f64,
    /// Before `hold_until`, the policy may not buy XP or roll below `bank` gold, nor buy XP past `cap` level.
    bank: f64,
    cap: f64,
    hold_until: f64,
}

pub const PLANS: [Plan; 6] = [
    Plan { name: "default", sched: &[], lvl_floor: 0., lvl_surplus: f64::MAX, roll_stage: f64::MAX, roll_reserve: 0., slow_bank: f64::MAX, roll_min_level: 0., bank: 0., cap: 9., hold_until: 0. },
    Plan { name: "econ50", sched: &[], lvl_floor: 0., lvl_surplus: 54., roll_stage: 22., roll_reserve: 30., slow_bank: f64::MAX, roll_min_level: 0., bank: 50., cap: 9., hold_until: 22. },
    Plan { name: "fast8", sched: &[(12., 6.), (15., 7.), (19., 8.)], lvl_floor: 10., lvl_surplus: f64::MAX, roll_stage: 20., roll_reserve: 10., slow_bank: f64::MAX, roll_min_level: 8., bank: 30., cap: 9., hold_until: 19. },
    Plan { name: "reroll6", sched: &[(12., 6.)], lvl_floor: 10., lvl_surplus: f64::MAX, roll_stage: f64::MAX, roll_reserve: 0., slow_bank: 30., roll_min_level: 6., bank: 0., cap: 6., hold_until: 22. },
    Plan { name: "roll17", sched: &[(16., 7.)], lvl_floor: 10., lvl_surplus: f64::MAX, roll_stage: 17., roll_reserve: 10., slow_bank: f64::MAX, roll_min_level: 7., bank: 0., cap: 9., hold_until: 0. },
    Plan { name: "tempo", sched: &[(9., 5.), (12., 6.), (15., 7.), (19., 8.)], lvl_floor: 4., lvl_surplus: f64::MAX, roll_stage: f64::MAX, roll_reserve: 0., slow_bank: f64::MAX, roll_min_level: 0., bank: 0., cap: 9., hold_until: 0. },
];

pub fn parse_set(s: &str) -> Result<Vec<u8>, String> {
    s.split(',')
        .map(|x| {
            let x = x.trim();
            PLANS
                .iter()
                .position(|p| p.name == x)
                .or_else(|| x.parse::<usize>().ok().filter(|&i| i < PLANS.len()))
                .map(|i| i as u8)
                .ok_or_else(|| format!("unknown macro plan {x}"))
        })
        .collect()
}

fn target_level(p: &Plan, stage: f64) -> f64 {
    p.sched.iter().filter(|(s, _)| stage >= *s).map(|(_, l)| *l).fold(0., f64::max)
}

/// Families to roll for: fielded units that can still evolve, plus held pairs (two or more copies).
fn wanted(g: &Game, s: Seat, pairs_only: bool) -> HashMap<Pkm, u32> {
    let mut held: HashMap<Pkm, (u32, bool)> = HashMap::new();
    let field = active(g, s);
    for id in g.world.players[s].board.keys() {
        let u = &g.world[id];
        if u.evolution == Pkm::DEFAULT || u.evolution_rule != "count" {
            continue;
        }
        let e = held.entry(family(u.name)).or_insert((0, false));
        e.0 += if u.stars >= 2. { 3 } else { 1 };
        e.1 |= field.contains(&id);
    }
    held.into_iter().filter(|(_, (n, f))| *n % 3 == 2 || (!pairs_only && *f)).map(|(k, (n, _))| (k, n)).collect()
}

fn roll(g: &mut Game, s: Seat, reserve: f64, pairs_only: bool) {
    let rule = g.state.special_game_rule;
    for _ in 0..40 {
        let want = wanted(g, s, pairs_only);
        if want.is_empty() {
            return;
        }
        for idx in 0..g.state.players[s].shop.len() {
            let n = g.state.players[s].shop[idx];
            if n != Pkm::DEFAULT
                && want.contains_key(&family(n))
                && g.world.players[s].money >= crate::game::shop::get_buy_price(g, n, rule) + reserve
            {
                dispatch(g, Command::BuyPokemon { player: s, index: idx });
            }
        }
        let p = &g.world.players[s];
        if p.shop_free_rolls <= 0.0 && p.money < 2.0 + reserve {
            return;
        }
        dispatch(g, Command::ShopReroll { player: s });
    }
}

fn level_to(g: &mut Game, s: Seat, target: f64, floor: f64) {
    let cost = experience::get_level_up_cost(g.state.special_game_rule);
    for _ in 0..40 {
        let p = &g.world.players[s];
        if p.level >= target || p.money < cost + floor || !experience::can_level_up(g, s) {
            return;
        }
        dispatch(g, Command::LevelUp { player: s });
    }
}

/// Runs plan `id` at the end of the hero's pick phase. Plan 0 is the policy's default and does nothing.
pub fn apply(g: &mut Game, s: Seat, id: u8) {
    let Some(p) = PLANS.get(id as usize).filter(|_| id > 0) else { return };
    if !g.state.players[s].alive {
        return;
    }
    let stage = g.state.stage_level;
    level_to(g, s, target_level(p, stage), p.lvl_floor);
    level_to(g, s, 9., p.lvl_surplus);
    if g.world.players[s].level < p.roll_min_level {
        return;
    }
    if stage >= p.roll_stage {
        roll(g, s, p.roll_reserve, false);
    } else if p.slow_bank < f64::MAX {
        roll(g, s, p.slow_bank, true);
    }
}

/// Whether plan `id` forbids the policy's own action of kind `kind` (1 = reroll, 2 = xp) right now.
pub fn blocks(g: &Game, s: Seat, id: u8, kind: i32) -> bool {
    let Some(p) = PLANS.get(id as usize).filter(|_| id > 0) else { return false };
    if g.state.stage_level >= p.hold_until {
        return false;
    }
    let pl = &g.world.players[s];
    match kind {
        1 => pl.shop_free_rolls <= 0. && pl.money - 2. < p.bank,
        2 => pl.money - 4. < p.bank || pl.level >= p.cap,
        _ => false,
    }
}
