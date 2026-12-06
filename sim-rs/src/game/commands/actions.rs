//! Player-action commands from game-commands.ts. Player/board lookups preserve schema insertion order.
use crate::enums::*;
use crate::game::evolution::manager;
use crate::game::models::{experience, player, synergies::get_synergy_tier};
use crate::game::pokemon::factory::{self, Custom};
use crate::game::{Game, Seat, data::game_data, enums::*, pokemon, room, shop, utils};
use crate::models::{player::get_pokemon_at, pokemon::Pid};
use crate::utils::random::pick_random_in;

// port of game-commands.ts:state.players.get(playerId)?.alive
fn alive(g: &Game, player: Seat) -> bool {
    g.state.players.get(player).is_some_and(|p| p.alive)
}

// port of game-commands.ts:player.board.get(pokemonId)
fn by_id(g: &Game, player: Seat, id: &str) -> Option<Pid> {
    g.world.players[player]
        .board
        .keys()
        .into_iter()
        .find(|&pid| g.world[pid].id == id)
}

// port of game-commands.ts:OnBuyPokemonCommand / OnPokemonCatchCommand bench insertion
fn put_on_bench(g: &mut Game, player: Seat, pid: Pid) {
    let x = utils::get_first_available_position_in_bench(g, player).unwrap_or(-1);
    g.world[pid].position_x = x;
    g.world[pid].position_y = 0;
    g.world.players[player].board.set(pid, ());
    pokemon::hooks::on_acquired(g, pid, player);
}

// port of game-commands.ts:OnBuyPokemonCommand.execute
pub fn on_buy_pokemon(g: &mut Game, player: Seat, index: usize) {
    if !alive(g, player) {
        return;
    }
    let Some(&name) = g.state.players[player]
        .shop
        .get(index)
        .filter(|n| **n != Pkm::DEFAULT)
    else {
        return;
    };
    let pid = factory::create_pokemon_from_name(g, name, Custom::Player(player));
    let merge = g.world[pid].evolution_rule == "count"
        && manager::can_evolve_if_getting_one(g, pid, player);
    let cost = shop::get_buy_price(g, name, g.state.special_game_rule);
    if g.world.players[player].money < cost
        || (utils::free_space_on_bench(g, player) == 0.0 && !merge)
    {
        return;
    }
    g.world.players[player].money -= cost;
    put_on_bench(g, player, pid);
    if g.world[pid].passive == Passive::UNOWN
        && (g.world.players[player]
            .effects
            .has(EffectEnum::TRANSCENDENCE)
            || g.state.players[player].shops_since_last_unown_shop == 0.0)
        && g.world.players[player].shop_free_rolls > 0.0
        && g.state.players[player]
            .shop
            .iter()
            .all(|p| *p == Pkm::DEFAULT || UNOWNS.contains(p))
    {
        shop::assign_shop(g, player, true);
        g.world.players[player].shop_free_rolls -= 1.0;
    } else {
        g.state.players[player].shop[index] = Pkm::DEFAULT;
    }
    room::check_evolutions_after_pokemon_acquired(g, player);
}

// port of game-commands.ts:OnRemoveFromShopCommand.execute
pub fn on_remove_from_shop(g: &mut Game, player: Seat, index: usize) {
    if !alive(g, player) {
        return;
    }
    let Some(&name) = g.state.players[player]
        .shop
        .get(index)
        .filter(|n| **n != Pkm::DEFAULT)
    else {
        return;
    };
    let cost = shop::get_buy_price(g, name, g.state.special_game_rule);
    if g.world.players[player].money >= cost {
        g.state.players[player].shop[index] = Pkm::DEFAULT;
        g.state.players[player].shop_locked = true;
        shop::release_pokemon(g, name, player);
    }
}

