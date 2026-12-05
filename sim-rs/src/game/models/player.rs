//! port of models/colyseus-models/player.ts (game-side methods). Owner: batch `player`.
//! The combat core already ports `addMoney`, `getPokemonAt`, `transformPokemon`,
//! `updateSynergies` (with updateArtificialItems/updateScarves/updateWeatherRocks/updateTms/
//! updateFishingRods/updateChefsHats/updateFairyWands/updateBugNest/Effects.update) in
//! src/models/player.rs: call those on `g.world`; do not re-port them. What is here is the rest,
//! plus the wrappers that keep the game-only half (`g.state.players[seat]`) in sync.

use crate::enums::*;
use crate::game::enums::*;
use crate::game::state::Wanderer;
use crate::models::player::HistoryItem;
use crate::game::{Game, Seat};
use crate::models::pokemon::Pid;

// port of player.ts:addExperience(value) -> xp actually gained (MISSION_ORDER_BLUE)
pub fn add_experience(g: &mut Game, player: Seat, value: f64) -> f64 {
    let gained = super::experience::add_experience(g, player, value);
    if g.world.players[player].level >= 9.0 && g.world.players[player].items.contains(&Item::MISSION_ORDER_BLUE) {
        complete_mission_order(g, player, Item::MISSION_ORDER_BLUE);
    }
    gained
}

// port of player.ts:pickZMove(crystal)
pub fn pick_z_move(g: &mut Game, player: Seat, crystal: Item) {
    let Some(z_move) = z_moves_by_crystal(crystal) else { return };
    let holder = g.world.players[player].board.keys().into_iter().find(|pid| {
        g.world[*pid].items.has(Item::Z_RING) && !Z_MOVES.contains(&g.world[*pid].skill)
    });
    if let Some(pid) = holder {
        if g.world[pid].tm != Ability::DEFAULT {
            if let Some(tm) = tm_per_ability(g.world[pid].tm) {
                g.world.players[player].items.push(tm);
            }
            g.world[pid].tm = Ability::DEFAULT;
        }
        g.world[pid].skill = z_move;
        g.world[pid].max_pp = crate::game::data::game_data().config["ZMOVE_MAX_PP"].as_f64().unwrap_or(160.0);
    }
}

// port of player.ts:addMoney — core port + nothing game-only
pub fn add_money(g: &mut Game, player: Seat, value: f64, count_total_earned: bool) {
    let p = &mut g.world.players[player];
    p.money += value;
    if count_total_earned && value > 0.0 {
        p.total_money_earned += value;
    }
    let mut slot = 0;
    while slot < g.world.players[player].board.slot_count() {
        if let Some((pid, _)) = g.world.players[player].board.slot(slot) {
            if g.world.pokemons[pid.0 as usize].evolution_rule == "money" {
                let args = crate::game::evolution::manager::EvolveArgs {
                    money: Some(g.world.players[player].money), ..Default::default()
                };
                crate::game::evolution::manager::try_evolve(g, pid, player, args);
            }
        }
        slot += 1;
    }
    if g.world.players[player].total_money_earned >= 200.0 && g.world.players[player].items.contains(&Item::MISSION_ORDER_GOLD) {
        complete_mission_order(g, player, Item::MISSION_ORDER_GOLD);
    }
}

// port of player.ts:addBattleResult(id, name, result, avatar, weather)
pub fn add_battle_result(g: &mut Game, player: Seat, id: &str, name: &str, result: BattleResult, avatar: &str, weather: Option<Weather>) {
    g.world.players[player].history.push(HistoryItem {
        id: id.to_string(),
        name: name.to_string(),
        result: result.as_str().to_owned(),
        avatar: avatar.to_string(),
        weather: weather.unwrap_or(Weather::NEUTRAL),
    });
}

// port of player.ts:updateSynergies — core port, then materialize the PlayerChoice objects of
// pending wand choices the core only counts (see GAME.md §3.3 R8)
pub fn update_synergies(g: &mut Game, player: Seat) {
    update_with_choices(g, player, crate::models::player::update_synergies);
}

