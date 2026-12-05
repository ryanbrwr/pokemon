//! port of core/abilities/sheer-cold.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType, Synergy};
use crate::js::{at_least, by_stars};

pub struct SheerColdStrategy;

impl AbilityStrategy for SheerColdStrategy {
    // port of sheer-cold.ts:SheerColdStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let mut execute_chance = by_stars(&[0.1, 0.2, 0.3, 0.6], sim[pokemon].stars, 0.6) * (1.0 + at_least(0.0, (sim[pokemon].hp - sim[target].hp) / sim[target].hp));
        if target.has_synergy(sim, Synergy::ICE) {
            execute_chance = 0.0;
        } else if sim[target].status.freeze {
            execute_chance = 1.0;
        }
        let mut damage = by_stars(&[50.0, 100.0, 200.0, 400.0], sim[pokemon].stars, 400.0);
        if sim.chance(execute_chance, Some(pokemon)) {
            damage = 9999.0;
        }
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SHEER_COLD, SheerColdStrategy);
}
