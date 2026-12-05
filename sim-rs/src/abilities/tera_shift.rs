//! port of core/abilities/tera-shift.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
use crate::enums::{pkm_index, Ability, Passive, Pkm};
use crate::models::player;

pub struct TeraShiftStrategy;

impl AbilityStrategy for TeraShiftStrategy {
    fn requires_target(&self) -> bool {
        false
    }
    // port of tera-shift.ts:TeraShiftStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, prevent: bool) {
        default_process(sim, pokemon, target, crit, prevent);
        sim[pokemon].index = pkm_index(Pkm::TERAPAGOS_TERASTAL).unwrap_or("");
        sim[pokemon].name = Pkm::TERAPAGOS_TERASTAL;
        sim[pokemon].stars += 1.0;
        pokemon.add_attack(sim, 10.0, pokemon, 0.0, false, false);
        pokemon.add_max_hp(sim, 100.0, pokemon, 0.0, false, false);
        sim[pokemon].skill = Ability::TERA_STARSTORM;
        pokemon.to_moving_state(sim);

        if let Some(p) = pokemon.player(sim) {
            if !pokemon.is_ghost_opponent(sim) {
                let r = sim[pokemon].ref_to_board_pokemon;
                // EvolutionManager.evolve(refToBoardPokemon, player, { type: ONE_TIME_EFFECT }) runs the handler
                // of the board pokemon's own evolutionRule. Terapagos has a "state" rule:
                // StateEvolutionHandler.evolve = player.transformPokemon(pokemon, pokemon.evolution)
                if sim.pokemons[r.0 as usize].evolution_rule != "state" {
                    let rule = sim.pokemons[r.0 as usize].evolution_rule.clone();
                    sim.unsupported(&format!("ability:TERA_SHIFT:evolve:{rule}"));
                    return;
                }
                let evolution = sim.pokemons[r.0 as usize].evolution;
                let supercharged = sim.pokemons[r.0 as usize].supercharged;
                let evolved = player::transform_pokemon(sim, p, r, evolution);
                // afterEvolve
                player::update_synergies(sim, p);
                if supercharged {
                    sim.pokemons[evolved.0 as usize].supercharged = true;
                }
                // triggerOnEvolutionHooks: OnEvolutionEffect of the evolved passive, and the COSMOG/COSMOEM stack hook
                let cosmog_on_board = sim.players[p]
                    .board
                    .keys()
                    .into_iter()
                    .any(|pid| matches!(sim.pokemons[pid.0 as usize].passive, Passive::COSMOG | Passive::COSMOEM));
                if cosmog_on_board {
                    sim.unsupported("ability:TERA_SHIFT:onEvolutionHooks");
                }
                // tryEvolve(..., afterEvolveCheck: true): ONE_TIME_EFFECT never evolves on afterEvolveCheck
                let s = Pkm::TERAPAGOS_TERASTAL.as_str().to_string();
                if !sim.players[p].pokemons_played.contains(&s) {
                    sim.players[p].pokemons_played.push(s);
                }
            }
        }
    }
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::TERA_SHIFT, TeraShiftStrategy);
}
