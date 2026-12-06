//! port of core/atlas.ts, config/game/atlas.ts (data in game.json `AtlasTree`) and the methods of
//! models/colyseus-models/atlas-manager.ts. The schema half lives on the core player
//! (`g.world.players[seat].atlas`) because fights read `unlockedNodes`.

use crate::enums::*;
use crate::game::data::game_data;
use crate::game::enums::*;
use crate::game::evolution::manager;
use crate::game::models::player as model;
use crate::game::pokemon::factory::{Custom, create_pokemon_from_name};
use crate::game::{Game, Seat, room};
use crate::models::player::NB_LEGENDARY_PROPOSITIONS;
use crate::utils::random::{pick_n_random_in, pick_random_in};

/// config/game/atlas.ts:STAGE_ATLAS_UNLOCKED
pub const STAGE_ATLAS_UNLOCKED: f64 = 20.0;
/// config/game/atlas.ts:SPOINK_REROLLS_PER_EMERA
pub const SPOINK_REROLLS_PER_EMERA: f64 = 80.0;

fn tree() -> &'static serde_json::Value {
    &game_data().config["AtlasTree"]
}

/// AtlasTree.nodes ids in declaration order.
pub fn node_ids() -> Vec<&'static str> {
    tree()["nodes"].as_object().map(|m| m.keys().map(String::as_str).collect()).unwrap_or_default()
}

fn node(id: &str) -> Option<&'static serde_json::Value> {
    tree()["nodes"].get(id)
}

pub(crate) fn node_type(id: &str) -> &'static str {
    node(id).and_then(|n| n["type"].as_str()).unwrap_or("")
}

fn proposition_to_string(p: &PkmProposition) -> String {
    match p {
        PkmProposition::Pkm(p) => p.as_str().to_string(),
        PkmProposition::Duo(d) => d.clone(),
    }
}

fn legendary_index(node_id: &str) -> usize {
    // Number(nodeId.at(-1)) - 1
    node_id.chars().last().and_then(|c| c.to_digit(10)).map(|d| d as usize).unwrap_or(0).wrapping_sub(1)
}

// port of game-room.ts onMessage(Transfer.ATLAS_NODE) (= TrainingRoom.unlockAtlasNode)
pub fn unlock_atlas_node(g: &mut Game, player_id: &str, node_id: &str) {
    if g.state.game_finished || g.state.stage_level < STAGE_ATLAS_UNLOCKED {
        return;
    }
    if let Some(seat) = g.seat_of(player_id) {
        unlock_node(g, seat, node_id);
    }
}

// port of atlas-manager.ts:unlockNode(nodeId, player, room)
pub fn unlock_node(g: &mut Game, player: Seat, node_id: &str) {
    if can_unlock_node(g, player, node_id) {
        g.world.players[player].atlas.emera -= 1.0;
        g.world.players[player].atlas.add(node_id);
        activate_atlas_node(g, player, node_id);
    }
}

// port of atlas-manager.ts:canUnlockNode(nodeId, player)
pub fn can_unlock_node(g: &mut Game, player: Seat, node_id: &str) -> bool {
    g.world.players[player].life > 0.0
        && g.world.players[player].atlas.emera > 0.0
        && is_connected_and_unlockable(g, player, node_id)
}

// port of atlas-manager.ts:isConnectedAndUnlockable(nodeId, player)
pub fn is_connected_and_unlockable(g: &mut Game, player: Seat, node_id: &str) -> bool {
    let Some(n) = node(node_id) else { return false };
    let atlas = &g.world.players[player].atlas;
    if atlas.has(node_id) {
        return false;
    }
    if n["type"] == "condition" && !test_atlas_node_condition(g, player, n["condition"].as_str().unwrap_or("")) {
        return false;
    }
    let atlas = &g.world.players[player].atlas;
    if n["type"] == "legendary" {
        let pkm = atlas.legendaries.get(legendary_index(node_id));
        if pkm.is_none_or(|p| p.is_empty()) {
            return false;
        }
    }
    tree()["connections"].as_array().into_iter().flatten().any(|c| {
        let (from, to) = (c["from"].as_str().unwrap_or(""), c["to"].as_str().unwrap_or(""));
        (from == node_id && atlas.has(to)) || (to == node_id && atlas.has(from))
    })
}

/// Nodes connected to `node_id` in AtlasTree.connections.
pub fn neighbors(node_id: &str) -> Vec<&'static str> {
    tree()["connections"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let (from, to) = (c["from"].as_str()?, c["to"].as_str()?);
            if from == node_id {
                Some(to)
            } else if to == node_id {
                Some(from)
            } else {
                None
            }
        })
        .collect()
}

