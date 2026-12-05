//! port of core/simulation-command.ts
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;

/// A `SimulationCommand` subclass that overrides `update` (e.g. DarkAuraCooldownCommand,
/// LeechSeedCommand). `execute` of such a command is a no-op unless its `update` does it.
pub trait CustomCommand {
    fn update(&self, cmd: &SimulationCommand, sim: &mut Simulation, dt: f64);
    fn as_any(&self) -> &dyn Any;
}

pub enum CommandKind {
    /// `new DelayedCommand(() => ..., delay)`
    Delayed(Box<dyn Fn(&mut Simulation)>),
    /// `new AttackCommand(delay, pokemon, target, board)`
    Attack { pokemon: Eid, target: Eid },
    /// a subclass with its own `update` override
    Custom(Box<dyn CustomCommand>),
    /// `new DarkAuraCooldownCommand()` (abilities/dark-aura-cooldown.ts): a 500ms marker, executes nothing
    DarkAuraCooldown,
}

/// port of simulation-command.ts:SimulationCommand (+ DelayedCommand / AttackCommand)
pub struct SimulationCommand {
    pub delay: Cell<f64>,
    pub executed: Cell<bool>,
    pub kind: CommandKind,
}

impl SimulationCommand {
    /// `new DelayedCommand(fn, delay)`
    pub fn delayed(f: impl Fn(&mut Simulation) + 'static, delay: f64) -> Rc<SimulationCommand> {
        Rc::new(SimulationCommand { delay: Cell::new(delay), executed: Cell::new(false), kind: CommandKind::Delayed(Box::new(f)) })
    }

    /// `new AttackCommand(delay, pokemon, target, board)`
    pub fn attack(delay: f64, pokemon: Eid, target: Eid) -> Rc<SimulationCommand> {
        Rc::new(SimulationCommand { delay: Cell::new(delay), executed: Cell::new(false), kind: CommandKind::Attack { pokemon, target } })
    }

    /// `new XCommand(...)` for a subclass that overrides `update`; `delay` is its `super(delay)`.
    pub fn custom(delay: f64, c: impl CustomCommand + 'static) -> Rc<SimulationCommand> {
        Rc::new(SimulationCommand { delay: Cell::new(delay), executed: Cell::new(false), kind: CommandKind::Custom(Box::new(c)) })
    }

    /// `command instanceof T` for a custom command class
    pub fn custom_as<T: 'static>(&self) -> Option<&T> {
        match &self.kind {
            CommandKind::Custom(c) => c.as_any().downcast_ref::<T>(),
            _ => None,
        }
    }

    /// `new DarkAuraCooldownCommand()`
    pub fn dark_aura_cooldown() -> Rc<SimulationCommand> {
        Rc::new(SimulationCommand { delay: Cell::new(500.0), executed: Cell::new(false), kind: CommandKind::DarkAuraCooldown })
    }

    /// `command instanceof DarkAuraCooldownCommand`
    pub fn is_dark_aura_cooldown(&self) -> bool {
        matches!(self.kind, CommandKind::DarkAuraCooldown)
    }

    // port of simulation-command.ts:SimulationCommand.update
    pub fn update(&self, sim: &mut Simulation, dt: f64) {
        if let CommandKind::Custom(c) = &self.kind {
            c.update(self, sim, dt);
            return;
        }
        if let CommandKind::DarkAuraCooldown = self.kind {
            // port of dark-aura-cooldown.ts:DarkAuraCooldownCommand.update
            self.delay.set(self.delay.get() - dt);
            if self.delay.get() <= 0.0 {
                self.executed.set(true);
            }
            return;
        }
        self.delay.set(self.delay.get() - dt);
        if self.delay.get() < 0.0 {
            self.execute(sim);
            self.executed.set(true);
        }
    }

    // port of simulation-command.ts:DelayedCommand.execute / AttackCommand.execute
    pub fn execute(&self, sim: &mut Simulation) {
        match &self.kind {
            CommandKind::Delayed(f) => f(sim),
            CommandKind::Custom(_) => {}
            CommandKind::Attack { pokemon, target } => {
                if pokemon.can_attack(sim) {
                    crate::core::pokemon_state::attack(sim, *pokemon, Some(*target), false);
                }
            }
            CommandKind::DarkAuraCooldown => {}
        }
    }
}
