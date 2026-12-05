//! port of core/abilities/trick-or-treat.ts
#![allow(unused_imports)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::{Simulation, BOARD_HEIGHT, BOARD_WIDTH};
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, by_stars};
use crate::models::status;

pub struct TrickOrTreatStrategy;

impl AbilityStrategy for TrickOrTreatStrategy {
    // port of trick-or-treat.ts:TrickOrTreatStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        if sim[target].items.size() > 0 {
            let items: Vec<Item> = sim[target].items.values().into_iter().filter(|i| !ABSORBED_ITEMS.contains(i)).collect();
            match sim.pick_random_in(&items) {
                Some(item) => {
                    let removed = target.remove_item(sim, item, false);
                    if removed {
                        pokemon.add_item(sim, item, false);
                    }
                }
                None => sim.unsupported("ability:TRICK_OR_TREAT:removeItem(undefined)"),
            }
        } else if Some(sim[target].index) != pkm_index(Pkm::MAGIKARP)
            && sim[target].passive != Passive::DESTRUCTION
            && sim[target].passive != Passive::COCOON_OF_DESTRUCTION
        {
            let original_ability = sim[target].skill;
            let original_attack = sim[target].atk;
            let original_defense = sim[target].def;
            let original_special_defense = sim[target].spe_def;
            let original_index = sim[target].index;
            let base_duration = by_stars(&[3000.0, 3000.0, 10000.0, 30000.0], sim[pokemon].stars, 30000.0);
            let duration = js::round(base_duration * (1.0 + sim[pokemon].ap / 100.0) * (if crit { sim[pokemon].crit_power } else { 1.0 }));
            sim[target].index = pkm_index(Pkm::MAGIKARP).unwrap_or("");
            sim[target].skill = Ability::SPLASH;
            sim[target].atk = 1.0;
            sim[target].def = 1.0;
            sim[target].spe_def = 1.0;
            sim[target].commands.push(SimulationCommand::delayed(
                move |sim| {
                    let t = &mut sim[target];
                    t.skill = original_ability;
                    t.atk = original_attack;
                    t.def = original_defense;
                    t.spe_def = original_special_defense;
                    t.index = original_index;
                },
                duration,
            ));
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TRICK_OR_TREAT, TrickOrTreatStrategy);
}
