//! port of core/abilities/electro-ball.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};
use crate::utils::distance::distance_m;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub struct ElectroBallStrategy;

struct BallState {
    pokemon: Eid,
    crit: bool,
    delay: f64,
    projectile_speed_remaining: Cell<f64>,
    targets_hit: RefCell<Vec<Eid>>, // Set<PokemonEntity>
}

// port of electro-ball.ts:bounce (closure)
fn bounce(sim: &mut Simulation, s: &Rc<BallState>, current_target: Eid, _prev_target: Eid) {
    let pokemon = s.pokemon;
    let damage = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
    current_target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), s.crit, true);
    if !s.targets_hit.borrow().contains(&current_target) {
        s.targets_hit.borrow_mut().push(current_target);
    }
    let team = sim[pokemon].team;
    let possible_targets: Vec<Eid> = {
        let hit = s.targets_hit.borrow();
        sim.board.cells.iter().flatten().copied().filter(|c| sim[*c].team != team && !hit.contains(c)).collect()
    };
    if possible_targets.is_empty() {
        return;
    }
    let (cx, cy) = (sim[current_target].position_x, sim[current_target].position_y);
    let distances: Vec<i32> = possible_targets.iter().map(|c| distance_m(sim[*c].position_x, sim[*c].position_y, cx, cy)).collect();
    let min_distance = *distances.iter().min().unwrap();
    let closest_index = distances.iter().position(|d| *d == min_distance);
    if closest_index.is_some() && s.projectile_speed_remaining.get() > 0.0 {
        let next_target = possible_targets[0];
        s.projectile_speed_remaining.set(s.projectile_speed_remaining.get() - 30.0);
        let s2 = s.clone();
        sim[pokemon].commands.push(SimulationCommand::delayed(move |sim| bounce(sim, &s2, next_target, current_target), s.delay * min_distance as f64));
    }
}

impl AbilityStrategy for ElectroBallStrategy {
    // port of electro-ball.ts:ElectroBallStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let delay = js::round(200.0 * (50.0 / sim[pokemon].speed));
        let s = Rc::new(BallState { pokemon, crit, delay, projectile_speed_remaining: Cell::new(sim[pokemon].speed), targets_hit: RefCell::new(vec![]) });
        bounce(sim, &s, target, pokemon);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ELECTRO_BALL, ElectroBallStrategy);
}
