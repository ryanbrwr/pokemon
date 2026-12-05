//! port of core/effects/passives.ts:PassiveEffects[Passive.COMMANDER] (commanderPassive)
use crate::core::board;
use crate::core::pokemon_entity::Team;
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnSimulationStartEffect, Origin};
use crate::enums::*;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::COMMANDER, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:COMMANDER/0", || {
        OnSimulationStartEffect::new(Some(Origin::Passive(Passive::COMMANDER)), |sim, args| {
            let entity = args.entity;
            let dondozo = sim
                .board
                .get_adjacent_cells(sim[entity].position_x, sim[entity].position_y, false)
                .into_iter()
                .filter_map(|c| c.value)
                .find(|v| sim[*v].name == Pkm::DONDOZO && sim[*v].team == sim[entity].team && [Item::TATSUGIRI_CURLY, Item::TATSUGIRI_DROOPY, Item::TATSUGIRI_STRETCHY].iter().all(|c| !sim[*v].items.has(*c)));
            if let Some(dondozo) = dondozo {
                // delete tatsugiri
                if args.team == Team::BLUE_TEAM {
                    sim.blue_team.delete(entity);
                } else {
                    sim.red_team.delete(entity);
                }
                let (x, y) = (sim[entity].position_x, sim[entity].position_y);
                board::set_entity_on_cell(sim, x, y, None);
                if args.team == Team::BLUE_TEAM {
                    sim.blue_dps_meter_size = sim.blue_dps_meter_size.saturating_sub(1);
                } else {
                    sim.red_dps_meter_size = sim.red_dps_meter_size.saturating_sub(1);
                }
                match sim[entity].name {
                    Pkm::TATSUGIRI_CURLY => dondozo.add_item(sim, Item::TATSUGIRI_CURLY, false),
                    Pkm::TATSUGIRI_DROOPY => dondozo.add_item(sim, Item::TATSUGIRI_DROOPY, false),
                    Pkm::TATSUGIRI_STRETCHY => dondozo.add_item(sim, Item::TATSUGIRI_STRETCHY, false),
                    _ => {}
                }
            }
        })
    }))]
}
