//! port of core/abilities/entrainment.ts, plus the engine.ts patch the oracle runs under: a
//! target-less cast (inanimate idle cast) runs the base `AbilityStrategy.process` only.
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, Passive};
use crate::js::by_stars;
use crate::utils::distance::distance_c;

pub struct EntrainmentStrategy;

impl AbilityStrategy for EntrainmentStrategy {
    // port of entrainment.ts:EntrainmentStrategy.process (wrapped by engine.ts)
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        let Some(target) = target else {
            // engine.ts: `else AbilityStrategy.prototype.process.call(...)`
            default_process(sim, pokemon, None, crit, prevent);
            return;
        };
        default_process(sim, pokemon, Some(target), crit, prevent);
        let pp_gained = by_stars(&[10.0, 10.0, 10.0, 30.0], sim[pokemon].stars, 30.0);
        pokemon.add_pp(sim, pp_gained, pokemon, 1.0, crit);
        if sim[target].passive == Passive::DESTRUCTION || sim[target].passive == Passive::COCOON_OF_DESTRUCTION {
            return;
        }
        if sim[target].skill != Ability::ENTRAINMENT {
            sim[target].skill = Ability::ENTRAINMENT;
        } else {
            let team = sim[pokemon].team;
            let mut potential: Vec<(i32, i32, Eid)> = sim
                .board
                .for_each_cell()
                .into_iter()
                .filter_map(|c| c.value.map(|v| (c.x, c.y, v)))
                .filter(|(_, _, e)| sim[*e].team != team && sim[*e].hp > 0.0 && sim[*e].passive != Passive::DESTRUCTION && sim[*e].passive != Passive::COCOON_OF_DESTRUCTION && sim[*e].skill != Ability::ENTRAINMENT)
                .collect();
            let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
            potential.sort_by_key(|(x, y, _)| distance_c(px, py, *x, *y));
            if let Some((_, _, e)) = potential.first() {
                sim[*e].skill = Ability::ENTRAINMENT;
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ENTRAINMENT, EntrainmentStrategy);
}
