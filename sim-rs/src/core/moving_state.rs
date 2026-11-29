//! port of core/moving-state.ts
use crate::abilities::cast::cast_ability;
use crate::abilities::strategy;
use crate::core::board;
use crate::core::move_speed::get_move_speed;
use crate::core::pokemon_entity::Eid;
use crate::core::pokemon_state;
use crate::core::simulation::Simulation;
use crate::effects::HookKind;
use crate::enums::*;
use crate::js;
use crate::utils::distance::distance_c;
use crate::utils::pathfind::Occupancy;

// port of moving-state.ts:update
pub fn update(sim: &mut Simulation, pokemon: Eid, dt: f64, player: Option<usize>) {
    pokemon_state::update(sim, pokemon, dt, player);
    if sim[pokemon].cooldown <= 0.0 {
        sim[pokemon].cooldown = js::round(500.0 / get_move_speed(sim, pokemon)); // 500ms to move one cell at 50 speed
        let target_at_range = pokemon_state::get_nearest_target_at_range(sim, pokemon);
        if sim[pokemon].status.charm && pokemon.can_move(sim) {
            if let Some(origin) = sim[pokemon].status.charm_origin {
                let (ox, oy) = (sim[origin].position_x, sim[origin].position_y);
                if distance_c(sim[pokemon].position_x, sim[pokemon].position_y, ox, oy) > 1 {
                    move_(sim, pokemon, ox, oy);
                }
            }
        } else if sim[pokemon].pp >= sim[pokemon].max_pp && pokemon.can_cast(sim) && !strategy(sim[pokemon].skill).requires_target() {
            let skill = sim[pokemon].skill;
            cast_ability(sim, skill, pokemon, None, true, false);
        } else if target_at_range.is_some() {
            pokemon.to_attacking_state(sim);
        } else if sim[pokemon].passive == Passive::DRUMMER && {
            let team = sim[pokemon].team;
            sim.board.cells.iter().flatten().any(|e| sim[*e].team == team && sim[*e].passive != Passive::DRUMMER && sim[*e].passive != Passive::INANIMATE)
        } {
            crate::effects::passives::drum_beat(sim, pokemon);
        } else {
            let target_at_sight = pokemon_state::get_nearest_target_at_sight(sim, pokemon);
            if let Some(t) = target_at_sight {
                if pokemon.can_move(sim) {
                    move_(sim, pokemon, t.x, t.y);
                }
            }
        }
    } else {
        let p = &mut sim[pokemon];
        p.cooldown = js::max(0.0, p.cooldown - dt);
        if p.status.skydiving && p.cooldown <= 500.0 {
            // just landed, 500ms remaining cooldown to reposition
            p.status.skydiving = false;
        }
    }
}

// port of moving-state.ts:move
pub fn move_(sim: &mut Simulation, pokemon: Eid, cx: i32, cy: i32) {
    let p = &sim[pokemon];
    if p.types.has(Synergy::DARK) && p.range == 1.0 && p.passive != Passive::GUZZLORD && !p.status.locked {
        // dark jump
        if let Some(f) = board::get_farthest_target_coordinate_available_place(sim, pokemon, false) {
            let (x, y) = (f.x, f.y);
            if sim[pokemon].passive == Passive::STENCH {
                crate::effects::passives::stench_jump(sim, pokemon, x, y);
            }
            if sim[pokemon].passive == Passive::PARTING_SHOT && !sim[f.target].effects.has(EffectEnum::PARTING_SHOT) {
                crate::effects::passives::parting_shot(sim, pokemon, f.target, x, y);
            }
            let (old_x, old_y) = (sim[pokemon].position_x, sim[pokemon].position_y);
            board::swap_cells(sim, old_x, old_y, x, y);
            on_move(sim, pokemon, old_x, old_y, x, y);
        }
    } else {
        // Using pathfinding to get optimal path
        let range = sim[pokemon].range;
        let cells = sim.board.get_outer_range_cells(cx, cy, range, false);
        let mut occupancy = Occupancy::default();
        for (index, entity) in sim.board.cells.iter().enumerate() {
            if entity.is_some() {
                let index = index as i32;
                occupancy.insert(index % sim.board.columns, index / sim.board.columns);
            }
        }
        let start = (sim[pokemon].position_x, sim[pokemon].position_y);
        let goals = cells.into_iter().filter(|cell| cell.value.is_none()).map(|cell| (cell.x, cell.y));
        let next = occupancy.next_step(start, goals);
        if let Some((x, y)) = next {
            let (old_x, old_y) = start;
            sim[pokemon].action = "WALK";
            board::swap_cells(sim, old_x, old_y, x, y);
            on_move(sim, pokemon, old_x, old_y, x, y);
        }
    }
}

// port of moving-state.ts:onMove
pub fn on_move(sim: &mut Simulation, pokemon: Eid, old_x: i32, old_y: i32, new_x: i32, new_y: i32) {
    let o = board::orientation(sim, old_x, old_y, new_x, new_y, pokemon, None);
    sim[pokemon].orientation = o;
    for effect in pokemon.get_effects(sim, HookKind::OnMove) {
        effect.on_move(sim, pokemon, old_x, old_y, new_x, new_y);
    }
}

// port of moving-state.ts:onEnter
pub fn on_enter(sim: &mut Simulation, pokemon: Eid) {
    sim[pokemon].action = "WALK";
    sim[pokemon].cooldown = 0.0;
}

// port of moving-state.ts:onExit
pub fn on_exit(sim: &mut Simulation, pokemon: Eid) {
    if sim[pokemon].status.skydiving {
        sim[pokemon].status.skydiving = false;
    }
}