// port of game-commands.ts:OnPokemonCatchCommand.execute
pub fn on_pokemon_catch(g: &mut Game, player: Seat, id: &str) {
    if !alive(g, player) {
        return;
    }
    let wanderers = &mut g.state.players[player].wanderers;
    let Some(i) = wanderers.iter().position(|w| w.id == id) else {
        return;
    };
    let w = wanderers.remove(i);
    match w.kind {
        WandererType::CATCHABLE => {
            let pid = factory::create_pokemon_from_name(g, w.pkm, Custom::Player(player));
            if utils::free_space_on_bench(g, player) > 0.0
                || (g.world[pid].evolution_rule == "count"
                    && manager::can_evolve_if_getting_one(g, pid, player))
            {
                put_on_bench(g, player, pid);
                room::check_evolutions_after_pokemon_acquired(g, player);
            } else {
                shop::release_pokemon(g, w.pkm, player);
            }
        }
        WandererType::OUTLAW => {
            let reward = game_data().config["OUTLAW_GOLD_REWARD"]
                .as_f64()
                .unwrap_or(10.0);
            player::add_money(g, player, reward, true);
            utils::remove_in_array(&mut g.world.players[player].items, &Item::WANTED_NOTICE);
        }
        _ => {} // UNOWN awards account dust outside the headless room.
    }
}

// port of game-commands.ts:onPokemonChangePosition after coordinates are assigned
fn move_unit(g: &mut Game, player: Seat, pid: Pid, x: i32, y: i32) {
    let p = &mut g.world[pid];
    let (old_x, old_y) = (p.position_x, p.position_y);
    p.position_x = x;
    p.position_y = y;
    super::update::on_pokemon_change_position_from(g, player, pid, old_x, old_y, x, y, false);
}

// port of game-commands.ts:OnDragDropPokemonCommand.swapPokemonPositions
pub fn swap_pokemon_positions(g: &mut Game, player: Seat, pokemon: Pid, x: i32, y: i32) {
    let other = get_pokemon_at(&g.world, player, x, y);
    let (old_x, old_y) = (g.world[pokemon].position_x, g.world[pokemon].position_y);
    g.world[pokemon].position_x = x;
    g.world[pokemon].position_y = y;
    if let Some(other) = other {
        g.world[other].position_x = old_x;
        g.world[other].position_y = old_y;
        super::update::on_pokemon_change_position_from(g, player, other, x, y, old_x, old_y, false);
    }
    super::update::on_pokemon_change_position_from(g, player, pokemon, old_x, old_y, x, y, false);
}

// port of game-commands.ts:OnDragDropPokemonCommand.execute
pub fn on_drag_drop_pokemon(g: &mut Game, player: Seat, id: &str, x: i32, y: i32) {
    if !alive(g, player) || !(0..8).contains(&x) || !(0..4).contains(&y) {
        return;
    }
    let Some(pid) = by_id(g, player, id) else {
        return;
    };
    let from_bench = g.world[pid].position_y == 0;
    let to_bench = y == 0;
    let target = get_pokemon_at(&g.world, player, x, y);
    let mut success = false;
    let mut ditto_replaced = false;
    if g.world[pid].name == Pkm::DITTO
        && from_bench
        && target.is_some()
        && !(g.state.phase == GamePhaseState::FIGHT && !to_bench)
    {
        if let Some(target) = target.filter(|&t| pokemon::can_be_cloned(g, t)) {
            ditto_replaced = true;
            g.state.players[player].game_stats.dittos_used += 1.0;
            let base = game_data().baseline(g.world[target].name);
            let name = factory::get_alt_form_for_player(g, base, player);
            let replacement = factory::create_pokemon_from_name(g, name, Custom::Player(player));
            pokemon::hooks::on_acquired(g, replacement, player);
            let items = g.world[pid].items.values();
            g.world.players[player].items.extend(items);
            g.world.players[player].board.delete(pid);
            if let Some(slot) = utils::get_first_available_position_in_bench(g, player) {
                g.world[replacement].position_x = slot;
                g.world[replacement].position_y = 0;
                g.world.players[player].board.set(replacement, ());
                success = true;
            }
        } else if to_bench {
            swap_pokemon_positions(g, player, pid, x, y);
            success = true;
        }
    } else if g.world[pid].name == Pkm::MELTAN
        && target.is_some_and(|t| g.world[t].name == Pkm::MELMETAL)
    {
        if let Some(target) = target {
            g.world[target].add_max_hp(50.0);
        }
        let items = g.world[pid].items.values();
        g.world.players[player].items.extend(items);
        g.world.players[player].board.delete(pid);
        success = true;
    } else if from_bench && to_bench {
        swap_pokemon_positions(g, player, pid, x, y);
        success = true;
    } else if g.state.phase == GamePhaseState::PICK {
        let full = room::get_team_size(g, player)
            >= utils::max_team_size(g.world.players[player].level, g.state.special_game_rule);
        let allowed = if to_bench {
            game_data().pokemons[g.world[pid].name.as_str()].can_be_benched
                && target.is_none_or(|t| pokemon::can_be_placed(g, t))
                && !(full && target.is_some() && !pokemon::does_count_for_team_size(g, pid))
        } else {
            pokemon::can_be_placed(g, pid)
                && target
                    .is_none_or(|t| game_data().pokemons[g.world[t].name.as_str()].can_be_benched)
                && !(from_bench
                    && target.is_none()
                    && full
                    && pokemon::does_count_for_team_size(g, pid))
                && !(from_bench
                    && full
                    && target.is_some_and(|t| !pokemon::does_count_for_team_size(g, t)))
        };
        if allowed {
            swap_pokemon_positions(g, player, pid, x, y);
            success = true;
        }
    }
    if ditto_replaced {
        room::check_evolutions_after_pokemon_acquired(g, player);
    }
    if success {
        room::give_pending_pokemons(g, player);
        player::update_synergies(g, player);
        g.state.players[player].board_size = room::get_team_size(g, player);
    }
}

