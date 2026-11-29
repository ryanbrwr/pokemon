//! port of core/abilities/boomburst.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct BoomBurstStrategy;

impl AbilityStrategy for BoomBurstStrategy {
    // port of boomburst.ts:BoomBurstStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        // Deal 60 special damage to all adjacent units including allies
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[60.0, 60.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        let (x, y) = (sim[pokemon].position_x, sim[pokemon].position_y);
        for cell in sim.board.get_adjacent_cells(x, y, false) {
            if let Some(v) = cell.value {
                v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                status::trigger_flinch(sim, v, 4000.0, Some(pokemon));
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BOOMBURST, BoomBurstStrategy);
}
