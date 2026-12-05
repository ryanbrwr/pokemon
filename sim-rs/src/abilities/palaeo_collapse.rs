//! port of core/abilities/palaeo-collapse.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::{Simulation, BOARD_HEIGHT, BOARD_WIDTH};
use crate::core::simulation_command::SimulationCommand;
use crate::data::synergy_tiers;
use crate::enums::{Ability, AttackType, Synergy};
use crate::js::{self, by_stars};
use crate::utils::distance::distance_c;

pub struct PalaeoCollapseStrategy;

// config/game/synergies.ts
const FOSSIL_SHIELD_PER_SYNERGY_TIER: [f64; 3] = [0.4, 0.7, 1.0];
const FOSSIL_ATK_BUFF_PER_SYNERGY_TIER: [f64; 3] = [0.4, 0.7, 1.0];

impl AbilityStrategy for PalaeoCollapseStrategy {
    // port of palaeo-collapse.ts:PalaeoCollapseStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[100.0, 200.0, 300.0, 400.0, 800.0], sim[pokemon].stars, 800.0);
        let radius = 3.0;
        let damage_reduction_over_distance = 0.2;
        let mut max_enemy_count = 0;
        let mut best_cell = (BOARD_WIDTH / 2, BOARD_HEIGHT / 2);
        let team = sim[pokemon].team;
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                let adjacent_enemies = sim.board.get_adjacent_cells(x, y, true).into_iter().filter(|c| c.value.map(|v| sim[v].team != team).unwrap_or(false)).count();
                if adjacent_enemies > max_enemy_count {
                    max_enemy_count = adjacent_enemies;
                    best_cell = (x, y);
                }
            }
        }
        let (bx, by) = best_cell;
        sim.commands.push(SimulationCommand::delayed(
            move |sim| {
                let units_in_radius = sim.board.get_cells_in_radius(bx, by, radius, true);
                let enemies_hit: Vec<Eid> = units_in_radius.iter().filter_map(|c| c.value).filter(|v| sim[*v].team != sim[pokemon].team).collect();
                for enemy in enemies_hit {
                    let distance = distance_c(bx, by, sim[enemy].position_x, sim[enemy].position_y) as f64;
                    let damage_multiplier = 1.0 - damage_reduction_over_distance * distance;
                    let final_damage = js::round(damage * damage_multiplier);
                    enemy.handle_special_damage(sim, final_damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                }

                let fossil_allies_in_radius: Vec<Eid> = units_in_radius
                    .iter()
                    .filter_map(|c| c.value)
                    .filter(|v| sim[*v].team == sim[pokemon].team && v.has_synergy(sim, Synergy::FOSSIL))
                    .collect();
                for ally in fossil_allies_in_radius {
                    if ally.has_synergy_effect(sim, Synergy::FOSSIL) {
                        let tiers = synergy_tiers(Synergy::FOSSIL);
                        let synergy_tier = tiers.iter().position(|e| sim[ally].effects.has(*e));
                        let shield_pct = synergy_tier.and_then(|t| FOSSIL_SHIELD_PER_SYNERGY_TIER.get(t).copied()).unwrap_or(1.0);
                        let shield = js::round(sim[ally].base_hp * shield_pct);
                        let attack_bonus = synergy_tier.and_then(|t| FOSSIL_ATK_BUFF_PER_SYNERGY_TIER.get(t).copied()).unwrap_or(1.0);
                        ally.add_shield(sim, shield, ally, 0.0, false);
                        let atk = sim[ally].base_atk * attack_bonus;
                        ally.add_attack(sim, atk, ally, 0.0, false, false);
                        ally.reset_cooldown(sim, 500.0, None);
                        for e in tiers.iter() {
                            sim[ally].effects.delete(*e);
                        }
                    }
                }
            },
            500.0,
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PALAEO_COLLAPSE, PalaeoCollapseStrategy);
}