// port of game-commands.ts:OnSwitchBenchAndBoardCommand.execute
pub fn on_switch_bench_and_board(g: &mut Game, player: Seat, id: &str) {
    if !alive(g, player) || g.state.phase != GamePhaseState::PICK {
        return;
    }
    let Some(pid) = by_id(g, player, id) else {
        return;
    };
    if g.world[pid].position_y == 0 {
        let full = room::get_team_size(g, player)
            >= utils::max_team_size(g.world.players[player].level, g.state.special_game_rule);
        if let Some((x, y)) =
            utils::get_first_available_position_on_board_range(g, player, g.world[pid].range)
            && pokemon::can_be_placed(g, pid)
            && !(full && pokemon::does_count_for_team_size(g, pid))
        {
            move_unit(g, player, pid, x, y);
        }
    } else if let Some(x) = utils::get_first_available_position_in_bench(g, player) {
        move_unit(g, player, pid, x, 0);
    }
    room::give_pending_pokemons(g, player);
    player::update_synergies(g, player);
    g.state.players[player].board_size = room::get_team_size(g, player);
}

// port of game-commands.ts:Object.entries(ItemRecipe).find (fossil stones craft as FOSSIL_STONE)
fn combine(a: Item, b: Item) -> Option<Item> {
    let fossil = |i: Item| if FOSSIL_STONES.contains(&i) { Item::FOSSIL_STONE } else { i };
    let (a, b) = (fossil(a), fossil(b));
    game_data().config["ItemRecipe"]
        .as_object()?
        .iter()
        .find_map(|(result, recipe)| {
            let pair = (recipe[0].as_str()?, recipe[1].as_str()?);
            if pair == (a.as_str(), b.as_str()) || pair == (b.as_str(), a.as_str()) {
                Item::parse(result)
            } else {
                None
            }
        })
}

// port of game-commands.ts:track a crafted scarf (7.0.1: only up to the NORMAL synergy tier)
fn register_scarf(g: &mut Game, player: Seat, a: Item, b: Item, result: Item) {
    if (a == Item::SILK_SCARF || b == Item::SILK_SCARF)
        && g.world.players[player].scarves_items.len()
            < crate::game::models::synergies::get_synergy_tier(g, player, Synergy::NORMAL)
    {
        g.world.players[player].scarves_items.push(result);
    }
}

