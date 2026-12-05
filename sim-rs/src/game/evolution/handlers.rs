//! port of core/evolution-logic/{evolution-handler, count-, stack-, money-, item-, hatch-,
//! placement-, state-evolution-handler, hatch-time}.ts. Owner: batch `evolution`.
//! One `can_evolve_*` / `evolve_*` pair per handler class; the manager dispatches on the rule.

use crate::enums::*;
use crate::game::evolution::manager::{EvolutionType, EvolveArgs};
use crate::game::{Game, Seat};
use crate::models::pokemon::Pid;

// port of evolution-handler.ts:EvolutionHandler.getEvolution (incl. divergentEvolution closures)
pub fn get_evolution(g: &mut Game, pokemon: Pid, player: Seat, args: EvolveArgs) -> Pkm {
    args.evolution_override
        .or_else(|| crate::game::pokemon::hooks::divergent_evolution(g, pokemon, player, &args))
        .unwrap_or(g.world.pokemons[pokemon.0 as usize].evolution)
}

// port of count-evolution-handler.ts:CountEvolutionHandler.canEvolve
pub fn count_can_evolve(g: &mut Game, pokemon: Pid, player: Seat) -> bool {
    count_check(g, pokemon, player, false)
}

// port of count-evolution-handler.ts:CountEvolutionHandler.canEvolveIfGettingOne
pub fn count_can_evolve_if_getting_one(g: &mut Game, pokemon: Pid, player: Seat) -> bool {
    count_check(g, pokemon, player, true)
}

// port of count-evolution-handler.ts:CountEvolutionHandler.evolve (merges the copies, carries
// items and permanent stats, frees the board slots)
pub fn count_evolve(g: &mut Game, pokemon: Pid, player: Seat) -> Pid {
    count_evolve_with_args(g, pokemon, player, Default::default())
}

// port of stack-evolution-handler.ts canEvolve / evolve
pub fn stack_can_evolve(g: &mut Game, pokemon: Pid, player: Seat) -> bool {
    let p = &g.world.pokemons[pokemon.0 as usize];
    eligible(g, pokemon, player) && p.stacks >= p.stacks_required
}
pub fn stack_evolve(g: &mut Game, pokemon: Pid, player: Seat) -> Pid {
    transform(g, pokemon, player, Default::default())
}

// port of money-evolution-handler.ts canEvolve / evolve
pub fn money_can_evolve(g: &mut Game, pokemon: Pid, player: Seat, money: f64) -> bool {
    let p = &g.world.pokemons[pokemon.0 as usize];
    eligible(g, pokemon, player)
        && money
            >= crate::data::data()
                .units
                .get(&p.name)
                .and_then(|u| u.money_required)
                .unwrap_or(f64::NAN)
}
pub fn money_evolve(g: &mut Game, pokemon: Pid, player: Seat, money: f64) -> Pid {
    transform(g, pokemon, player, Default::default())
}

// port of item-evolution-handler.ts canEvolve / evolve
pub fn item_can_evolve(g: &mut Game, pokemon: Pid, player: Seat, item_given: Item) -> bool {
    item_can_evolve_with_args(
        g,
        pokemon,
        player,
        EvolveArgs {
            item_given: Some(item_given),
            ..Default::default()
        },
    )
}
pub fn item_evolve(g: &mut Game, pokemon: Pid, player: Seat, item_given: Item) -> Pid {
    item_evolve_with_args(
        g,
        pokemon,
        player,
        EvolveArgs {
            item_given: Some(item_given),
            ..Default::default()
        },
    )
}

