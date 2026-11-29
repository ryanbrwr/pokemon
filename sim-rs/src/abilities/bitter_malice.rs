//! port of core/abilities/bitter-malice.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{pkm_index, Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct BitterMaliceStrategy;

impl AbilityStrategy for BitterMaliceStrategy {
    // port of bitter-malice.ts:BitterMaliceStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[25.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        let duration = 3000.0;
        let own_index = pkm_index(sim[pokemon].name);
        let is_disguised = Some(sim[pokemon].index) != own_index;
        sim[pokemon].index = own_index.unwrap_or(""); // break the disguise
        let targets: Vec<Eid> = if is_disguised {
            let team = sim[pokemon].team;
            sim.board
                .get_adjacent_cells(sim[target].position_x, sim[target].position_y, true)
                .into_iter()
                .filter_map(|c| c.value)
                .filter(|e| team != sim[*e].team)
                .collect()
        } else {
            vec![target]
        };
        for enemy in targets {
            enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            status::trigger_fatigue(sim, enemy, duration, Some(pokemon), true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BITTER_MALICE, BitterMaliceStrategy);
}
