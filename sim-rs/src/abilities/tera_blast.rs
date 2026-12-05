//! port of core/abilities/tera-blast.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{Ability, AttackType, Synergy};
use crate::js::by_stars;
use crate::utils::orientation::ORIENTATION_ARRAY;

pub struct TeraBlastStrategy;

impl AbilityStrategy for TeraBlastStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of tera-blast.ts:TeraBlastStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let active_synergies: Vec<Synergy> = Synergy::ALL.iter().copied().filter(|t| pokemon.has_synergy_effect(sim, *t)).collect();
        let damage = by_stars(&[40.0, 80.0, 120.0, 200.0, 300.0], sim[pokemon].stars, 300.0);
        for orientation in ORIENTATION_ARRAY {
            let ty = sim.pick_random_in(&active_synergies).unwrap_or(Synergy::NORMAL);
            // TeraShardsBySynergy[type] only feeds the broadcast (visual)
            board::effect_in_orientation(sim, pokemon, Err(orientation), None, |sim, cell| {
                let Some(v) = cell.value else { return };
                if sim[v].team == sim[pokemon].team {
                    let r = sim[v].ref_to_board_pokemon;
                    if !sim.pokemons[r.0 as usize].types.has(ty) {
                        sim[v].types.add(ty);
                        if !v.is_ghost_opponent(sim) {
                            sim.pokemons[r.0 as usize].types.add(ty);
                        }
                    }
                } else {
                    v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            });
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TERA_BLAST, TeraBlastStrategy);
}
