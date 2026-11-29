//! Reconstruct a public shop and board for sampled preparation purchases and rolls.
use super::{
    scoring::{cap, family},
    tactics::capture_side,
};
use crate::{
    enums::*,
    game::{
        Game, Seat,
        enums::{GamePhaseState, PkmProposition},
        evolution::manager,
        models::player::update_regional_pool,
        pokemon::{
            factory::{Custom, create_pokemon_from_name},
            hooks,
        },
        shop,
        state::GamePlayer,
        utils,
    },
    models::player::{Side, make_planning_player},
    models::pokemon::Pid,
};
use std::collections::HashMap;
pub(super) struct Prep {
    pub board: Side,
    pub gold: f64,
    pub free: f64,
    pub capacity: usize,
    pub shop: Vec<(usize, Pkm, f64, bool)>,
}
pub(super) enum Action {
    Roll,
    Buy(usize),
}
pub(super) struct Scenario {
    mine: Side,
    enemy: Side,
    stage: f64,
    rule: Option<SpecialGameRule>,
    shop: Vec<Pkm>,
    cash: f64,
    xp: f64,
    free: f64,
    additions: Vec<Pkm>,
}
impl Scenario {
    pub fn new(g: &Game, s: Seat, enemy: Side) -> Self {
        Self {
            mine: capture_side(g, s),
            enemy,
            stage: g.state.stage_level,
            rule: g.state.special_game_rule,
            shop: g.state.players[s].shop.clone(),
            cash: g.world.players[s].money,
            xp: g.world.players[s].experience,
            free: g.world.players[s].shop_free_rolls,
            additions: g.state.additional_pokemons.clone(),
        }
    }
    pub fn prepare(&self, seed: u32, actions: &[Action]) -> Option<Prep> {
        let mut g = Game::blank((seed ^ 0x457f1a2c) as i32, self.rule);
        g.state.stage_level = self.stage;
        g.world.room.stage_level = self.stage;
        g.state.phase = GamePhaseState::PICK;
        g.state.shop = shop::new_shop(&mut g);
        let s = make_planning_player(&mut g.world, &self.mine, "prep");
        g.state.players.push(GamePlayer {
            alive: true,
            shop: self.shop.clone(),
            ..Default::default()
        });
        update_regional_pool(&mut g, s, true);
        g.state.players[s].experience_manager.max_level = 9.;
        let p = &mut g.world.players[s];
        p.money = self.cash;
        p.shop_free_rolls = self.free;
        p.experience = self.xp;
        for &n in &self.additions {
            shop::add_additional_pokemon(&mut g, &PkmProposition::Pkm(n))
        }
        let mut ids: HashMap<Pid, String> = g.world.players[s]
            .board
            .keys()
            .into_iter()
            .map(|id| {
                (
                    id,
                    g.world[id]
                        .id
                        .strip_prefix("prep/")
                        .unwrap_or(&g.world[id].id)
                        .to_string(),
                )
            })
            .collect();
        let mut serial = 0;
        let known = self
            .mine
            .units
            .iter()
            .chain(&self.enemy.units)
            .filter_map(|u| Some((Pkm::parse(&u.name)?, u.stars.unwrap_or(1.))))
            .chain(self.shop.iter().map(|&n| (n, 1.)));
        for (n, stars) in known {
            let n = family(n);
            for r in [
                Rarity::COMMON,
                Rarity::UNCOMMON,
                Rarity::RARE,
                Rarity::EPIC,
                Rarity::ULTRA,
            ] {
                let pool = shop::get_pool(&mut g.state.shop, r)?;
                for _ in 0..3usize.pow((stars - 1.).max(0.) as u32) {
                    if let Some(idx) = pool.iter().position(|v| *v == n) {
                        pool.remove(idx);
                    } else {
                        break;
                    }
                }
            }
        }
        let buyable = |g: &mut Game, idx: usize| {
            let Some(&n) = g.state.players[s].shop.get(idx) else {
                return false;
            };
            if n == Pkm::DEFAULT || g.world.players[s].money < shop::get_buy_price(g, n, self.rule)
            {
                return false;
            }
            let id = create_pokemon_from_name(g, n, Custom::None);
            utils::get_first_available_position_in_bench(g, s).is_some()
                || g.world[id].evolution_rule == "count"
                    && manager::can_evolve_if_getting_one(g, id, s)
        };
        let snapshot = |g: &Game, ids: &mut HashMap<Pid, String>, serial: &mut usize| {
            let mut side = capture_side(g, s);
            for (unit, id) in side.units.iter_mut().zip(g.world.players[s].board.keys()) {
                unit.id = ids
                    .entry(id)
                    .or_insert_with(|| {
                        *serial += 1;
                        format!("purchase-{serial}")
                    })
                    .clone()
            }
            side
        };
        for action in actions {
            let _ = snapshot(&g, &mut ids, &mut serial);
            match action {
                Action::Roll => {
                    let p = &mut g.world.players[s];
                    if p.shop_free_rolls > 0. {
                        p.shop_free_rolls -= 1.
                    } else if p.money >= 1. {
                        p.money -= 1.
                    } else {
                        return None;
                    }
                    g.state.players[s].game_stats.reroll_count += 1.;
                    g.state.players[s].game_stats.reroll_count_since_last_ditto += 1.;
                    shop::assign_shop(&mut g, s, true)
                }
                Action::Buy(i) => {
                    if !buyable(&mut g, *i) {
                        return None;
                    }
                    let n = g.state.players[s].shop[*i];
                    let id = create_pokemon_from_name(&mut g, n, Custom::Player(s));
                    g.world.players[s].money -= shop::get_buy_price(&g, n, self.rule);
                    g.world[id].position_x =
                        utils::get_first_available_position_in_bench(&g, s).unwrap_or(-1);
                    g.world[id].position_y = 0;
                    g.world.players[s].board.set(id, ());
                    g.state.players[s].shop[*i] = Pkm::DEFAULT;
                    hooks::on_acquired(&mut g, id, s);
                    for key in g.world.players[s].board.keys() {
                        if g.world.players[s].board.has(key)
                            && g.world[key].has_evolution()
                            && g.world[key].evolution_rule == "count"
                        {
                            manager::try_evolve(&mut g, key, s, Default::default());
                        }
                    }
                }
            }
        }
        let side = snapshot(&g, &mut ids, &mut serial);
        let offers = g.state.players[s]
            .shop
            .clone()
            .into_iter()
            .enumerate()
            .map(|(i, n)| {
                (
                    i,
                    n,
                    if n == Pkm::DEFAULT {
                        0.
                    } else {
                        shop::get_buy_price(&g, n, self.rule)
                    },
                    buyable(&mut g, i),
                )
            })
            .collect();
        Some(Prep {
            board: side,
            gold: g.world.players[s].money,
            free: g.world.players[s].shop_free_rolls,
            capacity: cap(&g, s),
            shop: offers,
        })
    }
}
