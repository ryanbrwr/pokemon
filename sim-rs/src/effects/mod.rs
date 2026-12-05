//! port of core/effects/effect.ts — the effect framework.
//!
//! Every upstream effect class extends `Effect` with exactly one hook (OnHitEffect, OnKillEffect,
//! PeriodicEffect, ...). Here an effect is an `Rc<dyn Effect>`; [`Effect::kind`] says which hook
//! base class it belongs to (used by `getEffects(BaseClass)`), [`Effect::class_name`] is the JS
//! constructor name (used by "delete all effects of the same class" and `getEffects(SubClass)`).
//! Hooks take `&self`, so per-instance state must live in `Cell`/`RefCell` fields; that keeps
//! re-entrant triggering (an effect firing while another one runs) identical to JS.
//! Identity (JS `===` / `Set.delete(effect)`) is `Rc::ptr_eq`.

pub mod dishes;
pub mod items;
pub mod passives;
pub mod synergies;

use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::*;
use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;

/// The hook base classes of effect.ts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HookKind {
    OnSpawn,
    OnDishConsumed,
    OnItemGained,
    OnItemLostInCombat,
    OnStageStart,
    OnChangePosition,
    OnEvolution,
    OnSpotlightChange,
    OnBenchedDuringFight,
    OnSimulationStart,
    OnItemDropped,
    OnKill,
    OnDeath,
    OnResurrecting,
    OnResurrection,
    Periodic,
    OnHit,
    OnAttack,
    OnAbilityCast,
    OnDamageReceived,
    OnAttackReceived,
    OnDamageDealt,
    OnMove,
    OnShieldDepleted,
    OnGroundDigging,
    OnItemUnequipped,
    OnShieldGained,
    OnHealReceived,
}

impl HookKind {
    /// Map an upstream base class name ("OnHitEffect") to the hook kind.
    pub fn from_base_class(name: &str) -> Option<HookKind> {
        Some(match name {
            "OnSpawnEffect" => HookKind::OnSpawn,
            "OnDishConsumedEffect" => HookKind::OnDishConsumed,
            "OnItemGainedEffect" => HookKind::OnItemGained,
            "OnItemLostInCombatEffect" => HookKind::OnItemLostInCombat,
            "OnStageStartEffect" => HookKind::OnStageStart,
            "OnChangePositionEffect" => HookKind::OnChangePosition,
            "OnEvolutionEffect" => HookKind::OnEvolution,
            "OnSpotlightChangeEffect" => HookKind::OnSpotlightChange,
            "OnBenchedDuringFightEffect" => HookKind::OnBenchedDuringFight,
            "OnSimulationStartEffect" => HookKind::OnSimulationStart,
            "OnItemDroppedEffect" => HookKind::OnItemDropped,
            "OnKillEffect" => HookKind::OnKill,
            "OnDeathEffect" => HookKind::OnDeath,
            "OnResurrectingEffect" => HookKind::OnResurrecting,
            "OnResurrectionEffect" => HookKind::OnResurrection,
            "PeriodicEffect" => HookKind::Periodic,
            "OnHitEffect" => HookKind::OnHit,
            "OnAttackEffect" => HookKind::OnAttack,
            "OnAbilityCastEffect" => HookKind::OnAbilityCast,
            "OnDamageReceivedEffect" => HookKind::OnDamageReceived,
            "OnAttackReceivedEffect" => HookKind::OnAttackReceived,
            "OnDamageDealtEffect" => HookKind::OnDamageDealt,
            "OnMoveEffect" => HookKind::OnMove,
            "OnShieldDepletedEffect" => HookKind::OnShieldDepleted,
            "OnGroundDiggingEffect" => HookKind::OnGroundDigging,
            "OnItemUnequippedEffect" => HookKind::OnItemUnequipped,
            "OnShieldGainedEffect" => HookKind::OnShieldGained,
            "OnHealReceivedEffect" => HookKind::OnHealReceived,
            _ => return None,
        })
    }

    /// Hooks that never fire during a fight (stage/shop/bench phases). Effects of these kinds
    /// are still added to `effectsSet` like upstream, they just never run in the simulator.
    pub fn is_out_of_fight(self) -> bool {
        matches!(
            self,
            HookKind::OnStageStart | HookKind::OnChangePosition | HookKind::OnEvolution | HookKind::OnItemDropped | HookKind::OnGroundDigging | HookKind::OnSpotlightChange | HookKind::OnItemUnequipped
        )
    }
}

