//! Game-time effect dispatch for upstream item, passive and synergy registries.
use crate::effects::passives::add_title;
use crate::enums::*;
use crate::game::enums::*;
use crate::game::evolution::manager;
use crate::game::models::synergies::get_synergy_tier;
use crate::game::{
    Game, Seat,
    data::game_data,
    models::player,
    pokemon::{self, factory::transform_pokemon},
    room,
};
use crate::models::pokemon::Pid;
use crate::utils::{
    distance::distance_c,
    random::{chance, pick_n_random_in, pick_random_in, random_weighted},
};

// port of array.ts:removeInArray
fn remove<T: PartialEq>(list: &mut Vec<T>, value: T) {
    crate::game::utils::remove_in_array(list, &value);
}

fn listed(table: &str, name: &str) -> bool {
    game_data()
        .config(table)
        .and_then(|v| v.as_array())
        .is_some_and(|list| list.iter().any(|v| v.as_str() == Some(name)))
}

// port of passives.ts:OnChangePositionEffect
pub fn on_change_position(g: &mut Game, player: Seat, pokemon: Pid) {
    let p = &g.world[pokemon];
    match p.passive {
        Passive::MELOETTA => {
            let new = match (p.name, p.position_y) {
                (Pkm::MELOETTA, 3) => Some(Pkm::PIROUETTE_MELOETTA),
                (Pkm::PIROUETTE_MELOETTA, y) if y > 0 && y != 3 => Some(Pkm::MELOETTA),
                _ => None,
            };
            if let Some(new) = new {
                transform_pokemon(g, player, pokemon, new);
            }
        }
        Passive::RKS_SYSTEM if p.position_y == 0 => {
            let removed: Vec<_> = p
                .items
                .values()
                .into_iter()
                .filter(|i| {
                    listed("RemovableItems", i.as_str())
                        || (g.state.special_game_rule == Some(SpecialGameRule::SLAMINGO)
                            && *i != Item::RARE_CANDY)
                        || listed("SynergyItems", i.as_str())
                })
                .collect();
            g.world.players[player].items.extend_from_slice(&removed);
            pokemon::remove_items(g, pokemon, &removed, player);
        }
        Passive::PILLAR => player::update_pillars(g, player),
        Passive::VESPIQUEN => {
            if let Some((range, skill)) = match p.position_y {
                1 => Some((3.0, Ability::ATTACK_ORDER)),
                2 => Some((2.0, Ability::HEAL_ORDER)),
                3 => Some((1.0, Ability::DEFEND_ORDER)),
                _ => None,
            } {
                g.world[pokemon].range = range;
                g.world[pokemon].skill = skill;
            }
        }
        Passive::ILLUSION => {
            if let Some(ally) = crate::models::player::get_pokemon_at(
                &g.world,
                player,
                p.position_x - 1,
                p.position_y,
            ) {
                g.world[pokemon].index = g.world[ally].index;
            }
        }
        _ => {}
    }
}

// port of passives.ts:OnEvolutionEffect
pub fn on_evolution(g: &mut Game, player: Seat, pokemon_evolved: Pid) {
    if g.world[pokemon_evolved].passive == Passive::PILLAR {
        player::update_pillars(g, player);
    }
}

// port of passives.ts:OnSpotlightChangeEffect
pub fn on_spotlight_change(g: &mut Game, player: Seat, pokemon: Pid, in_spotlight: bool) {
    let p = &g.world[pokemon];
    let spot = in_spotlight;
    if let Some(name) = match (p.passive, p.name, spot) {
        (Passive::PRISM, Pkm::NECROZMA, true) => Some(Pkm::ULTRA_NECROZMA),
        (Passive::PRISM, Pkm::ULTRA_NECROZMA, false) => Some(Pkm::NECROZMA),
        (Passive::BLOSSOM, Pkm::CHERRIM, true) => Some(Pkm::CHERRIM_SUNLIGHT),
        (Passive::BLOSSOM, Pkm::CHERRIM_SUNLIGHT, false) => Some(Pkm::CHERRIM),
        _ => None,
    } {
        transform_pokemon(g, player, pokemon, name);
    }
}

// port of passives.ts:OnGroundDiggingEffect
pub fn on_ground_digging(g: &mut Game, _player: Seat, pokemon: Pid) {
    match g.world[pokemon].passive {
        Passive::DUNSPARCE => g.world[pokemon].stacks += 1.0,
        Passive::ORTHWORM => g.world[pokemon].add_max_hp(5.0),
        _ => {}
    }
}

// port of synergies.ts:groundDigEffect
fn ground_dig(g: &mut Game, player: Seat) {
    if get_synergy_tier(g, player, Synergy::GROUND) == 0 {
        return;
    }
    for pid in g.world.players[player].board.keys() {
        let p = &g.world[pid];
        if !p.types.has(Synergy::GROUND)
            || p.position_y == 0
            || (p.items.has(Item::CHEF_HAT) && get_synergy_tier(g, player, Synergy::GOURMET) > 0)
        {
            continue;
        }
        let index = ((p.position_y - 1) * 8 + p.position_x) as usize;
        let depth = g.world.players[player].ground_holes.get(index).copied();
        if depth == Some(5.0) {
            continue;
        }
        let mut buried = None;
        if depth == Some(4.0) {
            buried = g.world.players[player]
                .buried_items
                .get(index)
                .copied()
                .flatten();
            if buried.is_none() && p.items.has(Item::EXPLORER_KIT) {
                let luck = Some(p.luck);
                buried = Some(if chance(&mut g.world.rng, 0.1, luck, 1.0) {
                    Item::BIG_NUGGET
                } else if chance(&mut g.world.rng, 0.5, luck, 1.0) {
                    Item::NUGGET
                } else {
                    Item::COIN
                });
            }
        }
        g.clock.set_timeout(1000.0, move |g| {
            if let Some(depth) = g.world.players[player].ground_holes.get_mut(index) {
                *depth = crate::js::at_most(5.0, *depth + 1.0);
            }
            on_ground_digging(g, player, pid);
            let mut i = 0;
            while i < g.world.players[player].board.slot_count() {
                let entry = g.world.players[player].board.slot(i);
                i += 1;
                if let Some((p, _)) = entry
                    && matches!(g.world[p].evolution_rule.as_str(), "state" | "stack")
                {
                    manager::try_evolve(g, p, player, manager::EvolveArgs { has_state: g.world[p].evolution_rule == "state", ..Default::default() });
                }
            }
        });
        if let Some(item) = buried {
            g.clock.set_timeout(2500.0, move |g| match item {
                Item::COIN | Item::NUGGET | Item::BIG_NUGGET => player::add_money(
                    g,
                    player,
                    match item {
                        Item::COIN => 1.0,
                        Item::NUGGET => 3.0,
                        _ => 10.0,
                    },
                    true,
                ),
                Item::TREASURE_BOX => {
                    let picked = pick_n_random_in(&mut g.world.rng, &crate::enums::ITEM_COMPONENTS_SINGLE_FOSSIL, 2);
                    let items: Vec<Item> = picked
                        .into_iter()
                        .map(|item| {
                            if item == Item::FOSSIL_STONE {
                                pick_random_in(&mut g.world.rng, &crate::enums::FOSSIL_STONES).unwrap_or(item)
                            } else {
                                item
                            }
                        })
                        .collect();
                    g.world.players[player].items.extend(items);
                }
                _ if SYNERGY_GEMS.contains(&item) => {
                    if let Some(t) = game_data().synergy_given_by_gem(item)
                    {
                        let bonuses = &mut g.world.players[player].bonus_synergies;
                        if let Some((_, n)) = bonuses.iter_mut().find(|(s, _)| *s == t) {
                            *n += 1.0;
                        } else {
                            bonuses.push((t, 1.0));
                        }
                    }
                    g.world.players[player].items.push(item);
                    player::update_synergies(g, player);
                }
                _ => g.world.players[player].items.push(item),
            });
        }
    }
}

