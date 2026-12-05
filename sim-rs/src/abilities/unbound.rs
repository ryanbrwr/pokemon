//! port of core/abilities/unbound.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::effects::{OnResurrectionEffect, Origin};
use crate::enums::{pkm_index, Ability, Pkm};

pub struct UnboundStrategy;

// port of unbound.ts:UnboundStrategy.transformToHoopaUnbound
fn transform_to_hoopa_unbound(sim: &mut Simulation, pokemon: Eid) {
    sim[pokemon].skill = Ability::HYPERSPACE_FURY;
    pokemon.add_attack(sim, 10.0, pokemon, 0.0, false, false);
    pokemon.add_max_hp(sim, 100.0, pokemon, 0.0, false, false);
    pokemon.to_moving_state(sim);
}

impl AbilityStrategy for UnboundStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of unbound.ts:UnboundStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        sim[pokemon].index = pkm_index(Pkm::HOOPA_UNBOUND).unwrap_or("");
        sim[pokemon].name = Pkm::HOOPA_UNBOUND;
        sim[pokemon].stars += 1.0;
        transform_to_hoopa_unbound(sim, pokemon);
        let e = OnResurrectionEffect::new(Some(Origin::Ability(Ability::UNBOUND)), |sim, args| {
            transform_to_hoopa_unbound(sim, args.pokemon);
        });
        sim[pokemon].effects_set.add(e);
        if let Some(p) = pokemon.player(sim) {
            let s = Pkm::HOOPA_UNBOUND.as_str().to_string();
            if !sim.players[p].pokemons_played.contains(&s) {
                sim.players[p].pokemons_played.push(s);
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::UNBOUND, UnboundStrategy);
}
