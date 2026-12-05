//! port of core/abilities/oceanic-operetta.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType, Synergy};
use crate::js::by_stars;
use crate::models::status;

pub struct OceanicOperettaStrategy;

const NB_WAVES: i32 = 5;
const NB_PP: f64 = 10.0;
const RADIUS: f64 = 3.0;

// port of oceanic-operetta.ts:applyWave
fn apply_wave(sim: &mut Simulation, pokemon: Eid, damage: f64, crit: bool) {
    status::heal_burn(sim, pokemon);
    let pokemons_hit: Vec<Eid> =
        sim.board.get_cells_in_radius(sim[pokemon].position_x, sim[pokemon].position_y, RADIUS, false).into_iter().filter_map(|c| c.value).collect();
    for p in pokemons_hit {
        if sim[p].team != sim[pokemon].team {
            let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
            let (x, y) = (sim[p].position_x, sim[p].position_y);
            let orientation = board::orientation(sim, px, py, x, y, pokemon, None);
            let destination = sim.board.get_knock_back_place(x, y, orientation);
            if let Some((dx, dy)) = destination {
                p.move_to(sim, dx, dy, true);
                p.reset_cooldown(sim, 500.0, None);
            }
            p.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        } else {
            status::heal_burn(sim, p);
            if p.has_synergy(sim, Synergy::SOUND) {
                p.add_pp(sim, NB_PP, pokemon, 1.0, crit);
            }
        }
    }
}

impl AbilityStrategy for OceanicOperettaStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of oceanic-operetta.ts:OceanicOperettaStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[10.0, 20.0, 40.0, 60.0, 100.0], sim[pokemon].stars, 100.0);
        for i in 0..NB_WAVES {
            sim[pokemon].commands.push(SimulationCommand::delayed(move |sim| apply_wave(sim, pokemon, damage, crit), i as f64 * 1000.0));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::OCEANIC_OPERETTA, OceanicOperettaStrategy);
}