// port of player.ts:updateFairyWands
pub fn update_fairy_wands(g: &mut Game, player: Seat) {
    update_with_choices(g, player, crate::models::player::update_fairy_wands);
}

// port of player.ts:updateFairyWands (attach choice ids and item options).
fn update_with_choices(g: &mut Game, player: Seat, update: fn(&mut crate::core::simulation::Simulation, Seat)) {
    let p = &mut g.world.players[player];
    p.pending_wand_choice_ids = g.state.players[player].choices.iter()
        .filter(|c| c.kind == PlayerChoiceType::WAND).map(|c| c.id.clone()).collect();
    p.wand_choices = p.pending_wand_choice_ids.len();
    let capture = if g.world.hooks.is_none() &&
        p.items.iter().any(|it| matches!(it, Item::MISSION_ORDER_GREEN | Item::MISSION_ORDER_PINK)) {
        let hooks = std::rc::Rc::new(MissionRewards::default());
        g.world.hooks = Some(hooks.clone());
        Some(hooks)
    } else { None };
    update(&mut g.world, player);
    crate::game::pokemon::effects::drain_chef_events(g, player);
    if let Some(capture) = capture {
        g.world.hooks = None;
        // Core creates one seven-second reward timer immediately after each spawn callback.
        // Move those timers onto the room clock in the order the callbacks registered them.
        let rewards = capture.0.take();
        for (removed, (timer, seat, id)) in rewards.into_iter().enumerate() {
            let _ = g.world.timers.remove(timer - removed);
            let wanderer = Wanderer {
                id, pkm: Pkm::CHATOT, shiny: false, kind: WandererType::DIALOG,
                behavior: WandererBehavior::SPECTATE, data: String::new(),
            };
            g.clock.set_timeout(0.0, move |g| g.state.players[seat].wanderers.push(wanderer));
            g.clock.set_timeout(7000.0, move |g| add_money(g, seat, 30.0, true));
        }
    }
    let p = &mut g.world.players[player];
    let choices = &mut g.state.players[player].choices;
    choices.retain(|c| !p.cancelled_wand_choice_ids.contains(&c.id));
    p.cancelled_wand_choice_ids.clear();
    for (i, id) in p.pending_wand_choice_ids.iter().enumerate() {
        if !choices.iter().any(|c| &c.id == id) {
            choices.push(crate::game::state::PlayerChoice {
                id: id.clone(), kind: PlayerChoiceType::WAND,
                items: p.fairy_wands_options.get(p.fairy_wands.len() + i).cloned().unwrap_or_default(),
                pokemons: vec![], costs: vec![], on_choice: None,
            });
        }
    }
}

#[derive(Default)]
struct MissionRewards(std::cell::RefCell<Vec<(usize, Seat, String)>>);

impl crate::core::room_hooks::RoomHooks for MissionRewards {
    // port of player.ts:completeMissionOrder, when invoked by core updateSynergies.
    fn wandering_pokemon_spawned(&self, sim: &mut crate::core::simulation::Simulation, seat: Seat, id: &str, _: Option<Pkm>, _: bool) {
        self.0.borrow_mut().push((sim.timers.len(), seat, id.to_owned()));
    }
}

// port of player.ts:removeArtificialItem(item)
pub fn remove_artificial_item(g: &mut Game, player: Seat, item: Item) {
    let p = &g.world.players[player];
    if let Some(pid) = p.board.keys().into_iter().find(|pid| g.world.pokemons[pid.0 as usize].items.has(item)) {
        crate::models::player::remove_item_board(&mut g.world, player, pid, item);
    } else if let Some(i) = p.items.iter().position(|it| *it == item) {
        g.world.players[player].items.remove(i);
    }
}

