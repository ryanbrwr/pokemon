//! port of core/effects/items.ts — `ItemEffects[item]`.
//!
//! Port an item by adding `src/effects/items/<item_snake>.rs` with
//! `pub fn register(r: &mut ItemRegistry) { r.add(Item::X, decls_fn); }` (picked up by build.rs).
//! Items without a registered port get stub effects generated from data/effect-index.json: same
//! hook kinds, class names and identity semantics, recording `item:NAME` when a hook fires.

use crate::core::simulation::Simulation;
use crate::effects::{stub_decls, EffectDecl, Origin};
use crate::enums::Item;
use std::collections::HashMap;
use std::sync::OnceLock;

mod generated {
    include!(concat!(env!("OUT_DIR"), "/items_registry.rs"));
}

/// Builds the `ItemEffects[item]` entry list for one simulation (instances must come from
/// `sim.singleton(...)` so identity is shared between holders like upstream module constants).
pub type DeclsFn = fn(&mut Simulation) -> Vec<EffectDecl>;

#[derive(Default)]
pub struct ItemRegistry {
    pub map: HashMap<Item, DeclsFn>,
}

impl ItemRegistry {
    pub fn add(&mut self, item: Item, f: DeclsFn) {
        assert!(self.map.insert(item, f).is_none(), "item {} registered twice", item.as_str());
    }
}

fn registry() -> &'static HashMap<Item, DeclsFn> {
    static R: OnceLock<HashMap<Item, DeclsFn>> = OnceLock::new();
    R.get_or_init(|| {
        let mut r = ItemRegistry::default();
        generated::register_all(&mut r);
        r.map
    })
}

/// `ItemEffects[item] ?? []`
pub fn item_effects(sim: &mut Simulation, item: Item) -> Vec<EffectDecl> {
    if let Some(f) = registry().get(&item) {
        return f(sim);
    }
    match crate::data::data().item_effects.get(&item) {
        Some(entries) if !entries.is_empty() => {
            let key = crate::effects::intern(&format!("item:{}", item.as_str()));
            stub_decls(sim, key, key, entries, Some(Origin::Item(item)))
        }
        _ => vec![],
    }
}
