//! port of matter-js Common (nextId, seeded random, clamp). Owner: batch `matter`.

use crate::game::mini_game::matter::Engine;

// port of Common.nextId (process-global `Common._nextId`, kept on the engine)
pub fn next_id(engine: &mut Engine) -> f64 {
    let id = engine.common_next_id;
    engine.common_next_id += 1.0;
    id
}

// port of Common.random(min, max) / _seededRandom (process-global `Common._seed`)
pub fn random(engine: &mut Engine, min: f64, max: f64) -> f64 {
    engine.common_seed = (engine.common_seed * 9301.0 + 49297.0) % 233280.0;
    min + engine.common_seed / 233280.0 * (max - min)
}

// port of Common.clamp
pub fn clamp(value: f64, min: f64, max: f64) -> f64 {
    if value < min { min } else if value > max { max } else { value }
}