// port of player.ts:updatePillars
pub fn update_pillars(g: &mut Game, player: Seat) {
    let mut expected = [0; 3];
    let data = crate::game::data::game_data();
    let board = g.world.players[player].board.keys();
    for pid in board {
        let pk = &g.world.pokemons[pid.0 as usize];
        if pk.position_y != 0 && data.baseline(pk.name) == Pkm::TIMBURR && (1.0..=3.0).contains(&pk.stars) && pk.stars.fract() == 0.0 {
            expected[pk.stars as usize - 1] += if pk.name == Pkm::CONKELDURR { 2 } else { 1 };
        }
    }
    for (rank, name) in [Pkm::PILLAR_WOOD, Pkm::PILLAR_IRON, Pkm::PILLAR_CONCRETE].into_iter().enumerate() {
        let existing: Vec<_> = g.world.players[player].board.keys().into_iter()
            .filter(|pid| g.world.pokemons[pid.0 as usize].name == name).collect();
        for _ in existing.len()..expected[rank] {
            if let Some((x, y)) = crate::game::utils::get_first_available_position_on_board(g, player) {
                let pid = crate::game::pokemon::factory::create_pokemon_from_name(g, name, crate::game::pokemon::factory::Custom::Player(player));
                let pk = &mut g.world.pokemons[pid.0 as usize];
                pk.position_x = x;
                pk.position_y = y;
                g.world.players[player].board.set(pid, ());
            }
        }
        for pid in existing.iter().take(existing.len().saturating_sub(expected[rank])) {
            g.world.players[player].board.delete(*pid);
        }
    }
}

// port of player.ts:updateRegionalPool(state, mapChanged)
pub fn update_regional_pool(g: &mut Game, player: Seat, map_changed: bool) {
    update_regional_pool_from(g, player, map_changed, None);
}

