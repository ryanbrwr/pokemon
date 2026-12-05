//! port of core/effects/items.ts:ItemEffects[Item.BALL]
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation_command::SimulationCommand;
use crate::effects::{EffectDecl, OnAbilityCastEffect};
use crate::enums::{AttackType, Item, Synergy};
use crate::js;
use crate::utils::distance::distance_m;

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::BALL, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:BALL/0", || {
        OnAbilityCastEffect::new(None, |sim, pokemon, _target, _crit| {
            // When casting ability, throws the ball to the furthest FIELD ally to grant them the BALL and 50 SHIELD.
            let team = sim[pokemon].team;
            let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
            let field_allies: Vec<Eid> = sim
                .board
                .entities()
                .into_iter()
                .filter(|p| *p != pokemon && sim[*p].team == team && sim[*p].items.size() < 3 && !sim[*p].items.has(Item::BALL) && p.has_synergy(sim, Synergy::FIELD))
                .collect();
            let mut furthest_field_ally: Option<Eid> = None;
            let mut max_distance = 0;
            for ally in field_allies {
                let distance = distance_m(sim[ally].position_x, sim[ally].position_y, px, py);
                if distance > max_distance {
                    furthest_field_ally = Some(ally);
                    max_distance = distance;
                }
            }

            if let Some(ally) = furthest_field_ally {
                sim[ally].commands.push(SimulationCommand::delayed(
                    move |sim: &mut Simulation| {
                        ally.add_item(sim, Item::BALL, false);
                        ally.add_shield(sim, 50.0, pokemon, 0.0, false);
                    },
                    500.0,
                ));
                pokemon.remove_item(sim, Item::BALL, false);
            } else {
                // If no FIELD ally with a free item slot at sight, throws the ball to the furthest enemy instead,
                // dealing [30,SP]% of user's SPEEED as PHYSICAL
                let enemies: Vec<Eid> = sim.board.entities().into_iter().filter(|p| sim[*p].team != team).collect();
                let mut furthest_enemy: Option<Eid> = None;
                let mut max_distance = 0;
                for enemy in enemies {
                    let distance = distance_m(sim[enemy].position_x, sim[enemy].position_y, px, py);
                    if distance > max_distance {
                        furthest_enemy = Some(enemy);
                        max_distance = distance;
                    }
                }
                if let Some(enemy) = furthest_enemy {
                    let speed = sim[pokemon].speed;
                    let damage = js::round(0.3 * speed * (1.0 + sim[pokemon].ap / 100.0));
                    let travel_time = js::round((max_distance as f64 * 1000.0) / (4.0 * (1.0 + speed / 100.0)));
                    sim[enemy].commands.push(SimulationCommand::delayed(
                        move |sim: &mut Simulation| {
                            enemy.handle_damage(sim, damage, AttackType::PHYSICAL, Some(pokemon), true, false);
                        },
                        travel_time,
                    ));
                    pokemon.remove_item(sim, Item::BALL, false);
                }
            }
        })
    }))]
}
