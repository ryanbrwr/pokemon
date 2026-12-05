//! port of core/abilities/dragon-rage.ts
#![allow(unused_imports)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::{Simulation, BOARD_HEIGHT, BOARD_WIDTH};
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, by_stars};
use crate::models::status;
use crate::effects::{Effect, HookKind, Origin};
use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;

/// port of dragon-rage.ts:DragonRageEffect (a PeriodicEffect, 1000 ms, origin DRAGON_RAGE)
pub struct DragonRageEffect {
    interval_ms: f64,
    timer: Cell<f64>,
    count: Cell<f64>,
    crit: bool,
    pub ticks_remaining: Cell<f64>,
    /// tracks only the shield granted by this ability
    pub shield_given: Cell<f64>,
}

impl DragonRageEffect {
    // port of dragon-rage.ts:DragonRageEffect.constructor
    fn new(sim: &mut Simulation, pokemon: Eid, crit: bool) -> Rc<DragonRageEffect> {
        let e = DragonRageEffect {
            interval_ms: 1000.0,
            timer: Cell::new(1000.0),
            count: Cell::new(0.0),
            crit,
            ticks_remaining: Cell::new(6.0),
            shield_given: Cell::new(0.0),
        };
        sim[pokemon].effects.add(EffectEnum::DRAGON_RAGE);
        Rc::new(e)
    }

    // port of dragon-rage.ts:DragonRageEffect.grantShield
    pub fn grant_shield(&self, sim: &mut Simulation, pokemon: Eid, amount: f64, crit: bool) {
        let shield_before = sim[pokemon].shield;
        pokemon.add_shield(sim, amount, pokemon, 1.0, crit);
        self.shield_given.set(self.shield_given.get() + (sim[pokemon].shield - shield_before));
    }

    // port of dragon-rage.ts:DragonRageEffect.consumeShield
    pub fn consume_shield(&self, sim: &mut Simulation, pokemon: Eid) {
        let shield_to_convert = js::at_most(sim[pokemon].shield, self.shield_given.get());
        pokemon.add_shield(sim, -shield_to_convert, pokemon, 0.0, false);
        pokemon.handle_heal(sim, js::round(shield_to_convert * 0.4), pokemon, 0.0, false);
        self.shield_given.set(0.0);
    }

    // the PeriodicEffect callback
    fn apply(&self, sim: &mut Simulation, pokemon: Eid) {
        self.ticks_remaining.set(self.ticks_remaining.get() - 1.0);
        if self.ticks_remaining.get() < 0.0 {
            let me = sim[pokemon].effects_set.values().into_iter().find(|e| std::ptr::addr_eq(Rc::as_ptr(e), self as *const DragonRageEffect));
            if let Some(me) = me {
                sim[pokemon].effects_set.delete(&me);
            }
            sim[pokemon].effects.delete(EffectEnum::DRAGON_RAGE);
            self.consume_shield(sim, pokemon);
            return;
        }
        let crit = self.crit;
        let shield = by_stars(&[5.0, 10.0, 15.0, 20.0], sim[pokemon].stars, 20.0);
        let damage = by_stars(&[5.0, 10.0, 15.0, 20.0], sim[pokemon].stars, 20.0);
        self.grant_shield(sim, pokemon, shield, crit);
        // 8 DelayedCommands (one per Orientation, 125 ms apart) that only broadcast: they still
        // occupy pokemon.commands, so keep them as no-ops with the same delays.
        for index in 0..8 {
            sim[pokemon].commands.push(SimulationCommand::delayed(|_sim| {}, 125.0 * index as f64));
        }
        let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}

impl Effect for DragonRageEffect {
    fn kind(&self) -> HookKind {
        HookKind::Periodic
    }
    fn class_name(&self) -> &'static str {
        "DragonRageEffect"
    }
    fn origin(&self) -> Option<Origin> {
        Some(Origin::Effect(EffectEnum::DRAGON_RAGE))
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

pub struct DragonRageStrategy;

impl AbilityStrategy for DragonRageStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of dragon-rage.ts:DragonRageStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let initial_shield = by_stars(&[15.0, 30.0, 45.0, 60.0], sim[pokemon].stars, 60.0);
        if sim[pokemon].effects.has(EffectEnum::DRAGON_RAGE) {
            let effect = sim[pokemon].effects_set.values().into_iter().find(|e| crate::effects::downcast::<DragonRageEffect>(e).is_some());
            if let Some(e) = effect {
                let d = crate::effects::downcast::<DragonRageEffect>(&e).unwrap();
                d.consume_shield(sim, pokemon);
                d.ticks_remaining.set(6.0);
                d.grant_shield(sim, pokemon, initial_shield, crit);
            }
        } else {
            let e = DragonRageEffect::new(sim, pokemon, crit);
            let dyn_e: Rc<dyn Effect> = e.clone();
            sim[pokemon].effects_set.add(dyn_e);
            e.grant_shield(sim, pokemon, initial_shield, crit);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DRAGON_RAGE, DragonRageStrategy);
}
