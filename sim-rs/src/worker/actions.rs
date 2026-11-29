//! Port of full-match/room.ts:TrainingRoom.legalActions and specialItemDrop.
use crate::enums::*;
use crate::game::{
    Game, Seat,
    data::game_data,
    enums::{GamePhaseState, PkmProposition, WandererType},
    evolution::manager,
    models::{experience, synergies},
    pokemon::{
        self,
        factory::{self, Custom},
    },
    room, shop, side, utils,
};
use crate::models::pokemon::Pid;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::{borrow::Cow, rc::Rc};

fn listed(name: &str, species: Pkm) -> bool {
    game_data()
        .config(name)
        .and_then(Value::as_array)
        .is_some_and(|rows| {
            rows.iter()
                .any(|row| row.as_str() == Some(species.as_str()))
        })
}

fn recipes() -> &'static serde_json::Map<String, Value> {
    game_data()
        .config("ItemRecipe")
        .and_then(Value::as_object)
        .expect("exported ItemRecipe")
}
fn has_recipe(a: Item, b: Item) -> bool {
    recipes().values().any(|row| {
        row.as_array().is_some_and(|parts| {
            parts.len() == 2
                && ((parts[0] == a.as_str() && parts[1] == b.as_str())
                    || (parts[0] == b.as_str() && parts[1] == a.as_str()))
        })
    })
}
fn special_drop(g: &mut Game, seat: Seat, pid: Pid, item: Item) -> Option<bool> {
    let u = &g.world[pid];
    if u.passive == Passive::RECYCLE
        && (BERRIES.contains(&item) || CONSUMABLE_ITEMS.contains(&item))
    {
        return Some(true);
    }
    let nectar = match item {
        Item::PINK_NECTAR => Some(Pkm::ORICORIO_PA_U),
        Item::YELLOW_NECTAR => Some(Pkm::ORICORIO_POMPOM),
        Item::RED_NECTAR => Some(Pkm::ORICORIO_BAILE),
        Item::PURPLE_NECTAR => Some(Pkm::ORICORIO_SENSU),
        _ => None,
    };
    if let Some(form) = nectar {
        return Some(u.passive == Passive::NECTAR && u.name != form);
    }
    if item.as_str().starts_with("TM_") {
        return Some(u.types.has(Synergy::HUMAN));
    }
    if OGERPON_MASKS.contains(&item) {
        return Some(
            matches!(
                u.passive,
                Passive::OGERPON_TEAL
                    | Passive::OGERPON_WELLSPRING
                    | Passive::OGERPON_HEARTHFLAME
                    | Passive::OGERPON_CORNERSTONE
            ) && (u.items.size() < 3 || u.items.values().iter().any(|i| OGERPON_MASKS.contains(i))),
        );
    }
    if FLAVORS.contains(&item) && u.skill != Ability::DECORATE {
        return Some(false);
    }
    if MEMORY_DISCS.contains(&item)
        && game_data().pokemons[u.name.as_str()].family.as_deref() != Some(Pkm::TYPE_NULL.as_str())
    {
        return Some(false);
    }
    Some(match item {
        Item::METEORITE => u.passive == Passive::ALIEN_DNA,
        Item::ROTOM_CATALOG => u.passive == Passive::ROTOM,
        Item::ZYGARDE_CUBE => matches!(u.name, Pkm::ZYGARDE_10 | Pkm::ZYGARDE_50),
        Item::FIRE_SHARD => u.types.has(Synergy::FIRE) && g.world.players[seat].life > 3.,
        Item::CELL_BATTERY => u.types.has(Synergy::ELECTRIC) && !u.supercharged,
        Item::RECYCLE_TICKET => u.items.values().iter()
            .any(|i| recipes().contains_key(i.as_str()) || ITEM_COMPONENTS.contains(i)),
        Item::EXCHANGE_TICKET | Item::RICH_MULCH => false,
        Item::SOOTHE_BELL | Item::LAPRAS_PASSPORT => true,
        Item::CHEF_HAT if !u.types.has(Synergy::GOURMET) => false,
        Item::EVIOLITE if !u.has_evolution() => false,
        Item::PICNIC_SET => pokemon::can_eat(g, pid),
        Item::MALICIOUS_ARMOR | Item::AUSPICIOUS_ARMOR if u.passive != Passive::CHARCADET => false,
        Item::SCROLL_OF_DARKNESS | Item::SCROLL_OF_WATERS if u.passive != Passive::KUBFU => false,
        Item::RARE_CANDY => {
            let evolution = manager::get_evolution(g, pid, seat, Default::default());
            let u = &g.world[pid];
            evolution != Pkm::DEFAULT && !u.items.has(Item::EVIOLITE) && u.items.size() < 3
        }
        Item::AMAZE_MULCH => listed("FlowerPotMons", u.name),
        Item::SHINY_STONE if matches!(u.passive, Passive::PRISM | Passive::BLOSSOM) => true,
        Item::SURFBOARD if u.name == Pkm::PIKACHU => true,
        Item::BRONZE_DOJO_TICKET | Item::SILVER_DOJO_TICKET | Item::GOLD_DOJO_TICKET => {
            !listed("NonPkm", u.name)
        }
        _ => return None,
    })
}
fn can_acquire(g: &mut Game, seat: Seat, free: f64, names: &[Pkm]) -> bool {
    if free >= names.len() as f64 {
        return true;
    }
    let pid = factory::create_pokemon_from_name(g, names[0], Custom::Player(seat));
    g.world[pid].evolution_rule == "count" && manager::can_evolve_if_getting_one(g, pid, seat)
}
fn unique(items: &[Item]) -> Vec<Item> {
    let mut out = Vec::new();
    for &item in items {
        if !out.contains(&item) {
            out.push(item)
        }
    }
    out
}

