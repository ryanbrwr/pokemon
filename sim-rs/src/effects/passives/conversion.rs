//! port of core/effects/passives.ts:PassiveEffects[Passive.CONVERSION] (conversionEffect)
use crate::core::board;
use crate::core::simulation::Simulation;
use crate::effects::passives::{add_pokemon_played, get_synergy_tier, get_top_synergies, player_team, tiers, PassiveRegistry};
use crate::effects::{EffectDecl, OnDeathEffect, OnSimulationStartEffect, Origin};
use crate::enums::*;
use crate::models::pokemon_factory::create_pokemon_from_name;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::CONVERSION, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:CONVERSION/0", || {
        OnSimulationStartEffect::new(Some(Origin::Passive(Passive::CONVERSION)), |sim, args| {
            let entity = args.entity;
            let Some(player) = args.player else { return };
            if sim[entity].is_spawn {
                return;
            }
            let opponent = if sim.blue_player_id == sim.players[player].id { sim.red_player } else { sim.blue_player };
            let Some(opponent) = opponent else { return };
            let top = get_top_synergies(sim, opponent, Some(1));
            let Some(synergy_copied) = sim.pick_random_in(&top) else { return };
            if entity.has_synergy(sim, synergy_copied) {
                return; // does not copy if already has the synergy
            }
            sim[entity].types.add(synergy_copied);
            let effect = tiers(synergy_copied).iter().copied().find(|e| sim.players[opponent].effects.has(*e)).unwrap_or(tiers(synergy_copied)[0]);

            sim.apply_effect(entity, effect);

            // when converting to bug, get a clone
            if synergy_copied == Synergy::BUG {
                let team = sim[entity].team;
                let coord = sim.get_closest_free_cell_to_pokemon_entity(entity, Some(team));
                if let Some((x, y)) = coord {
                    let name = sim[entity].name;
                    let bug = create_pokemon_from_name(sim, name);
                    sim.add_pokemon(bug, x, y, team, true, false);
                }
            }

            // when converting to dragon, no double synergy but gains the AP/AS/SHIELD based on opponent team
            if synergy_copied == Synergy::DRAGON {
                let pid = sim.players[player].id.clone();
                let opponent_team = if sim.blue_player.map(|b| sim.players[b].id == pid).unwrap_or(false) {
                    sim.team_values(crate::core::pokemon_entity::Team::RED_TEAM)
                } else if sim.red_player.map(|r| sim.players[r].id == pid).unwrap_or(false) {
                    sim.team_values(crate::core::pokemon_entity::Team::BLUE_TEAM)
                } else {
                    vec![]
                };
                let dragon_level: f64 = opponent_team.iter().map(|p| if p.has_synergy(sim, Synergy::DRAGON) { sim[*p].stars } else { 0.0 }).fold(0.0, |a, b| a + b);
                if effect == EffectEnum::DRAGON_SCALES || effect == EffectEnum::DRAGON_DANCE {
                    let shield = dragon_level * crate::effects::game_config("effects", "EffectConfigs", "DRAGON_SCALES", "shieldPerStar");
                    entity.add_shield(sim, shield, entity, 0.0, false);
                }
                if effect == EffectEnum::DRAGON_DANCE {
                    let ability_power_per_star = crate::effects::game_config("effects", "EffectConfigs", "DRAGON_DANCE", "abilityPowerPerStar");
                    let speed_per_star = crate::effects::game_config("effects", "EffectConfigs", "DRAGON_DANCE", "speedPerStar");
                    entity.add_ability_power(sim, dragon_level * ability_power_per_star, entity, 0.0, false, false);
                    entity.add_speed(sim, dragon_level * speed_per_star, entity, 0.0, false, false);
                }
            }

            // when converting to gourmet, get a Chef hat. Useless but funny
            if synergy_copied == Synergy::GOURMET && sim[entity].items.size() < 3 {
                entity.add_item(sim, Item::CHEF_HAT, false);
            }

            // when converting to ground, fully dig a hole at their position
            if synergy_copied == Synergy::GROUND {
                let y = if sim[entity].team == crate::core::pokemon_entity::Team::RED_TEAM { crate::core::simulation::BOARD_HEIGHT - 1 - sim[entity].position_y } else { sim[entity].position_y };
                let idx = y * 8 + sim[entity].position_x;
                if idx >= 0 {
                    let holes = &mut sim.players[player].ground_holes;
                    let idx = idx as usize;
                    if idx >= holes.len() {
                        holes.resize(idx + 1, 0.0);
                    }
                    holes[idx] = crate::effects::game_config("synergies", "SynergyConfigs", "GROUND", "maxDepth");
                }
            }

            // when converting to flora, when Porygon is KO, a special flora spawns
            if synergy_copied == Synergy::FLORA {
                let flora_tier = get_synergy_tier(sim, opponent, Synergy::FLORA);
                let e = OnDeathEffect::new(None, move |sim, args| {
                    let pokemon = args.pokemon;
                    let flower_to_spawn = if flora_tier == 1.0 {
                        Some(Pkm::JUMPLUFF)
                    } else if flora_tier == 2.0 {
                        Some(Pkm::VICTREEBEL)
                    } else if flora_tier == 3.0 {
                        Some(Pkm::MEGANIUM)
                    } else if flora_tier == 4.0 {
                        Some(Pkm::VILEPLUME)
                    } else {
                        None
                    };
                    if let Some(flower) = flower_to_spawn {
                        let spawn_spot = board::get_farthest_target_coordinate_available_place(sim, pokemon, true);
                        if let Some(spot) = spawn_spot {
                            let spawned = create_pokemon_from_name(sim, flower);
                            let team = player_team(sim, player);
                            let entity = sim.add_pokemon(spawned, spot.x, spot.y, team, true, false);
                            sim[entity].action = "BLOSSOM";
                            sim[entity].cooldown = 1000.0;
                            add_pokemon_played(sim, player, flower);
                        }
                    }
                });
                sim[entity].effects_set.add(e);
            }
        })
    }))]
}
