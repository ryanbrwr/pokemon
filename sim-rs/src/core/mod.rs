//! port of app/core: the fight engine.
pub mod attacking_state;
pub mod board;
pub mod idle_state;
pub mod move_speed;
pub mod moving_state;
pub mod pokemon_entity;
pub mod pokemon_state;
pub mod room_hooks;
pub mod simulation;
pub mod simulation_command;
pub mod unit_score;

/// config/game/battle.ts & game.ts constants
pub const ARMOR_FACTOR: f64 = 0.05;
pub const BASE_PROJECTILE_SPEED: f64 = 3.0;
pub const DEFAULT_CRIT_CHANCE: f64 = 10.0;
pub const DEFAULT_CRIT_POWER: f64 = 2.0;
pub const DEFAULT_SPEED: f64 = 50.0;
pub const ON_ATTACK_MANA: f64 = 5.0;
pub const MAX_SPEED: f64 = 300.0;
