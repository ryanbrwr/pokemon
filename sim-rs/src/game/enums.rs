//! Game-only enums that `crate::enums` (generated from combat data) does not carry.
//! FROZEN (integrator). String-valued upstream enums keep their JS string in `as_str` because
//! snapshots and decision logs use the JS value. Large open-ended enums (`DungeonPMDO`, `Title`,
//! `PkmDuo`) are kept as `String` like the core `Player` does (`map`, `titles`).

macro_rules! str_enum {
    ($(#[$m:meta])* $name:ident { $($v:ident = $s:literal),* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($v),* }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$v),*];
            pub fn as_str(self) -> &'static str { match self { $($name::$v => $s),* } }
            pub fn parse(s: &str) -> Option<Self> { match s { $($s => Some($name::$v),)* _ => None } }
        }
    };
}

/// types/enum/Game.ts:GamePhaseState (numeric in JS: PICK = 0, FIGHT = 1, TOWN = 2)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum GamePhaseState {
    PICK = 0,
    FIGHT = 1,
    #[default]
    TOWN = 2,
}

str_enum!(
    /// types/enum/Game.ts:GameMode
    GameMode { CUSTOM_LOBBY = "CUSTOM_LOBBY", CLASSIC = "CLASSIC", RANKED = "RANKED", SCRIBBLE = "SCRIBBLE", TOURNAMENT = "TOURNAMENT", DOUBLE_UP = "DOUBLE_UP" }
);

str_enum!(
    /// types/enum/Game.ts:BattleResult
    BattleResult { WIN = "WIN", DEFEAT = "DEFEAT", DRAW = "DRAW" }
);

str_enum!(
    /// types/enum/Game.ts:PokemonActionState (board model `action`, avatar `action`)
    PokemonActionState { IDLE = "Idle", ATTACK = "Attack", ABILITY = "Ability", WALK = "Walk", SLEEP = "Sleep", HOP = "Hop", HURT = "Hurt", EMOTE = "Emote", EAT = "Eat", FISH = "Fish", BLOSSOM = "Blossom", NEST = "Nest", TRAINING = "Training" }
);

str_enum!(
    /// models/colyseus-models/player-choice.ts:PlayerChoiceType
    PlayerChoiceType { ITEM = "item", ADD_PICK = "addPick", STARTER = "starter", UNIQUE = "unique", LEGENDARY = "legendary", MISSION_ORDER = "mission_order", WAND = "wand", GIFTS = "gifts", ZMOVES = "zmoves", FORM_CHANGE = "form_change" }
);

str_enum!(
    /// types/enum/Wanderer.ts:WandererType
    WandererType { CATCHABLE = "CATCHABLE", UNOWN = "UNOWN", UNOWN_SPELL = "UNOWN_SPELL", DIALOG = "DIALOG", OUTLAW = "OUTLAW" }
);

str_enum!(
    /// types/enum/Wanderer.ts:WandererBehavior
    WandererBehavior { RUN_THROUGH = "RUN_THROUGH", SPECTATE = "SPECTATE" }
);

str_enum!(
    /// types/index.ts:Role
    Role { ADMIN = "ADMIN", MODERATOR = "MODERATOR", BASIC = "BASIC", BOT = "BOT", BOT_MANAGER = "BOT_MANAGER" }
);

str_enum!(
    /// game-commands.ts IDragDropItemMessage.zone
    DropZone { BOARD = "board", FLOWER_POT_ZONE = "flower-pot-zone", BERRY_TREE_ZONE = "berry-tree-zone" }
);

str_enum!(
    /// game-room.ts spawnOnBench anim
    SpawnAnim { SPAWN = "spawn", FISHING = "fishing", NEST = "nest" }
);

/// types/enum/Pokemon.ts:PkmProposition = Pkm | PkmDuo
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PkmProposition {
    Pkm(crate::enums::Pkm),
    /// `PkmDuo` value (e.g. "LATIOS_LATIAS"); expanded through `data::pkm_duo(..)`
    Duo(String),
}

/// `TownEncounter` = one of the `TownEncounters` Pkm values.
pub type TownEncounter = crate::enums::Pkm;
/// `Gift` = one of the `Gifts` Item values.
pub type Gift = crate::enums::Item;
