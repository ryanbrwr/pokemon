//! port of models/titles.ts:updatePlayerTitlesAfterFight. Owner: batch `player`.

use crate::game::{Game, Seat};

// port of titles.ts:updatePlayerTitlesAfterFight(player, state)
pub fn update_player_titles_after_fight(g: &mut Game, player: Seat) {
    use crate::enums::{EffectEnum, SCARVES};
    let p = &mut g.world.players[player];
    let Some(fight) = g.fights.iter().find(|f| f.id == p.simulation_id) else { return };
    let (effects, meter) = if fight.blue == player {
        (&fight.sim.blue_effects, &fight.sim.blue_dps_meter)
    } else if fight.red == Some(player) {
        (&fight.sim.red_effects, &fight.sim.red_dps_meter)
    } else { return };
    for effect in effects.values() {
        let title = match effect {
            EffectEnum::PURE_POWER => "POKEFAN",
            EffectEnum::OVERGROW => "POKEMON_RANGER",
            EffectEnum::DESOLATE_LAND => "KINDLER",
            EffectEnum::PRIMORDIAL_SEA => "FIREFIGHTER",
            EffectEnum::POWER_SURGE => "ELECTRICIAN",
            EffectEnum::COACHING => "BLACK_BELT",
            EffectEnum::TRANSCENDENCE => "TELEKINESIST",
            EffectEnum::BEAT_UP => "DELINQUENT",
            EffectEnum::MAX_MELTDOWN => "ENGINEER",
            EffectEnum::DEEP_MINER => "GEOLOGIST",
            EffectEnum::TOXIC => "TEAM_ROCKET_GRUNT",
            EffectEnum::DRAGON_DANCE => "DRAGON_TAMER",
            EffectEnum::ANGER_POINT => "CAMPER",
            EffectEnum::MERCILESS => "MYTH_TRAINER",
            EffectEnum::CALM_MIND => "RIVAL",
            EffectEnum::SURGE_SURFER => "SURFER",
            EffectEnum::HEART_OF_THE_SWARM => "BUG_MANIAC",
            EffectEnum::SKYDIVE => "BIRD_KEEPER",
            EffectEnum::FLOWER_POWER => "GARDENER",
            EffectEnum::GOOGLE_SPECS => "ALCHEMIST",
            EffectEnum::BERSERK => "BERSERKER",
            EffectEnum::ETHEREAL => "BLOB",
            EffectEnum::BANQUET => "CHEF",
            EffectEnum::DIAMOND_STORM => "HIKER",
            EffectEnum::CURSE_OF_FATE => "HEX_MANIAC",
            EffectEnum::MOON_FORCE => "CUTE_MANIAC",
            EffectEnum::SHEER_COLD => "SKIER",
            EffectEnum::FORGOTTEN_POWER => "MUSEUM_DIRECTOR",
            EffectEnum::PRESTO => "MUSICIAN",
            EffectEnum::GOLDEN_EGGS => "BABYSITTER",
            EffectEnum::MAX_ILLUMINATION => "CHOSEN_ONE",
            _ => continue,
        };
        super::player::insert_string(&mut p.titles, title);
    }
    for (threshold, title) in [(5, "HARLEQUIN"), (10, "TACTICIAN"), (15, "STRATEGIST")] {
        if effects.size() >= threshold { super::player::insert_string(&mut p.titles, title); }
    }
    let mut shield = 0.0;
    let mut heal = 0.0;
    for dps in meter.values() {
        shield += dps.shield;
        heal += dps.heal;
    }
    if shield > 1000.0 { super::player::insert_string(&mut p.titles, "GARDIAN"); }
    if heal > 1000.0 { super::player::insert_string(&mut p.titles, "NURSE"); }
    if g.state.stage_level >= 40.0 { super::player::insert_string(&mut p.titles, "ETERNAL"); }
    let scarves = p.board.keys().iter().map(|pid| g.world.pokemons[pid.0 as usize].items.values()
        .iter().filter(|item| SCARVES.contains(item)).count()).sum::<usize>();
    if scarves >= 5 { super::player::insert_string(&mut p.titles, "SCOUT"); }
}
