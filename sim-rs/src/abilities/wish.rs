//! port of core/abilities/wish.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;
use crate::models::status;
use std::cmp::Ordering;

pub struct WishStrategy;

fn js_cmp(d: f64) -> Ordering {
    if d < 0.0 {
        Ordering::Less
    } else if d > 0.0 {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

impl AbilityStrategy for WishStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of wish.ts:WishStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let team = sim[pokemon].team;
        let mut allies: Vec<Eid> = sim.board.entities().into_iter().filter(|c| sim[*c].team == team).collect();
        allies.sort_by(|a, b| js_cmp(sim[*a].hp / sim[*a].max_hp - sim[*b].hp / sim[*b].max_hp));
        let shield = by_stars(&[30.0, 60.0, 120.0, 240.0], sim[pokemon].stars, 240.0);
        if let Some(&lowest_health_ally) = allies.first() {
            lowest_health_ally.add_shield(sim, shield, pokemon, 1.0, crit);
            status::trigger_protect(sim, lowest_health_ally, 1500.0);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::WISH, WishStrategy);
}
