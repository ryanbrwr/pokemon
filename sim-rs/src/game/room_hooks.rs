//! Room callbacks from the active combat simulation. The scoped mutable borrow is valid
//! only inside lockstep::with_fight. Standalone simulations have no attached callbacks.
use super::enums::{WandererBehavior, WandererType};
use super::{Game, lockstep, room, shop};
use crate::core::{
    pokemon_entity::Eid,
    room_hooks::{RoomHooks, SpawnAnim},
    simulation::Simulation,
};
use crate::enums::{Item, Pkm};

scoped_tls_hkt::scoped_thread_local!(pub(super) static mut ACTIVE_GAME: Game);
pub(super) struct GameRoomHooks;

// port of GameRoom callbacks. Flush already registered timers before a callback registers
// room timers, preserving the reverse-registration ordering of a ClockTimer tick.
fn in_room<R>(sim: &mut Simulation, f: impl FnOnce(&mut Game) -> R) -> R {
    ACTIVE_GAME.with(|g| {
        for t in std::mem::take(&mut sim.timers) {
            g.clock
                .set_fight_timeout(&sim.id, t.at - sim.elapsed, t.run);
        }
        lockstep::swap_shared(&mut g.world, sim);
        let r = f(g);
        lockstep::swap_shared(&mut g.world, sim);
        r
    })
}

impl RoomHooks for GameRoomHooks {
    // port of game-room.ts:spawnOnBench
    fn spawn_on_bench(&self, sim: &mut Simulation, seat: usize, pkm: Option<Pkm>, anim: SpawnAnim) {
        let anim = match anim {
            SpawnAnim::Spawn => super::enums::SpawnAnim::SPAWN,
            SpawnAnim::Fishing => super::enums::SpawnAnim::FISHING,
            SpawnAnim::Nest => super::enums::SpawnAnim::NEST,
        };
        in_room(sim, |g| {
            room::spawn_on_bench(g, seat, pkm.unwrap_or(Pkm::DEFAULT), anim)
        });
    }
    // port of game-room.ts:checkEvolutionsAfterPokemonAcquired
    fn check_evolutions_after_pokemon_acquired(&self, sim: &mut Simulation, seat: usize) -> bool {
        in_room(sim, |g| {
            room::check_evolutions_after_pokemon_acquired(g, seat)
        })
    }
    // port of shop.ts:pickFish
    fn pick_fish(&self, sim: &mut Simulation, seat: usize, rod: Item) -> Option<Pkm> {
        Some(in_room(sim, |g| shop::pick_fish(g, seat, rod)))
    }
    // port of shop.ts:magnetPull
    fn magnet_pull(&self, sim: &mut Simulation, meltan: Eid, seat: usize) -> Option<Pkm> {
        let (ap, luck) = (sim[meltan].ap, sim[meltan].luck);
        Some(in_room(sim, |g| {
            shop::magnet_pull_with_ap(g, ap, luck, seat)
        }))
    }
    // port of player.ts:spawnWanderingPokemon; combat already drew the shiny roll and id.
    fn wandering_pokemon_spawned(
        &self,
        sim: &mut Simulation,
        seat: usize,
        id: &str,
        pkm: Option<Pkm>,
        shiny: bool,
    ) {
        let pkm = pkm.unwrap_or(Pkm::DEFAULT);
        let wanderer = super::state::Wanderer {
            id: id.to_owned(),
            pkm,
            shiny,
            kind: if pkm == Pkm::CHATOT {
                WandererType::DIALOG
            } else {
                WandererType::CATCHABLE
            },
            behavior: WandererBehavior::SPECTATE,
            data: String::new(),
        };
        in_room(sim, |g| {
            g.clock
                .set_timeout(0.0, move |g| g.state.players[seat].wanderers.push(wanderer));
        });
    }
    // port of player.ts:transformPokemon
    fn transform_pokemon(&self, sim: &mut Simulation, seat: usize, pokemon: crate::models::pokemon::Pid, name: Pkm) -> Option<crate::models::pokemon::Pid> {
        Some(in_room(sim, |g| super::pokemon::factory::transform_pokemon(g, seat, pokemon, name)))
    }
    // port of player.ts:gameStats.rerollCount
    fn reroll_count(&self, seat: usize) -> f64 {
        ACTIVE_GAME.with(|g| g.state.players[seat].game_stats.reroll_count)
    }
    // port of player.ts:collectMulch
    fn collect_mulch(&self, sim: &mut Simulation, seat: usize, amount: f64) {
        in_room(sim, |g| super::models::player::collect_mulch(g, seat, amount));
    }
    // `player.goldenEggChance += amount` (rainbow bean)
    fn add_golden_egg_chance(&self, sim: &mut Simulation, seat: usize, amount: f64) {
        in_room(sim, |g| g.state.players[seat].golden_egg_chance += amount);
    }
    // `player.unownReminiscences++` (hidden-power.ts)
    fn add_unown_reminiscence(&self, sim: &mut Simulation, seat: usize) {
        in_room(sim, |g| g.state.players[seat].unown_reminiscences += 1.0);
    }
    // port of player.ts:completeMissionOrder (reward belongs to the room clock).
    fn schedule_mission_reward(&self, sim: &mut Simulation, seat: usize) -> bool {
        in_room(sim, |g| {
            g.clock.set_timeout(7000.0, move |g| super::models::player::add_money(g, seat, 30.0, true));
        });
        true
    }
    // port of simulation.ts:room.state.players.get(doubleUpPartnerId)
    fn double_up_partner(&self, sim: &Simulation, seat: usize) -> Option<usize> {
        ACTIVE_GAME.with(|g| {
            let id = &g.state.players[seat].double_up_partner_id;
            sim.players.iter().take(g.seats()).position(|p| &p.id == id)
        })
    }
    // port of simulation.ts:onFinish (last call after both players' results)
    fn after_on_finish(&self, sim: &mut Simulation) {
        let id = sim.id.clone();
        in_room(sim, |g| {
            if let Some(fight) = g.fights.iter_mut().find(|f| f.id == id) {
                fight.results_done = true;
            }
            room::rank_players(g);
        });
    }
}
