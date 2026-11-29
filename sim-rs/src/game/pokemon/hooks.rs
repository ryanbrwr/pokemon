//! Per-class overrides of models/colyseus-models/pokemon.ts, dispatched by `Pkm`
//! (upstream: virtual methods on ~1300 subclasses; the base implementations are no-ops).
//! Owner: batch `evolution`. Add one `match` arm per class that overrides the method, in the
//! upstream statement order of that override. `crate::data::unit_hooks(name)` lists which
//! classes override what (data/unit-hooks.json); unhandled overrides must call
//! `g.unsupported("game:pokemon:<hook>:<PKM>")`.

use crate::enums::*;
use crate::game::{Game, Seat};
use crate::models::pokemon::Pid;

fn overrides(name: Pkm, hook: &str) -> bool {
    name != Pkm::DEFAULT && crate::data::unit_hooks(name).iter().any(|h| h == hook)
}

// port of pokemon.ts:onAcquired and afterSell (inventory items associated with forms).
fn form_item(name: Pkm) -> Option<Item> {
    Some(match name {
        Pkm::MELMETAL => Item::MYSTERY_BOX,
        Pkm::ROTOM
        | Pkm::ROTOM_HEAT
        | Pkm::ROTOM_WASH
        | Pkm::ROTOM_FROST
        | Pkm::ROTOM_FAN
        | Pkm::ROTOM_MOW
        | Pkm::ROTOM_DRONE => Item::ROTOM_CATALOG,
        Pkm::DEOXYS | Pkm::DEOXYS_ATTACK | Pkm::DEOXYS_DEFENSE | Pkm::DEOXYS_SPEED => {
            Item::METEORITE
        }
        Pkm::ZYGARDE_10 | Pkm::ZYGARDE_50 => Item::ZYGARDE_CUBE,
        _ => return None,
    })
}

// port of pokemon.ts:ogerponOnAcquired
fn ogerpon_mask(name: Pkm) -> Option<Option<Item>> {
    Some(match name {
        Pkm::OGERPON_TEAL_MASK => Some(Item::TEAL_MASK),
        Pkm::OGERPON_WELLSPRING_MASK => Some(Item::WELLSPRING_MASK),
        Pkm::OGERPON_CORNERSTONE_MASK => Some(Item::CORNERSTONE_MASK),
        Pkm::OGERPON_HEARTHFLAME_MASK => Some(Item::HEARTHFLAME_MASK),
        Pkm::OGERPON_TEAL
        | Pkm::OGERPON_WELLSPRING
        | Pkm::OGERPON_CORNERSTONE
        | Pkm::OGERPON_HEARTHFLAME => None,
        _ => return None,
    })
}

// port of pokemon.ts:alcremieByFlavor
const FLAVORS: &[(Item, Pkm)] = &[
    (Item::VANILLA_FLAVOR, Pkm::ALCREMIE_VANILLA),
    (Item::RUBY_FLAVOR, Pkm::ALCREMIE_RUBY),
    (Item::MATCHA_FLAVOR, Pkm::ALCREMIE_MATCHA),
    (Item::MINT_FLAVOR, Pkm::ALCREMIE_MINT),
    (Item::LEMON_FLAVOR, Pkm::ALCREMIE_LEMON),
    (Item::SALTED_FLAVOR, Pkm::ALCREMIE_SALTED),
    (Item::RUBY_SWIRL_FLAVOR, Pkm::ALCREMIE_RUBY_SWIRL),
    (Item::CARAMEL_SWIRL_FLAVOR, Pkm::ALCREMIE_CARAMEL_SWIRL),
    (Item::RAINBOW_SWIRL_FLAVOR, Pkm::ALCREMIE_RAINBOW_SWIRL),
];

// port of array.ts:removeInArray
fn remove_item(items: &mut Vec<Item>, item: Item) {
    if let Some(at) = items.iter().position(|i| *i == item) {
        items.remove(at);
    }
}

