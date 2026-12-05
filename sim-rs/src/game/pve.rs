//! port of models/pve-stages.ts (PVEStages: boards, rewards, reward propositions, shiny chance,
//! stat boosts) + PokemonFactory.makePveBoard. Owner: batch `matchmaking`.

use crate::enums::*;
use crate::game::{Game, Seat};
use crate::models::pokemon::Pid;

/// The data part of a PVEStage (`board`, `avatar`, `name`, `emotion`, `shinyChance`,
/// `marowakItems`, `statBoosts`) comes from data/game.json; the closures are below.
#[derive(Clone, Debug, Default)]
pub struct PveStage {
    pub name: String,
    pub avatar: Option<Pkm>,
    pub emotion: Option<String>,
    pub shiny_chance: Option<f64>,
    pub board: Vec<(Pkm, i32, i32)>,
    pub marowak_items: Vec<Vec<Item>>,
    pub stat_boosts: Vec<(Stat, f64)>,
}

// port of pve-stages.ts:PVEStages[stage]
pub fn pve_stage(_g: &mut Game, stage_level: f64) -> Option<PveStage> {
    let rows = &crate::game::data::game_data().pve_stages;
    let row = rows.get(crate::js::json_number(stage_level))?;
    let mut stage = PveStage {
        name: row["name"].as_str()?.into(),
        avatar: row["avatar"].as_str().and_then(Pkm::parse),
        emotion: row["emotion"].as_str().map(str::to_owned),
        shiny_chance: row["shinyChance"].as_f64(),
        ..Default::default()
    };
    for cell in row["board"].as_array()? {
        stage.board.push((Pkm::parse(cell[0].as_str()?)?, cell[1].as_i64()? as i32, cell[2].as_i64()? as i32));
    }
    if let Some(items) = row["marowakItems"].as_array() {
        for list in items {
            stage.marowak_items.push(list.as_array()?.iter().map(|v| Item::parse(v.as_str()?)).collect::<Option<_>>()?);
        }
    }
    if let Some(boosts) = row["statBoosts"].as_object() {
        for (key, value) in boosts {
            stage.stat_boosts.push((Stat::parse(key)?, value.as_f64()?));
        }
    }
    Some(stage)
}

// port of pve-stages.ts:PVEStages[stage].getRewards
pub fn get_rewards(g: &mut Game, stage: f64, player: Seat, shiny: bool) -> Vec<Item> {
    let components = &ITEM_COMPONENTS_NO_FOSSIL_OR_SCARF;
    let given = &mut g.state.players[player].random_components_given;
    let world = &mut g.world;
    match stage {
        1.0 | 3.0 => {
            let options: Vec<_> = components.iter().copied().filter(|i| stage == 1.0 || !given.contains(i)).collect();
            let reward = world.pick_random_in(&options);
            given.extend(reward);
            reward.into_iter().collect()
        }
        9.0 if shiny => {
            let mut rewards = vec![Item::RED_SCALE];
            rewards.extend(world.pick_random_in(components));
            rewards
        }
        9.0 => crate::utils::random::pick_n_random_in(&mut world.rng, components, 1),
        14.0 => {
            let p = &world.players[player];
            let has_charcadet = p.board.keys().iter().any(|pid| world.pokemons[pid.0 as usize].name == Pkm::CHARCADET)
                || g.state.players[player].pokemons_training_in_dojo.iter().any(|entry| world.pokemons[entry.pokemon.0 as usize].name == Pkm::CHARCADET);
            let psychic = p.synergies.get(Synergy::PSYCHIC).unwrap_or(0.0);
            let ghost = p.synergies.get(Synergy::GHOST).unwrap_or(0.0);
            let mut rewards = vec![];
            if has_charcadet {
                rewards.push(if psychic > ghost || (psychic == ghost && world.rng.next() < 0.5) { Item::AUSPICIOUS_ARMOR } else { Item::MALICIOUS_ARMOR });
            }
            if shiny {
                rewards.push(Item::EXP_SHARE);
            }
            rewards
        }
        19.0 => {
            let weights: Vec<_> = components.iter().map(|&i| (i, if given.contains(&i) { 1.0 } else { 2.0 })).collect();
            let mut rewards = Vec::new();
            for _ in 0..2 {
                rewards.extend(crate::utils::random::random_weighted(&mut world.rng, &weights, None, 0.0, 1.0, 0.0));
            }
            given.extend(&rewards);
            rewards
        }
        24.0 | 28.0 | 32.0 | 36.0 => {
            let mut rewards = vec![];
            if stage == 24.0 {
                for pid in world.players[player].board.keys() {
                    if world.pokemons[pid.0 as usize].name == Pkm::ZACIAN {
                        rewards.push(Item::RUSTED_SWORD);
                    }
                }
            }
            if world.players[player].atlas.has("marowak") {
                rewards.extend(world.pick_random_in(&CRAFTABLE_NO_STONES_OR_SCARVES));
            }
            rewards
        }
        40.0 => {
            let mut rewards = vec![Item::RARE_CANDY, Item::STAR_PIECE, Item::GOLD_BOW];
            if world.players[player].atlas.has("marowak") {
                rewards.extend([Item::Z_RING, Item::TERA_ORB, Item::LOOPLET]);
            }
            rewards
        }
        _ => vec![]
    }
}