// port of game-commands.ts:OnDragDropCombineCommand.execute
pub fn on_drag_drop_combine(g: &mut Game, player: Seat, a: Item, b: Item) {
    if !alive(g, player) {
        return;
    }
    let items = &g.world.players[player].items;
    if !items.contains(&a)
        || !items.contains(&b)
        || (a == b && items.iter().filter(|i| **i == a).count() < 2)
    {
        return;
    }
    let result = if a == Item::EXCHANGE_TICKET || b == Item::EXCHANGE_TICKET {
        let old = if a == Item::EXCHANGE_TICKET { b } else { a };
        let pool: &[Item] = if ITEM_COMPONENTS_NO_FOSSIL_OR_SCARF.contains(&old)
            || FOSSIL_STONES.contains(&old)
        {
            &ITEM_COMPONENTS_NO_FOSSIL_OR_SCARF
        } else if SYNERGY_STONES.contains(&old) {
            &SYNERGY_STONES
        } else if CRAFTABLE_ITEMS_NO_SCARVES.contains(&old) {
            &CRAFTABLE_NO_STONES_OR_SCARVES
        } else {
            return;
        };
        let options: Vec<_> = pool.iter().copied().filter(|i| *i != old).collect();
        pick_random_in(&mut g.world.rng, &options)
    } else if a == Item::RECYCLE_TICKET || b == Item::RECYCLE_TICKET {
        let old = if a == Item::RECYCLE_TICKET { b } else { a };
        let Some(recipe) = game_data().config["ItemRecipe"][old.as_str()].as_array() else {
            return;
        };
        if SCARVES.contains(&old) {
            utils::remove_in_array(&mut g.world.players[player].scarves_items, &old);
        }
        let items = &mut g.world.players[player].items;
        utils::remove_in_array(items, &a);
        utils::remove_in_array(items, &b);
        items.extend(recipe.iter().filter_map(|v| Item::parse(v.as_str()?)));
        player::update_synergies(g, player);
        return;
    } else {
        combine(a, b)
    };
    if let Some(result) = result {
        register_scarf(g, player, a, b, result);
        let items = &mut g.world.players[player].items;
        items.push(result);
        utils::remove_in_array(items, &a);
        utils::remove_in_array(items, &b);
        player::update_synergies(g, player);
    }
}

// port of game-commands.ts:OnDragDropItemCommand flower pot and berry-tree zones
fn grow_pot(g: &mut Game, player: Seat, index: usize, pid: Pid) {
    let evolution = g.world[pid].evolution;
    if evolution == Pkm::DEFAULT {
        return;
    }
    let next = factory::create_pokemon_from_name(g, evolution, Custom::Player(player));
    g.world[next].action = PokemonActionState::SLEEP.as_str().into();
    g.world.players[player].flower_pots[index] = next;
    utils::remove_in_array(&mut g.world.players[player].items, &Item::RICH_MULCH);
    if g.world[next].evolution == Pkm::DEFAULT
        && g.world.players[player]
            .board
            .keys()
            .into_iter()
            .any(|id| g.world[id].passive == Passive::NECTAR)
    {
        let nectar = match FLOWER_POTS.get(index) {
            Some(FlowerPot::BLUE) => Some(Item::PURPLE_NECTAR),
            Some(FlowerPot::PINK) => Some(Item::RED_NECTAR),
            Some(FlowerPot::WHITE) => Some(Item::PINK_NECTAR),
            Some(FlowerPot::YELLOW) => Some(Item::YELLOW_NECTAR),
            _ => None,
        };
        if let Some(n) = nectar.filter(|n| !g.world.players[player].items.contains(n)) {
            g.world.players[player].items.push(n);
        }
    }
}

// port of config/game/synergies.ts:GOLDEN_BERRY_TREE_TYPES
const GOLDEN_BERRIES: [Item; 3] = [
    Item::GOLDEN_RAZZ_BERRY,
    Item::GOLDEN_NANAB_BERRY,
    Item::GOLDEN_PINAP_BERRY,
];

