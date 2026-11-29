//! port of core/abilities/eerie-spell.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct EerieSpellStrategy;

impl AbilityStrategy for EerieSpellStrategy {
    // port of eerie-spell.ts:EerieSpellStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        let heal_amount = by_stars(&[15.0, 30.0, 45.0, 90.0], sim[pokemon].stars, 90.0);
        let mut visited: Vec<Eid> = vec![]; // Set<id>
        let mut current_target = target;
        for _i in 0..4 {
            if let Some(ct) = current_target {
                if !visited.contains(&ct) {
                    visited.push(ct);
                }
                // Heal allies, damage enemies
                if sim[ct].team == sim[pokemon].team {
                    ct.handle_heal(sim, heal_amount, pokemon, 1.0, crit);
                } else {
                    ct.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
            // Find next target with lowest HP
            let mut candidates: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|c| !visited.contains(c)).collect();
            candidates.sort_by(|a, b| sim[*a].hp.partial_cmp(&sim[*b].hp).unwrap_or(std::cmp::Ordering::Equal));
            current_target = candidates.first().copied();
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::EERIE_SPELL, EerieSpellStrategy);
}
