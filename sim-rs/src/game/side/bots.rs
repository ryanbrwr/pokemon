//! port of core/bot-manager.ts and core/bot.ts. The host delivers Mongo step data at lookup completion.
use crate::enums::{Item, Passive, Pkm, Synergy, T_MS, ability_per_tm};
use crate::game::{
    Game, Seat,
    models::player,
    pokemon::{
        effects,
        factory::{self, Custom},
    },
};
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Debug, Default)]
pub struct BotManager {
    pub bots: Vec<Bot>,
}

#[derive(Clone, Debug)]
pub struct Bot {
    pub player: Seat,
    pub step: usize,
    pub progress: f64,
    scenario: Option<Vec<BotStep>>,
}

#[derive(Clone, Debug)]
pub struct BotStep {
    board: Vec<Unit>,
    rounds_required: f64,
}

#[derive(Clone, Debug)]
struct Unit {
    name: Pkm,
    x: i32,
    y: i32,
    shiny: bool,
    emotion: String,
    items: Vec<Item>,
}

impl BotStep {
    /// A scripted step built in Rust (ghost lobbies), units as (name, x, y, items).
    pub fn new(board: Vec<(Pkm, i32, i32, Vec<Item>)>, rounds_required: f64) -> Self {
        let board = board
            .into_iter()
            .map(|(name, x, y, items)| Unit { name, x, y, shiny: false, emotion: "Normal".into(), items })
            .collect();
        BotStep { board, rounds_required }
    }
}

// port of types/models/bot-v2.ts:IStep and IDetailledPokemon as delivered by the host.
pub fn parse_steps(value: &Value) -> Result<Vec<BotStep>, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct InputStep {
        board: Vec<InputUnit>,
        rounds_required: f64,
    }
    #[derive(Deserialize)]
    struct InputUnit {
        name: String,
        x: i32,
        y: i32,
        emotion: Option<String>,
        shiny: Option<bool>,
        items: Option<Vec<String>>,
    }

    let input: Vec<InputStep> =
        serde_json::from_value(value.clone()).map_err(|e| format!("botScenario steps: {e}"))?;
    if input.is_empty() {
        return Err("botScenario needs an initial step".into());
    }
    input
        .into_iter()
        .map(|step| {
            let board = step
                .board
                .into_iter()
                .map(|u| {
                    let name = Pkm::parse(&u.name)
                        .ok_or_else(|| format!("invalid bot Pokémon {:?}", u.name))?;
                    let items = u
                        .items
                        .unwrap_or_default()
                        .into_iter()
                        .map(|s| Item::parse(&s).ok_or_else(|| format!("invalid bot item {s:?}")))
                        .collect::<Result<_, _>>()?;
                    Ok(Unit {
                        name,
                        x: u.x,
                        y: u.y,
                        shiny: u.shiny.unwrap_or(false),
                        emotion: u
                            .emotion
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "Normal".into()),
                        items,
                    })
                })
                .collect::<Result<_, String>>()?;
            Ok(BotStep {
                board,
                rounds_required: step.rounds_required,
            })
        })
        .collect()
}

// port of bot-manager.ts:addBot and bot.ts:constructor
pub fn add_bot(g: &mut Game, player: Seat) {
    g.state.bot_manager.bots.push(Bot {
        player,
        step: 0,
        progress: 0.,
        scenario: None,
    });
}

// port of bot.ts:initialize after BotV2.findOne resolves.
pub fn initialize(g: &mut Game, player: Seat, scenario: &[BotStep]) {
    let Some(bot) = g
        .state
        .bot_manager
        .bots
        .iter_mut()
        .find(|b| b.player == player)
    else {
        g.unsupported("game:decision:botScenario.player");
        return;
    };
    if bot.scenario.is_some() {
        return;
    }
    bot.scenario = Some(scenario.to_vec());
    for options in &crate::data::data().fairy_wands_by_synergy_level[..4] {
        if let Some(wand) = g.world.pick_random_in(options) {
            g.world.players[player].fairy_wands.push(wand);
        }
    }
    update_player_team(g, player, &scenario[0]);
}

