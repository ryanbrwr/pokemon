//! port of models/effects.ts:Effects.update(synergies, board). Owner: batch `player`.
//! Already ported in core as part of `update_synergies` (update_effects); this wrapper exists
//! for game callers that run it on its own.

use crate::game::{Game, Seat};

// port of effects.ts:Effects.update
pub fn update(g: &mut Game, player: Seat) {
    crate::models::player::update_effects(&mut g.world, player);
}
