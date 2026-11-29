//! port of core/abilities/fake-tears.ts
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

pub struct FakeTearsStrategy;

impl AbilityStrategy for FakeTearsStrategy {

    // port of fake-tears.ts:FakeTearsStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let damage = by_stars(&[5.0, 10.0, 15.0, 30.0], sim[pokemon].stars, 30.0);
        board_for_each(sim, |sim, _x, _y, value| {
            if let Some(value) = value {
                if sim[pokemon].team != sim[value].team {
                    let duration = by_stars(&[3000.0, 3000.0, 3000.0, 6000.0], sim[pokemon].stars, 6000.0);
                    status::trigger_armor_reduction(sim, value, duration);
                    value.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        });
    }
}

/// `board.forEach((x, y, value) => ...)`: reads the cells live, row-major.
#[allow(dead_code)]
fn board_for_each(sim: &mut Simulation, mut f: impl FnMut(&mut Simulation, i32, i32, Option<Eid>)) {
    let (rows, cols) = (sim.board.rows, sim.board.columns);
    for y in 0..rows {
        for x in 0..cols {
            let v = sim.board.cells[(cols * y + x) as usize];
            f(sim, x, y, v);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FAKE_TEARS, FakeTearsStrategy);
}
