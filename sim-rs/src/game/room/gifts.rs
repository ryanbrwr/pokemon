//! port of services/gift-shop.ts (partner gifts).
use super::*;
use crate::utils::random::{chance, pick_n_random_in};

// port of gift-shop.ts:giftAmountOfItem
fn items(g: &mut Game, player: Seat, count: usize, list: &[Item]) {
    let drawn = pick_n_random_in(&mut g.world.rng, list, count);
    g.world.players[player].items.extend(&drawn);
    if drawn.iter().any(|i| SYNERGY_GEMS.contains(i)) {
        let bonuses = &mut g.world.players[player].bonus_synergies;
        for item in drawn {
            if let Some(s) = crate::game::data::game_data().synergy_given_by_gem(item) {
                if let Some((_, v)) = bonuses.iter_mut().find(|(ty, _)| *ty == s) {
                    *v += 1.0;
                } else {
                    bonuses.push((s, 1.0));
                }
            }
        }
        models::player::update_synergies(g, player);
    }
}

// port of gift-shop.ts:giftAmountOfPokemon (also used by giftRandomPokemonByRarity).
fn give_unit(g: &mut Game, seat: Seat, name: Pkm, hatch: bool) {
    let pid = create_pokemon_from_name(g, name, Custom::Player(seat));
    let Some(x) = utils::get_first_available_position_in_bench(g, seat) else {
        g.world.players[seat].pending_pokemons_to_give.push(pid);
        return;
    };
    let p = &mut g.world.pokemons[pid.0 as usize];
    if hatch {
        p.stacks_required = 5.0;
        p.add_max_hp(50.0);
        p.add_attack(5.0);
        p.add_ability_power(15.0);
    }
    p.position_x = x;
    p.position_y = 0;
    g.world.players[seat].board.set(pid, ());
    pokemon::hooks::on_acquired(g, pid, seat);
}

// port of gift-shop.ts:giftRandomPokemonByRarity
fn random_unit(g: &mut Game, seat: Seat, rarity: Rarity) {
    let stars = match rarity {
        Rarity::COMMON | Rarity::UNIQUE | Rarity::LEGENDARY => 3.0,
        Rarity::UNCOMMON | Rarity::RARE | Rarity::EPIC => 2.0,
        _ => 1.0,
    };
    let special = stars == 2.0;
    let count = if matches!(rarity, Rarity::ULTRA | Rarity::LEGENDARY) {
        2
    } else {
        1
    };
    let mut types: Vec<_> = models::synergies::get_top_synergies(g, seat, Some(count))
        .into_iter()
        .filter(|t| g.world.players[seat].has_synergy_active(*t))
        .collect();
    if types.contains(&Synergy::BABY) {
        types = models::synergies::get_top_synergies(g, seat, Some(count + 1));
        if let Some(i) = types.iter().position(|s| *s == Synergy::BABY) {
            types.remove(i);
        }
    }
    use crate::game::enums::PkmProposition;
    let pool: Vec<PkmProposition> = match rarity {
        Rarity::LEGENDARY => crate::game::pools::proposition_pool("LegendaryPool"),
        Rarity::UNIQUE => crate::game::pools::proposition_pool("UniquePool"),
        _ => precomputed::pokemons_per_rarity(g, rarity).into_iter().map(PkmProposition::Pkm).collect(),
    };
    let game_data = crate::game::data::game_data();
    let wanted: Vec<_> = pool
        .iter()
        .filter(|proposition| {
            let Some(pkm) = crate::game::pools::first_pkm(proposition) else {
                return false;
            };
            let pd = crate::data::get_pokemon_data(pkm);
            let Some(row) = game_data.pokemons.get(pkm.as_str()) else {
                return false;
            };
            row.base_alt_form == pkm.as_str()
                && pd.stars == stars
                && special == (row.additional || row.regional)
                && (!row.regional || g.world.players[seat].regional_pokemons.contains(&pkm))
                && types.iter().any(|s| pd.types.contains(s))
        })
        .cloned()
        .collect();
    let candidates = if wanted.is_empty() { pool } else { wanted };
    let selected = pick_random_in(&mut g.world.rng, &candidates)
        .unwrap_or(PkmProposition::Pkm(Pkm::DITTO));
    let names: Vec<Pkm> = match &selected {
        PkmProposition::Pkm(p) => vec![*p],
        PkmProposition::Duo(d) => game_data
            .pkm_duos
            .get(d)
            .into_iter()
            .flatten()
            .filter_map(|s| Pkm::parse(s))
            .collect(),
    };
    let obtained: Vec<_> = names
        .into_iter()
        .map(|p| create_pokemon_from_name(g, p, Custom::Player(seat)))
        .collect();
    crate::game::room::give_pokemons(g, &obtained, seat);
}

