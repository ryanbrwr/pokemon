//! Inputs and outputs: the decision log the game is driven by (decision.rs, FROZEN) and the
//! per-step state snapshot (snapshot.rs). Formats are shared with sim-rs/game-parity (the TS
//! oracle); see GAME.md §4. Owner of snapshot.rs: batch `io`.
pub mod decision;
pub mod snapshot;
