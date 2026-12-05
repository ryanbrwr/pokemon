//! port of core/abilities/decorate.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::pokemon_state;
use crate::core::simulation::Simulation;
use crate::core::unit_score::get_strongest_unit;
use crate::enums::{Ability, Pkm};
use crate::js::by_stars;

pub struct DecorateStrategy;

impl AbilityStrategy for DecorateStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of decorate.ts:DecorateStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let atk_boost = by_stars(&[1.0, 2.0, 3.0, 6.0], sim[pokemon].stars, 6.0);
        let ap_boost = by_stars(&[10.0, 20.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
        let nearest_allies = pokemon_state::get_nearest_allies(sim, pokemon);
        let Some(ally) = get_strongest_unit(sim, &nearest_allies) else { return };
        ally.add_attack(sim, atk_boost, pokemon, 1.0, crit, false);
        ally.add_ability_power(sim, ap_boost, pokemon, 1.0, crit, false);
        match sim[pokemon].name {
            Pkm::ALCREMIE_VANILLA => ally.add_shield(sim, 80.0, pokemon, 1.0, crit),
            Pkm::ALCREMIE_RUBY => ally.add_speed(sim, 40.0, pokemon, 1.0, crit, false),
            Pkm::ALCREMIE_MATCHA => ally.add_max_hp(sim, 60.0, pokemon, 1.0, crit, false),
            Pkm::ALCREMIE_MINT => {
                ally.handle_heal(sim, 40.0, pokemon, 1.0, crit);
                ally.add_special_defense(sim, 15.0, pokemon, 1.0, crit, false);
            }
            Pkm::ALCREMIE_LEMON => {
                ally.add_crit_chance(sim, 30.0, pokemon, 1.0, crit);
                ally.add_crit_power(sim, 30.0, pokemon, 1.0, crit);
            }
            Pkm::ALCREMIE_SALTED => {
                ally.handle_heal(sim, 40.0, pokemon, 1.0, crit);
                ally.add_defense(sim, 15.0, pokemon, 1.0, crit, false);
            }
            Pkm::ALCREMIE_RUBY_SWIRL => ally.add_attack(sim, 10.0, pokemon, 1.0, crit, false),
            Pkm::ALCREMIE_CARAMEL_SWIRL => ally.add_ability_power(sim, 80.0, pokemon, 1.0, crit, false),
            Pkm::ALCREMIE_RAINBOW_SWIRL => ally.add_pp(sim, 30.0, pokemon, 1.0, crit),
            _ => {}
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DECORATE, DecorateStrategy);
}
