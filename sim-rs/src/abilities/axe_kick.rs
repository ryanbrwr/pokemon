//! port of core/abilities/axe-kick.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
#[allow(unused_imports)]
use crate::core::simulation_command::SimulationCommand;
#[allow(unused_imports)]
use crate::enums::*;
#[allow(unused_imports)]
use crate::js::{self, by_stars};
#[allow(unused_imports)]
use crate::models::status;

pub struct AxeKickStrategy;

impl AbilityStrategy for AxeKickStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of axe-kick.ts:AxeKickStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let team = sim[pokemon].team;
        let mut highest_pp_enemies: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|e| sim[*e].team != team).collect();
        highest_pp_enemies.sort_by(|a, b| (sim[*b].pp - sim[*a].pp).partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal));
        let mut highest_pp_enemy: Option<Eid>;
        let mut free_spot: Option<(i32, i32)>;
        loop {
            highest_pp_enemy = if highest_pp_enemies.is_empty() { None } else { Some(highest_pp_enemies.remove(0)) };
            free_spot = highest_pp_enemy.and_then(|h| sim.board.get_closest_available_place(sim[h].position_x, sim[h].position_y)).map(|c| (c.x, c.y));
            if !(!highest_pp_enemies.is_empty() && (highest_pp_enemy.is_none() || free_spot.is_none())) {
                break;
            }
        }
        if let (Some(enemy), Some((fx, fy))) = (highest_pp_enemy, free_spot) {
            pokemon.move_to(sim, fx, fy, false);
            let damage = by_stars(&[25.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
            enemy.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            let pp_burn = by_stars(&[15.0, 15.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
            enemy.add_pp(sim, -pp_burn, pokemon, 1.0, crit);
            if sim.chance(0.3, Some(pokemon)) {
                status::trigger_confusion(sim, enemy, 3000.0, Some(pokemon), false);
            }
        }
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::AXE_KICK, AxeKickStrategy);
}