// port of hatch-evolution-handler.ts canEvolve / evolve
pub fn hatch_can_evolve(g: &mut Game, pokemon: Pid, player: Seat) -> bool {
    if !eligible(g, pokemon, player) {
        return false;
    }
    let required = get_hatch_time(g, pokemon, player);
    let p = &mut g.world.pokemons[pokemon.0 as usize];
    p.stacks_required = required;
    p.stacks >= required
}
pub fn hatch_evolve(g: &mut Game, pokemon: Pid, player: Seat) -> Pid {
    hatch_evolve_with_args(g, pokemon, player, EvolveArgs::of(EvolutionType::HATCH))
}
pub(super) fn hatch_evolve_with_args(g: &mut Game, pokemon: Pid, player: Seat, args: EvolveArgs) -> Pid {
    g.world.pokemons[pokemon.0 as usize].stacks = 0.0;
    let evolved = transform(g, pokemon, player, args);
    let p = &g.world.pokemons[pokemon.0 as usize];
    if p.name == Pkm::EGG && p.shiny {
        // player.atlasManager.emera += 1 (AtlasManager belongs to the game-loop port)
        g.world.unsupported("game:atlasManager:emera:hatch");
    }
    evolved
}

// port of mega-evolution.ts:canMegaEvolve(pokemon)
pub fn can_mega_evolve(evolution: Pkm, evolutions: &[Pkm]) -> bool {
    MEGA_PKM.contains(&evolution) || evolutions.iter().any(|e| MEGA_PKM.contains(e))
}

// port of mega-evolution.ts:MegaEvolutionHandler.canEvolve
pub fn mega_can_evolve(g: &mut Game, pokemon: Pid, player: Seat, args: EvolveArgs) -> bool {
    if !g.world.players[player].board.has(pokemon) {
        return false;
    }
    let p = &g.world.pokemons[pokemon.0 as usize];
    can_mega_evolve(p.evolution, &p.evolutions) && args.mega_stone_used
}

// port of mega-evolution.ts:MegaEvolutionHandler.evolve
pub fn mega_evolve(g: &mut Game, pokemon: Pid, player: Seat, args: EvolveArgs) -> Pid {
    transform(g, pokemon, player, args)
}

// port of hatch-time.ts:getHatchTime(pokemon, player)
pub fn get_hatch_time(g: &mut Game, pokemon: Pid, player: Seat) -> f64 {
    crate::models::player::get_hatch_time(&g.world, player, pokemon)
}

// port of placement-evolution-handler.ts canEvolve(pokemon, player, board) / evolve
pub fn placement_can_evolve(g: &mut Game, pokemon: Pid, player: Seat) -> bool {
    let p = &g.world.pokemons[pokemon.0 as usize];
    eligible(g, pokemon, player)
        && p.position_y != 0
        && g.world.players[player].board.keys().into_iter().any(|pid| {
            let r = &g.world.pokemons[pid.0 as usize];
            r.name == Pkm::REMORAID
                && r.position_y != 0
                && (r.position_y - p.position_y)
                    .abs()
                    .max((r.position_x - p.position_x).abs())
                    == 1
        })
}
pub fn placement_evolve(g: &mut Game, pokemon: Pid, player: Seat) -> Pid {
    transform(g, pokemon, player, Default::default())
}

// port of state-evolution-handler.ts canEvolve(pokemon, player, state) / evolve
pub fn state_can_evolve(g: &mut Game, pokemon: Pid, player: Seat) -> bool {
    state_can_evolve_with_args(
        g,
        pokemon,
        player,
        EvolveArgs {
            has_state: true,
            ..Default::default()
        },
    )
}
pub fn state_evolve(g: &mut Game, pokemon: Pid, player: Seat) -> Pid {
    transform(g, pokemon, player, Default::default())
}

// port of count-evolution-handler.ts:canEvolve / canEvolveIfGettingOne
fn count_check(g: &Game, pid: Pid, player: Seat, getting_one: bool) -> bool {
    let p = &g.world.pokemons[pid.0 as usize];
    if !p.has_evolution() {
        return false;
    }
    let mut count = 0.0;
    for other in g.world.players[player].board.keys() {
        let other = &g.world.pokemons[other.0 as usize];
        if p.name == Pkm::BERGMITE && matches!(other.name, Pkm::AVALUGG | Pkm::HISUI_AVALUGG) {
            return false;
        }
        if p.name == other.name {
            count += 1.0;
        }
    }
    let required = crate::data::data()
        .units
        .get(&p.name)
        .and_then(|d| d.number_required)
        .unwrap_or(f64::NAN);
    if getting_one {
        count == required - 1.0
    } else {
        count >= required
    }
}