// port of bot-manager.ts:updateBots and bot.ts:updateProgress
pub fn update_bots(g: &mut Game) {
    for index in 0..g.state.bot_manager.bots.len() {
        let bot = &mut g.state.bot_manager.bots[index];
        bot.progress += 1.;
        let Some(next) = bot
            .scenario
            .as_ref()
            .and_then(|steps| steps.get(bot.step + 1))
        else {
            continue;
        };
        if bot.progress < next.rounds_required {
            continue;
        }
        bot.step += 1;
        bot.progress -= next.rounds_required;
        let (player, step, next) = (bot.player, bot.step, next.clone());
        update_player_team(g, player, &next);
        update_flower_pots(g, player, step);
    }
}

// port of bot.ts:updatePlayerTeam
fn update_player_team(g: &mut Game, seat: Seat, step: &BotStep) {
    for pid in g.world.players[seat].board.keys() {
        g.world.players[seat].board.delete(pid);
    }
    for unit in &step.board {
        let pid = factory::create_pokemon_from_name(
            g,
            unit.name,
            Custom::Custom {
                emotion: unit.emotion.clone(),
                shiny: unit.shiny,
            },
        );
        g.world[pid].position_x = unit.x;
        g.world[pid].position_y = unit.y;
        for &item in &unit.items {
            if T_MS.contains(&item) {
                let Some(ability) = ability_per_tm(item) else { continue };
                if !g.world[pid].types.has(Synergy::HUMAN) {
                    continue;
                }
                g.world[pid].tm = ability;
                g.world[pid].skill = ability;
                g.world[pid].max_pp = 100.;
            } else if !g.world[pid].items.has(item) {
                g.world[pid].items.add(item);
                effects::on_item_dropped(g, seat, pid, item);
            }
        }
        g.world.players[seat].board.set(pid, ());
    }
    player::update_synergies(g, seat);
    // apply passives once the whole board is set (live Map iteration)
    let mut slot = 0;
    while slot < g.world.players[seat].board.slot_count() {
        if let Some((pid, _)) = g.world.players[seat].board.slot(slot) {
            if g.world[pid].passive != Passive::NONE {
                let p = &g.world.players[seat];
                let spot = p.has_synergy_active(Synergy::LIGHT)
                    && g.world[pid].position_x == p.light_x
                    && g.world[pid].position_y == p.light_y;
                effects::on_change_position(g, seat, pid);
                effects::on_spotlight_change(g, seat, pid, spot);
            }
        }
        slot += 1;
    }
}

// port of bot.ts:updateFlowerPots
fn update_flower_pots(g: &mut Game, seat: Seat, step: usize) {
    if !(6..30).contains(&step) || !step.is_multiple_of(3) {
        return;
    }
    let i = (step / 3 - 2) % 4;
    let Some(&pot) = g.world.players[seat].flower_pots.get(i) else {
        return;
    };
    let evolved =
        factory::create_pokemon_from_name(g, g.world[pot].evolution, Custom::Player(seat));
    g.world[evolved].action = crate::game::enums::PokemonActionState::SLEEP
        .as_str()
        .into();
    g.world.players[seat].flower_pots[i] = evolved;
}

