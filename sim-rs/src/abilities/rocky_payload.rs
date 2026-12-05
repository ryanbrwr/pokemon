//! port of core/abilities/rocky-payload.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::move_speed::get_move_speed;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType, EffectEnum};
use crate::js::{self, by_stars};
use crate::utils::distance::distance_e;

// port of rocky-payload.ts:rockyPayloadEffect
pub fn rocky_payload_effect(sim: &mut Simulation, pokemon: Eid, crit: bool, departure: (i32, i32), destination: (i32, i32)) {
    let base_damage = by_stars(&[10.0, 20.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
    let def_factor = 1.0;

    if sim[pokemon].effects.has(EffectEnum::ROCKY_PAYLOAD_COOLDOWN) {
        return;
    }
    sim[pokemon].effects.add(EffectEnum::ROCKY_PAYLOAD_COOLDOWN);
    sim[pokemon].commands.push(SimulationCommand::delayed(
        move |sim| {
            sim[pokemon].effects.delete(EffectEnum::ROCKY_PAYLOAD_COOLDOWN);
        },
        250.0,
    ));

    let cells = sim.board.get_cells_between(departure.0, departure.1, destination.0, destination.1);
    let team = sim[pokemon].team;
    let enemies_in_the_path: Vec<Eid> = cells.iter().filter_map(|c| c.value).filter(|v| sim[*v].team != team).collect();
    let mut nearest_enemy_in_the_path = enemies_in_the_path.first().copied();
    if nearest_enemy_in_the_path.is_none() {
        let enemies: Vec<Eid> = sim.board.cells.iter().flatten().copied().filter(|e| sim[*e].team != team).collect();
        let path_center = cells.get(cells.len() / 2).map(|c| (c.x, c.y)).unwrap_or(destination);
        let d = |e: Eid| distance_e(sim[e].position_x, sim[e].position_y, path_center.0, path_center.1);
        nearest_enemy_in_the_path = enemies.iter().copied().reduce(|a, b| if d(a) < d(b) { a } else { b });
        if nearest_enemy_in_the_path.is_none() {
            // upstream `enemies.reduce(...)` without an initial value throws on an empty board
            sim.unsupported("ability:ROCKY_PAYLOAD:reduce-of-empty-array");
            return;
        }
    }

    if let Some(nearest) = nearest_enemy_in_the_path {
        let (nx, ny) = (sim[nearest].position_x, sim[nearest].position_y);
        let to_bomb_distance = distance_e(departure.0, departure.1, nx, ny);
        let from_bomb_distance = distance_e(nx, ny, destination.0, destination.1);
        let duration = js::round(500.0 / get_move_speed(sim, pokemon));
        let bomb_fall_delay = 300.0;
        let drop_delay = js::round((duration * to_bomb_distance) / (to_bomb_distance + from_bomb_distance));
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                let damage = js::round(base_damage + def_factor * sim[pokemon].def);
                nearest.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
            },
            bomb_fall_delay + drop_delay,
        ));
    }
}

pub struct RockyPayloadStrategy;

impl AbilityStrategy for RockyPayloadStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of rocky-payload.ts:RockyPayloadStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let fly_away_cell = pokemon.fly_away(sim, Some(false), None);
        if let Some(c) = fly_away_cell {
            let departure = (sim[pokemon].position_x, sim[pokemon].position_y);
            rocky_payload_effect(sim, pokemon, crit, departure, (c.x, c.y));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ROCKY_PAYLOAD, RockyPayloadStrategy);
}
