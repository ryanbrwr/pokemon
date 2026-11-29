//! port of core/abilities/stockpile.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};

pub struct StockpileStrategy;

impl AbilityStrategy for StockpileStrategy {
    // port of stockpile.ts:StockpileStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        if sim[pokemon].count.ult % 4.0 == 0.0 {
            // spit up: propel the user to the backline and deal max HP based SPECIAL damage to the target
            let Some(target) = target else { return };
            let damage = js::ceil(by_stars(&[0.5, 0.5, 0.5, 1.0], sim[pokemon].stars, 1.0) * sim[pokemon].max_hp);
            target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            // move to backline
            let (px, py, team) = (sim[pokemon].position_x, sim[pokemon].position_y, sim[pokemon].team);
            if let Some(corner) = sim.board.get_teleportation_cell(px, py, Some(team)) {
                pokemon.move_to(sim, corner.x, corner.y, false);
            }
            // retrieve base stats
            let p = &mut sim[pokemon];
            p.max_hp = p.base_hp;
            p.hp = js::min(p.hp, p.max_hp);
            pokemon.add_speed(sim, 30.0, pokemon, 0.0, false, false);
        } else {
            let v = by_stars(&[30.0, 40.0, 50.0, 100.0], sim[pokemon].stars, 100.0);
            pokemon.add_max_hp(sim, v, pokemon, 1.0, crit, false);
            pokemon.add_speed(sim, -10.0, pokemon, 0.0, false, false);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::STOCKPILE, StockpileStrategy);
}