// port of game-commands.ts:OnDragDropItemCommand.execute
pub fn on_drag_drop_item(g: &mut Game, player: Seat, item: Item, zone: &str, index: i32) {
    if !alive(g, player) || !g.world.players[player].items.contains(&item) {
        return;
    }
    let pid = match zone {
        "flower-pot-zone" => {
            let index = index as usize;
            if index >= crate::game::side::flower_pots::get_flower_pots_unlocked(g, player).len()
                || !matches!(item, Item::RICH_MULCH | Item::AMAZE_MULCH)
            {
                return;
            }
            let Some(&pid) = g.world.players[player].flower_pots.get(index) else {
                return;
            };
            if item == Item::RICH_MULCH {
                grow_pot(g, player, index, pid);
                return;
            }
            pid
        }
        "berry-tree-zone" => {
            let index = index as usize;
            if index >= get_synergy_tier(g, player, Synergy::GRASS)
                || !matches!(item, Item::RICH_MULCH | Item::AMAZE_MULCH)
            {
                return;
            }
            if item == Item::AMAZE_MULCH {
                let list: Vec<_> = GOLDEN_BERRIES
                    .into_iter()
                    .filter(|b| !g.world.players[player].berry_trees_type.contains(b))
                    .collect();
                if let Some(choice) = pick_random_in(&mut g.world.rng, &list)
                    && let Some(berry) = g.world.players[player].berry_trees_type.get_mut(index)
                {
                    *berry = choice;
                }
            }
            if let Some(stage) = g.world.players[player].berry_trees_stages.get_mut(index) {
                *stage = 3.0;
            }
            utils::remove_in_array(&mut g.world.players[player].items, &item);
            return;
        }
        _ => {
            let Some(pid) = get_pokemon_at(&g.world, player, index % 8, index.div_euclid(8)) else {
                return;
            };
            pid
        }
    };
    if g.world[pid].position_y != 0 && g.state.phase == GamePhaseState::FIGHT {
        return;
    }
    if pokemon::effects::on_item_dropped(g, player, pid, item) {
        return;
    }
    if DISHES.contains(&item) {
        if pokemon::can_eat(g, pid) && !g.world[pid].dishes.has(item) {
            g.world[pid].dishes.add(item);
            g.world[pid].action = PokemonActionState::EAT.as_str().into();
            utils::remove_in_array(&mut g.world.players[player].items, &item);
            g.world[pid].items.add(item);
            let evolved = room::check_item_evolution(g, player, pid, Some(item)).unwrap_or(pid);
            g.world[evolved].items.delete(item);
        }
        return;
    }
    let unholdable = UNHOLDABLE_ITEMS.contains(&item);
    let consumable = CONSUMABLE_ITEMS.contains(&item);
    if (unholdable && !consumable) || (!g.world[pid].can_hold_items && !(unholdable && consumable))
    {
        return;
    }
    let basic = ITEM_COMPONENTS.contains(&item);
    let component = g.world[pid]
        .items
        .values()
        .into_iter()
        .find(|i| ITEM_COMPONENTS.contains(i));
    if (g.world[pid].items.size() >= 3 && !(basic && component.is_some()) && !unholdable)
        || (!basic && g.world[pid].items.has(item))
    {
        return;
    }
    if let Some(other) = component.filter(|_| basic) {
        let Some(result) = combine(other, item) else {
            return;
        };
        register_scarf(g, player, other, item, result);
        g.world[pid].items.delete(other);
        utils::remove_in_array(&mut g.world.players[player].items, &item);
        if g.world[pid].items.has(result)
            || ((SYNERGY_STONES.contains(&result) || result == Item::FRIEND_BOW)
                && synergy_given_by_item(result).is_some_and(|t| pokemon::has_synergy(g, pid, t)))
        {
            g.world.players[player].items.push(result);
        } else {
            pokemon::add_items(g, pid, &[result], player);
        }
    } else {
        if SYNERGY_STONES.contains(&item)
            && synergy_given_by_item(item).is_some_and(|t| pokemon::has_synergy(g, pid, t))
        {
            return;
        }
        pokemon::add_items(g, pid, &[item], player);
        utils::remove_in_array(&mut g.world.players[player].items, &item);
    }
    if g.world[pid].items.has(Item::SHINY_CHARM) {
        g.world[pid].shiny = true;
    }
    room::check_item_evolution(g, player, pid, Some(item));
    if unholdable && g.world[pid].items.has(item) {
        g.world[pid].items.delete(item);
        if !consumable && !matches!(item, Item::RICH_MULCH | Item::AMAZE_MULCH) {
            g.world.players[player].items.push(item);
        }
    }
    player::update_synergies(g, player);
}

// port of game-commands.ts:OnSellPokemonCommand.execute
pub fn on_sell_pokemon(g: &mut Game, player: Seat, id: &str) {
    if !alive(g, player) {
        return;
    }
    let Some(pid) = by_id(g, player, id) else {
        return;
    };
    let p = &g.world[pid];
    let name = p.name;
    if p.position_y != 0 && g.state.phase == GamePhaseState::FIGHT {
        return;
    }
    if g.state.special_game_rule == Some(SpecialGameRule::DITTO_PARTY) && name == Pkm::DITTO {
        return;
    }
    g.next_uuid(); // pokemon-entity.ts:canSell instantiates a baseline even when the sale is refused.
    if !game_data().pokemons[name.as_str()].can_be_sold {
        return;
    }
    g.world.players[player].board.delete(pid);
    shop::release_pokemon(g, name, player);
    let price = shop::get_sell_price(g, pid, g.state.special_game_rule);
    player::add_money(g, player, price, false);
    let items = g.world[pid].items.values();
    g.world.players[player].items.extend(items);
    if let Some(tm) = tm_per_ability(g.world[pid].tm) {
        g.world.players[player].items.push(tm);
    }
    player::update_synergies(g, player);
    g.state.players[player].board_size = room::get_team_size(g, player);
    pokemon::hooks::after_sell(g, pid, player);
    room::give_pending_pokemons(g, player);
    let partner = &g.world.players[player].double_up_partner_id;
    if !partner.is_empty() && g.world[pid].position_x == 7 && g.world[pid].position_y == 0 {
        g.state.players[player].trade_status = 0.0;
        if let Some(other) = g.seat_of(partner) {
            g.state.players[other].trade_status = 0.0;
        }
    }
}

