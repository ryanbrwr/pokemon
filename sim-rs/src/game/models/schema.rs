//! Constructors of the small schema models whose upstream constructors draw a
//! `crypto.randomUUID()` (the uuid must be taken at the same point as upstream).
//! Owner: batch `player`.

use crate::enums::*;
use crate::game::enums::*;
use crate::game::state::PlayerChoice;
use crate::game::Game;

// port of player-choice.ts:PlayerChoice.constructor({ type, items, pokemons, costs })
pub fn new_player_choice(g: &mut Game, kind: PlayerChoiceType, items: Vec<Item>, pokemons: Vec<PkmProposition>, costs: Vec<f64>) -> PlayerChoice {
    let id = g.next_uuid();
    PlayerChoice { id, kind, items, pokemons, costs, on_choice: None }
}
