//! port of core/abilities/hidden-power.ts (HiddenPowerStrategy and its 28 letter subclasses)
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::pokemon_state;
use crate::core::simulation::Simulation;
use crate::data::data;
use crate::enums::*;
use crate::js::{self, OrderedSet};
use crate::models::pokemon::Pid;
use crate::models::pokemon_factory::create_pokemon_from_name;
use crate::models::status;
use crate::utils::random::{pick_n_random_in, random_weighted};

/// One strategy struct for every `HiddenPowerXStrategy` (they only differ by `process`).
pub struct HiddenPowerStrategy(Ability);

impl AbilityStrategy for HiddenPowerStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        hidden_power_base(sim, pokemon, target, crit);
        let unown = pokemon;
        match self.0 {
            Ability::HIDDEN_POWER_A => corners_spawn(sim, unown, None),
            Ability::HIDDEN_POWER_EM => corners_spawn(sim, unown, Some(Pkm::UNOWN_EXCLAMATION)),
            Ability::HIDDEN_POWER_B => {
                // port of hidden-power.ts:HiddenPowerBStrategy.process
                board_for_each(sim, |sim, enemy| {
                    if sim[unown].team != sim[enemy].team {
                        status::trigger_burn(sim, enemy, 30000.0, Some(unown));
                    }
                });
            }
            Ability::HIDDEN_POWER_C => {
                // port of hidden-power.ts:HiddenPowerCStrategy.process
                board_for_each(sim, |sim, p| {
                    if sim[unown].team == sim[p].team {
                        p.add_item(sim, Item::AMULET_COIN, false);
                    }
                });
            }
            Ability::HIDDEN_POWER_D => {
                // port of hidden-power.ts:HiddenPowerDStrategy.process
                let strongest_ally: Option<Pkm> = if let Some(player) = unown.player(sim) {
                    let board: Vec<Pid> = sim.players[player].board.keys().into_iter().collect();
                    get_strongest_pokemon(sim, &board).map(|p| sim[p].name)
                } else {
                    let team = sim[unown].team;
                    let allies: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|c| sim[*c].team == team).collect();
                    crate::core::unit_score::get_strongest_unit(sim, &allies).map(|e| sim[e].name)
                };
                let coord = sim.get_closest_free_cell_to_pokemon_entity(unown, None);
                if let (Some((x, y)), Some(name)) = (coord, strongest_ally) {
                    let pid = create_pokemon_from_name(sim, name);
                    let team = sim[unown].team;
                    sim.add_pokemon(pid, x, y, team, true, false);
                }
            }
            Ability::HIDDEN_POWER_E => hidden_power_e(sim, unown),
            Ability::HIDDEN_POWER_F => {
                // port of hidden-power.ts:HiddenPowerFStrategy.process (the mock room: pickFish -> null,
                // spawnOnBench no-op; a game room routes through RoomHooks)
                let nb_fishes = 2;
                if let Some(player) = unown.player(sim) {
                    if !unown.is_ghost_opponent(sim) && !sim.players[player].is_bot {
                        for _ in 0..nb_fishes {
                            let fish = crate::core::room_hooks::with_hooks(sim, None, |h, sim| h.pick_fish(sim, player, Item::SUPER_ROD));
                            crate::core::room_hooks::with_hooks(sim, (), |h, sim| h.spawn_on_bench(sim, player, fish, crate::core::room_hooks::SpawnAnim::Fishing));
                        }
                    }
                }
            }
            Ability::HIDDEN_POWER_G => {
                if let Some(player) = unown.player(sim) {
                    if !unown.is_ghost_opponent(sim) {
                        crate::models::player::add_money(sim, player, 5.0, true, Some(unown));
                    }
                }
            }
            Ability::HIDDEN_POWER_H => {
                board_for_each(sim, |sim, p| {
                    if sim[unown].team == sim[p].team {
                        let heal = sim[p].max_hp - sim[p].hp;
                        p.handle_heal(sim, heal, unown, 1.0, crit);
                    }
                });
            }
            Ability::HIDDEN_POWER_I => {
                if let Some(player) = unown.player(sim) {
                    if !unown.is_ghost_opponent(sim) {
                        let mut component = sim.pick_random_in(&ITEM_COMPONENTS_SINGLE_FOSSIL).expect("non-empty");
                        if component == Item::FOSSIL_STONE {
                            component = sim.pick_random_in(&FOSSIL_STONES).expect("non-empty");
                        }
                        sim.players[player].items.push(component);
                    }
                }
            }
            Ability::HIDDEN_POWER_J => {
                for _ in 0..2 {
                    if let Some((x, y)) = sim.get_closest_free_cell_to_pokemon_entity(unown, None) {
                        let pid = create_pokemon_from_name(sim, Pkm::SHARPEDO);
                        let team = sim[unown].team;
                        sim.add_pokemon(pid, x, y, team, true, false);
                    }
                }
            }
            Ability::HIDDEN_POWER_K => spawn_with_item(sim, unown, Pkm::HITMONLEE, Item::RED_ORB),
            Ability::HIDDEN_POWER_U => spawn_with_item(sim, unown, Pkm::UXIE, Item::AQUA_EGG),
            Ability::HIDDEN_POWER_L => {
                board_for_each(sim, |sim, p| {
                    if sim[unown].team != sim[p].team {
                        status::trigger_locked(sim, p, 5000.0);
                    }
                });
            }
            Ability::HIDDEN_POWER_M => {
                board_for_each(sim, |sim, p| {
                    if sim[unown].team == sim[p].team {
                        p.add_pp(sim, 50.0, unown, 0.0, false);
                    }
                });
            }
            Ability::HIDDEN_POWER_N => {
                let damage = 50.0;
                let shield = 50.0;
                board_for_each(sim, |sim, pokemon| {
                    if sim[unown].team == sim[pokemon].team {
                        pokemon.add_shield(sim, shield, unown, 1.0, crit);
                        let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
                        for cell in cells {
                            if let Some(v) = cell.value {
                                if sim[pokemon].team != sim[v].team {
                                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                                }
                            }
                        }
                        if !sim[pokemon].items.has(Item::PROTECTIVE_PADS) {
                            pokemon.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        }
                    }
                });
            }
            Ability::HIDDEN_POWER_O => hidden_power_o(sim, unown),
            Ability::HIDDEN_POWER_P => hidden_power_p(sim, unown),
            Ability::HIDDEN_POWER_Q => {
                // port of hidden-power.ts:HiddenPowerQStrategy.process: redTeam.clear(); blueTeam.clear()
                for k in sim.red_team.keys() {
                    sim.red_team.delete(k);
                }
                for k in sim.blue_team.keys() {
                    sim.blue_team.delete(k);
                }
            }
            Ability::HIDDEN_POWER_R => {
                if let Some(player) = unown.player(sim) {
                    if !unown.is_ghost_opponent(sim) {
                        sim.players[player].shop_free_rolls += 6.0;
                    }
                }
            }
            Ability::HIDDEN_POWER_S => {
                let team = sim[unown].team;
                let tidal_wave_level = data().config["abilities"]["AbilityConfigs"]["HIDDEN_POWER_S"]["tidalWaveLevel"].as_f64().unwrap_or(f64::NAN);
                sim.trigger_tidal_wave(team, tidal_wave_level, true);
            }
            Ability::HIDDEN_POWER_T => {
                if let Some(player) = unown.player(sim) {
                    if !unown.is_ghost_opponent(sim) {
                        for item in pick_n_random_in(&mut sim.rng, &BERRIES, 3) {
                            sim.players[player].items.push(item);
                        }
                    }
                }
            }
            Ability::HIDDEN_POWER_V => {
                let damage = 30.0;
                board_for_each(sim, |sim, enemy| {
                    if sim[unown].team != sim[enemy].team {
                        enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(unown), crit, true);
                    }
                });
            }
            Ability::HIDDEN_POWER_W => hidden_power_w(sim, unown),
            Ability::HIDDEN_POWER_X => {
                board_for_each(sim, |sim, p| {
                    if sim[unown].team == sim[p].team {
                        p.add_item(sim, Item::XRAY_VISION, false);
                    }
                });
            }
            Ability::HIDDEN_POWER_Y => {
                let atk_buff_factor = 1.0;
                board_for_each(sim, |sim, ally| {
                    if sim[unown].team == sim[ally].team {
                        let v = atk_buff_factor * sim[ally].base_atk;
                        ally.add_attack(sim, v, unown, 1.0, crit, false);
                    }
                });
            }
            Ability::HIDDEN_POWER_Z => {
                board_for_each(sim, |sim, enemy| {
                    if sim[unown].team != sim[enemy].team {
                        status::trigger_freeze(sim, enemy, 2000.0, Some(unown));
                    }
                });
            }
            Ability::HIDDEN_POWER_QM => hidden_power_qm(sim, unown),
            _ => {}
        }
    }
}