// port of player.ts:updateRegionalPool(state, mapChanged, previousMap)
pub fn update_regional_pool_from(g: &mut Game, player: Seat, map_changed: bool, previous_map: Option<&str>) {
    let map = g.world.players[player].map.clone();
    if map == "town" {
        g.world.players[player].regional_pokemons.clear();
        return;
    }
    let data = crate::game::data::game_data();
    let mut new_pokemon = vec![];
    for name in &data.precomputed.regional_mons {
        let Some(pkm) = Pkm::parse(name) else { continue };
        g.next_uuid(); // bare new PokemonClasses[p](p) for the predicate
        if crate::game::pokemon::regions::is_in_region_with_state(g, pkm, &map) {
            new_pokemon.push(pkm);
        }
    }
    if map_changed {
        crate::game::shop::reset_regional_pool(g, player);
        for &pkm in &new_pokemon {
            if crate::data::get_pokemon_data(pkm).stars == 1.0 && !data.pkm_regional_base_variants.contains_key(pkm.as_str()) {
                crate::game::shop::add_regional_pokemon(g, pkm, player);
            }
        }
        let regions = data.config("RegionDetails");
        let synergies = |map: &str| -> Vec<Synergy> {
            regions.and_then(|r| r.get(map)).and_then(|r| r["synergies"].as_array()).into_iter()
                .flatten().filter_map(|s| s.as_str().and_then(Synergy::parse)).collect()
        };
        let current = synergies(&map);
        if g.state.special_game_rule == Some(SpecialGameRule::REGIONAL_SPECIALTIES) {
            let bonus = &mut g.world.players[player].bonus_synergies;
            for (list, change) in [(previous_map.map(synergies).unwrap_or_default(), -1.0), (current.clone(), 1.0)] {
                for t in list {
                    if let Some((_, value)) = bonus.iter_mut().find(|(kind, _)| *kind == t) {
                        *value = if change < 0.0 { crate::js::at_least(0.0, *value - 1.0) } else { *value + 1.0 };
                    } else {
                        bonus.push((t, crate::js::at_least(0.0, change)));
                    }
                }
            }
            update_synergies(g, player);
            if let Some(dish) = regions.and_then(|r| r.get(&map)).and_then(|r| r["regionalSpeciality"].as_str()).and_then(Item::parse) {
                for pid in g.world.players[player].board.keys() {
                    if crate::game::pokemon::can_eat(g, pid) {
                        g.world.pokemons[pid.0 as usize].dishes.add(dish);
                    }
                }
            }
        }
        if g.state.stage_level >= 20.0 && regions.is_some_and(|r| r.get(&map).is_some()) {
            let burmys: Vec<_> = g.world.players[player].board.keys().into_iter()
                .filter(|pid| g.world.pokemons[pid.0 as usize].passive == Passive::BURMY).collect();
            let has_foreign_cloak = burmys.iter().any(|pid| match g.world.pokemons[pid.0 as usize].name {
                Pkm::BURMY_PLANT => !current.contains(&Synergy::GRASS),
                Pkm::BURMY_SANDY => !current.contains(&Synergy::GROUND),
                Pkm::BURMY_TRASH => !current.contains(&Synergy::ARTIFICIAL),
                _ => false,
            });
            if has_foreign_cloak {
                crate::game::evolution::manager::evolve(g, burmys[0], player, crate::game::evolution::manager::EvolveArgs {
                    evolution_override: Some(Pkm::MOTHIM), ..crate::game::evolution::manager::EvolveArgs::of(crate::game::evolution::manager::EvolutionType::ONE_TIME_EFFECT)
                });
            }
        }
    }
    new_pokemon.sort_by(|a, b| crate::data::get_pokemon_data(*a).stars.total_cmp(&crate::data::get_pokemon_data(*b).stars));
    let mut families = std::collections::HashSet::new();
    g.world.players[player].regional_pokemons = new_pokemon.into_iter().filter(|pkm| {
        let Some(family) = data.pokemons.get(pkm.as_str()).and_then(|p| p.family.as_ref()) else { return false };
        // findIndex on the unfiltered array, including candidates that fail other tests.
        let first = families.insert(family);
        let family_name = Pkm::parse(family).unwrap_or(Pkm::DEFAULT);
        if !first || matches!(crate::data::get_pokemon_data(family_name).rarity, Rarity::UNIQUE | Rarity::LEGENDARY) {
            return false;
        }
        if let Some(base) = data.pkm_regional_base_variants.get(pkm.as_str()) {
            if data.pokemons.get(base).is_some_and(|p| p.additional) {
                let base_name = Pkm::parse(base).unwrap_or(Pkm::DEFAULT);
                let index = match crate::data::get_pokemon_data(base_name).rarity {
                    Rarity::UNCOMMON => Some(0), Rarity::RARE => Some(1), Rarity::EPIC => Some(2), _ => None,
                };
                if index.and_then(|i| data.additional_picks_stages.get(i))
                    .is_some_and(|s| *s > 0.0 && (g.state.stage_level < *s || !g.state.additional_pokemons.contains(&base_name))) {
                    return false;
                }
            }
        }
        let evolution = data.pokemons.get(family).and_then(|p| p.evolution.as_deref());
        let next = evolution.and_then(|ev| data.pokemons.get(ev)).and_then(|p| p.evolution.as_deref());
        evolution != Some(pkm.as_str()) && next != Some(pkm.as_str())
    }).collect();
}

// port of player.ts:onLightChange(hasLightActive)
pub fn on_light_change(g: &mut Game, player: Seat, has_light_active: bool) {
    crate::models::player::on_light_change(&mut g.world, player, has_light_active);
}

// port of player.ts:registerPlayedPokemons
pub fn register_played_pokemons(g: &mut Game, player: Seat) {
    let p = &mut g.world.players[player];
    let mut count = 0;
    let mut legendary_count = 0;
    for pid in p.board.keys() {
        let pk = &g.world.pokemons[pid.0 as usize];
        if pk.position_y != 0 && pk.passive != Passive::INANIMATE {
            count += 1;
            legendary_count += usize::from(pk.rarity == Rarity::LEGENDARY);
            insert_string(&mut p.pokemons_played, pk.name.as_str());
        }
    }
    if legendary_count >= 3 { insert_string(&mut p.titles, "LEGEND"); }
    if count >= 10 { insert_string(&mut p.titles, "DECURION"); }
}

