//! port of core/abilities/pursuit.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::board;
use crate::core::move_speed::get_move_speed;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::core::simulation_command::SimulationCommand;
use crate::effects::{downcast, Effect, HookKind};
use crate::enums::{Ability, AttackType};
use crate::js::{self, by_stars};
use crate::utils::distance::distance_c;
use std::any::Any;
use std::rc::Rc;

/// port of pursuit.ts:PursuitEffect (an OnMoveEffect on the pursued target)
struct PursuitEffect {
    pursuer: Eid,
}

impl Effect for PursuitEffect {
    fn kind(&self) -> HookKind {
        HookKind::OnMove
    }
    fn class_name(&self) -> &'static str {
        "PursuitEffect"
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    // port of pursuit.ts:PursuitEffect constructor callback
    fn on_move(&self, sim: &mut Simulation, target: Eid, old_x: i32, old_y: i32, new_x: i32, new_y: i32) {
        let pursuer = self.pursuer;
        if sim[pursuer].hp > 0.0 && pursuer.can_move(sim) && distance_c(old_x, old_y, new_x, new_y) > 1 {
            let Some(free_cell_around) = sim.board.get_closest_available_place(new_x, new_y) else { return };
            let (px, py) = (sim[pursuer].position_x, sim[pursuer].position_y);
            let o = board::orientation(sim, px, py, free_cell_around.x, free_cell_around.y, pursuer, None);
            sim[pursuer].orientation = o;
            pursuer.move_to(sim, free_cell_around.x, free_cell_around.y, false);
            sim[pursuer].target_x = new_x;
            sim[pursuer].target_y = new_y;
            let move_cooldown = js::round(500.0 / get_move_speed(sim, pursuer));
            sim[pursuer].commands.push(SimulationCommand::delayed(
                move |sim| crate::abilities::cast::cast_ability(sim, Ability::PURSUIT, pursuer, Some(target), true, false),
                move_cooldown,
            ));
        }
    }
}

pub struct PursuitStrategy;

impl AbilityStrategy for PursuitStrategy {
    // port of pursuit.ts:PursuitStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        let Some(target) = target else { return };
        let damage = by_stars(&[35.0, 70.0, 140.0, 280.0, 420.0], sim[pokemon].stars, 420.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);
        let already = sim[target].effects_set.values().iter().any(|e| downcast::<PursuitEffect>(e).map(|p| p.pursuer == pokemon).unwrap_or(false));
        if !already {
            let pursuit_effect: Rc<dyn Effect> = Rc::new(PursuitEffect { pursuer: pokemon });
            sim[target].effects_set.add(pursuit_effect);
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::PURSUIT, PursuitStrategy);
}
