//! port of core/abilities/zing-zap.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct ZingZapStrategy;

impl AbilityStrategy for ZingZapStrategy {
    // port of zing-zap.ts:ZingZapStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 60.0, 90.0, 180.0], sim[pokemon].stars, 180.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        status::trigger_flinch(sim, target, 3000.0, Some(pokemon));
        if sim[target].status.paralysis {
            let shield = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
            pokemon.add_shield(sim, shield, pokemon, 1.0, crit);
        }
        let (px, py, tx, ty) = (sim[pokemon].position_x, sim[pokemon].position_y, sim[target].position_x, sim[target].position_y);
        let orientation = board::orientation(sim, px, py, tx, ty, pokemon, None);
        if let Some((x, y)) = sim.board.get_knock_back_place(tx, ty, orientation) {
            pokemon.move_to(sim, x, y, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ZING_ZAP, ZingZapStrategy);
}
