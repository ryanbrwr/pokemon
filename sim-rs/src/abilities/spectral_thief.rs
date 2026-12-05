//! port of core/abilities/spectral-thief.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::data::{data, UnitData};
use crate::enums::{Ability, AttackType, Item};
use crate::js::{at_least, by_stars};

pub struct SpectralThiefStrategy;

/// `new PokemonClasses[PkmByIndex[index]](name)` base stats (class field initializers = unit data).
fn base_by_index(index: &str) -> Option<&'static UnitData> {
    crate::enums::pkm_by_index(index).and_then(|p| data().units.get(&p))
}

impl AbilityStrategy for SpectralThiefStrategy {
    // port of spectral-thief.ts:SpectralThiefStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let farthest = board::get_farthest_target_coordinate_available_place(sim, pokemon, false);
        let damage = by_stars(&[30.0, 40.0, 50.0, 100.0], sim[pokemon].stars, 100.0);
        let Some(f) = farthest else { return };
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        pokemon.move_to(sim, f.x, f.y, false);
        let Some(base) = base_by_index(sim[target].index) else {
            return; // logger.error: no class found
        };
        if !sim[target].items.has(Item::TWIST_BAND) {
            let _ = sim.next_uuid(); // `new PkmClass(...)` calls crypto.randomUUID()
            let t = &sim[target];
            let boost_atk = at_least(0.0, t.atk - t.base_atk);
            let boost_speed = at_least(0.0, t.speed - base.speed);
            let boost_def = at_least(0.0, t.def - t.base_def);
            let boost_spe_def = at_least(0.0, t.spe_def - t.base_spe_def);
            let boost_ap = at_least(0.0, t.ap);
            let boost_hp = at_least(0.0, t.max_hp - base.hp);
            let boost_crit_chance = at_least(0.0, t.crit_chance - base.crit_chance);
            let boost_crit_power = at_least(0.0, t.crit_power - base.crit_power) * 100.0;
            let boost_luck = at_least(0.0, t.luck - base.luck);
            target.add_attack(sim, -boost_atk, pokemon, 0.0, false, false);
            target.add_speed(sim, -boost_speed, pokemon, 0.0, false, false);
            target.add_defense(sim, -boost_def, pokemon, 0.0, false, false);
            target.add_special_defense(sim, -boost_spe_def, pokemon, 0.0, false, false);
            target.add_ability_power(sim, -boost_ap, pokemon, 0.0, false, false);
            target.add_max_hp(sim, -boost_hp, pokemon, 0.0, false, false);
            target.add_crit_chance(sim, -boost_crit_chance, pokemon, 0.0, false);
            target.add_crit_power(sim, -boost_crit_power, pokemon, 0.0, false);
            target.add_luck(sim, -boost_luck, pokemon, 0.0, false, false);
            pokemon.add_attack(sim, boost_atk, pokemon, 0.0, false, false);
            pokemon.add_defense(sim, boost_def, pokemon, 0.0, false, false);
            pokemon.add_special_defense(sim, boost_spe_def, pokemon, 0.0, false, false);
            pokemon.add_ability_power(sim, boost_ap, pokemon, 0.0, false, false);
            pokemon.add_speed(sim, boost_speed, pokemon, 0.0, false, false);
            pokemon.add_max_hp(sim, boost_hp, pokemon, 0.0, false, false);
            pokemon.add_crit_chance(sim, boost_crit_chance, pokemon, 0.0, false);
            pokemon.add_crit_power(sim, boost_crit_power, pokemon, 0.0, false);
            pokemon.add_luck(sim, boost_luck, pokemon, 0.0, false, false);
            for item in sim[target].items.values() {
                sim[target].item_stats_stolen.add(crate::core::pokemon_entity::StolenStat::Item(item));
            }
            if sim[target].effects.has(crate::enums::EffectEnum::STONE_EDGE) {
                sim[target].item_stats_stolen.add(crate::core::pokemon_entity::StolenStat::Effect(crate::enums::EffectEnum::STONE_EDGE));
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SPECTRAL_THIEF, SpectralThiefStrategy);
}