// port of game-commands.ts:OnUseItemCommand.execute
pub fn on_use_item(g: &mut Game, player: Seat, item: Item) {
    if !alive(g, player) || !g.world.players[player].items.contains(&item) || !room::is_gift(item) {
        return;
    }
    let partner = &g.world.players[player].double_up_partner_id;
    if partner.is_empty() {
        return;
    }
    if let Some(other) = g.seat_of(partner) {
        room::open_gift(g, item, player, other);
        utils::remove_in_array(&mut g.world.players[player].items, &item);
    }
}

// port of game-commands.ts:OnShopRerollCommand.execute
pub fn on_shop_reroll(g: &mut Game, player: Seat) {
    if !alive(g, player) {
        return;
    }
    let cost = if g.world.players[player].shop_free_rolls > 0.0 {
        0.0
    } else {
        1.0
    };
    if g.world.players[player].money < cost {
        return;
    }
    let stats = &mut g.state.players[player].game_stats;
    stats.reroll_count += 1.0;
    stats.reroll_count_since_last_ditto += 1.0;
    g.world.players[player].money -= cost;
    if g.world.players[player].shop_free_rolls > 0.0 {
        g.world.players[player].shop_free_rolls -= 1.0;
    } else {
        let extra = g.world.players[player]
            .items
            .iter()
            .filter(|i| **i == Item::REPEAT_BALL)
            .count();
        g.world.players[player].shop_free_rolls += extra as f64;
    }
    shop::assign_shop(g, player, true);
    if g.state.players[player].game_stats.reroll_count % crate::game::atlas::SPOINK_REROLLS_PER_EMERA == 0.0
        && g.world.players[player].atlas.has("spoink")
    {
        g.world.players[player].atlas.emera += 1.0;
    }
}

// port of game-commands.ts:OnLockCommand.execute
pub fn on_lock(g: &mut Game, player: Seat) {
    if alive(g, player) {
        g.state.players[player].shop_locked = !g.state.players[player].shop_locked;
    }
}

// port of game-commands.ts:OnLevelUpCommand.execute
pub fn on_level_up(g: &mut Game, player: Seat) {
    if !alive(g, player) {
        return;
    }
    let cost = experience::get_level_up_cost(g.state.special_game_rule);
    if g.world.players[player].money >= cost && experience::can_level_up(g, player) {
        player::add_experience(g, player, 4.0);
        g.world.players[player].money -= cost;
    }
}

