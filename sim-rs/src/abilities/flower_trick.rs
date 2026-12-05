//! port of core/abilities/flower-trick.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;

pub struct FlowerTrickStrategy;

impl AbilityStrategy for FlowerTrickStrategy {
    // port of flower-trick.ts:FlowerTrickStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[15.0, 40.0, 85.0, 170.0], sim[pokemon].stars, 170.0);
        let starting_crit_count = sim[target].count.crit;
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                let number_of_crits = sim[target].count.crit - starting_crit_count;
                let (x, y) = (sim[target].position_x, sim[target].position_y);
                let enemies: Vec<Eid> = sim
                    .board
                    .get_adjacent_cells(x, y, true)
                    .into_iter()
                    .filter_map(|c| c.value)
                    .filter(|v| sim[*v].team != sim[pokemon].team)
                    .collect();
                // FLOWER_TRICK_EXPLOSION broadcast (visual) when enemies is not empty
                for enemy in enemies {
                    enemy.handle_special_damage(sim, damage + 15.0 * number_of_crits, AttackType::SPECIAL, Some(pokemon), crit, true);
                }
            },
            crate::data::cfg("abilities", "AbilityConfigs", &["FLOWER_TRICK", "explosionDelay"]),
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::FLOWER_TRICK, FlowerTrickStrategy);
}
