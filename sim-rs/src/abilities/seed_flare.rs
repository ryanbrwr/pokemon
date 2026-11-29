//! port of core/abilities/seed-flare.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct SeedFlareStrategy;

impl AbilityStrategy for SeedFlareStrategy {
    // port of seed-flare.ts:SeedFlareStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[20.0, 25.0, 30.0, 35.0, 70.0], sim[pokemon].stars, 70.0);
        let sp_def_debuff = by_stars(&[-3.0, -3.0, -3.0, -3.0, -6.0], sim[pokemon].stars, -6.0);
        let (x, y) = (sim[pokemon].position_x, sim[pokemon].position_y);
        for cell in sim.board.get_cells_in_radius(x, y, 5.0, false) {
            if let Some(v) = cell.value {
                if sim[pokemon].team != sim[v].team {
                    v.add_special_defense(sim, sp_def_debuff, pokemon, 0.0, false, false);
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SEED_FLARE, SeedFlareStrategy);
}
