//! port of core/abilities/shadow-force.ts
#![allow(unused_imports)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::{Simulation, BOARD_HEIGHT, BOARD_WIDTH};
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, by_stars};
use crate::models::status;

pub struct ShadowForceStrategy;

impl AbilityStrategy for ShadowForceStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of shadow-force.ts:ShadowForceStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[30.0, 45.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        sim[pokemon].index = pkm_index(Pkm::ORIGIN_GIRATINA).unwrap_or("");
        sim[pokemon].skill = Ability::SHADOW_CLAW;
        pokemon.to_moving_state(sim);
        if let Some(p) = pokemon.player(sim) {
            let n = Pkm::ORIGIN_GIRATINA.as_str().to_string();
            if !sim.players[p].pokemons_played.contains(&n) {
                sim.players[p].pokemons_played.push(n);
            }
        }
        let opponent_team = if sim[pokemon].team == Team::BLUE_TEAM { Team::RED_TEAM } else { Team::BLUE_TEAM };
        if let Some((x, y)) = pokemon_state::get_most_surrounded_coordinate_available_place(sim, opponent_team) {
            pokemon.move_to(sim, x, y, false);
        }
        let adjacent_enemies: Vec<Eid> = sim
            .board
            .get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false)
            .into_iter()
            .filter_map(|c| c.value)
            .filter(|v| sim[*v].team != sim[pokemon].team)
            .collect();
        for enemy in adjacent_enemies {
            let s = &mut sim[enemy].status;
            if s.protect {
                s.protect = false;
                s.protect_cooldown = 0.0;
            }
            if s.reflect {
                s.reflect = false;
                s.reflect_cooldown = 0.0;
            }
            if s.magic_bounce {
                s.magic_bounce = false;
                s.magic_bounce_cooldown = 0.0;
            }
            enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SHADOW_FORCE, ShadowForceStrategy);
}
