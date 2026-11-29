//! port of core/effects/passives.ts:PassiveEffects[Passive.SYNCHRO] (`() => new SynchroEffect()`)
use crate::core::simulation::Simulation;
use crate::effects::passives::{periodic, PassiveRegistry};
use crate::effects::{EffectDecl, Origin};
use crate::enums::*;
use crate::models::status;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::SYNCHRO, decls);
}

fn decls(_sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::factory(|_sim| {
        periodic("SynchroEffect", Some(Origin::Passive(Passive::SYNCHRO)), 3000.0, |sim, pokemon, _this| {
            if sim[pokemon].status.burn {
                if let Some(o) = sim[pokemon].status.burn_origin {
                    status::trigger_burn(sim, o, 3000.0, Some(pokemon));
                }
            }
            if sim[pokemon].status.poison_stacks != 0.0 && !sim[pokemon].status.poison_stacks.is_nan() {
                if let Some(o) = sim[pokemon].status.poison_origin {
                    status::trigger_poison(sim, o, 3000.0, Some(pokemon));
                }
            }
            if sim[pokemon].status.wound {
                if let Some(o) = sim[pokemon].status.wound_origin {
                    status::trigger_wound(sim, o, 3000.0, Some(pokemon));
                }
            }
            if sim[pokemon].status.silence {
                if let Some(o) = sim[pokemon].status.silence_origin {
                    status::trigger_silence(sim, o, 3000.0, Some(pokemon));
                }
            }
        })
    })]
}
