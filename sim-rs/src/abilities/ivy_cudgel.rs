//! port of core/abilities/ivy-cudgel.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType, Passive};
use crate::js::{self, by_stars};
use crate::models::status;

pub struct IvyCudgelStrategy;




impl AbilityStrategy for IvyCudgelStrategy {
    // port of ivy-cudgel.ts:IvyCudgelStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[50.0, 75.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        let passive = sim[pokemon].passive;
        let team = sim[pokemon].team;
        let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
        if passive == Passive::OGERPON_TEAL {
            let nb_adjacent_enemies =
                sim.board.get_adjacent_cells(px, py, true).iter().filter(|c| c.value.map(|v| sim[v].team != team).unwrap_or(false)).count() as f64;
            pokemon.add_attack(sim, 6.0 * nb_adjacent_enemies, pokemon, 1.0, crit, false);
        } else if passive == Passive::OGERPON_WELLSPRING {
            for cell in sim.board.get_adjacent_cells(px, py, false) {
                if let Some(v) = cell.value {
                    if sim[v].team == sim[pokemon].team {
                        v.add_pp(sim, 25.0, pokemon, 1.0, crit);
                        v.handle_heal(sim, 50.0, pokemon, 1.0, crit);
                    }
                }
            }
        } else if passive == Passive::OGERPON_HEARTHFLAME {
            for cell in sim.board.get_adjacent_cells(px, py, false) {
                if let Some(v) = cell.value {
                    if sim[v].team != sim[pokemon].team {
                        v.handle_special_damage(sim, 30.0, AttackType::SPECIAL, Some(pokemon), crit, true);
                        crate::models::status::trigger_burn_on(sim, v, pokemon, 5000.0, Some(v));
                    }
                }
            }
        } else if passive == Passive::OGERPON_CORNERSTONE {
            for cell in sim.board.get_adjacent_cells(px, py, false) {
                if let Some(v) = cell.value {
                    if sim[v].team != sim[pokemon].team {
                        crate::models::status::trigger_flinch_on(sim, v, pokemon, 5000.0, None);
                    }
                }
            }
            let flat_duration = 1000.0;
            let duration_with_ap = flat_duration * (2.0 + sim[pokemon].ap / 100.0);
            let crit_scaling_factor = 0.5;
            let protect_duration =
                js::round(duration_with_ap * if crit { 1.0 + (sim[pokemon].crit_power - 1.0) * crit_scaling_factor } else { 1.0 });
            status::trigger_protect(sim, pokemon, protect_duration);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::IVY_CUDGEL, IvyCudgelStrategy);
}
