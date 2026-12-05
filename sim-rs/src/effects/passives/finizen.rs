//! port of core/effects/passives.ts:PassiveEffects[Passive.FINIZEN]
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::effects::passives::{add_pokemon_played, set_name_and_index, PassiveRegistry};
use crate::effects::{EffectDecl, OnDeathEffect, OnResurrectionEffect, OnSimulationStartEffect};
use crate::enums::*;
use std::cell::Cell;
use std::rc::Rc;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::FINIZEN, decls);
}

// port of passives.ts:FINIZEN transformToHero (closure)
fn transform_to_hero(sim: &mut Simulation, entity: Eid, transformed: &Cell<bool>, should_evolve_board_pokemon: bool) {
    transformed.set(true);
    set_name_and_index(sim, entity, Pkm::PALAFIN_HERO);
    sim[entity].stars += 1.0;
    entity.add_attack(sim, 18.0, entity, 0.0, false, false);
    entity.add_speed(sim, 16.0, entity, 0.0, false, false);
    entity.add_defense(sim, 5.0, entity, 0.0, false, false);
    entity.add_special_defense(sim, 5.0, entity, 0.0, false, false);
    sim[entity].hp = sim[entity].max_hp;
    if let Some(player) = entity.player(sim) {
        let r = sim[entity].ref_to_board_pokemon;
        if !entity.is_ghost_opponent(sim) && sim[r].name == Pkm::FINIZEN && should_evolve_board_pokemon {
            add_pokemon_played(sim, player, Pkm::PALAFIN_HERO);
            let new_pokemon = crate::models::player::transform_pokemon(sim, player, r, Pkm::PALAFIN);
            sim[entity].ref_to_board_pokemon = new_pokemon;
        }
    }
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:FINIZEN/0", || {
        OnSimulationStartEffect::new(None, |sim, args| {
            let entity = args.entity;
            if sim[entity].name == Pkm::PALAFIN_HERO {
                return;
            }
            let nb_allies_ko = Rc::new(Cell::new(0.0));
            let nb_non_spawn_allies_ko = Rc::new(Cell::new(0.0));
            let nb_allies = Rc::new(Cell::new(0.0));
            let transformed = Rc::new(Cell::new(false));

            let transform_to_hero_on_death_effect = {
                let (ko, ns_ko, allies, tr) = (nb_allies_ko.clone(), nb_non_spawn_allies_ko.clone(), nb_allies.clone(), transformed.clone());
                OnDeathEffect::new(None, move |sim, args| {
                    ko.set(ko.get() + 1.0);
                    if !sim[args.pokemon].is_spawn {
                        ns_ko.set(ns_ko.get() + 1.0);
                    }
                    if !tr.get() && (sim[entity].hp > 0.0 || sim[entity].status.resurrecting) && (ns_ko.get() >= 5.0 || ko.get() >= allies.get()) {
                        transform_to_hero(sim, entity, &tr, true);
                    }
                })
            };

            for cell in sim.board.for_each_cell() {
                if let Some(pkm) = cell.value {
                    if sim[pkm].team == sim[entity].team && pkm != entity {
                        nb_allies.set(nb_allies.get() + 1.0);
                        sim[pkm].effects_set.add(transform_to_hero_on_death_effect.clone());
                    }
                }
            }

            // edge case no allies: transform immediately
            if nb_allies.get() == 0.0 {
                transform_to_hero(sim, entity, &transformed, true);
            }

            let tr = transformed.clone();
            let e = OnResurrectionEffect::new(None, move |sim, _args| {
                if tr.get() {
                    transform_to_hero(sim, entity, &tr, false); // reapply transformation if Finizen is resurrected in Hero form
                }
            });
            sim[entity].effects_set.add(e);
        })
    }))]
}