// port of count-evolution-handler.ts:CountEvolutionHandler.evolve
pub(super) fn count_evolve_with_args(
    g: &mut Game,
    pokemon: Pid,
    player: Seat,
    args: EvolveArgs,
) -> Pid {
    let target = get_evolution(g, pokemon, player, args);
    let name = g.world.pokemons[pokemon.0 as usize].name;
    let required = crate::data::data()
        .units
        .get(&name)
        .and_then(|u| u.number_required)
        .unwrap_or(0.0) as usize;
    let mut coord = None;
    let (mut bench_components, mut bench_complete, mut board_components, mut board_complete) =
        (vec![], vec![], vec![], vec![]);
    let mut copies = vec![];
    for pid in g.world.players[player].board.keys() {
        let p = &g.world.pokemons[pid.0 as usize];
        if p.name != name || copies.len() >= required {
            continue;
        }
        let best = match coord {
            Some((_, y)) => p.position_y > y,
            None => p.position_x != -1,
        };
        if best {
            coord = Some((p.position_x, p.position_y));
        }
        for item in p.items.values() {
            match (ITEM_COMPONENTS.contains(&item), p.position_y == 0) {
                (true, true) => bench_components.push(item),
                (true, false) => board_components.push(item),
                (false, true) => bench_complete.push(item),
                (false, false) => board_complete.push(item),
            }
        }
        g.world.players[player].board.delete(pid);
        copies.push(pid);
    }
    if copies.is_empty() {
        g.unsupported("game:count-evolution-handler:emptyCopies");
        return pokemon;
    }
    let evolved = crate::game::pokemon::factory::create_pokemon_from_name(
        g,
        target,
        crate::game::pokemon::factory::Custom::Player(player),
    );
    crate::models::player::carry_over_permanent_stats(&mut g.world, evolved, &copies);
    crate::models::player::carry_over_changed_abilities(&mut g.world, evolved, &copies, player);
    crate::models::player::carry_over_tera_shards(&mut g.world, evolved, &copies);
    g.world.pokemons[evolved.0 as usize].stacks = g.world.pokemons[pokemon.0 as usize].stacks;
    for (is_component, bench, board) in [
        (false, &mut bench_complete, &mut board_complete),
        (true, &mut bench_components, &mut board_components),
    ] {
        crate::utils::random::shuffle_array(&mut g.world.rng, bench);
        crate::utils::random::shuffle_array(&mut g.world.rng, board);
        for item in board.iter().chain(bench.iter()).copied() {
            let p = &mut g.world.pokemons[evolved.0 as usize];
            let duplicate = if is_component {
                p.items.values().iter().any(|i| ITEM_COMPONENTS.contains(i))
            } else {
                p.items.has(item)
            };
            if duplicate || p.items.size() >= 3 {
                g.world.players[player].items.push(item);
            } else {
                p.items.add(item);
                if item == Item::SHINY_CHARM {
                    p.shiny = true;
                }
            }
        }
    }
    if copies.iter().any(|pid| g.world.pokemons[pid.0 as usize].dishes.size() > 0)
        && !(args.has_state && g.state.phase == crate::game::enums::GamePhaseState::FIGHT)
    {
        let mut dishes = vec![];
        for pid in &copies {
            dishes.extend(g.world.pokemons[pid.0 as usize].dishes.values());
        }
        while crate::game::pokemon::can_eat(g, evolved) {
            let Some(dish) = dishes.pop() else { break };
            if !g.world.pokemons[evolved.0 as usize].dishes.has(dish) {
                g.world.pokemons[evolved.0 as usize].dishes.add(dish);
            }
        }
    }
    if copies
        .iter()
        .any(|pid| g.world.pokemons[pid.0 as usize].supercharged)
    {
        g.world.pokemons[evolved.0 as usize].supercharged = true;
    }
    if let Some((x, y)) = coord {
        let p = &mut g.world.pokemons[evolved.0 as usize];
        p.position_x = x;
        p.position_y = y;
        g.world.players[player].board.set(evolved, ());
    }
    crate::game::pokemon::hooks::on_acquired(g, evolved, player);
    evolved
}

