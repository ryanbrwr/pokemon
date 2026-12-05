//! port of core/abilities/dark-aura.ts (DarkAuraCooldownCommand: SimulationCommand::dark_aura_cooldown)
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js;

pub struct DarkAuraStrategy;

impl AbilityStrategy for DarkAuraStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of dark-aura.ts:DarkAuraStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        sim[pokemon].commands.push(SimulationCommand::dark_aura_cooldown());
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
