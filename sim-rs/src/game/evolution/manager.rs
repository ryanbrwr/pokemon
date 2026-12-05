//! port of core/evolution-logic/evolution-manager.ts:EvolutionManager. Owner: batch `evolution`.

use crate::enums::*;
use crate::game::{Game, Seat};
use crate::models::pokemon::Pid;

/// The `EvolutionContext` of the TS handlers (types/EvolutionRules.ts): `kind` is `context.type`,
/// `has_state` / `has_board` stand for `context.state` / `context.board` (read from `g`),
/// `money` for MONEY, `item_given` for ITEM, `mega_stone_used` for MEGA.
#[derive(Clone, Copy, Debug, Default)]
pub struct EvolveArgs {
    pub kind: Option<EvolutionType>,
    pub has_state: bool,
    pub has_board: bool,
    pub money: Option<f64>,
    pub item_given: Option<Item>,
    pub mega_stone_used: bool,
    pub after_evolve_check: bool,
    /// One-call divergentEvolution override, used for Burmy on region change.
    pub evolution_override: Option<Pkm>,
}

impl EvolveArgs {
    pub fn of(kind: EvolutionType) -> Self {
        EvolveArgs { kind: Some(kind), ..Default::default() }
    }
}

/// `EvolutionType` (types/EvolutionRules.ts), the rule type and the context type
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvolutionType {
    COUNT,
    ITEM,
    STATE,
    MONEY,
    PLACEMENT,
    HATCH,
    STACK,
    MEGA,
    ONE_TIME_EFFECT,
}

pub type EvolutionRuleType = EvolutionType;

impl EvolutionType {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "count" => Self::COUNT,
            "item" => Self::ITEM,
            "state" => Self::STATE,
            "money" => Self::MONEY,
            "placement" => Self::PLACEMENT,
            "hatch" => Self::HATCH,
            "stack" => Self::STACK,
            "mega" => Self::MEGA,
            "effect" => Self::ONE_TIME_EFFECT,
            _ => return None,
        })
    }
}

// port of evolution-manager.ts:getHandler(evolutionRule)
// (ONE_TIME_EFFECT has no handler there: it throws "Unknown evolution rule type")
pub fn get_handler(g: &Game, pokemon: Pid) -> Option<EvolutionRuleType> {
    EvolutionRuleType::parse(&g.world.pokemons[pokemon.0 as usize].evolution_rule)
        .filter(|t| *t != EvolutionType::ONE_TIME_EFFECT)
}

// port of evolution-manager.ts:tryEvolve(pokemon, player, ...args) -> evolved Pokemon | undefined
pub fn try_evolve(g: &mut Game, pokemon: Pid, player: Seat, args: EvolveArgs) -> Option<Pid> {
    if can_evolve(g, pokemon, player, args) {
        Some(evolve(g, pokemon, player, args))
    } else {
        None
    }
}

// port of evolution-manager.ts:evolve(pokemon, player, context)
pub fn evolve(g: &mut Game, pokemon: Pid, player: Seat, args: EvolveArgs) -> Pid {
    use super::handlers as h;
    let evolved = match get_handler(g, pokemon).unwrap_or(EvolutionRuleType::COUNT) {
        EvolutionRuleType::COUNT => h::count_evolve_with_args(g, pokemon, player, args),
        EvolutionRuleType::ITEM => h::item_evolve_with_args(g, pokemon, player, args),
        EvolutionRuleType::HATCH => h::hatch_evolve_with_args(g, pokemon, player, args),
        _ => h::transform(g, pokemon, player, args),
    };
    after_evolve(
        g,
        evolved,
        pokemon,
        player,
        EvolveArgs {
            evolution_override: None,
            ..args
        },
    );
    evolved
}

// port of evolution-manager.ts:afterEvolve(pokemonEvolved, pokemonBeforeEvolution, player, ...args)
pub fn after_evolve(
    g: &mut Game,
    pokemon_evolved: Pid,
    pokemon_before_evolution: Pid,
    player: Seat,
    args: EvolveArgs,
) {
    crate::game::models::player::update_synergies(g, player);
    if g.world.pokemons[pokemon_before_evolution.0 as usize].supercharged {
        g.world.pokemons[pokemon_evolved.0 as usize].supercharged = true;
    }
    trigger_on_evolution_hooks(g, pokemon_evolved, player);
    try_evolve(
        g,
        pokemon_evolved,
        player,
        EvolveArgs {
            after_evolve_check: true,
            ..args
        },
    );
}

