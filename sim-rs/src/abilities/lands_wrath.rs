//! port of core/abilities/lands-wrath.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};

pub struct LandsWrathStrategy;

impl AbilityStrategy for LandsWrathStrategy {
    // port of lands-wrath.ts:LandsWrathStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let stars = sim[pokemon].stars;
        let atk_damage = js::round(sim[pokemon].atk * by_stars(&[100.0, 100.0, 100.0, 200.0], stars, 200.0) / 100.0 * (1.0 + sim[pokemon].ap / 100.0));
        let (x, y) = (sim[target].position_x, sim[target].position_y);
        for cell in sim.board.get_adjacent_cells(x, y, true) {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    let stars = sim[pokemon].stars;
                    v.handle_special_damage(sim, by_stars(&[20.0, 30.0, 40.0, 80.0], stars, 80.0) + atk_damage, AttackType::SPECIAL, Some(pokemon), crit, false);
                    let stars = sim[pokemon].stars;
                    v.add_defense(sim, -by_stars(&[5.0, 5.0, 5.0, 10.0], stars, 10.0), pokemon, 1.0, crit, false);
                    let stars = sim[pokemon].stars;
                    v.add_special_defense(sim, -by_stars(&[5.0, 5.0, 5.0, 10.0], stars, 10.0), pokemon, 1.0, crit, false);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::LANDS_WRATH, LandsWrathStrategy);
}
