//! port of models/pokemon-factory.ts
use crate::core::simulation::Simulation;
use crate::data::data;
use crate::enums::*;
use crate::js::OrderedSet;
use crate::models::pokemon::{Pid, Pokemon};

// port of pokemon-factory.ts:createPokemonFromName (+ Pokemon constructor/postConstructor).
// Allocates the model id from the shared uuid counter, like `crypto.randomUUID()` upstream.
pub fn create_pokemon_from_name(sim: &mut Simulation, name: Pkm) -> Pid {
    create_pokemon_from_name_custom(sim, name, false, "Normal")
}

// port of pokemon-factory.ts:createPokemonFromName(name, { shiny, emotion })
pub fn create_pokemon_from_name_custom(sim: &mut Simulation, name: Pkm, shiny: bool, emotion: &str) -> Pid {
    let id = sim.next_uuid();
    let u = data().units.get(&name).or_else(|| data().units.get(&Pkm::DEFAULT)).expect("unit data");
    let p = Pokemon {
        original_map: if name == Pkm::STANTLER { "town".into() } else { String::new() },
        id,
        name: u.name,
        types: u.types.iter().copied().collect::<OrderedSet<Synergy>>(),
        rarity: u.rarity,
        index: u.index,
        evolution: u.evolution,
        position_x: -1,
        position_y: -1,
        speed: u.speed,
        def: u.def,
        spe_def: u.spe_def,
        atk: u.atk,
        hp: u.hp,
        max_hp: u.max_hp,
        shield: 0.0,
        crit_chance: u.crit_chance,
        crit_power: u.crit_power,
        range: u.range,
        stars: u.stars,
        pp: 0.0,
        max_pp: u.max_pp,
        ap: u.ap,
        luck: u.luck,
        skill: u.skill,
        tm: Ability::DEFAULT,
        passive: u.passive,
        items: OrderedSet::new(),
        dishes: OrderedSet::new(),
        shiny,
        emotion: emotion.to_string(),
        action: "Idle".to_string(),
        stacks: u.stacks,
        stacks_required: u.stacks_required,
        supercharged: false,
        dodge: u.dodge,
        death_count: 0.0,
        kill_count: 0.0,
        evolutions: u.evolutions.clone(),
        evolution_rule: u.evolution_rule.clone(),
        additional: u.additional,
        regional: u.regional,
        can_hold_items: u.can_hold_items,
        base_skill: u.skill,
        base_max_pp: u.max_pp,
    };
    let mut p = p;
    // subclass field initializers / constructor bodies (scanned in pokemon.ts)
    match p.name {
        // Ogerpon mask classes declare `shiny = false`, overriding the constructor argument
        Pkm::OGERPON_TEAL_MASK | Pkm::OGERPON_WELLSPRING_MASK | Pkm::OGERPON_HEARTHFLAME_MASK | Pkm::OGERPON_CORNERSTONE_MASK => p.shiny = false,
        // Passimian's constructor adds a Ball
        Pkm::PASSIMIAN => p.items.add(Item::BALL),
        _ => {}
    }
    sim.pokemons.push(p);
    Pid((sim.pokemons.len() - 1) as u32)
}
