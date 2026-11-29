//! port of core/eggs.ts. Owner: batch `matchmaking`.

use crate::game::{Game, Seat};
use crate::models::pokemon::Pid;

// port of eggs.ts:createRandomEgg(player, shiny)
pub fn create_random_egg(g: &mut Game, player: Seat, shiny: bool) -> Pid {
    crate::models::player::create_random_egg(&mut g.world, player, shiny)
}

// port of eggs.ts:giveRandomEgg(player, shiny = false)
pub fn give_random_egg(g: &mut Game, player: Seat, shiny: bool) -> Option<Pid> {
    crate::models::player::give_random_egg(&mut g.world, player, shiny)
}
