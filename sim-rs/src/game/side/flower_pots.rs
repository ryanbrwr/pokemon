//! port of core/flower-pots.ts. Owner: batch `matchmaking`.

use crate::enums::{FlowerPot, Pkm};
use crate::game::{Game, Seat};

// port of flower-pots.ts:getFlowerPotsUnlocked(player)
pub fn get_flower_pots_unlocked(g: &mut Game, player: Seat) -> Vec<FlowerPot> {
    crate::effects::synergies::get_flower_pots_unlocked(&mut g.world, player)
}

// port of flower-pots.ts:getFlowerMonByPot(pot)
pub fn get_flower_mon_by_pot(_g: &mut Game, pot: FlowerPot) -> Vec<Pkm> {
    crate::effects::synergies::flower_mon_by_pot(pot).to_vec()
}