// port of evolution-handler.ts and derived non-count handler evolve methods
pub(super) fn transform(g: &mut Game, pid: Pid, seat: Seat, args: EvolveArgs) -> Pid {
    let name = get_evolution(g, pid, seat, args);
    crate::game::pokemon::factory::transform_pokemon(g, seat, pid, name)
}

// port of stack-, money-, hatch-, placement-, state-evolution-handler.ts:canEvolve (shared guards)
fn eligible(g: &Game, pid: Pid, seat: Seat) -> bool {
    g.world.players[seat].board.has(pid)
}

// port of item-evolution-handler.ts:canEvolve
pub(super) fn item_can_evolve_with_args(
    g: &mut Game,
    pid: Pid,
    seat: Seat,
    args: EvolveArgs,
) -> bool {
    let p = &g.world.pokemons[pid.0 as usize];
    let name = p.name;
    let data = &crate::game::data::game_data().pokemons[name.as_str()];
    let has_trigger = p
        .items
        .values()
        .iter()
        .chain(p.dishes.values().iter())
        .any(|item| {
            data.items_triggering_evolution
                .iter()
                .any(|i| i == item.as_str())
        });
    get_evolution(g, pid, seat, args) != name && has_trigger
}

// port of item-evolution-handler.ts:evolve
pub(super) fn item_evolve_with_args(g: &mut Game, pid: Pid, seat: Seat, args: EvolveArgs) -> Pid {
    let p = &g.world.pokemons[pid.0 as usize];
    let data = &crate::game::data::game_data().pokemons[p.name.as_str()];
    let trigger = p
        .items
        .values()
        .into_iter()
        .find(|it| {
            data.items_triggering_evolution
                .iter()
                .any(|i| i == it.as_str())
        })
        .or(args.item_given);
    transform(
        g,
        pid,
        seat,
        EvolveArgs {
            item_given: trigger,
            ..args
        },
    )
}

// port of state-evolution-handler.ts:canEvolve (pokemon.ts condition closures)
pub(super) fn state_can_evolve_with_args(
    g: &mut Game,
    pid: Pid,
    seat: Seat,
    args: EvolveArgs,
) -> bool {
    if !eligible(g, pid, seat) {
        return false;
    }
    if !args.has_state {
        return false;
    }
    let p = &g.world.pokemons[pid.0 as usize];
    match p.name {
        Pkm::STANTLER => {
            g.world.players[seat].map != p.original_map && g.state.stage_level >= 20.0
        }
        Pkm::TANDEMAUS => g.state.stage_level >= 15.0,
        Pkm::MAUSHOLD_THREE => g.state.stage_level >= 20.0,
        Pkm::TERAPAGOS => false,
        Pkm::CORSOLA => p.death_count > 0.0,
        _ => false,
    }
}

#[cfg(test)]
mod parity_tests {
    use super::*;
    use crate::game::evolution::manager;
    use serde_json::{Value, json};

    fn seat(seed: i32) -> Game {
        let mut g = Game::blank(seed, None);
        crate::models::player::Player::new(&mut g.world, "p", "p", 0.0);
        g.state.players.push(Default::default());
        g
    }

