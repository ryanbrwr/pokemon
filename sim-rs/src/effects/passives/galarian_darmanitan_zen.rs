//! port of core/effects/passives.ts:PassiveEffects[Passive.GALARIAN_DARMANITAN_ZEN]
//! ([() => new GalarianDarmanitanBurnEffect(), treeEffect])
use crate::core::simulation::Simulation;
use crate::effects::passives::{periodic, tree_effect, PassiveRegistry};
use crate::effects::{EffectDecl, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::GALARIAN_DARMANITAN_ZEN, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::factory(|_sim| {
            periodic("GalarianDarmanitanBurnEffect", Some(Origin::Passive(Passive::GALARIAN_DARMANITAN_ZEN)), 1000.0, |sim, pokemon, _this| {
                if sim[pokemon].name != Pkm::GALARIAN_DARMANITAN_ZEN {
                    return;
                }
                // inflict special damage and burn adjacent enemies
                let crit = sim[pokemon].effects.has(EffectEnum::ABILITY_CRIT) && {
                    let p = sim[pokemon].crit_chance / 100.0;
                    sim.chance(p, Some(pokemon))
                };
                pokemon.handle_heal(sim, 10.0, pokemon, 1.0, crit);
                let damage = 0.25 * sim[pokemon].atk;
                let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
                for cell in cells {
                    if let Some(v) = cell.value {
                        if sim[v].team != sim[pokemon].team {
                            v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                            // `cell.value.status.triggerBurn(2000, pokemon, cell.value)`: target's status, caster as `pkm`
                            crate::models::status::trigger_burn_on(sim, v, pokemon, 2000.0, Some(v));
                        }
                    }
                }
            })
        }),
        EffectDecl::Instance(tree_effect(sim)),
    ]
}
