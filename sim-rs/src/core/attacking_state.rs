//! port of core/attacking-state.ts
use crate::abilities::cast::cast_ability;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::pokemon_state;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js;
use crate::utils::distance::distance_c;

// port of attacking-state.ts:update
pub fn update(sim: &mut Simulation, pokemon: Eid, dt: f64, player: Option<usize>) {
    pokemon_state::update(sim, pokemon, dt, player);

    if sim[pokemon].cooldown <= 0.0 {
        let speed_factor = crate::data::paralysis_speed_factor();
        let speed = if sim[pokemon].status.paralysis { sim[pokemon].speed * speed_factor } else { sim[pokemon].speed };
        pokemon.reset_cooldown(sim, 1000.0, Some(speed));

        // first, try to hit the same target than previous attack
        let mut target = sim.board.get_entity_on_cell(sim[pokemon].target_x, sim[pokemon].target_y);
        let previous_target = sim[pokemon].target_entity_id.filter(|t| sim.blue_team.has(*t) || sim.red_team.has(*t));

        if sim[pokemon].effects.has(EffectEnum::MERCILESS) && sim[pokemon].pp < sim[pokemon].max_pp {
            let candidates = pokemon_state::get_targets_at_range(sim, pokemon);
            let mut min_life = f64::INFINITY;
            for c in candidates {
                if sim[c].hp + sim[c].shield < min_life {
                    min_life = sim[c].hp + sim[c].shield;
                    target = Some(c);
                }
            }
        } else if sim[pokemon].status.confusion {
            target = pokemon_state::get_target_when_confused(sim, pokemon);
        } else if target.is_none() || target != sim[pokemon].target_entity_id {
            // previous target has moved, check if still at range
            match previous_target {
                Some(pt)
                    if pt.is_targettable(sim, pokemon)
                        && distance_c(sim[pokemon].position_x, sim[pokemon].position_y, sim[pt].position_x, sim[pt].position_y) as f64 <= sim[pokemon].range =>
                {
                    target = Some(pt); // updating target coordinates
                }
                _ => {
                    // if target is no longer alive or at range, retargeting
                    target = pokemon_state::get_nearest_target_at_range(sim, pokemon);
                }
            }
        } else if let Some(pt) = previous_target {
            if !pt.is_targettable(sim, pokemon) {
                // previous target is no longer targettable, retargeting
                target = pokemon_state::get_nearest_target_at_range(sim, pokemon);
            }
        }

        // no target at range, changing to moving state
        match target {
            Some(t) if !sim[pokemon].status.charm => {
                let (tx, ty) = (sim[t].position_x, sim[t].position_y);
                sim[pokemon].target_x = tx;
                sim[pokemon].target_y = ty;
                sim[pokemon].target_entity_id = Some(t);
                let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
                let o = board::orientation(sim, px, py, tx, ty, pokemon, Some(t));
                sim[pokemon].orientation = o;

                if sim[pokemon].pp >= sim[pokemon].max_pp && pokemon.can_cast(sim) {
                    // CAST ABILITY
                    let skill = sim[pokemon].skill;
                    cast_ability(sim, skill, pokemon, Some(t), true, false);
                } else {
                    // BASIC ATTACK
                    sim[pokemon].count.attack_count += 1.0;
                    let timings = get_attack_timings(sim, pokemon);
                    let cmd = SimulationCommand::attack(timings.delay_before_shoot + timings.travel_time, pokemon, t);
                    sim[pokemon].commands.push(cmd);
                }
            }
            _ => {
                let target_at_sight = pokemon_state::get_nearest_target_at_sight(sim, pokemon);
                if target_at_sight.is_some() {
                    pokemon.to_moving_state(sim);
                }
            }
        }
    } else {
        let p = &mut sim[pokemon];
        p.cooldown = js::max(0.0, p.cooldown - dt);
    }
}

// port of attacking-state.ts:onEnter
pub fn on_enter(sim: &mut Simulation, pokemon: Eid) {
    sim[pokemon].action = "ATTACK";
    sim[pokemon].cooldown = 0.0;
}

// port of attacking-state.ts:onExit
pub fn on_exit(sim: &mut Simulation, pokemon: Eid) {
    pokemon.set_target(sim, None);
}

pub use crate::core::attack_timings::{get_attack_timings, AttackTimings};