/// `EffectOrigin = EffectEnum | Item | Passive | Ability`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Effect(EffectEnum),
    Item(Item),
    Passive(Passive),
    Ability(Ability),
}

impl Origin {
    /// Upstream compares origins as strings (`effect.origin === effectName`).
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Effect(e) => e.as_str(),
            Origin::Item(i) => i.as_str(),
            Origin::Passive(p) => p.as_str(),
            Origin::Ability(a) => a.as_str(),
        }
    }
}

// ---- hook argument structs (field names follow effect.ts; `board` is always `sim.board`)

pub struct OnSimulationStartArgs {
    pub player: Option<usize>,
    /// the entity's team map (`sim.blue_team` / `sim.red_team`)
    pub team: crate::core::pokemon_entity::Team,
    pub entity: Eid,
}
pub struct OnKillArgs {
    pub attacker: Eid,
    pub target: Eid,
    pub attack_type: AttackType,
}
pub struct OnDeathArgs {
    pub pokemon: Eid,
    pub attacker: Option<Eid>,
}
pub struct OnResurrectionArgs {
    pub pokemon: Eid,
}
pub struct OnHitArgs {
    pub attacker: Eid,
    pub target: Eid,
    pub total_taken_damage: f64,
    pub physical_damage: f64,
    pub special_damage: f64,
    pub true_damage: f64,
}
pub struct OnAttackArgs {
    pub pokemon: Eid,
    pub target: Option<Eid>,
    pub physical_damage: f64,
    pub special_damage: f64,
    pub true_damage: f64,
    pub total_damage: f64,
    pub total_taken_damage: f64,
    pub crit: bool,
    pub is_attack_successful: bool,
    pub is_triple_attack: bool,
    pub has_attack_killed: bool,
}
pub struct OnDamageReceivedArgs {
    pub pokemon: Eid,
    pub attacker: Option<Eid>,
    pub damage: f64,
    pub damage_before_reduction: f64,
    pub attack_type: Option<AttackType>,
    pub is_retaliation: bool,
}
pub struct OnAttackReceivedArgs {
    pub pokemon: Eid,
    pub attacker: Eid,
    pub physical_damage: f64,
    pub special_damage: f64,
    pub true_damage: f64,
    pub total_damage: f64,
    pub is_triple_attack: bool,
    pub attack_type: Option<AttackType>,
    pub crit: bool,
}
pub struct OnDamageDealtArgs {
    pub pokemon: Eid,
    pub target: Eid,
    pub damage: f64,
    pub attack_type: Option<AttackType>,
    pub is_retaliation: bool,
}
pub struct OnShieldDepletedArgs {
    pub pokemon: Eid,
    pub attacker: Option<Eid>,
    pub damage: f64,
}
pub struct OnShieldGainedArgs {
    pub pokemon: Eid,
    pub shield_amount_gained: f64,
}
pub struct OnHealReceivedArgs {
    pub pokemon: Eid,
    pub heal_received: f64,
    /// `origin: IPokemonEntity | EnvironmentalEffect` (None for an environmental origin)
    pub origin: Option<Eid>,
}
pub struct OnDishConsumedArgs {
    pub pokemon: crate::models::pokemon::Pid,
    pub dish: Item,
    pub player: Option<usize>,
    pub entity: Option<Eid>,
}
pub struct OnBenchedDuringFightArgs {
    pub pokemon: crate::models::pokemon::Pid,
    pub player: usize,
}

/// An upstream effect instance. Implement `kind`, `class_name`, `as_any` and the one hook
/// method matching `kind`; all other hooks default to no-ops.
#[allow(unused_variables)]
pub trait Effect: Any {
    fn kind(&self) -> HookKind;
    /// JS constructor name (`effect.constructor.name`)
    fn class_name(&self) -> &'static str;
    fn origin(&self) -> Option<Origin> {
        None
    }
    fn priority(&self) -> f64 {
        0.0
    }
    fn as_any(&self) -> &dyn Any;

