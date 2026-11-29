//! port of core/effects/passives.ts:PassiveEffects[Passive.MANAPHY] (spawnPhioneFromAquaEggOnSimulationStartEffect)
use crate::core::simulation::Simulation;
use crate::effects::passives::{add_pokemon_played, PassiveRegistry};
use crate::effects::{EffectDecl, OnSimulationStartEffect, Origin};
use crate::enums::*;
use crate::models::pokemon_factory::create_pokemon_from_name;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::MANAPHY, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:MANAPHY/0", || {
        OnSimulationStartEffect::new(Some(Origin::Passive(Passive::MANAPHY)), |sim, args| {
            let entity = args.entity;
            if sim[entity].items.has(Item::AQUA_EGG) {
                entity.remove_item(sim, Item::AQUA_EGG, false);
                let team = sim[entity].team;
                let coord = sim.get_closest_free_cell_to_pokemon_entity(entity, Some(team));
                if let Some((x, y)) = coord {
                    let phione = create_pokemon_from_name(sim, Pkm::PHIONE);
                    if let Some(p) = args.player {
                        add_pokemon_played(sim, p, Pkm::PHIONE);
                    }
                    sim.add_pokemon(phione, x, y, team, true, false);
                }
            }
        })
    }))]
}
