//! Bit-exact Rust port of the Pokémon Auto Chess combat simulator (upstream rev 5fb68163).
//! See PORTING.md for the conventions used throughout.
#![allow(clippy::too_many_arguments, clippy::needless_range_loop, non_camel_case_types)]

pub mod abilities;
pub mod core;
pub mod data;
pub mod effects;
pub mod enums;
pub mod formation;
pub mod lineup;
pub mod game;
pub mod js;
pub mod models;
pub mod trace;
pub mod utils;

pub mod policy;

pub mod training;

pub mod worker;
