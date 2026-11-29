//! port of core/abilities/fire-blast.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct FireBlastStrategy;

impl AbilityStrategy for FireBlastStrategy {
    // port of fire-blast.ts:FireBlastStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 60.0, 110.0, 220.0], sim[pokemon].stars, 220.0);
        let (tx, ty) = (sim[target].position_x, sim[target].position_y);
        let cells_hit = [(tx, ty), (tx - 1, ty), (tx + 1, ty), (tx, ty + 1), (tx - 1, ty - 1), (tx + 1, ty - 1)];
        for (x, y) in cells_hit {
            if let Some(e) = sim.board.get_entity_on_cell(x, y) {
                if sim[e].team != sim[pokemon].team {
                    e.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FIRE_BLAST, FireBlastStrategy);
}
