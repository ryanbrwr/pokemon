//! port of core/abilities/shadow-punch.ts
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
use crate::effects::{Effect, HookKind, OnAttackArgs};
use std::any::Any;
use std::cell::Cell;
use std::rc::{Rc, Weak};

pub struct ShadowPunchStrategy;

impl AbilityStrategy for ShadowPunchStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of shadow-punch.ts:ShadowPunchStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let team = sim[pokemon].team;
        let mut enemies: Vec<Eid> = sim.board.entities().into_iter().filter(|c| sim[*c].team != team).collect();
        enemies.sort_by(|a, b| {
            let d = sim[*a].hp / sim[*a].max_hp - sim[*b].hp / sim[*b].max_hp;
            d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
        });
        let damage = by_stars(&[30.0, 60.0, 120.0, 240.0], sim[pokemon].stars, 240.0);
        if let Some(&lowest) = enemies.first() {
            let other = if sim[lowest].team == Team::BLUE_TEAM { Team::RED_TEAM } else { Team::BLUE_TEAM };
            let coord = sim.get_closest_free_cell_to_pokemon_entity(lowest, Some(other));
            if let Some((cx, cy)) = coord {
                let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
                let o = board::orientation(sim, cx, cy, px, py, pokemon, Some(lowest));
                sim[pokemon].orientation = o;
                pokemon.move_to(sim, cx, cy, false);
            }
            let next_attack_boost_effect: Rc<dyn Effect> = Rc::new_cyclic(|me| NextAttackBoostEffect { me: me.clone(), damage, crit });
            sim[pokemon].effects_set.add(next_attack_boost_effect);
        }
    }
}

/// upstream `new OnAttackEffect(({ pokemon, target }) => { ... })` that deletes itself after one attack
struct NextAttackBoostEffect {
    me: Weak<NextAttackBoostEffect>,
    damage: f64,
    crit: bool,
}

impl Effect for NextAttackBoostEffect {
    fn kind(&self) -> HookKind {
        HookKind::OnAttack
    }
    fn class_name(&self) -> &'static str {
        "OnAttackEffect"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    // port of shadow-punch.ts:nextAttackBoostEffect
    fn on_attack(&self, sim: &mut Simulation, args: &OnAttackArgs) {
        let pokemon = args.pokemon;
        if let Some(target) = args.target {
            target.handle_special_damage(sim, self.damage, AttackType::SPECIAL, Some(pokemon), self.crit, true);
        }
        if let Some(me) = self.me.upgrade() {
            let me: Rc<dyn Effect> = me;
            sim[pokemon].effects_set.delete(&me);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SHADOW_PUNCH, ShadowPunchStrategy);
}
