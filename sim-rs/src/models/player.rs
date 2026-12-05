//! port of the fight-relevant parts of models/colyseus-models/player.ts, plus the lab harness
//! `makePlayer` (engine.ts) and the oracle's `applyPlayerState` / inventory restore (oracle.ts).

use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::data::{data, synergy_thresholds, synergy_tiers};
use crate::effects::HookKind;
use crate::enums::*;
use crate::js::{OrderedMap, OrderedSet};
use crate::models::pokemon::Pid;
use crate::models::pokemon_factory::create_pokemon_from_name;
use crate::models::synergies::compute_synergies_rule;
use crate::utils::is_on_bench;
use crate::utils::random::{chance, pick_n_random_in, pick_random_in, shuffle_array};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;

/// `types.ts:Unit`
#[derive(Clone, Debug, Deserialize)]
pub struct Unit {
    pub id: String,
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub stars: Option<f64>,
    #[serde(default)]
    pub items: Vec<String>,
    pub types: Option<Vec<String>>,
    pub stats: Option<serde_json::Map<String, Value>>,
    pub skill: Option<String>,
    pub passive: Option<String>,
    pub dishes: Option<Vec<String>>,
    pub values: Option<serde_json::Map<String, Value>>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct FlowerPotState {
    pub name: String,
    pub stars: f64,
    pub hp: f64,
    #[serde(rename = "maxHP")]
    pub max_hp: f64,
    pub atk: f64,
    pub def: f64,
    #[serde(rename = "speDef")]
    pub spe_def: f64,
    pub ap: f64,
    #[serde(default)]
    pub items: Vec<String>,
}

/// oracle.ts `PlayerState`
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerState {
    pub life: Option<f64>,
    pub money: Option<f64>,
    pub streak: Option<f64>,
    pub max_interest: Option<f64>,
    pub map: Option<String>,
    pub ground_holes: Option<Vec<f64>>,
    pub berry_trees_stages: Option<Vec<f64>>,
    pub buried_items: Option<Vec<Option<String>>>,
    pub weather_rocks: Option<Vec<String>>,
    pub tms: Option<Vec<String>>,
    pub scarves_items: Option<Vec<String>>,
    pub regional_pokemons: Option<Vec<String>>,
    pub pokemons_played: Option<Vec<String>>,
    pub titles: Option<Vec<String>>,
    pub flower_pots: Option<Vec<FlowerPotState>>,
    pub is_bot: Option<bool>,
    pub shop_free_rolls: Option<f64>,
    pub team: Option<f64>,
    /// v7 `player.atlasManager.unlockedNodes`
    pub atlas_unlocked_nodes: Option<Vec<String>>,
}

/// `types.ts:Side` (+ the oracle's optional playerState)
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Side {
    pub name: String,
    pub elo: Option<f64>,
    #[serde(default)]
    pub units: Vec<Unit>,
    #[serde(default)]
    pub items: Vec<String>,
    pub bonuses: Option<Vec<(String, f64)>>,
    pub light_x: Option<f64>,
    pub light_y: Option<f64>,
    pub level: Option<f64>,
    pub fairy_wands: Option<Vec<String>>,
    pub player_state: Option<PlayerState>,
}

pub struct Player {
    pub id: String,
    pub name: String,
    pub simulation_id: String,
    pub team: f64,
    /// `player.board` (MapSchema keyed by model id) — insertion ordered
    pub board: OrderedMap<Pid, ()>,
    pub synergies: OrderedMap<Synergy, f64>,
    pub effects: OrderedSet<EffectEnum>,
    pub items: Vec<Item>,
    pub fairy_wands: Vec<Item>,
    pub fairy_wands_options: Vec<Vec<Item>>,
    pub artificial_items: Vec<Item>,
    pub berry_trees_type: Vec<Item>,
    pub buried_items: Vec<Option<Item>>,
    pub tms: Vec<Item>,
    pub flower_pots_spawn_order: Vec<FlowerPot>,
    pub flower_pots: Vec<Pid>,
    pub weather_rocks: Vec<Item>,
    pub scarves_items: Vec<Item>,
    pub ground_holes: Vec<f64>,
    pub berry_trees_stages: Vec<f64>,
    pub regional_pokemons: Vec<Pkm>,
    pub pokemons_played: Vec<String>,
    pub titles: Vec<String>,
    pub bonus_synergies: Vec<(Synergy, f64)>,
    pub light_x: i32,
    pub light_y: i32,
    pub level: f64,
    pub money: f64,
    pub life: f64,
    pub streak: f64,
    pub max_interest: f64,
    pub map: String,
    pub is_bot: bool,
    pub shop_free_rolls: f64,
    pub elo: f64,
    pub total_money_earned: f64,
    /// pending `PlayerChoice { type: "wand" }` entries
    pub wand_choices: usize,
    pub special_game_rule: Option<SpecialGameRule>,
    /// `player.randomEggsGiven`
    pub random_eggs_given: Vec<Pkm>,
    /// `player.cellBattery`
    pub cell_battery: f64,
    /// `player.experienceManager.experience`
    pub experience: f64,
    /// `player.gameStats.totalPlayerDamageDealt`
    pub total_player_damage_dealt: f64,
    /// `player.history` (addBattleResult)
    pub history: Vec<HistoryItem>,
    pub opponent_id: String,
    pub opponent_name: String,
    pub opponent_avatar: String,
    /// `player.doubleUpPartnerId` ("" = none)
    pub double_up_partner_id: String,
    /// ids of the pending `PlayerChoice { type: "wand" }` objects created by updateFairyWands,
    /// in creation order (`wand_choices == pending_wand_choice_ids.len()`)
    pub pending_wand_choice_ids: Vec<String>,
    /// ids of wand choices cancelled by updateFairyWands, in cancellation order
    pub cancelled_wand_choice_ids: Vec<String>,
    /// `player.atlasManager` (atlas-manager.ts)
    pub atlas: AtlasManager,
    /// `player.experienceManager.maxLevel`
    pub max_level: f64,
    /// `player.extraScarves`
    pub extra_scarves: f64,
    /// `player.lifeByStage` (sparse JS array: `None` = hole)
    pub life_by_stage: Vec<Option<f64>>,
    /// `player.pendingPokemonsToGive`
    pub pending_pokemons_to_give: Vec<Pid>,
    /// `player.gameStats.totalInterestsEarned`
    pub total_interests_earned: f64,
    /// the `pokemon` of every `player.pokemonsTrainingInDojo` entry, in order (kept in sync by the game)
    pub dojo_pokemons: Vec<Pid>,
    /// updateChefsHats steps that need the room's `pokemon.cook` (drained by the game layer)
    pub chef_events: Vec<ChefEvent>,
}

/// Parts of player.ts:updateChefsHats that read `pokemon.cook`, which lives in the game layer.
#[derive(Clone, Debug)]
pub enum ChefEvent {
    /// `unequipItem(chef, Item.CHEF_HAT, this)` + the dish removal loop that follows it
    HatUnequipped(Pid),
    /// "hats have been updated, now update dishes made by chefs if needed"
    DishesTier { previous: usize, new: usize, holders: Vec<Pid> },
}

/// port of models/colyseus-models/atlas-manager.ts (schema fields + grovyleRewardStage)
#[derive(Clone, Debug)]
pub struct AtlasManager {
    pub emera: f64,
    /// `unlockedNodes` SetSchema<AtlasNodeId>, insertion order
    pub unlocked_nodes: Vec<String>,
    /// `legendaries` ArraySchema<PkmProposition | "">
    pub legendaries: Vec<String>,
    pub symbols: Vec<Synergy>,
    pub grovyle_reward_stage: Option<f64>,
}

impl Default for AtlasManager {
    fn default() -> Self {
        AtlasManager {
            emera: 0.0,
            unlocked_nodes: vec!["root".to_string()],
            legendaries: vec![String::new(); NB_LEGENDARY_PROPOSITIONS],
            symbols: vec![],
            grovyle_reward_stage: None,
        }
    }
}

/// config/game/pokemons.ts:NB_LEGENDARY_PROPOSITIONS
pub const NB_LEGENDARY_PROPOSITIONS: usize = 6;

impl AtlasManager {
    /// `unlockedNodes.has(node)`
    pub fn has(&self, node: &str) -> bool {
        self.unlocked_nodes.iter().any(|n| n == node)
    }
    /// `unlockedNodes.add(node)`
    pub fn add(&mut self, node: &str) {
        if !self.has(node) {
            self.unlocked_nodes.push(node.to_string());
        }
    }
}

/// models/colyseus-models/history-item.ts
#[derive(Clone, Debug)]
pub struct HistoryItem {
    pub id: String,
    pub name: String,
    /// BattleResult: "WIN" | "DEFEAT" | "DRAW"
    pub result: String,
    pub avatar: String,
    pub weather: Weather,
}

impl Player {
    // port of player.ts:constructor (field initializers + body) — replays every Math.random draw
    pub fn new(sim: &mut Simulation, id: &str, name: &str, elo: f64) -> usize {
        let rng = &mut sim.rng;
        let berry_trees_type = pick_n_random_in(rng, &NON_SPECIAL_BERRIES, 3);
        let artificial_items = pick_n_random_in(rng, &ARTIFICIAL_ITEMS, 3);
        let wands = &data().fairy_wands_by_synergy_level;
        let fairy_wands_options = (0..4).map(|i| pick_n_random_in(rng, &wands[i], 3)).collect();
        // initBuriedItems
        let mut buried: Vec<Option<Item>> = vec![None; 24];
        for slot in buried.iter_mut().take(3) {
            *slot = pick_random_in(rng, &SYNERGY_GEMS_BURIED);
        }
        for slot in buried.iter_mut().take(7).skip(3) {
            let mut trash = pick_random_in(rng, &BURIED_TRASH);
            if trash == Some(Item::FOSSIL_STONE) { trash = pick_random_in(rng, &FOSSIL_STONES); }
            *slot = trash;
        }
        buried[7] = if chance(rng, 0.5, None, 1.0) { pick_random_in(rng, &TOOLS_BURIED) } else { pick_random_in(rng, &[Item::TREASURE_BOX, Item::BIG_NUGGET]) };
        shuffle_array(rng, &mut buried);
        let tms = vec![pick_random_in(rng, &T_MS_BRONZE).unwrap(), pick_random_in(rng, &T_MS_SILVER).unwrap(), pick_random_in(rng, &T_MS_GOLD).unwrap()];
        let mut flower_pots_spawn_order = FLOWER_POTS.to_vec();
        shuffle_array(rng, &mut flower_pots_spawn_order);
        let player = Player::fields(id, name, elo, fairy_wands_options, artificial_items, berry_trees_type, buried, tms, flower_pots_spawn_order);
        Player::new_finish(sim, player)
    }

