//! port of core/abilities/spark.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};
use std::cell::RefCell;
use std::rc::Rc;

pub struct SparkStrategy;

struct SparkState {
    pokemon: Eid,
    crit: bool,
    damage: f64,
    target_team: Team,
    enemies_hit: RefCell<Vec<Eid>>, // Set<id>
}

// port of spark.ts:propagate (closure)
fn propagate(sim: &mut Simulation, s: &Rc<SparkState>, current_target: Eid, nb_bounce: f64) {
    let (cx, cy) = (sim[current_target].position_x, sim[current_target].position_y);
    let new_target = sim
        .board
        .get_adjacent_cells(cx, cy, false)
        .into_iter()
        .find(|c| c.value.map(|v| sim[v].team == s.target_team && !s.enemies_hit.borrow().contains(&v)).unwrap_or(false))
        .and_then(|c| c.value);
    if let Some(new_target) = new_target {
        s.enemies_hit.borrow_mut().push(new_target);
        let s2 = s.clone();
        let pokemon = s.pokemon;
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                let reduced_damage = js::ceil(s2.damage / js::pow(2.0, nb_bounce));
                new_target.handle_special_damage(sim, reduced_damage, AttackType::SPECIAL, Some(s2.pokemon), s2.crit, true);
                if nb_bounce < 10.0 {
                    // safety to avoid infinite loops
                    propagate(sim, &s2, new_target, nb_bounce + 1.0);
                }
            },
            250.0,
        ));
    }
}

impl AbilityStrategy for SparkStrategy {
    // port of spark.ts:SparkStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 60.0, 90.0, 180.0], sim[pokemon].stars, 180.0);
        let s = Rc::new(SparkState { pokemon, crit, damage, target_team: sim[target].team, enemies_hit: RefCell::new(vec![]) });
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        propagate(sim, &s, target, 1.0);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SPARK, SparkStrategy);
}
