//! port of core/abilities/hyper-voice.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct HyperVoiceStrategy;

impl AbilityStrategy for HyperVoiceStrategy {
    // port of hyper-voice.ts:HyperVoiceStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[25.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        let confusion_duration = by_stars(&[1000.0, 2000.0, 3000.0, 6000.0], sim[pokemon].stars, 6000.0);
        let row = sim[target].position_y;
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(tg) = sim.board.get_entity_on_cell(x, y) {
                    if sim[pokemon].team != sim[tg].team && row == y {
                        tg.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        if sim.chance(0.3, Some(pokemon)) {
                            status::trigger_confusion(sim, tg, confusion_duration, Some(pokemon), false);
                        }
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HYPER_VOICE, HyperVoiceStrategy);
}
