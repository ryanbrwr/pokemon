//! port of models/colyseus-models/synergies.ts game-side helpers. Owner: batch `player`.
//! `computeSynergies` / `addSynergiesGivenByItems` / `countActiveSynergies` /
//! `hasSynergyActive` are ported in core (src/models/synergies.rs, Player methods): reuse them.

use crate::enums::*;
use crate::game::{Game, Seat};

// port of synergies.ts:Synergies.hasSynergyTriggerOrMore(type, level)
pub fn has_synergy_trigger_or_more(g: &mut Game, player: Seat, t: Synergy, level: f64) -> bool {
    level >= 1.0 && level.fract() == 0.0 && crate::data::synergy_thresholds(t)
        .get((level - 1.0) as usize).is_some_and(|threshold| g.world.players[player].synergy(t) >= *threshold)
}

// port of synergies.ts:Synergies.getActiveSynergies
pub fn get_active_synergies(g: &mut Game, player: Seat) -> Vec<Synergy> {
    let p = &g.world.players[player];
    p.synergies.keys().into_iter().filter(|t| p.has_synergy_active(*t)).collect()
}

// port of synergies.ts:Synergies.getActiveSynergyTiers
pub fn get_active_synergy_tiers(g: &mut Game, player: Seat) -> Vec<EffectEnum> {
    g.world.players[player].synergies.keys().into_iter().filter_map(|t| {
        let tier = get_synergy_tier(g, player, t).checked_sub(1)?;
        crate::data::synergy_tiers(t).get(tier).copied()
    }).collect()
}

// port of synergies.ts:sortSynergies(synergies) (level, then tier reached, then reverse enum order)
pub fn sort_synergies(g: &Game, player: Seat) -> Vec<(Synergy, f64)> {
    let mut entries = g.world.players[player].synergies.entries();
    let index = |s: Synergy| Synergy::ALL.iter().position(|x| *x == s).unwrap_or(0) as i64;
    entries.sort_by(|(a, x), (b, y)| {
        if x == y {
            let (t1, t2) = (get_synergy_tier(g, player, *a), get_synergy_tier(g, player, *b));
            if t1 == t2 {
                (index(*b) - index(*a)).cmp(&0)
            } else {
                t2.cmp(&t1)
            }
        } else {
            y.partial_cmp(x).unwrap_or(std::cmp::Ordering::Equal)
        }
    });
    entries
}

// port of synergies.ts:Synergies.getTopSynergies(amount)
pub fn get_top_synergies(g: &mut Game, player: Seat, amount: Option<usize>) -> Vec<Synergy> {
    let mut entries: Vec<_> = sort_synergies(g, player).into_iter().filter(|(s, _)| *s != Synergy::STELLAR).collect();
    if let Some(limit) = amount.filter(|n| *n > 0) {
        entries.truncate(limit);
    } else if let Some((_, max)) = entries.first().copied() {
        entries.retain(|(_, count)| *count >= max);
    }
    entries.into_iter().map(|(t, _)| t).collect()
}

// port of synergies.ts:getSynergyTier(synergies, type)
pub fn get_synergy_tier(g: &Game, player: Seat, t: Synergy) -> usize {
    let v = g.world.players[player].synergy(t);
    crate::data::synergy_thresholds(t).iter().filter(|th| v >= **th).count()
}

// port of synergies.ts:getWildChance(player, stageLevel)
pub fn get_wild_chance(g: &mut Game, player: Seat, stage_level: f64) -> f64 {
    let pve = stage_level == 0.0 || crate::game::data::game_data().pve_stages.get(crate::js::json_number(stage_level)).is_some();
    let active = get_synergy_tier(g, player, Synergy::WILD) > 0;
    let base = if pve || active { 6.0 } else { 0.0 };
    let stars: f64 = g.world.players[player].board.keys().into_iter()
        .map(|pid| &g.world.pokemons[pid.0 as usize])
        .filter(|p| p.position_y != 0 && p.types.has(Synergy::WILD))
        .map(|p| p.stars).sum();
    (base + if active { stars * 0.5 } else { 0.0 }) / 100.0
}