// port of synergies.ts:SynergyEffects (OnStageStartEffect instances)
pub fn on_synergy_stage_start(g: &mut Game, player: Seat, tier: EffectEnum) {
    match tier {
        EffectEnum::HEART_OF_THE_SWARM => {
            if g.world.players[player].is_bot
                || crate::game::utils::get_free_space_on_bench(g, player) <= 0.0
            {
                return;
            }
            let bug = g.world.players[player]
                .board
                .keys()
                .into_iter()
                .filter(|p| g.world[*p].types.has(Synergy::BUG) && !pokemon::is_final(g, *p))
                .min_by(|a, b| {
                    crate::data::data().rarity_cost[&g.world[*a].rarity]
                        .total_cmp(&crate::data::data().rarity_cost[&g.world[*b].rarity])
                });
            if let Some(pid) = bug {
                room::spawn_on_bench(
                    g,
                    player,
                    game_data().baseline(g.world[pid].name),
                    SpawnAnim::NEST,
                );
            }
        }
        EffectEnum::DESOLATE_LAND => {
            if get_synergy_tier(g, player, Synergy::FIRE) == 4
                && !g.world.players[player].items.contains(&Item::FIRE_SHARD)
                && g.world.players[player].life > 2.0
            {
                g.world.players[player].items.push(Item::FIRE_SHARD);
            }
        }
        EffectEnum::INGRAIN | EffectEnum::GROWTH | EffectEnum::SPORE | EffectEnum::OVERGROW => {
            let n = get_synergy_tier(g, player, Synergy::GRASS);
            for stage in g.world.players[player]
                .berry_trees_stages
                .iter_mut()
                .take(n)
            {
                *stage = crate::js::at_most(3.0, *stage + 1.0);
            }
        }
        EffectEnum::TILLER | EffectEnum::DIGGER | EffectEnum::DRILLER | EffectEnum::DEEP_MINER => {
            ground_dig(g, player)
        }
        _ => {}
    }
}

// port of items.ts:FishingRodEffect
pub fn on_inventory_stage_start(g: &mut Game, player: Seat, item: Item) {
    if matches!(item, Item::OLD_ROD | Item::GOOD_ROD | Item::SUPER_ROD)
        && crate::game::utils::get_free_space_on_bench(g, player) > 0.0
        && game_data()
            .pve_stages
            .get((g.state.stage_level - 1.0).to_string())
            .is_none()
        && g.state.stage_level > 3.0
        && !g.world.players[player].is_bot
    {
        let fish = crate::game::shop::pick_fish(g, player, item);
        room::spawn_on_bench(g, player, fish, SpawnAnim::FISHING);
    }
}

// port of passives.ts:FurCoatEffect, MilceryFlavorEffect, PachirisuBerryEffect
pub fn on_stage_start(g: &mut Game, player: Seat, pokemon: Pid) {
    let p = &g.world[pokemon];
    match p.passive {
        Passive::FUR_COAT if p.position_y == 0 => {
            let name = p.name;
            let scarf = p.stacks >= p.stacks_required;
            g.next_uuid();
            if let Some(base) = crate::data::data().units.get(&name) {
                g.world[pokemon].speed = base.speed;
                g.world[pokemon].def = base.def;
            }
            if scarf {
                g.world.players[player].items.push(Item::SILK_SCARF);
                g.world.players[player].extra_scarves += 1.0;
            }
            g.world[pokemon].stacks = 0.0;
        }
        Passive::FUR_COAT if p.stacks < p.stacks_required => {
            let p = &mut g.world[pokemon];
            p.speed = crate::js::at_least(0.0, p.speed - 5.0);
            p.def += 2.0;
            p.stacks += 1.0;
        }
        Passive::CREAM => {
            let mut scores = std::collections::HashMap::new();
            for pid in g.world.players[player].board.keys() {
                let ally = &g.world[pid];
                if ally.position_y != 0
                    && distance_c(p.position_x, p.position_y, ally.position_x, ally.position_y) == 1
                {
                    for t in ally.types.values() {
                        *scores.entry(t).or_insert(0) += 1;
                    }
                }
            }
            let mut best = Synergy::NORMAL;
            for t in Synergy::ALL {
                if scores.get(&t).copied().unwrap_or(0) > scores.get(&best).copied().unwrap_or(0) {
                    best = t;
                }
            }
            for flavor in FLAVORS {
                remove(&mut g.world.players[player].items, flavor);
            }
            if let Some(flavor) = game_data()
                .config("SynergyFlavors")
                .and_then(|v| v[best.as_str()].as_str())
                .and_then(Item::parse)
            {
                g.world.players[player].items.push(flavor);
            }
        }
        Passive::PACHIRISU => {
            g.clock.set_timeout(1000.0, move |g| {
                let luck = g.world[pokemon].luck;
                if chance(&mut g.world.rng, 0.3, Some(luck), 1.0) {
                    g.clock.set_timeout(3000.0, move |g| {
                        g.world.players[player].items.push(Item::SITRUS_BERRY)
                    });
                }
            });
        }
        _ => {}
    }
    for item in g.world[pokemon].items.values() {
        if item == Item::CHEF_HAT {
            cook_when_stage_starts(g, player, pokemon);
        } else {
            on_inventory_stage_start(g, player, item);
        }
    }
}

