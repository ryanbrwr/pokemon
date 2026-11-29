//! port of core/abilities/sludge.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::board;
use crate::enums::Ability;
use crate::js::{self, by_stars};
use crate::models::status;

pub struct SludgeStrategy;

impl AbilityStrategy for SludgeStrategy {
    // port of sludge.ts:SludgeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let nb_stacks = by_stars(&[2.0, 3.0, 4.0, 8.0], sim[pokemon].stars, 8.0);
        let duration = js::round(
            by_stars(&[3000.0, 3000.0, 3000.0, 10000.0], sim[pokemon].stars, 10000.0)
                * (1.0 + sim[pokemon].ap / 100.0)
                * if crit { sim[pokemon].crit_power } else { 1.0 },
        );
        let cells = board::get_cells_in_front(sim, pokemon, target, 1);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[pokemon].team != sim[v].team {
                    let mut i = 0.0;
                    while i < nb_stacks {
                        status::trigger_poison(sim, v, duration, Some(pokemon));
                        i += 1.0;
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SLUDGE, SludgeStrategy);
}
