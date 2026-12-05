//! port of core/abilities/dynamax-cannon.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
#[allow(unused_imports)]
use crate::enums::*;
#[allow(unused_imports)]
use crate::js::{self, by_stars};
use crate::core::simulation_command::SimulationCommand;
#[allow(unused_imports)]
use crate::models::status;

pub struct DynamaxCannonStrategy;

impl AbilityStrategy for DynamaxCannonStrategy {

    // port of dynamax-cannon.ts:DynamaxCannonStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let damage_ratio = by_stars(&[0.3, 0.4, 0.5, 0.7], sim[pokemon].stars, 0.7);
        let (position_x, position_y) = (sim[pokemon].position_x, sim[pokemon].position_y);
        // board.getLineEnd
        let angle_to_target = js::atan2((sim[target].position_y - position_y) as f64, (sim[target].position_x - position_x) as f64);
        let distance = 12.0;
        let final_x = js::round(position_x as f64 + distance * js::cos(angle_to_target)) as i32;
        let final_y = js::round(position_y as f64 + distance * js::sin(angle_to_target)) as i32;
        let charge_duration = crate::data::data().config["abilities"]["AbilityConfigs"]["DYNAMAX_CANNON"]["chargeDuration"].as_f64().unwrap_or(f64::NAN);
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                let team = sim[pokemon].team;
                let hits: Vec<Eid> = sim.board.get_cells_between(position_x, position_y, final_x, final_y).into_iter().filter_map(|c| c.value).filter(|v| sim[*v].team != team).collect();
                for v in hits {
                    let d = js::ceil(sim[v].max_hp * damage_ratio);
                    v.handle_special_damage(sim, d, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            },
            charge_duration,
        ));
    }
}


pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::DYNAMAX_CANNON, DynamaxCannonStrategy);
}