// port of player.ts:collectMulch(amount)
pub fn collect_mulch(g: &mut Game, player: Seat, amount: f64) {
    const CAPS: [f64; 8] = [5.0, 8.0, 11.0, 15.0, 20.0, 27.0, 36.0, 50.0];
    let gp = &mut g.state.players[player];
    gp.mulch += amount;
    if gp.mulch >= gp.mulch_cap {
        gp.mulch %= gp.mulch_cap;
        let next = CAPS.iter().position(|cap| *cap == gp.mulch_cap).map_or(0, |i| i + 1);
        gp.mulch_cap = CAPS.get(next).copied().unwrap_or(50.0);
        let p = &mut g.world.players[player];
        let rich = p.items.iter().filter(|it| **it == Item::RICH_MULCH).count() as f64;
        let stars: f64 = p.flower_pots.iter().map(|pid| g.world.pokemons[pid.0 as usize].stars).sum();
        p.items.push(if rich + stars - 8.0 >= 8.0 { Item::AMAZE_MULCH } else { Item::RICH_MULCH });
    }
}

// port of player.ts:getFinalizedLines -> Set<Pkm> (insertion order)
pub fn get_finalized_lines(g: &mut Game, player: Seat) -> Vec<Pkm> {
    if g.world.players[player].special_game_rule == Some(SpecialGameRule::FAMILY_OUTING) {
        return vec![];
    }
    let mut finals = vec![];
    let mut board = g.world.players[player].board.keys();
    board.extend(g.state.players[player].pokemons_training_in_dojo.iter().map(|t| t.pokemon));
    for pid in board {
        if crate::game::pokemon::is_final(g, pid) {
            let name = g.world.pokemons[pid.0 as usize].name;
            let baseline = crate::game::data::game_data().baseline(name);
            if !finals.contains(&baseline) { finals.push(baseline); }
        }
    }
    if finals.contains(&Pkm::BURMY_PLANT) {
        for p in [Pkm::BURMY_TRASH, Pkm::BURMY_SANDY] {
            if !finals.contains(&p) { finals.push(p); }
        }
    }
    finals
}

// port of player.ts:completeMissionOrder(missionOrder)
pub fn complete_mission_order(g: &mut Game, player: Seat, mission_order: Item) {
    let items = &mut g.world.players[player].items;
    if let Some(index) = items.iter().position(|item| *item == mission_order) {
        items.remove(index);
    }
    spawn_wandering_pokemon(g, player, WandererSpawn {
        pkm: Pkm::CHATOT, kind: WandererType::DIALOG, behavior: WandererBehavior::SPECTATE,
        data: None, delay: None, shiny: Some(false),
    });
    g.clock.set_timeout(7000.0, move |g| add_money(g, player, 30.0, true));
}

// port of player.ts:chargeCellBattery(amount)
pub fn charge_cell_battery(g: &mut Game, player: Seat, amount: f64) {
    crate::models::player::charge_cell_battery(&mut g.world, player, amount);

}

// port of player.ts:updateGameStats(state) (reads the seat's fight entities)
pub fn update_game_stats(g: &mut Game, player: Seat) {
    let p = &g.world.players[player];
    let Some(fight) = g.fights.iter().find(|f| f.id == p.simulation_id) else { return };
    let gp = &mut g.state.players[player];
    let stats = &mut gp.game_stats;
    for &entity in &fight.sim.entities_added {
        let e = &fight.sim[entity];
        if e.team as i32 as f64 == p.team {
            stats.max_ap = crate::js::max(stats.max_ap, e.ap);
            stats.max_attack = crate::js::max(stats.max_attack, e.atk);
            stats.max_defense = crate::js::max(stats.max_defense, e.def);
            stats.max_special_defense = crate::js::max(stats.max_special_defense, e.spe_def);
            stats.max_hp = crate::js::max(stats.max_hp, e.hp);
            stats.max_speed = crate::js::max(stats.max_speed, e.speed);
        }
    }
    let meter = if fight.blue == player { Some(&fight.sim.blue_dps_meter) }
        else if fight.red == Some(player) { Some(&fight.sim.red_dps_meter) } else { None };
    if let Some(meter) = meter {
        for d in meter.values() {
            stats.max_heal = crate::js::max(stats.max_heal, d.heal);
            stats.max_shield = crate::js::max(stats.max_shield, d.shield);
            stats.max_physical_damage = crate::js::max(stats.max_physical_damage, d.physical_damage);
            stats.max_special_damage = crate::js::max(stats.max_special_damage, d.special_damage);
            stats.max_true_damage = crate::js::max(stats.max_true_damage, d.true_damage);
        }
    }
    if p.history.last().is_some_and(|h| h.result == BattleResult::WIN.as_str()) {
        stats.max_win_streak = crate::js::max(stats.max_win_streak, p.streak);
    }
}

