//! Lab Atlas policy (v7, stage >= 20): spend every Emera on the first unlockable node in
//! AtlasTree.nodes declaration order. Same rule as the TypeScript lab's `TrainingRoom.spendAtlas`
//! (full-match), so Rust and TS lab games make the same Atlas choices.
use crate::game::atlas::{STAGE_ATLAS_UNLOCKED, can_unlock_node, node_ids, unlock_node};
use crate::game::{Game, Seat};

pub fn choice(g: &mut Game, seat: Seat) -> Option<&'static str> {
    if g.state.game_finished || g.state.stage_level < STAGE_ATLAS_UNLOCKED {
        return None;
    }
    node_ids().into_iter().find(|id| can_unlock_node(g, seat, id))
}

pub fn spend(g: &mut Game, seat: Seat) {
    while let Some(id) = choice(g, seat) {
        unlock_node(g, seat, id);
    }
}

pub fn spend_all(g: &mut Game) {
    for seat in 0..g.seats() {
        if g.state.players[seat].alive {
            spend(g, seat);
        }
    }
}