    fn origin_str(&self) -> Option<&'static str> {
        self.origin().map(|o| o.as_str())
    }

    fn on_spawn(&self, sim: &mut Simulation, entity: Eid, player: Option<usize>, is_spawn: bool) {}
    fn on_dish_consumed(&self, sim: &mut Simulation, args: &OnDishConsumedArgs) {}
    fn on_item_gained(&self, sim: &mut Simulation, pokemon: Eid, item: Item) {}
    fn on_item_lost_in_combat(&self, sim: &mut Simulation, pokemon: Eid, item: Item) {}
    fn on_benched_during_fight(&self, sim: &mut Simulation, args: &OnBenchedDuringFightArgs) {}
    fn on_simulation_start(&self, sim: &mut Simulation, args: &OnSimulationStartArgs) {}
    fn on_kill(&self, sim: &mut Simulation, args: &OnKillArgs) {}
    fn on_death(&self, sim: &mut Simulation, args: &OnDeathArgs) {}
    fn on_resurrecting(&self, sim: &mut Simulation, args: &OnDeathArgs) {}
    fn on_resurrection(&self, sim: &mut Simulation, args: &OnResurrectionArgs) {}
    /// `PeriodicEffect.update(dt, entity, board)` (the timer logic lives in the implementor)
    fn periodic_update(&self, sim: &mut Simulation, dt: f64, entity: Eid) {}
    fn on_hit(&self, sim: &mut Simulation, args: &OnHitArgs) {}
    fn on_attack(&self, sim: &mut Simulation, args: &OnAttackArgs) {}
    fn on_ability_cast(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool) {}
    fn on_damage_received(&self, sim: &mut Simulation, args: &OnDamageReceivedArgs) {}
    fn on_attack_received(&self, sim: &mut Simulation, args: &OnAttackReceivedArgs) {}
    fn on_damage_dealt(&self, sim: &mut Simulation, args: &OnDamageDealtArgs) {}
    fn on_move(&self, sim: &mut Simulation, pokemon: Eid, old_x: i32, old_y: i32, new_x: i32, new_y: i32) {}
    fn on_shield_depleted(&self, sim: &mut Simulation, args: &OnShieldDepletedArgs) {}
    fn on_shield_gained(&self, sim: &mut Simulation, args: &OnShieldGainedArgs) {}
    fn on_heal_received(&self, sim: &mut Simulation, args: &OnHealReceivedArgs) {}
}

/// `XConfigs[key][field]` from a config module, e.g. `game_config("statuses", "StatusConfigs", "ARMOR_BREAK", "effectivenessReductionPercent")`.
pub fn game_config(module: &str, table: &str, key: &str, field: &str) -> f64 {
    crate::data::data().config[module][table][key][field].as_f64().unwrap_or(f64::NAN)
}

/// Identity comparison for effects (JS `===`).
pub fn same_effect(a: &Rc<dyn Effect>, b: &Rc<dyn Effect>) -> bool {
    std::ptr::addr_eq(Rc::as_ptr(a), Rc::as_ptr(b))
}

/// Downcast an effect to its concrete Rust type (for `instanceof SubClass` checks).
pub fn downcast<T: 'static>(e: &Rc<dyn Effect>) -> Option<&T> {
    e.as_any().downcast_ref::<T>()
}

/// `entity.effectsSet` — a JS `Set<Effect>` with insertion order and mutation-tolerant cursor iteration.
#[derive(Default, Clone)]
pub struct EffectSet {
    slots: Vec<Option<Rc<dyn Effect>>>,
    live: usize,
}

impl EffectSet {
    pub fn has(&self, e: &Rc<dyn Effect>) -> bool {
        self.slots.iter().flatten().any(|x| same_effect(x, e))
    }
    /// `Set.add` (no-op if the same instance is already present)
    pub fn add(&mut self, e: Rc<dyn Effect>) {
        if !self.has(&e) {
            self.slots.push(Some(e));
            self.live += 1;
        }
    }
    /// `Set.delete(effect)`
    pub fn delete(&mut self, e: &Rc<dyn Effect>) -> bool {
        for s in self.slots.iter_mut() {
            if let Some(x) = s {
                if same_effect(x, e) {
                    *s = None;
                    self.live -= 1;
                    return true;
                }
            }
        }
        false
    }
    /// delete every effect whose JS constructor is `class_name`
    pub fn delete_class(&mut self, class_name: &str) {
        for s in self.slots.iter_mut() {
            if let Some(x) = s {
                if x.class_name() == class_name {
                    *s = None;
                    self.live -= 1;
                }
            }
        }
    }
    pub fn size(&self) -> usize {
        self.live
    }
    /// snapshot of the live effects in insertion order
    pub fn values(&self) -> Vec<Rc<dyn Effect>> {
        self.slots.iter().flatten().cloned().collect()
    }
    pub fn slot(&self, i: usize) -> Option<Rc<dyn Effect>> {
        self.slots.get(i).cloned().flatten()
    }
    pub fn slot_count(&self) -> usize {
        self.slots.len()
    }
}

