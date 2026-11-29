//! port of core/abilities/teleport.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, EffectEnum};

pub struct TeleportStrategy;

impl AbilityStrategy for TeleportStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of teleport.ts:TeleportStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, _crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, false, prevent); // crit is handled with TELEPORT_NEXT_ATTACK effect
        if let Some(safe) = board::get_fly_away_cell(sim, pokemon) {
            pokemon.move_to(sim, safe.x, safe.y, false);
            sim[pokemon].effects.add(EffectEnum::TELEPORT_NEXT_ATTACK);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TELEPORT, TeleportStrategy);
}