// port of pokemon.ts:<Class>.onAcquired
pub fn on_acquired(g: &mut Game, pid: Pid, player: Seat) {
    let name = g.world.pokemons[pid.0 as usize].name;
    if let Some(item) = form_item(name) {
        let items = &mut g.world.players[player].items;
        if !items.contains(&item) {
            items.push(item);
        }
        return;
    }
    if let Some(mask) = ogerpon_mask(name) {
        let items = &mut g.world.players[player].items;
        for it in OGERPON_MASKS {
            if Some(it) != mask && !items.contains(&it) {
                items.push(it);
            }
        }
        if let Some(it) = mask {
            remove_item(items, it);
        }
        return;
    }
    if let Some((flavor, _)) = FLAVORS.iter().find(|(_, evo)| *evo == name) {
        remove_item(&mut g.world.players[player].items, *flavor);
        g.world.pokemons[pid.0 as usize].items.delete(*flavor);
        return;
    }
    let p = &mut g.world.pokemons[pid.0 as usize];
    let pl = &mut g.world.players[player];
    let title = match name {
        Pkm::GYARADOS => Some("FISHERMAN"),
        Pkm::PRIMAL_GROUDON | Pkm::PRIMAL_KYOGRE | Pkm::MEGA_RAYQUAZA => Some("PRIMAL"),
        Pkm::GHOLDENGO => Some("GOLDEN"),
        Pkm::MILOTIC => Some("SIREN"),
        Pkm::URSALUNA_BLOODMOON => Some("BLOODY"),
        Pkm::WISHIWASHI_SCHOOL => Some("FEARSOME"),
        Pkm::ANNIHILAPE => {
            p.atk -= 10.0;
            Some("ANNIHILATOR")
        }
        Pkm::NAGANADEL => {
            p.atk -= 10.0;
            None
        }
        Pkm::COSMOEM => {
            p.stacks = -1.0;
            p.hp -= 10.0;
            p.hp -= 80.0;
            p.max_hp = p.hp;
            None
        }
        Pkm::SOLGALEO | Pkm::LUNALA => {
            p.hp -= 80.0;
            p.max_hp = p.hp;
            Some("STARGAZER")
        }
        Pkm::STANTLER => {
            p.original_map = pl.map.clone();
            None
        }
        Pkm::ARMAROUGE | Pkm::CERULEDGE => {
            p.items.delete(if name == Pkm::ARMAROUGE {
                Item::AUSPICIOUS_ARMOR
            } else {
                Item::MALICIOUS_ARMOR
            });
            None
        }
        Pkm::DIPPLIN | Pkm::HYDRAPPLE | Pkm::APPLETUN | Pkm::FLAPPLE => {
            let meal = match name {
                Pkm::APPLETUN => Item::SWEET_APPLE,
                Pkm::FLAPPLE => Item::TART_APPLE,
                _ => Item::SIRUPY_APPLE,
            };
            p.dishes.delete(meal);
            p.items.delete(meal);
            None
        }
        Pkm::URSHIFU_RAPID | Pkm::URSHIFU_SINGLE => {
            remove_item(&mut pl.items, Item::SCROLL_OF_WATERS);
            remove_item(&mut pl.items, Item::SCROLL_OF_DARKNESS);
            p.items.delete(if name == Pkm::URSHIFU_RAPID {
                Item::SCROLL_OF_WATERS
            } else {
                Item::SCROLL_OF_DARKNESS
            });
            None
        }
        Pkm::BASCULIN_BLUE | Pkm::BASCULIN_RED | Pkm::BASCULIN_WHITE => {
            let board = pl.board.keys();
            [Pkm::BASCULIN_BLUE, Pkm::BASCULIN_RED, Pkm::BASCULIN_WHITE]
                .iter()
                .all(|n| {
                    board
                        .iter()
                        .any(|p| g.world.pokemons[p.0 as usize].name == *n)
                })
                .then_some("AQUARIOPHILE")
        }
        Pkm::FALINKS_BRASS => {
            pl.effects.add(EffectEnum::FALINKS_BRASS);
            None
        }
        Pkm::FALINKS_TROOPER => {
            crate::game::models::effects::update(g, player);
            None
        }
        Pkm::NINJASK => {
            if let Some(x) = crate::game::utils::get_first_available_position_in_bench(g, player) {
                let shed = crate::game::pokemon::factory::create_pokemon_from_name(
                    g,
                    Pkm::SHEDINJA,
                    crate::game::pokemon::factory::Custom::Player(player),
                );
                g.world.pokemons[shed.0 as usize].position_x = x;
                g.world.pokemons[shed.0 as usize].position_y = 0;
                g.world.players[player].board.set(shed, ());
            }
            None
        }
        Pkm::ORICORIO_BAILE | Pkm::ORICORIO_PA_U | Pkm::ORICORIO_POMPOM | Pkm::ORICORIO_SENSU => {
            for (pot, it) in pl.flower_pots.iter().zip([
                Item::RED_NECTAR,
                Item::YELLOW_NECTAR,
                Item::PINK_NECTAR,
                Item::PURPLE_NECTAR,
            ]) {
                if g.world.pokemons[pot.0 as usize].evolution == Pkm::DEFAULT
                    && !pl.items.contains(&it)
                {
                    pl.items.push(it);
                }
            }
            None
        }
        _ => {
            if overrides(name, "onAcquired") {
                g.unsupported(&format!("game:pokemon:onAcquired:{}", name.as_str()));
            }
            None
        }
    };
    if let Some(title) = title {
        let titles = &mut g.world.players[player].titles;
        if !titles.iter().any(|t| t == title) {
            titles.push(title.to_owned());
        }
    }
}

