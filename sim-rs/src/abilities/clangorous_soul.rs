//! port of core/abilities/clangorous-soul.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::Ability;
use crate::js::by_stars;

pub struct ClangorousSoulStrategy;

impl AbilityStrategy for ClangorousSoulStrategy {
    // port of clangorous-soul.ts:ClangorousSoulStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let buff = by_stars(&[2.0, 4.0, 8.0, 16.0], sim[pokemon].stars, 16.0);
        let (x, y) = (sim[pokemon].position_x, sim[pokemon].position_y);
        for cell in sim.board.get_adjacent_cells(x, y, true) {
            if let Some(v) = cell.value {
                if sim[pokemon].team == sim[v].team {
                    v.add_attack(sim, buff, pokemon, 1.0, crit, false);
                    v.add_defense(sim, buff, pokemon, 1.0, crit, false);
                    v.add_special_defense(sim, buff, pokemon, 1.0, crit, false);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::CLANGOROUS_SOUL, ClangorousSoulStrategy);
}
