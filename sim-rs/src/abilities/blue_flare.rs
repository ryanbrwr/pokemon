//! port of core/abilities/blue-flare.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::{Ability, AttackType, Synergy};
use crate::js::by_stars;

pub struct BlueFlareStrategy;

impl AbilityStrategy for BlueFlareStrategy {
    // port of blue-flare.ts:BlueFlareStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let fire_level = pokemon.player(sim).map(|p| sim.players[p].synergy(Synergy::FIRE));
        let damage = by_stars(&[12.0, 25.0, 50.0, 100.0], sim[pokemon].stars, 50.0)
            + fire_level.unwrap_or(0.0) * by_stars(&[10.0, 10.0, 10.0, 20.0], sim[pokemon].stars, 10.0);
        sim[pokemon].commands.push(SimulationCommand::delayed(
            move |sim| {
                let target_x = sim[target].position_x;
                let target_y = sim[target].position_y;
                let cells = sim.board.get_adjacent_cells(target_x, target_y, true);
                // targets list only feeds the BLUE_FLARE_HIT broadcast (visual)
                for cell in cells {
                    if let Some(v) = cell.value {
                        if sim[v].team != sim[pokemon].team {
                            v.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
                        }
                    }
                }
            },
            crate::data::cfg("abilities", "AbilityConfigs", &["BLUE_FLARE", "impactDelay"]),
        ));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::BLUE_FLARE, BlueFlareStrategy);
}
