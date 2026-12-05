//! port of core/idle-state.ts
use crate::abilities::cast::cast_ability;
use crate::core::pokemon_entity::Eid;
use crate::core::pokemon_state;
use crate::core::simulation::Simulation;
use crate::enums::*;

// port of idle-state.ts:update
pub fn update(sim: &mut Simulation, pokemon: Eid, dt: f64, player: Option<usize>) {
    pokemon_state::update(sim, pokemon, dt, player);
    let p = &sim[pokemon];
    if p.passive == Passive::COCOON_OF_DESTRUCTION && p.pp >= p.max_pp {
        let has_cooldown = sim[pokemon].commands.iter().any(|c| c.is_dark_aura_cooldown());
        let s = &sim[pokemon].status;
        if !has_cooldown && !s.freeze && !s.sleep && !s.resurrecting {
            let skill = sim[pokemon].skill;
            cast_ability(sim, skill, pokemon, None, true, false);
        }
    } else if p.status.tree && p.max_pp > 0.0 && p.pp >= p.max_pp {
        sim[pokemon].status.tree = false;
    } else if p.passive == Passive::INANIMATE && p.max_pp > 0.0 && p.pp >= p.max_pp {
        // CAST ABILITY FOR INANIMATE ENTITIES THAT HAVE A PP BAR
        let skill = p.skill;
        cast_ability(sim, skill, pokemon, None, true, false);
    }
    if pokemon.can_move(sim) {
        pokemon.to_moving_state(sim);
    }
    if sim[pokemon].cooldown <= 0.0 {
        sim[pokemon].cooldown = 500.0;
    } else {
        sim[pokemon].cooldown -= dt;
        if sim[pokemon].status.skydiving && sim[pokemon].cooldown <= 500.0 {
            // just landed (only used by special cases like Sudowoodo + Comet Shard)
            sim[pokemon].status.skydiving = false;
        }
    }
}

// port of idle-state.ts:onEnter
pub fn on_enter(sim: &mut Simulation, pokemon: Eid) {
    let p = &mut sim[pokemon];
    p.action = if p.status.tree {
        "IDLE"
    } else if p.status.resurrecting {
        "HURT"
    } else if (p.status.sleep || p.status.freeze) && p.passive != Passive::INANIMATE {
        "SLEEP"
    } else {
        "IDLE"
    };
    p.cooldown = 0.0;
}

// port of idle-state.ts:onExit
pub fn on_exit(sim: &mut Simulation, pokemon: Eid) {
    pokemon.set_target(sim, None);
}