// port of evolution-hooks.ts:triggerOnEvolutionHooks with the two hooks passives.ts registers
pub fn trigger_on_evolution_hooks(g: &mut Game, pokemon_evolved: Pid, player: Seat) {
    let passive = g.world.pokemons[pokemon_evolved.0 as usize].passive;
    if crate::data::data()
        .passive_effects
        .get(&passive)
        .is_some_and(|effects| effects.iter().any(|e| e.base == "OnEvolutionEffect"))
    {
        crate::game::pokemon::effects::on_evolution(g, player, pokemon_evolved);
    }
    if !matches!(passive, Passive::COSMOG | Passive::COSMOEM) {
        let mut i = 0;
        while i < g.world.players[player].board.slot_count() {
            if let Some((pid, _)) = g.world.players[player].board.slot(i) {
                let p = &mut g.world.pokemons[pid.0 as usize];
                if matches!(p.passive, Passive::COSMOG | Passive::COSMOEM) {
                    p.add_max_hp(10.0);
                    p.stacks += 1.0;
                    try_evolve(g, pid, player, EvolveArgs::of(EvolutionType::STACK));
                }
            }
            i += 1;
        }
    }
}

// port of evolution-manager.ts:getEvolution(pokemon, player, ...args)
pub fn get_evolution(g: &mut Game, pokemon: Pid, player: Seat, args: EvolveArgs) -> Pkm {
    super::handlers::get_evolution(g, pokemon, player, args)
}

// port of evolution-manager.ts:canEvolve(pokemon, player, ...args)
pub fn can_evolve(g: &mut Game, pokemon: Pid, player: Seat, args: EvolveArgs) -> bool {
    use super::handlers as h;
    match get_handler(g, pokemon).unwrap_or(EvolutionRuleType::COUNT) {
        EvolutionRuleType::COUNT => h::count_can_evolve(g, pokemon, player),
        EvolutionRuleType::ITEM => h::item_can_evolve_with_args(g, pokemon, player, args),
        EvolutionRuleType::MONEY => {
            h::money_can_evolve(g, pokemon, player, args.money.unwrap_or(f64::NAN))
        }
        EvolutionRuleType::STACK => h::stack_can_evolve(g, pokemon, player),
        EvolutionRuleType::HATCH => h::hatch_can_evolve(g, pokemon, player),
        EvolutionRuleType::STATE => h::state_can_evolve_with_args(g, pokemon, player, args),
        EvolutionRuleType::PLACEMENT => {
            args.has_board && h::placement_can_evolve(g, pokemon, player)
        }
        EvolutionRuleType::MEGA => h::mega_can_evolve(g, pokemon, player, args),
        EvolutionRuleType::ONE_TIME_EFFECT => false,
    }
}

// port of evolution-manager.ts:canEvolveIfGettingOne(pokemon, player)
pub fn can_evolve_if_getting_one(g: &mut Game, pokemon: Pid, player: Seat) -> bool {
    get_handler(g, pokemon) == Some(EvolutionRuleType::COUNT)
        && super::handlers::count_can_evolve_if_getting_one(g, pokemon, player)
}

// port of evolution-manager.ts:updateHatch(pokemon, player)
pub fn update_hatch(g: &mut Game, pokemon: Pid, player: Seat) {
    if get_handler(g, pokemon) != Some(EvolutionRuleType::HATCH) {
        return;
    }
    g.world.pokemons[pokemon.0 as usize].stacks += 1.0;
    if can_evolve(g, pokemon, player, EvolveArgs::of(EvolutionType::HATCH)) {
        g.world.pokemons[pokemon.0 as usize].action = "Hop".to_owned();
        g.clock.set_timeout(2000.0, move |g| {
            try_evolve(g, pokemon, player, EvolveArgs::of(EvolutionType::HATCH));
        });
    } else if g.world.pokemons[pokemon.0 as usize].name == Pkm::EGG {
        let hatch_time = super::handlers::get_hatch_time(g, pokemon, player);
        let p = &mut g.world.pokemons[pokemon.0 as usize];
        p.action = if p.stacks >= hatch_time {
            "Hop"
        } else if p.stacks >= hatch_time - 1.0 {
            "Emote"
        } else {
            "Idle"
        }
        .to_owned();
    }
}
