//! Rust control-plane primitives shared by the fleet and research runners.
pub mod boat;
pub mod process;

pub mod bootstrap;
pub mod daemon;
pub mod remote;

pub mod installer;

pub mod boat_validation;
pub mod live;
mod stream;