    /// The PvE pseudo player `{ id: "pve", board }` (simulation.ts redPlayer for PvE rounds):
    /// a plain board holder, built without the Player constructor's RNG draws or flower pots.
    /// Not registered as `sim.red_player` by `construct` (only its board is read).
    pub fn pseudo(sim: &mut Simulation, id: &str, board: &[Pid]) -> usize {
        let mut p = Player::fields(id, id, 0.0, vec![vec![]; 4], vec![], vec![], vec![None; 24], vec![], vec![]);
        for pid in board {
            p.board.set(*pid, ());
        }
        sim.players.push(p);
        sim.players.len() - 1
    }

    #[allow(clippy::too_many_arguments)]
    fn fields(
        id: &str,
        name: &str,
        elo: f64,
        fairy_wands_options: Vec<Vec<Item>>,
        artificial_items: Vec<Item>,
        berry_trees_type: Vec<Item>,
        buried: Vec<Option<Item>>,
        tms: Vec<Item>,
        flower_pots_spawn_order: Vec<FlowerPot>,
    ) -> Player {
        let mut synergies = OrderedMap::new();
        for s in Synergy::ALL {
            synergies.set(s, 0.0);
        }
        Player {
            id: id.to_string(),
            name: name.to_string(),
            simulation_id: String::new(),
            team: 0.0,
            board: OrderedMap::new(),
            synergies,
            effects: OrderedSet::new(),
            items: vec![],
            fairy_wands: vec![],
            fairy_wands_options,
            artificial_items,
            berry_trees_type,
            buried_items: buried,
            tms,
            flower_pots_spawn_order,
            flower_pots: vec![],
            weather_rocks: vec![],
            scarves_items: vec![],
            ground_holes: vec![0.0; 48],
            berry_trees_stages: vec![1.0, 1.0, 1.0],
            regional_pokemons: vec![],
            pokemons_played: vec![],
            titles: vec![],
            bonus_synergies: vec![],
            light_x: 3,
            light_y: 2,
            level: 1.0,
            money: 5.0,
            life: 100.0,
            streak: 0.0,
            max_interest: 5.0,
            map: "town".to_string(),
            is_bot: false,
            shop_free_rolls: 0.0,
            elo,
            total_money_earned: 0.0,
            wand_choices: 0,
            special_game_rule: None,
            random_eggs_given: vec![],
            cell_battery: 0.0,
            experience: 0.0,
            total_player_damage_dealt: 0.0,
            history: vec![],
            opponent_id: String::new(),
            opponent_name: String::new(),
            opponent_avatar: String::new(),
            double_up_partner_id: String::new(),
            pending_wand_choice_ids: vec![],
            cancelled_wand_choice_ids: vec![],
            atlas: AtlasManager::default(),
            max_level: 9.0,
            extra_scarves: 0.0,
            life_by_stage: vec![],
            pending_pokemons_to_give: vec![],
            total_interests_earned: 0.0,
            dojo_pokemons: vec![],
            chef_events: vec![],
        }
    }

    fn new_finish(sim: &mut Simulation, player: Player) -> usize {
        sim.players.push(player);
        let idx = sim.players.len() - 1;
        // initFlowerPots
        for pkm in [Pkm::HOPPIP, Pkm::BELLSPROUT, Pkm::CHIKORITA, Pkm::ODDISH, Pkm::BELLOSSOM] {
            let pid = create_pokemon_from_name(sim, pkm);
            sim.players[idx].flower_pots.push(pid);
        }
        let rule = sim.room.special_game_rule;
        sim.players[idx].special_game_rule = rule;
        // updateRegionalPool(state, true): map is "town" at construction -> no-op
        if rule == Some(SpecialGameRule::DITTO_PARTY) {
            for _ in 0..5 {
                let ditto = create_pokemon_from_name(sim, Pkm::DITTO);
                let x = (0..8).find(|x| get_pokemon_at(sim, idx, *x, 0).is_none()).unwrap_or(0);
                sim.pokemons[ditto.0 as usize].position_x = x;
                sim.pokemons[ditto.0 as usize].position_y = 0;
                sim.players[idx].board.set(ditto, ());
                on_acquired(sim, idx, ditto);
            }
        }
        if rule == Some(SpecialGameRule::SLAMINGO) {
            for _ in 0..4 {
                let it = pick_random_in(&mut sim.rng, &ITEM_COMPONENTS_NO_FOSSIL_OR_SCARF).unwrap();
                sim.players[idx].items.push(it);
            }
        }
        idx
    }

    // port of synergies.ts:countActiveSynergies
    pub fn count_active_synergies(&self) -> f64 {
        let mut n = 0.0;
        for (s, v) in self.synergies.entries() {
            if v >= synergy_thresholds(s)[0] {
                n += 1.0;
            }
        }
        n
    }

    // port of synergies.ts:hasSynergyActive
    /// `player.atlasManager.unlockedNodes.has(node)`
    pub fn atlas_has_node(&self, node: &str) -> bool {
        self.atlas.has(node)
    }

    pub fn has_synergy_active(&self, t: Synergy) -> bool {
        self.synergies.get(t).unwrap_or(0.0) >= synergy_thresholds(t)[0]
    }

