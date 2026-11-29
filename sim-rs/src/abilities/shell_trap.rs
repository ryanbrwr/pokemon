//! port of core/abilities/shell-trap.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
#[allow(unused_imports)]
use crate::core::simulation_command::SimulationCommand;
#[allow(unused_imports)]
use crate::enums::*;
#[allow(unused_imports)]
use crate::js::{self, by_stars};
#[allow(unused_imports)]
use crate::models::status;

pub struct ShellTrapStrategy;

impl AbilityStrategy for ShellTrapStrategy {

    // port of shell-trap.ts:ShellTrapStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        if sim[pokemon].shield > 0.0 {
            let damage = by_stars(&[50.0, 50.0, 50.0, 100.0], sim[pokemon].stars, 100.0) + sim[pokemon].shield;
            let cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, true);
            for cell in cells {
                if let Some(v) = cell.value {
                    if sim[pokemon].team != sim[v].team {
                        v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    }
                }
            }
            sim[pokemon].shield = 0.0;
            for effect in pokemon.get_effects(sim, crate::effects::HookKind::OnShieldDepleted) {
                effect.on_shield_depleted(sim, &crate::effects::OnShieldDepletedArgs { pokemon, attacker: Some(pokemon), damage });
            }
        } else {
            let shield = by_stars(&[25.0, 50.0, 75.0, 150.0], sim[pokemon].stars, 150.0);
            pokemon.add_shield(sim, shield, pokemon, 1.0, crit);
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SHELL_TRAP, ShellTrapStrategy);
}