/// `isConnectedAndUnlockable` without the connection test: the node's own condition and legendary checks.
pub fn passable(g: &Game, player: Seat, node_id: &str) -> bool {
    let Some(n) = node(node_id) else { return false };
    let atlas = &g.world.players[player].atlas;
    if atlas.has(node_id) {
        return false;
    }
    if n["type"] == "condition" && !test_atlas_node_condition(g, player, n["condition"].as_str().unwrap_or("")) {
        return false;
    }
    n["type"] != "legendary"
        || atlas.legendaries.get(legendary_index(node_id)).is_some_and(|p| !p.is_empty())
}

// port of atlas-manager.ts:resetLegendaries()
pub fn reset_legendaries(g: &mut Game, player: Seat) {
    let atlas = &mut g.world.players[player].atlas;
    let kept: Vec<String> = atlas
        .legendaries
        .iter()
        .enumerate()
        .map(|(i, l)| if atlas.has(&format!("legendary{}", i + 1)) { l.clone() } else { String::new() })
        .collect();
    atlas.legendaries = kept;
}

// port of atlas-manager.ts:assignLegendaries(player, portalSynergies)
pub fn assign_legendaries(g: &mut Game, player: Seat, portal_synergies: &[Synergy]) {
    let mut symbols: Vec<Synergy> = portal_synergies.to_vec();
    symbols.extend(crate::game::models::synergies::get_top_synergies(g, player, Some(1)));
    let map = g.world.players[player].map.clone();
    symbols.extend(
        game_data().config["RegionDetails"][map.as_str()]["synergies"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| Synergy::parse(s.as_str()?)),
    );
    symbols.truncate(NB_LEGENDARY_PROPOSITIONS);
    g.world.players[player].atlas.symbols = symbols.clone();
    let new_legendaries = crate::game::pools::assign_legendaries(g, player, &symbols);
    let atlas = &mut g.world.players[player].atlas;
    let old = atlas.legendaries.clone();
    atlas.legendaries = new_legendaries
        .iter()
        .enumerate()
        .map(|(i, l)| {
            if atlas.has(&format!("legendary{}", i + 1)) {
                old.get(i).cloned().unwrap_or_default()
            } else {
                proposition_to_string(l)
            }
        })
        .collect();
}

// port of atlas.ts:testAtlasNodeCondition(condition, player)
pub fn test_atlas_node_condition(g: &Game, player: Seat, condition: &str) -> bool {
    match condition {
        "keystone" => tree()["nodes"].as_object().into_iter().flatten().any(|(id, n)| {
            (n["type"] == "keystone" || n["type"] == "item") && g.world.players[player].atlas.has(id)
        }),
        "mega" => g.world.players[player].board.keys().into_iter().any(|pid| {
            let p = &g.world[pid];
            // mega-evolution.ts:canMegaEvolve
            MEGA_PKM.contains(&p.evolution) || p.evolutions.iter().any(|e| MEGA_PKM.contains(e))
        }),
        _ => false,
    }
}

// port of atlas.ts:setPlayerLife(player, room, life)
fn set_player_life(g: &mut Game, player: Seat, life: f64) {
    g.world.players[player].life = life;
    if g.state.game_mode != GameMode::DOUBLE_UP {
        return;
    }
    if let Some(partner) = g.seat_of(&g.world.players[player].double_up_partner_id.clone()) {
        if g.state.players[partner].alive {
            g.world.players[partner].life = life;
        }
    }
}

fn give_item_choice(g: &mut Game, player: Seat, list: &[Item]) {
    let items = pick_n_random_in(&mut g.world.rng, list, 3);
    let choice = crate::game::models::schema::new_player_choice(g, PlayerChoiceType::ITEM, items, vec![], vec![]);
    g.state.players[player].choices.push(choice);
}

// port of atlas.ts:activateAtlasNode(nodeId, player, room)
pub fn activate_atlas_node(g: &mut Game, player: Seat, node_id: &str) {
    atlas_node_effect(g, player, node_id);
    let Some(n) = node(node_id) else { return };
    if n["type"] == "item" {
        if let Some(item) = n["item"].as_str().and_then(Item::parse) {
            g.world.players[player].items.push(item);
        }
    }
    if n["type"] == "legendary" {
        let pkm = g.world.players[player].atlas.legendaries.get(legendary_index(node_id)).cloned().unwrap_or_default();
        if !pkm.is_empty() {
            let names: Vec<Pkm> = match Pkm::parse(&pkm) {
                Some(p) => vec![p],
                None => game_data().pkm_duos.get(&pkm).into_iter().flatten().filter_map(|s| Pkm::parse(s)).collect(),
            };
            let obtained: Vec<_> = names.into_iter().map(|p| create_pokemon_from_name(g, p, Custom::Player(player))).collect();
            room::give_pokemons(g, &obtained, player);
        }
    }
}

