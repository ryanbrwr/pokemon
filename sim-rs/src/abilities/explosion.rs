//! port of core/abilities/explosion.ts (`[Ability.EXPLOSION]: explosionStrategy`)
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType, Item};
use crate::js::by_stars;

pub struct ExplosionStrategy;

impl AbilityStrategy for ExplosionStrategy {
    // port of explosion.ts:ExplosionStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[50.0, 100.0, 200.0, 400.0], sim[pokemon].stars, 400.0);
        let cells = pokemon.adjacent_cells(sim);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[pokemon].team != sim[v].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
        if !sim[pokemon].items.has(Item::PROTECTIVE_PADS) {
            pokemon.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::EXPLOSION, ExplosionStrategy);
}