// port of gift-shop.ts:evolveRandomPokemonInBoard
fn star_gift(g: &mut Game, seat: Seat) {
    let mut can = vec![];
    let mut other = vec![];
    for pid in g.world.players[seat].board.keys() {
        let p = &g.world.pokemons[pid.0 as usize];
        if p.evolution_rule == "count" && p.has_evolution() {
            can.push(pid);
        } else if !utils::is_on_bench(g, pid) {
            other.push(pid);
        }
    }
    if !can.is_empty() {
        if let Some(pid) = pick_random_in(&mut g.world.rng, &can) {
            manager::evolve(g, pid, seat, EvolveArgs::of(manager::EvolutionType::ONE_TIME_EFFECT));
        }
    } else if !other.is_empty()
        && let Some(pid) = pick_random_in(&mut g.world.rng, &other)
    {
        let p = &mut g.world.pokemons[pid.0 as usize];
        p.add_max_hp(200.0);
        p.add_attack(10.0);
        p.add_ability_power(50.0);
        p.add_defense(5.0);
        p.add_special_defense(5.0);
        p.add_speed(20.0);
    }
}

// port of gift-shop.ts:giftFoodAndPicnic
fn banquet(g: &mut Game, seat: Seat) {
    let dishes: Vec<_> = DISHES
        .into_iter()
        .filter(|i| *i != Item::HERBA_MYSTICA)
        .collect();
    for pid in g.world.players[seat].board.keys() {
        if !pokemon::can_eat(g, pid) {
            continue;
        }
        let dish = match pick_random_in(&mut g.world.rng, &dishes) {
            Some(Item::SWEETS) => pick_random_in(&mut g.world.rng, &SWEETS),
            Some(Item::MUSHROOMS) => Some(
                random_weighted(
                    &mut g.world.rng,
                    &[
                        (Item::TINY_MUSHROOM, 77.0),
                        (Item::BIG_MUSHROOM, 20.0),
                        (Item::BALM_MUSHROOM, 3.0),
                    ],
                    None,
                    0.0,
                    1.0,
                    0.0,
                )
                .unwrap_or(Item::TINY_MUSHROOM),
            ),
            dish => dish,
        };
        if let Some(d) = dish {
            g.world.pokemons[pid.0 as usize].dishes.add(d);
        }
    }
    g.world.players[seat].items.extend([
        Item::TINY_MUSHROOM,
        Item::BIG_MUSHROOM,
        Item::BALM_MUSHROOM,
        Item::PICNIC_SET,
    ]);
}