// port of atlas.ts:AtlasNodeEffects[nodeId]
fn atlas_node_effect(g: &mut Game, player: Seat, node_id: &str) {
    match node_id {
        "kecleon" => give_item_choice(g, player, &SYNERGY_STONES),
        "chansey" => {
            for pid in g.world.players[player].board.keys() {
                let p = &mut g.world[pid];
                if p.rarity == Rarity::HATCH {
                    p.add_max_hp(50.0);
                    p.add_attack(5.0);
                    p.add_ability_power(30.0);
                }
            }
        }
        "electivire" => give_item_choice(g, player, &DUBIOUS_GADGETS),
        "xatu" => {
            let reward = get_treasure_box_reward(g);
            open_treasure_chest(g, player, &reward);
        }
        "kangaskhan" => give_item_choice(g, player, &CRAFTABLE_ITEMS_NO_SCARVES),
        "duskull" => {
            let gained = (g.world.players[player].total_interests_earned / 5.0).floor();
            model::add_money(g, player, gained, true);
        }
        "meowth" => model::add_money(g, player, 10.0, true),
        "wobbuffet" => g.world.players[player].items.extend([Item::RECYCLE_TICKET, Item::RECYCLE_TICKET]),
        "spinda" => {
            let available: Vec<String> = tree()["nodes"]
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(id, n)| n["type"] == "encounter" && !g.world.players[player].atlas.has(id))
                .map(|(id, _)| id.clone())
                .collect();
            if available.is_empty() {
                return;
            }
            if let Some(encounter) = pick_random_in(&mut g.world.rng, &available) {
                g.world.players[player].atlas.add(&encounter);
                activate_atlas_node(g, player, &encounter);
            }
        }
        "regirock" => {
            let life = g.world.players[player].life + 15.0;
            set_player_life(g, player, life);
        }
        "munchlax" => {
            let dishes = pick_n_random_in(&mut g.world.rng, &DISHES, 5);
            let mut out = Vec::with_capacity(dishes.len());
            for dish in dishes {
                out.push(match dish {
                    Item::MUSHROOMS => pick_random_in(&mut g.world.rng, &MUSHROOMS).unwrap_or(dish),
                    Item::SWEETS => pick_random_in(&mut g.world.rng, &SWEETS).unwrap_or(dish),
                    Item::BERRIES => pick_random_in(&mut g.world.rng, &BERRIES).unwrap_or(dish),
                    _ => dish,
                });
            }
            g.world.players[player].items.extend(out);
        }
        "sableye" => give_item_choice(g, player, &SYNERGY_GEMS),
        "celebi" => {
            let p = &g.world.players[player];
            let stage = g.state.stage_level;
            let prev = if stage >= 1.0 { p.life_by_stage.get((stage - 1.0) as usize).copied().flatten() } else { None };
            let life = prev.or_else(|| p.life_by_stage.first().copied().flatten()).unwrap_or(100.0);
            set_player_life(g, player, life);
        }
        "makuhita" => g.world.players[player].items.push(Item::SILVER_DOJO_TICKET),
        "croagunk" => g.world.players[player].items.extend([Item::EXCHANGE_TICKET, Item::EXCHANGE_TICKET]),
        "cinccino" => give_item_choice(g, player, &SCARVES),
        "chimecho" => g.world.players[player].items.push(Item::SOOTHE_BELL),
        "kingambit" => {
            let max_hp = (0..g.seats()).map(|s| g.world.players[s].life).fold(f64::NEG_INFINITY, crate::js::max);
            let mut gained = 5.0;
            if g.world.players[player].life == max_hp {
                gained = 15.0;
                g.world.players[player].items.push(Item::LEADERS_CREST);
            }
            model::add_money(g, player, gained, true);
        }
        "lapras" => g.world.players[player].items.push(Item::LAPRAS_PASSPORT),
        "grovyle" => {
            let stage = g.state.stage_level + if g.world.players[player].life <= 20.0 { 1.0 } else { 2.0 };
            g.world.players[player].atlas.grovyle_reward_stage = Some(stage);
        }
        "spoink" => {
            let free = (g.state.players[player].game_stats.reroll_count / SPOINK_REROLLS_PER_EMERA).floor();
            g.world.players[player].atlas.emera += free;
        }
        "dusknoir" => {
            g.world.players[player].atlas.unlocked_nodes =
                vec!["root".into(), "condition_dusknoir".into(), "dusknoir".into()];
        }
        "omanyte" => {
            let ditto = create_pokemon_from_name(g, Pkm::DITTO, Custom::Player(player));
            room::give_pokemons(g, &[ditto], player);
            give_item_choice(g, player, &FOSSIL_STONES);
        }
        "wigglytuff" => {
            g.world.players[player].items.push(Item::MISSION_ORDER_BLACK);
            if room::get_number_of_players_alive(g) <= 2 {
                model::complete_mission_order(g, player, Item::MISSION_ORDER_BLACK);
            }
        }
        "awakening" => {
            g.world.players[player].max_level = 10.0;
            g.state.players[player].experience_manager.max_level = 10.0;
            g.world.players[player].items.push(Item::AWAKENING_EMERA);
            for pid in g.world.players[player].board.keys() {
                let p = &g.world[pid];
                if g.world.players[player].board.has(pid)
                    && matches!(p.rarity, Rarity::COMMON | Rarity::UNCOMMON)
                    && p.has_evolution()
                    && p.evolution_rule == "count"
                    && !crate::game::utils::is_on_bench(g, pid)
                {
                    // EvolutionManager.evolve(pokemon, player, { type: ONE_TIME_EFFECT }): the
                    // pokemon's own (count) handler merges and afterEvolve re-checks
                    manager::evolve(g, pid, player, Default::default());
                }
            }
        }
        // marowak, ampharos, ludicolo, magnezone, azurill, bidoof, loudred: handled elsewhere
        _ => {}
    }
}

