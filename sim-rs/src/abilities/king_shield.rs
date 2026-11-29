//! port of core/abilities/king-shield.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::pokemon_state;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{pkm_index, Ability, Passive, Pkm};
use crate::js::by_stars;
use crate::models::status;

pub struct KingShieldStrategy;

fn add_pokemon_played(sim: &mut Simulation, pokemon: Eid, name: Pkm) {
    if let Some(p) = pokemon.player(sim) {
        let s = name.as_str().to_string();
        if !sim.players[p].pokemons_played.contains(&s) {
            sim.players[p].pokemons_played.push(s);
        }
    }
}

impl AbilityStrategy for KingShieldStrategy {
    // port of king-shield.ts:KingShieldStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let duration = 1500.0;
        let shield = by_stars(&[10.0, 20.0, 40.0, 80.0], sim[pokemon].stars, 80.0);
        status::trigger_protect(sim, pokemon, duration);
        pokemon.add_shield(sim, shield, pokemon, 1.0, crit);
        if let Some(farthest_target) = pokemon_state::get_farthest_target(sim, pokemon, None) {
            let (x, y) = (sim[farthest_target].position_x, sim[farthest_target].position_y);
            pokemon.move_to(sim, x, y, true);
        }
        if sim[pokemon].passive == Passive::AEGISLASH && sim[pokemon].name == Pkm::AEGISLASH {
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    pokemon.add_attack(sim, 10.0, pokemon, 0.0, false, false);
                    pokemon.add_defense(sim, -5.0, pokemon, 0.0, false, false);
                    pokemon.add_special_defense(sim, -5.0, pokemon, 0.0, false, false);
                    sim[pokemon].name = Pkm::AEGISLASH_BLADE;
                    sim[pokemon].index = pkm_index(Pkm::AEGISLASH_BLADE).unwrap_or("");
                    add_pokemon_played(sim, pokemon, Pkm::AEGISLASH_BLADE);
                },
                1500.0,
            ));
        } else if sim[pokemon].passive == Passive::AEGISLASH && sim[pokemon].name == Pkm::AEGISLASH_BLADE {
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    pokemon.add_attack(sim, -10.0, pokemon, 0.0, false, false);
                    pokemon.add_defense(sim, 5.0, pokemon, 0.0, false, false);
                    pokemon.add_special_defense(sim, 5.0, pokemon, 0.0, false, false);
                    sim[pokemon].name = Pkm::AEGISLASH;
                    sim[pokemon].index = pkm_index(Pkm::AEGISLASH).unwrap_or("");
                },
                1500.0,
            ));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::KING_SHIELD, KingShieldStrategy);
}
