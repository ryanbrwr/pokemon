//! port of core/attack-timings.ts
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::js;
use crate::utils::distance::distance_c;

pub struct AttackTimings {
    pub delay_before_shoot: f64,
    pub travel_time: f64,
    pub attack_duration: f64,
}

// port of attack-timings.ts:getAttackTimings
pub fn get_attack_timings(sim: &Simulation, pokemon: Eid) -> AttackTimings {
    let p = &sim[pokemon];
    let speed_reduction_paralysis = crate::data::paralysis_speed_factor();
    let speed = if p.status.paralysis { p.speed * speed_reduction_paralysis } else { p.speed };
    let attack_duration = 1000.0 / (0.4 + speed * 0.007);
    let delays = crate::data::data().delays.get(p.index);
    // `typeof d === "number" && Number.isFinite(d) ? d : 18`: 0 is kept since v7
    let d = delays.map(|x| x.0).filter(|v| v.is_finite()).unwrap_or(18.0);
    // `delays[index]?.t || 36`: 0 and missing both fall back
    let t = delays.map(|x| x.1).filter(|v| *v != 0.0 && !v.is_nan()).unwrap_or(36.0);
    let delay_before_shoot = js::at_most(attack_duration / 2.0, (attack_duration * d) / t);
    let distance = distance_c(p.target_x, p.target_y, p.position_x, p.position_y) as f64;
    let travel_time = (distance * 1000.0) / (crate::core::BASE_PROJECTILE_SPEED * (1.0 + speed / 100.0));
    AttackTimings { delay_before_shoot, travel_time, attack_duration }
}
