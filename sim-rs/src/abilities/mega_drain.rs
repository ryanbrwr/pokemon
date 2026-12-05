//! port of core/abilities/mega-drain.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};

pub struct MegaDrainStrategy;

impl AbilityStrategy for MegaDrainStrategy {
    // port of mega-drain.ts:MegaDrainStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[15.0, 30.0, 60.0, 120.0, 200.0], sim[pokemon].stars, 200.0);
        let adjacent_cells = sim.board.get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false);
        let mut total_damage_dealt = 0.0;
        for cell in adjacent_cells {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    total_damage_dealt += v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true).taken_damage;
                }
            }
        }
        pokemon.handle_heal(sim, js::ceil(total_damage_dealt * 0.5), pokemon, 0.0, false);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::MEGA_DRAIN, MegaDrainStrategy);
}
