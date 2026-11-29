//! port of core/abilities/bide.ts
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

pub struct BideStrategy;

impl AbilityStrategy for BideStrategy {
    // port of bide.ts:BideStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let e = BideEffect::create(sim, pokemon, 3000.0, crit);
        sim[pokemon].effects_set.add(e);
    }
}

/// port of bide.ts:BideEffect (a PeriodicEffect subclass with extra state)
struct BideEffect {
    me: Weak<BideEffect>,
    interval_ms: f64,
    timer: Cell<f64>,
    count: Cell<f64>,
    duration: Cell<f64>,
    damage_received: Rc<Cell<f64>>,
    damage_monitor: Rc<dyn Effect>,
    crit: bool,
}

impl BideEffect {
    // port of bide.ts:BideEffect.constructor
    fn create(sim: &mut Simulation, pokemon: Eid, duration: f64, crit: bool) -> Rc<dyn Effect> {
        let damage_received = Rc::new(Cell::new(0.0));
        let dr = damage_received.clone();
        let damage_monitor = OnDamageReceivedEffect::new(Some(Origin::Ability(Ability::BIDE)), move |_sim, args| {
            dr.set(dr.get() + args.damage);
        });
        let e: Rc<dyn Effect> = Rc::new_cyclic(|me| BideEffect {
            me: me.clone(),
            interval_ms: 1000.0,
            timer: Cell::new(1000.0),
            count: Cell::new(0.0),
            duration: Cell::new(duration),
            damage_received,
            damage_monitor: damage_monitor.clone(),
            crit,
        });
        sim[pokemon].effects_set.add(damage_monitor);
        sim[pokemon].effects.add(EffectEnum::NO_PP_GAIN);
        e
    }

    // port of bide.ts:BideEffect.procDamage
    fn proc_damage(&self, sim: &mut Simulation, pokemon: Eid, crit: bool) {
        let damage_factor = by_stars(&[1.0, 1.5, 2.0, 4.0], sim[pokemon].stars, 4.0);
        let damage = damage_factor * self.damage_received.get();
        let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[pokemon].team != sim[v].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }

    // the periodic callback
    fn apply(&self, sim: &mut Simulation, pokemon: Eid) {
        if self.duration.get() <= 0.0 {
            self.proc_damage(sim, pokemon, self.crit);
            if let Some(me) = self.me.upgrade() {
                let me: Rc<dyn Effect> = me;
                sim[pokemon].effects_set.delete(&me);
            }
            sim[pokemon].effects_set.delete(&self.damage_monitor);
            sim[pokemon].effects.delete(EffectEnum::NO_PP_GAIN);
        } else {
            self.duration.set(self.duration.get() - self.interval_ms);
        }
    }
}

impl Effect for BideEffect {
    fn kind(&self) -> HookKind {
        HookKind::Periodic
    }
    fn class_name(&self) -> &'static str {
        "BideEffect"
    }
    fn origin(&self) -> Option<Origin> {
        Some(Origin::Ability(Ability::BIDE))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    // port of effect.ts:PeriodicEffect.update
    fn periodic_update(&self, sim: &mut Simulation, dt: f64, entity: Eid) {
        self.timer.set(self.timer.get() - dt);
        if self.timer.get() <= 0.0 {
            self.count.set(self.count.get() + 1.0);
            self.apply(sim, entity);
            self.timer.set(self.interval_ms);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BIDE, BideStrategy);
}
