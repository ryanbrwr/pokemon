//! port of core/abilities/cast.ts
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::effects::HookKind;
use crate::enums::*;

// port of cast.ts:castAbility (`AbilityStrategies[ability]` is passed as the Ability key)
pub fn cast_ability(sim: &mut Simulation, ability: Ability, pokemon: Eid, target: Option<Eid>, can_crit: bool, prevent_default_anim: bool) {
    if !pokemon.can_cast(sim) {
        return;
    }
    let strategy = crate::abilities::strategy(ability);
    let mut crit = false;
    if can_crit && (sim[pokemon].effects.has(EffectEnum::ABILITY_CRIT) || strategy.can_crit_by_default()) {
        crit = sim.chance(sim[pokemon].crit_chance / 100.0, Some(pokemon));
    }
    crate::abilities::process(sim, ability, pokemon, target, crit, prevent_default_anim);
    for effect in pokemon.get_effects(sim, HookKind::OnAbilityCast) {
        effect.on_ability_cast(sim, pokemon, target, crit);
    }
}
