pub mod distance;
pub mod orientation;
pub mod pathfind;
pub mod random;
pub mod weather;

use crate::models::pokemon::Pokemon;

// port of utils/board.ts:isOnBench
pub fn is_on_bench_y(position_y: i32) -> bool {
    position_y == 0
}

// port of utils/board.ts:isOnBench (board Pokemon)
pub fn is_on_bench(p: &Pokemon) -> bool {
    p.position_y == 0
}
