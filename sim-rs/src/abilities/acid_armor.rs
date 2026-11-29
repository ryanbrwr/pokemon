//! port of core/abilities/acid-armor.ts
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
use crate::effects::{Effect, HookKind, OnAttackReceivedEffect, OnDamageReceivedArgs, OnDamageReceivedEffect, Origin};
use std::any::Any;
use std::cell::Cell;
use std::rc::{Rc, Weak};

pub struct AcidArmorStrategy;

impl AbilityStrategy for AcidArmorStrategy {
    // port of acid-armor.ts:AcidArmorStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let def_gain = by_stars(&[3.0, 6.0, 12.0, 25.0], sim[pokemon].stars, 25.0);
        pokemon.add_defense(sim, def_gain, pokemon, 1.0, crit, false);
        let acid_hit_effect: Rc<dyn Effect> = Rc::new_cyclic(|me| AcidHitEffect { me: me.clone(), count: Cell::new(4.0) });
        sim[pokemon].effects_set.add(acid_hit_effect);
    }
}

/// upstream `new OnDamageReceivedEffect(...)` capturing a mutable `count` and deleting itself
struct AcidHitEffect {
    me: Weak<AcidHitEffect>,
    count: Cell<f64>,
}

impl Effect for AcidHitEffect {
    fn kind(&self) -> HookKind {
        HookKind::OnDamageReceived
    }
    fn class_name(&self) -> &'static str {
        "OnDamageReceivedEffect"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    // port of acid-armor.ts:acidHitEffect
    fn on_damage_received(&self, sim: &mut Simulation, args: &OnDamageReceivedArgs) {
        let pokemon = args.pokemon;
        if let Some(attacker) = args.attacker {
            if distance_c(sim[pokemon].position_x, sim[pokemon].position_y, sim[attacker].position_x, sim[attacker].position_y) == 1 {
                attacker.add_defense(sim, -1.0, pokemon, 0.0, false, false);
            }
        }
        self.count.set(self.count.get() - 1.0);
        if self.count.get() <= 0.0 {
            if let Some(me) = self.me.upgrade() {
                let me: Rc<dyn Effect> = me;
                sim[pokemon].effects_set.delete(&me);
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ACID_ARMOR, AcidArmorStrategy);
}
