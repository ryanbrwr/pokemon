//! port of core/abilities/ability-strategy.ts
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::simulation::Simulation;
use crate::js::at_least;

/// An ability strategy. Implement `process`; call [`default_process`] where upstream calls
/// `super.process(...)`. `requires_target`/`can_crit_by_default` mirror the class fields and
/// must match `data/abilities.json` (checked by a unit test).
pub trait AbilityStrategy: Send + Sync {
    fn requires_target(&self) -> bool {
        true
    }
    fn can_crit_by_default(&self) -> bool {
        false
    }
    /// `process(pokemon, board, target, crit, preventDefaultAnim)`; `board` is `sim.board`.
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent_default_anim: bool) {
        default_process(sim, pokemon, target, crit, prevent_default_anim)
    }
}

// port of ability-strategy.ts:AbilityStrategy.process (the `super.process` every ability calls)
pub fn default_process(sim: &mut Simulation, pokemon: Eid, _target: Option<Eid>, _crit: bool, _prevent_default_anim: bool) {
    let p = &mut sim[pokemon];
    p.pp = at_least(0.0, p.pp - p.max_pp);
    p.count.ult += 1.0;
    // broadcastAbility dropped (visual, no RNG)
    let skill = sim[pokemon].skill;
    match sim[pokemon].team {
        Team::BLUE_TEAM => sim.blue_abilities_cast.push(skill),
        Team::RED_TEAM => sim.red_abilities_cast.push(skill),
    }
}

/// The plain `new AbilityStrategy()` (used for Ability.DEFAULT and friends).
pub struct BaseStrategy;
impl AbilityStrategy for BaseStrategy {}