// port of hidden-power.ts:HiddenPowerStrategy.process
fn hidden_power_base(sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool) {
    default_process(sim, pokemon, target, crit, false);
    if let Some(player) = pokemon.player(sim) {
        if !sim[pokemon].is_spawn && UNOWNS.contains(&sim[pokemon].name) {
            crate::core::room_hooks::with_hooks(sim, (), |h, sim| h.add_unown_reminiscence(sim, player));
            let r = sim[pokemon].ref_to_board_pokemon;
            sim.players[player].board.delete(r);
        }
    }
    pokemon_state::trigger_death(sim, pokemon, None, AttackType::TRUE);
}

/// `board.forEach((x, y, value) => { if (value) ... })`: reads the cells live, row-major.
fn board_for_each(sim: &mut Simulation, mut f: impl FnMut(&mut Simulation, Eid)) {
    let (rows, cols) = (sim.board.rows, sim.board.columns);
    for y in 0..rows {
        for x in 0..cols {
            if let Some(v) = sim.board.cells[(cols * y + x) as usize] {
                f(sim, v);
            }
        }
    }
}

// port of hidden-power.ts:HiddenPowerAStrategy.process / HiddenPowerEMStrategy.process
fn corners_spawn(sim: &mut Simulation, unown: Eid, em_exclude: Option<Pkm>) {
    let (cols, rows) = (sim.board.columns, sim.board.rows);
    let corners = [(0, 0), (cols - 1, 0), (0, rows - 1), (cols - 1, rows - 1)];
    let candidates: Vec<Pkm> = match em_exclude {
        Some(ex) => get_unowns_pool_per_stage(sim.stage_level).into_iter().filter(|u| *u != ex).collect(),
        None => vec![],
    };
    for (x, y) in corners {
        let team = sim[unown].team;
        let Some((cx, cy)) = sim.get_closest_free_cell_to(x, y, team) else { continue };
        let name = match em_exclude {
            Some(_) => sim.pick_random_in(&candidates).unwrap_or(Pkm::DEFAULT),
            None => Pkm::ABRA,
        };
        let pid = create_pokemon_from_name(sim, name);
        sim.add_pokemon(pid, cx, cy, team, true, false);
    }
}

