//! port of models/colyseus-models/experience-manager.ts. Owner: batch `player`.
//! `level` is `g.world.players[seat].level` (core field); the rest is `g.state.players[seat].experience_manager`.

use crate::enums::SpecialGameRule;
use crate::game::{Game, Seat};

// port of experience-manager.ts:ExperienceManager.constructor (level 2, exp 0, ExpTable[2], max 9)
pub fn init(g: &mut Game, player: Seat) {
    g.world.players[player].level = 2.0;
    g.world.players[player].experience = 0.0;
    g.state.players[player].experience_manager = crate::game::state::ExperienceManager {
        experience: 0.0, exp_needed: threshold(2.0).unwrap_or(255.0), max_level: 9.0,
    };
}

// port of experience-manager.ts:canLevelUp
pub fn can_level_up(g: &Game, player: Seat) -> bool {
    g.world.players[player].level < g.state.players[player].experience_manager.max_level
}

// port of experience-manager.ts:addExperience(quantity) -> xp actually gained
pub fn add_experience(g: &mut Game, player: Seat, quantity: f64) -> f64 {
    if !can_level_up(g, player) {
        return 0.0;
    }
    let mut remaining = quantity;
    while can_level_up_with_xp(g, player, remaining) {
        let level = g.world.players[player].level;
        remaining -= threshold(level).unwrap_or(f64::NAN);
        g.world.players[player].level += 1.0;
        g.state.players[player].experience_manager.exp_needed =
            threshold(level + 1.0).unwrap_or(255.0);
    }
    if can_level_up(g, player) {
        g.world.players[player].experience += remaining;
        remaining = 0.0;
    } else {
        g.world.players[player].experience = 0.0;
    }
    g.state.players[player].experience_manager.experience = g.world.players[player].experience;
    quantity - remaining
}

// port of experience-manager.ts:canLevelUpWithXP(quantity)
pub fn can_level_up_with_xp(g: &mut Game, player: Seat, quantity: f64) -> bool {
    let p = &g.world.players[player];
    p.experience + quantity >= threshold(p.level).unwrap_or(f64::NAN) && can_level_up(g, player)
}

// port of experience-manager.ts:getLevelUpCost(specialGameRule)
pub fn get_level_up_cost(special_game_rule: Option<SpecialGameRule>) -> f64 {
    4.0
}

// port of experience-manager.ts:ExpTable[this.level]
fn threshold(level: f64) -> Option<f64> {
    crate::data::data().config["experience"]["ExpTable"][crate::js::json_number(level)].as_f64()
}
