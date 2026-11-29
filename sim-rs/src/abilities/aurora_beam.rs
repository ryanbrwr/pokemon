//! port of core/abilities/aurora-beam.ts
#![allow(unused_imports, unused_variables, unused_mut)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, at_least, at_most, by_stars};
use crate::models::status;
use crate::utils::distance::{distance_c, distance_e, distance_m};
use crate::effects::{Effect, HookKind, OnAttackReceivedEffect, OnDamageReceivedArgs, OnDamageReceivedEffect, Origin};
use std::any::Any;
use std::cell::Cell;
use std::rc::{Rc, Weak};

pub struct AuroraBeamStrategy;

impl AbilityStrategy for AuroraBeamStrategy {
    // port of aurora-beam.ts:AuroraBeamStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[25.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        board::effect_in_line(sim, pokemon, target, |sim, cell| {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    let freeze_chance = 0.5;
                    if sim.chance(freeze_chance, Some(pokemon)) {
                        // upstream: cell.value.status.triggerFreeze(2000, target, pokemon)
                        status::trigger_freeze_on(sim, v, target, 2000.0, Some(pokemon));
                    }
                }
            }
        });
    }
}

// ---- `x.status.triggerY(duration, pkm, origin)` where the status owner `x` differs from `pkm`.
// Upstream reads `this.*` (the owner's status) and `pkm.*` (effects, items, passive, player,
// pkm.status.enraged) separately; core's status fns assume owner == pkm. These mirror
// status.ts exactly with the two roles split, and delegate to core when owner == pkm.





pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::AURORA_BEAM, AuroraBeamStrategy);
}
