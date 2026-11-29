//! port of core/abilities/volt-surge.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::simulation::Simulation;
use crate::effects::{Effect, OnAttackEffect};
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use std::rc::Rc;

pub struct VoltSurgeStrategy;

// port of volt-surge.ts:voltSurgeEffect (module-level shared instance)
fn volt_surge_effect(sim: &mut Simulation) -> Rc<dyn Effect> {
    sim.singleton("abilities:voltSurgeEffect", || {
        OnAttackEffect::new(None, |sim, args| {
            let pokemon = args.pokemon;
            if sim[pokemon].count.attack_count % 3.0 == 0.0 {
                let nb_bounces = 4;
                let damage = by_stars(&[10.0, 20.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
                let enemy_team = if sim[pokemon].team == Team::RED_TEAM { Team::BLUE_TEAM } else { Team::RED_TEAM };
                let closest_enemies = sim.board_get_closest_enemies(sim[pokemon].position_x, sim[pokemon].position_y, enemy_team);
                for i in 0..nb_bounces {
                    match closest_enemies.get(i) {
                        Some(&secondary) => {
                            secondary.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), false, true);
                        }
                        None => break,
                    }
                }
            }
        })
    })
}

impl AbilityStrategy for VoltSurgeStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of volt-surge.ts:VoltSurgeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let hp_gained = by_stars(&[10.0, 20.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
        pokemon.add_max_hp(sim, hp_gained, pokemon, 1.0, crit, false);
        pokemon.add_speed(sim, 20.0, pokemon, 0.0, false, false);
        if !sim[pokemon].status.electric_field {
            sim[pokemon].status.electric_field = true;
        }
        // Add the volt surge effect if it's the first ultimate
        if sim[pokemon].count.ult == 1.0 {
            let e = volt_surge_effect(sim);
            sim[pokemon].effects_set.add(e);
        } else {
            sim[pokemon].cooldown = 0.0; // no cooldown for subsequent ultimates
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::VOLT_SURGE, VoltSurgeStrategy);
}