/// One legal action, typed. [`Action::to_value`] gives the JSON action the rest of the worker reads,
/// field for field (key order and integer or float numbers included).
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Advance,
    Steer,
    Reroll,
    Xp,
    Lock,
    Town { x: f64, y: f64 },
    Berry(usize),
    Remove(usize),
    Buy(usize),
    Catch(Rc<str>),
    Choice { id: Rc<str>, index: usize },
    Sell(Rc<str>),
    Switch { id: Rc<str>, x: i32, y: i32 },
    Move { id: Rc<str>, x: i32, y: i32 },
    Equip { item: Item, x: i32, y: i32 },
    EquipZone { item: Item, index: usize, zone: &'static str },
    Combine { item: Item, other: Item },
}

/// Read access shared by JSON and typed actions, so policy features read either without conversion.
pub trait ActionView: Sized {
    /// `a["type"]`.
    fn kind(&self) -> Option<&str>;
    /// `a["id"]`.
    fn id(&self) -> Option<&str>;
    /// `a["item"]`, parsed.
    fn item(&self) -> Option<Item>;
    /// `a["other"]`, parsed.
    fn other(&self) -> Option<Item>;
    /// `a["x"].as_f64()`.
    fn x(&self) -> Option<f64>;
    /// `a["y"].as_f64()`.
    fn y(&self) -> Option<f64>;
    /// `a["index"].as_u64()`.
    fn index(&self) -> Option<u64>;
    /// `a["zone"]`.
    fn zone(&self) -> Option<&str>;
    fn to_value(&self) -> Value;
    /// Calls `f` with the JSON action, converting only typed actions.
    fn with_value<R>(&self, f: impl FnOnce(&Value) -> R) -> R;
    /// The menu as JSON actions, converting only typed actions.
    fn values(actions: &[Self]) -> Cow<'_, [Value]>;
}