/// An entry of an upstream effect table (`ItemEffects[item]`, `PassiveEffects[passive]`, ...):
/// either a shared instance or a factory function producing a fresh (stateful) instance.
#[derive(Clone)]
pub enum EffectDecl {
    Instance(Rc<dyn Effect>),
    Factory(Rc<dyn Fn(&mut Simulation) -> Rc<dyn Effect>>),
}

impl EffectDecl {
    /// `isPlainFunction(e) ? e() : e`
    pub fn instantiate(&self, sim: &mut Simulation) -> Rc<dyn Effect> {
        match self {
            EffectDecl::Instance(e) => e.clone(),
            EffectDecl::Factory(f) => f(sim),
        }
    }
    pub fn factory(f: impl Fn(&mut Simulation) -> Rc<dyn Effect> + 'static) -> EffectDecl {
        EffectDecl::Factory(Rc::new(f))
    }
}

// ---- closure-backed base classes: `new OnHitEffect((args) => ..., origin)`

macro_rules! closure_effect {
    ($name:ident, $kind:ident, $method:ident, ($($arg:ident : $ty:ty),*)) => {
        #[doc = concat!("upstream `new ", stringify!($name), "(fn, origin)`")]
        pub struct $name {
            pub origin: Option<Origin>,
            pub priority: f64,
            pub f: Box<dyn Fn(&mut Simulation $(, $ty)*)>,
        }
        impl $name {
            pub fn new(origin: Option<Origin>, f: impl Fn(&mut Simulation $(, $ty)*) + 'static) -> Rc<dyn Effect> {
                Rc::new($name { origin, priority: 0.0, f: Box::new(f) })
            }
        }
        impl Effect for $name {
            fn kind(&self) -> HookKind { HookKind::$kind }
            fn class_name(&self) -> &'static str { stringify!($name) }
            fn origin(&self) -> Option<Origin> { self.origin }
            fn priority(&self) -> f64 { self.priority }
            fn as_any(&self) -> &dyn Any { self }
            fn $method(&self, sim: &mut Simulation $(, $arg: $ty)*) { (self.f)(sim $(, $arg)*) }
        }
    };
}

closure_effect!(OnSpawnEffect, OnSpawn, on_spawn, (entity: Eid, player: Option<usize>, is_spawn: bool));
closure_effect!(OnDishConsumedEffect, OnDishConsumed, on_dish_consumed, (args: &OnDishConsumedArgs));
closure_effect!(OnItemGainedEffect, OnItemGained, on_item_gained, (pokemon: Eid, item: Item));
closure_effect!(OnItemLostInCombatEffect, OnItemLostInCombat, on_item_lost_in_combat, (pokemon: Eid, item: Item));
closure_effect!(OnBenchedDuringFightEffect, OnBenchedDuringFight, on_benched_during_fight, (args: &OnBenchedDuringFightArgs));
closure_effect!(OnSimulationStartEffect, OnSimulationStart, on_simulation_start, (args: &OnSimulationStartArgs));
closure_effect!(OnKillEffect, OnKill, on_kill, (args: &OnKillArgs));
closure_effect!(OnDeathEffect, OnDeath, on_death, (args: &OnDeathArgs));
closure_effect!(OnResurrectingEffect, OnResurrecting, on_resurrecting, (args: &OnDeathArgs));
closure_effect!(OnResurrectionEffect, OnResurrection, on_resurrection, (args: &OnResurrectionArgs));
closure_effect!(OnHitEffect, OnHit, on_hit, (args: &OnHitArgs));
closure_effect!(OnAttackEffect, OnAttack, on_attack, (args: &OnAttackArgs));
closure_effect!(OnAbilityCastEffect, OnAbilityCast, on_ability_cast, (pokemon: Eid, target: Option<Eid>, crit: bool));
closure_effect!(OnDamageReceivedEffect, OnDamageReceived, on_damage_received, (args: &OnDamageReceivedArgs));
closure_effect!(OnAttackReceivedEffect, OnAttackReceived, on_attack_received, (args: &OnAttackReceivedArgs));
closure_effect!(OnDamageDealtEffect, OnDamageDealt, on_damage_dealt, (args: &OnDamageDealtArgs));
closure_effect!(OnMoveEffect, OnMove, on_move, (pokemon: Eid, old_x: i32, old_y: i32, new_x: i32, new_y: i32));
closure_effect!(OnShieldDepletedEffect, OnShieldDepleted, on_shield_depleted, (args: &OnShieldDepletedArgs));
closure_effect!(OnShieldGainedEffect, OnShieldGained, on_shield_gained, (args: &OnShieldGainedArgs));
closure_effect!(OnHealReceivedEffect, OnHealReceived, on_heal_received, (args: &OnHealReceivedArgs));

