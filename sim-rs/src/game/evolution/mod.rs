//! port of core/evolution-logic/* (EvolutionManager + one handler per EvolutionRuleType).
//! Owner: batch `evolution`. The core's `models::player::try_evolve` is the fight-time subset
//! (stack/money); the game uses this full manager everywhere outside fights and from
//! `RoomHooks::check_evolutions_after_pokemon_acquired`. Reuse core
//! `carry_over_permanent_stats` / `transform_pokemon` instead of re-porting them.
pub mod handlers;
pub mod manager;
