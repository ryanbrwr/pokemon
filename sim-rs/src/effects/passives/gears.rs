//! port of core/effects/passives.ts:PassiveEffects[Passive.GEARS]
use crate::core::simulation::Simulation;
use crate::effects::passives::{periodic, PassiveRegistry};
use crate::effects::{EffectDecl, OnSimulationStartEffect, Origin};
use crate::enums::*;
use crate::js;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::GEARS, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:GEARS/0", || {
        OnSimulationStartEffect::new(Some(Origin::Passive(Passive::GEARS)), |sim, args| {
            let entity = args.entity;
            let interval = js::by_stars(&[3000.0, 2000.0, 1000.0], sim[entity].stars, 1000.0);
            for cell in sim.board.for_each_cell() {
                if let Some(pkm) = cell.value {
                    if sim[pkm].team == sim[entity].team {
                        let e = periodic("PeriodicEffect", Some(Origin::Passive(Passive::GEARS)), interval, move |sim, pokemon, _this| {
                            if sim[entity].hp > 0.0 {
                                pokemon.add_speed(sim, 1.0, pokemon, 0.0, false, false);
                            }
                        });
                        sim[pkm].effects_set.add(e);
                    }
                }
            }
        })
    }))]
}
