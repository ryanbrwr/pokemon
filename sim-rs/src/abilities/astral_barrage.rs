//! port of core/abilities/astral-barrage.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::move_speed::get_move_speed;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};

pub struct AstralBarrageStrategy;

impl AbilityStrategy for AstralBarrageStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of astral-barrage.ts:AstralBarrageStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let corner = sim.board.get_teleportation_cell(sim[pokemon].position_x, sim[pokemon].position_y, Some(sim[pokemon].team));
        if let Some(corner) = corner {
            pokemon.move_to(sim, corner.x, corner.y, false);
        }
        let damage_per_ghost = 20.0;
        let mut enemies: Vec<Eid> = vec![];
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(tg) = sim.board.get_entity_on_cell(x, y) {
                    if sim[pokemon].team != sim[tg].team {
                        enemies.push(tg);
                    }
                }
            }
        }
        let nb_ghosts = by_stars(&[3.0, 5.0, 7.0, 13.0], sim[pokemon].stars, 13.0) * (1.0 + sim[pokemon].ap / 100.0);
        let delay = js::round(500.0 / get_move_speed(sim, pokemon)) / (nb_ghosts + 1.0);
        let mut i = 0.0;
        while i < nb_ghosts {
            let random_target = sim.pick_random_in(&enemies);
            match random_target {
                Some(random_target) => {
                    sim[pokemon].commands.push(SimulationCommand::delayed(
                        move |sim| {
                            if sim[random_target].hp > 0.0 {
                                random_target.handle_special_damage(sim, damage_per_ghost, AttackType::SPECIAL, Some(pokemon), crit, false);
                            }
                        },
                        delay * (i + 1.0),
                    ));
                }
                None => {
                    // upstream throws (randomTarget.positionX of undefined) when the command runs
                    sim.unsupported("ability:ASTRAL_BARRAGE:no-enemy");
                }
            }
            i += 1.0;
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ASTRAL_BARRAGE, AstralBarrageStrategy);
}
