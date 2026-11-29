//! port of core/abilities/electro-web.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType, Item};
use crate::js::by_stars;

pub struct ElectroWebStrategy;

impl AbilityStrategy for ElectroWebStrategy {
    // port of electro-web.ts:ElectroWebStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let steal = by_stars(&[15.0, 30.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        let damage = by_stars(&[15.0, 30.0, 60.0, 120.0], sim[pokemon].stars, 120.0);
        let (x, y) = (sim[pokemon].position_x, sim[pokemon].position_y);
        for cell in sim.board.get_adjacent_cells(x, y, false) {
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                    if !sim[v].items.has(Item::TWIST_BAND) {
                        v.add_speed(sim, -steal, pokemon, 1.0, crit, false);
                        pokemon.add_speed(sim, steal, pokemon, 1.0, crit, false);
                    }
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ELECTRO_WEB, ElectroWebStrategy);
}
