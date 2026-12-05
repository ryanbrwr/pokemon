//! Policy menu features and public-lobby observations from reinforcement.ts.
use crate::{
    data,
    enums::*,
    game::{
        Game, Seat,
        data::game_data,
        enums::{GamePhaseState, PkmProposition},
        pokemon, shop, utils,
    },
    models::pokemon::Pid,
    training::ActionOption,
    worker::actions::ActionView,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
fn completed(items: impl Iterator<Item = Item>) -> f64 {
    items.filter(|x| !ITEM_COMPONENTS.contains(x)).count() as f64
}
pub fn public_lobby_observation(g: &Game, seat: Seat) -> Vec<f64> {
    let visible = |s: Seat| {
        let p = &g.world.players[s];
        let f: Vec<_> = p
            .board
            .keys()
            .into_iter()
            .filter(|&id| g.world[id].position_y > 0 && pokemon::does_count_for_team_size(g, id))
            .map(|id| &g.world[id])
            .collect();
        let tiers = p
            .synergies
            .entries()
            .into_iter()
            .map(|(t, n)| {
                data::synergy_thresholds(t)
                    .iter()
                    .filter(|&&v| v <= n)
                    .count()
            })
            .sum::<usize>();
        let mut values = [
            p.life / 100.,
            p.streak / 8.,
            p.level / 9.,
            f.len() as f64 / 9.,
            tiers as f64 / 12.,
            f.iter().map(|u| u.stars).sum::<f64>() / 24.,
            f.iter().map(|u| u.max_hp).sum::<f64>() / 1800.,
            f.iter().map(|u| u.atk).sum::<f64>() / 220.,
            f.iter().fold(0., |s, u| s + u.def + u.spe_def) / 280.,
            f.iter()
                .map(|u| completed(u.items.values().into_iter()))
                .sum::<f64>()
                / 20.,
        ];
        for x in &mut values[1..] {
            *x = x.clamp(-1., 1.)
        }
        values
    };
    let own = visible(seat);
    let rivals: Vec<_> = (0..g.seats())
        .filter(|&s| s != seat && g.state.players[s].alive)
        .map(visible)
        .collect();
    let mut output = vec![];
    for i in 0..10 {
        if rivals.is_empty() {
            output.extend([0.; 3]);
            continue;
        }
        let n = rivals.len() as f64;
        let avg = rivals.iter().map(|r| r[i]).sum::<f64>() / n;
        output.extend([
            avg,
            own[i]
                - rivals
                    .iter()
                    .map(|r| r[i])
                    .fold(f64::NEG_INFINITY, f64::max),
            (rivals.iter().map(|r| (r[i] - avg).powi(2)).sum::<f64>() / n).sqrt(),
        ]);
    }
    output
}
/// `token(prefix + name)` without building the string.
fn label(prefix: &str, name: &str) -> usize {
    prefix.encode_utf16().chain(name.encode_utf16()).fold(2166136261u32, |h, c| {
        (h ^ u32::from(c)).wrapping_mul(16777619)
    }) as usize
        % 512
}
/// `data::get_pokemon_data` without cloning the entry.
fn pokemon_data(name: Pkm) -> std::borrow::Cow<'static, data::PokemonData> {
    match data::data().pokemon_data.get(&name) {
        Some(d) => std::borrow::Cow::Borrowed(d),
        None => std::borrow::Cow::Owned(data::get_pokemon_data(name)),
    }
}
fn item_features(item: Item) -> [f64; 5] {
    let stats = data::item_stats(item);
    [
        (Stat::HP, 160.),
        (Stat::DEF, 20.),
        (Stat::ATK, 20.),
        (Stat::AP, 100.),
        (Stat::PP, 40.),
    ]
    .map(|(stat, scale)| {
        stats
            .iter()
            .find(|(s, _)| *s == stat)
            .map_or(0., |(_, v)| v / scale)
    })
}
fn recipe(a: Item, b: Item) -> Option<Item> {
    game_data()
        .config("ItemRecipe")?
        .as_object()?
        .iter()
        .find_map(|(name, parts)| {
            ((parts[0] == a.as_str() && parts[1] == b.as_str())
                || (parts[0] == b.as_str() && parts[1] == a.as_str()))
            .then(|| Item::parse(name))
            .flatten()
        })
}
fn hypot(x: f64, y: f64) -> f64 {
    let m = x.abs().max(y.abs());
    if m == 0. {
        0.
    } else {
        m * ((x / m).powi(2) + (y / m).powi(2)).sqrt()
    }
}
pub fn action_features<A: ActionView>(
    g: &Game,
    seat: Seat,
    actions: &[A],
    entities: bool,
    effects: bool,
    intents: bool,
    late: bool,
) -> Result<Vec<ActionOption>, String> {
    let p = &g.world.players[seat];
    let ps = &g.state.players[seat];
    // Carousel movement features only read avatars, items, portals and synergies.
    let movement_only = g.state.phase == GamePhaseState::TOWN && actions.iter().all(|a| {
        matches!(a.kind(), Some("town" | "steer"))
            || !effects && a.kind() == Some("advance")
    });
    let ids = if movement_only { Vec::new() } else { p.board.keys() };
    let mut squares = HashMap::new();
    let mut units = HashMap::new();
    let mut counts = HashMap::new();
    let mut field = vec![];
    let mut bench = vec![];
    let mut fielded = 0.;
    for &id in &ids {
        let u = &g.world[id];
        units.insert(u.id.as_str(), id);
        squares.insert(u.position_x + 8 * u.position_y, id);
        *counts.entry(u.name).or_insert(0usize) += 1;
        if u.position_y > 0 {
            field.push(id);
            if pokemon::does_count_for_team_size(g, id) {
                fielded += 1.
            }
        } else if u.position_y == 0
            && pokemon::can_be_placed(g, id)
            && pokemon::does_count_for_team_size(g, id)
        {
            bench.push(id)
        }
    }
    let capacity = utils::max_team_size(p.level, g.state.special_game_rule);
    let room = f64::from(fielded < capacity);
    let price = |name| shop::get_buy_price(g, name, g.state.special_game_rule);
    let count = |name| counts.get(&name).copied().unwrap_or(0) as f64;
    let family = |name| pkm_family(name).unwrap_or(name);
    let matchup = |added: &[Synergy], removed: &[Synergy]| {
        let mut visited = 0u64;
        let (mut gain, mut loss, mut total, mut near) = (0., 0., 0., 0.);
        for t in added.iter().chain(removed) {
            let bit = 1u64 << (*t as u32);
            if visited & bit != 0 {
                continue;
            }
            visited |= bit;
            let old = p.synergies.get(*t).unwrap_or(0.);
            let next = old + f64::from(added.contains(t)) - f64::from(removed.contains(t));
            let tiers = data::synergy_thresholds(*t);
            gain += tiers.iter().filter(|&&v| old < v && v <= next).count() as f64;
            loss += tiers.iter().filter(|&&v| next < v && v <= old).count() as f64;
            total += old;
            near += f64::from(tiers.contains(&(next + 1.)));
        }
        [gain / 3., loss / 3., total / 16., near / 3.]
    };
    let entity = |name, added: Option<&[Synergy]>, removed: &[Synergy]| {
        let u = pokemon_data(name);
        let mut f = vec![
            u.hp / 260.,
            u.pp / 160.,
            u.stars / 3.,
            u.range / 6.,
            count(name) / 3.,
        ];
        f.extend(matchup(added.unwrap_or(&u.types), removed));
        f
    };
    let buy = |name, price| {
        let u = pokemon_data(name);
        let shares = field
            .iter()
            .filter(|&&id| family(g.world[id].name) == family(name))
            .count();
        let gains = u
            .types
            .iter()
            .filter(|&&t| {
                data::synergy_thresholds(t).contains(&(p.synergies.get(t).unwrap_or(0.) + 1.))
            })
            .count();
        vec![
            price / 8.,
            u.hp / 220.,
            u.pp / 150.,
            u.range / 5.,
            u.stars / 3.,
            shares as f64 / 3.,
            count(name) / 3.,
            gains as f64 / 3.,
            room,
        ]
    };
    let mut results = Vec::with_capacity(actions.len());
    let mut previews = HashMap::new();
    for a in actions {
        let k = a.kind().ok_or("missing action type")?;
        let mut o = ActionOption {
            kind: k.into(),
            ..Default::default()
        };
        let mut labels = vec![];
        let mut extended = vec![];
        let item = a.item();
        let other = a.other();
        if let Some(i) = item {
            labels.push(label("item/", i.as_str()))
        }
        if let Some(i) = other {
            labels.push(label("other/", i.as_str()))
        }
        let x = a.x();
        let y = a.y();
        let index = a.index().unwrap_or(0) as usize;
        let target = squares
            .get(&(x.unwrap_or(-1.) as i32 + 8 * y.unwrap_or(-1.) as i32))
            .copied();
        let source = if k == "equip" {
            target
        } else {
            a.id().and_then(|id| units.get(id).copied())
        };
        match k {
            "buy" | "remove" => {
                let name = *ps.shop.get(index).ok_or("invalid shop slot")?;
                let cost = price(name);
                o.details = buy(name, cost);
                if entities {
                    o.entities = entity(name, None, &[]);
                    o.entities.extend([
                        ps.shop.iter().filter(|&&n| n == name).count() as f64 / 3.,
                        (p.money - cost) / 50.,
                    ]);
                }
                labels.push(label("pokemon/", name.as_str()));
            }
            "choice" => {
                let c = ps
                    .choices
                    .iter()
                    .find(|c| Some(c.id.as_str()) == a.id())
                    .ok_or("unknown choice")?;
                let names = match c.pokemons.get(index) {
                    None => vec![],
                    Some(PkmProposition::Pkm(n)) => vec![*n],
                    Some(PkmProposition::Duo(n)) => game_data().pkm_duos[n]
                        .iter()
                        .filter_map(|s| Pkm::parse(s))
                        .collect(),
                };
                if let Some(&n) = names.first() {
                    o.details = buy(n, c.costs.get(index).copied().unwrap_or(0.));
                    labels.extend([
                        label("pokemon/", n.as_str()),
                        label("choice/", c.kind.as_str()),
                    ]);
                    if entities {
                        o.entities = entity(n, None, &[]);
                    }
                }
                if let Some(&i) = c.items.get(index) {
                    let f = item_features(i);
                    o.details.extend(f);
                    labels.push(label("item/", i.as_str()));
                    if entities && names.is_empty() {
                        o.entities = f.to_vec();
                    }
                }
                if let Some(&second) = names.get(1) {
                    extended = buy(second, 0.)[1..].to_vec();
                }
            }
            "move" | "switch" | "sell" | "equip" => {
                let t = target.map(|id| &g.world[id]);
                if let Some(id) = source {
                    let u = &g.world[id];
                    let on = u.position_y > 0;
                    let dest = y.unwrap_or(0.) > 0.;
                    let special = (u.name == Pkm::DITTO
                        && target.is_some_and(|id| pokemon::can_be_cloned(g, id)))
                        || (u.name == Pkm::MELTAN && t.is_some_and(|v| v.name == Pkm::MELMETAL));
                    o.details = vec![
                        u.max_hp / 300.,
                        u.atk / 35.,
                        u.stars / 3.,
                        u.range / 5.,
                        u.items.size() as f64 / 3.,
                        f64::from(on),
                        y.unwrap_or(0.) / 3.,
                        (x.unwrap_or(3.5) - 3.5).abs() / 3.5,
                        room,
                        f64::from(t.is_some()),
                        t.map_or(0., |t| t.stars / 3.),
                        x.unwrap_or(u.position_x as f64) / 7.,
                        u.position_x as f64 / 7.,
                        u.position_y as f64 / 3.,
                    ];
                    labels.push(label("pokemon/", u.name.as_str()));
                    if matches!(k, "move" | "switch") {
                        if let Some(t) = t {
                            labels.push(label("target/", t.name.as_str()));
                        }
                        if intents {
                            o.move_intent =
                                Some(if k == "move" && special && (u.name != Pkm::DITTO || !on) {
                                    5
                                } else if on == dest {
                                    usize::from(!on)
                                } else if t.is_some() {
                                    4
                                } else if dest {
                                    2
                                } else {
                                    3
                                });
                        }
                        if effects && !special {
                            let add = if on == dest {
                                None
                            } else if dest {
                                Some(id)
                            } else {
                                target
                            };
                            let rem = if on == dest {
                                None
                            } else if on {
                                Some(id)
                            } else {
                                target
                            };
                            let traits = |id: Option<Pid>| {
                                id.map_or_else(Vec::new, |id| g.world[id].types.values())
                            };
                            let m = matchup(&traits(add), &traits(rem));
                            o.details.extend([
                                f64::from(
                                    add.is_some_and(|i| pokemon::does_count_for_team_size(g, i)),
                                ) - f64::from(
                                    rem.is_some_and(|i| pokemon::does_count_for_team_size(g, i)),
                                ),
                                f64::from(on && dest),
                                f64::from(!on && dest),
                                f64::from(on && !dest),
                                f64::from(on != dest && t.is_some()),
                                f64::from(!on && !dest),
                                m[0],
                                m[1],
                                (add.map_or(0., |i| g.world[i].max_hp)
                                    - rem.map_or(0., |i| g.world[i].max_hp))
                                    / 300.,
                                (add.map_or(0., |i| g.world[i].stars)
                                    - rem.map_or(0., |i| g.world[i].stars))
                                    / 3.,
                            ]);
                        }
                    }
                    if entities {
                        if k == "equip"
                            && let Some(i) = item
                        {
                            o.entities = item_features(i).to_vec();
                            o.entities.extend([
                                u.atk / 35.,
                                u.range / 6.,
                                u.max_hp / 300.,
                                u.ap / 100.,
                                u.max_pp / 150.,
                                u.items.size() as f64 / 3.,
                                f64::from(on),
                            ]);
                            if let Some(tr) = synergy_given_by_item(i) {
                                o.entities.extend(matchup(&[tr], &[]));
                            }
                        } else {
                            let incoming = u.position_y == 0 && dest;
                            let outgoing = on && y == Some(0.);
                            let added = if incoming {
                                Some(u)
                            } else if outgoing {
                                t
                            } else {
                                None
                            };
                            let removed = if incoming {
                                t
                            } else if outgoing {
                                Some(u)
                            } else {
                                None
                            };
                            o.entities = entity(
                                u.name,
                                Some(&added.map_or_else(Vec::new, |v| v.types.values())),
                                &removed.map_or_else(Vec::new, |v| v.types.values()),
                            );
                            o.entities.extend([
                                f64::from(incoming),
                                f64::from(outgoing),
                                f64::from(t.is_some()),
                                (u.max_hp - t.map_or(0., |v| v.max_hp)) / 300.,
                                (u.atk - t.map_or(0., |v| v.atk)) / 35.,
                                (u.stars - t.map_or(0., |v| v.stars)) / 3.,
                                (u.items.size() as f64 - t.map_or(0., |v| v.items.size() as f64))
                                    / 3.,
                            ]);
                        }
                    }
                }
                if let Some(zone) = a.zone() {
                    labels.push(label("zone/", zone))
                }
                if let Some(i) = item {
                    o.details.extend(item_features(i));
                }
                if k == "equip"
                    && let Some(id) = source
                {
                    let u = &g.world[id];
                    o.details
                        .extend([u.ap / 100., u.def / 20., u.spe_def / 20., u.max_pp / 150.]);
                }
            }
            "advance" if effects => {
                let free = (capacity - fielded).max(0.);
                o.details = vec![
                    free / 9.,
                    bench.len() as f64 / 8.,
                    free.min(bench.len() as f64) / 8.,
                    p.items.len() as f64 / 12.,
                    ps.choices.len() as f64 / 4.,
                ];
            }
            "xp" => {
                extended = vec![
                    bench.iter().map(|&i| g.world[i].stars).fold(0., f64::max) / 3.,
                    room,
                    ps.experience_manager.exp_needed / 72.,
                    utils::max_team_size(p.level + 1., g.state.special_game_rule) / 9.,
                ];
            }
            "reroll" | "lock" => {
                if effects && k == "lock" {
                    o.details = vec![f64::from(!ps.shop_locked), f64::from(ps.shop_locked)];
                }
                let offers: Vec<_> = ps
                    .shop
                    .iter()
                    .copied()
                    .filter(|n| *n != Pkm::DEFAULT)
                    .collect();
                let fam: HashSet<_> = field.iter().map(|&i| family(g.world[i].name)).collect();
                extended = vec![
                    offers.len() as f64 / 8.,
                    offers.iter().filter(|&&n| fam.contains(&family(n))).count() as f64 / 8.,
                    offers.iter().filter(|&&n| count(n) > 0.).count() as f64 / 8.,
                    offers.iter().map(|&n| price(n)).fold(0., f64::max) / 8.,
                ];
                if entities {
                    o.entities = ps.shop.iter().take(8).map(|&n| count(n) / 3.).collect();
                    o.entities.resize(8, 0.);
                    o.entities.extend(
                        ps.shop
                            .iter()
                            .take(8)
                            .map(|&n| if n == Pkm::DEFAULT { 0. } else { price(n) / 8. }),
                    );
                }
            }
            "combine" => {
                if let Some(i) = item.zip(other).and_then(|(a, b)| recipe(a, b)) {
                    o.details = item_features(i).to_vec();
                    o.details
                        .push(f64::from(synergy_given_by_item(i).is_some()));
                }
            }
            "town" | "steer" => {
                let avatar = g
                    .state
                    .avatars
                    .iter()
                    .find(|a| a.id == p.id)
                    .ok_or("missing town avatar")?;
                if k == "steer" {
                    let mut targets: Vec<_> = g
                        .state
                        .portals
                        .iter()
                        .filter(|v| v.avatar_id.is_empty())
                        .map(|v| (v.x, v.y))
                        .chain(
                            g.state
                                .floating_items
                                .iter()
                                .filter(|v| v.avatar_id.is_empty())
                                .map(|v| (v.x, v.y)),
                        )
                        .map(|(x, y)| (hypot(x - avatar.x, y - avatar.y), x, y))
                        .collect();
                    targets.sort_by(|a, b| a.0.total_cmp(&b.0));
                    o.details = vec![
                        avatar.x / 700.,
                        avatar.y / 500.,
                        f64::from(!avatar.portal_id.is_empty() || !avatar.item_id.is_empty()),
                    ];
                    for (_, x, y) in targets.into_iter().take(4) {
                        o.details
                            .extend([(x - avatar.x) / 700., (y - avatar.y) / 500.]);
                    }
                } else {
                    let x = x.ok_or("missing town x")?;
                    let y = y.ok_or("missing town y")?;
                    let target = g.state.floating_items.iter().find(|t| t.x == x && t.y == y);
                    o.details = vec![
                        hypot(avatar.x - x, avatar.y - y) / 12.,
                        f64::from(target.is_some()),
                    ];
                    if let Some(t) = target {
                        o.details.extend(item_features(t.name));
                        labels.push(label("item/", t.name.as_str()))
                    }
                    if let Some(portal) = g.state.portals.iter().find(|t| t.x == x && t.y == y) {
                        labels.push(label("portal/", &portal.map));
                        for t in g.state.symbols.iter().filter(|s| s.portal_id == portal.id) {
                            labels.push(label("trait/", t.synergy.as_str()));
                            o.details.push(
                                (p.synergies.get(t.synergy).unwrap_or(0.) / 8.).clamp(-1., 1.),
                            );
                        }
                    }
                    o.details
                        .extend([(x - avatar.x) / 100., (y - avatar.y) / 100.]);
                }
            }
            _ => {}
        }
        if !extended.is_empty() {
            o.details.resize(o.details.len().max(16), 0.);
            o.details.extend(extended);
        }
        o.tokens = labels;
        if late && g.state.stage_level >= 21. && g.state.phase == GamePhaseState::PICK {
            o.late_board_effects = preview(g, seat, &ids, a, source, target, &mut previews);
        }
        results.push(o);
    }
    Ok(results)
}
fn ordinary_gear(i: Item) -> bool {
    ![
        CONSUMABLE_ITEMS.as_slice(),
        DISHES.as_slice(),
        SCARVES.as_slice(),
        UNHOLDABLE_ITEMS.as_slice(),
    ]
    .iter()
    .any(|items| items.contains(&i))
}
pub(super) fn ordinary_position(g: &Game, id: Pid) -> bool {
    let u = &g.world[id];
    !matches!(
        u.name,
        Pkm::DITTO | Pkm::MELTAN | Pkm::MANTYKE | Pkm::REMORAID | Pkm::PIKACHU_SURFER
    ) && u.evolution_rule != "placement"
        && !data::data()
            .passive_effects
            .get(&u.passive)
            .is_some_and(|effects| {
                effects.iter().any(|e| {
                    matches!(
                        e.base.as_str(),
                        "OnChangePositionEffect" | "OnSpotlightChangeEffect"
                    )
                })
            })
}
fn preview<A: ActionView>(
    g: &Game,
    seat: Seat,
    ids: &[Pid],
    a: &A,
    source: Option<Pid>,
    target: Option<Pid>,
    cache: &mut HashMap<(u8, Option<Pid>, Option<Pid>, Option<Item>), Option<Vec<f64>>>,
) -> Option<Vec<f64>> {
    use crate::core::simulation::Simulation;
    let k = a.kind()?;
    let item = a.item();
    if k == "combine" {
        let (i, j) = (item?, a.other()?);
        if !ITEM_COMPONENTS.contains(&i)
            || !ITEM_COMPONENTS.contains(&j)
            || i == Item::SILK_SCARF
            || j == Item::SILK_SCARF
        {
            return None;
        }
        let result = recipe(i, j)?;
        return (ordinary_gear(result) && !ITEM_COMPONENTS.contains(&result))
            .then(|| vec![0., 0., 0., 0., 0., 1.]);
    }
    let src = source?;
    let u = &g.world[src];
    let (incoming, outgoing, held, delta, crafted, key);
    if k == "equip" {
        let i = item?;
        if a.zone().is_some_and(|z| !z.is_empty())
            || u.position_y <= 0
            || !ordinary_gear(i)
            || u.evolution_rule == "item"
            || !u.can_hold_items
            || !SYNERGY_STONES.contains(&i)
                && data::data()
                    .item_effects
                    .get(&i)
                    .is_some_and(|e| e.iter().any(|v| v.base == "OnItemDroppedEffect"))
            || data::data()
                .passive_effects
                .get(&u.passive)
                .is_some_and(|e| e.iter().any(|v| v.base == "OnItemDroppedEffect"))
        {
            return None;
        }
        key = (0, Some(src), None, Some(i));
        if let Some(c) = cache.get(&key) {
            return c.clone();
        }
        let mut items = u.items.clone();
        let part = if ITEM_COMPONENTS.contains(&i) {
            items
                .values()
                .into_iter()
                .find(|j| ITEM_COMPONENTS.contains(j))
        } else {
            None
        };
        let result = if let Some(j) = part { recipe(i, j)? } else { i };
        if !ordinary_gear(result) || part == Some(Item::SILK_SCARF) {
            return None;
        }
        let already = items.has(result)
            || (SYNERGY_STONES.contains(&result) || part.is_some() && result == Item::FRIEND_BOW)
                && synergy_given_by_item(result).is_some_and(|t| u.types.has(t));
        if part.is_none() && (already || items.size() >= 3) {
            return None;
        }
        if let Some(part) = part {
            items.delete(part);
        }
        if !already {
            items.add(result);
        }
        delta = completed(items.values().into_iter()) - completed(u.items.values().into_iter());
        crafted = f64::from(part.is_some() && !ITEM_COMPONENTS.contains(&result));
        held = Some(items);
        incoming = None;
        outgoing = None;
    } else if matches!(k, "move" | "switch") {
        let field = a.y()? > 0.;
        if (u.position_y > 0) == field
            || !ordinary_position(g, src)
            || target.is_some_and(|id| !ordinary_position(g, id))
        {
            return None;
        }
        incoming = if field { source } else { target };
        outgoing = if field { target } else { source };
        if let Some(id) = outgoing {
            let u = &g.world[id];
            if u.tm != Ability::DEFAULT
                || u.items.values().into_iter().any(|i| {
                    data::data()
                        .item_effects
                        .get(&i)
                        .is_some_and(|e| e.iter().any(|v| v.base == "OnItemLostInCombatEffect"))
                        || g.state.special_game_rule == Some(SpecialGameRule::SLAMINGO)
                        || synergy_given_by_item(i).is_some()
                            && game_data()
                                .config("RemovableItems")
                                .and_then(Value::as_array)
                                .is_some_and(|a| a.iter().any(|v| v == i.as_str()))
                })
            {
                return None;
            }
        }
        key = (1, incoming, outgoing, None);
        if let Some(c) = cache.get(&key) {
            return c.clone();
        }
        let n =
            |id: Option<Pid>| id.map_or(0., |id| completed(g.world[id].items.values().into_iter()));
        delta = n(incoming) - n(outgoing);
        held = None;
        crafted = 0.;
    } else {
        return None;
    }
    let mut copy = Simulation::blank(0, g.world.room.clone());
    let mut board = vec![];
    for &id in ids {
        let mut u = g.world[id].clone();
        if incoming == Some(id) {
            u.position_y = 1
        }
        if outgoing == Some(id) {
            u.position_y = 0
        }
        if src == id
            && let Some(items) = &held
        {
            u.items = items.clone()
        }
        board.push(Pid(copy.pokemons.len() as u32));
        copy.pokemons.push(u);
    }
    let after = crate::models::synergies::compute_synergies_rule(
        &mut copy,
        &board,
        &g.world.players[seat].bonus_synergies,
        g.state.special_game_rule,
    );
    let mut result = [0., 0., 0., 0., delta / 3., crafted];
    let mut safe = true;
    for (t, count) in after.entries() {
        let depth = |n: f64| {
            data::synergy_thresholds(t)
                .iter()
                .filter(|&&v| v <= n)
                .count() as f64
        };
        let before = depth(g.world.players[seat].synergies.get(t).unwrap_or(0.));
        let next = depth(count);
        if before != next
            && matches!(
                t,
                Synergy::NORMAL
                    | Synergy::ARTIFICIAL
                    | Synergy::GOURMET
                    | Synergy::BUG
                    | Synergy::LIGHT
            )
        {
            safe = false;
            break;
        }
        result[0] += (next - before).max(0.) / 4.;
        result[1] += (before - next).max(0.) / 4.;
        result[2] += (next - before.max(1.)).max(0.) / 4.;
        result[3] += (before - next.max(1.)).max(0.) / 4.;
    }
    let result = safe.then(|| result.to_vec());
    cache.insert(key, result.clone());
    result
}
