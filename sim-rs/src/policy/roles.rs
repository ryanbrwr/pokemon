//! Scoring of frontline, damage and support roles in draft-fit.ts and board-rating.ts.
use super::{Policy, scoring::stat};
use crate::{data::synergy_thresholds, enums::*, game::Game, js::OrderedMap, models::pokemon::Pid};
const SUSTAIN: &[Ability] = &[
    Ability::PROTECT,
    Ability::RECOVER,
    Ability::BIDE,
    Ability::KING_SHIELD,
    Ability::IRON_DEFENSE,
    Ability::COTTON_GUARD,
    Ability::LUNAR_BLESSING,
    Ability::PSYSHIELD_BASH,
    Ability::SPIKY_SHIELD,
    Ability::SHIELDS_UP,
    Ability::STOCKPILE,
    Ability::SLACK_OFF,
];
const SUPPORT: &[Ability] = &[
    Ability::LUNAR_BLESSING,
    Ability::HELPING_HAND,
    Ability::WISH,
    Ability::FOLLOW_ME,
    Ability::AFTER_YOU,
    Ability::SOFT_BOILED,
    Ability::TAILWIND,
    Ability::NUTRIENTS,
    Ability::COSMIC_POWER_MOON,
    Ability::PURIFY,
    Ability::COSMIC_POWER_SUN,
    Ability::PSYCHIC_SURGE,
    Ability::MISTY_SURGE,
    Ability::AQUA_RING,
    Ability::DARK_VOID,
    Ability::FAIRY_LOCK,
    Ability::DISARMING_VOICE,
    Ability::MOONGEIST_BEAM,
];
const AREA: &[Ability] = &[
    Ability::ORIGIN_PULSE,
    Ability::PRECIPICE_BLADES,
    Ability::THUNDER,
    Ability::MOONGEIST_BEAM,
    Ability::BLIZZARD,
    Ability::DRACO_METEOR,
    Ability::STEAM_ERUPTION,
    Ability::EXPLOSION,
    Ability::BOOMBURST,
    Ability::MIND_BLOWN,
    Ability::GLACIATE,
    Ability::CORE_ENFORCER,
    Ability::WILDBOLT_STORM,
    Ability::BLEAKWIND_STORM,
    Ability::SANDSEAR_STORM,
    Ability::SPRINGTIDE_STORM,
    Ability::PSYSTRIKE,
];
const LOW: &[Ability] = &[
    Ability::TELEPORT,
    Ability::PROTECT,
    Ability::NUTRIENTS,
    Ability::AQUA_RING,
    Ability::WISH,
    Ability::TAILWIND,
    Ability::FOLLOW_ME,
    Ability::AFTER_YOU,
    Ability::LUNAR_BLESSING,
    Ability::IRON_DEFENSE,
];
const DEFENSIVE: &[Item] = &[
    Item::MAX_REVIVE,
    Item::SHINY_CHARM,
    Item::POKE_DOLL,
    Item::ROCKY_HELMET,
    Item::ASSAULT_VEST,
];
const OFFENSIVE: &[Item] = &[
    Item::SOUL_DEW,
    Item::SCOPE_LENS,
    Item::SHELL_BELL,
    Item::WIDE_LENS,
    Item::RAZOR_FANG,
];
pub(super) fn item_roles(item: Item) -> (f64, f64) {
    (
        stat(item, Stat::HP) / 52.
            + (stat(item, Stat::DEF) + stat(item, Stat::SPE_DEF)) / 12.
            + if DEFENSIVE.contains(&item) { 1.8 } else { 0. },
        stat(item, Stat::ATK) / 8.
            + stat(item, Stat::AP) / 28.
            + stat(item, Stat::PP) / 17.
            + stat(item, Stat::SPEED) / 16.
            + if OFFENSIVE.contains(&item) { 1.6 } else { 0. },
    )
}
pub(super) struct Role {
    pub tank: f64,
    pub damage: f64,
    pub support: f64,
    pub base: f64,
    pub slots: usize,
}
pub(super) fn profile(g: &Game, id: Pid) -> Role {
    let u = &g.world[id];
    let items = u.items.values();
    let held: Vec<_> = items
        .iter()
        .filter(|i| !ITEM_COMPONENTS.contains(i) && !UNHOLDABLE_ITEMS.contains(i))
        .map(|i| item_roles(*i))
        .collect();
    let tank_items = held.iter().map(|i| i.0).sum::<f64>();
    let damage_items = held.iter().map(|i| i.1).sum::<f64>();
    let guard = u.def.min(u.spe_def) + u.def.max(u.spe_def) * 0.42;
    let melee = u.range <= 1.;
    Role {
        base: u.max_hp / 44. + u.stars * 2.8 + u.atk / 4. + guard / 13. + held.len() as f64 * 1.15,
        tank: u.max_hp * (1. + 44f64.min(guard) / 95.) / 24. * if melee { 1. } else { 0.27 }
            + if SUSTAIN.contains(&u.skill) { 3.8 } else { 0. }
            + tank_items * if melee { 1. } else { 0.4 },
        damage: (u.atk * (0.8 + u.speed / 180.) / 3.4
            + if AREA.contains(&u.skill) { 5.5 } else { 0. }
            + (u.range.min(4.) - 1.) * 1.3
            + damage_items)
            * if LOW.contains(&u.skill) { 0.48 } else { 1. },
        support: if SUPPORT.contains(&u.skill) {
            2.4 + ((105. - u.max_pp) / 33.).max(0.)
        } else {
            0.
        },
        slots: if u.can_hold_items {
            3usize.saturating_sub(items.len())
        } else {
            0
        },
    }
}
pub(super) fn role_score(
    g: &Game,
    team: &[Pid],
    counts: &OrderedMap<Synergy, f64>,
    p: &Policy,
) -> f64 {
    if (p.role_lineup == 0. || team.len() < 4) && (p.fitted_lineup == 0. || team.len() < 5) {
        return 0.;
    }
    let roles: Vec<_> = team.iter().map(|id| profile(g, *id)).collect();
    let mut tanks: Vec<_> = roles.iter().map(|r| r.tank).collect();
    let mut damage: Vec<_> = roles.iter().map(|r| r.damage).collect();
    let support = roles.iter().map(|r| r.support).sum::<f64>();
    tanks.sort_by(|a, b| b.total_cmp(a));
    damage.sort_by(|a, b| b.total_cmp(a));
    let mut result = (0.47 * tanks[0]
        + 0.32 * tanks[1]
        + 0.64 * damage[0]
        + 0.3 * damage[1]
        + support.min(9.) * 0.5)
        * p.role_lineup;
    if p.fitted_lineup > 0. && team.len() >= 5 {
        let values = feature_vector(g, team, counts, &tanks, &damage, support);
        let weights = if p.fitted_lineup == 3. {
            [
                0., 0.265344, 0., 0., 0.013066, 0.000417, 0.009505, 0.024573, -0.002827, -0.023839,
                0.258219, 0.185071, 0.006310,
            ]
        } else {
            [
                0.124367, 0.209580, 0.571946, -0.124369, -0.083999, 0.077418, 0.392980, 0.627919,
                0.049479, -0.128390, 0.053562, 0.307381, 0.372779,
            ]
        };
        result += values.iter().zip(weights).map(|(v, w)| v * w).sum::<f64>()
            * if p.fitted_lineup == 2. { 24. } else { 12. };
    }
    result
}
pub(super) fn choose_draft(
    g: &mut Game,
    s: usize,
    slots: usize,
    options: &[(usize, f64, Vec<Pid>)],
    next_slot: bool,
) -> Option<usize> {
    use super::scoring::benchable;
    use crate::game::pokemon::{can_be_placed, does_count_for_team_size};
    if options.len() < 2 || slots < 2 {
        return None;
    }
    let owned: Vec<_> = g.world.players[s]
        .board
        .keys()
        .into_iter()
        .filter(|id| can_be_placed(g, *id))
        .collect();
    let permanent: Vec<_> = owned
        .iter()
        .copied()
        .filter(|id| g.world[*id].position_y > 0 && !does_count_for_team_size(g, *id))
        .collect();
    let field: Vec<_> = owned
        .iter()
        .copied()
        .filter(|id| g.world[*id].position_y > 0 && does_count_for_team_size(g, *id))
        .collect();
    if field.len() > slots {
        return None;
    }
    let mut bench: Vec<_> = owned
        .iter()
        .copied()
        .filter(|id| g.world[*id].position_y == 0 && does_count_for_team_size(g, *id))
        .collect();
    bench.sort_by(|a, b| profile(g, *b).base.total_cmp(&profile(g, *a).base));
    bench.truncate(5);
    let mut spare: [f64; 2] = [0., 0.];
    for &i in &g.world.players[s].items {
        if !ITEM_COMPONENTS.contains(&i) && !UNHOLDABLE_ITEMS.contains(&i) {
            let (a, b) = item_roles(i);
            spare[0] = spare[0].max(a);
            spare[1] = spare[1].max(b)
        }
    }
    let score = |g: &mut Game, team: &[Pid]| {
        let units: Vec<_> = team.iter().chain(&permanent).copied().collect();
        let original = g.world.pokemons.len();
        let mut ids = vec![];
        for id in &units {
            let mut copy = g.world[*id].clone();
            copy.position_y = 1;
            ids.push(Pid(g.world.pokemons.len() as u32));
            g.world.pokemons.push(copy)
        }
        let bonus = g.world.players[s].bonus_synergies.clone();
        let counts = crate::models::synergies::compute_synergies_rule(
            &mut g.world,
            &ids,
            &bonus,
            g.state.special_game_rule,
        );
        g.world.pokemons.truncate(original);
        let mut result = 0.;
        for t in counts.keys() {
            let level = synergy_thresholds(t)
                .iter()
                .filter(|v| **v <= counts.get(t).unwrap())
                .count();
            result += level as f64
                * match t {
                    Synergy::BABY => 1.5,
                    Synergy::WATER => 2.1,
                    _ => 3.3,
                }
                + level.saturating_sub(1) as f64 * 1.2
        }
        let profiles: Vec<_> = units.iter().map(|id| profile(g, *id)).collect();
        let mut tanks: Vec<_> = profiles.iter().map(|r| r.tank).collect();
        let mut damage: Vec<_> = profiles.iter().map(|r| r.damage).collect();
        let mut support: Vec<_> = profiles.iter().map(|r| r.support).collect();
        for group in [&mut tanks, &mut damage, &mut support] {
            group.sort_by(|a, b| b.total_cmp(a));
            group.resize(group.len().max(2), 0.)
        }
        let tank = profiles
            .iter()
            .zip(&units)
            .any(|(r, id)| r.slots > 0 && r.tank >= 8. && g.world[*id].range <= 1.);
        let carry = profiles.iter().any(|r| r.slots > 0 && r.damage >= 8.);
        result
            + (tanks[0] * 0.92 + tanks[1] * 0.63)
            + (damage[0] * 0.92 + damage[1] * 0.51)
            + support[0]
            + support[1] * 0.63
            + profiles.iter().map(|r| r.base).sum::<f64>()
            + if tank { spare[0].min(5.) * 0.65 } else { 0. }
            + if carry { spare[1].min(5.) * 0.65 } else { 0. }
    };
    let make_base = |g: &mut Game, cap: usize| {
        let mut team = field.clone();
        while team.len() < cap {
            let mut best = None;
            for &id in &bench {
                if !team.contains(&id) {
                    let mut next = team.clone();
                    next.push(id);
                    let value = score(g, &next);
                    if best.is_none_or(|(_, v)| value > v) {
                        best = Some((id, value))
                    }
                }
            }
            if let Some((id, _)) = best {
                team.push(id)
            } else {
                break;
            }
        }
        let mut best = (team.clone(), score(g, &team));
        for &id in &bench {
            if !team.contains(&id) {
                for (i, &out) in team.iter().enumerate() {
                    if benchable(g, out) {
                        let mut candidate = team.clone();
                        candidate[i] = id;
                        let v = score(g, &candidate);
                        if v > best.1 {
                            best = (candidate, v)
                        }
                    }
                }
            }
        }
        best
    };
    let now = make_base(g, slots);
    let future = next_slot.then(|| make_base(g, slots + 1));
    let gain = |g: &mut Game, base: &(Vec<Pid>, f64), draft: &[Pid], cap: usize| {
        let mut high = base.1;
        let mut test = |incoming: &[Pid]| {
            let n = (base.0.len() + incoming.len()).saturating_sub(cap);
            let candidates: Vec<_> = base
                .0
                .iter()
                .copied()
                .filter(|id| benchable(g, *id))
                .collect();
            let mut add = |removed: &[Pid]| {
                let team: Vec<_> = base
                    .0
                    .iter()
                    .filter(|id| !removed.contains(id))
                    .chain(incoming)
                    .copied()
                    .collect();
                high = high.max(score(g, &team))
            };
            match n {
                0 => add(&[]),
                1 => {
                    for &c in &candidates {
                        add(&[c])
                    }
                }
                2 => {
                    for (i, &c) in candidates.iter().enumerate() {
                        for &d in &candidates[i + 1..] {
                            add(&[c, d])
                        }
                    }
                }
                _ => {}
            }
        };
        for &id in draft {
            test(&[id])
        }
        if draft.len() == 2 {
            test(draft)
        }
        high - base.1
    };
    let mut ranked = vec![];
    for (index, _, entries) in options {
        let draft: Vec<_> = entries
            .iter()
            .copied()
            .filter(|id| can_be_placed(g, *id) && does_count_for_team_size(g, *id))
            .collect();
        if draft.is_empty() || draft.len() > 2 {
            continue;
        }
        let current = gain(g, &now, &draft, slots);
        let next = future
            .as_ref()
            .map_or(current, |b| gain(g, b, &draft, slots + 1));
        ranked.push((*index, current * 0.8 + next * 0.2))
    }
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let (idx, value) = *ranked.first()?;
    (value > 0. && ranked.get(1).is_none_or(|v| value - v.1 > 0.25)).then_some(idx)
}