// port of pve-stages.ts:PVEStages[stage].getRewardsPropositions
pub fn get_rewards_propositions(g: &mut Game, stage: f64, player: Seat, _shiny: bool) -> Vec<Item> {
    let components = &ITEM_COMPONENTS_NO_FOSSIL_OR_SCARF;
    let options: Vec<Item> = match stage {
        2.0 => components.iter().copied().filter(|i| !g.state.players[player].random_components_given.contains(i)).collect(),
        14.0 => {
            let fossil = g.world.pick_random_in(&FOSSIL_STONES);
            components.iter().copied().chain(fossil).collect()
        }
        24.0 | 28.0 | 32.0 | 36.0 => {
            let mut rewards = crate::utils::random::pick_n_random_in(&mut g.world.rng, &CRAFTABLE_NO_STONES_OR_SCARVES, 2);
            let eligible: Vec<_> = CRAFTABLE_ITEMS_NO_SCARVES.iter().copied().filter(|i| !rewards.contains(i)).collect();
            rewards.extend(g.world.pick_random_in(&eligible));
            return rewards;
        }
        _ => return vec![],
    };
    crate::utils::random::pick_n_random_in(&mut g.world.rng, &options, 3)
}

// port of pokemon-factory.ts:PokemonFactory.makePveBoard
pub fn make_pve_board(g: &mut Game, stage: &PveStage, shiny: bool, marowak: bool) -> Vec<Pid> {
    let mut board = Vec::new();
    for (i, &(name, x, y)) in stage.board.iter().enumerate() {
        let pid = crate::models::pokemon_factory::create_pokemon_from_name_custom(&mut g.world, name, shiny, stage.emotion.as_deref().unwrap_or("Normal"));
        let p = &mut g.world.pokemons[pid.0 as usize];
        p.position_x = x;
        p.position_y = y;
        for &(stat, value) in &stage.stat_boosts {
            crate::models::player::apply_stat_board(&mut g.world, pid, stat, value);
        }
        if marowak {
            for &item in stage.marowak_items.get(i).into_iter().flatten() {
                g.world.pokemons[pid.0 as usize].items.add(item);
            }
        }
        board.push(pid);
    }
    board
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn seeded_upstream_pve_rewards_and_boards() {
        for line in include_str!("../../game-parity/matchmaking/pve-fixtures.jsonl").lines() {
            let case: Value = serde_json::from_str(line).unwrap();
            let seed = case["seed"].as_i64().unwrap() as i32;
            let stage = case["stage"].as_f64().unwrap();
            let sample = case["sample"].as_u64().unwrap();
            let shiny = case["shiny"].as_bool().unwrap();
            let mut g = Game::blank(seed, None);
            crate::models::player::Player::pseudo(&mut g.world, "blue", &[]);
            g.state.players.push(Default::default());
            g.state.players[0].random_components_given.push(Item::MYSTIC_WATER);
            if sample > 0 {
                for name in [Pkm::CHARCADET, Pkm::ZACIAN] {
                    let pid = crate::models::pokemon_factory::create_pokemon_from_name(&mut g.world, name);
                    g.world.players[0].board.set(pid, ());
                }
            }
            g.world.players[0].synergies.set(Synergy::PSYCHIC, if sample == 2 { 3.0 } else { 0.0 });
            if sample == 2 {
                g.world.players[0].atlas.add("marowak");
            }
            g.world.uuid_counter = 0;
            let names = |v: Vec<Item>| json!(v.into_iter().map(Item::as_str).collect::<Vec<_>>());
            assert_eq!(names(get_rewards(&mut g, stage, 0, shiny)), case["rewards"]);
            assert_eq!(names(get_rewards_propositions(&mut g, stage, 0, shiny)), case["offers"]);
            assert_eq!(names(g.state.players[0].random_components_given.clone()), case["given"]);
            let definition = pve_stage(&mut g, stage).unwrap();
            let board = make_pve_board(&mut g, &definition, shiny, sample > 0);
            for (i, pid) in board.iter().enumerate() {
                let p = &g.world.pokemons[pid.0 as usize];
                let expected = &case["board"][i];
                assert_eq!(json!([p.name.as_str(), p.id, p.position_x, p.position_y]), json!(expected.as_array().unwrap()[..4]));
                for (index, actual) in [p.hp,p.max_hp,p.atk,p.def,p.spe_def,p.ap,p.speed,p.pp].into_iter().enumerate() {
                    assert_eq!(Some(actual), expected[4+index].as_f64(), "stage {stage} cell {i} stat {index}");
                }
                assert_eq!(json!([p.shiny,p.emotion,names(p.items.values())]), json!(expected.as_array().unwrap()[12..]));
            }
            assert_eq!(board.len(), case["board"].as_array().unwrap().len());
            assert_eq!(g.world.uuid_counter as u64, case["uuid"].as_u64().unwrap());
            assert_eq!(g.world.rng.calls, case["calls"].as_u64().unwrap());
        }
    }
}
