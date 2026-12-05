//! port of core/effects/passives.ts:PassiveEffects[Passive.MITOSIS]
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnDeathEffect};
use crate::enums::*;
use crate::js;
use crate::models::pokemon_factory::create_pokemon_from_name_custom;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::MITOSIS, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:MITOSIS/0", || {
        OnDeathEffect::new(None, |sim, args| {
            let pokemon = args.pokemon;
            let name = sim[pokemon].name;
            // Object.values(Pkm).find(...) — Pkm is declared in alphabetical order, like Pkm::ALL
            let prevolution = Pkm::ALL.iter().copied().find(|pkm| {
                crate::data::data().units.get(pkm).is_some_and(|d| d.evolution == name || d.evolutions.contains(&name))
            });
            if let Some(prevolution) = prevolution {
                for _ in 0..2 {
                    let team = sim[pokemon].team;
                    let free_cell = sim.get_closest_free_cell_to_pokemon_entity(pokemon, Some(team));
                    if let Some((x, y)) = free_cell {
                        let shiny = sim[pokemon].shiny;
                        let copy = create_pokemon_from_name_custom(sim, prevolution, shiny, "Normal");
                        let entity = sim.add_pokemon(copy, x, y, team, true, false);
                        sim[entity].pp = js::floor(sim[pokemon].pp / 2.0);
                    }
                }
            }
        })
    }))]
}