/// `pokemon.cook` (items.ts cookDish)
#[derive(Clone, Debug, Default)]
pub struct Cook {
    pub dishes_made: Vec<Item>,
    pub fed_pokemons_id: Vec<Pid>,
    pub cooking_process: u64,
}

const GOURMET_COOK_DEFAULT_DURATION: f64 = 8000.0;
// config/game/synergies.ts:NB_DISHES_PER_GOURMET_SYNERGY[tier] ?? default
fn nb_dishes_per_gourmet_synergy(tier: usize, default: usize) -> usize {
    [0, 1, 2, 2].get(tier).copied().unwrap_or(default)
}

fn set_eat_or_idle(g: &mut Game, pid: Pid) {
    g.world[pid].action = if g.world[pid].dishes.size() > 0 { "Eat" } else { "Idle" }.to_owned();
}

// port of unit-score.ts:getUnitScore (board pokemon)
fn unit_score(g: &Game, pid: Pid) -> f64 {
    let p = &g.world[pid];
    100.0 * p.items.size() as f64 + 10.0 * p.stars + crate::data::data().rarity_cost[&p.rarity]
}

// port of items.ts:cookDish
fn cook_dish(g: &mut Game, player: Seat, chef: Pid, cook_duration: f64) {
    let p = &g.world[chef];
    let dish = if p.items.has(Item::COOKING_POT) {
        Some(Item::HEARTY_STEW)
    } else if p.types.has(Synergy::STELLAR) {
        Some(Item::RAINBOW_BEAN)
    } else if p.name.as_str().starts_with("ARCEUS")
        || p.name == Pkm::KECLEON
        || p.items.has(Item::GOURMET_MEMORY)
    {
        Some(Item::SANDWICH)
    } else {
        game_data()
            .config("DishByPkm")
            .and_then(|v| v[p.name.as_str()].as_str())
            .and_then(Item::parse)
    };
    if p.passive == Passive::GLUTTON {
        g.world[chef].add_max_hp(30.0);
        if g.world[chef].max_hp > 750.0 {
            add_title(&mut g.world, player, "GLUTTON");
        }
    }
    let Some(dish) = dish else { return };
    let mut t = 0.0;
    let cook_interval = std::rc::Rc::new(std::cell::Cell::new(0u64));
    let ci = cook_interval.clone();
    let id = g.clock.set_interval(500.0, move |g| {
        g.world[chef].action = "Cook".to_owned();
        t += 500.0;
        if t >= cook_duration {
            g.clock.clear(ci.get());
            g.world[chef].pp = g.world[chef].max_pp;
            // check again the gourmet tier in case it changed during cooking
            let tier = get_synergy_tier(g, player, Synergy::GOURMET);
            let n = nb_dishes_per_gourmet_synergy(tier, 2);
            let dishes = match dish {
                Item::BERRIES => {
                    let options: Vec<_> = NON_SPECIAL_BERRIES.iter().copied().filter(|i| !g.world[chef].items.has(*i)).collect();
                    pick_n_random_in(&mut g.world.rng, &options, n)
                }
                Item::MUSHROOMS => (0..n)
                    .map(|_| {
                        random_weighted(
                            &mut g.world.rng,
                            &[(Item::TINY_MUSHROOM, 77.0), (Item::BIG_MUSHROOM, 20.0), (Item::BALM_MUSHROOM, 3.0)],
                            None,
                            0.0,
                            1.0,
                            0.0,
                        )
                        .unwrap_or(Item::TINY_MUSHROOM)
                    })
                    .collect(),
                Item::SWEETS => pick_n_random_in(&mut g.world.rng, &SWEETS, n),
                _ => vec![dish; n],
            };
            for mut dish in dishes {
                let p = &g.world[chef];
                if matches!(p.name, Pkm::SKWOVET | Pkm::GREEDENT) {
                    if p.items.size() < 3 {
                        pokemon::add_items(g, chef, &[dish], player);
                    } else {
                        g.world.players[player].items.push(dish);
                    }
                } else if DISHES_GOING_TO_INVENTORY.contains(&dish) {
                    g.world.players[player].items.push(dish);
                    if let Some(c) = g.state.cooks.get_mut(&chef) {
                        c.dishes_made.push(dish);
                    }
                } else {
                    let mut candidates: Vec<_> = g.world.players[player]
                        .board
                        .keys()
                        .into_iter()
                        .filter(|&id| {
                            let ally = &g.world[id];
                            pokemon::can_eat(g, id)
                                && !ally.dishes.has(dish)
                                && (p.position_y == 0) == (ally.position_y == 0)
                                && distance_c(p.position_x, p.position_y, ally.position_x, ally.position_y) == 1
                                && (dish != Item::HERBA_MYSTICA || HERBA_MYSTICAS.iter().all(|d| !ally.dishes.has(*d)))
                        })
                        .collect();
                    candidates.sort_by(|a, b| unit_score(g, *b).total_cmp(&unit_score(g, *a)));
                    let target = candidates.first().copied().unwrap_or(chef);
                    if !pokemon::can_eat(g, target) {
                        continue;
                    }
                    if dish == Item::HERBA_MYSTICA {
                        let has = |t: Synergy| g.world[target].types.has(t) || g.world[target].types.has(Synergy::STELLAR);
                        let mut options: Vec<_> = [
                            (Synergy::FAIRY, Item::HERBA_MYSTICA_SWEET),
                            (Synergy::PSYCHIC, Item::HERBA_MYSTICA_SPICY),
                            (Synergy::ELECTRIC, Item::HERBA_MYSTICA_SOUR),
                            (Synergy::GRASS, Item::HERBA_MYSTICA_BITTER),
                        ]
                        .into_iter()
                        .filter_map(|(t, i)| has(t).then_some(i))
                        .collect();
                        if options.is_empty() {
                            options.push(Item::HERBA_MYSTICA_SALTY);
                        }
                        dish = pick_random_in(&mut g.world.rng, &options).unwrap_or(Item::HERBA_MYSTICA_SALTY);
                    }
                    g.world[target].dishes.add(dish);
                    g.world[target].action = "Eat".to_owned();
                    if let Some(c) = g.state.cooks.get_mut(&chef) {
                        c.fed_pokemons_id.push(target);
                        c.dishes_made.push(dish);
                    }
                }
            }
            g.clock.set_timeout(2000.0, move |g| set_eat_or_idle(g, chef));
        } else {
            g.world[chef].pp = crate::js::round((t / cook_duration) * g.world[chef].max_pp);
        }
    });
    cook_interval.set(id);
    g.state.cooks.insert(chef, Cook { dishes_made: vec![], fed_pokemons_id: vec![], cooking_process: id });
}

