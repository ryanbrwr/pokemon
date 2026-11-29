//! port of core/abilities/bone-armor.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::core::pokemon_entity::Team;
use crate::js::by_stars;
use std::cmp::Ordering;

pub struct BoneArmorStrategy;

fn js_cmp(d: f64) -> Ordering {
    if d < 0.0 {
        Ordering::Less
    } else if d > 0.0 {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

impl AbilityStrategy for BoneArmorStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of bone-armor.ts:BoneArmorStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let team = sim[pokemon].team;
        let mut enemies: Vec<Eid> = sim.board.entities().into_iter().filter(|c| sim[*c].team != team).collect();
        enemies.sort_by(|a, b| js_cmp(sim[*a].hp / sim[*a].max_hp - sim[*b].hp / sim[*b].max_hp));
        if let Some(&lowest_health_enemy) = enemies.first() {
            // (lowestHealthEnemy.team + 1) % 2
            let other = if sim[lowest_health_enemy].team == Team::BLUE_TEAM { Team::RED_TEAM } else { Team::BLUE_TEAM };
            if let Some((x, y)) = sim.get_closest_free_cell_to_pokemon_entity(lowest_health_enemy, Some(other)) {
                pokemon.move_to(sim, x, y, false);
            }
            let damage = by_stars(&[20.0, 40.0, 80.0, 160.0], sim[pokemon].stars, 160.0);
            let def_buff = by_stars(&[4.0, 8.0, 12.0, 24.0], sim[pokemon].stars, 24.0);
            let attack = lowest_health_enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            if attack.taken_damage > 0.0 {
                pokemon.handle_heal(sim, attack.taken_damage, pokemon, 0.0, false);
            }
            if attack.death {
                pokemon.add_defense(sim, def_buff, pokemon, 0.0, false, false);
                pokemon.add_special_defense(sim, def_buff, pokemon, 0.0, false, false);
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BONE_ARMOR, BoneArmorStrategy);
}
