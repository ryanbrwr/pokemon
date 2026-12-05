//! port of core/abilities/subzero-slammer.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::{Eid, Team};
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::effects::{Effect, HookKind, Origin};
use crate::enums::{Ability, AttackType};
use crate::js::by_stars;
use std::any::Any;
use std::cell::Cell;
use std::rc::{Rc, Weak};

pub struct SubzeroSlammerStrategy;

const LASER_MAX_HITS: f64 = 4.0 * 4.0;
const LASER_INTERVAL: f64 = 250.0;
const RISE_DELAY: f64 = 800.0;

/// upstream `const iceLaserEffect = new PeriodicEffect(() => {...}, Ability.SUBZERO_SLAMMER, laserInterval)`
struct IceLaserEffect {
    me: Weak<IceLaserEffect>,
    timer: Cell<f64>,
    count: Cell<f64>,
    pokemon: Eid,
    current_target: Cell<Option<Eid>>,
    enemy_team: Team,
    laser_damage: f64,
    explosion_damage: f64,
    crit: bool,
}

impl IceLaserEffect {
    // port of subzero-slammer.ts:cancelLaser
    fn cancel_laser(&self, sim: &mut Simulation) {
        let pokemon = self.pokemon;
        if let Some(me) = self.me.upgrade() {
            let me: Rc<dyn Effect> = me;
            sim[pokemon].effects_set.delete(&me);
        }
        pokemon.to_moving_state(sim);
    }

    // port of subzero-slammer.ts:iceLaserEffect callback
    fn apply(&self, sim: &mut Simulation) {
        let pokemon = self.pokemon;
        if self.count.get() == LASER_MAX_HITS {
            if let Some(ct) = self.current_target.get() {
                let cells = sim.board.get_adjacent_cells(sim[ct].position_x, sim[ct].position_y, true);
                for adjacent_cell in cells {
                    if let Some(enemy) = adjacent_cell.value {
                        if sim[enemy].team == self.enemy_team {
                            enemy.handle_special_damage(sim, self.explosion_damage, AttackType::SPECIAL, Some(pokemon), self.crit, true);
                        }
                    }
                }
            }
            self.cancel_laser(sim);
            return;
        }

        let needs_new = match self.current_target.get() {
            None => true,
            Some(ct) => sim[ct].hp == 0.0,
        };
        if needs_new {
            let t = sim.board_get_closest_enemy(sim[pokemon].position_x, sim[pokemon].position_y, self.enemy_team);
            self.current_target.set(t);
        }
        let Some(ct) = self.current_target.get() else {
            self.cancel_laser(sim);
            return;
        };
        ct.handle_special_damage(sim, self.laser_damage, AttackType::SPECIAL, Some(pokemon), self.crit, true);
    }
}

impl Effect for IceLaserEffect {
    fn kind(&self) -> HookKind {
        HookKind::Periodic
    }
    fn class_name(&self) -> &'static str {
        "PeriodicEffect"
    }
    fn origin(&self) -> Option<Origin> {
        Some(Origin::Ability(Ability::SUBZERO_SLAMMER))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    // port of effect.ts:PeriodicEffect.update
    fn periodic_update(&self, sim: &mut Simulation, dt: f64, _entity: Eid) {
        self.timer.set(self.timer.get() - dt);
        if self.timer.get() <= 0.0 {
            self.count.set(self.count.get() + 1.0);
            self.apply(sim);
            self.timer.set(LASER_INTERVAL);
        }
    }
}

impl AbilityStrategy for SubzeroSlammerStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of subzero-slammer.ts:SubzeroSlammerStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let stars = sim[pokemon].stars;
        let shield = by_stars(&[25.0, 50.0, 100.0, 150.0, 250.0], stars, 0.0);
        let laser_damage = by_stars(&[10.0, 20.0, 30.0, 50.0, 100.0], stars, 0.0);
        let explosion_damage = by_stars(&[15.0, 30.0, 60.0, 100.0, 200.0], stars, 0.0);

        pokemon.add_shield(sim, shield, pokemon, 0.0, false);
        sim[pokemon].action = "IDLE";
        sim[pokemon].cooldown = LASER_MAX_HITS * LASER_INTERVAL + RISE_DELAY + 200.0;

        let enemy_team = if sim[pokemon].team == Team::BLUE_TEAM { Team::RED_TEAM } else { Team::BLUE_TEAM };
        let current_target = target.or_else(|| sim.board_get_closest_enemy(sim[pokemon].position_x, sim[pokemon].position_y, enemy_team));

        let ice_laser_effect: Rc<dyn Effect> = Rc::new_cyclic(|me| IceLaserEffect {
            me: me.clone(),
            timer: Cell::new(LASER_INTERVAL),
            count: Cell::new(0.0),
            pokemon,
            current_target: Cell::new(current_target),
            enemy_team,
            laser_damage,
            explosion_damage,
            crit,
        });

        sim[pokemon].commands.push(SimulationCommand::delayed(move |sim| sim[pokemon].effects_set.add(ice_laser_effect.clone()), RISE_DELAY));
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::SUBZERO_SLAMMER, SubzeroSlammerStrategy);
}
