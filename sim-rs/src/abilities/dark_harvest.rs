//! port of core/abilities/dark-harvest.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::Simulation;
use crate::effects::{Effect, HookKind, Origin};
use crate::enums::{Ability, AttackType, EffectEnum};
use crate::js::{self, by_stars};
use crate::models::status;
use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;

/// port of dark-harvest.ts:DarkHarvestEffect (a PeriodicEffect subclass with a `duration`)
pub struct DarkHarvestEffect {
    pub interval_ms: f64,
    pub timer: Cell<f64>,
    pub count: Cell<f64>,
    pub duration: Cell<f64>,
}

impl DarkHarvestEffect {
    // port of dark-harvest.ts:DarkHarvestEffect.constructor
    pub fn new(sim: &mut Simulation, duration: f64, pokemon: Eid) -> Rc<dyn Effect> {
        let this = DarkHarvestEffect { interval_ms: 1000.0, timer: Cell::new(1000.0), count: Cell::new(0.0), duration: Cell::new(0.0) };
        this.timer.set(0.0); // delay the first tick
        this.duration.set(duration + 200.0);
        if sim[pokemon].effects.has(EffectEnum::DARK_HARVEST) {
            // pokemon.effectsSet.delete(this): `this` is not in the set yet (no-op)
            for effect in sim[pokemon].effects_set.values() {
                if let Some(e) = crate::effects::downcast::<DarkHarvestEffect>(&effect) {
                    e.duration.set(js::max(this.duration.get(), e.duration.get()));
                    e.timer.set(this.timer.get());
                    break;
                }
            }
        } else {
            sim[pokemon].effects.add(EffectEnum::DARK_HARVEST);
        }
        Rc::new(this)
    }

    // the PeriodicEffect callback
    fn apply(&self, sim: &mut Simulation, pokemon: Eid) {
        self.duration.set(self.duration.get() - self.interval_ms);
        if self.duration.get() <= 0.0 {
            let me = sim[pokemon].effects_set.values().into_iter().find(|e| std::ptr::addr_eq(Rc::as_ptr(e), self as *const Self));
            if let Some(me) = me {
                sim[pokemon].effects_set.delete(&me);
            }
            sim[pokemon].effects.delete(EffectEnum::DARK_HARVEST);
            return;
        }
        let s = &sim[pokemon].status;
        if s.resurrecting || s.freeze || s.sleep {
            return;
        }
        let crit = if sim[pokemon].effects.has(EffectEnum::ABILITY_CRIT) {
            let p = sim[pokemon].crit_chance / 100.0;
            sim.chance(p, Some(pokemon))
        } else {
            false
        };
        let dark_harvest_damage = by_stars(&[5.0, 10.0, 20.0, 40.0], sim[pokemon].stars, 40.0);
        let heal_factor = 0.3;
        let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    let r = v.handle_special_damage(sim, dark_harvest_damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    pokemon.handle_heal(sim, js::round(r.taken_damage * heal_factor), pokemon, 0.0, false);
                }
            }
        }
    }
}

impl Effect for DarkHarvestEffect {
    fn kind(&self) -> HookKind {
        HookKind::Periodic
    }
    fn class_name(&self) -> &'static str {
        "DarkHarvestEffect"
    }
    fn origin(&self) -> Option<Origin> {
        Some(Origin::Effect(EffectEnum::DARK_HARVEST))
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

pub struct DarkHarvestStrategy;

impl AbilityStrategy for DarkHarvestStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of dark-harvest.ts:DarkHarvestStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let opponent_team = if sim[pokemon].team == Team::BLUE_TEAM { Team::RED_TEAM } else { Team::BLUE_TEAM };
        let effect_duration = 3000.0;
        if let Some((x, y)) = pokemon_state::get_most_surrounded_coordinate_available_place(sim, opponent_team) {
            pokemon.move_to(sim, x, y, false);
            let e = DarkHarvestEffect::new(sim, effect_duration, pokemon);
            sim[pokemon].effects_set.add(e);
            status::trigger_silence(sim, pokemon, effect_duration, Some(pokemon));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DARK_HARVEST, DarkHarvestStrategy);
}
