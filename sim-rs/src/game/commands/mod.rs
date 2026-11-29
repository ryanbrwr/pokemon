//! port of rooms/commands/game-commands.ts — the Dispatcher boundary.
//!
//! FROZEN framework (implemented). Each upstream `Command` class is one `Command` variant whose
//! payload mirrors the TS payload (client → the acting seat). `dispatch` = colyseus
//! `Dispatcher.dispatch`: run `execute`, then dispatch the returned child commands in order.
//! This enum is also the decision-log boundary (io/decision.rs): the lab drives the room only
//! through these commands plus `room::pick_choice` and `mini_game::apply_vector`.

pub mod actions;
pub mod update;

use crate::enums::Item;
use crate::game::{Game, Seat};

#[derive(Clone, Debug)]
pub enum Command {
    /// OnBuyPokemonCommand { playerId, index }
    BuyPokemon { player: Seat, index: usize },
    /// OnRemoveFromShopCommand { playerId, index }
    RemoveFromShop { player: Seat, index: usize },
    /// OnPokemonCatchCommand { client, playerId, id } (wanderer id)
    PokemonCatch { player: Seat, id: String },
    /// OnDragDropPokemonCommand { client, detail: { id, x, y } }
    DragDropPokemon { player: Seat, id: String, x: i32, y: i32 },
    /// OnSwitchBenchAndBoardCommand { client, pokemonId }
    SwitchBenchAndBoard { player: Seat, pokemon_id: String },
    /// OnDragDropCombineCommand { client, detail: { itemA, itemB } }
    DragDropCombine { player: Seat, item_a: Item, item_b: Item },
    /// OnDragDropItemCommand { client, detail: { id, zone, index } } (zone: "board" |
    /// "flower-pot-zone" | "berry-tree-zone" ..., index = x + 8 * y on the board)
    DragDropItem { player: Seat, item: Item, zone: String, index: i32 },
    /// OnSellPokemonCommand { client, pokemonId }
    SellPokemon { player: Seat, pokemon_id: String },
    /// OnUseItemCommand { client, item }
    UseItem { player: Seat, item: Item },
    /// OnShopRerollCommand (playerId)
    ShopReroll { player: Seat },
    /// OnLockCommand (playerId)
    Lock { player: Seat },
    /// OnLevelUpCommand (playerId)
    LevelUp { player: Seat },
    /// OnPickBerryCommand { playerId, berryIndex }
    PickBerry { player: Seat, berry_index: usize },
    /// OnUpdateCommand { deltaTime }
    Update { delta_time: f64 },
    /// OnUpdatePhaseCommand
    UpdatePhase,
}

/// colyseus `Dispatcher.dispatch(command)`: execute, then the child commands it returns, in order.
pub fn dispatch(g: &mut Game, command: Command) {
    if !crate::worker::control::permits_command(g,&command){return;}
    let craft=if crate::worker::craft_capture::observing(g) && !crate::worker::craft_capture::in_prelude(){crate::worker::control::command_action(&command).and_then(|(s,a)|crate::worker::craft_capture::before(g,s,&a,true))}else{None};
    let gold=crate::worker::gold::before(g,&command);
    let children = execute(g, command);
    for c in children {
        dispatch(g, c);
    }
    crate::worker::craft_capture::after(g,craft);
    if let Some(frame)=gold{crate::worker::gold::after(g,frame);}
}

fn execute(g: &mut Game, command: Command) -> Vec<Command> {
    use actions::*;
    match command {
        Command::BuyPokemon { player, index } => on_buy_pokemon(g, player, index),
        Command::RemoveFromShop { player, index } => on_remove_from_shop(g, player, index),
        Command::PokemonCatch { player, id } => on_pokemon_catch(g, player, &id),
        Command::DragDropPokemon { player, id, x, y } => on_drag_drop_pokemon(g, player, &id, x, y),
        Command::SwitchBenchAndBoard { player, pokemon_id } => on_switch_bench_and_board(g, player, &pokemon_id),
        Command::DragDropCombine { player, item_a, item_b } => on_drag_drop_combine(g, player, item_a, item_b),
        Command::DragDropItem { player, item, zone, index } => on_drag_drop_item(g, player, item, &zone, index),
        Command::SellPokemon { player, pokemon_id } => on_sell_pokemon(g, player, &pokemon_id),
        Command::UseItem { player, item } => on_use_item(g, player, item),
        Command::ShopReroll { player } => on_shop_reroll(g, player),
        Command::Lock { player } => on_lock(g, player),
        Command::LevelUp { player } => on_level_up(g, player),
        Command::PickBerry { player, berry_index } => on_pick_berry(g, player, berry_index),
        Command::Update { delta_time } => return update::on_update(g, delta_time),
        Command::UpdatePhase => {
            update::on_update_phase(g);
            return vec![];
        }
    }
    vec![]
}