impl ActionView for Value {
    fn kind(&self) -> Option<&str> {
        self["type"].as_str()
    }
    fn id(&self) -> Option<&str> {
        self["id"].as_str()
    }
    fn item(&self) -> Option<Item> {
        self["item"].as_str().and_then(Item::parse)
    }
    fn other(&self) -> Option<Item> {
        self["other"].as_str().and_then(Item::parse)
    }
    fn x(&self) -> Option<f64> {
        self["x"].as_f64()
    }
    fn y(&self) -> Option<f64> {
        self["y"].as_f64()
    }
    fn index(&self) -> Option<u64> {
        self["index"].as_u64()
    }
    fn zone(&self) -> Option<&str> {
        self["zone"].as_str()
    }
    fn to_value(&self) -> Value {
        self.clone()
    }
    fn with_value<R>(&self, f: impl FnOnce(&Value) -> R) -> R {
        f(self)
    }
    fn values(actions: &[Self]) -> Cow<'_, [Value]> {
        Cow::Borrowed(actions)
    }
}

impl ActionView for Action {
    fn kind(&self) -> Option<&str> {
        Some(match self {
            Action::Advance => "advance",
            Action::Steer => "steer",
            Action::Reroll => "reroll",
            Action::Xp => "xp",
            Action::Lock => "lock",
            Action::Town { .. } => "town",
            Action::Berry(_) => "berry",
            Action::Remove(_) => "remove",
            Action::Buy(_) => "buy",
            Action::Catch(_) => "catch",
            Action::Choice { .. } => "choice",
            Action::Sell(_) => "sell",
            Action::Switch { .. } => "switch",
            Action::Move { .. } => "move",
            Action::Equip { .. } | Action::EquipZone { .. } => "equip",
            Action::Combine { .. } => "combine",
        })
    }
    fn id(&self) -> Option<&str> {
        match self {
            Action::Catch(id)
            | Action::Choice { id, .. }
            | Action::Sell(id)
            | Action::Switch { id, .. }
            | Action::Move { id, .. } => Some(id),
            _ => None,
        }
    }
    fn item(&self) -> Option<Item> {
        match self {
            Action::Equip { item, .. }
            | Action::EquipZone { item, .. }
            | Action::Combine { item, .. } => Some(*item),
            _ => None,
        }
    }
    fn other(&self) -> Option<Item> {
        match self {
            Action::Combine { other, .. } => Some(*other),
            _ => None,
        }
    }
    fn x(&self) -> Option<f64> {
        match self {
            Action::Town { x, .. } => Some(*x),
            Action::Switch { x, .. } | Action::Move { x, .. } | Action::Equip { x, .. } => {
                Some(*x as f64)
            }
            _ => None,
        }
    }
    fn y(&self) -> Option<f64> {
        match self {
            Action::Town { y, .. } => Some(*y),
            Action::Switch { y, .. } | Action::Move { y, .. } | Action::Equip { y, .. } => {
                Some(*y as f64)
            }
            _ => None,
        }
    }
    fn index(&self) -> Option<u64> {
        match self {
            Action::Berry(i)
            | Action::Remove(i)
            | Action::Buy(i)
            | Action::Choice { index: i, .. }
            | Action::EquipZone { index: i, .. } => Some(*i as u64),
            _ => None,
        }
    }
    fn zone(&self) -> Option<&str> {
        match self {
            Action::EquipZone { zone, .. } => Some(zone),
            _ => None,
        }
    }
    fn to_value(&self) -> Value {
        match self {
            Action::Advance => json!({"type":"advance"}),
            Action::Steer => json!({"type":"steer"}),
            Action::Reroll => json!({"type":"reroll"}),
            Action::Xp => json!({"type":"xp"}),
            Action::Lock => json!({"type":"lock"}),
            Action::Town { x, y } => json!({"type":"town","x":x,"y":y}),
            Action::Berry(i) => json!({"type":"berry","index":i}),
            Action::Remove(i) => json!({"type":"remove","index":i}),
            Action::Buy(i) => json!({"type":"buy","index":i}),
            Action::Catch(id) => json!({"type":"catch","id":&**id}),
            Action::Choice { id, index } => json!({"type":"choice","id":&**id,"index":index}),
            Action::Sell(id) => json!({"type":"sell","id":&**id}),
            Action::Switch { id, x, y } => json!({"type":"switch","id":&**id,"x":x,"y":y}),
            Action::Move { id, x, y } => json!({"type":"move","id":&**id,"x":x,"y":y}),
            Action::Equip { item, x, y } => {
                json!({"type":"equip","item":item.as_str(),"x":x,"y":y})
            }
            Action::EquipZone { item, index, zone } => {
                json!({"type":"equip","item":item.as_str(),"index":index,"zone":zone})
            }
            Action::Combine { item, other } => {
                json!({"type":"combine","item":item.as_str(),"other":other.as_str()})
            }
        }
    }
    fn with_value<R>(&self, f: impl FnOnce(&Value) -> R) -> R {
        f(&self.to_value())
    }
    fn values(actions: &[Self]) -> Cow<'_, [Value]> {
        Cow::Owned(actions.iter().map(Action::to_value).collect())
    }
}

