//! port of utils/board.ts (bench/board slots, team size), utils/array.ts, utils/schemas.ts
//! helpers that game code needs. Owner: batch `room` (small; others may only call these).
//! utils/random.ts and utils/number.ts are core (`crate::utils::random`, `crate::js`).

use crate::enums::SpecialGameRule;
use crate::game::{Game, Seat};

/// SHOP_SIZE etc. (config/game/shop.ts)
pub const SHOP_SIZE: usize = 6;

// port of board.ts:isOnBench(pokemon)
pub fn is_on_bench(g: &Game, pokemon: crate::models::pokemon::Pid) -> bool {
    g.world.pokemons[pokemon.0 as usize].position_y == 0
}

// port of board.ts:isPositionEmpty(x, y, board)
pub fn is_position_empty(g: &Game, player: Seat, x: i32, y: i32) -> bool {
    crate::models::player::get_pokemon_at(&g.world, player, x, y).is_none()
}

// port of board.ts:getFirstAvailablePositionInBench(board) -> x on row 0
pub fn get_first_available_position_in_bench(g: &Game, player: Seat) -> Option<i32> {
    (0..8).find(|x| is_position_empty(g, player, *x, 0))
}

// port of board.ts:getFirstAvailablePositionOnBoard(board, range)
pub fn get_first_available_position_on_board_range(
    g: &Game,
    player: Seat,
    range: f64,
) -> Option<(i32, i32)> {
    // switch (Math.min(range, 3)): 2 -> [2,1,3], 3 -> [1,2,3], default -> [3,2,1]
    let m = crate::js::min(range, 3.0);
    let rows: [i32; 3] = if m == 2.0 {
        [2, 1, 3]
    } else if m == 3.0 {
        [1, 2, 3]
    } else {
        [3, 2, 1]
    };
    for y in rows {
        for x in 0..8 {
            if is_position_empty(g, player, x, y) {
                return Some((x, y));
            }
        }
    }
    None
}

// port of board.ts:getFirstAvailablePositionOnBoard(board, maxTeamSize)
// NOTE: upstream's second parameter is the unit's `range`; this signature predates that. Callers
// should use `get_first_available_position_on_board_range`. Kept as range = 1 (default branch).
pub fn get_first_available_position_on_board(g: &mut Game, player: Seat) -> Option<(i32, i32)> {
    get_first_available_position_on_board_range(g, player, 1.0)
}

// port of board.ts:getFreeSpaceOnBench(board)
pub fn get_free_space_on_bench(g: &mut Game, player: Seat) -> f64 {
    free_space_on_bench(g, player)
}

/// `getFreeSpaceOnBench` on a shared borrow.
pub fn free_space_on_bench(g: &Game, player: Seat) -> f64 {
    (0..8)
        .filter(|x| is_position_empty(g, player, *x, 0))
        .count() as f64
}

// port of board.ts:getMaxTeamSize(playerLevel, specialGameRule)
pub fn get_max_team_size(
    g: &mut Game,
    player_level: f64,
    special_game_rule: Option<SpecialGameRule>,
) -> f64 {
    max_team_size(player_level, special_game_rule)
}

/// `getMaxTeamSize` without the game borrow.
pub fn max_team_size(player_level: f64, special_game_rule: Option<SpecialGameRule>) -> f64 {
    if special_game_rule == Some(SpecialGameRule::CROWDED) {
        return player_level + 3.0;
    }
    player_level
}

// port of array.ts:removeInArray(arr, el) (first occurrence)
pub fn remove_in_array<T: PartialEq>(arr: &mut Vec<T>, el: &T) -> bool {
    if let Some(i) = arr.iter().position(|x| x == el) {
        arr.remove(i);
        true
    } else {
        false
    }
}

// port of array.ts:count(arr, el)
pub fn count<T: PartialEq>(arr: &[T], el: &T) -> f64 {
    arr.iter().filter(|x| *x == el).count() as f64
}

// port of array.ts:deduplicateArray(arr) (first occurrence kept, order preserved)
pub fn deduplicate_array<T: PartialEq + Clone>(arr: &[T]) -> Vec<T> {
    let mut out: Vec<T> = vec![];
    for x in arr {
        if !out.contains(x) {
            out.push(x.clone());
        }
    }
    out
}

// port of array.ts:sum(arr) (left fold from 0, JS addition order)
pub fn sum(arr: &[f64]) -> f64 {
    arr.iter().fold(0.0, |a, b| a + b)
}

// port of array.ts:range(start, end) (inclusive)
pub fn range(start: f64, end: f64) -> Vec<f64> {
    let n = (end - start + 1.0).max(0.0) as usize;
    (0..n).map(|i| i as f64 + start).collect()
}

#[cfg(test)]
mod parity_tests {
    use super::*;
    use crate::enums::Pkm;
    use crate::models::player::Player;
    use crate::models::pokemon_factory::create_pokemon_from_name;
    use serde_json::{Value, json};

    #[test]
    fn board_helpers_match_upstream() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../../game-parity/room/board-cases.json")).unwrap();
        for (i, case) in cases.into_iter().enumerate() {
            let mut g = Game::default();
            let seat = Player::pseudo(&mut g.world, "seat", &[]);
            for m in case["mons"].as_array().unwrap() {
                let pid = create_pokemon_from_name(&mut g.world, Pkm::DITTO);
                let pk = &mut g.world.pokemons[pid.0 as usize];
                pk.position_x = m["positionX"].as_i64().unwrap() as i32;
                pk.position_y = m["positionY"].as_i64().unwrap() as i32;
                g.world.players[seat].board.set(pid, ());
            }
            assert_eq!(Some(free_space_on_bench(&g, seat)), case["free"].as_f64());
            assert_eq!(
                json!(get_first_available_position_in_bench(&g, seat)),
                case["bench"]
            );
            for (j, range) in [0.0, 1.0, 2.0, 2.5, 3.0, 4.0].into_iter().enumerate() {
                assert_eq!(
                    json!(get_first_available_position_on_board_range(&g, seat, range)),
                    case["field"][j]
                );
            }
            let rule = (i % 2 == 1).then_some(SpecialGameRule::CROWDED);
            assert_eq!(
                Some(max_team_size(i as f64, rule)),
                case["maxTeam"].as_f64()
            );
        }
    }
}
