//! port of core/abilities/gold-rush.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::player;

pub struct GoldRushStrategy;

impl AbilityStrategy for GoldRushStrategy {
    // port of gold-rush.ts:GoldRushStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let gold_damage = match pokemon.player(sim) {
            Some(p) if sim.players[p].money != 0.0 && !sim.players[p].money.is_nan() => sim.players[p].money,
            _ => 0.0,
        };
        let stars = sim[pokemon].stars;
        let damage = by_stars(&[20.0, 20.0, 20.0, 50.0], stars, 50.0) + gold_damage * by_stars(&[1.0, 1.0, 1.0, 3.0], stars, 3.0);
        if let Some(p) = pokemon.player(sim) {
            player::add_money(sim, p, 2.0, true, Some(pokemon));
        }
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::GOLD_RUSH, GoldRushStrategy);
}
