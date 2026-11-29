//! port of core/abilities/lingering-aroma.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::effects::OnAttackReceivedEffect;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::utils::distance::distance_c;

pub struct LingeringAromaStrategy;

impl AbilityStrategy for LingeringAromaStrategy {
    // port of lingering-aroma.ts:LingeringAromaStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let duration = 5000.0;
        let damage = by_stars(&[10.0, 20.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
        let lingering_aroma_effect = OnAttackReceivedEffect::new(None, move |sim, args| {
            let (attacker, pokemon) = (args.attacker, args.pokemon);
            if distance_c(sim[attacker].position_x, sim[attacker].position_y, sim[pokemon].position_x, sim[pokemon].position_y) == 1 {
                attacker.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                attacker.add_pp(sim, -5.0, pokemon, 0.0, false);
            }
        });
        sim[pokemon].effects_set.add(lingering_aroma_effect.clone());
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                sim[pokemon].effects_set.delete(&lingering_aroma_effect);
            },
            duration,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::LINGERING_AROMA, LingeringAromaStrategy);
}
