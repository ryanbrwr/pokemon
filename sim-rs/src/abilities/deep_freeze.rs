//! port of core/abilities/deep-freeze.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use std::cell::Cell;
use std::rc::Rc;

pub struct DeepFreezeStrategy;

struct BoltState {
    pokemon: Eid,
    crit: bool,
    current_target: Cell<Option<Eid>>,
    bolts_remaining: Cell<f64>,
}

const DAMAGE: f64 = 10.0; // Damage per ice bolt
const ARMOR_REDUCTION: f64 = -1.0; // Special defense reduction per hit
const BOLT_DELAY: f64 = 333.0; // Delay between bolts in milliseconds

// port of deep-freeze.ts:fireBolt (closure)
fn fire_bolt(sim: &mut Simulation, s: &Rc<BoltState>) {
    let Some(current) = s.current_target.get() else { return };
    if s.bolts_remaining.get() <= 0.0 {
        return;
    }
    let pokemon = s.pokemon;
    current.add_special_defense(sim, ARMOR_REDUCTION, pokemon, 0.0, false, false);
    let death = current.handle_special_damage(sim, DAMAGE, AttackType::SPECIAL, Some(pokemon), s.crit, true).death;
    s.bolts_remaining.set(s.bolts_remaining.get() - 1.0);
    if death {
        let next = sim.board_get_closest_enemy(sim[current].position_x, sim[current].position_y, sim[current].team);
        s.current_target.set(next);
    }
    if s.bolts_remaining.get() > 0.0 && s.current_target.get().is_some() {
        let s2 = s.clone();
        sim[pokemon].commands.push(SimulationCommand::delayed(move |sim| fire_bolt(sim, &s2), BOLT_DELAY));
    }
}

impl AbilityStrategy for DeepFreezeStrategy {
    // port of deep-freeze.ts:DeepFreezeStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let total_bolts = by_stars(&[5.0, 7.0, 9.0, 20.0], sim[pokemon].stars, 20.0);
        let s = Rc::new(BoltState { pokemon, crit, current_target: Cell::new(target), bolts_remaining: Cell::new(total_bolts) });
        fire_bolt(sim, &s);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DEEP_FREEZE, DeepFreezeStrategy);
}
