//! port of core/abilities/syrup-bomb.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use std::cmp::Ordering;

pub struct SyrupBombStrategy;

fn js_cmp(d: f64) -> Ordering {
    if d < 0.0 {
        Ordering::Less
    } else if d > 0.0 {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

impl AbilityStrategy for SyrupBombStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of syrup-bomb.ts:SyrupBombStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let damage = by_stars(&[30.0, 40.0, 50.0, 100.0], sim[pokemon].stars, 100.0);
        let team = sim[pokemon].team;
        let mut enemies: Vec<Eid> = sim.board.entities().into_iter().filter(|c| sim[*c].team != team).collect();
        enemies.sort_by(|a, b| js_cmp(sim[*b].speed - sim[*a].speed));
        if let Some(&highest_speed_enemy) = enemies.first() {
            let speed_debuff = 30.0;
            highest_speed_enemy.add_speed(sim, -speed_debuff, pokemon, 1.0, crit, false);
            highest_speed_enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SYRUP_BOMB, SyrupBombStrategy);
}