/// spawnWanderingPokemon arguments
#[derive(Clone, Debug)]
pub struct WandererSpawn {
    pub pkm: Pkm,
    pub kind: WandererType,
    pub behavior: WandererBehavior,
    pub data: Option<String>,
    pub delay: Option<f64>,
    pub shiny: Option<bool>,
}

// port of player.ts:spawnWanderingPokemon({ pkm, type, behavior, data, delay, shiny }) -> Wanderer
// (uuid now; `wanderers.set` after `delay` on the game clock)
pub fn spawn_wandering_pokemon(g: &mut Game, player: Seat, spawn: WandererSpawn) -> Wanderer {
    let shiny = spawn.shiny.unwrap_or_else(|| g.world.chance(0.01, None));
    let wanderer = Wanderer {
        id: g.next_uuid(), pkm: spawn.pkm, shiny, kind: spawn.kind, behavior: spawn.behavior,
        data: spawn.data.unwrap_or_default(),
    };
    let pending = wanderer.clone();
    g.clock.set_timeout(spawn.delay.unwrap_or(0.0), move |g| g.state.players[player].wanderers.push(pending));
    wanderer
}

// port of player.ts:initFlowerPots (module function; the core Player::new already does it)
pub fn init_flower_pots(g: &mut Game, player: Seat) {
    let mut pots = vec![];
    for name in [Pkm::HOPPIP, Pkm::BELLSPROUT, Pkm::CHIKORITA, Pkm::ODDISH, Pkm::BELLOSSOM] {
        let pid = crate::game::pokemon::factory::create_pokemon_from_name(g, name, crate::game::pokemon::factory::Custom::Player(player));
        g.world.pokemons[pid.0 as usize].action = "Sleep".to_owned();
        pots.push(pid);
    }
    g.world.players[player].flower_pots = pots;
}

// port of player.ts:Set.add (preserve insertion order).
pub(crate) fn insert_string(set: &mut Vec<String>, value: &str) {
    if !set.iter().any(|v| v == value) { set.push(value.to_owned()); }
}

#[cfg(test)]
mod parity_tests {
    use super::*;
    use crate::game::models::{customs, experience, synergies};
    use serde_json::{Value, json};

