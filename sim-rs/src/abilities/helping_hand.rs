//! port of core/abilities/helping-hand.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, EffectEnum};
use crate::js::by_stars;
use crate::core::simulation_command::SimulationCommand;
use crate::utils::distance::distance_m;

pub struct HelpingHandStrategy;

impl AbilityStrategy for HelpingHandStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of helping-hand.ts:HelpingHandStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let nb_allies_buffed = 2;
        let shield = by_stars(&[30.0, 60.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        let mut allies: Vec<(Eid, i32)> = vec![];
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(cell) = sim.board.get_entity_on_cell(x, y) {
                    if sim[cell].team == sim[pokemon].team && pokemon != cell {
                        let d = distance_m(sim[pokemon].position_x, sim[pokemon].position_y, sim[cell].position_x, sim[cell].position_y);
                        allies.push((cell, d));
                    }
                }
            }
        }
        allies.sort_by_key(|a| a.1);
        for i in 0..nb_allies_buffed {
            if let Some(&(ally, _)) = allies.get(i) {
                sim[ally].effects.add(EffectEnum::DOUBLE_DAMAGE);
                sim[ally].commands.push(SimulationCommand::delayed(
                    move |sim| {
                        sim[ally].effects.delete(EffectEnum::DOUBLE_DAMAGE);
                    },
                    2000.0,
                ));
                ally.add_shield(sim, shield, pokemon, 1.0, crit);
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HELPING_HAND, HelpingHandStrategy);
}
