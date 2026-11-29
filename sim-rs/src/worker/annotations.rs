//! Optional policy annotations used by the native full-action worker.
use super::features::ordinary_position;
use crate::{
    data,
    enums::*,
    game::{
        Game, Seat,
        enums::{GamePhaseState, PkmProposition},
        evolution::manager,
        models::experience,
        pokemon, shop, utils,
    },
    models::pokemon::Pid,
    training::{ActionOption, Learner},
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
type Layout = [u32; 32];
#[derive(Default)]
pub struct LayoutHistory {
    stage: Option<u32>,
    ids: HashMap<String, u32>,
    layouts: HashMap<Layout, (u32, u32)>,
    contexts: HashMap<String, HashMap<Layout, (u32, u32)>>,
    current: Option<(Layout, String)>,
    prior: Option<Layout>,
    steps: u32,
}
fn cell(x: i32, y: i32) -> Option<usize> {
    ((0..8).contains(&x) && (0..4).contains(&y)).then_some((x + 8 * y) as usize)
}
fn sorted(mut data: Vec<&str>) -> Vec<&str> {
    data.sort_unstable();
    data
}
impl LayoutHistory {
    pub fn annotate(&mut self, g: &Game, s: Seat, actions: &[Value], options: &mut [ActionOption]) {
        let stage = g.state.stage_level as u32;
        if self.stage != Some(stage) {
            *self = Self {
                stage: Some(stage),
                ..Default::default()
            }
        }
        let p = &g.world.players[s];
        let ps = &g.state.players[s];
        let mut layout = [0; 32];
        let mut occupants = [None; 32];
        let mut units = p.board.keys();
        let mut by_id = HashMap::new();
        for &id in &units {
            let u = &g.world[id];
            let Some(slot) = cell(u.position_x, u.position_y) else {
                return;
            };
            if occupants[slot].is_some() {
                return;
            }
            let code = self.ids.len() as u32 + 1;
            layout[slot] = *self.ids.entry(u.id.clone()).or_insert(code);
            occupants[slot] = Some(id);
            by_id.insert(u.id.as_str(), id);
        }
        units.sort_by(|a, b| g.world[*a].id.cmp(&g.world[*b].id));
        let material: Vec<_> = units
            .iter()
            .map(|&id| {
                let u = &g.world[id];
                json!([
                    u.id,
                    u.name.as_str(),
                    u.stars,
                    u.max_hp,
                    u.atk,
                    u.def,
                    u.spe_def,
                    u.ap,
                    u.range,
                    u.skill.as_str(),
                    u.passive.as_str(),
                    sorted(u.items.values().iter().map(|i| i.as_str()).collect()),
                    sorted(u.dishes.values().iter().map(|i| i.as_str()).collect()),
                    sorted(u.types.values().iter().map(|i| i.as_str()).collect())
                ])
            })
            .collect();
        let context = json!([
            p.life,
            p.money,
            p.level,
            p.experience,
            ps.shop_locked,
            p.shop_free_rolls,
            ps.game_stats.reroll_count,
            ps.shop.iter().map(|n| n.as_str()).collect::<Vec<_>>(),
            sorted(p.items.iter().map(|i| i.as_str()).collect()),
            ps.choices.iter().map(|c| &c.id).collect::<Vec<_>>(),
            material
        ])
        .to_string();
        if self
            .current
            .as_ref()
            .is_none_or(|(l, c)| l != &layout || c != &context)
        {
            self.prior = self.current.as_ref().map(|f| f.0);
            self.steps += 1;
            let bump = |map: &mut HashMap<Layout, (u32, u32)>| {
                let e = map.entry(layout).or_default();
                e.0 += 1;
                e.1 = self.steps;
            };
            bump(&mut self.layouts);
            bump(self.contexts.entry(context.clone()).or_default());
            self.current = Some((layout, context.clone()));
        }
        for (a, o) in actions.iter().zip(options) {
            if !matches!(o.kind.as_str(), "move" | "switch") {
                continue;
            }
            let Some(&id) = a["id"].as_str().and_then(|id| by_id.get(id)) else {
                continue;
            };
            if !ordinary_position(g, id) {
                continue;
            }
            let u = &g.world[id];
            let Some(to) = a["x"]
                .as_i64()
                .zip(a["y"].as_i64())
                .and_then(|(x, y)| cell(x as i32, y as i32))
            else {
                continue;
            };
            if occupants[to].is_some_and(|id| o.kind == "switch" || !ordinary_position(g, id)) {
                continue;
            }
            let from = cell(u.position_x, u.position_y).unwrap();
            let mut target = layout;
            target.swap(from, to);
            let same = target == layout;
            let abs = self.layouts.get(&target);
            let scoped = self.contexts[&context].contains_key(&target);
            let repeat = f64::from(!same && scoped);
            o.move_visit = Some(vec![
                f64::from(same),
                f64::from(abs.is_none()),
                repeat,
                f64::from(!same && abs.is_some() && !scoped),
                f64::from(target[8..] == layout[8..]),
                f64::from((from < 8) != (to < 8)),
                if same {
                    0.
                } else {
                    crate::js::log1p(abs.map_or(0, |v| v.0.min(7)) as f64) / crate::js::log(8.)
                },
                if same {
                    0.
                } else {
                    abs.map_or(0., |v| 1. / (self.steps - v.1) as f64)
                },
                f64::from(!same && self.prior == Some(target)),
                repeat * (1. - p.life / 100.).clamp(0., 1.),
                repeat * (stage as f64 / 30.).min(1.),
            ]);
        }
    }
}
fn early(
    g: &mut Game,
    s: Seat,
    actions: &[Value],
    options: &mut [ActionOption],
) -> Result<(), String> {
    let shop = g.state.players[s].shop.clone();
    let slots: HashSet<_> = actions
        .iter()
        .filter(|a| a["type"] == "buy")
        .filter_map(|a| a["index"].as_u64())
        .collect();
    let mut owned: HashMap<Pkm, Vec<Pid>> = HashMap::new();
    for id in g.world.players[s].board.keys() {
        let u = &g.world[id];
        if !u.items.has(Item::EVIOLITE) {
            owned.entry(u.name).or_default().push(id)
        }
    }
    let immed: Vec<_> = shop
        .iter()
        .enumerate()
        .map(|(i, n)| {
            if slots.contains(&(i as u64)) {
                owned.get(n).and_then(|v| {
                    v.iter().copied().find(|&id| {
                        g.world[id].evolution_rule == "count"
                            && manager::can_evolve_if_getting_one(g, id, s)
                    })
                })
            } else {
                None
            }
        })
        .collect();
    let locked = g.state.players[s].shop_locked;
    for (a, o) in actions.iter().zip(options) {
        if !matches!(o.kind.as_str(), "buy" | "remove") {
            continue;
        }
        let slot = a["index"].as_u64().ok_or("missing market slot")? as usize;
        let name = *shop.get(slot).ok_or("invalid market slot")?;
        let price = shop::get_buy_price(g, name, g.state.special_game_rule);
        let paid = if o.kind == "buy" { price } else { 0. };
        let retain = o.kind == "remove" || locked;
        let remaining: Vec<_> = shop
            .iter()
            .enumerate()
            .filter_map(|(i, n)| {
                (retain && i != slot && !matches!(n, Pkm::DEFAULT | Pkm::MAGIKARP)).then_some(i)
            })
            .collect();
        let tier = immed[slot].and_then(|id| {
            let u = &g.world[id];
            let dest = if u.evolutions.len() > 1 {
                u.evolutions.clone()
            } else {
                vec![u.evolution]
            };
            let mut tiers = dest
                .iter()
                .filter(|&&n| n != Pkm::DEFAULT)
                .map(|&n| data::get_pokemon_data(n).stars);
            let v = tiers.next()?;
            tiers.all(|t| t == v).then_some(v)
        });
        let n = shop.len() as f64;
        let money = g.world.players[s].money;
        o.early_market = Some(vec![
            f64::from(immed[slot].is_some()),
            f64::from(tier == Some(2.)),
            f64::from(tier == Some(3.)),
            f64::from(immed[slot].is_some() && !matches!(tier, Some(2. | 3.))),
            price / 10.,
            paid / 10.,
            if money == 0. {
                0.
            } else {
                (paid / money).min(1.)
            },
            (shop.len() - remaining.len()) as f64 / n,
            remaining.len() as f64 / n,
            remaining
                .iter()
                .filter(|&&i| owned.contains_key(&shop[i]))
                .count() as f64
                / n,
            remaining.iter().filter(|&&i| immed[i].is_some()).count() as f64 / n,
            f64::from(locked),
        ]);
    }
    Ok(())
}
fn town(
    g: &mut Game,
    s: Seat,
    actions: &[Value],
    options: &mut [ActionOption],
) -> Result<(), String> {
    let rule = g.state.special_game_rule;
    let gold = g.world.players[s].money;
    let units = g.world.players[s].board.keys();
    let ready = units
        .iter()
        .filter(|&&id| {
            g.world[id].position_y == 0
                && pokemon::can_be_placed(g, id)
                && pokemon::does_count_for_team_size(g, id)
        })
        .count();
    let mut buys = vec![];
    let mut cashable = 0.;
    let mut upgrade = false;
    for a in actions {
        if a["type"] == "buy" {
            let i = a["index"].as_u64().ok_or("missing buy index")? as usize;
            let name = *g.state.players[s].shop.get(i).ok_or("invalid buy slot")?;
            buys.push(shop::get_buy_price(g, name, rule));
            let matching: Vec<_> = units
                .iter()
                .copied()
                .filter(|&id| g.world[id].name == name && !g.world[id].items.has(Item::EVIOLITE))
                .collect();
            if let Some(&id) = matching.first() {
                let u = &g.world[id];
                upgrade |= !(name == Pkm::BERGMITE
                    && units
                        .iter()
                        .any(|&id| matches!(g.world[id].name, Pkm::AVALUGG | Pkm::HISUI_AVALUGG)))
                    && u.has_evolution()
                    && u.evolution_rule == "count"
                    && data::data().units[&name].number_required
                        == Some((matching.len() + 1) as f64);
            }
        }
        if a["type"] == "sell"
            && let Some(&id) = units
                .iter()
                .find(|&&id| Some(g.world[id].id.as_str()) == a["id"].as_str())
            && g.world[id].position_y == 0
            && g.world[id].items.size() == 0
        {
            cashable += shop::get_sell_price(g, id, rule);
        }
    }
    let p = &g.world.players[s];
    let xp = &g.state.players[s].experience_manager;
    let gap = (xp.exp_needed - xp.experience).max(0.);
    let next = ready > 0
        && experience::can_level_up(g, s)
        && utils::max_team_size(p.level + 1., rule) > utils::max_team_size(p.level, rule);
    let xp_cost = experience::get_level_up_cost(rule);
    for o in options {
        let cost = match o.kind.as_str() {
            "buy" if !buys.is_empty() && buys.iter().all(|&v| v > 0.) => {
                buys.iter().copied().fold(f64::INFINITY, f64::min)
            }
            "reroll" if p.shop_free_rolls == 0. => 1.,
            "xp" if xp_cost > 0. => xp_cost,
            _ => continue,
        };
        o.stage20_town_economy = Some(
            [
                1.,
                p.life / 100.,
                gold / 15.,
                g.state.time / 35000.,
                cashable / 12.,
                (gold - cost) / 15.,
                f64::from(upgrade),
                if next { (gap / 4.).ceil() / 8. } else { 0. },
                ready as f64 / 6.,
                buys.len() as f64 / 8.,
            ]
            .into_iter()
            .map(|v| v.clamp(0., 1.))
            .collect(),
        );
    }
    Ok(())
}
#[derive(Default)]
pub(crate) struct Sparse(pub(crate) Vec<(usize, f64)>);
impl Sparse {
    pub(crate) fn numeric(f: &[f64]) -> Self {
        let mut v = vec![(0, 1.)];
        v.extend(
            f.iter()
                .take(31)
                .enumerate()
                .filter_map(|(i, &x)| (x != 0.).then_some((i + 1, x))),
        );
        Self(v)
    }
    pub(crate) fn hash(&mut self, key: &str, v: f64) {
        let h = key.encode_utf16().fold(2166136261u32, |a, c| {
            (a ^ u32::from(c)).wrapping_mul(16777619)
        });
        let col = 32 + h as usize % 992;
        let v = if (h as i32) < 0 { -v } else { v };
        if let Some((_, x)) = self.0.iter_mut().find(|(i, _)| *i == col) {
            *x += v
        } else {
            self.0.push((col, v))
        }
    }
    fn describe(&mut self, g: &Game, id: Pid, role: &str, v: f64) {
        let u = &g.world[id];
        let x = u.position_x;
        let y = u.position_y;
        let slot = format!("{role}/{}", if y != 0 { "field" } else { "bench" });
        let name = u.name.as_str();
        let lane = if x < 3 {
            "left"
        } else if x > 4 {
            "right"
        } else {
            "center"
        };
        for key in [
            format!("species/{name}"),
            format!("species-stars/{name}/{}", u.stars),
            format!("role-row/{}/{y}", u8::from(u.range > 1.)),
            format!("position/{x}/{y}"),
            format!("species-lane-row/{name}/{lane}/{y}"),
        ] {
            self.hash(&format!("{slot}/{key}"), v)
        }
        for i in u.items.values() {
            self.hash(&format!("{slot}/item/{}", i.as_str()), v);
            self.hash(&format!("{slot}/species-item/{name}/{}", i.as_str()), v)
        }
        for t in u.types.values() {
            self.hash(&format!("{slot}/trait/{}", t.as_str()), v)
        }
    }
    fn dot(&self, w: &Value) -> f64 {
        w.as_array().map_or(0., |w| {
            self.0
                .iter()
                .fold(0., |s, (i, v)| s + w[*i].as_f64().unwrap_or(0.) * v)
        })
    }
}
fn imitate(
    g: &Game,
    s: Seat,
    head: &Value,
    state: &[f64],
    extra: &[f64],
    actions: &[Value],
    options: &mut [ActionOption],
) {
    let p = &g.world.players[s];
    let ps = &g.state.players[s];
    let units = p.board.keys();
    let scale = 1. / (units.len().max(1) as f64).sqrt();
    let mut numeric = state.to_vec();
    numeric.extend(extra);
    let mut feats = Sparse::numeric(&numeric);
    let mut squares = HashMap::new();
    for &id in &units {
        let u = &g.world[id];
        squares.insert(u.position_x + 8 * u.position_y, id);
        feats.describe(g, id, "own", scale);
    }
    for &n in &ps.shop {
        if n != Pkm::DEFAULT && shop::get_buy_price(g, n, g.state.special_game_rule) != 0. {
            feats.hash(&format!("shop/{}", n.as_str()), 0.5);
            for tr in data::get_pokemon_data(n).types {
                feats.hash(&format!("shop-trait/{}", tr.as_str()), 0.25)
            }
        }
    }
    for i in &p.items {
        feats.hash(&format!("inventory/{}", i.as_str()), 0.5)
    }
    let mut scores = HashMap::new();
    for (a, o) in actions.iter().zip(options) {
        let k = &o.kind;
        o.imitation_kind = Some(
            *scores
                .entry(k.clone())
                .or_insert_with(|| feats.dot(&head["kind"][k])),
        );
        if head["target"].get(k).is_none() {
            continue;
        }
        let mut f = Sparse::numeric(&o.details);
        let source = a["id"]
            .as_str()
            .and_then(|name| units.iter().copied().find(|&id| g.world[id].id == name));
        if let Some(id) = source {
            f.describe(g, id, "source", 0.5)
        }
        if let Some(&id) = a["x"]
            .as_i64()
            .zip(a["y"].as_i64())
            .and_then(|(x, y)| squares.get(&((x + 8 * y) as i32)))
        {
            f.describe(g, id, "target", 0.5)
        }
        for key in ["item", "other"] {
            if let Some(i) = a[key].as_str() {
                f.hash(&format!("action-item/{i}"), 1.)
            }
        }
        let i = a["index"].as_u64().unwrap_or(0) as usize;
        if matches!(k.as_str(), "buy" | "remove")
            && let Some(&n) = ps.shop.get(i)
        {
            f.hash(&format!("offer/{}", n.as_str()), 1.);
            let copies: Vec<_> = units.iter().filter(|&&id| g.world[id].name == n).collect();
            f.hash(&format!("offer-copies/{}", copies.len().min(3)), 1.);
            for &id in copies {
                f.describe(g, id, "owned-offer", 0.5)
            }
        }
        if k == "choice"
            && let Some(c) = ps
                .choices
                .iter()
                .find(|c| Some(c.id.as_str()) == a["id"].as_str())
        {
            let reward = c
                .pokemons
                .get(i)
                .map(|n| match n {
                    PkmProposition::Pkm(n) => n.as_str(),
                    PkmProposition::Duo(n) => n.as_str(),
                })
                .or_else(|| c.items.get(i).map(|i| i.as_str()));
            if let Some(r) = reward {
                f.hash(&format!("reward/{r}"), 1.)
            }
        }
        if let Some((y, id)) = a["y"].as_f64().zip(source) {
            let u = &g.world[id];
            f.hash(&format!("placement/{}/{y}", u.name.as_str()), 1.);
            f.hash(&format!("range-row/{}/{y}", u8::from(u.range > 1.)), 1.)
        }
        o.imitation_target = Some(f.dot(&head["target"][k]));
    }
}
pub fn annotate(
    g: &mut Game,
    s: Seat,
    m: &Learner,
    state: &[f64],
    extra: &[f64],
    actions: &[Value],
    options: &mut [ActionOption],
    history: &mut LayoutHistory,
) -> Result<(), String> {
    if actions.len() != options.len() {
        return Err("policy menu length changed".into());
    }
    let doc = &m.document;
    let stage = g.state.stage_level as u32;
    match g.state.phase {
        GamePhaseState::PICK => {
            if stage <= 26 && doc.get("unitImitation").is_some() {
                imitate(
                    g,
                    s,
                    &doc["unitImitation"],
                    state,
                    if m.uses_expanded_observation() {
                        extra
                    } else {
                        &[]
                    },
                    actions,
                    options,
                )
            }
            if doc.get("moveVisitReadout").is_some() {
                history.annotate(g, s, actions, options)
            }
        }
        GamePhaseState::FIGHT if (4..=8).contains(&stage) && doc.get("earlyMarket").is_some() => {
            early(g, s, actions, options)?
        }
        GamePhaseState::TOWN
            if doc.get("stage20TownEconomy").is_some()
                && (doc["townEconomyFromStage"].as_u64().unwrap_or(20)
                    ..=doc["townEconomyThroughStage"].as_u64().unwrap_or(20))
                    .contains(&(stage as u64)) =>
        {
            town(g, s, actions, options)?
        }
        _ => {}
    }
    Ok(())
}
