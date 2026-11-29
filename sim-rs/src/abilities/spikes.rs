//! port of core/abilities/spikes.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType, EffectEnum};
use crate::js::{self, by_stars};
use crate::utils::random::pick_n_random_in;

pub struct SpikesStrategy;

impl AbilityStrategy for SpikesStrategy {
    // port of spikes.ts:SpikesStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, true);
        let Some(target) = target else { return };
        let nb_spikes = js::round(6.0 * (1.0 + sim[pokemon].ap / 100.0));
        let front = board::get_cells_in_front(sim, pokemon, target, 3);
        let n = if nb_spikes > 0.0 { nb_spikes as usize } else { 0 };
        let cells = pick_n_random_in(&mut sim.rng, &front, n);
        let damage = by_stars(&[25.0, 50.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        for cell in cells {
            board::add_board_effect(sim, cell.x, cell.y, EffectEnum::SPIKES);
            if let Some(v) = cell.value {
                if sim[v].team != sim[pokemon].team {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SPIKES, SpikesStrategy);
}