// port of pokemon.ts:<Class>.afterSell
pub fn after_sell(g: &mut Game, pid: Pid, player: Seat) {
    let name = g.world.pokemons[pid.0 as usize].name;
    let p = &mut g.world.players[player];
    if let Some(it) = form_item(name).filter(|it| *it != Item::ZYGARDE_CUBE) {
        remove_item(&mut p.items, it);
        return;
    }
    if ogerpon_mask(name).is_some() {
        for it in OGERPON_MASKS {
            remove_item(&mut p.items, it)
        }
        return;
    }
    match name {
        Pkm::TIMBURR | Pkm::GURDURR | Pkm::CONKELDURR => {
            crate::game::models::player::update_pillars(g, player)
        }
        Pkm::CHARCADET => {
            remove_item(&mut p.items, Item::MALICIOUS_ARMOR);
            remove_item(&mut p.items, Item::AUSPICIOUS_ARMOR);
        }
        Pkm::FALINKS_BRASS => {
            p.effects.delete(EffectEnum::FALINKS_BRASS);
        }
        Pkm::FALINKS_TROOPER => crate::game::models::effects::update(g, player),
        _ if overrides(name, "afterSell") => {
            g.unsupported(&format!("game:pokemon:afterSell:{}", name.as_str()))
        }
        _ => {}
    }
}

// port of pokemon.ts:PikachuSurfer.onItemRemoved
pub fn on_item_removed(g: &mut Game, pid: Pid, item: Item, player: Seat) {
    if g.world.pokemons[pid.0 as usize].name == Pkm::PIKACHU_SURFER && item == Item::SURFBOARD {
        crate::game::pokemon::factory::transform_pokemon(g, player, pid, Pkm::PIKACHU);
    }
}

// port of pokemon.ts:updateCastform
pub fn update_castform(g: &mut Game, pid: Pid, player: Seat) {
    let name = match g.state.weather {
        Weather::SNOW => Pkm::CASTFORM_HAIL,
        Weather::RAIN => Pkm::CASTFORM_RAIN,
        Weather::DROUGHT | Weather::ZENITH => Pkm::CASTFORM_SUN,
        _ => Pkm::CASTFORM,
    };
    if g.world.pokemons[pid.0 as usize].name != name {
        crate::game::pokemon::factory::transform_pokemon(g, player, pid, name);
    }
}

// port of pokemon.ts:evolutionRule.divergentEvolution
pub fn divergent_evolution(g: &mut Game, pid: Pid, player: Seat) -> Option<Pkm> {
    divergent_evolution_with_item(g, pid, player, None)
}

