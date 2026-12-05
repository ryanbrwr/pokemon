//! port of core/abilities/never-ending-nightmare.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use crate::models::status;

pub struct NeverEndingNightmareStrategy;

const SILENCE_DURATION: f64 = 5000.0;
const CURSED_DAMAGE_MULTIPLIER: f64 = 1.3;
const PHANTOM_HANDS_COUNT: i32 = 5;
const RADIUS: f64 = 4.0;

fn enemies_in_range(sim: &Simulation, pokemon: Eid) -> Vec<Eid> {
    let team = sim[pokemon].team;
    sim.board
        .get_cells_in_radius(sim[pokemon].position_x, sim[pokemon].position_y, RADIUS, false)
        .into_iter()
        .filter_map(|c| c.value)
        .filter(|e| team != sim[*e].team)
        .collect()
}

fn is_cursed(sim: &Simulation, e: Eid) -> bool {
    let s = &sim[e].status;
    s.curse_fate || s.curse_torment || s.curse_vulnerability || s.curse_weakness
}

impl AbilityStrategy for NeverEndingNightmareStrategy {
    fn can_crit_by_default(&self) -> bool {
        true
    }
    // port of never-ending-nightmare.ts:NeverEndingNightmareStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[30.0, 60.0, 100.0, 150.0, 200.0], sim[pokemon].stars, 200.0);

        let in_range = enemies_in_range(sim, pokemon);
        let cursed: Vec<Eid> = in_range.iter().copied().filter(|e| is_cursed(sim, *e)).collect();
        let candidate_targets_len = cursed.len() + in_range.len();

        for enemy in in_range.iter().copied() {
            status::trigger_silence(sim, enemy, SILENCE_DURATION, Some(pokemon));
        }

        for i in 0..PHANTOM_HANDS_COUNT {
            if candidate_targets_len == 0 {
                break;
            }
            sim.commands.push(SimulationCommand::delayed(
                move |sim| {
                    // need to recalculate enemies in range and cursed enemies for each hand strike
                    let in_range = enemies_in_range(sim, pokemon);
                    let cursed: Vec<Eid> = in_range.iter().copied().filter(|e| is_cursed(sim, *e)).collect();
                    let mut candidate_targets = cursed.clone();
                    candidate_targets.extend(in_range.iter().copied());
                    for enemy in in_range.iter().copied() {
                        status::trigger_silence(sim, enemy, SILENCE_DURATION, Some(pokemon));
                    }
                    if let Some(target) = sim.pick_random_in(&candidate_targets) {
                        let is_cursed = cursed.contains(&target);
                        target.handle_special_damage(
                            sim,
                            damage * if is_cursed { CURSED_DAMAGE_MULTIPLIER } else { 1.0 },
                            AttackType::SPECIAL,
                            Some(pokemon),
                            crit,
                            true,
                        );
                    }
                },
                i as f64 * 1000.0,
            ));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::NEVER_ENDING_NIGHTMARE, NeverEndingNightmareStrategy);
}
