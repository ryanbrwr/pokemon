//! port of core/abilities/psycho-boost.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct PsychoBoostStrategy;

impl AbilityStrategy for PsychoBoostStrategy {
    // port of psycho-boost.ts:PsychoBoostStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let damage = by_stars(&[90.0, 120.0, 150.0, 300.0], sim[pokemon].stars, 300.0);
        let tx = sim[target].position_x;
        for position_x in [tx - 1, tx, tx + 1] {
            let ty = sim[target].position_y;
            if let Some(tg) = sim.board.get_entity_on_cell(position_x, ty) {
                if sim[tg].team != sim[pokemon].team {
                    tg.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    pokemon.add_ability_power(sim, -10.0, pokemon, 0.0, false, false);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PSYCHO_BOOST, PsychoBoostStrategy);
}
