//! port of models/colyseus-models/synergies.ts:computeSynergies / addSynergiesGivenByItems
use crate::core::simulation::Simulation;
use crate::data::synergy_thresholds;
use crate::enums::*;
use crate::js::{OrderedMap, OrderedSet};
use crate::models::pokemon::Pid;

// port of synergies.ts:computeSynergies (FAMILY_OUTING rule not supported by the harness)
pub fn compute_synergies(sim: &mut Simulation, board: &[Pid], bonus: &[(Synergy, f64)]) -> OrderedMap<Synergy, f64> {
    compute_synergies_rule(sim, board, bonus, None)
}

// port of synergies.ts:computeSynergies(board, bonusSynergies, specialGameRule)
pub fn compute_synergies_rule(sim: &mut Simulation, board: &[Pid], bonus: &[(Synergy, f64)], rule: Option<SpecialGameRule>) -> OrderedMap<Synergy, f64> {
    let family_outing = rule == Some(SpecialGameRule::FAMILY_OUTING);
    // family key: PkmFamily[name], or `pkm${index}` in FAMILY_OUTING (encoded as a negative index)
    let family_of = |sim: &Simulation, i: usize, pid: Pid| -> (Option<Pkm>, usize) {
        let p = &sim.pokemons[pid.0 as usize];
        if family_outing { (None, i) } else { (Some(pkm_family(p.name).unwrap_or(p.name)), 0) }
    };
    let mut synergies: OrderedMap<Synergy, f64> = OrderedMap::new();
    for s in Synergy::ALL {
        synergies.set(s, bonus.iter().find(|(b, _)| *b == s).map(|(_, v)| *v).unwrap_or(0.0));
    }
    let mut types_per_family: Vec<((Option<Pkm>, usize), OrderedSet<Synergy>)> = vec![];
    for (bi, pid) in board.iter().enumerate() {
        let p = &mut sim.pokemons[pid.0 as usize];
        // reset dynamic synergies
        if p.passive == Passive::PROTEAN2 || p.passive == Passive::PROTEAN3 {
            p.types.clear();
        }
        add_synergies_given_by_items(sim, *pid);
        let p = &sim.pokemons[pid.0 as usize];
        if p.position_y != 0 {
            let family = family_of(sim, bi, *pid);
            let types = p.types.values();
            let entry = match types_per_family.iter_mut().find(|(f, _)| *f == family) {
                Some(e) => e,
                None => {
                    types_per_family.push((family, OrderedSet::new()));
                    types_per_family.last_mut().unwrap()
                }
            };
            for t in types {
                entry.1.add(t);
            }
        }
    }
    for (_, types) in &types_per_family {
        for t in types.values() {
            synergies.set(t, synergies.get(t).unwrap_or(0.0) + 1.0);
        }
    }

    let apply_dragon_double_types = |sim: &Simulation, synergies: &mut OrderedMap<Synergy, f64>| {
        let mut dragon: Vec<((Option<Pkm>, usize), OrderedSet<Synergy>)> = vec![];
        for (bi, pid) in board.iter().enumerate() {
            let p = &sim.pokemons[pid.0 as usize];
            if p.position_y != 0 && p.types.has(Synergy::DRAGON) && p.types.size() > 1 {
                let family = family_of(sim, bi, *pid);
                let second = p.types.values()[1];
                match dragon.iter_mut().find(|(f, _)| *f == family) {
                    Some(e) => e.1.add(second),
                    None => {
                        let mut s = OrderedSet::new();
                        s.add(second);
                        dragon.push((family, s));
                    }
                }
            }
        }
        for (_, types) in &dragon {
            for t in types.values() {
                synergies.set(t, synergies.get(t).unwrap_or(0.0) + 1.0);
            }
        }
    };

    if synergies.get(Synergy::DRAGON).unwrap_or(0.0) >= synergy_thresholds(Synergy::DRAGON)[0] {
        apply_dragon_double_types(sim, &mut synergies);
    }

    // add dynamic synergies (Arceus & Kecleon)
    for pid in board {
        let (y, passive) = (sim.pokemons[pid.0 as usize].position_y, sim.pokemons[pid.0 as usize].passive);
        if y == 0 || !(passive == Passive::PROTEAN2 || passive == Passive::PROTEAN3) {
            continue;
        }
        let nb = if passive == Passive::PROTEAN3 { 3 } else { 2 };
        let mut sorted: Vec<Synergy> = synergies.keys();
        sorted.sort_by(|a, b| synergies.get(*b).unwrap().partial_cmp(&synergies.get(*a).unwrap()).unwrap());
        if sorted.iter().take(nb).any(|s| *s == Synergy::DRAGON) {
            let i = sorted.iter().position(|s| *s == Synergy::DRAGON).unwrap();
            if i > 0 {
                sorted.remove(i);
                sorted.insert(0, Synergy::DRAGON);
            }
        }
        let mut again = false;
        for i in 0..nb {
            let Some(&t) = sorted.get(i) else { continue };
            if !sim.pokemons[pid.0 as usize].types.has(t) && synergies.get(t).unwrap() > 0.0 {
                sim.pokemons[pid.0 as usize].types.add(t);
                synergies.set(t, synergies.get(t).unwrap_or(0.0) + 1.0);
                if t == Synergy::DRAGON {
                    let th = synergy_thresholds(Synergy::DRAGON)[0];
                    if synergies.get(Synergy::DRAGON).unwrap() == th {
                        again = true;
                    } else if synergies.get(Synergy::DRAGON).unwrap() > th {
                        let doubled = sorted[1];
                        synergies.set(doubled, synergies.get(doubled).unwrap_or(0.0) + 1.0);
                    }
                }
            }
        }
        if again {
            apply_dragon_double_types(sim, &mut synergies);
        }
        let pokemon = &mut sim.pokemons[pid.0 as usize];
        if pokemon.name.as_str().starts_with("ARCEUS") {
            let Some(first) = pokemon.types.values().first().copied() else { continue };
            let form = match first {
                Synergy::BUG => Pkm::ARCEUS_BUG,
                Synergy::DARK => Pkm::ARCEUS_DARK,
                Synergy::DRAGON | Synergy::FOSSIL => Pkm::ARCEUS_DRAGON,
                Synergy::ELECTRIC => Pkm::ARCEUS_ELECTRIC,
                Synergy::FIGHTING | Synergy::WILD => Pkm::ARCEUS_FIGHTING,
                Synergy::FIRE | Synergy::GOURMET => Pkm::ARCEUS_FIRE,
                Synergy::FLYING => Pkm::ARCEUS_FLYING,
                Synergy::GHOST => Pkm::ARCEUS_GHOST,
                Synergy::GRASS | Synergy::FLORA => Pkm::ARCEUS_GRASS,
                Synergy::GROUND | Synergy::FIELD => Pkm::ARCEUS_GROUND,
                Synergy::ICE => Pkm::ARCEUS_ICE,
                Synergy::POISON | Synergy::MONSTER => Pkm::ARCEUS_POISON,
                Synergy::PSYCHIC | Synergy::SOUND => Pkm::ARCEUS_PSYCHIC,
                Synergy::ROCK => Pkm::ARCEUS_ROCK,
                Synergy::STEEL | Synergy::ARTIFICIAL => Pkm::ARCEUS_STEEL,
                Synergy::WATER | Synergy::AQUATIC => Pkm::ARCEUS_WATER,
                Synergy::FAIRY | Synergy::AMORPHOUS => Pkm::ARCEUS_FAIRY,
                _ => continue,
            };
            if let Some(index) = pkm_index(form) {
                pokemon.index = index;
            }
        }
    }
    synergies
}

// port of synergies.ts:addSynergiesGivenByItems
pub fn add_synergies_given_by_items(sim: &mut Simulation, pid: Pid) {
    for item in sim.pokemons[pid.0 as usize].items.values() {
        if let Some(s) = synergy_given_by_item(item) {
            let p = &mut sim.pokemons[pid.0 as usize];
            if s == Synergy::DRAGON {
                let mut t = OrderedSet::new();
                t.add(s);
                for x in p.types.values() {
                    t.add(x);
                }
                p.types = t;
            } else {
                p.types.add(s);
            }
        }
    }
}
