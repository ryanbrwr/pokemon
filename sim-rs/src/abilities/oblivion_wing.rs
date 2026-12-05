//! port of core/abilities/oblivion-wing.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
#[allow(unused_imports)]
use crate::enums::*;
#[allow(unused_imports)]
use crate::js::{self, by_stars};
#[allow(unused_imports)]
use crate::models::status;

pub struct OblivionWingStrategy;

impl AbilityStrategy for OblivionWingStrategy {

    // port of oblivion-wing.ts:OblivionWingStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let team = sim[pokemon].team;
        let best_line = {
            let s = &*sim;
            let is_target = |cell: &crate::core::board::Cell| cell.value == Some(target);
            s.board.get_best_line(
                s[pokemon].position_x,
                s[pokemon].position_y,
                |cell| cell.value.map(|v| s[v].team != team && s[v].hp > 0.0).unwrap_or(false),
                Some(&is_target),
            )
        };
        if best_line.last().is_none() {
            return;
        }
        let damage = by_stars(&[30.0, 50.0, 70.0, 100.0], sim[pokemon].stars, 100.0);
        let mut total_damage = 0.0;
        for cell in best_line {
            if let Some(enemy) = cell.value {
                if sim[enemy].team != sim[pokemon].team && sim[enemy].hp > 0.0 {
                    total_damage += enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true).taken_damage;
                }
            }
        }
        if total_damage > 0.0 {
            pokemon.handle_heal(sim, js::round(0.5 * total_damage), pokemon, 0.0, false);
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::OBLIVION_WING, OblivionWingStrategy);
}