    // Fixture generated by game-parity/evolution/oracle.ts.
    #[test]
    fn evolution_targets_and_merges_match_upstream() {
        let expected: Value =
            serde_json::from_str(include_str!("../../../game-parity/evolution/expected.json"))
                .unwrap();
        let mut g = seat(0);
        for row in expected["targets"].as_array().unwrap() {
            let name = Pkm::parse(row[0].as_str().unwrap()).unwrap();
            let high = row[1].as_bool().unwrap();
            let item_given = row[2].as_str().and_then(Item::parse);
            let pid = crate::game::pokemon::factory::create_pokemon_from_name(
                &mut g,
                name,
                crate::game::pokemon::factory::Custom::Player(0),
            );
            let p = &mut g.world.players[0];
            p.regional_pokemons = if high { Pkm::ALL.to_vec() } else { vec![] };
            p.map = "town".into();
            p.board = Default::default();
            p.board.set(pid, ());
            for (i, s) in SYNERGY_ARRAY.iter().enumerate() {
                p.synergies.set(*s, if high { i as f64 } else { 0.0 });
            }
            p.effects.clear();
            if high {
                p.effects.add(EffectEnum::MAX_ILLUMINATION);
            }
            let pk = &mut g.world.pokemons[pid.0 as usize];
            pk.position_x = if high { 3 } else { 0 };
            pk.position_y = if high { 2 } else { 3 };
            pk.death_count = if high { 7.0 } else { 1.0 };
            let kind = EvolutionType::parse(&g.world.pokemons[pid.0 as usize].evolution_rule);
            let target = manager::get_evolution(
                &mut g,
                pid,
                0,
                EvolveArgs {
                    kind,
                    item_given,
                    mega_stone_used: row[4].as_bool().unwrap(),
                    ..Default::default()
                },
            );
            assert_eq!(target.as_str(), row[3].as_str().unwrap(), "input {row}");
        }
        for row in expected["merges"].as_array().unwrap() {
            let name = Pkm::parse(row["name"].as_str().unwrap()).unwrap();
            let variant = row["variant"].as_i64().unwrap();
            let mut g = seat(888 + variant as i32);
            let mut ids = vec![];
            for i in 0..row["n"].as_u64().unwrap() as usize {
                let pid = crate::game::pokemon::factory::create_pokemon_from_name(
                    &mut g,
                    name,
                    crate::game::pokemon::factory::Custom::Player(0),
                );
                let unit = &mut g.world.pokemons[pid.0 as usize];
                unit.position_x = (i % 8) as i32;
                unit.position_y = if variant == 0 { 0 } else { (i % 3 + 1) as i32 };
                if variant == 1 {
                    for item in [
                        [Item::SHINY_CHARM, Item::MAGNET],
                        [Item::UPGRADE, Item::SHINY_CHARM],
                        [Item::SCOPE_LENS, Item::MAGNET],
                    ][i % 3]
                    {
                        unit.items.add(item);
                    }
                    unit.dishes.add(Item::SWEET_APPLE);
                    unit.atk += i as f64;
                    unit.max_hp += 2.0 * i as f64;
                    unit.stacks = 3.0;
                    unit.supercharged = i == 1;
                }
                if variant >= 3 {
                    unit.tm = [Ability::RAGE, Ability::RETURN, Ability::DEFAULT][i % 3];
                }
                if variant == 4 && i == 1 {
                    unit.skill = Ability::BLOOM_DOOM;
                    unit.types.add(Synergy::STEEL);
                    unit.types.add(Synergy::STELLAR);
                }
                g.world.players[0].board.set(pid, ());
                ids.push(pid);
            }
            let args = EvolveArgs {
                kind: Some(EvolutionType::COUNT),
                evolution_override: (name == Pkm::BURMY_PLANT && variant == 2)
                    .then_some(Pkm::MOTHIM),
                ..Default::default()
            };
            let draws = g.world.rng.calls;
            let uuid = g.world.uuid_counter;
            let evolved = manager::evolve(&mut g, ids[0], 0, args);
            let u = &g.world.pokemons[evolved.0 as usize];
            for (k, actual) in [
                ("pkm", json!(u.name.as_str())),
                ("x", json!(u.position_x)),
                ("y", json!(u.position_y)),
                (
                    "items",
                    json!(
                        u.items
                            .values()
                            .iter()
                            .map(|i| i.as_str())
                            .collect::<Vec<_>>()
                    ),
                ),
                (
                    "dishes",
                    json!(
                        u.dishes
                            .values()
                            .iter()
                            .map(|i| i.as_str())
                            .collect::<Vec<_>>()
                    ),
                ),
                (
                    "bench",
                    json!(
                        g.world.players[0]
                            .items
                            .iter()
                            .map(|i| i.as_str())
                            .collect::<Vec<_>>()
                    ),
                ),
                ("supercharged", json!(u.supercharged)),
                ("skill", json!(u.skill.as_str())),
                ("tm", json!(u.tm.as_str())),
                (
                    "types",
                    json!(u.types.values().iter().map(|t| t.as_str()).collect::<Vec<_>>()),
                ),
                ("shiny", json!(u.shiny)),
                ("titles", json!(g.world.players[0].titles)),
                ("draws", json!(g.world.rng.calls - draws)),
                ("ids", json!(g.world.uuid_counter - uuid)),
            ] {
                assert_eq!(actual, row[k], "{k} {row}");
            }
            for (k, v) in [("maxHP", u.max_hp), ("atk", u.atk), ("stacks", u.stacks), ("maxPP", u.max_pp)] {
                assert_eq!(v, row[k].as_f64().unwrap(), "{k} {row}");
            }
            assert!(
                g.world.unsupported_features.is_empty(),
                "{:?}",
                g.world.unsupported_features
            );
        }
    }
    #[test]
    fn mega_evolutions_match_upstream() {
        let expected: Value =
            serde_json::from_str(include_str!("../../../game-parity/evolution/expected.json"))
                .unwrap();
        for row in expected["megas"].as_array().unwrap() {
            let name = Pkm::parse(row["name"].as_str().unwrap()).unwrap();
            let mut g = seat(77);
            for (i, s) in SYNERGY_ARRAY.iter().enumerate() {
                g.world.players[0].synergies.set(*s, (i % 5) as f64);
            }
            let pid = crate::game::pokemon::factory::create_pokemon_from_name(
                &mut g,
                name,
                crate::game::pokemon::factory::Custom::Player(0),
            );
            let u = &mut g.world.pokemons[pid.0 as usize];
            u.position_x = 2;
            u.position_y = 2;
            u.items.add(Item::MAGNET);
            u.atk += 3.0;
            u.tm = Ability::RAGE;
            g.world.players[0].board.set(pid, ());
            let (draws, uuid) = (g.world.rng.calls, g.world.uuid_counter);
            let mut args = EvolveArgs::of(EvolutionType::MEGA);
            let without = manager::can_evolve(&mut g, pid, 0, args);
            args.mega_stone_used = true;
            let evolved = manager::try_evolve(&mut g, pid, 0, args);
            let u = evolved.map(|e| g.world.pokemons[e.0 as usize].clone());
            let pl = &g.world.players[0];
            for (k, actual) in [
                ("without", json!(without)),
                ("pkm", json!(u.as_ref().map(|u| u.name.as_str()))),
                ("atk", json!(u.as_ref().map(|u| u.atk))),
                ("maxHP", json!(u.as_ref().map(|u| u.max_hp))),
                ("skill", json!(u.as_ref().map(|u| u.skill.as_str()))),
                (
                    "items",
                    json!(u.as_ref().map(|u| u.items.values().iter().map(|i| i.as_str()).collect::<Vec<_>>())),
                ),
                ("bench", json!(pl.items.iter().map(|i| i.as_str()).collect::<Vec<_>>())),
                (
                    "board",
                    json!(pl.board.keys().iter().map(|p| g.world.pokemons[p.0 as usize].name.as_str()).collect::<Vec<_>>()),
                ),
                ("draws", json!(g.world.rng.calls - draws)),
                ("ids", json!(g.world.uuid_counter - uuid)),
            ] {
                let want = &row[k];
                let same = match (actual.as_f64(), want.as_f64()) {
                    (Some(a), Some(b)) => a == b,
                    _ => &actual == want,
                };
                assert!(same, "{name:?} {k}: {actual} vs {want}");
            }
        }
    }

