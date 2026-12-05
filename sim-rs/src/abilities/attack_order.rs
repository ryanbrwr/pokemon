//! port of core/abilities/attack-order.ts
#![allow(unused_imports, unused_variables, unused_mut)]
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::pokemon_state;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::enums::*;
use crate::js::{self, at_least, at_most, by_stars};
use crate::models::status;
use crate::utils::distance::{distance_c, distance_e, distance_m};
use crate::effects::{Effect, HookKind, OnAttackArgs};
use std::any::Any;
use std::cell::Cell;
use std::rc::{Rc, Weak};

pub struct AttackOrderStrategy;

impl AbilityStrategy for AttackOrderStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of attack-order.ts:AttackOrderStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        // Spawn a Combee nearby then all Combee allies get enraged for 3 seconds
        default_process(sim, pokemon, target, crit, true);
        let base_damage = by_stars(&[10.0, 20.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
        let damage_per_combee = by_stars(&[10.0, 20.0, 30.0, 60.0], sim[pokemon].stars, 60.0);
        let combee = crate::models::pokemon_factory::create_pokemon_from_name(sim, Pkm::COMBEE);
        let coord = pokemon_state::get_nearest_available_place_coordinates(sim, pokemon, None);
        if let Some(coord) = coord {
            if let Some(p) = pokemon.player(sim) {
                let n = Pkm::COMBEE.as_str().to_string();
                if !sim.players[p].pokemons_played.contains(&n) {
                    sim.players[p].pokemons_played.push(n);
                }
            }
            let team = sim[pokemon].team;
            sim.add_pokemon(combee, coord.x, coord.y, team, true, false);
        }
        let next_attack_boost_effect: Rc<dyn Effect> = Rc::new_cyclic(|me| NextAttackBoostEffect { me: me.clone(), crit, base_damage, damage_per_combee });
        sim[pokemon].effects_set.add(next_attack_boost_effect);
        for y in 0..sim.board.rows {
            for x in 0..sim.board.columns {
                if let Some(p) = sim.board.get_entity_on_cell(x, y) {
                    if sim[p].name == Pkm::COMBEE && sim[p].team == sim[pokemon].team {
                        status::trigger_rage(sim, p, 3000.0);
                    }
                }
            }
        }
    }
}

/// upstream `const nextAttackBoostEffect = new OnAttackEffect(...)` (deletes itself after one attack)
struct NextAttackBoostEffect {
    me: Weak<NextAttackBoostEffect>,
    crit: bool,
    base_damage: f64,
    damage_per_combee: f64,
}

impl Effect for NextAttackBoostEffect {
    fn kind(&self) -> HookKind {
        HookKind::OnAttack
    }
    fn class_name(&self) -> &'static str {
        "OnAttackEffect"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    // port of attack-order.ts:nextAttackBoostEffect
    fn on_attack(&self, sim: &mut Simulation, args: &OnAttackArgs) {
        let pokemon = args.pokemon;
        let team = sim[pokemon].team;
        let nb_comfee_allies = sim.board.cells.iter().flatten().filter(|a| sim[**a].team == team && sim[**a].name == Pkm::COMBEE).count() as f64;
        let total_damage = self.base_damage + nb_comfee_allies * self.damage_per_combee;
        if let Some(target) = args.target {
            target.handle_special_damage(sim, total_damage, AttackType::SPECIAL, Some(pokemon), self.crit, true);
        }
        if let Some(me) = self.me.upgrade() {
            let me: Rc<dyn Effect> = me;
            sim[pokemon].effects_set.delete(&me);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ATTACK_ORDER, AttackOrderStrategy);
}