// port of hidden-power.ts:HiddenPowerK/UStrategy.process
fn spawn_with_item(sim: &mut Simulation, unown: Eid, pkm: Pkm, item: Item) {
    let Some((x, y)) = sim.get_closest_free_cell_to_pokemon_entity(unown, None) else { return };
    let pid = create_pokemon_from_name(sim, pkm);
    let team = sim[unown].team;
    let e = sim.add_pokemon(pid, x, y, team, true, false);
    e.add_item(sim, item, false);
    sim[e].pp = sim[e].max_pp - 1.0;
}

// port of config/game/pokemons.ts:getUnownsPoolPerStage
fn get_unowns_pool_per_stage(stage_level: f64) -> Vec<Pkm> {
    let key = if stage_level < 10.0 {
        "UnownsStage1"
    } else if stage_level < 20.0 {
        "UnownsStage2"
    } else {
        "UnownsStage3"
    };
    data().config["pokemons"][key].as_array().map(|a| a.iter().filter_map(|v| v.as_str().and_then(Pkm::parse)).collect()).unwrap_or_default()
}

// port of utils/board.ts:getFirstAvailablePositionInBench
fn get_first_available_position_in_bench(sim: &Simulation, player: usize) -> Option<i32> {
    let board = sim.players[player].board.keys();
    (0..8).find(|i| !board.iter().any(|p| sim[*p].position_x == *i && sim[*p].position_y == 0))
}

