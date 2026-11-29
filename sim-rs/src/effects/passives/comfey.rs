//! port of core/effects/passives.ts:PassiveEffects[Passive.COMFEY] (comfeyEquipOnSimulationStartEffect)
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::simulation::Simulation;
use crate::core::unit_score::get_strongest_unit;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnSimulationStartEffect, Origin};
use crate::enums::*;
use crate::utils::distance::distance_c;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::COMFEY, decls);
}

/// `team.delete(entity.id)`, clear its cell and drop it from its team's DPS meter
fn remove_from_team(sim: &mut Simulation, team: Team, entity: Eid) {
    if team == Team::BLUE_TEAM {
        sim.blue_team.delete(entity);
    } else {
        sim.red_team.delete(entity);
    }
    let (x, y) = (sim[entity].position_x, sim[entity].position_y);
    board::set_entity_on_cell(sim, x, y, None);
    if team == Team::BLUE_TEAM {
        sim.blue_dps_meter_size = sim.blue_dps_meter_size.saturating_sub(1);
    } else {
        sim.red_dps_meter_size = sim.red_dps_meter_size.saturating_sub(1);
    }
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:COMFEY/0", || {
        OnSimulationStartEffect::new(Some(Origin::Passive(Passive::COMFEY)), |sim, args| {
            let entity = args.entity;
            let allies_with_free_slots: Vec<Eid> = sim
                .team_values(args.team)
                .into_iter()
                .filter(|p| sim[*p].name != Pkm::COMFEY && sim[*p].items.size() < 3 && sim[sim[*p].ref_to_board_pokemon].can_hold_items)
                .collect();
            if !allies_with_free_slots.is_empty() {
                let (ex, ey) = (sim[entity].position_x, sim[entity].position_y);
                let d = |sim: &Simulation, a: Eid| distance_c(sim[a].position_x, sim[a].position_y, ex, ey);
                let min_distance = allies_with_free_slots.iter().map(|a| d(sim, *a)).min().unwrap();
                let nearest: Vec<Eid> = allies_with_free_slots.iter().copied().filter(|a| d(sim, *a) == min_distance).collect();
                let holder = get_strongest_unit(sim, &nearest);
                // delete comfey
                remove_from_team(sim, args.team, entity);
                if let Some(holder) = holder {
                    holder.add_item(sim, Item::COMFEY, false);
                }
            }
        })
    }))]
}
