//! port of core/abilities/psystrike-x.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct PsystrikeXStrategy;

impl AbilityStrategy for PsystrikeXStrategy {
    // port of psystrike-x.ts:PsystrikeXStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[4.0, 4.0, 4.0, 4.0, 8.0], sim[pokemon].stars, f64::NAN) * sim[pokemon].atk;
        let death = target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true).death;
        if !death {
            let tc = sim.board.get_teleportation_cell(sim[target].position_x, sim[target].position_y, Some(sim[target].team));
            if let Some(c) = tc {
                target.move_to(sim, c.x, c.y, true);
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PSYSTRIKE_X, PsystrikeXStrategy);
}