// port of pokemon.ts:evolutionRule.divergentEvolution, including item-rule arguments
pub fn divergent_evolution_with_item(
    g: &mut Game,
    pid: Pid,
    seat: Seat,
    item: Option<Item>,
) -> Option<Pkm> {
    let p = &g.world.pokemons[pid.0 as usize];
    let pl = &g.world.players[seat];
    let regional = |a, b| {
        if pl.regional_pokemons.contains(&a) {
            a
        } else {
            b
        }
    };
    Some(match p.name {
        Pkm::DEWOTT => regional(Pkm::HISUI_SAMUROTT, Pkm::SAMUROTT),
        Pkm::CUBONE => regional(Pkm::ALOLAN_MAROWAK, Pkm::MAROWAK),
        Pkm::GOOMY => regional(Pkm::HISUI_SLIGGOO, Pkm::SLIGOO),
        Pkm::PIKACHU => regional(Pkm::ALOLAN_RAICHU, Pkm::RAICHU),
        Pkm::QUILAVA => regional(Pkm::HISUIAN_TYPHLOSION, Pkm::TYPHLOSION),
        Pkm::WURMPLE => regional(Pkm::CASCOON, Pkm::SILCOON),
        Pkm::KOFFING => regional(Pkm::GALARIAN_WEEZING, Pkm::WEEZING),
        Pkm::EXEGGCUTE => regional(Pkm::ALOLAN_EXEGGUTOR, Pkm::EXEGGUTOR),
        Pkm::PETILIL => regional(Pkm::HISUIAN_LILLIGANT, Pkm::LILIGANT),
        Pkm::BERGMITE => regional(Pkm::HISUI_AVALUGG, Pkm::AVALUGG),
        Pkm::KIRLIA => {
            if pl.synergy(Synergy::FIGHTING) >= pl.synergy(Synergy::FAIRY) {
                Pkm::GALLADE
            } else {
                Pkm::GARDEVOIR
            }
        }
        Pkm::SLOWPOKE => {
            if pl.synergy(Synergy::PSYCHIC) >= pl.synergy(Synergy::WATER) {
                Pkm::SLOWKING
            } else {
                Pkm::SLOWBRO
            }
        }
        Pkm::GALARIAN_SLOWPOKE => {
            if pl.synergy(Synergy::PSYCHIC) >= pl.synergy(Synergy::POISON) {
                Pkm::GALARIAN_SLOWKING
            } else {
                Pkm::GALARIAN_SLOWBRO
            }
        }
        Pkm::CLAMPERL => {
            if pl.synergy(Synergy::DARK) >= pl.synergy(Synergy::PSYCHIC) {
                Pkm::HUNTAIL
            } else {
                Pkm::GOREBYSS
            }
        }
        Pkm::ESPURR => {
            if pl.synergy(Synergy::PSYCHIC) >= pl.synergy(Synergy::FIELD) {
                Pkm::MEOWSTIC_MALE
            } else {
                Pkm::MEOWSTIC_FEMALE
            }
        }
        Pkm::POLIWHIRL => {
            if pl
                .board
                .keys()
                .iter()
                .map(|pid| &g.world.pokemons[pid.0 as usize])
                .filter(|r| r.name == p.name)
                .map(|r| r.position_y)
                .max()
                == Some(3)
            {
                Pkm::POLIWRATH
            } else {
                Pkm::POLITOED
            }
        }
        Pkm::CHERUBI => {
            if (p.position_x, p.position_y) == (pl.light_x, pl.light_y)
                && pl.has_synergy_active(Synergy::LIGHT)
            {
                Pkm::CHERRIM_SUNLIGHT
            } else {
                Pkm::CHERRIM
            }
        }
        Pkm::COSMOEM => {
            if (p.position_x, p.position_y) == (pl.light_x, pl.light_y)
                && crate::data::synergy_tiers(Synergy::LIGHT)
                    .iter()
                    .any(|e| pl.effects.has(*e))
            {
                Pkm::SOLGALEO
            } else {
                Pkm::LUNALA
            }
        }
        Pkm::BASCULIN_WHITE => {
            if p.death_count >= 5.0 {
                Pkm::BASCULEGION_FEMALE
            } else {
                Pkm::BASCULEGION_MALE
            }
        }
        Pkm::SPEWPA => {
            crate::game::pokemon::factory::get_alt_form_for_player(g, Pkm::VIVILLON, seat)
        }
        Pkm::APPLIN => match item {
            Some(Item::SWEET_APPLE) => Pkm::APPLETUN,
            Some(Item::TART_APPLE) => Pkm::FLAPPLE,
            _ => Pkm::DIPPLIN,
        },
        Pkm::CHARCADET => {
            if item == Some(Item::MALICIOUS_ARMOR) {
                Pkm::CERULEDGE
            } else {
                Pkm::ARMAROUGE
            }
        }
        Pkm::KUBFU => {
            if item == Some(Item::SCROLL_OF_WATERS) {
                Pkm::URSHIFU_RAPID
            } else {
                Pkm::URSHIFU_SINGLE
            }
        }
        Pkm::MILCERY => FLAVORS
            .iter()
            .find(|(it, _)| Some(*it) == item)
            .map(|(_, ev)| *ev)
            .unwrap_or(Pkm::DEFAULT),
        Pkm::BURMY_PLANT => Pkm::WORMADAM_PLANT,
        Pkm::BURMY_SANDY => Pkm::WORMADAM_SANDY,
        Pkm::BURMY_TRASH => Pkm::WORMADAM_TRASH,
        Pkm::FLABEBE => Pkm::FLOETTE,
        Pkm::FLABEBE_YELLOW => Pkm::FLOETTE_YELLOW,
        Pkm::FLABEBE_ORANGE => Pkm::FLOETTE_ORANGE,
        Pkm::FLABEBE_BLUE => Pkm::FLOETTE_BLUE,
        Pkm::FLABEBE_WHITE => Pkm::FLOETTE_WHITE,
        Pkm::FLOETTE => Pkm::FLORGES,
        Pkm::FLOETTE_YELLOW => Pkm::FLORGES_YELLOW,
        Pkm::FLOETTE_ORANGE => Pkm::FLORGES_ORANGE,
        Pkm::FLOETTE_BLUE => Pkm::FLORGES_BLUE,
        Pkm::FLOETTE_WHITE => Pkm::FLORGES_WHITE,
        Pkm::EEVEE => match item {
            Some(Item::WATER_STONE) => Pkm::VAPOREON,
            Some(Item::FIRE_STONE) => Pkm::FLAREON,
            Some(Item::THUNDER_STONE) => Pkm::JOLTEON,
            Some(Item::DUSK_STONE) => Pkm::UMBREON,
            Some(Item::MOON_STONE) => Pkm::SYLVEON,
            Some(Item::LEAF_STONE) => Pkm::LEAFEON,
            Some(Item::DAWN_STONE) => Pkm::ESPEON,
            _ => Pkm::GLACEON,
        },
        Pkm::TYPE_NULL => match item.and_then(synergy_given_by_item) {
            Some(Synergy::BUG) => Pkm::SILVALLY_BUG,
            Some(Synergy::DARK) => Pkm::SILVALLY_DARK,
            Some(Synergy::DRAGON | Synergy::FOSSIL) => Pkm::SILVALLY_DRAGON,
            Some(Synergy::ELECTRIC) => Pkm::SILVALLY_ELECTRIC,
            Some(Synergy::FAIRY | Synergy::AMORPHOUS) => Pkm::SILVALLY_FAIRY,
            Some(Synergy::FIGHTING | Synergy::WILD) => Pkm::SILVALLY_FIGHTING,
            Some(Synergy::FIRE | Synergy::GOURMET) => Pkm::SILVALLY_FIRE,
            Some(Synergy::FLYING) => Pkm::SILVALLY_FLYING,
            Some(Synergy::GHOST) => Pkm::SILVALLY_GHOST,
            Some(Synergy::GRASS | Synergy::FLORA) => Pkm::SILVALLY_GRASS,
            Some(Synergy::GROUND) => Pkm::SILVALLY_GROUND,
            Some(Synergy::ICE) => Pkm::SILVALLY_ICE,
            Some(Synergy::POISON | Synergy::MONSTER) => Pkm::SILVALLY_POISON,
            Some(Synergy::PSYCHIC) => Pkm::SILVALLY_PSYCHIC,
            Some(Synergy::ROCK) => Pkm::SILVALLY_ROCK,
            Some(Synergy::STEEL | Synergy::ARTIFICIAL) => Pkm::SILVALLY_STEEL,
            Some(Synergy::WATER | Synergy::AQUATIC) => Pkm::SILVALLY_WATER,
            _ => Pkm::SILVALLY,
        },
        Pkm::TYROGUE => {
            let recipe = item.and_then(|it| {
                crate::game::data::game_data()
                    .config("ItemRecipe")
                    .and_then(|table| table[it.as_str()].as_array())
            });
            let component = |c: Item| {
                item == Some(c)
                    || recipe
                        .is_some_and(|list| list.iter().any(|i| i.as_str() == Some(c.as_str())))
            };
            if component(Item::CHARCOAL) || component(Item::MAGNET) {
                Pkm::HITMONLEE
            } else if component(Item::HEART_SCALE) || component(Item::NEVER_MELT_ICE) {
                Pkm::HITMONCHAN
            } else {
                Pkm::HITMONTOP
            }
        }
        _ => return None,
    })
}
