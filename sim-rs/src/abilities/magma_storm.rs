//! port of core/abilities/magma-storm.ts
#![allow(unused_imports)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, at_least, at_most, by_stars};
use crate::models::status;
use std::cell::{Cell as StdCell, RefCell};
use std::rc::Rc;

pub struct MagmaStormStrategy;

struct Ctx {
    pokemon: Eid,
    base_damage: f64,
    targets_hit: RefCell<Vec<String>>,
    power: StdCell<f64>,
}

// port of magma-storm.ts:propagate (closure inside process)
fn propagate(sim: &mut Simulation, ctx: &Rc<Ctx>, current_target: Eid, depth: i32) {
    if depth >= 20 {
        return; // max recursion limit
    }
    let pokemon = ctx.pokemon;
    let id = sim[current_target].id.clone();
    if !ctx.targets_hit.borrow().contains(&id) {
        ctx.targets_hit.borrow_mut().push(id);
    }
    let power = ctx.power.get();
    current_target.handle_special_damage(sim, ctx.base_damage * power, AttackType::SPECIAL, Some(pokemon), false, true);
    ctx.power.set(ctx.power.get() - 0.2);
    if ctx.power.get() <= 0.0 {
        return;
    }
    let ctx2 = ctx.clone();
    let cmd = SimulationCommand::delayed(
        move |sim: &mut Simulation| {
            let team = sim[current_target].team;
            let next_enemies: Vec<Eid> = sim
                .board
                .get_adjacent_cells(sim[current_target].position_x, sim[current_target].position_y, false)
                .into_iter()
                .filter_map(|c| c.value)
                .filter(|v| sim[*v].team == team && !ctx2.targets_hit.borrow().contains(&sim[*v].id))
                .collect();
            for enemy in next_enemies {
                if sim[enemy].hp > 0.0 && !sim.finished {
                    propagate(sim, &ctx2, enemy, depth + 1);
                }
            }
        },
        250.0,
    );
    sim[pokemon].commands.push(cmd);
}

impl AbilityStrategy for MagmaStormStrategy {
    // port of magma-storm.ts:MagmaStormStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let base_damage = by_stars(&[50.0, 75.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        let ctx = Rc::new(Ctx { pokemon, base_damage, targets_hit: RefCell::new(vec![]), power: StdCell::new(1.0) });
        propagate(sim, &ctx, target, 0);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MAGMA_STORM, MagmaStormStrategy);
}
