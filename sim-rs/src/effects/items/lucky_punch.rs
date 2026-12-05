//! port of core/effects/items.ts:ItemEffects[Item.LUCKY_PUNCH]
use crate::core::board::{self, Cell};
use crate::core::pokemon_state;
use crate::core::simulation::Simulation;
use crate::effects::items::ItemRegistry;
use crate::effects::{EffectDecl, OnAttackEffect};
use crate::enums::{AttackType, Item};

pub fn register(r: &mut ItemRegistry) {
    r.add(Item::LUCKY_PUNCH, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("item:LUCKY_PUNCH/0", || {
        OnAttackEffect::new(None, |sim, args| {
            let pokemon = args.pokemon;
            let Some(target) = args.target else { return };
            if !sim.chance(0.05, Some(pokemon)) {
                return;
            }
            let mut farthest_empty_cell: Option<Cell> = None;
            let mut blocked = false;
            board::effect_in_orientation(sim, pokemon, Ok(target), None, |_sim, cell| {
                if cell.value.is_some_and(|v| v != target) {
                    blocked = true;
                } else {
                    farthest_empty_cell = Some(cell);
                }
            });

            let can_be_moved = farthest_empty_cell.is_some() && target.can_be_moved(sim);
            let will_eject = can_be_moved
                && !blocked
                && !sim[target].status.resurrection
                && !sim[target].status.magic_bounce
                && !sim[target].status.protect;

            if will_eject {
                // eject from the board
                sim[target].cooldown = 9999.0;
                let r = target.handle_special_damage(sim, 9999.0, AttackType::TRUE, Some(pokemon), false, true);
                if !r.death {
                    // force death even with shiny charm
                    pokemon_state::trigger_death(sim, target, Some(pokemon), AttackType::TRUE);
                }
            } else if let (true, Some(cell)) = (can_be_moved, farthest_empty_cell) {
                // push as far as possible
                let (initial_target_x, initial_target_y) = (sim[target].position_x, sim[target].position_y);
                target.move_to(sim, cell.x, cell.y, true);
                pokemon.move_to(sim, initial_target_x, initial_target_y, true);
            }
        })
    }))]
}
