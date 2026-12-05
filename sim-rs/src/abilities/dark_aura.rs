//! port of core/abilities/dark-aura.ts and core/abilities/dark-aura-cooldown.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::{CustomCommand, SimulationCommand};
use std::any::Any;
use std::rc::Rc;
use crate::enums::{Ability, AttackType};
use crate::js;

/// port of dark-aura-cooldown.ts:DarkAuraCooldownCommand
pub struct DarkAuraCooldownCommand;

impl DarkAuraCooldownCommand {
    // port of dark-aura-cooldown.ts:DarkAuraCooldownCommand.constructor (super(500))
    pub fn new() -> Rc<SimulationCommand> {
        SimulationCommand::custom(500.0, DarkAuraCooldownCommand)
    }
}

impl CustomCommand for DarkAuraCooldownCommand {
    // port of dark-aura-cooldown.ts:DarkAuraCooldownCommand.update
    fn update(&self, cmd: &SimulationCommand, _sim: &mut Simulation, dt: f64) {
        cmd.delay.set(cmd.delay.get() - dt);
        if cmd.delay.get() <= 0.0 {
            cmd.executed.set(true);
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// `pokemon.commands.some((command) => command instanceof DarkAuraCooldownCommand)` (idle-state.ts)
pub fn has_dark_aura_cooldown(sim: &Simulation, pokemon: Eid) -> bool {
    sim[pokemon].commands.iter().any(|c| c.custom_as::<DarkAuraCooldownCommand>().is_some())
}

pub struct DarkAuraStrategy;

impl AbilityStrategy for DarkAuraStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of dark-aura.ts:DarkAuraStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        sim[pokemon].commands.push(DarkAuraCooldownCommand::new());
        default_process(sim, pokemon, target, crit, prevent);
        let mut total_damage = 0.0;
        let damage = 10.0 + 0.5 * sim[pokemon].atk;
        let cells = sim.board.get_cells_in_radius(sim[pokemon].position_x, sim[pokemon].position_y, 2.0, false);
        for cell in cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    total_damage += v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true).taken_damage;
                }
            }
        }
        pokemon.handle_heal(sim, 15.0 + js::round(total_damage * 0.75), pokemon, 0.0, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DARK_AURA, DarkAuraStrategy);
}
