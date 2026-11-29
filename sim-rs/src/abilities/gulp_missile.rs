//! port of core/abilities/gulp-missile.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::pokemon_state;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType, Pkm};
use crate::js::by_stars;
use crate::models::pokemon_factory::create_pokemon_from_name;
use crate::utils::distance::distance_m;

pub struct GulpMissileStrategy;

impl AbilityStrategy for GulpMissileStrategy {
    // port of gulp-missile.ts:GulpMissileStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let mut missile_pkm = Pkm::ARROKUDA;
        let damage = by_stars(&[25.0, 40.0, 55.0, 110.0], sim[pokemon].stars, 110.0);
        if sim.chance(0.2, Some(pokemon)) {
            missile_pkm = Pkm::PIKACHU;
        }
        // createPokemonFromName(missilePkm, pokemon.player): player customs (shiny/emotion) are not modelled
        let missile = create_pokemon_from_name(sim, missile_pkm);
        if let Some(p) = pokemon.player(sim) {
            let s = missile_pkm.as_str().to_string();
            if !sim.players[p].pokemons_played.contains(&s) {
                sim.players[p].pokemons_played.push(s);
            }
        }
        let delay = distance_m(sim[target].position_x, sim[target].position_y, sim[pokemon].position_x, sim[pokemon].position_y) as f64 * 150.0 - 30.0;
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                if let Some(coord) = pokemon_state::get_nearest_available_place_coordinates(sim, target, None) {
                    let team = sim[pokemon].team;
                    let entity = sim.add_pokemon(missile, coord.x, coord.y, team, true, false);
                    sim[entity].pp = sim[entity].max_pp;
                    target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            },
            delay,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::GULP_MISSILE, GulpMissileStrategy);
}
