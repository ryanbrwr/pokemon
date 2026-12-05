//! port of core/abilities/teleport.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::effects::{Effect, HookKind, OnAttackArgs};
use crate::enums::{Ability, AttackType, EffectEnum};
use crate::js::by_stars;
use std::any::Any;
use std::rc::{Rc, Weak};

pub struct TeleportStrategy;

impl AbilityStrategy for TeleportStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of teleport.ts:TeleportStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let damage = by_stars(&[15.0, 30.0, 60.0, 120.0, 240.0], sim[pokemon].stars, f64::NAN);
        if let Some(safe) = board::get_fly_away_cell(sim, pokemon) {
            pokemon.move_to(sim, safe.x, safe.y, false);
            let next_attack_boost_effect: Rc<dyn Effect> = Rc::new_cyclic(|me| NextAttackBoostEffect { me: me.clone(), damage, crit });
            sim[pokemon].effects_set.add(next_attack_boost_effect);
            sim[pokemon].effects.add(EffectEnum::TELEPORT_NEXT_ATTACK);
        }
    }
}

/// upstream `new OnAttackEffect(({ pokemon, target }) => { ... })` that deletes itself after one attack
struct NextAttackBoostEffect {
    me: Weak<NextAttackBoostEffect>,
    damage: f64,
    crit: bool,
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
    // port of teleport.ts:nextAttackBoostEffect
    fn on_attack(&self, sim: &mut Simulation, args: &OnAttackArgs) {
        let pokemon = args.pokemon;
        if let Some(target) = args.target {
            target.handle_special_damage(sim, self.damage, AttackType::SPECIAL, Some(pokemon), self.crit, true);
        }
        if let Some(me) = self.me.upgrade() {
            let me: Rc<dyn Effect> = me;
            sim[pokemon].effects_set.delete(&me);
        }
        sim[pokemon].effects.delete(EffectEnum::TELEPORT_NEXT_ATTACK);
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TELEPORT, TeleportStrategy);
}