// port of items.ts:cookWhenStageStartsEffect
fn cook_when_stage_starts(g: &mut Game, player: Seat, pokemon: Pid) {
    g.clock.set_timeout(2000.0, move |g| {
        if g.world[pokemon].items.has(Item::CHEF_HAT) {
            cook_dish(g, player, pokemon, GOURMET_COOK_DEFAULT_DURATION);
        }
    });
}

// port of items.ts:cookWhenGivenHatEffect
fn cook_when_given_hat(g: &mut Game, player: Seat, pokemon: Pid) -> bool {
    let p = &g.world[pokemon];
    let can_equip = p.can_hold_items
        && (p.types.has(Synergy::GOURMET) || p.types.has(Synergy::STELLAR))
        && !p.items.has(Item::CHEF_HAT)
        && p.items.size() < 3;
    if !can_equip {
        return false; // prevent item effect if not equipped
    }
    let made = g.state.cooks.get(&pokemon).filter(|c| !c.dishes_made.is_empty()).cloned();
    if let Some(cook) = made {
        let nb_dishes = nb_dishes_per_gourmet_synergy(get_synergy_tier(g, player, Synergy::GOURMET), 0);
        for (i, dish_to_add_back) in cook.dishes_made.iter().copied().enumerate() {
            if i >= nb_dishes {
                continue; // gourmet tier decreased, don't give more dishes than allowed
            }
            if DISHES_GOING_TO_INVENTORY.contains(&dish_to_add_back) {
                g.world.players[player].items.push(dish_to_add_back);
            } else if let Some(&fed) = cook.fed_pokemons_id.get(i) {
                let mut eating = g.world.players[player].board.has(fed).then_some(fed);
                if !eating.is_some_and(|e| pokemon::can_eat(g, e)) {
                    // find another pokemon to give the dish to
                    let mut candidates: Vec<_> = g.world.players[player]
                        .board
                        .keys()
                        .into_iter()
                        .filter(|&id| pokemon::can_eat(g, id) && !g.world[id].dishes.has(dish_to_add_back))
                        .collect();
                    candidates.sort_by(|a, b| unit_score(g, *b).total_cmp(&unit_score(g, *a)));
                    eating = candidates.first().copied();
                }
                if let Some(e) = eating.filter(|e| pokemon::can_eat(g, *e)) {
                    g.world[e].dishes.add(dish_to_add_back);
                    g.world[e].action = "Eat".to_owned();
                }
            }
        }
    } else {
        let cook_duration = crate::js::clamp(g.state.round_time * 1000.0 - 2000.0, 0.0, GOURMET_COOK_DEFAULT_DURATION);
        cook_dish(g, player, pokemon, cook_duration);
    }
    can_equip
}

// port of items.ts:cancelCookWhenHatUnequippedEffect
fn cancel_cook_when_hat_unequipped(g: &mut Game, pokemon: Pid, player: Seat) {
    if let Some(cook) = g.state.cooks.get(&pokemon).cloned() {
        g.clock.clear(cook.cooking_process);
        if g.world[pokemon].action == "Cook" {
            set_eat_or_idle(g, pokemon);
        }
        for dish in cook.dishes_made {
            if DISHES_GOING_TO_INVENTORY.contains(&dish) && g.world.players[player].items.contains(&dish) {
                remove(&mut g.world.players[player].items, dish);
            } else {
                let eating = g.world.players[player]
                    .board
                    .keys()
                    .into_iter()
                    .find(|&id| g.world[id].dishes.has(dish) || g.world[id].items.has(dish));
                if let Some(pkm) = eating {
                    g.world[pkm].dishes.delete(dish);
                    g.world[pkm].items.delete(dish);
                    set_eat_or_idle(g, pkm);
                }
            }
        }
    }
    g.world[pokemon].action = "Idle".to_owned();
}

// port of items.ts ItemEffects[item] OnItemUnequippedEffect entries (called by unequipItems)
pub fn on_item_unequipped(g: &mut Game, pokemon: Pid, item: Item, player: Seat) {
    match item {
        Item::CHEF_HAT => cancel_cook_when_hat_unequipped(g, pokemon, player),
        Item::SURFBOARD => {
            if g.world[pokemon].name == Pkm::PIKACHU_SURFER {
                transform_pokemon(g, player, pokemon, Pkm::PIKACHU);
            }
        }
        Item::Z_RING => {
            let base = crate::data::get_pokemon_data(g.world[pokemon].name);
            g.world[pokemon].skill = base.skill;
            g.world[pokemon].max_pp = base.pp;
        }
        _ => {}
    }
}

// port of items.ts:DojoTicketOnItemDroppedEffect
fn send_to_dojo(g: &mut Game, player: Seat, pokemon: Pid, item: Item, ticket_level: f64) {
    if listed("NonPkm", g.world[pokemon].name.as_str()) {
        return;
    }
    let substitute = super::factory::create_pokemon_from_name(
        g,
        Pkm::SUBSTITUTE,
        super::factory::Custom::Player(player),
    );
    let held = g.world[pokemon].items.values();
    pokemon::add_items(g, substitute, &held, player);
    pokemon::remove_items(g, pokemon, &held, player);
    let leaving = crate::models::player::get_pokemon_at(
        &g.world,
        player,
        g.world[pokemon].position_x,
        g.world[pokemon].position_y,
    )
    .unwrap_or(pokemon);
    let p = &g.world[leaving];
    let (id, name, x, y) = (p.id.clone(), p.name, p.position_x, p.position_y);
    let s = &mut g.world[substitute];
    s.id = id;
    s.evolution = name;
    s.evolution_rule = "state".into();
    s.position_x = x;
    s.position_y = y;
    g.world.players[player].board.delete(leaving);
    g.world.players[player].board.set(substitute, ());
    let duration = if g.world.players[player].atlas.has("makuhita") { 2.0 } else { 3.0 };
    g.state.players[player]
        .pokemons_training_in_dojo
        .push(crate::game::state::DojoTraining {
            pokemon: leaving,
            ticket_level,
            return_stage: g.state.stage_level + duration,
        });
    g.world.players[player].dojo_pokemons.push(leaving);
    remove(&mut g.world.players[player].items, item);
    player::update_synergies(g, player);
}

