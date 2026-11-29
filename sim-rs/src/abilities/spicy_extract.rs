//! port of core/abilities/spicy-extract.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;
use crate::models::status;
use crate::utils::distance::distance_e;

pub struct SpicyExtractStrategy;

impl AbilityStrategy for SpicyExtractStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of spicy-extract.ts:SpicyExtractStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        // Make 1/2/3 closest allies RAGE for [2,SP] seconds
        let nb_allies = by_stars(&[1.0, 2.0, 3.0, 6.0], sim[pokemon].stars, 6.0);
        let p = &sim[pokemon];
        let rage_duration = 2000.0 * (1.0 + p.ap / 100.0) * if crit { 1.0 + (p.crit_power - 1.0) } else { 1.0 };
        let (px, py, team) = (p.position_x, p.position_y, p.team);
        let mut allies: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|c| *c != pokemon && sim[*c].team == team && sim[*c].hp > 0.0).collect();
        allies.sort_by(|a, b| {
            let da = distance_e(sim[*a].position_x, sim[*a].position_y, px, py);
            let db = distance_e(sim[*b].position_x, sim[*b].position_y, px, py);
            (da - db).partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
        });
        let n = if nb_allies > 0.0 { nb_allies as usize } else { 0 };
        allies.truncate(n);
        for ally in allies {
            status::trigger_rage(sim, ally, rage_duration);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SPICY_EXTRACT, SpicyExtractStrategy);
}
