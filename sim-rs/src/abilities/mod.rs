//! port of core/abilities/abilities.ts — `AbilityStrategies[ability]`.
//!
//! Each ability is ported in its own file `src/abilities/<snake_case_of_ts_file>.rs` exposing
//! `pub fn register(r: &mut AbilityRegistry)`; build.rs picks the file up automatically. Every
//! ability without a registered strategy routes to [`StubStrategy`], which records
//! `ability:NAME` as unsupported (after the base `process`, so PP/ult bookkeeping still matches).

pub mod ability_strategy;
pub mod cast;
pub mod registry;

mod generated {
    include!(concat!(env!("OUT_DIR"), "/abilities_registry.rs"));
}

use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::*;
use ability_strategy::{default_process, AbilityStrategy, BaseStrategy};
use registry::AbilityRegistry;
use std::collections::HashMap;
use std::sync::OnceLock;

/// Placeholder for an unported strategy: correct flags, records `ability:NAME` when processed.
pub struct StubStrategy {
    pub ability: Ability,
    pub feature: &'static str,
    pub requires_target: bool,
    pub can_crit_by_default: bool,
}

impl AbilityStrategy for StubStrategy {
    fn requires_target(&self) -> bool {
        self.requires_target
    }
    fn can_crit_by_default(&self) -> bool {
        self.can_crit_by_default
    }
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent_default_anim: bool) {
        sim.unsupported(self.feature);
        default_process(sim, pokemon, target, crit, prevent_default_anim);
    }
}

static TABLE: OnceLock<HashMap<Ability, Box<dyn AbilityStrategy>>> = OnceLock::new();

fn table() -> &'static HashMap<Ability, Box<dyn AbilityStrategy>> {
    TABLE.get_or_init(|| {
        let mut r = AbilityRegistry::default();
        generated::register_all(&mut r);
        let d = crate::data::data();
        for a in Ability::ALL {
            if r.map.contains_key(&a) {
                continue;
            }
            let flags = d.abilities.get(&a).copied().unwrap_or(crate::data::AbilityFlags { requires_target: true, can_crit_by_default: false });
            if d.ability_class.get(&a).map(|c| c == "AbilityStrategy").unwrap_or(false) {
                r.map.insert(a, Box::new(BaseStrategy));
            } else {
                let feature: &'static str = Box::leak(format!("ability:{}", a.as_str()).into_boxed_str());
                r.map.insert(a, Box::new(StubStrategy { ability: a, feature, requires_target: flags.requires_target, can_crit_by_default: flags.can_crit_by_default }));
            }
        }
        r.map
    })
}

/// `AbilityStrategies[ability]`
pub fn strategy(ability: Ability) -> &'static dyn AbilityStrategy {
    table().get(&ability).map(|b| b.as_ref()).expect("strategy")
}

/// `AbilityStrategies[ability].process(pokemon, board, target, crit, preventDefaultAnim)`.
/// Always go through this (never call a strategy's `process` directly): it records the cast
/// log entry exactly like the oracle's wrapper does.
pub fn process(sim: &mut Simulation, ability: Ability, pokemon: Eid, target: Option<Eid>, crit: bool, prevent_default_anim: bool) {
    let id = sim[pokemon].id.clone();
    let tick = sim.tick;
    sim.casts.push((tick, id, ability));
    strategy(ability).process(sim, pokemon, target, crit, prevent_default_anim);
}

/// `(AbilityStrategies[Ability.SURF] as SurfStrategy).process(pokemon, board, null, false, false, tidalWaveLevel)`
pub fn process_surf(sim: &mut Simulation, pokemon: Eid, tidal_wave_level: f64) {
    let id = sim[pokemon].id.clone();
    let tick = sim.tick;
    sim.casts.push((tick, id, Ability::SURF));
    generated::surf::process_tier(sim, pokemon, None, false, false, tidal_wave_level);
}

/// `pokemon.commands.some((command) => command instanceof DarkAuraCooldownCommand)` (idle-state.ts)
pub fn has_dark_aura_cooldown(sim: &Simulation, pokemon: Eid) -> bool {
    generated::dark_aura::has_dark_aura_cooldown(sim, pokemon)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registered_flags_match_upstream() {
        let d = crate::data::data();
        for a in Ability::ALL {
            let s = strategy(a);
            let f = d.abilities[&a];
            assert_eq!(s.requires_target(), f.requires_target, "requiresTarget of {}", a.as_str());
            assert_eq!(s.can_crit_by_default(), f.can_crit_by_default, "canCritByDefault of {}", a.as_str());
        }
    }
}
