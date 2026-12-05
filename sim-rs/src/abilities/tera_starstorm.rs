//! port of core/abilities/tera-starstorm.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::{Simulation, BOARD_HEIGHT, BOARD_WIDTH};
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType, Synergy};
use crate::js::by_stars;

pub struct TeraStarstormStrategy;

impl AbilityStrategy for TeraStarstormStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of tera-starstorm.ts:TeraStarstormStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let active_synergies: Vec<Synergy> = Synergy::ALL.iter().copied().filter(|t| pokemon.has_synergy_effect(sim, *t)).collect();
        let damage = by_stars(&[40.0, 60.0, 80.0, 120.0, 150.0], sim[pokemon].stars, 150.0);
        let number_of_projectiles = by_stars(&[6.0, 12.0, 20.0, 40.0, 100.0], sim[pokemon].stars, 100.0);

        let mut i = 0.0;
        while i < number_of_projectiles {
            let active_synergies = active_synergies.clone();
            sim[pokemon].commands.push(SimulationCommand::delayed(
                move |sim| {
                    let x = sim.random_between(0.0, (BOARD_WIDTH - 1) as f64) as i32;
                    let y = sim.random_between(0.0, (BOARD_HEIGHT - 1) as f64) as i32;
                    let ty = sim.pick_random_in(&active_synergies).unwrap_or(Synergy::NORMAL);
                    sim[pokemon].commands.push(SimulationCommand::delayed(
                        move |sim| {
                            let Some(value) = sim.board.get_entity_on_cell(x, y) else { return };
                            if sim[value].status.resurrecting || sim[value].hp <= 0.0 {
                                return;
                            }
                            if sim[value].team == sim[pokemon].team {
                                let r = sim[value].ref_to_board_pokemon;
                                if !sim.pokemons[r.0 as usize].types.has(ty) {
                                    sim[value].types.add(ty);
                                    if sim.chance(1.0 / 10.0, Some(pokemon)) && !value.is_ghost_opponent(sim) {
                                        sim.pokemons[r.0 as usize].types.add(ty);
                                    }
                                }
                            } else {
                                value.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                            }
                        },
                        400.0,
                    ));
                },
                i * 100.0,
            ));
            i += 1.0;
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TERA_STARSTORM, TeraStarstormStrategy);
}