/// An effect whose hook never runs during a fight (OnStageStart, OnItemDropped, ...). Kept so
/// `effectsSet` contents (and therefore identity/class deletions) match upstream.
pub struct InertEffect {
    pub kind: HookKind,
    pub class_name: &'static str,
    pub origin: Option<Origin>,
}

impl Effect for InertEffect {
    fn kind(&self) -> HookKind {
        self.kind
    }
    fn class_name(&self) -> &'static str {
        self.class_name
    }
    fn origin(&self) -> Option<Origin> {
        self.origin
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// port of effect.ts:PeriodicEffect
pub struct PeriodicEffect {
    pub origin: Option<Origin>,
    pub interval_ms: f64,
    pub timer: Cell<f64>,
    pub count: Cell<f64>,
    pub class_name: &'static str,
    pub f: Box<dyn Fn(&mut Simulation, Eid, &PeriodicEffect)>,
}

impl PeriodicEffect {
    // port of effect.ts:PeriodicEffect.constructor
    pub fn new(origin: Option<Origin>, interval_ms: f64, f: impl Fn(&mut Simulation, Eid, &PeriodicEffect) + 'static) -> Rc<dyn Effect> {
        Rc::new(PeriodicEffect { origin, interval_ms, timer: Cell::new(interval_ms), count: Cell::new(0.0), class_name: "PeriodicEffect", f: Box::new(f) })
    }
}

impl Effect for PeriodicEffect {
    fn kind(&self) -> HookKind {
        HookKind::Periodic
    }
    fn class_name(&self) -> &'static str {
        self.class_name
    }
    fn origin(&self) -> Option<Origin> {
        self.origin
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    // port of effect.ts:PeriodicEffect.update
    fn periodic_update(&self, sim: &mut Simulation, dt: f64, entity: Eid) {
        self.timer.set(self.timer.get() - dt);
        if self.timer.get() <= 0.0 {
            self.count.set(self.count.get() + 1.0);
            (self.f)(sim, entity, self);
            self.timer.set(self.interval_ms);
        }
    }
}

/// Placeholder for an upstream effect that has not been ported yet. It has the right hook kind,
/// class name and origin (so it is added/removed/sorted exactly like the real one), and when its
/// hook fires it records `feature` via [`Simulation::unsupported`] and does nothing else.
pub struct StubEffect {
    pub kind: HookKind,
    pub class_name: &'static str,
    pub origin: Option<Origin>,
    pub feature: &'static str,
    /// for PeriodicEffect stubs: fires (records) on the same schedule as the real effect
    pub interval_ms: f64,
    pub timer: Cell<f64>,
}

impl StubEffect {
    pub fn new(kind: HookKind, class_name: &'static str, origin: Option<Origin>, feature: &'static str, interval_ms: Option<f64>) -> Rc<dyn Effect> {
        let iv = interval_ms.unwrap_or(0.0);
        Rc::new(StubEffect { kind, class_name, origin, feature, interval_ms: iv, timer: Cell::new(iv) })
    }
}

#[allow(unused_variables)]
impl Effect for StubEffect {
    fn kind(&self) -> HookKind {
        self.kind
    }
    fn class_name(&self) -> &'static str {
        self.class_name
    }
    fn origin(&self) -> Option<Origin> {
        self.origin
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn on_spawn(&self, sim: &mut Simulation, entity: Eid, player: Option<usize>, is_spawn: bool) {
        sim.unsupported(self.feature)
    }
    fn on_dish_consumed(&self, sim: &mut Simulation, args: &OnDishConsumedArgs) {
        sim.unsupported(self.feature)
    }
    fn on_item_gained(&self, sim: &mut Simulation, pokemon: Eid, item: Item) {
        sim.unsupported(self.feature)
    }
    fn on_item_lost_in_combat(&self, sim: &mut Simulation, pokemon: Eid, item: Item) {
        sim.unsupported(self.feature)
    }
    fn on_benched_during_fight(&self, sim: &mut Simulation, args: &OnBenchedDuringFightArgs) {
        sim.unsupported(self.feature)
    }
    fn on_simulation_start(&self, sim: &mut Simulation, args: &OnSimulationStartArgs) {
        sim.unsupported(self.feature)
    }
    fn on_kill(&self, sim: &mut Simulation, args: &OnKillArgs) {
        sim.unsupported(self.feature)
    }
    fn on_death(&self, sim: &mut Simulation, args: &OnDeathArgs) {
        sim.unsupported(self.feature)
    }
    fn on_resurrecting(&self, sim: &mut Simulation, args: &OnDeathArgs) {
        sim.unsupported(self.feature)
    }
    fn on_resurrection(&self, sim: &mut Simulation, args: &OnResurrectionArgs) {
        sim.unsupported(self.feature)
    }
    fn periodic_update(&self, sim: &mut Simulation, dt: f64, entity: Eid) {
        self.timer.set(self.timer.get() - dt);
        if self.timer.get() <= 0.0 {
            sim.unsupported(self.feature);
            self.timer.set(self.interval_ms);
        }
    }
    fn on_hit(&self, sim: &mut Simulation, args: &OnHitArgs) {
        sim.unsupported(self.feature)
    }
    fn on_attack(&self, sim: &mut Simulation, args: &OnAttackArgs) {
        sim.unsupported(self.feature)
    }
    fn on_ability_cast(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool) {
        sim.unsupported(self.feature)
    }
    fn on_damage_received(&self, sim: &mut Simulation, args: &OnDamageReceivedArgs) {
        sim.unsupported(self.feature)
    }
    fn on_attack_received(&self, sim: &mut Simulation, args: &OnAttackReceivedArgs) {
        sim.unsupported(self.feature)
    }
    fn on_damage_dealt(&self, sim: &mut Simulation, args: &OnDamageDealtArgs) {
        sim.unsupported(self.feature)
    }
    fn on_move(&self, sim: &mut Simulation, pokemon: Eid, old_x: i32, old_y: i32, new_x: i32, new_y: i32) {
        sim.unsupported(self.feature)
    }
    fn on_shield_depleted(&self, sim: &mut Simulation, args: &OnShieldDepletedArgs) {
        sim.unsupported(self.feature)
    }
    fn on_shield_gained(&self, sim: &mut Simulation, args: &OnShieldGainedArgs) {
        sim.unsupported(self.feature)
    }
    fn on_heal_received(&self, sim: &mut Simulation, args: &OnHealReceivedArgs) {
        sim.unsupported(self.feature)
    }
}

/// Build stub declarations for an upstream effect table entry list (from data/effect-index.json).
/// Shared instances become per-simulation singletons keyed by `key/<n>`, factory entries produce a
/// fresh stub each time, exactly mirroring identity semantics upstream.
pub fn stub_decls(sim: &mut Simulation, key: &'static str, feature: &'static str, entries: &'static [crate::data::EffectEntry], origin: Option<Origin>) -> Vec<EffectDecl> {
    let mut out = Vec::with_capacity(entries.len());
    for (n, e) in entries.iter().enumerate() {
        let kind = HookKind::from_base_class(&e.base).unwrap_or(HookKind::OnItemDropped);
        let cls: &'static str = crate::effects::intern(&e.cls);
        let interval = e.interval_ms;
        let feature: &'static str = if kind.is_out_of_fight() { "" } else { feature };
        let make = move || -> Rc<dyn Effect> {
            if feature.is_empty() { Rc::new(InertEffect { kind, class_name: cls, origin }) } else { StubEffect::new(kind, cls, origin, feature, interval) }
        };
        if e.is_fn {
            out.push(EffectDecl::factory(move |_| make()));
        } else {
            let skey = format!("{}/{}", key, n);
            out.push(EffectDecl::Instance(sim.singleton(&skey, make)));
        }
    }
    out
}

/// Intern a string for the lifetime of the program (class names from data files).
pub fn intern(s: &str) -> &'static str {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static POOL: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let pool = POOL.get_or_init(|| Mutex::new(HashMap::new()));
    let mut g = pool.lock().unwrap();
    if let Some(v) = g.get(s) {
        return v;
    }
    let v: &'static str = Box::leak(s.to_string().into_boxed_str());
    g.insert(s.to_string(), v);
    v
}