    #[test]
    fn acquire_and_sell_hooks_match_upstream() {
        let expected: Value =
            serde_json::from_str(include_str!("../../../game-parity/evolution/expected.json"))
                .unwrap();
        for row in expected["hooks"].as_array().unwrap() {
            let name = Pkm::parse(row["name"].as_str().unwrap()).unwrap();
            let mut g = seat(0);
            g.world.players[0].map = "AmpPlains".to_string();
            let pid = crate::game::pokemon::factory::create_pokemon_from_name(
                &mut g,
                name,
                crate::game::pokemon::factory::Custom::Player(0),
            );
            let u = &mut g.world.pokemons[pid.0 as usize];
            u.position_x = 0;
            u.position_y = 0;
            for item in [
                Item::SIRUPY_APPLE,
                Item::AUSPICIOUS_ARMOR,
                Item::SCROLL_OF_DARKNESS,
            ] {
                u.items.add(item);
                u.dishes.add(item);
            }
            let pl = &mut g.world.players[0];
            pl.board.set(pid, ());
            pl.items = vec![
                Item::TEAL_MASK,
                Item::METEORITE,
                Item::MALICIOUS_ARMOR,
                Item::VANILLA_FLAVOR,
                Item::SCROLL_OF_WATERS,
            ];
            for pid in &pl.flower_pots {
                g.world.pokemons[pid.0 as usize].evolution = Pkm::DEFAULT;
            }
            let before = (g.world.rng.calls, g.world.uuid_counter);
            for phase in ["acquired", "sold"] {
                if phase == "acquired" {
                    crate::game::pokemon::hooks::on_acquired(&mut g, pid, 0);
                } else {
                    g.world.players[0].board.delete(pid);
                    crate::game::pokemon::hooks::after_sell(&mut g, pid, 0);
                }
                let u = &g.world.pokemons[pid.0 as usize];
                let pl = &g.world.players[0];
                let items =
                    |items: Vec<Item>| json!(items.iter().map(|i| i.as_str()).collect::<Vec<_>>());
                for (k, v) in [
                    ("items", items(pl.items.clone())),
                    ("held", items(u.items.values())),
                    ("dishes", items(u.dishes.values())),
                    ("titles", json!(pl.titles)),
                    (
                        "effects",
                        json!(
                            pl.effects
                                .values()
                                .iter()
                                .map(|e| e.as_str())
                                .collect::<Vec<_>>()
                        ),
                    ),
                    (
                        "board",
                        json!(
                            pl.board
                                .keys()
                                .iter()
                                .map(|pid| g.world.pokemons[pid.0 as usize].name.as_str())
                                .collect::<Vec<_>>()
                        ),
                    ),
                    (
                        "map",
                        json!((name == Pkm::STANTLER).then_some(&u.original_map)),
                    ),
                    ("draws", json!(g.world.rng.calls - before.0)),
                    ("ids", json!(g.world.uuid_counter - before.1)),
                ] {
                    assert_eq!(v, row[phase][k], "{name:?} {phase} {k}");
                }
                for (k, v) in [
                    ("hp", u.hp),
                    ("atk", u.atk),
                    ("maxHP", u.max_hp),
                    ("stacks", u.stacks),
                ] {
                    assert_eq!(v, row[phase][k].as_f64().unwrap(), "{name:?} {phase} {k}");
                }
                assert!(
                    g.world.unsupported_features.is_empty(),
                    "{:?}",
                    g.world.unsupported_features
                );
            }
        }
    }
}
