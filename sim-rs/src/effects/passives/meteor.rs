//! port of core/effects/passives.ts:PassiveEffects[Passive.METEOR] (MiniorKernelOnAttackEffect)
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnAttackEffect, Origin};
use crate::enums::*;
use crate::js;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::METEOR, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:METEOR/0", || {
        OnAttackEffect::new(Some(Origin::Passive(Passive::METEOR)), |sim, args| {
            let pokemon = args.pokemon;
            let physical_damage = args.physical_damage;
            let Some(target) = args.target else { return };
            let name = sim[pokemon].name;
            if !matches!(name, Pkm::MINIOR_KERNEL_BLUE | Pkm::MINIOR_KERNEL_GREEN | Pkm::MINIOR_KERNEL_RED | Pkm::MINIOR_KERNEL_ORANGE) {
                return;
            }
            let cells = sim.board.get_adjacent_cells(sim[target].position_x, sim[target].position_y, false);
            let team = sim[pokemon].team;
            let mut targets: Vec<_> = cells.iter().filter_map(|c| c.value).filter(|v| sim[*v].team != team).collect();
            targets.push(target);
            let multiplier = js::by_stars(&[1.0, 1.0, 1.0, 2.0], sim[pokemon].stars, 2.0);
            for t in targets {
                let ap = sim[pokemon].ap;
                if sim[pokemon].name == Pkm::MINIOR_KERNEL_BLUE {
                    t.handle_damage(sim, js::ceil(physical_damage * (1.0 + ap / 100.0) * multiplier), AttackType::SPECIAL, Some(pokemon), false, false);
                }
                let ap = sim[pokemon].ap;
                if sim[pokemon].name == Pkm::MINIOR_KERNEL_RED {
                    t.handle_damage(sim, js::ceil(physical_damage * 1.5 * (1.0 + ap / 100.0) * multiplier), AttackType::PHYSICAL, Some(pokemon), false, false);
                }
                let ap = sim[pokemon].ap;
                if sim[pokemon].name == Pkm::MINIOR_KERNEL_ORANGE {
                    t.handle_damage(sim, js::ceil(physical_damage * 0.5 * (1.0 + ap / 100.0) * multiplier), AttackType::TRUE, Some(pokemon), false, false);
                }
            }
            if sim[pokemon].name == Pkm::MINIOR_KERNEL_GREEN {
                for v in cells {
                    if let Some(v) = v.value {
                        if sim[v].team == sim[pokemon].team {
                            v.handle_heal(sim, physical_damage * multiplier, pokemon, 1.0, false);
                        }
                    }
                }
            }
        })
    }))]
}
