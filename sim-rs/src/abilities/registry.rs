//! Ability registry: `src/abilities/<file>.rs` modules register their strategies here.
use crate::abilities::ability_strategy::AbilityStrategy;
use crate::enums::Ability;
use std::collections::HashMap;

#[derive(Default)]
pub struct AbilityRegistry {
    pub map: HashMap<Ability, Box<dyn AbilityStrategy>>,
}

impl AbilityRegistry {
    /// `[Ability.X]: new XStrategy()` — one call per ability key (a shared class registers each key).
    pub fn add(&mut self, ability: Ability, strategy: impl AbilityStrategy + 'static) {
        if self.map.insert(ability, Box::new(strategy)).is_some() {
            panic!("ability {} registered twice", ability.as_str());
        }
    }
}