    // Differential fixture generated by game-parity/player/oracle.ts.
    #[test]
    fn player_models_match_upstream() {
        let expected: Value = serde_json::from_str(include_str!("../../../game-parity/player/expected.json")).unwrap();
        let mut g = Game::blank(12345, None);
        let player = crate::models::player::Player::new(&mut g.world, "p", "p", 0.0);
        g.state.players.push(Default::default());
        experience::init(&mut g, player);
        for row in expected["xp"].as_array().unwrap() {
            let q = row[0].as_f64().unwrap();
            let can = experience::can_level_up_with_xp(&mut g, player, q);
            let gained = experience::add_experience(&mut g, player, q);
            let p = &g.world.players[player];
            let e = &g.state.players[player].experience_manager;
            assert_eq!(can, row[1].as_bool().unwrap());
            for (v,i) in [(gained,2),(p.level,3),(p.experience,4),(e.exp_needed,5)] {
                assert_eq!(v, row[i].as_f64().unwrap());
            }
        }
        for row in expected["avatars"].as_array().unwrap() {
            let (pkm, shiny, emotion) = customs::get_pokemon_custom_from_avatar(&mut g, row[0].as_str().unwrap());
            assert_eq!(json!({"name":pkm.as_str(),"shiny":shiny,"emotion":emotion}), row[1]);
        }
        for row in expected["customs"].as_array().unwrap() {
            g.state.players[player].pokemon_customs = vec![("0001".to_owned(),row[0].as_f64().unwrap())];
            let c = customs::get_pkm_with_custom(&mut g, player, Pkm::BULBASAUR);
            assert_eq!(json!([row[0], c.shiny, c.emotion]), *row);
        }
        for (y,stars) in [(0,1.0),(1,3.0)] {
            let pid = crate::models::pokemon_factory::create_pokemon_from_name(&mut g.world, Pkm::BULBASAUR);
            let p = &mut g.world.pokemons[pid.0 as usize];
            p.types.add(Synergy::WILD);
            p.stars = stars;
            p.position_y = y;
            g.world.players[player].board.set(pid,());
        }
        for row in expected["synergies"].as_array().unwrap() {
            for (t, value) in SYNERGY_ARRAY.into_iter().zip(row["counts"].as_array().unwrap()) {
                g.world.players[player].synergies.set(t,value.as_f64().unwrap());
            }
            let names = |list: Vec<Synergy>| list.into_iter().map(|t| t.as_str()).collect::<Vec<_>>();
            assert_eq!(json!(names(synergies::get_active_synergies(&mut g, player))), row["active"]);
            assert_eq!(json!(synergies::get_active_synergy_tiers(&mut g, player).iter().map(|t|t.as_str()).collect::<Vec<_>>()), row["tiers"]);
            assert_eq!(json!(names(synergies::get_top_synergies(&mut g, player,None))), row["top"]);
            assert_eq!(json!(names(synergies::get_top_synergies(&mut g, player,Some(5)))), row["five"]);
            for (i,stage) in [0.0,1.0,4.0,8.0,10.0,55.0].into_iter().enumerate() {
                assert_eq!(synergies::get_wild_chance(&mut g, player,stage),row["chance"][i].as_f64().unwrap());
            }
        }
        for row in expected["regional"].as_array().unwrap() {
            g.world.players[player].map = row["map"].as_str().unwrap().to_owned();
            g.state.stage_level = row["stage"].as_f64().unwrap();
            g.state.additional_pokemons = row["additional"].as_array().unwrap().iter().map(|p|Pkm::parse(p.as_str().unwrap()).unwrap()).collect();
            let rng = g.world.rng.calls;
            let uuid = g.world.uuid_counter;
            update_regional_pool(&mut g,player,false);
            assert_eq!(json!(g.world.players[player].regional_pokemons.iter().map(|p|p.as_str()).collect::<Vec<_>>()), row["regional"], "{}",row["map"]);
            assert_eq!(json!(g.world.rng.calls-rng),row["draws"]);
            assert_eq!(json!(g.world.uuid_counter-uuid),row["ids"]);
        }
        g.state.players[player].mulch_cap = 5.0;
        for (pid,stars) in g.world.players[player].flower_pots.iter().zip([1.0,1.0,2.0,3.0,2.0]) {
            g.world.pokemons[pid.0 as usize].stars = stars;
        }
        for row in expected["econ"].as_array().unwrap() {
            let q = row["amount"].as_f64().unwrap();
            collect_mulch(&mut g,player,q);
            charge_cell_battery(&mut g,player,q);
            assert_eq!(g.state.players[player].mulch,row["mulch"].as_f64().unwrap());
            assert_eq!(g.state.players[player].mulch_cap,row["cap"].as_f64().unwrap());
            assert_eq!(g.world.players[player].cell_battery,row["battery"].as_f64().unwrap());
            assert_eq!(json!(g.world.players[player].items.iter().map(|i|i.as_str()).collect::<Vec<_>>()),row["items"]);
        }
    }
}
