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

/// `PAC_ATLAS=0` turns the lab Atlas policy off (Emera is never spent), for ablations.
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PAC_ATLAS").as_deref() != Ok("0"))
}

pub fn spend_all(g: &mut Game) {
    if !enabled() {
        return;
    }
    for seat in 0..g.seats() {
        if g.state.players[seat].alive {
            if g.state.players[seat].v7fix & super::v7fix::ATLAS != 0 {
                super::v7fix::spend_atlas(g, seat);
            } else {
                spend(g, seat);
            }
        }
    }
}