/// `pokemon.positionX = x; pokemon.positionY = 0; player.board.set(pokemon.id, pokemon)`
fn place_on_bench(sim: &mut Simulation, player: usize, pid: Pid, x: i32) {
    sim[pid].position_x = x;
    sim[pid].position_y = 0;
    sim.players[player].board.set(pid, ());
}


// port of hidden-power.ts:HiddenPowerEStrategy.process
fn hidden_power_e(sim: &mut Simulation, unown: Eid) {
    let Some(player) = unown.player(sim) else { return };
    if unown.is_ghost_opponent(sim) {
        return;
    }
    if let Some(egg) = crate::models::player::give_random_egg(sim, player, false) {
        sim[egg].stacks = crate::models::player::get_hatch_time(sim, player, egg) - 1.0;
    }
}


// port of hidden-power.ts:HiddenPowerOStrategy.process
fn hidden_power_o(sim: &mut Simulation, pokemon: Eid) {
    let Some(player) = pokemon.player(sim) else { return };
    let dishes: Vec<Item> = DISHES.iter().copied().filter(|d| *d != Item::HERBA_MYSTICA && *d != Item::BERRIES).collect();
    for p in sim.players[player].board.keys() {
        let can_eat = {
            let m = &sim[p];
            m.passive != Passive::INANIMATE && !UNOWNS.contains(&m.name) && (m.dishes.size() == 0 || (m.items.has(Item::BIG_EATER_BELT) && m.dishes.size() == 1))
        };
        if can_eat {
            let mut random_dish = sim.pick_random_in(&dishes).expect("non-empty");
            if random_dish == Item::SWEETS {
                random_dish = sim.pick_random_in(&SWEETS).expect("non-empty");
            } else if random_dish == Item::MUSHROOMS {
                random_dish = random_weighted(&mut sim.rng, &[(Item::TINY_MUSHROOM, 77.0), (Item::BIG_MUSHROOM, 20.0), (Item::BALM_MUSHROOM, 3.0)], None, 0.0, 1.0, 0.0)
                    .unwrap_or(Item::TINY_MUSHROOM);
            }
            let mut set = OrderedSet::new();
            set.add(random_dish);
            sim[p].dishes = set;
        }
    }
}

// port of hidden-power.ts:HiddenPowerPStrategy.process
fn hidden_power_p(sim: &mut Simulation, unown: Eid) {
    let number_to_spawn = 5;
    let (pokemons, additional) = precomputed_per_type_and_category(Synergy::BUG);
    let candidates: Vec<Pkm> = pokemons.into_iter().chain(additional).filter(|p| crate::data::get_pokemon_data(*p).stars == 1.0).collect();
    let stage_level = sim.stage_level;
    let common_weight = js::at_least(0.0, 2.0 - stage_level / 10.0);
    let uncommon_weight = js::at_least(0.0, 2.0 - stage_level / 20.0);
    let rare_weight = 1.0;
    let epic_weight = stage_level / 10.0;
    let ultra_weight = stage_level / 20.0;
    let mut weights: Vec<(Pkm, f64)> = vec![];
    for p in candidates {
        let w = match crate::data::get_pokemon_data(p).rarity {
            Rarity::COMMON => common_weight,
            Rarity::UNCOMMON => uncommon_weight,
            Rarity::RARE => rare_weight,
            Rarity::EPIC => epic_weight,
            Rarity::ULTRA => ultra_weight,
            _ => continue,
        };
        set_weight(&mut weights, p, w);
    }
    for _ in 0..number_to_spawn {
        let bug = random_weighted(&mut sim.rng, &weights, None, 0.0, 1.0, 0.0).unwrap_or(Pkm::WEEDLE);
        if let Some((x, y)) = sim.get_closest_free_cell_to_pokemon_entity(unown, None) {
            let pid = create_pokemon_from_name(sim, bug);
            let team = sim[unown].team;
            sim.add_pokemon(pid, x, y, team, true, false);
        }
    }
}