// port of town-encounters.ts:getTreasureBoxReward()
pub fn get_treasure_box_reward(g: &mut Game) -> String {
    let rewards = [
        ("gold", 0.2),
        ("mushrooms", 0.1),
        ("sweets", 0.1),
        ("itemComponents", 0.1),
        ("componentsAndTickets", 0.1),
        ("craftableItems", 0.15),
        ("goldBow", 0.05),
    ];
    crate::utils::random::random_weighted(&mut g.world.rng, &rewards, None, 0.0, 1.0, 0.0)
        .unwrap_or("itemComponents")
        .into()
}

// port of items.ts:openTreasureChest(player, room, reward)
pub fn open_treasure_chest(g: &mut Game, player: Seat, reward: &str) {
    let (rewards, icon) = match reward {
        "sweets" => (pick_n_random_in(&mut g.world.rng, &SWEETS, 5), Some(Item::SWEETS)),
        "itemComponents" => (pick_n_random_in(&mut g.world.rng, &ITEM_COMPONENTS, 4), None),
        "componentsAndTickets" => {
            let picked = pick_n_random_in(&mut g.world.rng, &ITEM_COMPONENTS_NO_SCARF, 2);
            let mut list = Vec::with_capacity(4);
            for item in picked {
                list.push(if item == Item::FOSSIL_STONE {
                    pick_random_in(&mut g.world.rng, &FOSSIL_STONES).unwrap_or(item)
                } else {
                    item
                });
            }
            list.extend([Item::RECYCLE_TICKET, Item::EXCHANGE_TICKET]);
            (list, None)
        }
        "craftableItems" => (pick_n_random_in(&mut g.world.rng, &CRAFTABLE_NO_STONES_OR_SCARVES, 2), None),
        "mushrooms" => (vec![Item::TINY_MUSHROOM, Item::BIG_MUSHROOM, Item::BALM_MUSHROOM], Some(Item::MUSHROOMS)),
        "goldBow" => (vec![Item::GOLD_BOW], None),
        _ => (vec![Item::BIG_NUGGET], None),
    };
    let icons = icon.map_or_else(
        || rewards.iter().map(|i| i.as_str()).collect::<Vec<_>>().join(";"),
        |it| it.as_str().to_owned(),
    );
    model::spawn_wandering_pokemon(
        g,
        player,
        model::WandererSpawn {
            pkm: Pkm::XATU,
            shiny: Some(false),
            kind: WandererType::DIALOG,
            behavior: WandererBehavior::SPECTATE,
            data: Some(icons),
            delay: Some(3000.0),
        },
    );
    g.clock.set_timeout(10000.0, move |g| {
        if rewards.first() == Some(&Item::BIG_NUGGET) {
            model::add_money(g, player, 10.0, true);
        } else {
            g.world.players[player].items.extend(rewards);
        }
    });
}
