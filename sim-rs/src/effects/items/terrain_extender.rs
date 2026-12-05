//! port of core/effects/items.ts:ItemEffects[Item.TERRAIN_EXTENDER]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnAbilityCastEffect, OnSimulationStartEffect};
use crate::enums::{Item, Synergy};
use crate::models::status;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::TERRAIN_EXTENDER, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![
        EffectDecl::Instance(sim.singleton("item:TERRAIN_EXTENDER/0", || {
            OnSimulationStartEffect::new(None, |sim, args| {
                let entity = args.entity;
                let terrain_types = [Synergy::ELECTRIC, Synergy::GRASS, Synergy::PSYCHIC, Synergy::FAIRY];
                let field_effect = sim[entity].types.values().into_iter().find(|t| terrain_types.contains(t));
                match field_effect {
                    Some(Synergy::ELECTRIC) => status::add_electric_field(sim, entity),
                    Some(Synergy::GRASS) => status::add_grass_field(sim, entity),
                    Some(Synergy::PSYCHIC) => status::add_psychic_field(sim, entity),
                    Some(Synergy::FAIRY) => status::add_fairy_field(sim, entity),
                    _ => {}
                }
            })
        })),
        EffectDecl::Instance(sim.singleton("item:TERRAIN_EXTENDER/1", || {
            OnAbilityCastEffect::new(None, |sim, pokemon, _target, _crit| {
                for ally in sim.board.entities() {
                    if sim[ally].team == sim[pokemon].team && ally != pokemon {
                        if sim[pokemon].status.electric_field && !sim[ally].status.electric_field && ally.has_synergy(sim, Synergy::ELECTRIC) {
                            status::add_electric_field(sim, ally);
                        }
                        if sim[pokemon].status.grass_field && !sim[ally].status.grass_field && ally.has_synergy(sim, Synergy::GRASS) {
                            status::add_grass_field(sim, ally);
                        }
                        if sim[pokemon].status.psychic_field && !sim[ally].status.psychic_field && ally.has_synergy(sim, Synergy::PSYCHIC) {
                            status::add_psychic_field(sim, ally);
                        }
                        if sim[pokemon].status.fairy_field && !sim[ally].status.fairy_field && ally.has_synergy(sim, Synergy::FAIRY) {
                            status::add_fairy_field(sim, ally);
                        }
                    }
                }
            })
        })),
    ]
}
