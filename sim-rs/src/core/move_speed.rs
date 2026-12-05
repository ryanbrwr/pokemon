//! port of core/move-speed.ts
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;

// port of move-speed.ts:getMoveSpeed
pub fn get_move_speed(sim: &Simulation, pokemon: Eid) -> f64 {
    // at 0 speed in normal conditions, the factor should be 0.5; at 100 speed, 1.5
    let p = &sim[pokemon];
    let speed_factor = crate::data::paralysis_speed_factor();
    let speed = if p.status.paralysis { p.speed * speed_factor } else { p.speed };
    0.5 + speed / 100.0
}
