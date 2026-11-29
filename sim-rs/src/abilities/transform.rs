//! port of core/abilities/transform.ts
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

pub struct TransformStrategy;

impl AbilityStrategy for TransformStrategy {
    // port of transform.ts:TransformStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        if let Some(target) = target {
            if target.can_be_copied(sim) {
                let t = &sim[target];
                let (index, rarity, stars, skill, passive) = (t.index, t.rarity, t.stars, t.skill, t.passive);
                sim[pokemon].index = index;
                sim[pokemon].rarity = rarity;
                sim[pokemon].stars = stars;
                sim[pokemon].skill = skill;
                pokemon.change_passive(sim, passive);
                let t = &sim[target];
                let (atk, def, spe_def, base_range, speed, ap, max_pp, crit_chance, crit_power, range, shiny, dodge) =
                    (t.atk, t.def, t.spe_def, t.base_range, t.speed, t.ap, t.max_pp, t.crit_chance, t.crit_power, t.range, t.shiny, t.dodge);
                let p = &mut sim[pokemon];
                p.base_atk = atk;
                p.base_def = def;
                p.base_spe_def = spe_def;
                p.base_range = base_range;
                p.atk = atk;
                p.speed = speed;
                p.def = def;
                p.spe_def = spe_def;
                p.ap = ap;
                p.max_pp = max_pp;
                p.speed = speed;
                p.crit_chance = crit_chance;
                p.crit_power = crit_power;
                p.range = range;
                p.shiny = shiny;
                // emotion: visual only, not modelled on the entity
                p.dodge = dodge;
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TRANSFORM, TransformStrategy);
}