/// `candidatesWeights[p] = w` (object keys keep their first insertion position)
fn set_weight(weights: &mut Vec<(Pkm, f64)>, p: Pkm, w: f64) {
    match weights.iter_mut().find(|(k, _)| *k == p) {
        Some(e) => e.1 = w,
        None => weights.push((p, w)),
    }
}

// port of hidden-power.ts:HiddenPowerWStrategy.process
fn hidden_power_w(sim: &mut Simulation, unown: Eid) {
    let Some(player) = unown.player(sim) else { return };
    if unown.is_ghost_opponent(sim) {
        return;
    }
    let Some(x) = get_first_available_position_in_bench(sim, player) else { return };
    let tops = get_top_synergies(sim, player, 2);
    let top_synergy = sim.pick_random_in(&tops);
    let Some(top_synergy) = top_synergy else {
        // PRECOMPUTED_POKEMONS_PER_TYPE_AND_CATEGORY[undefined] throws upstream
        sim.unsupported("ability:HIDDEN_POWER_W:noSynergy");
        return;
    };
    let (pokemons, additional) = precomputed_per_type_and_category(top_synergy);
    let cost = |p: &Pkm| data().rarity_cost.get(&crate::data::get_pokemon_data(*p).rarity).copied().unwrap_or(f64::NAN);
    let mut candidates: Vec<Pkm> = pokemons.iter().copied().chain(additional).filter(|p| crate::data::get_pokemon_data(*p).stars == 1.0).collect();
    candidates.sort_by(|a, b| (cost(b) - cost(a)).partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal));
    let stage_level = sim.stage_level;
    let rare_weight = js::clamp(1.5 - stage_level / 10.0, 0.0, 1.0);
    let epic_weight = js::clamp(if stage_level < 10.0 { stage_level / 10.0 } else { 1.5 - stage_level / 20.0 }, 0.0, 1.0);
    let ultra_weight = js::at_least(0.0, -1.0 + stage_level / 10.0);
    let mut weights: Vec<(Pkm, f64)> = vec![];
    for p in candidates {
        let w = match crate::data::get_pokemon_data(p).rarity {
            Rarity::RARE => rare_weight,
            Rarity::EPIC => epic_weight,
            Rarity::ULTRA => ultra_weight,
            _ => continue,
        };
        set_weight(&mut weights, p, w);
    }
    let pkm = random_weighted(&mut sim.rng, &weights, None, 0.0, 1.0, 0.0).or(pokemons.first().copied()).unwrap_or(Pkm::KECLEON);
    let pid = create_pokemon_from_name(sim, pkm);
    place_on_bench(sim, player, pid, x);
    // unown.simulation.room.checkEvolutionsAfterPokemonAcquired(player.id)
    crate::core::room_hooks::with_hooks(sim, false, |h, sim| h.check_evolutions_after_pokemon_acquired(sim, player));
}

// port of synergies.ts:Synergies.getTopSynergies(amount)
fn get_top_synergies(sim: &Simulation, player: usize, amount: usize) -> Vec<Synergy> {
    let mut v: Vec<(Synergy, f64)> = sim.players[player].synergies.entries();
    let steps = |s: Synergy, v: f64| crate::data::synergy_thresholds(s).iter().filter(|n| **n <= v).count() as f64;
    v.sort_by(|(s1, v1), (s2, v2)| {
        let d = if v2 == v1 { steps(*s2, *v2) - steps(*s1, *v1) } else { v2 - v1 };
        d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
    });
    v.into_iter().take(amount).map(|(s, _)| s).collect()
}