// port of gift-shop.ts:openGift / GiftEffects
pub fn open_gift(g: &mut Game, gift: Gift, to: Seat, from: Seat) {
    if utils::get_free_space_on_bench(g, to) == 0.0
        && matches!(
            gift,
            Item::COMMON_GIFT
                | Item::UNCOMMON_GIFT
                | Item::RARE_GIFT
                | Item::EPIC_GIFT
                | Item::LEGENDARY_GIFT
                | Item::UNIQUE_GIFT
        )
    {
        g.world.players[to].items.push(gift);
        return;
    }
    match gift {
        Item::BERRIES_GIFT => items(g, to, 7, &BERRIES),
        Item::SWEETS_GIFT => items(g, to, 7, &SWEETS),
        Item::DITTO_GIFT => give_unit(g, to, Pkm::DITTO, false),
        Item::TICKET_BUNDLE => g.world.players[to].items.extend([
            Item::EXCHANGE_TICKET,
            Item::RECYCLE_TICKET,
            Item::BRONZE_DOJO_TICKET,
        ]),
        Item::HATCH_BUNDLE => {
            if chance(&mut g.world.rng, 0.1, None, 1.0) {
                crate::game::side::eggs::give_random_egg(g, to, true);
            } else {
                let list: Vec<_> = precomputed::pokemons_per_rarity(g, Rarity::HATCH)
                    .into_iter()
                    .filter(|p| crate::data::get_pokemon_data(*p).stars == 1.0)
                    .collect();
                for p in pick_n_random_in(&mut g.world.rng, &list, 2) {
                    give_unit(g, to, crate::data::get_pokemon_data(p).name, true);
                }
            }
        }
        Item::REGIONAL_TOUR => {
            g.world.players[to].items.push(Item::LAPRAS_PASSPORT);
            g.world.players[to].shop_free_rolls += 10.0;
        }
        Item::BANQUET => banquet(g, to),
        Item::STAR_GIFT => star_gift(g, to),
        Item::GEMS_BUNDLE => items(g, to, 3, &SYNERGY_GEMS),
        Item::POTION => {
            for seat in [to, from] {
                let p = &mut g.world.players[seat];
                p.life = crate::js::at_most(100.0, p.life + 10.0);
            }
        }
        Item::FORAGE_BAG => items(g, to, 3, &ITEM_COMPONENTS_NO_FOSSIL_OR_SCARF),
        Item::COLLECTION_BOX => {
            items(
                g,
                to,
                1,
                &[Item::SWEET_APPLE, Item::TART_APPLE, Item::SIRUPY_APPLE],
            );
            items(g, to, 1, &[Item::SILK_SCARF]);
            items(g, to, 1, &CRAFTABLE_ITEMS_NO_SCARVES);
            items(g, to, 1, &TOOLS);
            items(g, to, 2, &NON_SPECIAL_BERRIES);
        }
        Item::PRETTY_BOX => items(g, to, 2, &CRAFTABLE_ITEMS_NO_SCARVES),
        Item::DELUXE_BOX => items(g, to, 1, &ATLAS_ITEMS),
        Item::EMERA => g.world.players[to].atlas.emera += 1.0,
        Item::GOLDEN_EMERA => g.world.players[to].atlas.emera += 3.0,
        Item::TOOLBOX => items(g, to, 3, &TOOLS),
        Item::SMALL_EXP_GIFT | Item::LARGE_EXP_GIFT => {
            let amount = if gift == Item::SMALL_EXP_GIFT {
                8.0
            } else {
                24.0
            };
            let gained = models::player::add_experience(g, to, amount);
            if gained < amount {
                models::player::add_money(g, to, amount - gained, true);
            }
        }
        Item::COMMON_GIFT => random_unit(g, to, Rarity::COMMON),
        Item::UNCOMMON_GIFT => random_unit(g, to, Rarity::UNCOMMON),
        Item::RARE_GIFT => random_unit(g, to, Rarity::RARE),
        Item::EPIC_GIFT => random_unit(g, to, Rarity::EPIC),
        Item::ULTRA_GIFT => random_unit(g, to, Rarity::ULTRA),
        Item::UNIQUE_GIFT => random_unit(g, to, Rarity::UNIQUE),
        Item::LEGENDARY_GIFT => random_unit(g, to, Rarity::LEGENDARY),
        _ => g.unsupported("game:gift-shop:unknownGift"),
    }
}
