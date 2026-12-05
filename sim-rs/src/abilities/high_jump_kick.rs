//! port of core/abilities/high-jump-kick.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType, Item};
use crate::js::{at_most, by_stars};

pub struct HighJumpKickStrategy;

impl AbilityStrategy for HighJumpKickStrategy {
    // port of high-jump-kick.ts:HighJumpKickStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[15.0, 30.0, 60.0, 120.0, 240.0], sim[pokemon].stars, 240.0);
        let pp_stolen = at_most(40.0, sim[target].pp);
        if !sim[target].items.has(Item::TWIST_BAND) {
            pokemon.add_pp(sim, pp_stolen, pokemon, 0.0, false);
            target.add_pp(sim, -pp_stolen, pokemon, 0.0, false);
            sim[target].count.mana_burn_count += 1.0;
        }
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::HIGH_JUMP_KICK, HighJumpKickStrategy);
}