/// Port of room.ts:TrainingRoom.legalActions as JSON actions (see [`legal_action_list`]).
pub fn legal_actions(g: &mut Game, seat: Seat) -> Vec<Value> {
    legal_action_list(g, seat).iter().map(Action::to_value).collect()
}

/// Port of room.ts:TrainingRoom.legalActions. Shop, board, inventory and recipe order are policy inputs.
pub fn legal_action_list(g: &mut Game, seat: Seat) -> Vec<Action> {
    if !g.state.players[seat].alive || g.state.game_finished {
        return vec![];
    }
    let phase = g.state.phase;
    let town = phase == GamePhaseState::TOWN;
    let fight = phase == GamePhaseState::FIGHT;
    let pick = phase == GamePhaseState::PICK;
    let mut out = vec![Action::Advance];
    let p = &g.world.players[seat];
    if town
        && let Some(a) = g.state.avatars.iter().find(|a| a.id == p.id)
        && a.timer <= 0.
        && a.portal_id.is_empty()
    {
        if a.item_id.is_empty() {
            for t in &g.state.portals {
                if t.avatar_id.is_empty() {
                    out.push(Action::Town { x: t.x, y: t.y })
                }
            }
            for t in &g.state.floating_items {
                if t.avatar_id.is_empty() {
                    out.push(Action::Town { x: t.x, y: t.y })
                }
            }
        }
        out.push(Action::Steer);
        out.push(Action::Town { x: a.x, y: a.y });
    }
    if p.money > 0. || p.shop_free_rolls > 0. {
        out.push(Action::Reroll)
    }
    if p.money >= experience::get_level_up_cost(g.state.special_game_rule)
        && experience::can_level_up(g, seat)
    {
        out.push(Action::Xp)
    }
    out.push(Action::Lock);
    let trees = if town {
        0
    } else {
        synergies::get_synergy_tier(g, seat, Synergy::GRASS) as usize
    };
    for (i, &stage) in p.berry_trees_stages.iter().take(trees).enumerate() {
        if stage >= 3. {
            out.push(Action::Berry(i))
        }
    }
    let free = utils::free_space_on_bench(g, seat);
    let rule = g.state.special_game_rule;
    let active = room::get_team_size(g, seat);
    let capacity = utils::max_team_size(g.world.players[seat].level, rule);
    let units = g.world.players[seat].board.keys();
    let positions: HashMap<_, _> = units
        .iter()
        .map(|&id| (g.world[id].position_y * 8 + g.world[id].position_x, id))
        .collect();
    let wanderers = g.state.players[seat]
        .wanderers
        .iter()
        .map(|w| (w.id.clone(), w.kind, w.pkm))
        .collect::<Vec<_>>();
    for (id, kind, pkm) in wanderers {
        if kind == WandererType::OUTLAW
            || (kind == WandererType::CATCHABLE && can_acquire(g, seat, free, &[pkm]))
        {
            out.push(Action::Catch(Rc::from(id)))
        }
    }
    for (index, name) in g.state.players[seat].shop.clone().into_iter().enumerate() {
        if name == Pkm::DEFAULT || g.world.players[seat].money < shop::get_buy_price(g, name, rule)
        {
            continue;
        }
        out.push(Action::Remove(index));
        if can_acquire(g, seat, free, &[name]) {
            out.push(Action::Buy(index))
        }
    }
    if let Some(c) = g.state.players[seat].choices.first().cloned() {
        let choice_id: Rc<str> = Rc::from(c.id.as_str());
        let n = if c.pokemons.is_empty() {
            c.items.len()
        } else {
            c.pokemons.len()
        };
        for i in 0..n {
            if c.costs.get(i).copied().unwrap_or(0.) > g.world.players[seat].money {
                continue;
            }
            let names: Vec<Pkm> = match c.pokemons.get(i) {
                None => vec![],
                Some(PkmProposition::Pkm(name)) => vec![*name],
                Some(PkmProposition::Duo(name)) => game_data().pkm_duos[name]
                    .iter()
                    .map(|s| Pkm::parse(s).unwrap())
                    .collect(),
            };
            if names.is_empty() || can_acquire(g, seat, free, &names) {
                out.push(Action::Choice { id: choice_id.clone(), index: i })
            }
        }
    }
    let held = unique(&g.world.players[seat].items);
    for pid in units {
        let u = &g.world[pid];
        let name = u.name;
        let y = u.position_y;
        let id: Rc<str> = Rc::from(u.id.as_str());
        let range = u.range;
        if town && y > 0 {
            continue;
        }
        if (!fight || y == 0) && !(rule == Some(SpecialGameRule::DITTO_PARTY) && name == Pkm::DITTO)
        {
            g.next_uuid();
            if game_data().pokemons[name.as_str()].can_be_sold {
                out.push(Action::Sell(id.clone()))
            }
        }
        if pick {
            let dest = if y > 0 {
                utils::get_first_available_position_in_bench(g, seat).map(|x| (x, 0))
            } else if pokemon::can_be_placed(g, pid)
                && (active < capacity || !pokemon::does_count_for_team_size(g, pid))
            {
                utils::get_first_available_position_on_board_range(g, seat, range)
            } else {
                None
            };
            if let Some((x, y)) = dest {
                out.push(Action::Switch { id: id.clone(), x, y })
            }
        }
        for sq in 0..32 {
            let (x, dy) = (sq % 8, sq / 8);
            let target = positions.get(&sq).copied();
            if target == Some(pid) {
                continue;
            }
            if name == Pkm::DITTO
                && y == 0
                && dy > 0
                && target.is_some_and(|t| !pokemon::can_be_cloned(g, t))
            {
                continue;
            }
            if !pick && !(dy == 0 && y == 0) {
                continue;
            }
            let special = target.is_some_and(|t| {
                name == Pkm::MELTAN && g.world[t].name == Pkm::MELMETAL
                    || name == Pkm::DITTO && y == 0 && pokemon::can_be_cloned(g, t)
            });
            if !special
                && dy == 0
                && y > 0
                && (!game_data().pokemons[name.as_str()].can_be_benched
                    || target.is_some_and(|t| {
                        !pokemon::can_be_placed(g, t)
                            || active >= capacity && !pokemon::does_count_for_team_size(g, pid)
                    }))
            {
                continue;
            }
            if !special
                && dy > 0
                && (!pokemon::can_be_placed(g, pid)
                    || target.is_some_and(|t| {
                        !game_data().pokemons[g.world[t].name.as_str()].can_be_benched
                    })
                    || y == 0
                        && active >= capacity
                        && (target.is_none() && pokemon::does_count_for_team_size(g, pid)
                            || target.is_some_and(|t| !pokemon::does_count_for_team_size(g, t))))
            {
                continue;
            }
            out.push(Action::Move { id: id.clone(), x, y: dy });
        }
        if fight && y > 0 {
            continue;
        }
        for &item in &held {
            match special_drop(g, seat, pid, item) {
                Some(false) => continue,
                Some(true) => {}
                None => {
                    let u = &g.world[pid];
                    if DISHES.contains(&item) {
                        if !pokemon::can_eat(g, pid) || u.dishes.has(item) {
                            continue;
                        }
                    } else {
                        let unholdable = UNHOLDABLE_ITEMS.contains(&item);
                        let consumable = CONSUMABLE_ITEMS.contains(&item);
                        let component = u.items.values().iter()
                            .find(|i| ITEM_COMPONENTS.contains(i))
                            .copied()
                            .filter(|_| ITEM_COMPONENTS.contains(&item));
                        if unholdable && !consumable
                            || !u.can_hold_items && !(unholdable && consumable)
                            || component.is_none()
                                && (!unholdable && u.items.size() >= 3 || u.items.has(item))
                            || component.is_some_and(|i| !has_recipe(item, i))
                        {
                            continue;
                        }
                        if SYNERGY_STONES.contains(&item)
                            && synergy_given_by_item(item).is_some_and(|s| u.types.has(s))
                        {
                            continue;
                        }
                    }
                }
            }
            out.push(Action::Equip { item, x: g.world[pid].position_x, y: g.world[pid].position_y });
        }
    }
    if !town {
        for &item in &held {
            if !item.as_str().ends_with("_MULCH") {
                continue;
            }
            for i in 0..trees {
                out.push(
                    Action::EquipZone { item, index: i, zone: "berry-tree-zone" },
                )
            }
            let n = side::flower_pots::get_flower_pots_unlocked(g, seat).len();
            for i in 0..n {
                if let Some(&pid) = g.world.players[seat].flower_pots.get(i)
                    && (item != Item::RICH_MULCH || g.world[pid].evolution != Pkm::DEFAULT)
                {
                    out.push(Action::EquipZone { item, index: i, zone: "flower-pot-zone" });
                }
            }
        }
    }
    let inv = &g.world.players[seat].items;
    for &item in &held {
        if inv.contains(&Item::EXCHANGE_TICKET)
            && ((ITEM_COMPONENTS.contains(&item) && item != Item::SILK_SCARF)
                || SYNERGY_STONES.contains(&item)
                || CRAFTABLE_ITEMS_NO_SCARVES.contains(&item))
        {
            out.push(Action::Combine { item: Item::EXCHANGE_TICKET, other: item })
        }
        if inv.contains(&Item::RECYCLE_TICKET)
            && recipes()
                .get(item.as_str())
                .and_then(Value::as_array)
                .is_some_and(|v| v.len() == 2)
        {
            out.push(Action::Combine { item: Item::RECYCLE_TICKET, other: item })
        }
    }
    for parts in recipes()
        .values()
        .filter_map(Value::as_array)
        .filter(|p| p.len() == 2)
    {
        let a = Item::parse(parts[0].as_str().unwrap()).unwrap();
        let b = Item::parse(parts[1].as_str().unwrap()).unwrap();
        if inv.contains(&a)
            && inv.contains(&b)
            && (a != b || inv.iter().filter(|&&i| i == a).count() >= 2)
        {
            out.push(Action::Combine { item: a, other: b });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::game::enums::Role;
    use super::*;

    #[test]
    fn grass_tier_four_offers_only_existing_ripe_trees() {
        let mut g = Game::blank(42, None);
        g.state.phase = GamePhaseState::PICK;
        g.state.shop = shop::new_shop(&mut g);
        room::new_player(&mut g, "p", "p", 0., 0., "0129/Normal", false, 1., "", Role::BASIC);
        g.world.players[0].synergies.set(Synergy::GRASS, 99.);
        g.world.players[0].berry_trees_stages = vec![3., 1., 4.];
        assert!(synergies::get_synergy_tier(&g, 0, Synergy::GRASS) > 3);
        let berries: Vec<_> = legal_actions(&mut g, 0).into_iter()
            .filter(|a| a["type"] == "berry").collect();
        assert_eq!(berries, [json!({"type":"berry","index":0}), json!({"type":"berry","index":2})]);
    }

    #[test]
    fn typed_actions_read_like_their_json() {
        let id: Rc<str> = Rc::from("u1");
        let typed = [
            Action::Advance,
            Action::Steer,
            Action::Reroll,
            Action::Xp,
            Action::Lock,
            Action::Town { x: 120.5, y: 3. },
            Action::Berry(2),
            Action::Remove(4),
            Action::Buy(1),
            Action::Catch(id.clone()),
            Action::Choice { id: id.clone(), index: 1 },
            Action::Sell(id.clone()),
            Action::Switch { id: id.clone(), x: 3, y: 0 },
            Action::Move { id: id.clone(), x: 7, y: 2 },
            Action::Equip { item: Item::FOSSIL_STONE, x: 1, y: 3 },
            Action::EquipZone { item: Item::RICH_MULCH, index: 1, zone: "flower-pot-zone" },
            Action::Combine { item: Item::EXCHANGE_TICKET, other: Item::TWISTED_SPOON },
        ];
        for a in &typed {
            let v = a.to_value();
            assert_eq!(
                (a.kind(), a.id(), a.item(), a.other(), a.x(), a.y(), a.index(), a.zone()),
                (v.kind(), v.id(), v.item(), v.other(), v.x(), v.y(), v.index(), v.zone()),
                "{v}"
            );
        }
        assert_eq!(
            typed[5].to_value().to_string(),
            r#"{"type":"town","x":120.5,"y":3.0}"#
        );
        assert_eq!(
            typed[16].to_value(),
            json!({"type":"combine","item":"EXCHANGE_TICKET","other":"TWISTED_SPOON"})
        );
        assert_eq!(Action::Combine { item: Item::RECYCLE_TICKET, other: Item::TWISTED_SPOON }
            .to_value()["item"], "RECYCLE_TICKET");
        assert_eq!(typed[13].to_value().to_string(), r#"{"type":"move","id":"u1","x":7,"y":2}"#);
    }

    #[test]
    fn rich_observation_is_bounded_and_sized() {
        let mut g = Game::blank(42, None);
        g.state.phase = GamePhaseState::PICK;
        g.state.shop = shop::new_shop(&mut g);
        for (i, name) in ["a", "b", "c"].iter().enumerate() {
            room::new_player(&mut g, name, name, 0., 0., "0129/Normal", false, 1., "", Role::BASIC);
            g.world.players[i].money = 37.;
        }
        g.world.players[0].synergies.set(Synergy::GRASS, 2.);
        shop::assign_shop(&mut g, 0, false);
        let rich = super::super::observation::rich_observation(&g, 0);
        use crate::training::rich::{GLOBAL, GROUPS, UNIT, groups};
        let units = groups(&rich).unwrap();
        assert!(rich.iter().enumerate().all(|(i, v)| v.is_finite()
            && ((GLOBAL..GLOBAL + GROUPS).contains(&i) || (-1. ..=1.).contains(v))));
        // Interest band 3 of 5, 7 gold past the band; the shop is the only unit group.
        assert_eq!((rich[0], rich[1]), (0.6, 0.7));
        assert!(units[2].len() >= 5 * UNIT && units[0].is_empty());
        assert_eq!(rich.len(), GLOBAL + GROUPS + units.iter().map(|u| u.len()).sum::<usize>());
        // Two rivals are present in the opponent block.
        let opponents = GLOBAL - 56;
        assert_eq!((rich[opponents], rich[opponents + 8], rich[opponents + 16]), (1., 1., 0.));
        // Shop units carry static knowledge: some type and a base HP.
        let shop = units[2];
        assert!(shop[23..54].iter().any(|v| *v == 1.) && shop[0] > 0.);
    }
}