fn feature_vector(
    g: &Game,
    team: &[Pid],
    counts: &OrderedMap<Synergy, f64>,
    tanks: &[f64],
    damage: &[f64],
    support: f64,
) -> [f64; 13] {
    let mut stars = 0.;
    let mut completed = 0.;
    let mut components = 0.;
    let mut rare = 0.;
    for &id in team {
        let u = &g.world[id];
        stars += u.stars;
        rare += f64::from(matches!(u.rarity, Rarity::LEGENDARY | Rarity::ULTRA));
        for item in u.items.values() {
            if ITEM_COMPONENTS.contains(&item) {
                components += 1.
            } else {
                completed += 1.
            }
        }
    }
    let tiers: Vec<_> = counts
        .keys()
        .into_iter()
        .map(|t| {
            synergy_thresholds(t)
                .iter()
                .filter(|v| **v <= counts.get(t).unwrap())
                .count()
        })
        .collect();
    [
        team.len() as f64,
        stars / 2.,
        completed,
        components,
        tanks.first().copied().unwrap_or(0.) / 7.,
        tanks.get(1).copied().unwrap_or(0.) / 7.,
        damage.first().copied().unwrap_or(0.) / 6.,
        damage.get(1).copied().unwrap_or(0.) / 6.,
        support / 5.,
        tiers.iter().filter(|n| **n >= 1).count() as f64,
        tiers.iter().sum::<usize>() as f64,
        2. * tiers.iter().filter(|n| **n >= 3).count() as f64,
        rare,
    ]
}
pub(crate) fn board_features(
    g: &Game,
    team: &[Pid],
    counts: &OrderedMap<Synergy, f64>,
) -> [f64; 13] {
    let roles: Vec<_> = team.iter().map(|id| profile(g, *id)).collect();
    let mut tank: Vec<_> = roles.iter().map(|r| r.tank).collect();
    tank.sort_by(|a, b| b.total_cmp(a));
    let mut damage: Vec<_> = roles.iter().map(|r| r.damage).collect();
    damage.sort_by(|a, b| b.total_cmp(a));
    feature_vector(
        g,
        team,
        counts,
        &tank,
        &damage,
        roles.iter().map(|r| r.support).sum(),
    )
}