// port of items.ts:ItemEffects[LAPRAS_PASSPORT]
fn travel(g: &mut Game, player: Seat, pokemon: Pid) {
    let previous = g.world.players[player].map.clone();
    let chosen: Vec<Synergy> = g.world[pokemon].types.values();
    let mut best = 0;
    let mut maps = vec![];
    let details = &game_data().config["RegionDetails"];
    for map in game_data().config["DungeonMaps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .filter(|s| *s != previous)
    {
        let count = details[map]["synergies"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| Synergy::parse(v.as_str()?))
            .filter(|t| g.world[pokemon].types.has(*t))
            .count();
        if count > best {
            best = count;
            maps.clear();
        }
        if count == best {
            maps.push(map);
        }
    }
    if let Some(map) = pick_random_in(&mut g.world.rng, &maps) {
        let map = map.to_owned();
        player::spawn_wandering_pokemon(
            g,
            player,
            player::WandererSpawn {
                pkm: Pkm::LAPRAS,
                kind: WandererType::DIALOG,
                behavior: WandererBehavior::SPECTATE,
                data: Some(map.clone()),
                delay: None,
                shiny: None,
            },
        );
        if g.state.stage_level >= crate::game::atlas::STAGE_ATLAS_UNLOCKED {
            crate::game::atlas::reset_legendaries(g, player);
        }
        g.clock.set_timeout(10000.0, move |g| {
            g.world.players[player].map = map.clone();
            g.state.players[player].regions.push(map);
            player::update_regional_pool_from(g, player, true, Some(&previous));
            if g.state.stage_level >= crate::game::atlas::STAGE_ATLAS_UNLOCKED {
                crate::game::atlas::assign_legendaries(g, player, &chosen);
            }
        });
    }
    remove(&mut g.world.players[player].items, Item::LAPRAS_PASSPORT);
}

// port of items.ts:openTreasureChest(player, room, reward) (called by game-commands / atlas)
pub fn open_treasure_chest(g: &mut Game, player: Seat, reward: &str) {
    let mut rewards_icons: Option<Vec<Item>> = None;
    let rewards: Vec<Item> = match reward {
        "sweets" => {
            rewards_icons = Some(vec![Item::SWEETS]);
            pick_n_random_in(&mut g.world.rng, &SWEETS, 5)
        }
        "itemComponents" => pick_n_random_in(&mut g.world.rng, &ITEM_COMPONENTS, 4),
        "componentsAndTickets" => {
            let picked = pick_n_random_in(&mut g.world.rng, &ITEM_COMPONENTS_NO_SCARF, 2);
            let mut out: Vec<Item> = picked
                .into_iter()
                .map(|item| if item == Item::FOSSIL_STONE { pick_random_in(&mut g.world.rng, &FOSSIL_STONES).unwrap_or(item) } else { item })
                .collect();
            out.push(Item::RECYCLE_TICKET);
            out.push(Item::EXCHANGE_TICKET);
            out
        }
        "craftableItems" => pick_n_random_in(&mut g.world.rng, &CRAFTABLE_NO_STONES_OR_SCARVES, 2),
        "mushrooms" => {
            rewards_icons = Some(vec![Item::MUSHROOMS]);
            vec![Item::TINY_MUSHROOM, Item::BIG_MUSHROOM, Item::BALM_MUSHROOM]
        }
        "goldBow" => vec![Item::GOLD_BOW],
        _ => vec![Item::BIG_NUGGET],
    };
    let data = rewards_icons.as_ref().unwrap_or(&rewards).iter().map(|i| i.as_str()).collect::<Vec<_>>().join(";");
    player::spawn_wandering_pokemon(
        g,
        player,
        player::WandererSpawn {
            pkm: Pkm::XATU,
            kind: WandererType::DIALOG,
            behavior: WandererBehavior::SPECTATE,
            data: Some(data),
            delay: Some(3000.0),
            shiny: Some(false),
        },
    );
    // upstream uses a plain setTimeout (not the room clock)
    g.clock.set_timeout(10000.0, move |g| {
        if rewards.first() == Some(&Item::BIG_NUGGET) {
            player::add_money(g, player, 10.0, true);
        } else {
            g.world.players[player].items.extend(rewards);
        }
    });
}

// port of items.ts:ItemEffects[RARE_CANDY]
fn rare_candy(g: &mut Game, player: Seat, pokemon: Pid) {
    let ctx = manager::EvolveArgs::of(manager::EvolutionType::ONE_TIME_EFFECT);
    let evolution = manager::get_evolution(g, pokemon, player, ctx);
    if evolution == Pkm::DEFAULT || MEGA_PKM.contains(&evolution) || g.world[pokemon].items.size() >= 3 {
        return; // prevent item from being equipped
    }
    let evolved = manager::evolve(g, pokemon, player, ctx);
    g.world[evolved].items.add(Item::RARE_CANDY);
    remove(&mut g.world.players[player].items, Item::RARE_CANDY);
    if g.world[evolved].items.has(Item::SHINY_CHARM) {
        g.world[evolved].shiny = true;
    }
}

// port of items.ts:ItemEffects[MEGA_STONE]
fn mega_stone(g: &mut Game, player: Seat, pokemon: Pid) {
    let p = &g.world[pokemon];
    // Glalie has a divergent rule that is both a mega and a count rule
    if p.name != Pkm::GLALIE && manager::get_handler(g, pokemon) != Some(manager::EvolutionType::MEGA) {
        return;
    }
    let mut ctx = manager::EvolveArgs::of(manager::EvolutionType::MEGA);
    ctx.mega_stone_used = true;
    if g.state.phase == GamePhaseState::PICK && crate::game::evolution::handlers::mega_can_evolve(g, pokemon, player, ctx) {
        remove(&mut g.world.players[player].items, Item::MEGA_STONE);
        crate::game::evolution::handlers::mega_evolve(g, pokemon, player, ctx);
    }
}

// port of items.ts:ItemEffects (OnItemDroppedEffect.apply returns whether default equip is allowed)
fn item_allows_equip(g: &mut Game, player: Seat, pokemon: Pid, item: Item) -> bool {
    let p = &g.world[pokemon];
    let name = p.name;
    let passive = p.passive;
    match item {
        _ if SYNERGY_STONES.contains(&item) => {
            return !synergy_given_by_item(item).is_some_and(|s| p.types.has(s) || p.types.has(Synergy::STELLAR));
        }
        _ if ability_per_tm(item).is_some() => {
            if !(p.types.has(Synergy::HUMAN) || p.types.has(Synergy::STELLAR)) {
                return false; // prevent equipping TMs on non-human pokemon
            }
            if p.items.has(Item::Z_RING) {
                return false; // prevent equipping TMs on pokemon with a Z-Move
            }
            if let Some(previous) = ABILITY_PER_TM_KEYS
                .into_iter()
                .find(|&i| ability_per_tm(i) == Some(p.tm))
            {
                g.world.players[player].items.push(previous);
            }
            let tm = ability_per_tm(item).unwrap_or(Ability::DEFAULT);
            g.world[pokemon].tm = tm;
            g.world[pokemon].skill = tm;
            g.world[pokemon].max_pp = 100.0;
            remove(&mut g.world.players[player].items, item);
        }
        _ if TERA_SHARDS.contains(&item) => {
            let Some(shard_type) = synergy_by_tera_shards(item) else { return false };
            if p.types.has(shard_type) {
                return false; // prevent consumming Tera Shards on pokemon that already have this type
            }
            g.world[pokemon].types.add(shard_type);
            remove(&mut g.world.players[player].items, item);
            player::update_synergies(g, player);
        }
        Item::METEORITE | Item::ROTOM_CATALOG => {
            if g.state.players[player].choices.iter().any(|c| c.kind == PlayerChoiceType::FORM_CHANGE) {
                return false;
            }
            let (forms, required): (Vec<Pkm>, Passive) = if item == Item::METEORITE {
                (vec![Pkm::DEOXYS, Pkm::DEOXYS_ATTACK, Pkm::DEOXYS_DEFENSE, Pkm::DEOXYS_SPEED], Passive::ALIEN_DNA)
            } else {
                (
                    vec![Pkm::ROTOM, Pkm::ROTOM_HEAT, Pkm::ROTOM_WASH, Pkm::ROTOM_FROST, Pkm::ROTOM_FAN, Pkm::ROTOM_MOW, Pkm::ROTOM_DRONE],
                    Passive::ROTOM,
                )
            };
            if passive == required {
                let pokemons = forms.iter().map(|f| PkmProposition::Pkm(*f)).collect();
                let mut choice = crate::game::models::schema::new_player_choice(g, PlayerChoiceType::FORM_CHANGE, vec![], pokemons, vec![]);
                choice.on_choice = Some(crate::game::state::OnChoice::FormChange { pokemon, forms });
                g.state.players[player].choices.push(choice);
            }
            return false; // prevent item from being equipped
        }
        Item::ZYGARDE_CUBE => {
            let cycle: &[Pkm] = match (item, passive) {
                (Item::ZYGARDE_CUBE, Passive::ZYGARDE) => &[Pkm::ZYGARDE_10, Pkm::ZYGARDE_50],
                _ => &[],
            };
            if let Some(i) = cycle.iter().position(|p| *p == name) {
                transform_pokemon(g, player, pokemon, cycle[(i + 1) % cycle.len()]);
            }
        }
        Item::PINK_NECTAR | Item::YELLOW_NECTAR | Item::RED_NECTAR | Item::PURPLE_NECTAR => {
            let target = match item {
                Item::PINK_NECTAR => Pkm::ORICORIO_PA_U,
                Item::YELLOW_NECTAR => Pkm::ORICORIO_POMPOM,
                Item::RED_NECTAR => Pkm::ORICORIO_BAILE,
                _ => Pkm::ORICORIO_SENSU,
            };
            if passive == Passive::NECTAR && name != target {
                transform_pokemon(g, player, pokemon, target);
            }
        }
        _ if OGERPON_MASKS.contains(&item) => {
            if !matches!(
                passive,
                Passive::OGERPON_TEAL
                    | Passive::OGERPON_CORNERSTONE
                    | Passive::OGERPON_WELLSPRING
                    | Passive::OGERPON_HEARTHFLAME
            ) {
                return false;
            }
            if let Some(old) = p
                .items
                .values()
                .into_iter()
                .find(|i| OGERPON_MASKS.contains(i))
            {
                g.world[pokemon].items.delete(old);
            } else if p.items.size() >= 3 {
                return false;
            }
            pokemon::add_items(g, pokemon, &[item], player);
            let target = match item {
                Item::TEAL_MASK => Pkm::OGERPON_TEAL_MASK,
                Item::CORNERSTONE_MASK => Pkm::OGERPON_CORNERSTONE_MASK,
                Item::WELLSPRING_MASK => Pkm::OGERPON_WELLSPRING_MASK,
                _ => Pkm::OGERPON_HEARTHFLAME_MASK,
            };
            transform_pokemon(g, player, pokemon, target);
            return true;
        }
        Item::CELL_BATTERY => {
            if (p.types.has(Synergy::ELECTRIC) || p.types.has(Synergy::STELLAR)) && !p.supercharged {
                g.world[pokemon].supercharged = true;
                remove(&mut g.world.players[player].items, item);
            }
        }
        Item::RECYCLE_TICKET => {
            let mut consumed = false;
            let mut i = 0;
            while i < g.world[pokemon].items.slot_count() {
                let held = g.world[pokemon].items.slot(i);
                i += 1;
                let Some(held) = held else { continue };
                if let Some(recipe) = game_data().config["ItemRecipe"][held.as_str()].as_array() {
                    g.world.players[player]
                        .items
                        .extend(recipe.iter().filter_map(|v| Item::parse(v.as_str()?)));
                    pokemon::remove_items(g, pokemon, &[held], player);
                    consumed = true;
                } else if ITEM_COMPONENTS.contains(&held) {
                    g.world.players[player].items.push(held);
                    pokemon::remove_items(g, pokemon, &[held], player);
                }
                if SCARVES.contains(&held) {
                    remove(&mut g.world.players[player].scarves_items, held);
                }
            }
            if consumed {
                remove(&mut g.world.players[player].items, item);
            }
        }
        Item::EXCHANGE_TICKET | Item::RICH_MULCH => {}
        Item::SOOTHE_BELL => {
            let types = p.types.values();
            crate::game::shop::assign_soothe_bell_shop(g, player, &types);
            remove(&mut g.world.players[player].items, item);
        }
        Item::CHEF_HAT => return cook_when_given_hat(g, player, pokemon),
        Item::PICNIC_SET => {
            if pokemon::can_eat(g, pokemon) {
                let (x, y) = (p.position_x, p.position_y);
                let mut count = 0;
                for id in g.world.players[player].board.keys() {
                    if pokemon::can_eat(g, id)
                        && distance_c(g.world[id].position_x, g.world[id].position_y, x, y) <= 1
                    {
                        g.world[id].dishes.add(Item::SANDWICH);
                        g.world[id].action = "Eat".into();
                        count += 1;
                    }
                }
                remove(&mut g.world.players[player].items, item);
                if count >= 9 {
                    add_title(&mut g.world, player, "PICNICKER");
                }
            }
        }
        Item::LAPRAS_PASSPORT => travel(g, player, pokemon),
        _ if FLAVORS.contains(&item) => return p.skill == Ability::DECORATE,
        Item::MALICIOUS_ARMOR | Item::AUSPICIOUS_ARMOR => return passive == Passive::CHARCADET,
        Item::SCROLL_OF_DARKNESS | Item::SCROLL_OF_WATERS => return passive == Passive::KUBFU,
        Item::RARE_CANDY => rare_candy(g, player, pokemon),
        Item::AMAZE_MULCH => {
            if listed("FlowerPotMons", name.as_str()) {
                g.world[pokemon].add_max_hp(50.0);
                g.world[pokemon].ap += 30.0;
                remove(&mut g.world.players[player].items, item);
            }
        }
        Item::SURFBOARD => {
            if name == Pkm::PIKACHU && p.items.size() < 3 {
                let new = transform_pokemon(g, player, pokemon, Pkm::PIKACHU_SURFER);
                g.world[new].items.add(item);
            }
            return true;
        }
        Item::Z_RING => {
            if p.can_hold_items && p.items.size() < 3 {
                let types = p.types.values();
                if types.iter().any(|t| z_crystals_by_synergy(*t).is_none()) {
                    // ZCrystalsBySynergy[type] is undefined: upstream pushes an undefined item
                    g.unsupported("game:item:Z_RING:zmoves_choice:unknownSynergy");
                    return true;
                }
                let items = types.iter().filter_map(|t| z_crystals_by_synergy(*t)).collect();
                let choice = crate::game::models::schema::new_player_choice(g, PlayerChoiceType::ZMOVES, items, vec![], vec![]);
                g.state.players[player].choices.push(choice);
            }
            return true;
        }
        Item::MEGA_STONE => mega_stone(g, player, pokemon),
        Item::BRONZE_DOJO_TICKET | Item::SILVER_DOJO_TICKET | Item::GOLD_DOJO_TICKET => {
            send_to_dojo(
                g,
                player,
                pokemon,
                item,
                match item {
                    Item::BRONZE_DOJO_TICKET => 1.0,
                    Item::SILVER_DOJO_TICKET => 2.0,
                    _ => 3.0,
                },
            )
        }
        _ if MEMORY_DISCS.contains(&item) => {
            return game_data().pokemons[name.as_str()].family.as_deref() == Some("TYPE_NULL");
        }
        _ => return true,
    }
    false
}

// port of game-commands.ts:OnDragDropItemCommand's effect loop; true skips default equip
pub fn on_item_dropped(g: &mut Game, player: Seat, pokemon: Pid, item: Item) -> bool {
    // Capture the passive before applying item effects: the upstream builds the effects array first.
    let recycle = g.world[pokemon].passive == Passive::RECYCLE;
    let ditto = g.world[pokemon].passive == Passive::DITTO;
    let allow = item_allows_equip(g, player, pokemon, item);
    // port of passives.ts:PassiveEffects[DITTO] (OnItemDroppedEffect)
    if ditto && FOSSIL_STONES.contains(&item) {
        let target = crate::data::data().config["items"]["FossilPkmByStone"][item.as_str()].as_str().and_then(Pkm::parse);
        if let Some(target) = target {
            transform_pokemon(g, player, pokemon, target);
        }
        remove(&mut g.world.players[player].items, item);
        return true; // prevent item from being equipped
    }
    if recycle {
        if BERRIES.contains(&item) {
            g.world[pokemon].add_max_hp(if SPECIAL_BERRIES.contains(&item) {
                45.0
            } else {
                15.0
            });
            remove(&mut g.world.players[player].items, item);
            return true;
        }
        if DISHES_GOING_TO_INVENTORY.contains(&item) {
            let hp_gained_by_dish = match item {
                Item::TART_APPLE | Item::SWEET_APPLE | Item::SIRUPY_APPLE => 15.0,
                Item::TINY_MUSHROOM => 10.0,
                Item::BIG_MUSHROOM | Item::NANAB_BERRY => 20.0,
                Item::BALM_MUSHROOM => 50.0,
                _ => f64::NAN,
            };
            if pokemon::can_eat(g, pokemon) {
                g.world[pokemon].add_max_hp(hp_gained_by_dish);
                g.world[pokemon].dishes.add(item);
                g.world[pokemon].action = "Eat".to_owned();
                remove(&mut g.world.players[player].items, item);
            }
            return true;
        }
        if CONSUMABLE_ITEMS.contains(&item) {
            g.world[pokemon].add_max_hp(30.0);
            if !DISHES.contains(&item) && !FLAVORS.contains(&item) && !SWEETS.contains(&item) {
                g.world.players[player].items.push(Item::TRASH);
            }
            if ability_per_tm(item).is_some() {
                let tms = &mut g.world.players[player].tms;
                let i = tms
                    .iter()
                    .position(|v| *v == item)
                    .unwrap_or(tms.len().saturating_sub(1));
                if i < tms.len() {
                    tms[i] = Item::TRASH;
                } else {
                    tms.push(Item::TRASH);
                }
            }
            remove(&mut g.world.players[player].items, item);
            return true;
        }
    }
    !allow
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use sha1::{Digest, Sha1};

    fn environment(seed: i32, name: Pkm) -> (Game, Pid) {
        let mut g = Game::blank(seed, None);
        crate::models::player::Player::new(&mut g.world, "player", "player", 0.0);
        g.state.players.push(Default::default());
        let p = super::super::factory::create_pokemon_from_name(
            &mut g,
            name,
            super::super::factory::Custom::None,
        );
        g.world[p].position_x = 3;
        g.world[p].position_y = 1;
        g.world.players[0].board.set(p, ());
        g.world.players[0].tms = vec![Item::TM_RAGE];
        g.world.players[0].life = 95.0;
        g.state.stage_level = 6.0;
        g.world.uuid_counter = 0;
        g.world.rng = crate::js::Rng::new(seed);
        (g, p)
    }

    fn view(g: &Game, p: Pid, cancel: bool) -> String {
        let list = |items: &[Item]| {
            items
                .iter()
                .map(|i| i.as_str())
                .collect::<Vec<_>>()
                .join(",")
        };
        let player = &g.world.players[0];
        let p = &g.world[p];
        let snapshot = [
            cancel.to_string(),
            g.world.rng.calls.to_string(),
            g.world.uuid_counter.to_string(),
            p.name.as_str().into(),
            p.hp.to_string(),
            p.max_hp.to_string(),
            p.atk.to_string(),
            p.def.to_string(),
            p.speed.to_string(),
            p.ap.to_string(),
            p.stacks.to_string(),
            p.range.to_string(),
            p.skill.as_str().into(),
            p.tm.as_str().into(),
            p.max_pp.to_string(),
            p.supercharged.to_string(),
            p.action.clone(),
            list(&p.items.values()),
            list(&p.dishes.values()),
            list(&player.items),
            list(&player.tms),
            player.life.to_string(),
            player.titles.join(","),
        ]
        .join("|");
        format!("{:x}", Sha1::digest(snapshot.as_bytes()))
    }

    #[test]
    fn item_drop_and_stage_effects_match_oracle() {
        let expected: Value =
            serde_json::from_str(include_str!("../../../game-parity/pokemon/effects.json"))
                .unwrap();
        for species in expected["drops"].as_array().unwrap() {
            let name = Pkm::parse(species[0].as_str().unwrap()).unwrap();
            for case in species[1].as_array().unwrap() {
                let item = Item::parse(case[0].as_str().unwrap()).unwrap();
                let (mut g, p) = environment(123, name);
                g.world.players[0].items = vec![item];
                let cancel = on_item_dropped(&mut g, 0, p, item);
                if !g.world.unsupported_features.is_empty() {
                    continue;
                }
                assert_eq!(
                    view(&g, p, cancel),
                    case[1].as_str().unwrap(),
                    "drop {name:?} {item:?}"
                );
            }
        }
        for case in expected["stages"].as_array().unwrap() {
            let name = Pkm::parse(case[0].as_str().unwrap()).unwrap();
            let seed = case[1].as_i64().unwrap() as i32;
            let (mut g, p) = environment(seed, name);
            if matches!(name, Pkm::SKWOVET | Pkm::SHUCKLE | Pkm::SLURPUFF) {
                g.world[p].items.add(Item::CHEF_HAT);
            }
            g.world.players[0].synergies.set(Synergy::GOURMET, 5.0);
            on_stage_start(&mut g, 0, p);
            for (i, dt) in [0.0, 1000.0, 2000.0, 1000.0, 4000.0, 4000.0, 2000.0].into_iter().enumerate() {
                if dt > 0.0 {
                    crate::game::clock::advance(&mut g, dt);
                }
                assert_eq!(
                    view(&g, p, false),
                    case[2][i].as_str().unwrap(),
                    "stage {name:?}/{seed}/{i}"
                );
            }
        }
    }
}

// port of the parts of player.ts:updateChefsHats that read `pokemon.cook`, queued by the core
// update_synergies (crate::models::player::ChefEvent) in the order they happened.
pub fn drain_chef_events(g: &mut Game, player: Seat) {
    use crate::models::player::ChefEvent;
    let events = std::mem::take(&mut g.world.players[player].chef_events);
    for event in events {
        match event {
            ChefEvent::HatUnequipped(chef) => {
                on_item_unequipped(g, chef, Item::CHEF_HAT, player);
                let Some(cook) = g.state.cooks.get(&chef).filter(|c| !c.dishes_made.is_empty()).cloned() else { continue };
                // chef lost its hat, remove all dishes made
                for (i, dish) in cook.dishes_made.iter().copied().enumerate() {
                    if DISHES_GOING_TO_INVENTORY.contains(&dish) && g.world.players[player].items.contains(&dish) {
                        remove(&mut g.world.players[player].items, dish);
                    } else if cook.fed_pokemons_id.get(i).is_some() {
                        // upstream reads fedPokemonsId[1] here, whatever i is
                        if let Some(&eating) = cook.fed_pokemons_id.get(1).filter(|&&e| g.world.players[player].board.has(e)) {
                            g.world[eating].dishes.delete(dish);
                            g.world[eating].action = "Idle".to_owned();
                        }
                    }
                }
            }
            ChefEvent::DishesTier { previous, new, holders } => {
                let previous_nb = nb_dishes_per_gourmet_synergy(previous, 0);
                let new_nb = nb_dishes_per_gourmet_synergy(new, 0);
                for chef in holders {
                    let Some(cook) = g.state.cooks.get(&chef).filter(|c| !c.dishes_made.is_empty()).cloned() else { continue };
                    if new_nb == 1 && cook.dishes_made.len() == 2 {
                        // if after cooking, gourmet goes from 4 to 3, needs to remove one of the two dishes
                        let dish = cook.dishes_made[1];
                        if DISHES_GOING_TO_INVENTORY.contains(&dish) && g.world.players[player].items.contains(&dish) {
                            remove(&mut g.world.players[player].items, dish);
                        } else if cook.fed_pokemons_id.len() == 2 {
                            let eating = cook.fed_pokemons_id[1];
                            if g.world.players[player].board.has(eating) {
                                g.world[eating].dishes.delete(dish);
                                g.world[eating].action = "Idle".to_owned();
                            }
                        }
                    } else if previous_nb == 1 && new_nb == 2 && cook.dishes_made.len() == 2 {
                        // if going back to 4 gourmet after removing a dish, needs to give back the dish
                        let dish = cook.dishes_made[1];
                        if DISHES_GOING_TO_INVENTORY.contains(&dish) {
                            g.world.players[player].items.push(dish);
                        } else if cook.fed_pokemons_id.len() == 2 {
                            let eating = cook.fed_pokemons_id[1];
                            if g.world.players[player].board.has(eating) && pokemon::can_eat(g, eating) {
                                g.world[eating].dishes.add(dish);
                                g.world[eating].action = "Eat".to_owned();
                            }
                        }
                    }
                }
            }
        }
    }
}
