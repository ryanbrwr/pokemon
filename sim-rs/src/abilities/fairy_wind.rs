//! port of core/abilities/fairy-wind.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;

pub struct FairyWindStrategy;

impl AbilityStrategy for FairyWindStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of fairy-wind.ts:FairyWindStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let flat_pp_gain = by_stars(&[2.5, 5.0, 10.0, 20.0], sim[pokemon].stars, 20.0);
        let pp_gain_with_ap = flat_pp_gain * (2.0 + sim[pokemon].ap / 100.0);
        for tg in sim.board.entities() {
            if sim[pokemon].team == sim[tg].team && tg != pokemon {
                tg.add_pp(sim, pp_gain_with_ap, pokemon, 0.0, crit);
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FAIRY_WIND, FairyWindStrategy);
}