// port of hidden-power.ts:HiddenPowerQMStrategy.process
fn hidden_power_qm(sim: &mut Simulation, unown: Eid) {
    let Some(player) = unown.player(sim) else { return };
    if unown.is_ghost_opponent(sim) {
        return;
    }
    let candidates: Vec<Pkm> = get_unowns_pool_per_stage(sim.stage_level).into_iter().filter(|u| *u != Pkm::UNOWN_QUESTION).collect();
    for _ in 0..4 {
        let pkm = sim.pick_random_in(&candidates).unwrap_or(Pkm::DEFAULT);
        if let Some(x) = get_first_available_position_in_bench(sim, player) {
            let pid = create_pokemon_from_name(sim, pkm);
            place_on_bench(sim, player, pid, x);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    for a in [
        Ability::HIDDEN_POWER_A,
        Ability::HIDDEN_POWER_B,
        Ability::HIDDEN_POWER_C,
        Ability::HIDDEN_POWER_D,
        Ability::HIDDEN_POWER_E,
        Ability::HIDDEN_POWER_EM,
        Ability::HIDDEN_POWER_F,
        Ability::HIDDEN_POWER_G,
        Ability::HIDDEN_POWER_H,
        Ability::HIDDEN_POWER_I,
        Ability::HIDDEN_POWER_J,
        Ability::HIDDEN_POWER_K,
        Ability::HIDDEN_POWER_L,
        Ability::HIDDEN_POWER_M,
        Ability::HIDDEN_POWER_N,
        Ability::HIDDEN_POWER_O,
        Ability::HIDDEN_POWER_P,
        Ability::HIDDEN_POWER_Q,
        Ability::HIDDEN_POWER_QM,
        Ability::HIDDEN_POWER_R,
        Ability::HIDDEN_POWER_S,
        Ability::HIDDEN_POWER_T,
        Ability::HIDDEN_POWER_U,
        Ability::HIDDEN_POWER_V,
        Ability::HIDDEN_POWER_W,
        Ability::HIDDEN_POWER_X,
        Ability::HIDDEN_POWER_Y,
        Ability::HIDDEN_POWER_Z,
    ] {
        r.add(a, HiddenPowerStrategy(a));
    }
}

// PRECOMPUTED_POKEMONS_PER_RARITY[rarity] (exported table)
#[allow(dead_code)]
fn precomputed_pokemons_per_rarity(rarity: Rarity) -> Vec<Pkm> {
    data().pokemons_per_rarity.get(&rarity).cloned().unwrap_or_default()
}

// PRECOMPUTED_POKEMONS_PER_TYPE_AND_CATEGORY[t] -> (pokemons, additionalPokemons) (exported table)
fn precomputed_per_type_and_category(t: Synergy) -> (Vec<Pkm>, Vec<Pkm>) {
    data().pokemons_per_type_and_category.get(&t).map(|c| (c.pokemons.clone(), c.additional_pokemons.clone())).unwrap_or_default()
}

// port of unit-score.ts:getStrongestUnit for board Pokemon (IPokemon)
fn get_strongest_pokemon(sim: &mut Simulation, pokemons: &[Pid]) -> Option<Pid> {
    let cost = &data().rarity_cost;
    let scores: Vec<f64> = pokemons.iter().map(|p| 100.0 * sim[*p].items.size() as f64 + 10.0 * sim[*p].stars + cost.get(&sim[*p].rarity).copied().unwrap_or(f64::NAN)).collect();
    let best = scores.iter().copied().fold(f64::NEG_INFINITY, js::max);
    let list: Vec<Pid> = pokemons.iter().zip(scores.iter()).filter(|(_, s)| **s == best).map(|(p, _)| *p).collect();
    sim.pick_random_in(&list)
}
