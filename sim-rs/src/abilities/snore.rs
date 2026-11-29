//! port of core/abilities/snore.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct SnoreStrategy;



impl AbilityStrategy for SnoreStrategy {
    // port of snore.ts:SnoreStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        // Deal [20,40,60,SP] SPECIAL to the 3 enemy Pokémon in front, causing them to FLINCH for 3 seconds.
        let damage = by_stars(&[20.0, 40.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        let team = sim[pokemon].team;
        let targets: Vec<Eid> = board::get_cells_in_front(sim, pokemon, target, 1).into_iter().filter_map(|c| c.value).filter(|v| sim[*v].team != team).collect();
        for v in targets {
            crate::models::status::trigger_flinch_on(sim, v, pokemon, 3000.0, None);
            v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SNORE, SnoreStrategy);
}
