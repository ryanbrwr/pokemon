//! port of core/abilities/moonblast.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use std::cell::Cell;
use std::rc::Rc;

pub struct MoonblastStrategy;

struct MoonState {
    pokemon: Eid,
    crit: bool,
    damage: f64,
    current_target: Cell<Option<Eid>>,
    moons_remaining: Cell<f64>,
    moon_index: Cell<f64>,
}

// port of moonblast.ts:sendMoon (closure)
fn send_moon(sim: &mut Simulation, s: &Rc<MoonState>) {
    let Some(current) = s.current_target.get() else { return };
    let pokemon = s.pokemon;
    s.moon_index.set(s.moon_index.get() + 1.0);
    let death = current.handle_special_damage(sim, s.damage, AttackType::SPECIAL, Some(pokemon), s.crit, true).death;
    s.moons_remaining.set(s.moons_remaining.get() - 1.0);
    // If target died, find closest enemy and gain bonus moon
    if death {
        let closest = sim.board_get_closest_enemy(sim[current].position_x, sim[current].position_y, sim[current].team);
        match closest {
            Some(c) => {
                s.current_target.set(Some(c));
                s.moons_remaining.set(s.moons_remaining.get() + 1.0);
            }
            None => s.current_target.set(None),
        }
    }
    if let Some(ct) = s.current_target.get() {
        if s.moons_remaining.get() > 0.0 && sim[ct].hp > 0.0 && s.moon_index.get() < 20.0 {
            let s2 = s.clone();
            sim[pokemon].commands.push(SimulationCommand::delayed(move |sim| send_moon(sim, &s2), 200.0));
        }
    }
}

impl AbilityStrategy for MoonblastStrategy {
    // port of moonblast.ts:MoonblastStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage = by_stars(&[10.0, 14.0, 18.0, 26.0], sim[pokemon].stars, 26.0);
        let s = Rc::new(MoonState { pokemon, crit, damage, current_target: Cell::new(target), moons_remaining: Cell::new(6.0), moon_index: Cell::new(0.0) });
        send_moon(sim, &s);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MOONBLAST, MoonblastStrategy);
}