// port of bot-logic.ts:getCategory(pkm)
pub fn get_category(_g: &mut Game, pkm: Pkm) -> String {
    use crate::enums::Rarity;
    let data = crate::data::get_pokemon_data(pkm);
    let tables = crate::game::data::game_data();
    let mut category = data.rarity.as_str().to_uppercase();
    if data.stars > 1.0
        && !matches!(
            data.rarity,
            Rarity::UNIQUE | Rarity::LEGENDARY | Rarity::SPECIAL
        )
    {
        let stages = tables.pokemons.get(pkm.as_str()).and_then(|p| p.stages);
        category.push_str(if stages == Some(2.0) { " 2S" } else { " 3S" });
    }
    let stars = if matches!(
        pkm,
        Pkm::DUDUNSPARCE
            | Pkm::OVERQWIL
            | Pkm::WYRDEER
            | Pkm::MEGA_SABLEYE
            | Pkm::HYDRAPPLE
            | Pkm::MAUSHOLD_FOUR
            | Pkm::PRIMAL_KYOGRE
            | Pkm::PRIMAL_GROUDON
            | Pkm::MEGA_RAYQUAZA
            | Pkm::SHAYMIN_SKY
            | Pkm::ULTRA_NECROZMA
            | Pkm::ZACIAN_CROWNED
    ) {
        3.0
    } else {
        data.stars
    };
    category.push_str(&format!(" T{}", stars));
    if tables
        .pkm_duos
        .values()
        .any(|duo| duo.iter().any(|p| p == pkm.as_str()))
    {
        category.push_str(" DUO");
    }
    category
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{enums::Role, io::decision, room};
    use serde_json::json;

    // port of game-parity/bots/oracle.ts: compare the asynchronous lookup and every progress tick.
    #[test]
    fn scenario_rotations_match_upstream_bot() {
        let oracle: Value =
            serde_json::from_str(include_str!("../../../game-parity/bots/expected.json")).unwrap();
        let mut g = Game::blank(5172, None);
        room::new_game_state(&mut g, &Default::default());
        let seat = room::new_player(
            &mut g,
            "bot",
            "bot",
            0.,
            1.,
            "0001/Normal",
            true,
            1.,
            "",
            Role::BOT,
        );
        add_bot(&mut g, seat);
        g.world.rng = crate::js::Rng::new(2159);
        g.world.uuid_counter = 1000;
        update_bots(&mut g);
        let event = json!({"t":"botScenario","player":"bot","steps":oracle["steps"]}).to_string();
        decision::apply(&mut g, &decision::parse_step(&event).unwrap());
        for (i, expected) in oracle["frames"].as_array().unwrap().iter().enumerate() {
            let bot = &g.state.bot_manager.bots[0];
            let p = &g.world.players[seat];
            let board: Vec<_> = p
                .board
                .keys()
                .into_iter()
                .map(|pid| {
                    let u = &g.world[pid];
                    json!([
                        u.id,
                        u.name.as_str(),
                        u.index,
                        u.position_x,
                        u.position_y,
                        u.emotion,
                        u.shiny,
                        u.skill.as_str(),
                        u.tm.as_str(),
                        u.max_pp as i32,
                        u.range as i32,
                        u.items
                            .values()
                            .iter()
                            .map(|i| i.as_str())
                            .collect::<Vec<_>>()
                    ])
                })
                .collect();
            let pots: Vec<_> = p
                .flower_pots
                .iter()
                .map(|pid| {
                    let u = &g.world[*pid];
                    json!([u.name.as_str(), u.action, u.shiny, u.emotion])
                })
                .collect();
            let frame = json!({"step":bot.step,"progress":bot.progress as i32,"draws":g.world.rng.calls,"ids":g.world.uuid_counter,
                 "board":board,"pots":pots,"wands":p.fairy_wands.iter().map(|i|i.as_str()).collect::<Vec<_>>(),
                 "items":p.items.iter().map(|i|i.as_str()).collect::<Vec<_>>(),"played":p.pokemons_played});
            assert_eq!(&frame, expected, "tick {i}");
            update_bots(&mut g);
        }
        assert!(g.world.unsupported_features.is_empty());
    }

    // port of game-room.ts:onCreate: only database bot seats register and skip assignShop.
    #[test]
    fn explicit_bot_seats_skip_trainer_shop() {
        let mut config = crate::game::driver::GameConfig::default();
        config.headless = false;
        config.seats.truncate(2);
        config.seats[0].is_bot = true;
        let g = crate::game::driver::new_game(&config);
        assert_eq!(g.state.bot_manager.bots.len(), 1);
        assert_eq!(g.state.bot_manager.bots[0].player, 0);
        assert!(g.state.players[0].shop.is_empty());
        assert_eq!(g.state.players[0].role, Some(Role::BOT));
        assert!(g.state.players[1].shop.iter().any(|p| *p != Pkm::DEFAULT));
    }
}