// port of game-commands.ts:OnPickBerryCommand.execute
pub fn on_pick_berry(g: &mut Game, player: Seat, index: usize) {
    if !alive(g, player)
        || !g.world.players[player]
            .berry_trees_stages
            .get(index)
            .is_some_and(|s| *s >= 3.0)
    {
        return;
    }
    g.world.players[player].berry_trees_stages[index] = 0.0;
    let item = if get_synergy_tier(g, player, Synergy::GRASS) == 4 {
        GOLDEN_BERRIES.get(index)
    } else {
        g.world.players[player].berry_trees_type.get(index)
    };
    if let Some(&item) = item {
        g.world.players[player].items.push(item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn items(list: &[Item]) -> String {
        list.iter()
            .map(|i| i.as_str())
            .collect::<Vec<_>>()
            .join(",")
    }

    fn view(g: &Game) -> Vec<String> {
        let p = &g.world.players[0];
        let side = &g.state.players[0];
        let board = p
            .board
            .keys()
            .iter()
            .map(|&id| {
                let pk = &g.world[id];
                [
                    pk.id.clone(),
                    pk.name.as_str().into(),
                    pk.position_x.to_string(),
                    pk.position_y.to_string(),
                    pk.action.clone(),
                    pk.stacks.to_string(),
                    pk.stars.to_string(),
                    pk.hp.to_string(),
                    pk.atk.to_string(),
                    pk.ap.to_string(),
                    pk.speed.to_string(),
                    pk.tm.as_str().into(),
                    pk.skill.as_str().into(),
                    items(&pk.items.values()),
                    pk.types
                        .values()
                        .iter()
                        .map(|t| t.as_str())
                        .collect::<Vec<_>>()
                        .join(","),
                    items(&pk.dishes.values()),
                    pk.shiny.to_string(),
                ]
                .join(":")
            })
            .collect::<Vec<_>>()
            .join(";");
        vec![
            g.world.rng.calls.to_string(),
            g.world.uuid_counter.to_string(),
            p.money.to_string(),
            p.shop_free_rolls.to_string(),
            side.shop_locked.to_string(),
            side.board_size.to_string(),
            p.level.to_string(),
            p.experience.to_string(),
            side.game_stats.reroll_count.to_string(),
            side.game_stats.reroll_count_since_last_ditto.to_string(),
            side.game_stats.dittos_used.to_string(),
            items(&p.items),
            side.shop
                .iter()
                .map(|p| p.as_str())
                .collect::<Vec<_>>()
                .join(","),
            board,
            p.berry_trees_stages
                .iter()
                .map(f64::to_string)
                .collect::<Vec<_>>()
                .join(","),
            items(&p.berry_trees_type),
            p.synergies
                .keys()
                .iter()
                .map(|t| format!("{}:{}", t.as_str(), p.synergy(*t)))
                .collect::<Vec<_>>()
                .join(","),
            p.effects
                .values()
                .iter()
                .map(|e| e.as_str())
                .collect::<Vec<_>>()
                .join(","),
            side.wanderers
                .iter()
                .map(|w| w.id.as_str())
                .collect::<Vec<_>>()
                .join(","),
            p.titles.join(","),
            p.pokemons_played.join(","),
        ]
    }

    #[test]
    fn commands_match_recorded_actions() {
        let corpus: Value =
            serde_json::from_str(include_str!("../../../game-parity/actions/expected.json"))
                .unwrap();
        for sample in corpus["samples"].as_array().unwrap() {
            let seed = sample["seed"].as_i64().unwrap() as i32;
            let mut g = Game::blank(seed, None);
            g.state.light_x = 3.0;
            g.state.light_y = 2.0;
            g.state.stage_level = 6.0;
            g.state.phase = GamePhaseState::PICK;
            g.state.shop = shop::new_shop(&mut g);
            room::new_player(
                &mut g,
                "player",
                "player",
                0.0,
                0.0,
                "0129/Normal",
                false,
                1.0,
                "",
                Role::BASIC,
            );
            g.state.players[0].shop = sample["shop"]
                .as_array()
                .unwrap()
                .iter()
                .map(|n| Pkm::parse(n.as_str().unwrap()).unwrap())
                .collect();
            g.world.players[0].money = 40.0;
            g.world.players[0].items = sample["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|n| Item::parse(n.as_str().unwrap()).unwrap())
                .collect();
            g.world.players[0].berry_trees_stages[0] = 3.0;
            g.state.players[0]
                .wanderers
                .push(crate::game::state::Wanderer {
                    id: "w".into(),
                    kind: WandererType::CATCHABLE,
                    pkm: Pkm::CHARMANDER,
                    shiny: false,
                    behavior: WandererBehavior::SPECTATE,
                    data: String::new(),
                });
            let check = |g: &Game, v: &Value, kind: &str| {
                for (i, (actual, expected)) in
                    view(g).into_iter().zip(v.as_array().unwrap()).enumerate()
                {
                    assert_eq!(
                        actual,
                        expected.as_str().unwrap(),
                        "{seed} {kind} field {i}"
                    );
                }
            };
            check(&g, &sample["start"], "initial");
            for step in sample["steps"].as_array().unwrap() {
                let name = step["cmd"].as_str().unwrap();
                let cmd =
                    crate::game::io::decision::to_command(&g, name, "player", &step["payload"])
                        .unwrap();
                crate::game::commands::dispatch(&mut g, cmd);
                check(&g, &step["view"], name);
            }
        }
    }
}
