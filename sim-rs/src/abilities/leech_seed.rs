//! port of core/abilities/leech-seed.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::{CustomCommand, SimulationCommand};
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

type OnTick = Rc<dyn Fn(&mut Simulation)>;

/// port of leech-seed.ts:LeechSeedCommand. `onExpire` (deleting the strategy's `activeSeeds`
/// entry) is implicit: the active seed of a caster is its pending (not executed) LeechSeedCommand.
pub struct LeechSeedCommand {
    duration_remaining: Cell<f64>,
    on_tick: RefCell<OnTick>,
}

impl LeechSeedCommand {
    // port of leech-seed.ts:LeechSeedCommand.refresh
    fn refresh(&self, on_tick: OnTick) {
        // Retarget the existing seed and reset its duration without adding another damage stream.
        *self.on_tick.borrow_mut() = on_tick;
        self.duration_remaining.set(5000.0);
    }
}

impl CustomCommand for LeechSeedCommand {
    // port of leech-seed.ts:LeechSeedCommand.update
    fn update(&self, cmd: &SimulationCommand, sim: &mut Simulation, dt: f64) {
        self.duration_remaining.set(self.duration_remaining.get() - dt);
        cmd.delay.set(cmd.delay.get() - dt);
        while cmd.delay.get() < 0.0 && self.duration_remaining.get() > 0.0 {
            let on_tick = self.on_tick.borrow().clone();
            on_tick(sim);
            cmd.delay.set(cmd.delay.get() + 1000.0);
        }
        if self.duration_remaining.get() <= 0.0 {
            cmd.executed.set(true);
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub struct LeechSeedStrategy;

impl AbilityStrategy for LeechSeedStrategy {
    // port of leech-seed.ts:LeechSeedStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let _ = prevent;
        let Some(target) = target else { return };
        let damage_percent = by_stars(&[4.0, 8.0, 12.0, 16.0], sim[pokemon].stars, 16.0);

        let on_tick: OnTick = Rc::new(move |sim: &mut Simulation| {
            let d = (damage_percent * sim[target].max_hp) / 100.0;
            let result = target.handle_special_damage(sim, d, AttackType::SPECIAL, Some(pokemon), crit, true);
            if result.taken_damage != 0.0 && !result.taken_damage.is_nan() {
                let team = sim[pokemon].team;
                let mut lowest_health_allies: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|c| sim[*c].team == team).collect();
                lowest_health_allies.sort_by(|a, b| {
                    let v = sim[*b].max_hp - sim[*b].hp - (sim[*a].max_hp - sim[*a].hp);
                    v.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
                });
                if let Some(&lowest_health_ally) = lowest_health_allies.first() {
                    let taken = result.taken_damage;
                    sim[lowest_health_ally].commands.push(SimulationCommand::delayed(
                        move |sim| {
                            lowest_health_ally.handle_heal(sim, taken, pokemon, 0.0, crit);
                        },
                        1000.0,
                    ));
                }
            }
        });

        let active_seed = sim[pokemon].commands.iter().find(|c| !c.executed.get() && c.custom_as::<LeechSeedCommand>().is_some()).cloned();
        if let Some(active_seed) = active_seed {
            active_seed.custom_as::<LeechSeedCommand>().unwrap().refresh(on_tick);
            return;
        }
        let command = SimulationCommand::custom(600.0, LeechSeedCommand { duration_remaining: Cell::new(5000.0), on_tick: RefCell::new(on_tick) });
        sim[pokemon].commands.push(command);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::LEECH_SEED, LeechSeedStrategy);
}
