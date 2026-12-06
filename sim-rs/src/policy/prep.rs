//! port of full-match/agent.ts:playPrep, craft planning and shopping decisions.
use super::{Plan, Policy, craft, scoring::*};
use crate::{
    data::synergy_thresholds,
    enums::*,
    game::{
        Game, Seat,
        commands::{dispatch,Command},
        data::game_data,
        enums::PkmProposition,
        evolution::manager,
        pokemon::{
            self,
            factory::{Custom, create_pokemon_from_name},
        },
        room, shop, utils,
    },
    models::pokemon::Pid,
};
fn copies(g: &Game, s: Seat, n: Pkm) -> usize {
    g.world.players[s]
        .board
        .keys()
        .iter()
        .filter(|id| g.world[**id].name == n)
        .count()
}
fn evolves(g: &mut Game, s: Seat, id: Pid) -> bool {
    g.world[id].evolution_rule == "count" && manager::can_evolve_if_getting_one(g, id, s)
}
fn free(g: &mut Game, s: Seat) -> f64 {
    utils::get_free_space_on_bench(g, s)
}
fn follows(g: &Game, id: Pid, plan: &Plan) -> bool {
    plan.vertical_target.as_ref().is_some_and(|v| {
        g.world[id]
            .types
            .values()
            .iter()
            .any(|t| t.as_str() == v.trait_name)
            || plan
                .shop_priorities
                .iter()
                .filter_map(|v| Pkm::parse(v))
                .any(|n| family(n) == family(g.world[id].name))
    })
}
fn desirability(g: &mut Game, s: Seat, id: Pid, plan: &Plan, p: &Policy) -> f64 {
    let upgrade = evolves(g, s, id);
    let u = &g.world[id];
    let n = copies(g, s, u.name);
    let matched = u
        .types
        .values()
        .iter()
        .filter(|t| plan.traits.iter().any(|n| n == t.as_str()))
        .count();
    let mut field: Vec<_> = g.world.players[s]
        .board
        .keys()
        .into_iter()
        .filter(|id| g.world[*id].position_y > 0)
        .collect();
    let peers = field
        .iter()
        .filter(|id| {
            family(g.world[**id].name) != family(u.name)
                && u.types.values().iter().any(|t| g.world[**id].types.has(*t))
        })
        .count();
    field.sort_by(|a, b| power(g, *b, p).total_cmp(&power(g, *a, p)));
    let stage = g.state.stage_level;
    let pref = field
        .iter()
        .take(if stage < 12. { 4 } else { 5 })
        .any(|id| family(g.world[*id].name) == family(u.name));
    let deepen = if p.trait_depth > 0. && stage >= 10. {
        let fresh = !field
            .iter()
            .any(|f| family(g.world[*f].name) == family(u.name));
        let best = u
            .types
            .values()
            .iter()
            .map(|t| {
                let mut families = vec![];
                for f in &field {
                    let key = family(g.world[*f].name);
                    if g.world[*f].types.has(*t) && !families.contains(&key) {
                        families.push(key)
                    }
                }
                families.len()
            })
            .max()
            .unwrap_or(0);
        if best >= 3 {
            p.trait_depth * (best as f64 - 2.) * if fresh { 1.2 } else { 0.6 }
        } else {
            0.
        }
    } else {
        0.
    };
    let commit = if p.mono_trait > 0. && stage >= 9. {
        let goal = plan
            .vertical_target
            .as_ref()
            .and_then(|v| Synergy::parse(&v.trait_name))
            .or(g.state.players[s].policy_vertical_goal);
        match goal {
            Some(t) if u.types.has(t) => {
                p.mono_trait
                    * if field.iter().any(|f| family(g.world[*f].name) == family(u.name)) {
                        2.
                    } else {
                        5.
                    }
            }
            Some(_) if stage >= 13. && !upgrade && n == 0 => -3. * p.mono_trait,
            _ => 0.,
        }
    } else {
        0.
    };
    let lean = if p.trait_table > 0. || p.favor_trait > 0. {
        4. * u.types.values().iter().map(|t| trait_weight(p, *t)).fold(-1., f64::max)
    } else {
        0.
    };
    let future = if u.evolution != Pkm::DEFAULT {
        (measured_unit(u.evolution, p) - measured_unit(u.name, p)).max(0.) * 0.5
    } else {
        0.
    };
    power(g, id, p)
        + future
        + deepen
        + commit
        + lean
        + if upgrade {
            25.
        } else if n > 0 {
            p.pair_value
        } else {
            0.
        }
        + matched as f64 * 1.8
        + super::archetype::votes(g, s, u.name, None) * 1.6
        + super::route::desirability(g, s, u.name, pref || n > 0, upgrade)
        + peers.min(5) as f64 * 1.5
        + if pref { 2.5 } else { 0. }
        - if stage >= 11. && u.rarity == Rarity::COMMON && n == 0 {
            6.
        } else {
            0.
        }
}
pub(super) fn improvement(g: &Game, s: Seat, units: &[Pid], plan: &Plan, p: &Policy) -> f64 {
    let field = active(g, s);
    if field.is_empty() || units.is_empty() {
        return 0.;
    }
    let base = score(g, &field, plan, p);
    let mut replace: Vec<_> = field
        .iter()
        .copied()
        .filter(|id| benchable(g, *id))
        .collect();
    replace.sort_by(|a, b| power(g, *a, p).total_cmp(&power(g, *b, p)));
    let slots = (field.len() + units.len()).saturating_sub(cap(g, s));
    let mut best = f64::NEG_INFINITY;
    for &id in &replace {
        let removed: Vec<_> = std::iter::once(id)
            .chain(replace.iter().copied().filter(|x| *x != id))
            .take(slots)
            .collect();
        if removed.len() != slots {
            continue;
        }
        let team = field
            .iter()
            .copied()
            .filter(|x| !removed.contains(x))
            .chain(units.iter().copied())
            .collect::<Vec<_>>();
        best = best.max(score(g, &team, plan, p) - base);
    }
    if best.is_finite() { best } else { 0. }
}
pub(super) fn can_sell(g: &mut Game, id: Pid) -> bool {
    let name = g.world[id].name;
    if name == Pkm::DITTO && g.state.special_game_rule == Some(SpecialGameRule::DITTO_PARTY) {
        return false;
    }
    g.world.next_uuid();
    game_data().pokemons[name.as_str()].can_be_sold
}
fn target(g: &Game, s: Seat, n: Pkm) -> bool {
    g.state.players[s]
        .policy_progression
        .as_ref()
        .is_some_and(|pr| pr.purchases.iter().any(|(k, qty)| *k == n && *qty > 0))
}
fn spare_choice(
    g: &mut Game,
    s: Seat,
    plan: &Plan,
    p: &Policy,
    menu: Option<&[serde_json::Value]>,
) -> Option<usize> {
    let empty = free(g, s) == 0.;
    let field = active(g, s);
    let mut options = vec![];
    for id in g.world.players[s].board.keys() {
        if g.world[id].position_y != 0 || !can_sell(g, id) {
            continue;
        }
        let u = &g.world[id];
        let market = g.state.stage_level >= 18. && (p.late_market > 0. || p.late_lineup == 2.);
        if !u.items.is_empty()
            || g.state.players[s]
                .policy_progression
                .as_ref()
                .is_some_and(|pr| pr.protected.contains(&u.name))
            || u.name == Pkm::DITTO
            || super::route::keep(g, s, u.name)
            || market
                && (u.rarity == Rarity::LEGENDARY || u.has_evolution() && copies(g, s, u.name) >= 2)
            || !market
                && field
                    .iter()
                    .any(|f| family(g.world[*f].name) == family(u.name))
            || !empty && follows(g, id, plan)
        {
            continue;
        }
        if u.stars != 1.
            && !(g.state.stage_level >= 18.
                && g.world.players[s]
                    .board
                    .keys()
                    .iter()
                    .any(|f| g.world[*f].position_y > 0 && power(g, *f, p) >= power(g, id, p) + 5.))
        {
            continue;
        }
        if g.state.players[s].policy_horizon_market
            && super::market::high(g, id)
            && copies(g, s, g.world[id].name) >= 2
            && super::market::pivot(g, s, id, plan, p) > 3.
        {
            continue;
        }
        options.push(id);
    }
    crate::js::sort_short_by(&mut options, |&a, &b| {
        let da = desirability(g, s, a, plan, p);
        let bonus_a = if follows(g, a, plan) { 18. } else { 0. };
        let db = desirability(g, s, b, plan, p);
        let bonus_b = if follows(g, b, plan) { 18. } else { 0. };
        da + bonus_a - db - bonus_b < 0.
    });
    if let Some(id) = options.first() {
        let uid = g.world[*id].id.clone();
        if let Some(menu) = menu {
            return menu
                .iter()
                .position(|a| a["type"] == "sell" && a["id"] == uid);
        }
        dispatch(g,Command::SellPokemon{player:s,pokemon_id:uid});
    }
    None
}
fn spare(g: &mut Game, s: Seat, plan: &Plan, p: &Policy) {
    spare_choice(g, s, plan, p, None);
}
fn available(
    g: &mut Game,
    s: Seat,
    plan: &Plan,
    p: &Policy,
    hold: f64,
    only_upgrades: bool,
    menu: Option<&[serde_json::Value]>,
) -> Option<usize> {
    if menu.is_none() {
        super::route::buy(g, s);
    }
    let horizon = g.state.players[s].policy_horizon_market;
    let disciplined = p.market_discipline > 0. && g.state.stage_level >= 14.;
    let market = if g.state.stage_level >= 18. {
        p.late_market.max(f64::from(p.late_lineup == 2.))
    } else {
        0.
    };
    let mut offers = vec![];
    for (idx, n) in g.state.players[s].shop.clone().into_iter().enumerate() {
        if n != Pkm::DEFAULT {
            let id = create_pokemon_from_name(g, n, Custom::None);
            offers.push((idx, id, n, 0., 0.));
        }
    }
    for (_, id, n, v, pivot) in &mut offers {
        *pivot = if horizon && !only_upgrades && !evolves(g, s, *id) {
            super::market::pivot(g, s, *id, plan, p)
        } else {
            0.
        };
        *v = desirability(g, s, *id, plan, p)
            + if target(g, s, *n) { 18. } else { 0. }
            + if *pivot > 2. { pivot.min(15.) } else { 0. }
            + if plan.shop_priorities.iter().any(|x| x == n.as_str()) {
                5.
            } else {
                0.
            };
    }
    offers.sort_by(|a, b| b.3.total_cmp(&a.3));
    let stage = g.state.stage_level;
    let mut hit = false;
    for (idx, id, n, value, pivot) in offers {
        if g.state.players[s].shop[idx] != n {
            continue;
        }
        let upgrade = evolves(g, s, id);
        let copies = copies(g, s, n);
        let cost = shop::get_buy_price(g, n, g.state.special_game_rule);
        let player = &g.world.players[s];
        let owned = player.board.keys();
        let starting = owned
            .iter()
            .filter(|id| pokemon::can_be_placed(g, **id))
            .count()
            < cap(g, s);
        if player.money < cost
            || only_upgrades && !upgrade
            || !upgrade && !starting && player.money - cost < super::route::hold(g, s, n, hold)
        {
            continue;
        }
        let active_family = owned
            .iter()
            .any(|f| g.world[*f].position_y > 0 && family(g.world[*f].name) == family(n));
        let stars = g.world[id].stars;
        if plan.vertical_target.is_some()
            && stars == 1.
            && !starting
            && !upgrade
            && !active_family
            && !follows(g, id, plan)
            && improvement(g, s, &[id], plan, p) < 4.
        {
            continue;
        }
        let priority = plan.shop_priorities.iter().any(|x| x == n.as_str());
        if disciplined
            && !upgrade
            && !starting
            && !active_family
            && !follows(g, id, plan)
            && !target(g, s, n)
            && n != Pkm::DITTO
        {
            let immediate = improvement(g, s, &[id], plan, p);
            let strong = copies > 0
                && g.world[id].evolution_rule == "count"
                && g.world[id].has_evolution()
                && super::market::pivot(g, s, id, plan, p) >= 2.5;
            if !strong && immediate < (if p.market_discipline == 1. { 2. } else { 3.5 }) {
                continue;
            }
        }
        let investment = target(g, s, n)
            || super::route::core(g, s, n).is_some()
            || horizon && pivot >= (if super::market::high(g, id) { 4. } else { 6. });
        if p.late_horizon >= 2.
            && horizon
            && !investment
            && !upgrade
            && !starting
            && !active_family
            && !priority
            && stars == 1.
        {
            continue;
        }
        if horizon && !investment && !upgrade && !starting && value < 23. && !active_family {
            continue;
        }
        let real = if !upgrade
            && !starting
            && !active_family
            && copies == 0
            && (market > 0. || horizon || g.state.players[s].policy_progression.is_some())
        {
            improvement(g, s, &[id], plan, p)
        } else {
            f64::NEG_INFINITY
        };
        if g.state.players[s].policy_progression.is_some()
            && !investment
            && !upgrade
            && !starting
            && !active_family
            && copies == 0
            && real < 4.
        {
            continue;
        }
        if market > 0.
            && !investment
            && !upgrade
            && !starting
            && !active_family
            && copies == 0
            && real + super::archetype::votes(g, s, n, None) < (if market == 2. { 2. } else { -2. })
        {
            continue;
        }
        let u = &g.world[id];
        let player = &g.world.players[s];
        let adds = u
            .types
            .values()
            .iter()
            .any(|t| synergy_thresholds(*t).contains(&(player.synergy(*t) + 1.)));
        if !investment
            && !upgrade
            && !starting
            && !active_family
            && copies == 0
            && !priority
            && !adds
            && (value < if stage <= 6. { 11. } else { 17. }
                || (8. ..18.).contains(&stage)
                    && matches!(u.rarity, Rarity::COMMON | Rarity::UNCOMMON))
        {
            continue;
        }
        if !upgrade && free(g, s) < 2. && (starting || copies > 0 || value >= 17.) {
            if let Some(idx) = spare_choice(g, s, plan, p, menu) {
                return Some(idx);
            }
        }
        if free(g, s) <= 1.
            && !upgrade
            && !starting
            && copies == 0
            && (free(g, s) == 0. || !investment && real < 2.)
        {
            continue;
        }
        let quality = p.late_horizon >= 2.
            && horizon
            && (real >= 4.
                || upgrade
                    && (active_family
                        || super::market::forecast_value(g, s, id, plan, p)
                            .is_some_and(|value| value >= 4.)));
        if let Some(menu) = menu {
            if let Some(i) = menu
                .iter()
                .position(|a| a["type"] == "buy" && a["index"].as_u64() == Some(idx as u64))
            {
                return Some(i);
            }
            continue;
        }
        dispatch(g,Command::BuyPokemon{player:s,index:idx});
        if g.state.players[s].shop[idx] != n && quality {
            hit = true
        }
        if g.state.players[s].shop[idx] != n
            && let Some(pr) = &mut g.state.players[s].policy_progression
            && let Some((_, qty)) = pr
                .purchases
                .iter_mut()
                .find(|(name, qty)| *name == n && *qty > 0)
        {
            *qty -= 1
        }
    }
    if hit && menu.is_none() { Some(0) } else { None }
}
type ChoiceHook<'a> = dyn FnMut(&mut Game,Seat,&str,usize)->Result<Option<usize>,String> + 'a;
fn choices(g: &mut Game, s: Seat, plan: &mut Plan, p: &Policy, hook:&mut ChoiceHook<'_>)->Result<(),String> {
    for choice in g.state.players[s].choices.clone() {
        let size = if choice.pokemons.is_empty() {
            choice.items.len()
        } else {
            choice.pokemons.len()
        };
        if size == 0 {
            continue;
        }
        if free(g, s) <= f64::from(!choice.pokemons.is_empty()) {
            spare(g, s, plan, p)
        }
        let mut options = vec![];
        for i in 0..size {
            let names = match choice.pokemons.get(i) {
                Some(PkmProposition::Pkm(n)) => vec![*n],
                Some(PkmProposition::Duo(k)) => game_data().pkm_duos[k]
                    .iter()
                    .filter_map(|x| Pkm::parse(x))
                    .collect(),
                None => vec![],
            };
            let mut score = 0.;
            let mut units = vec![];
            for n in names {
                if n != Pkm::DEFAULT {
                    let id = create_pokemon_from_name(g, n, Custom::None);
                    units.push(id);
                }
            }
            score += if p.late_draft > 0. && g.state.stage_level >= 19. && !units.is_empty() {
                improvement(g, s, &units, plan, p)
            } else {
                units
                    .iter()
                    .map(|&id| desirability(g, s, id, plan, p))
                    .sum()
            };
            if let Some(i) = choice.items.get(i) {
                score += if p.item_table > 0. {
                    craft::measured_item(g, s, *i, p)
                } else {
                    None
                }
                .unwrap_or_else(|| item_value(*i));
            }
            if choice.costs.get(i).copied().unwrap_or(0.) <= g.world.players[s].money {
                options.push((i, score, units));
            }
        }
        options.sort_by(|a, b| b.1.total_cmp(&a.1));
        let late = p.late_draft > 0. && g.state.stage_level >= 19. && !choice.pokemons.is_empty();
        let mut selected = if late {
            options.first()
        } else {
            options
                .iter()
                .find(|o| o.0 as i32 == plan.pick)
                .or(options.first())
        }
        .map(|o| o.0);
        let role = p.draft_roles > 0.
            && matches!(
                choice.kind,
                crate::game::enums::PlayerChoiceType::UNIQUE
                    | crate::game::enums::PlayerChoiceType::LEGENDARY
            );
        if role {
            use crate::game::models::experience::can_level_up;
            let slots = cap(g, s);
            let lvl = g.world.players[s].level;
            let gap = game_data()
                .exp_table
                .get(&(lvl as i32))
                .copied()
                .unwrap_or(f64::INFINITY)
                - g.world.players[s].experience;
            let next = can_level_up(g, s)
                && utils::max_team_size(lvl + 1., g.state.special_game_rule) > slots as f64
                && g.world.players[s].money + 16. >= ((gap - 4.).max(0.) / 4.).ceil() * 4.;
            selected = super::roles::choose_draft(g, s, slots, &options, next).or(selected);
            let fits = |g: &mut Game, ids: &[Pid]| {
                ids.len() as f64 <= free(g, s) || ids.first().is_some_and(|id| evolves(g, s, *id))
            };
            if let Some(entry) = options.iter().find(|o| Some(o.0) == selected) {
                if !fits(g, &entry.2) {
                    spare(g, s, plan, p)
                }
                if !fits(g, &entry.2) {
                    let fitting: Vec<_> =
                        options.iter().filter(|o| fits(g, &o.2)).cloned().collect();
                    selected = super::roles::choose_draft(g, s, slots, &fitting, next)
                        .or_else(|| fitting.first().map(|o| o.0))
                }
            }
        }
        if p.late_combat > 0.
            && choice.kind == crate::game::enums::PlayerChoiceType::LEGENDARY
            && let Some(original) = selected
            && let Some(e) = super::late_combat::Evaluator::new(g, s)
            && let Some(before) = e.score(&e.board)
        {
            let mut alternatives = vec![];
            for (i, _, draft) in &options {
                if draft.is_empty()
                    || role && draft.len() as f64 > free(g, s) && !evolves(g, s, draft[0])
                {
                    continue;
                }
                let mut owned = g.world.players[s].board.keys();
                owned.extend(draft);
                let mut team = select_team(g, &owned, cap(g, s), plan, p, true);
                team.sort_by(|a, b| power(g, *b, p).total_cmp(&power(g, *a, p)));
                let mut board = e.board.clone();
                let columns = [3., 4., 2., 5., 1., 6., 0., 7.];
                let mut rows = [0usize; 4];
                board.units = team
                    .iter()
                    .map(|&id| {
                        let u = &g.world[id];
                        let row = if u.range <= 1. { 3 } else { 1 };
                        let x = columns[rows[row] % 8];
                        rows[row] += 1;
                        let mut unit = e
                            .board
                            .units
                            .iter()
                            .find(|v| v.id == u.id)
                            .cloned()
                            .unwrap_or_else(|| crate::models::player::Unit {
                                id: u.id.clone(),
                                name: u.name.as_str().into(),
                                x,
                                y: row as f64,
                                stars: None,
                                items: vec![],
                                types: None,
                                stats: None,
                                skill: None,
                                passive: None,
                                dishes: None,
                                values: None,
                            });
                        unit.x = x;
                        unit.y = row as f64;
                        unit.items = u
                            .items
                            .values()
                            .iter()
                            .map(|v| v.as_str().to_string())
                            .collect();
                        unit
                    })
                    .collect();
                if let Some(after) = e.score(&board) {
                    alternatives.push((
                        *i,
                        after
                            .iter()
                            .zip(&before)
                            .fold(0., |acc, (v, b)| acc + v - b)
                            / after.len() as f64,
                    ))
                }
            }
            if let Some(&(_, orig)) = alternatives.iter().find(|v| v.0 == original) {
                alternatives.sort_by(|a, b| b.1.total_cmp(&a.1));
                if let Some(&(better, _)) = alternatives.first().filter(|v| v.1 >= orig + 3.) {
                    selected = Some(better)
                }
            }
        }
        if let Some(i) = selected {
            if late
                && matches!(choice.pokemons.get(i), Some(PkmProposition::Duo(_)))
                && free(g, s) < 2.
            {
                spare(g, s, plan, p)
            }
            let intervention = hook(g,s,&choice.id,i)?;
            if g.state.players[s].choices.iter().any(|c|c.id==choice.id){room::pick_choice(g, s, &choice.id, intervention.unwrap_or(i), false); }
            if intervention.is_some() && g.state.players[s].choices.iter().any(|c|c.id==choice.id){return Err("native draft branch did not consume selection".into())}
        }
        plan.pick = -1;
    }
    Ok(())
}
fn adds_trait(g: &Game, s: Seat, id: Pid, t: Synergy) -> bool {
    let u = &g.world[id];
    u.can_hold_items
        && !u.types.has(t)
        && !active(g, s)
            .iter()
            .any(|id| family(u.name) == family(g.world[*id].name) && g.world[*id].types.has(t))
}
fn trait_holder(g: &Game, s: Seat, item: Item, plan: &Plan) -> Option<Pid> {
    let t = synergy_given_by_item(item)?;
    let current = g.world.players[s].synergy(t);
    let next = *synergy_thresholds(t).iter().find(|&&n| n > current)?;
    if next > current + 1. && !(next == current + 2. && plan.traits.iter().any(|n| n == t.as_str()))
    {
        return None;
    }
    let field: Vec<_> = g.world.players[s]
        .board
        .keys()
        .into_iter()
        .filter(|id| g.world[*id].position_y > 0)
        .collect();
    let existing: Vec<_> = field
        .iter()
        .filter(|id| g.world[**id].types.has(t))
        .map(|id| family(g.world[*id].name))
        .collect();
    let mut ranked = vec![];
    for id in field {
        let u = &g.world[id];
        if !u.can_hold_items
            || u.items.size() >= 3
            || u.items.has(item)
            || u.types.has(t)
            || g.state.special_game_rule != Some(SpecialGameRule::FAMILY_OUTING)
                && existing.contains(&family(u.name))
        {
            continue;
        }
        let counted = u
            .types
            .values()
            .iter()
            .filter(|&t| {
                let count = g.world.players[s].synergy(*t);
                count > 0. && synergy_thresholds(*t).contains(&count)
            })
            .count();
        let reliable = u.stars * 2.
            + counted as f64 * 1.5
            + u.max_hp / 150.
            + if u.rarity == Rarity::LEGENDARY {
                4.
            } else {
                0.
            };
        let fit = if u.range <= 1. {
            stat(item, Stat::DEF) + stat(item, Stat::SPE_DEF) + stat(item, Stat::HP) / 10.
        } else {
            stat(item, Stat::ATK) + stat(item, Stat::AP) / 2. + stat(item, Stat::SPEED) / 2.
        };
        let cost = if u.items.size() == 2 {
            if u.range > 1. { 4. } else { 2. }
        } else {
            0.
        };
        ranked.push((id, reliable + fit / 10. - cost))
    }
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    ranked.first().map(|v| v.0)
}
fn finish_items(g: &mut Game, s: Seat, plan: &Plan, p: &Policy, picks: &[Pid]) {
    let try_trait = g.state.stage_level >= 17. && p.late_craft > 0.;
    let stone_gain = |g: &Game, i| {
        let Some(t) = synergy_given_by_item(i) else {
            return 0.;
        };
        if !try_trait
            || !active(g, s)
                .iter()
                .any(|id| g.world[*id].items.size() < 3 && adds_trait(g, s, *id, t))
        {
            return 0.;
        }
        let current = g.world.players[s].synergy(t);
        if synergy_thresholds(t).contains(&(current + 1.)) {
            12.
        } else if p.late_craft == 2. && current >= 2. && plan.traits.iter().any(|n| n == t.as_str())
        {
            4.
        } else {
            0.
        }
    };
    let reward = |g: &Game, i| {
        item_value(i)
            + stone_gain(g, i)
            + if matches!(
                i,
                Item::SOUL_DEW | Item::SHELL_BELL | Item::AQUA_EGG | Item::CHOICE_SPECS
            ) {
                p.carry_items
            } else {
                0.
            }
    };
    super::v7fix::exchange(g, s);
    if p.craft_planner > 0. {
        craft::run(g, s, plan, p)
    } else {
        for _ in 0..5 {
            let inv = &g.world.players[s].items;
            let mut options: Vec<_> = RECIPES
                .iter()
                .copied()
                .filter(|(r, a, b)| {
                    (synergy_given_by_item(*r).is_none() || stone_gain(g, *r) > 0.)
                        && inv.contains(a)
                        && inv.contains(b)
                        && (a != b || inv.iter().filter(|x| *x == a).count() >= 2)
                })
                .collect();
            options.sort_by_key(|x| synergy_given_by_item(x.0).is_some());
            options.sort_by(|a, b| reward(g, b.0).total_cmp(&reward(g, a.0)));
            let Some((recipe, a, b)) = options.first() else {
                break;
            };
            let before = inv.len();
            dispatch(g,Command::DragDropCombine{player:s,item_a:*a,item_b:*b});
            if g.world.players[s].items.len() >= before {
                break;
            }
            if try_trait && let Some(t) = synergy_given_by_item(*recipe) {
                let mut holders: Vec<_> = active(g, s)
                    .into_iter()
                    .filter(|id| g.world[*id].items.size() < 3 && adds_trait(g, s, *id, t))
                    .collect();
                holders.sort_by(|a, b| {
                    g.world[*a]
                        .items
                        .size()
                        .cmp(&g.world[*b].items.size())
                        .then_with(|| power(g, *a, p).total_cmp(&power(g, *b, p)))
                });
                if let Some(&id) = holders.first() {
                    equip(g, s, *recipe, id)
                }
            }
        }
    }
    let displaced: Vec<_> = g.world.players[s]
        .board
        .keys()
        .into_iter()
        .filter(|id| {
            g.world[*id].position_y == 0
                && !g.world[*id].items.is_empty()
                && !picks.contains(id)
                && can_sell(g, *id)
        })
        .collect();
    for id in displaced {
        if g.world[id]
            .items
            .values()
            .iter()
            .any(|i| !ITEM_COMPONENTS.contains(i) && !UNHOLDABLE_ITEMS.contains(i))
            && picks
                .iter()
                .any(|id| g.world[*id].position_y > 0 && g.world[*id].items.len() < 3)
        {
            if g.world.players[s].items.contains(&Item::RECYCLE_TICKET) {
                equip(g, s, Item::RECYCLE_TICKET, id)
            } else if g.state.stage_level >= 14. {
                let uid = g.world[id].id.clone();
                dispatch(g,Command::SellPokemon{player:s,pokemon_id:uid});
            }
        }
    }
    let mut inv = g.world.players[s].items.clone();
    inv.sort_by(|a, b| reward(g, *b).total_cmp(&reward(g, *a)));
    let mut simulated_item = false;
    for item in inv {
        if UNHOLDABLE_ITEMS.contains(&item)
            || ITEM_COMPONENTS.contains(&item)
                && (g.state.stage_level <= p.component_hold_until
                    && g.world.players[s].items.len() < 3
                    || p.craft_planner > 0.
                        && g.world.players[s].life > 40.
                        && g.state.stage_level < 18.)
        {
            continue;
        }
        if p.trait_reward_fit > 0. && synergy_given_by_item(item).is_some() {
            if let Some(id) = trait_holder(g, s, item, plan) {
                equip(g, s, item, id)
            }
            continue;
        }
        let tank = stat(item, Stat::DEF) + stat(item, Stat::SPE_DEF) > 10.
            || stat(item, Stat::HP) >= 60.
            || item == Item::POKE_DOLL;
        let source = if try_trait {
            active(g, s)
        } else {
            picks.to_vec()
        };
        let peers: Vec<_> = source
            .iter()
            .copied()
            .filter(|id| {
                let u = &g.world[*id];
                u.position_y > 0
                    && u.items.len() < 3
                    && (p.craft_planner == 0. || u.can_hold_items)
                    && !u.items.has(item)
                    && (!try_trait
                        || synergy_given_by_item(item).is_none_or(|t| adds_trait(g, s, *id, t)))
            })
            .collect();
        let mut ranked = vec![];
        for &id in &peers {
            let u = &g.world[id];
            let v = (p.item_table > 0.)
                .then(|| craft::measured_holder(g, item, id, &peers, p))
                .flatten()
                .unwrap_or_else(|| {
                    power(g, id, p)
                        + super::archetype::votes(g, s, u.name, Some(item)) * 3.
                        + (u.stars - 1.) * 3.5
                        - if u.items.len() == 2 { 3. } else { 0. }
                        + if tank {
                            if u.range == 1. { 14. } else { -7. }
                        } else if u.range > 1. {
                            12.
                        } else {
                            0.
                        }
                });
            ranked.push((id, v + super::route::holder(g, s, u.name, item)));
        }
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
        let holders: Vec<_> = ranked.into_iter().map(|(id, _)| id).collect();
        let simulated = if p.late_combat > 0. && !simulated_item {
            super::late_combat::test_item_holder(g, s, item, &holders)
        } else {
            None
        };
        simulated_item |= simulated.is_some();
        if let Some(id) = simulated.or_else(|| holders.first().copied()) {
            equip(g, s, item, id)
        }
    }
    super::v7fix::recycle(g, s);
}
fn reserve(g: &Game, s: Seat, plan: &Plan, p: &Policy) -> (f64, bool, bool, bool) {
    let stage = g.state.stage_level;
    let player = &g.world.players[s];
    let losing = player.history.last().is_some_and(|h| h.result == "DEFEAT") && player.streak >= 1.;
    let close = player.life < p.health_to_roll_down;
    let late_mid = p.tempo_repair > 0. && (16. ..=23.).contains(&stage);
    let defeats = player
        .history
        .iter()
        .rev()
        .take(3)
        .filter(|h| h.result == "DEFEAT")
        .count();
    let wins = player
        .history
        .iter()
        .rev()
        .take(3)
        .filter(|h| h.result == "WIN")
        .count();
    let tempo = late_mid && (player.life <= 40. || player.life < 65. && (losing || defeats >= 2));
    let strong_bench = player.board.keys().into_iter().any(|id| {
        g.world[id].position_y == 0 && pokemon::can_be_placed(g, id) && g.world[id].stars >= 2.
    });
    let save = p.save_for_nine == 1.
        && stage >= 20.
        && player.level == 8.
        && player.life >= 43.
        && !losing
        && active(g, s).len() >= cap(g, s)
        && strong_bench;
    let bank = p.late_bank > 0.
        && stage >= 19.
        && player.level == 8.
        && active(g, s).len() >= cap(g, s)
        && player.life >= [0., 51., 43., 33.][p.late_bank as usize]
        && (p.late_lineup != 2. || !losing || player.life >= 60.)
        && (p.tempo_repair == 0.
            || stage >= 22.
                && player.life >= 62.
                && !tempo
                && wins >= 2
                && player.board.keys().into_iter().any(|id| {
                    g.world[id].position_y == 0
                        && pokemon::can_be_placed(g, id)
                        && pokemon::does_count_for_team_size(g, id)
                        && (g.world[id].stars >= 2. || g.world[id].rarity == Rarity::LEGENDARY)
                }));
    let hold = if save || bank {
        (game_data().exp_table.get(&8).copied().unwrap_or(72.) - player.experience).clamp(0., 70.)
    } else if stage <= p.free_spend_until || close {
        0.
    } else if stage >= 19. {
        p.late_reserve.max((plan.reserve / 4.).floor())
    } else if stage >= 9. && player.life >= 57. && !losing {
        p.healthy_reserve
            .max((plan.reserve + p.healthy_reserve - 20.).min(50.))
    } else {
        p.early_reserve
            .max((plan.reserve + p.early_reserve - 10.).min(29.))
    };
    (
        if tempo {
            hold.min(if player.life <= 30. { 0. } else { 8. })
        } else {
            hold
        },
        bank || save,
        tempo,
        close,
    )
}
pub fn choose_roster_action(
    g: &mut Game,
    s: Seat,
    plan: &Plan,
    p: &Policy,
    menu: &[serde_json::Value],
) -> Option<usize> {
    g.state.players[s].policy_horizon_market=super::market::enabled(g,s,p);
    g.room.policy_item_round=p.item_table;
    g.state.players[s].policy_progression = None;
    g.state.players[s].policy_archetype = if p.elite_archetypes > 0. {
        super::archetype::match_board(g, s)
    } else {
        vec![]
    };
    if p.item_table > 0. {
        g.state.players[s].policy_measured_items = true
    }
    let hold = reserve(g, s, plan, p).0;
    for upgrades in [true, false] {
        if let Some(idx) = available(g, s, plan, p, hold, upgrades, Some(menu)) {
            return Some(idx);
        }
    }
    if free(g, s) < 2.
        && let Some(idx) = spare_choice(g, s, plan, p, Some(menu))
    {
        return Some(idx);
    }
    let team = select_team(
        g,
        &g.world.players[s].board.keys(),
        cap(g, s),
        plan,
        p,
        g.state.stage_level >= 16. && p.late_lineup > 0.,
    );
    for id in team {
        if g.world[id].position_y > 0 {
            continue;
        }
        let uid = &g.world[id].id;
        if let Some(idx) = menu
            .iter()
            .position(|a| a["type"] == "switch" && a["id"] == *uid)
            .or_else(|| {
                menu.iter().position(|a| {
                    a["type"] == "move"
                        && a["id"] == *uid
                        && a["y"].as_f64().is_some_and(|y| y > 0.)
                })
            })
        {
            return Some(idx);
        }
    }
    None
}
pub fn play_prep(g: &mut Game, s: Seat, plan: &mut Plan, p: &Policy) -> Result<(), String> {
    play_prep_with_spending(g, s, plan, p, super::SpendingIntent::Craft)
}
pub fn play_prep_with_spending(
    g: &mut Game,
    s: Seat,
    plan: &mut Plan,
    p: &Policy,
    spending: super::SpendingIntent,
) -> Result<(), String> {
    play_prep_with_choice(g,s,plan,p,spending,&mut |_,_,_,_|Ok(None))
}
pub fn play_prep_with_choice(g:&mut Game,s:Seat,plan:&mut Plan,p:&Policy,spending:super::SpendingIntent,hook:&mut ChoiceHook<'_>)->Result<(),String>{
    use super::SpendingIntent;
    g.state.players[s].policy_horizon_market=super::market::enabled(g,s,p);
    g.room.policy_item_round=p.item_table;
    g.state.players[s].policy_progression = None;
    g.state.players[s].policy_archetype = if p.elite_archetypes > 0. {
        super::archetype::match_board(g, s)
    } else {
        vec![]
    };
    if p.item_table > 0. {
        g.state.players[s].policy_measured_items = true
    }
    super::route::update(g, s);
    let stage = g.state.stage_level;
    let (mut hold, save, tempo, close) = reserve(g, s, plan, p);
    choices(g, s, plan, p,hook)?;
    let goal = if stage < 4. {
        3.
    } else if stage < 7. + p.level_pace {
        4.
    } else if stage < 10. + p.level_pace {
        5.
    } else if stage < 13. + p.level_pace {
        6.
    } else if stage < 18. + p.level_pace {
        7.
    } else if stage < p.level_nine_stage {
        8.
    } else {
        9.
    };
    let desired = if save {
        9.
    } else {
        (goal + f64::from(plan.leveling == "push" && (9. ..18.).contains(&stage))).min(9.)
    };
    let desired = desired.max(super::route::level(g, s));
    available(g, s, plan, p, hold, true, None);
    if p.lineup_progression > 0. {
        let progress = super::progression::refresh(g, s, plan, p, hold, desired);
        if p.lineup_progression == 2.
            && !(g.world.players[s]
                .history
                .last()
                .is_some_and(|h| h.result == "DEFEAT")
                && g.world.players[s].streak >= 1.)
        {
            if let Some(pr) = &progress {
                hold = hold.max(pr.save)
            }
        }
        g.state.players[s].policy_progression = progress
    }
    let xp = |g: &Game| {
        let player = &g.world.players[s];
        ((game_data()
            .exp_table
            .get(&(player.level as i32))
            .copied()
            .unwrap_or(999.)
            - player.experience)
            / 4.)
            .ceil()
            * 4.
    };
    let protect = p.late_horizon == 3.
        && g.world.players[s].level == 7.
        && stage >= 17.
        && crate::game::models::experience::can_level_up(g, s)
        && g.world.players[s].money - xp(g) >= 2.
        && g.world.players[s]
            .board
            .keys()
            .into_iter()
            .filter(|&id| pokemon::can_be_placed(g, id))
            .count()
            >= cap(g, s);
    let horizon = if !protect && g.state.players[s].policy_horizon_market {
        super::market::horizon(g, s, plan, p, hold)
    } else {
        None
    };
    if let Some(h) = horizon {
        hold = h.reserve
    }
    use super::economy::Decision;
    let wants_level = protect
        || g.world.players[s].level < desired
        || p.lineup_progression == 2.
            && stage >= 14.
            && g.state.players[s]
                .policy_progression
                .as_ref()
                .is_some_and(|pr| pr.next);
    let mut field_pairs = std::collections::HashSet::new();
    if p.economy_search > 0. {
        for id in g.world.players[s].board.keys() {
            let n = g.world[id].name;
            if g.world[id].position_y > 0 && copies(g, s, n) >= 2 && evolves(g, s, id) {
                field_pairs.insert(n);
            }
        }
    }
    let economy = if p.economy_search == 1. {
        super::economy::compare(g, s, wants_level, &field_pairs)
    } else {
        None
    };
    let state = super::spending_state(g, s);
    let intent = if state.eligible
        && (spending != SpendingIntent::Level || state.can_level)
        && (spending != SpendingIntent::Roll || state.can_roll)
    {
        spending
    } else {
        SpendingIntent::Craft
    };
    let planned = match intent {
        SpendingIntent::Bank => Some(Decision::Hold),
        SpendingIntent::Roll => Some(Decision::Roll(
            (g.world.players[s].shop_free_rolls + g.world.players[s].money).min(12.) as i32,
        )),
        SpendingIntent::Level => Some(Decision::Level),
        SpendingIntent::Craft if p.economy_search == 2. => super::economy::search(
            g,
            s,
            hold,
            if stage >= 19. {
                p.late_rolls
            } else {
                p.mid_rolls
            },
            &field_pairs,
        ),
        _ => None,
    };
    if let Some(Decision::Shop(idx, n)) = planned
        && g.state.players[s].shop[idx] == n
    {
        dispatch(g,Command::BuyPokemon{player:s,index:idx})
    }
    if planned.is_none()
        && horizon.is_some_and(|h| h.action == "level")
        && g.world.players[s].money >= xp(g)
    {
        for _ in 0..(xp(g) / 4.) as usize {
            dispatch(g,Command::LevelUp{player:s})
        }
    }
    if matches!(planned, Some(Decision::Level)) {
        for _ in 0..(xp(g) / 4.) as usize {
            dispatch(g,Command::LevelUp{player:s})
        }
    }
    let player = &g.world.players[s];
    if planned.is_none()
        && horizon.is_none()
        && (economy == Some("level") || wants_level && economy != Some("roll"))
        && player
            .board
            .keys()
            .iter()
            .filter(|id| pokemon::can_be_placed(g, **id))
            .count()
            >= cap(g, s)
    {
        let cost = xp(g);
        let remain = if protect || save || stage >= 18. && player.level < 8. || stage <= 7. {
            2.
        } else if close {
            1.
        } else {
            hold.min(if stage >= 12. {
                p.xp_reserve
            } else {
                (p.xp_reserve - 3.).max(0.)
            })
        };
        if cost > 0. && player.money - cost >= remain {
            for _ in 0..(cost / 4.) as usize {
                dispatch(g,Command::LevelUp{player:s})
            }
        }
    }
    let bank = if intent == SpendingIntent::Roll {
        hold.min(if g.world.players[s].life > 35. {
            12.
        } else {
            4.
        })
    } else if matches!(planned, Some(Decision::Roll(_))) {
        if g.world.players[s].life <= (stage / 2.).ceil() + 10. {
            0.
        } else {
            hold
        }
    } else if let Some(h) = horizon {
        h.reserve
    } else if !tempo && economy == Some("roll") {
        hold.min(g.world.players[s].money - 8.).max(0.)
    } else if !tempo && (13. ..20.).contains(&stage) && g.world.players[s].level < desired && !close
    {
        hold.max(xp(g).min(50.))
    } else {
        hold
    };
    let rolls = if intent == SpendingIntent::Bank {
        g.world.players[s].shop_free_rolls
    } else if let Some(Decision::Roll(n)) = planned {
        n as f64
    } else if planned.is_some() {
        -1.
    } else if let Some(h) = horizon {
        h.rolls
    } else if stage < 5. {
        0.
    } else if close {
        25.
    } else if stage >= 19. {
        p.late_rolls
    } else {
        p.mid_rolls
            + if tempo {
                4.
            } else if plan.leveling == "roll" {
                3.
            } else {
                0.
            }
    };
    let rolls = if p.market_discipline > 0.
        && planned.is_none()
        && horizon.is_none()
        && stage >= 19.
        && !close
    {
        let field = active(g, s);
        let owned = g.world.players[s].board.keys();
        let mut upgrades = std::collections::HashSet::new();
        for &id in &owned {
            if evolves(g, s, id)
                && (g.world[id].position_y > 0 || super::market::pivot(g, s, id, plan, p) >= 4.)
            {
                upgrades.insert(family(g.world[id].name));
            }
        }
        let pl = &g.world.players[s];
        let stable = pl.life >= 48.
            && pl
                .history
                .iter()
                .rev()
                .take(3)
                .filter(|h| h.result == "WIN")
                .count()
                >= 2;
        let use_xp = (protect
            || pl.level < desired
            || p.lineup_progression == 2.
                && stage >= 14.
                && g.state.players[s]
                    .policy_progression
                    .as_ref()
                    .is_some_and(|pr| pr.next))
            && crate::game::models::experience::can_level_up(g, s)
            && field.len() >= cap(g, s)
            && owned.iter().copied().any(|id| {
                g.world[id].position_y == 0
                    && pokemon::can_be_placed(g, id)
                    && pokemon::does_count_for_team_size(g, id)
                    && !field
                        .iter()
                        .any(|f| family(g.world[*f].name) == family(g.world[id].name))
                    && (g.world[id].stars >= 2. || super::market::high(g, id))
            });
        let n = upgrades.len() as f64;
        let extra = if use_xp
            && stable
            && pl.money
                < game_data()
                    .exp_table
                    .get(&(pl.level as i32))
                    .copied()
                    .unwrap_or(0.)
                    - pl.experience
        {
            2. + n
        } else {
            (if stable { 4. } else { 8. })
                + n * 3.
                + if p.market_discipline == 1. { 3. } else { 0. }
        };
        rolls.min(pl.shop_free_rolls + extra)
    } else {
        rolls
    } + super::route::rolls(g, s);
    for i in 0..=rolls as i32 {
        if matches!(planned, Some(Decision::Roll(_))) {
            if i > 0 || intent == SpendingIntent::Roll && p.inspect_shop_before_rolling > 0. {
                let offers: Vec<_> = g.state.players[s]
                    .shop
                    .clone()
                    .into_iter()
                    .enumerate()
                    .filter(|(_, n)| *n != Pkm::DEFAULT)
                    .map(|(idx, n)| (idx, n, create_pokemon_from_name(g, n, Custom::None)))
                    .collect();
                let mut options = vec![];
                for (idx, n, id) in offers {
                    let cost = shop::get_buy_price(g, n, g.state.special_game_rule);
                    let upgrade = evolves(g, s, id);
                    let gain = if upgrade
                        && (intent == SpendingIntent::Roll || field_pairs.contains(&n))
                    {
                        20.
                    } else {
                        improvement(g, s, &[id], plan, p)
                    };
                    if gain >= 2. && g.world.players[s].money - cost >= bank {
                        options.push((idx, upgrade, gain))
                    }
                }
                options.sort_by(|a, b| b.2.total_cmp(&a.2));
                if let Some((idx, upgrade, _)) = options.first() {
                    if free(g, s) > 0. || intent == SpendingIntent::Roll && *upgrade {
                        let before = g.world.players[s].money;
                        dispatch(g,Command::BuyPokemon{player:s,index:*idx});
                        if g.world.players[s].money < before {
                            break;
                        }
                    }
                }
            }
        } else if available(g, s, plan, p, hold, false, None).is_some() && i > 0 {
            break;
        }
        let affordable = match intent {
            SpendingIntent::Bank => g.world.players[s].shop_free_rolls > 0.,
            SpendingIntent::Roll => {
                g.world.players[s].shop_free_rolls > 0. || g.world.players[s].money > bank + 1.
            }
            _ if horizon.is_some_and(|h| h.action == "bank") => {
                g.world.players[s].shop_free_rolls > 0.
            }
            _ if horizon.is_some() || matches!(planned, Some(Decision::Roll(_))) => {
                g.world.players[s].shop_free_rolls > 0. || g.world.players[s].money > bank + 1.
            }
            _ => g.world.players[s].money > bank + 2.,
        };
        if i == rolls as i32 || !affordable {
            break;
        }
        let player = &g.world.players[s];
        let pairs = player
            .board
            .keys()
            .iter()
            .any(|id| g.world[*id].has_evolution() && copies(g, s, g.world[*id].name) > 1);
        if planned.is_none()
            && horizon.is_none()
            && stage < 18.
            && !tempo
            && !close
            && !pairs
            && player.money < 36.
            && room::get_team_size(g, s) >= cap(g, s) as f64
        {
            break;
        }
        if planned.is_none()
            && horizon.is_none()
            && p.late_lineup == 2.
            && stage >= 16.
            && g.world.players[s].level < 9.
            && !tempo
            && !close
            && g.world.players[s].shop_free_rolls == 0.
            && !(g.world.players[s]
                .history
                .last()
                .is_some_and(|h| h.result == "DEFEAT")
                && g.world.players[s].streak >= 1.)
            && g.world.players[s].money <= if stage < 20. { 40. } else { 27. }
        {
            let board = g.world.players[s].board.keys();
            if !board.into_iter().any(|id| {
                g.world[id].has_evolution()
                    && copies(g, s, g.world[id].name) > 1
                    && g.world[id].position_y > 0
                    && evolves(g, s, id)
            }) {
                break;
            }
        }
        if free(g, s) <= 1. {
            spare(g, s, plan, p)
        }
        if free(g, s) <= 0. {
            break;
        }
        dispatch(g,Command::ShopReroll{player:s});
        if i == 0 && p.lineup_progression == 2. {
            g.state.players[s].policy_progression =
                super::progression::refresh(g, s, plan, p, hold, desired)
        }
    }
    if let Some(ditto) = g.world.players[s]
        .board
        .keys()
        .into_iter()
        .find(|id| g.world[*id].name == Pkm::DITTO && g.world[*id].position_y == 0)
    {
        let mut candidates: Vec<_> = g.world.players[s]
            .board
            .keys()
            .into_iter()
            .filter(|id| {
                g.world[*id].stars == 1.
                    && pokemon::can_be_cloned(g, *id)
                    && copies(g, s, g.world[*id].name) >= 2
                    && g.world[*id].has_evolution()
            })
            .collect();
        candidates.sort_by(|a, b| {
            let x = desirability(g, s, *a, plan, p);
            let y = desirability(g, s, *b, plan, p);
            y.total_cmp(&x)
        });
        if let Some(&id) = candidates.first() {
            move_unit(g, s, ditto, g.world[id].position_x, g.world[id].position_y)
        }
    }
    let picks = deploy(g, s, plan, p);
    super::route::field(g, s, p);
    finish_items(g, s, plan, p, &picks);
    if free(g, s) < 2. {
        spare(g, s, plan, p)
    }
    Ok(())
}
