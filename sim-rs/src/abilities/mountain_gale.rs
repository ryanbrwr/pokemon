//! port of core/abilities/mountain-gale.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};

pub struct MountainGaleStrategy;



// `[...pokemon.effectsSet.values()].find(e => e instanceof BergmiteOnBackEffect)?.stacks ?? 0`
fn bergmite_stacks(sim: &Simulation, pokemon: Eid) -> f64 {
    sim[pokemon]
        .effects_set
        .values()
        .into_iter()
        .find_map(|e| crate::effects::downcast::<crate::effects::passives::BergmiteOnBackEffect>(&e).map(|b| b.stacks.get()))
        .unwrap_or(0.0)
}

impl AbilityStrategy for MountainGaleStrategy {
    // port of mountain-gale.ts:MountainGaleStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        let is_first_cast = sim[pokemon].count.ult == 0.0;
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let damage = 40.0;
        let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
        let team = sim[pokemon].team;
        let mut targets: Vec<Eid> = sim.board.get_adjacent_cells(px, py, false).into_iter().filter_map(|c| c.value).filter(|v| sim[*v].team != team).collect();
        if targets.is_empty() || !targets.contains(&target) {
            targets.push(target);
        }
        let nb_hits = by_stars(&[1.0, 3.0, 5.0, 10.0], sim[pokemon].stars, 10.0);
        let nb_bergmites = if is_first_cast {
            // `max(MaxTroopersPerPkm[pokemon.name] ?? 0)(stacks)`
            let max_troopers = crate::data::data().config["pokemons"]["MaxTroopersPerPkm"][sim[pokemon].name.as_str()].as_f64().unwrap_or(0.0);
            js::at_most(max_troopers, bergmite_stacks(sim, pokemon))
        } else {
            0.0
        };
        let mut i = 0.0;
        while i < nb_hits + nb_bergmites {
            let t = sim.pick_random_in(&targets).unwrap();
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    crate::models::status::trigger_flinch_on(sim, t, pokemon, 3000.0, None);
                    t.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                },
                200.0 * i,
            ));
            i += 1.0;
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MOUNTAIN_GALE, MountainGaleStrategy);
}
