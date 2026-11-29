//! port of core/abilities/multi-attack.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct MultiAttackStrategy;

impl AbilityStrategy for MultiAttackStrategy {
    // port of multi-attack.ts:MultiAttackStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let mut synergy_levels_count = 0.0;
        if let Some(player) = pokemon.player(sim) {
            for t in sim[pokemon].types.values() {
                synergy_levels_count += sim.players[player].synergy(t);
            }
        }
        let damage = by_stars(&[7.0, 10.0, 13.0, 20.0], sim[pokemon].stars, 20.0) * synergy_levels_count;
        for cell in pokemon.adjacent_cells(sim) {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MULTI_ATTACK, MultiAttackStrategy);
}