    /// `player.synergies.get(type) ?? 0`
    pub fn synergy(&self, t: Synergy) -> f64 {
        self.synergies.get(t).unwrap_or(0.0)
    }
}

// port of player.ts:getPokemonAt
pub fn get_pokemon_at(sim: &Simulation, player: usize, x: i32, y: i32) -> Option<Pid> {
    sim.players[player].board.keys().into_iter().find(|p| sim.pokemons[p.0 as usize].position_x == x && sim.pokemons[p.0 as usize].position_y == y)
}

// port of player.ts:addMoney
pub fn add_money(sim: &mut Simulation, player: usize, value: f64, count_total_earned: bool, origin: Option<Eid>) {
    if let Some(o) = origin {
        if o.is_ghost_opponent(sim) {
            return; // do not count money earned by pokemons from a ghost player
        }
    }
    let p = &mut sim.players[player];
    p.money += value;
    if count_total_earned && value > 0.0 {
        p.total_money_earned += value;
    }
    let mut i = 0;
    while i < sim.players[player].board.slot_count() {
        if let Some((pid, _)) = sim.players[player].board.slot(i) {
            if sim.pokemons[pid.0 as usize].evolution_rule == "money" {
                let money = sim.players[player].money;
                try_evolve(sim, player, pid, Some(money));
            }
        }
        i += 1;
    }
    if sim.players[player].total_money_earned >= 200.0 && sim.players[player].items.contains(&Item::MISSION_ORDER_GOLD) {
        complete_mission_order(sim, player, Item::MISSION_ORDER_GOLD);
    }
}

fn parse_item(s: &str) -> Option<Item> {
    Item::parse(s)
}

// port of engine.ts:makePlayer, followed by oracle.ts applyPlayerState + inventory restore
pub fn make_player(sim: &mut Simulation, side: &Side, id: &str) -> usize {
    let idx = make_planning_player(sim, side, id);
    // The combat oracle restores the captured inventory after updateSynergies.
    sim.players[idx].items = side.items.iter().filter_map(|s| parse_item(s)).collect();
    idx
}
pub(crate) fn make_planning_player(sim: &mut Simulation, side: &Side, id: &str) -> usize {
    let idx = Player::new(sim, id, &side.name, side.elo.unwrap_or(0.0));
    {
        let p = &mut sim.players[idx];
        p.light_x = side.light_x.unwrap_or(3.0) as i32;
        p.light_y = side.light_y.unwrap_or(2.0) as i32;
        p.simulation_id = "practice".to_string();
        if let Some(l) = side.level {
            if l != 0.0 {
                p.level = l;
            }
        }
        p.items.extend(side.items.iter().filter_map(|s| parse_item(s)));
    }
    let wands: Vec<Item> = match &side.fairy_wands {
        Some(w) if !w.is_empty() => w.iter().filter_map(|s| parse_item(s)).collect(),
        _ => {
            let tiers = &data().fairy_wands_by_synergy_level;
            tiers.iter().map(|tier| pick_random_in(&mut sim.rng, tier).unwrap()).collect()
        }
    };
    sim.players[idx].fairy_wands.extend(wands);
    sim.players[idx].bonus_synergies = side.bonuses.clone().unwrap_or_default().into_iter().filter_map(|(s, v)| Synergy::parse(&s).map(|s| (s, v))).collect();

    for unit in &side.units {
        let Some(name) = Pkm::parse(&unit.name) else { continue };
        if unit.x < 0.0 || unit.x > 7.0 || unit.y < 0.0 || unit.y > 3.0 {
            continue;
        }
        let pid = create_pokemon_from_name(sim, name);
        let p = &mut sim.pokemons[pid.0 as usize];
        p.id = format!("{}/{}", id, unit.id);
        p.position_x = unit.x as i32;
        p.position_y = unit.y as i32;
        if let Some(stats) = &unit.stats {
            for (k, v) in stats {
                let v = v.as_f64().unwrap_or(f64::NAN);
                match k.as_str() {
                    "hp" => p.hp = v,
                    "maxHP" => p.max_hp = v,
                    "atk" => p.atk = v,
                    "def" => p.def = v,
                    "speDef" => p.spe_def = v,
                    "speed" => p.speed = v,
                    "ap" => p.ap = v,
                    "luck" => p.luck = v,
                    "range" => p.range = v,
                    "maxPP" => p.max_pp = v,
                    "critChance" => p.crit_chance = v,
                    "critPower" => p.crit_power = v,
                    "shield" => p.shield = v,
                    "pp" => p.pp = v,
                    "dodge" => p.dodge = v,
                    "stars" => p.stars = v,
                    _ => {}
                }
            }
        }
        if let Some(values) = &unit.values {
            for (k, v) in values {
                match k.as_str() {
                    "shiny" => p.shiny = v.as_bool().unwrap_or(false),
                    "emotion" => p.emotion = v.as_str().unwrap_or("Normal").to_string(),
                    "tm" => p.tm = v.as_str().and_then(Ability::parse).unwrap_or(Ability::DEFAULT),
                    "stacks" => p.stacks = v.as_f64().unwrap_or(0.0),
                    "stacksRequired" => p.stacks_required = v.as_f64().unwrap_or(0.0),
                    "additional" => p.additional = v.as_bool().unwrap_or(false),
                    "action" => p.action = v.as_str().unwrap_or("").to_string(),
                    "supercharged" => p.supercharged = v.as_bool().unwrap_or(false),
                    _ => {}
                }
            }
        }
        if let Some(s) = unit.stars {
            p.stars = s;
        }
        if let Some(skill) = unit.skill.as_deref().and_then(Ability::parse) {
            p.skill = skill;
        }
        if let Some(passive) = unit.passive.as_deref().and_then(Passive::parse) {
            p.passive = passive;
        }
        if let Some(types) = &unit.types {
            if !types.is_empty() {
                p.types.clear();
                for t in types {
                    if let Some(t) = Synergy::parse(t) {
                        p.types.add(t);
                    }
                }
            }
        }
        for item in unit.items.iter().filter_map(|s| parse_item(s)) {
            if T_MS.contains(&item) {
                if let Some(ability) = ability_per_tm(item) {
                    if p.types.has(Synergy::HUMAN) {
                        p.tm = ability;
                        p.skill = ability;
                        p.max_pp = 100.0;
                    }
                }
            } else {
                p.items.add(item);
            }
        }
        for dish in unit.dishes.iter().flatten().filter_map(|s| parse_item(s)) {
            p.dishes.add(dish);
        }
        board_set(sim, idx, pid);
    }
    update_synergies(sim, idx);

    if let Some(state) = &side.player_state {
        apply_player_state(sim, idx, state);
    }
    idx
}

/// `player.board.set(p.id, p)` — same key replaces in place (Map semantics)
fn board_set(sim: &mut Simulation, player: usize, pid: Pid) {
    let id = sim.pokemons[pid.0 as usize].id.clone();
    let existing = sim.players[player].board.keys().into_iter().position(|q| sim.pokemons[q.0 as usize].id == id);
    if let Some(pos) = existing {
        // replace value at the same position: rebuild preserving order
        let keys = sim.players[player].board.keys();
        let mut m = OrderedMap::new();
        for (i, k) in keys.into_iter().enumerate() {
            m.set(if i == pos { pid } else { k }, ());
        }
        sim.players[player].board = m;
    } else {
        sim.players[player].board.set(pid, ());
    }
}

// port of oracle.ts:applyPlayerState
fn apply_player_state(sim: &mut Simulation, idx: usize, s: &PlayerState) {
    let p = &mut sim.players[idx];
    if let Some(v) = s.life {
        p.life = v;
    }
    if let Some(v) = s.money {
        p.money = v;
    }
    if let Some(v) = s.streak {
        p.streak = v;
    }
    if let Some(v) = s.max_interest {
        p.max_interest = v;
    }
    if let Some(v) = &s.map {
        p.map = v.clone();
    }
    if let Some(v) = s.is_bot {
        p.is_bot = v;
    }
    if let Some(v) = s.shop_free_rolls {
        p.shop_free_rolls = v;
    }
    if let Some(v) = s.team {
        p.team = v;
    }
    if let Some(v) = &s.atlas_unlocked_nodes {
        p.atlas.unlocked_nodes = v.clone();
    }
    if let Some(v) = &s.ground_holes {
        p.ground_holes = v.clone();
    }
    if let Some(v) = &s.berry_trees_stages {
        p.berry_trees_stages = v.clone();
    }
    if let Some(v) = &s.buried_items {
        p.buried_items = v.iter().map(|x| x.as_deref().and_then(Item::parse)).collect();
    }
    if let Some(v) = &s.weather_rocks {
        p.weather_rocks = v.iter().filter_map(|x| Item::parse(x)).collect();
    }
    if let Some(v) = &s.tms {
        p.tms = v.iter().filter_map(|x| Item::parse(x)).collect();
    }
    if let Some(v) = &s.scarves_items {
        p.scarves_items = v.iter().filter_map(|x| Item::parse(x)).collect();
    }
    if let Some(v) = &s.regional_pokemons {
        p.regional_pokemons = v.iter().filter_map(|x| Pkm::parse(x)).collect();
    }
    if let Some(v) = &s.pokemons_played {
        p.pokemons_played = v.clone();
    }
    if let Some(v) = &s.titles {
        p.titles = v.clone();
    }
    if let Some(pots) = &s.flower_pots {
        let mut out = vec![];
        for f in pots {
            let pid = create_pokemon_from_name(sim, Pkm::parse(&f.name).unwrap_or(Pkm::DEFAULT));
            let q = &mut sim.pokemons[pid.0 as usize];
            q.stars = f.stars;
            q.hp = f.hp;
            q.max_hp = f.max_hp;
            q.atk = f.atk;
            q.def = f.def;
            q.spe_def = f.spe_def;
            q.ap = f.ap;
            for it in f.items.iter().filter_map(|x| Item::parse(x)) {
                q.items.add(it);
            }
            out.push(pid);
        }
        sim.players[idx].flower_pots = out;
    }
}

// port of player.ts:updateSynergies
pub fn update_synergies(sim: &mut Simulation, player: usize) {
    let pokemons = sim.players[player].board.keys();
    let previous: HashMap<Synergy, f64> = sim.players[player].synergies.entries().into_iter().collect();
    let bonus = sim.players[player].bonus_synergies.clone();
    let rule = sim.players[player].special_game_rule;
    let mut updated = compute_synergies_rule(sim, &pokemons, &bonus, rule);
    let prev_vec: Vec<(Synergy, f64)> = sim.players[player].synergies.entries();

    let normal = update_scarves(sim, player, &prev_vec, &updated.entries());
    let artif = update_artificial_items(sim, player, &prev_vec, &updated.entries());
    let mut needs = normal || artif;
    let mut i = 0;
    while needs && i < 10 {
        let before = updated.entries();
        let pokemons = sim.players[player].board.keys();
        updated = compute_synergies_rule(sim, &pokemons, &bonus, rule);
        let n2 = update_scarves(sim, player, &before, &updated.entries());
        let a2 = update_artificial_items(sim, player, &before, &updated.entries());
        needs = n2 || a2;
        i += 1;
    }

    let min_light = synergy_thresholds(Synergy::LIGHT)[0];
    let prev_light = previous.get(&Synergy::LIGHT).copied().unwrap_or(0.0);
    let new_light = updated.get(Synergy::LIGHT).unwrap_or(0.0);
    let light_gained = prev_light < min_light && new_light >= min_light;
    let light_lost = prev_light >= min_light && new_light < min_light;

    for (s, v) in updated.entries() {
        sim.players[player].synergies.set(s, v);
    }
    if light_gained || light_lost {
        on_light_change(sim, player, light_gained);
    }
    let changed = |s: Synergy| previous.get(&s).copied() != updated.get(s);
    if changed(Synergy::WATER) {
        update_fishing_rods(sim, player);
    }
    if changed(Synergy::ROCK) {
        update_weather_rocks(sim, player);
    }
    if changed(Synergy::HUMAN) {
        update_tms(sim, player, &previous);
    }
    if changed(Synergy::GOURMET) {
        let prev_gourmet = synergy_tier(previous.get(&Synergy::GOURMET).copied().unwrap_or(0.0), Synergy::GOURMET);
        update_chefs_hats(sim, player, prev_gourmet);
    }
    if changed(Synergy::BUG) {
        update_bug_nest(sim, player);
    }
    if changed(Synergy::FAIRY) {
        update_fairy_wands(sim, player);
    }
    update_effects(sim, player);
    let pl = &sim.players[player];
    if pl.items.contains(&Item::MISSION_ORDER_GREEN) && pl.count_active_synergies() >= 8.0 {
        complete_mission_order(sim, player, Item::MISSION_ORDER_GREEN);
    }
    let nb3 = sim.players[player].board.keys().into_iter().filter(|p| sim.pokemons[p.0 as usize].stars >= 3.0).count();
    if sim.players[player].items.contains(&Item::MISSION_ORDER_PINK) && nb3 >= 4 {
        complete_mission_order(sim, player, Item::MISSION_ORDER_PINK);
    }
}

fn tier_of(list: &[(Synergy, f64)], t: Synergy) -> usize {
    let v = list.iter().find(|(s, _)| *s == t).map(|(_, v)| *v).unwrap_or(0.0);
    synergy_tier(v, t)
}

fn remove_in_array(v: &mut Vec<Item>, item: Item) {
    if let Some(i) = v.iter().position(|x| *x == item) {
        v.remove(i);
    }
}

// shared by updateScarves/updateArtificialItems: first a held item, else the inventory
fn remove_held_or_inventory(sim: &mut Simulation, player: usize, item: Item, needs: &mut bool) {
    for pid in sim.players[player].board.keys() {
        if sim.pokemons[pid.0 as usize].items.has(item) {
            remove_item_board(sim, player, pid, item);
            if synergy_given_by_item(item).is_some() && !is_on_bench(&sim.pokemons[pid.0 as usize]) {
                *needs = true;
            }
            return;
        }
    }
    remove_in_array(&mut sim.players[player].items, item);
}

// port of player.ts:updateArtificialItems
fn update_artificial_items(sim: &mut Simulation, player: usize, prev: &[(Synergy, f64)], upd: &[(Synergy, f64)]) -> bool {
    let mut needs = false;
    let p = tier_of(prev, Synergy::ARTIFICIAL);
    let n = tier_of(upd, Synergy::ARTIFICIAL);
    let art = sim.players[player].artificial_items.clone();
    if n > p {
        for it in art.iter().skip(p).take(n - p) {
            sim.players[player].items.push(*it);
        }
    } else if n < p {
        for it in art.iter().skip(n).take(p - n) {
            remove_held_or_inventory(sim, player, *it, &mut needs);
        }
    }
    needs
}

// port of player.ts:getScarvesItemsWithNbScarves
fn scarves_with_nb(sim: &Simulation, player: usize, n: i64) -> Vec<Item> {
    let mut n = n + sim.players[player].extra_scarves as i64;
    let mut i = 0;
    let mut out = vec![];
    while n > 0 {
        let scarf = sim.players[player].scarves_items.get(i).copied().unwrap_or(Item::SILK_SCARF);
        n -= 1;
        if n >= 0 {
            out.push(scarf);
            i += 1;
        }
    }
    out
}

// port of player.ts:updateScarves
fn update_scarves(sim: &mut Simulation, player: usize, prev: &[(Synergy, f64)], upd: &[(Synergy, f64)]) -> bool {
    let mut needs = false;
    let prev_scarves = scarves_with_nb(sim, player, tier_of(prev, Synergy::NORMAL) as i64);
    let new_scarves = scarves_with_nb(sim, player, tier_of(upd, Synergy::NORMAL) as i64);
    if new_scarves.len() > prev_scarves.len() {
        for it in &new_scarves[prev_scarves.len()..] {
            sim.players[player].items.push(*it);
        }
    } else if new_scarves.len() < prev_scarves.len() {
        let mut lost = prev_scarves.clone();
        for s in &new_scarves {
            remove_in_array(&mut lost, *s);
        }
        for it in lost {
            remove_held_or_inventory(sim, player, it, &mut needs);
        }
    }
    needs
}

// port of player.ts:updateWeatherRocks
pub fn update_weather_rocks(sim: &mut Simulation, player: usize) {
    let nb = synergy_tier(sim.players[player].synergy(Synergy::ROCK), Synergy::ROCK);
    sim.players[player].items.retain(|i| !WEATHER_ROCKS.contains(i));
    if nb > 0 {
        let rocks = &sim.players[player].weather_rocks;
        let start = rocks.len().saturating_sub(nb);
        let collected: Vec<Item> = rocks[start..].to_vec();
        sim.players[player].items.extend(collected);
    }
}

// port of player.ts:updateTms
fn update_tms(sim: &mut Simulation, player: usize, previous: &HashMap<Synergy, f64>) {
    let p = synergy_tier(previous.get(&Synergy::HUMAN).copied().unwrap_or(0.0), Synergy::HUMAN);
    let n = synergy_tier(sim.players[player].synergy(Synergy::HUMAN), Synergy::HUMAN);
    let tms = sim.players[player].tms.clone();
    if p < n {
        sim.players[player].items.extend(tms.iter().skip(p).take(n - p).copied());
    } else if n < p {
        for tm in tms.iter().skip(n).take(p - n) {
            remove_in_array(&mut sim.players[player].items, *tm);
            let ability = ability_per_tm(*tm);
            let mut candidates = sim.players[player].board.keys();
            candidates.extend(sim.players[player].dojo_pokemons.iter().copied());
            let holder = candidates.into_iter().find(|q| Some(sim.pokemons[q.0 as usize].tm) == ability);
            if let Some(h) = holder {
                let q = &mut sim.pokemons[h.0 as usize];
                q.tm = Ability::DEFAULT;
                q.skill = q.base_skill;
                q.max_pp = q.base_max_pp;
            }
        }
    }
}

// port of player.ts:updateFishingRods
fn update_fishing_rods(sim: &mut Simulation, player: usize) {
    let lvl = synergy_tier(sim.players[player].synergy(Synergy::WATER), Synergy::WATER);
    let items = &mut sim.players[player].items;
    for (rod, l) in [(Item::OLD_ROD, 1), (Item::GOOD_ROD, 2), (Item::SUPER_ROD, 3)] {
        if items.contains(&rod) && lvl != l {
            remove_in_array(items, rod);
        }
    }
    for (rod, l) in [(Item::OLD_ROD, 1), (Item::GOOD_ROD, 2), (Item::SUPER_ROD, 3)] {
        if !items.contains(&rod) && lvl == l {
            items.push(rod);
        }
    }
}

// port of player.ts:updateFairyWands
pub(crate) fn update_fairy_wands(sim: &mut Simulation, player: usize) {
    let lvl = synergy_tier(sim.players[player].synergy(Synergy::FAIRY), Synergy::FAIRY);
    let new_nb = [0usize, 1, 2, 3, 4].get(lvl).copied().unwrap_or(0);
    let current = sim.players[player].items.iter().filter(|i| WANDS.contains(i)).count();
    let pending = sim.players[player].wand_choices;
    let wands_len = sim.players[player].fairy_wands.len();
    if current < new_nb && current < wands_len {
        let gained: Vec<Item> = sim.players[player].fairy_wands.iter().skip(current).take(new_nb.saturating_sub(current)).copied().collect();
        sim.players[player].items.extend(gained);
    }
    if wands_len + pending < new_nb {
        for i in wands_len + pending..new_nb {
            if i < data().fairy_wands_by_synergy_level.len() {
                let id = sim.next_uuid(); // new PlayerChoice({ type: "wand", items: fairyWandsOptions[i] })
                sim.players[player].pending_wand_choice_ids.push(id);
                sim.players[player].wand_choices += 1;
            }
        }
    }
    if pending > 0 && new_nb < current + pending {
        // pendingChoices.slice(-nbChoicesToCancel): the last ones of the snapshot taken above
        let cancel = (current + pending - new_nb).min(pending);
        let ids = &mut sim.players[player].pending_wand_choice_ids;
        let start = pending - cancel;
        let cancelled: Vec<String> = ids.drain(start..pending).collect();
        sim.players[player].cancelled_wand_choice_ids.extend(cancelled);
        sim.players[player].wand_choices -= cancel;
    }
    if new_nb < current {
        let lost: Vec<Item> = sim.players[player].fairy_wands.iter().skip(new_nb).take(current - new_nb).copied().collect();
        for w in lost {
            remove_in_array(&mut sim.players[player].items, w);
        }
    }
}

// port of pokemon.ts:removeItem(item, player) (board model)
pub fn remove_item_board(sim: &mut Simulation, player: usize, pid: Pid, item: Item) {
    remove_items(sim, pid, &[item]);
    if sim.pokemons[pid.0 as usize].passive == Passive::RKS_SYSTEM {
        if let Some(syn) = synergy_given_by_item(item) {
            let others = sim.pokemons[pid.0 as usize].items.values().into_iter().any(|i| synergy_given_by_item(i) == Some(syn));
            if !others {
                if let Some(memory) = memory_discs_by_synergy(syn) {
                    if !sim.players[player].items.contains(&memory) {
                        sim.players[player].items.push(memory);
                    }
                }
            }
        }
    }
    // onItemRemoved (only PIKACHU_SURFER overrides it)
    if sim.pokemons[pid.0 as usize].name == Pkm::PIKACHU_SURFER && item == Item::SURFBOARD {
        transform_pokemon(sim, player, pid, Pkm::PIKACHU);
    }
}

// port of pokemon.ts:addItem(item, player) -> addItems
pub fn add_item_board(sim: &mut Simulation, player: usize, pid: Pid, item: Item) {
    if !sim.pokemons[pid.0 as usize].can_hold_items {
        return;
    }
    sim.pokemons[pid.0 as usize].items.add(item);
    update_synergies(sim, player);
}

// port of pokemon.ts:applyStat (board model)
pub fn apply_stat_board(sim: &mut Simulation, pid: Pid, stat: Stat, value: f64) {
    let p = &mut sim.pokemons[pid.0 as usize];
    match stat {
        Stat::ATK => p.add_attack(value),
        Stat::DEF => p.add_defense(value),
        Stat::SPE_DEF => p.add_special_defense(value),
        Stat::AP => p.add_ability_power(value),
        Stat::PP => p.add_pp(value),
        Stat::SPEED => p.add_speed(value),
        Stat::CRIT_CHANCE => {
            p.crit_chance += value;
            if p.crit_chance > 100.0 {
                let over = crate::js::round(p.crit_chance - 100.0);
                p.crit_power = crate::js::at_least(0.0, p.crit_power + over / 100.0);
                p.crit_chance = 100.0;
            }
        }
        Stat::CRIT_POWER => p.crit_power = crate::js::at_least(0.0, p.crit_power + value / 100.0),
        Stat::SHIELD => p.shield = crate::js::at_least(0.0, p.shield + value),
        Stat::HP => p.add_max_hp(value),
        Stat::LUCK => p.luck = crate::js::clamp(p.luck + value, -100.0, 100.0),
        _ => {}
    }
}

// port of evolution-handler.ts:carryOverPermanentStats
pub fn carry_over_permanent_stats(sim: &mut Simulation, evolved: Pid, before: &[Pid]) {
    let base = create_pokemon_from_name(sim, sim.pokemons[before[0].0 as usize].name);
    let stats: [(Stat, fn(&crate::models::pokemon::Pokemon) -> f64); 7] = [
        (Stat::HP, |p| p.max_hp),
        (Stat::ATK, |p| p.atk),
        (Stat::DEF, |p| p.def),
        (Stat::SPE_DEF, |p| p.spe_def),
        (Stat::SPEED, |p| p.speed),
        (Stat::AP, |p| p.ap),
        (Stat::LUCK, |p| p.luck),
    ];
    for (stat, get) in stats {
        let b = get(&sim.pokemons[base.0 as usize]);
        let total: f64 = before.iter().map(|p| get(&sim.pokemons[p.0 as usize]) - b).sum();
        apply_stat_board(sim, evolved, stat, total);
    }
}

// port of evolution-handler.ts:carryOverChangedAbilities (TMs and Z-Moves)
pub fn carry_over_changed_abilities(sim: &mut Simulation, evolved: Pid, before: &[Pid], player: usize) {
    let mut existing_tms: Vec<Ability> = before.iter().map(|p| sim.pokemons[p.0 as usize].tm).filter(|t| *t != Ability::DEFAULT).collect();
    let existing_z_moves: Vec<Ability> = before.iter().map(|p| sim.pokemons[p.0 as usize].skill).filter(|s| Z_MOVES.contains(s)).collect();
    if !existing_z_moves.is_empty() {
        let skill = sim.pick_random_in(&existing_z_moves).unwrap_or(Ability::DEFAULT);
        let max_pp = data().config["items"]["ZMOVE_MAX_PP"].as_f64().unwrap_or(f64::NAN);
        let e = &mut sim.pokemons[evolved.0 as usize];
        e.skill = skill;
        e.max_pp = max_pp;
        if !existing_tms.is_empty() {
            sim.pokemons[evolved.0 as usize].tm = Ability::DEFAULT;
            for tm_ability in existing_tms {
                if let Some(tm) = tm_per_ability(tm_ability) {
                    sim.players[player].items.push(tm);
                }
            }
        }
    } else if !existing_tms.is_empty() {
        let tm = sim.pick_random_in(&existing_tms).unwrap_or(Ability::DEFAULT);
        sim.pokemons[evolved.0 as usize].tm = tm;
        if let Some(at) = existing_tms.iter().position(|t| *t == tm) {
            existing_tms.remove(at);
        }
        for t in &existing_tms {
            if let Some(item) = tm_per_ability(*t) {
                sim.players[player].items.push(item);
            }
        }
        let skill = if tm == Ability::SKILL_SWAP {
            before.iter().find(|p| sim.pokemons[p.0 as usize].tm == Ability::SKILL_SWAP).map(|p| sim.pokemons[p.0 as usize].skill).unwrap_or(Ability::SKILL_SWAP)
        } else {
            tm
        };
        let e = &mut sim.pokemons[evolved.0 as usize];
        e.skill = skill;
        e.max_pp = 100.0;
    }
}

// port of evolution-handler.ts:carryOverTeraShards
pub fn carry_over_tera_shards(sim: &mut Simulation, evolved: Pid, before: &[Pid]) {
    let mut tera_types = vec![];
    for p in before {
        let p = &sim.pokemons[p.0 as usize];
        let types_given_by_items: Vec<Synergy> = p.items.values().into_iter().filter(|i| SYNERGY_ITEMS.contains(i)).filter_map(synergy_given_by_item).collect();
        let base_types = crate::data::get_pokemon_data(p.name).types;
        for t in p.types.values() {
            if !base_types.contains(&t) && !types_given_by_items.contains(&t) {
                tera_types.push(t);
            }
        }
    }
    for t in tera_types {
        sim.pokemons[evolved.0 as usize].types.add(t);
    }
}

// port of player.ts:transformPokemon
pub fn transform_pokemon(sim: &mut Simulation, player: usize, pokemon: Pid, new_entry: Pkm) -> Pid {
    if let Some(pid) = crate::core::room_hooks::with_hooks(sim, None, |h, sim| h.transform_pokemon(sim, player, pokemon, new_entry)) {
        return pid;
    }
    let new_pokemon = create_pokemon_from_name(sim, new_entry);
    carry_over_permanent_stats(sim, new_pokemon, &[pokemon]);
    carry_over_changed_abilities(sim, new_pokemon, &[pokemon], player);
    carry_over_tera_shards(sim, new_pokemon, &[pokemon]);
    let (dishes, x, y) = {
        let p = &sim.pokemons[pokemon.0 as usize];
        (p.dishes.clone(), p.position_x, p.position_y)
    };
    {
        let n = &mut sim.pokemons[new_pokemon.0 as usize];
        n.dishes = dishes;
        n.position_x = x;
        n.position_y = y;
    }
    sim.players[player].board.delete(pokemon);
    sim.players[player].board.set(new_pokemon, ());
    let items = sim.pokemons[pokemon.0 as usize].items.values();
    for item in items {
        add_item_board(sim, player, new_pokemon, item);
        if item == Item::SHINY_CHARM {
            sim.pokemons[new_pokemon.0 as usize].shiny = true;
        }
    }
    on_acquired(sim, player, new_pokemon);
    update_synergies(sim, player);
    new_pokemon
}

// port of pokemon.ts:<Class>.onAcquired for the classes reachable from in-fight transforms
pub fn on_acquired(sim: &mut Simulation, _player: usize, pid: Pid) {
    let name = sim.pokemons[pid.0 as usize].name;
    let p = &mut sim.pokemons[pid.0 as usize];
    match name {
        Pkm::ANNIHILAPE => p.atk -= 30.0 - 20.0, // revert permanent atk buff stacked for evolution
        Pkm::COSMOEM => {
            p.stacks = -1.0;
            p.hp -= 10.0;
            p.hp -= 100.0;
            p.max_hp = p.hp;
        }
        Pkm::SOLGALEO | Pkm::LUNALA => {
            p.hp -= 100.0;
            p.max_hp = p.hp;
        }
        Pkm::NAGANADEL => p.atk -= 10.0,
        Pkm::GHOLDENGO | Pkm::URSALUNA_BLOODMOON => {} // titles only
        _ => {
            let hooks = crate::data::unit_hooks(name);
            if hooks.iter().any(|h| h == "onAcquired") {
                let f = crate::effects::intern(&format!("hook:onAcquired:{}", name.as_str()));
                sim.unsupported(f);
            }
        }
    }
}

/// `EvolutionHandler.getEvolution` (with the divergentEvolution closures of stack/money units)
fn get_evolution(sim: &Simulation, player: usize, pid: Pid) -> Pkm {
    let p = &sim.pokemons[pid.0 as usize];
    match p.name {
        Pkm::COSMOEM => {
            let pl = &sim.players[player];
            if p.position_x == pl.light_x && p.position_y == pl.light_y && synergy_tiers(Synergy::LIGHT).iter().any(|e| pl.effects.has(*e)) {
                Pkm::SOLGALEO
            } else {
                Pkm::LUNALA
            }
        }
        Pkm::BASCULIN_WHITE => {
            if p.death_count >= 5.0 {
                Pkm::BASCULEGION_FEMALE
            } else {
                Pkm::BASCULEGION_MALE
            }
        }
        _ => p.evolution,
    }
}

// port of evolution-manager.ts:tryEvolve — the fight-time subset (GAME.md R7): stack/money
// evolutions plus the count/hatch canEvolve checks their afterEvolve reaches. Out-of-fight
// evolutions (count merges, items, placement, state) belong to the game layer.
pub fn try_evolve(sim: &mut Simulation, player: usize, pid: Pid, money: Option<f64>) -> Option<Pid> {
    let p = &sim.pokemons[pid.0 as usize];
    let can = match p.evolution_rule.as_str() {
        "stack" => sim.players[player].board.has(pid) && p.stacks >= p.stacks_required,
        "money" => {
            let required = data().units.get(&p.name).and_then(|u| u.money_required).unwrap_or(f64::NAN);
            sim.players[player].board.has(pid) && money.unwrap_or(f64::NAN) >= required
        }
        // port of count-evolution-handler.ts:canEvolve. Every in-fight tryEvolve target that has
        // the count rule is a final form (the evolution of a stack/money unit), so hasEvolution is
        // false and this returns false before the copy count.
        "count" => {
            if !p.has_evolution() {
                false
            } else if p.name == Pkm::BERGMITE && sim.players[player].board.keys().into_iter().any(|q| matches!(sim.pokemons[q.0 as usize].name, Pkm::AVALUGG | Pkm::HISUI_AVALUGG)) {
                false
            } else {
                let required = data().units.get(&p.name).and_then(|u| u.number_required).unwrap_or(3.0);
                let copies = sim.players[player].board.keys().into_iter().filter(|q| sim.pokemons[q.0 as usize].name == p.name).count() as f64;
                copies >= required
            }
        }
        // port of hatch-evolution-handler.ts:canEvolve (mutates stacksRequired)
        "hatch" => {
            if !sim.players[player].board.has(pid) {
                false
            } else {
                let required = get_hatch_time(sim, player, pid);
                sim.pokemons[pid.0 as usize].stacks_required = required;
                sim.pokemons[pid.0 as usize].stacks >= required
            }
        }
        // item/state/placement handlers need their caller's extra argument (item given, game
        // state, board) and are only invoked from shop/drag-drop/stage code, never from a fight.
        _ => {
            sim.unsupported("core:tryEvolve.rule");
            false
        }
    };
    if can && matches!(sim.pokemons[pid.0 as usize].evolution_rule.as_str(), "count" | "hatch") {
        // count-evolution-handler.ts:evolve merges copies across the board and redistributes
        // items; unreachable from a fight (see above)
        sim.unsupported("core:tryEvolve.countOrHatchEvolve");
        return None;
    }
    if !can {
        return None;
    }
    let target = get_evolution(sim, player, pid);
    let evolved = transform_pokemon(sim, player, pid, target);
    // afterEvolve
    update_synergies(sim, player);
    if sim.pokemons[pid.0 as usize].supercharged {
        sim.pokemons[evolved.0 as usize].supercharged = true;
    }
    trigger_on_evolution_hooks(sim, player, evolved);
    // check evolutions again if it can evolve twice in a row
    try_evolve(sim, player, evolved, money);
    Some(evolved)
}

// port of evolution-hooks.ts:triggerOnEvolutionHooks with the two hooks passives.ts registers
// (OnEvolutionEffect of the evolved passive; COSMOG/COSMOEM stacks)
pub fn trigger_on_evolution_hooks(sim: &mut Simulation, player: usize, evolved: Pid) {
    let passive = sim.pokemons[evolved.0 as usize].passive;
    if let Some(entries) = data().passive_effects.get(&passive) {
        if entries.iter().any(|e| HookKind::from_base_class(&e.base) == Some(HookKind::OnEvolution)) {
            let f = crate::effects::intern(&format!("passive:{}:onEvolution", passive.as_str()));
            sim.unsupported(f);
        }
    }
    let mut i = 0;
    while i < sim.players[player].board.slot_count() {
        if let Some((q, _)) = sim.players[player].board.slot(i) {
            let qp = sim.pokemons[q.0 as usize].passive;
            if (qp == Passive::COSMOG || qp == Passive::COSMOEM) && passive != Passive::COSMOG && passive != Passive::COSMOEM {
                sim.pokemons[q.0 as usize].add_max_hp(10.0);
                sim.pokemons[q.0 as usize].stacks += 1.0;
                try_evolve(sim, player, q, None);
            }
        }
        i += 1;
    }
}

// port of player.ts:onLightChange (only OnSpotlightChange passive effects matter)
pub(crate) fn on_light_change(sim: &mut Simulation, player: usize, has_light_active: bool) {
    // `this.board.forEach` — live Map iteration (transforms delete + re-append entries)
    let mut i = 0;
    while i < sim.players[player].board.slot_count() {
        if let Some((pid, _)) = sim.players[player].board.slot(i) {
            let (lx, ly) = (sim.players[player].light_x, sim.players[player].light_y);
            let p = &sim.pokemons[pid.0 as usize];
            let in_spotlight = has_light_active && p.position_x == lx && p.position_y == ly;
            match p.passive {
                // PassiveEffects[PRISM] / [BLOSSOM] OnSpotlightChangeEffect
                Passive::PRISM | Passive::BLOSSOM => {
                    let (base, lit) = if p.passive == Passive::PRISM { (Pkm::NECROZMA, Pkm::ULTRA_NECROZMA) } else { (Pkm::CHERRIM, Pkm::CHERRIM_SUNLIGHT) };
                    if p.name == base && in_spotlight {
                        transform_pokemon(sim, player, pid, lit);
                    } else if p.name == lit && !in_spotlight {
                        transform_pokemon(sim, player, pid, base);
                    }
                }
                passive => {
                    if let Some(entries) = data().passive_effects.get(&passive) {
                        if entries.iter().any(|e| HookKind::from_base_class(&e.base) == Some(HookKind::OnSpotlightChange)) {
                            let f = crate::effects::intern(&format!("passive:{}:spotlight", passive.as_str()));
                            sim.unsupported(f);
                        }
                    }
                }
            }
        }
        i += 1;
    }
}

// port of player.ts:chargeCellBattery
pub fn charge_cell_battery(sim: &mut Simulation, player: usize, amount: f64) {
    let p = &mut sim.players[player];
    p.cell_battery += amount;
    if p.cell_battery >= 100.0 {
        p.items.push(Item::CELL_BATTERY);
        p.cell_battery %= 100.0;
    }
}

fn synergy_tier(v: f64, t: Synergy) -> usize {
    synergy_thresholds(t).iter().filter(|n| v >= **n).count()
}

// port of player.ts:updateChefsHats (only the hat removal from a held unit touches the board)
fn update_chefs_hats(sim: &mut Simulation, player: usize, previous_tier: usize) {
    let level = synergy_tier(sim.players[player].synergy(Synergy::GOURMET), Synergy::GOURMET);
    let new_nb = [0, 1, 1, 2].get(level).copied().unwrap_or(0) as i32;
    let holders: Vec<Pid> = sim.players[player].board.keys().into_iter().filter(|p| sim.pokemons[p.0 as usize].items.has(Item::CHEF_HAT)).collect();
    let in_items = sim.players[player].items.iter().filter(|i| **i == Item::CHEF_HAT).count() as i32;
    let mut current = in_items + holders.len() as i32;
    let mut holders = holders;
    let mut items_hats = in_items;
    while new_nb != current {
        if new_nb > current {
            sim.players[player].items.push(Item::CHEF_HAT);
            items_hats += 1;
            current += 1;
        } else if items_hats > 0 {
            if let Some(i) = sim.players[player].items.iter().position(|x| *x == Item::CHEF_HAT) {
                sim.players[player].items.remove(i);
            }
            items_hats -= 1;
            current -= 1;
        } else {
            if let Some(&h) = holders.last() {
                remove_item_board(sim, player, h, Item::CHEF_HAT);
                sim.players[player].chef_events.push(ChefEvent::HatUnequipped(h));
            }
            holders.pop();
            current -= 1;
        }
    }
    let nb_dishes = |tier: usize| [0, 1, 2, 2].get(tier).copied().unwrap_or(0);
    if nb_dishes(previous_tier) != nb_dishes(level) && !holders.is_empty() {
        sim.players[player].chef_events.push(ChefEvent::DishesTier { previous: previous_tier, new: level, holders });
    }
}

// port of pokemon.ts:removeItems (board model)
pub fn remove_items(sim: &mut Simulation, pid: Pid, items: &[Item]) {
    for it in items {
        sim.pokemons[pid.0 as usize].items.delete(*it);
    }
    // `new PokemonClasses[this.name](this.name).types` allocates an id
    let name = sim.pokemons[pid.0 as usize].name;
    let _ = sim.next_uuid();
    let native = data().units.get(&name).map(|u| u.types.clone()).unwrap_or_default();
    for it in items {
        if let Some(syn) = synergy_given_by_item(*it) {
            let others = sim.pokemons[pid.0 as usize].items.values().into_iter().any(|i| synergy_given_by_item(i) == Some(syn));
            if !others && !native.contains(&syn) {
                sim.pokemons[pid.0 as usize].types.delete(syn);
            }
        }
    }
}

// port of player.ts:updateBugNest
fn update_bug_nest(sim: &mut Simulation, player: usize) {
    let has_nest = synergy_tier(sim.players[player].synergy(Synergy::BUG), Synergy::BUG) >= 4;
    let nest = sim.players[player].board.keys().into_iter().find(|p| sim.pokemons[p.0 as usize].name == Pkm::BUG_NEST);
    match (has_nest, nest) {
        (true, None) => {
            if let Some((x, y)) = get_first_available_position_on_board(sim, player, 3.0) {
                let pid = create_pokemon_from_name(sim, Pkm::BUG_NEST);
                sim.pokemons[pid.0 as usize].position_x = x;
                sim.pokemons[pid.0 as usize].position_y = y;
                board_set(sim, player, pid);
            }
        }
        (false, Some(n)) => {
            sim.players[player].board.delete(n);
        }
        _ => {}
    }
}

// port of utils/board.ts:getFirstAvailablePositionOnBoard
fn get_first_available_position_on_board(sim: &Simulation, player: usize, range: f64) -> Option<(i32, i32)> {
    let rows: [i32; 3] = match range.min(3.0) as i32 {
        2 => [2, 1, 3],
        3 => [1, 2, 3],
        _ => [3, 2, 1],
    };
    for y in rows {
        for x in 0..8 {
            if get_pokemon_at(sim, player, x, y).is_none() {
                return Some((x, y));
            }
        }
    }
    None
}

// port of models/effects.ts:Effects.update
pub(crate) fn update_effects(sim: &mut Simulation, player: usize) {
    let mut fx = OrderedSet::new();
    for synergy in SYNERGY_ARRAY {
        let th = synergy_thresholds(synergy);
        let s = sim.players[player].synergy(synergy);
        let mut i = th.len() as i64;
        while i >= 0 {
            if let Some(v) = th.get(i as usize) {
                if s != 0.0 && s >= *v {
                    if let Some(e) = synergy_tiers(synergy).get(i as usize) {
                        fx.add(*e);
                    }
                    break;
                }
            }
            i -= 1;
        }
    }
    let board = sim.players[player].board.keys();
    for pid in &board {
        let p = &sim.pokemons[pid.0 as usize];
        if !is_on_bench(p) {
            match p.skill {
                Ability::GRASSY_SURGE => fx.add(EffectEnum::GRASSY_TERRAIN),
                Ability::MISTY_SURGE => fx.add(EffectEnum::MISTY_TERRAIN),
                Ability::ELECTRIC_SURGE => fx.add(EffectEnum::ELECTRIC_TERRAIN),
                Ability::PSYCHIC_SURGE => fx.add(EffectEnum::PSYCHIC_TERRAIN),
                _ => {}
            }
        }
        if p.name == Pkm::FALINKS_BRASS {
            let nb = board.iter().filter(|q| sim.pokemons[q.0 as usize].name == Pkm::FALINKS_TROOPER).count();
            if nb < 6 {
                fx.add(EffectEnum::FALINKS_BRASS);
            } else {
                fx.delete(EffectEnum::FALINKS_BRASS);
            }
        }
    }
    sim.players[player].effects = fx;
}

// port of evolution-logic/hatch-time.ts:getHatchTime
pub fn get_hatch_time(sim: &Simulation, player: usize, pid: Pid) -> f64 {
    let et = |k: &str| data().config["pokemons"]["EvolutionTime"][k].as_f64().unwrap_or(f64::NAN);
    if sim.pokemons[pid.0 as usize].name == Pkm::EGG {
        let fx = &sim.players[player].effects;
        let earlier = data().config["effects"]["EffectConfigs"]["BREEDER"]["hatchStagesEarlier"].as_f64().unwrap_or(f64::NAN);
        return if fx.has(EffectEnum::BREEDER) || fx.has(EffectEnum::GOLDEN_EGGS) { et("EGG_HATCH") - earlier } else { et("EGG_HATCH") };
    }
    et("EVOLVE_HATCH")
}

// port of eggs.ts:createRandomEgg
pub fn create_random_egg(sim: &mut Simulation, player: usize, shiny: bool) -> Pid {
    let hatch_list: Vec<Pkm> = data().pokemons_per_rarity.get(&Rarity::HATCH).cloned().unwrap_or_default().into_iter().filter(|p| crate::data::get_pokemon_data(*p).stars == 1.0).collect();
    let egg = crate::models::pokemon_factory::create_pokemon_from_name_custom(sim, Pkm::EGG, shiny, "Normal");
    sim.pokemons[egg.0 as usize].action = "Sleep".to_string();
    let hatch = get_hatch_time(sim, player, egg);
    sim.pokemons[egg.0 as usize].stacks_required = hatch;
    let remaining: Vec<Pkm> = hatch_list.iter().copied().filter(|p| !sim.players[player].random_eggs_given.contains(p)).collect();
    let list = if !remaining.is_empty() { remaining } else { hatch_list };
    let evo = sim.pick_random_in(&list).unwrap_or(Pkm::DEFAULT);
    sim.pokemons[egg.0 as usize].evolution = evo;
    sim.players[player].random_eggs_given.push(evo);
    egg
}

// port of eggs.ts:giveRandomEgg
pub fn give_random_egg(sim: &mut Simulation, player: usize, shiny: bool) -> Option<Pid> {
    let egg = create_random_egg(sim, player, shiny);
    let Some(x) = (0..8).find(|x| get_pokemon_at(sim, player, *x, 0).is_none()) else {
        sim.players[player].pending_pokemons_to_give.push(egg);
        return Some(egg);
    };
    sim.pokemons[egg.0 as usize].position_x = x;
    sim.pokemons[egg.0 as usize].position_y = 0;
    sim.players[player].board.set(egg, ());
    if !sim.players[player].pokemons_played.iter().any(|p| p == "EGG") {
        sim.players[player].pokemons_played.push("EGG".to_string());
    }
    Some(egg)
}

// port of player.ts:addExperience + experience-manager.ts:addExperience; returns the xp actually gained
pub fn add_experience(sim: &mut Simulation, player: usize, value: f64) -> f64 {
    let exp_table = |level: f64| data().config["experience"]["ExpTable"][crate::js::json_number(level)].as_f64().unwrap_or(f64::NAN);
    let max_level = sim.players[player].max_level;
    let mut exp_to_add = value;
    let can_level_up = sim.players[player].level < max_level;
    // canLevelUpWithXP
    while can_level_up && sim.players[player].experience + exp_to_add >= exp_table(sim.players[player].level) && sim.players[player].level < max_level {
        exp_to_add -= exp_table(sim.players[player].level);
        sim.players[player].level += 1.0;
    }
    if !can_level_up {
        exp_to_add = value;
    } else if sim.players[player].level < max_level {
        sim.players[player].experience += exp_to_add;
        exp_to_add = 0.0;
    } else {
        sim.players[player].experience = 0.0;
    }
    if sim.players[player].level >= 9.0 && sim.players[player].items.contains(&Item::MISSION_ORDER_BLUE) {
        complete_mission_order(sim, player, Item::MISSION_ORDER_BLUE);
    }
    value - exp_to_add
}

// port of player.ts:completeMissionOrder
pub fn complete_mission_order(sim: &mut Simulation, player: usize, mission_order: Item) {
    remove_in_array(&mut sim.players[player].items, mission_order);
    // spawnWanderingPokemon({ shiny: false, pkm: CHATOT, type: DIALOG, behavior: SPECTATE })
    let id = sim.next_uuid();
    crate::core::room_hooks::with_hooks(sim, (), |h, sim| h.wandering_pokemon_spawned(sim, player, &id, Some(Pkm::CHATOT), false));
    if !crate::core::room_hooks::with_hooks(sim, false, |h, sim| h.schedule_mission_reward(sim, player)) {
        sim.set_timeout(7000.0, move |sim| add_money(sim, player, 30.0, true, None));
    }
}
