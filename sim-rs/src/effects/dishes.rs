//! port of core/effects/dishes.ts — `DishEffects[dish]`.
//!
//! Port an item by adding `src/effects/dishes/<dish_snake>.rs` with
//! `pub fn register(r: &mut DishRegistry) { r.add(Item::X, decls_fn); }` (picked up by build.rs).
//! Items without a registered port get stub effects generated from data/effect-index.json: same
//! hook kinds, class names and identity semantics, recording `dish:NAME` when a hook fires.

use crate::core::simulation::Simulation;
use crate::effects::{stub_decls, EffectDecl, Origin};
use crate::enums::Item;
use std::collections::HashMap;
use std::sync::OnceLock;

mod generated {
    include!(concat!(env!("OUT_DIR"), "/dishes_registry.rs"));
}

/// Builds the `ItemEffects[item]` entry list for one simulation (instances must come from
/// `sim.singleton(...)` so identity is shared between holders like upstream module constants).
pub type DeclsFn = fn(&mut Simulation) -> Vec<EffectDecl>;

#[derive(Default)]
pub struct DishRegistry {
    pub map: HashMap<Item, DeclsFn>,
}

impl DishRegistry {
    pub fn add(&mut self, item: Item, f: DeclsFn) {
        assert!(self.map.insert(item, f).is_none(), "item {} registered twice", item.as_str());
    }
}

fn registry() -> &'static HashMap<Item, DeclsFn> {
    static R: OnceLock<HashMap<Item, DeclsFn>> = OnceLock::new();
    R.get_or_init(|| {
        let mut r = DishRegistry::default();
        generated::register_all(&mut r);
        r.map
    })
}

/// `dish in DishEffects` (an entry may be an empty list, which upstream still treats as present)
pub fn dish_has_entry(item: Item) -> bool {
    registry().contains_key(&item) || crate::data::data().dish_effects.contains_key(&item)
}

/// `DishEffects[dish] ?? []`
pub fn dish_effects(sim: &mut Simulation, item: Item) -> Vec<EffectDecl> {
    if let Some(f) = registry().get(&item) {
        return f(sim);
    }
    match crate::data::data().dish_effects.get(&item) {
        Some(entries) if !entries.is_empty() => {
            let key = crate::effects::intern(&format!("dish:{}", item.as_str()));
            stub_decls(sim, key, key, entries, Some(Origin::Item(item)))
        }
        _ => vec![],
    }
}
