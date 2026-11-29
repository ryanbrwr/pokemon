//! port of core/effects/passives.ts:PassiveEffects[Passive.DUNSPARCE]
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::effects::passives::{inert, PassiveRegistry};
use crate::effects::{EffectDecl, HookKind, OnAbilityCastEffect};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::DUNSPARCE, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("passive:DUNSPARCE/0", || {
            OnAbilityCastEffect::new(None, |sim, pokemon, _target, _crit| {
                let Some(player) = pokemon.player(sim) else { return };
                let team = sim[pokemon].team;
                let family = pkm_family(sim[pokemon].name);
                let dunsparces_alive: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|e| sim[*e].team == team && pkm_family(sim[*e].name) == family).collect();
                for entity in dunsparces_alive.iter().copied() {
                    entity.add_stack(sim, 1.0);
                }
                if dunsparces_alive.iter().all(|p| sim[*p].is_spawn) {
                    let original = sim.players[player].board.keys().into_iter().find(|p| sim[*p].name == Pkm::DUNSPARCE);
                    if let Some(o) = original {
                        sim[o].stacks += 1.0;
                    }
                }
            })
        })),
        inert(sim, "passive:DUNSPARCE/1", HookKind::OnGroundDigging, "OnGroundDiggingEffect", None),
    ]
}
