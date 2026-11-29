//! port of core/effects/dishes.ts:DishEffects[Item.NUTRITIOUS_EGG]
use crate::core::simulation::Simulation;
use crate::effects::dishes::DishRegistry;
use crate::effects::{EffectDecl, OnSpawnEffect};
use crate::enums::Item;

pub fn register(r: &mut DishRegistry) {
    r.add(Item::NUTRITIOUS_EGG, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("dish:NUTRITIOUS_EGG/0", || {
        OnSpawnEffect::new(None, |sim, entity, _player, _is_spawn| {
            // Start the next fight with +50% base ATK, DEF, SPE_DEF and AP
            let (a, d, s) = (sim[entity].base_atk, sim[entity].base_def, sim[entity].base_spe_def);
            entity.add_attack(sim, 0.5 * a, entity, 0.0, false, false);
            entity.add_defense(sim, 0.5 * d, entity, 0.0, false, false);
            entity.add_special_defense(sim, 0.5 * s, entity, 0.0, false, false);
        })
    }))]
}
