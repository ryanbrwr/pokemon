//! port of core/abilities/mach-punch.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct MachPunchStrategy;

impl AbilityStrategy for MachPunchStrategy {
    // port of mach-punch.ts:MachPunchStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[25.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        pokemon.reset_cooldown(sim, 100.0, None);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MACH_PUNCH, MachPunchStrategy);
}
