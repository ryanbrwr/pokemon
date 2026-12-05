//! port of models/colyseus-models/pokemon.ts — the board model (`Pokemon`) and the per-class
//! hooks fights call (`beforeSimulationStart`, `onSpawn`). Board Pokemon live in `sim.pokemons`.

use crate::core::pokemon_entity::{Eid, Team};
use crate::core::simulation::Simulation;
use crate::enums::*;
use crate::js::{at_least, clamp, OrderedSet};

/// Handle to a board [`Pokemon`] in `sim.pokemons`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Pid(pub u32);

#[derive(Clone, Debug)]
pub struct Pokemon {
    /// Stantler.originalMap, assigned again by its onAcquired hook.
    pub original_map: String,
    pub id: String,
    pub name: Pkm,
    pub types: OrderedSet<Synergy>,
    pub rarity: Rarity,
    pub index: &'static str,
    pub evolution: Pkm,
    pub position_x: i32,
    pub position_y: i32,
    pub speed: f64,
    pub def: f64,
    pub spe_def: f64,
    pub atk: f64,
    pub hp: f64,
    pub max_hp: f64,
    pub shield: f64,
    pub crit_chance: f64,
    pub crit_power: f64,
    pub range: f64,
    pub stars: f64,
    pub pp: f64,
    pub max_pp: f64,
    pub ap: f64,
    pub luck: f64,
    pub skill: Ability,
    pub tm: Ability,
    pub passive: Passive,
    pub items: OrderedSet<Item>,
    pub dishes: OrderedSet<Item>,
    pub shiny: bool,
    pub emotion: String,
    pub action: String,
    pub stacks: f64,
    pub stacks_required: f64,
    pub supercharged: bool,
    pub dodge: f64,
    pub death_count: f64,
    pub kill_count: f64,
    pub evolutions: Vec<Pkm>,
    /// `evolutionRule.type` ("count", "stack", "money", ...)
    pub evolution_rule: String,
    pub additional: bool,
    pub regional: bool,
    pub can_hold_items: bool,
    pub base_skill: Ability,
    pub base_max_pp: f64,
}

impl Pokemon {
    // port of pokemon.ts:hasEvolution
    pub fn has_evolution(&self) -> bool {
        self.evolution != Pkm::DEFAULT || !self.evolutions.is_empty()
    }
    // port of pokemon.ts:addPP
    pub fn add_pp(&mut self, value: f64) {
        self.pp = clamp(self.pp + value, 0.0, self.max_pp * 2.0 - 1.0);
    }
    // port of pokemon.ts:addMaxHP
    pub fn add_max_hp(&mut self, amount: f64) {
        self.hp = at_least(1.0, self.hp + amount);
        self.max_hp = self.hp;
    }
    // port of pokemon.ts:addAttack
    pub fn add_attack(&mut self, value: f64) {
        self.atk = at_least(1.0, self.atk + value);
    }
    // port of pokemon.ts:addDefense
    pub fn add_defense(&mut self, value: f64) {
        self.def = at_least(0.0, self.def + value);
    }
    // port of pokemon.ts:addSpecialDefense
    pub fn add_special_defense(&mut self, value: f64) {
        self.spe_def = at_least(0.0, self.spe_def + value);
    }
    // port of pokemon.ts:addAbilityPower
    pub fn add_ability_power(&mut self, value: f64) {
        self.ap = at_least(-100.0, self.ap + value);
    }
    // port of pokemon.ts:addSpeed
    pub fn add_speed(&mut self, value: f64) {
        self.speed = clamp(self.speed + value, 0.0, 300.0);
    }
}

// port of pokemon.ts:<Class>.beforeSimulationStart (dispatch by unit name)
pub fn before_simulation_start(sim: &mut Simulation, pid: Pid, player: usize, team: Team) {
    let name = sim.pokemons[pid.0 as usize].name;
    let opponent = if team == Team::BLUE_TEAM { Team::RED_TEAM } else { Team::BLUE_TEAM };
    match name {
        Pkm::CASTFORM | Pkm::CASTFORM_HAIL | Pkm::CASTFORM_RAIN | Pkm::CASTFORM_SUN => {
            if !sim.is_ghost_battle {
                // updateCastform
                let form = match sim.weather {
                    Weather::SNOW => Pkm::CASTFORM_HAIL,
                    Weather::RAIN => Pkm::CASTFORM_RAIN,
                    Weather::DROUGHT | Weather::ZENITH => Pkm::CASTFORM_SUN,
                    _ => Pkm::CASTFORM,
                };
                if name != form {
                    crate::models::player::transform_pokemon(sim, player, pid, form);
                }
            }
        }
        Pkm::LYCANROC_DAY | Pkm::LYCANROC_DUSK | Pkm::LYCANROC_NIGHT => {
            let form = match sim.weather {
                Weather::NIGHT | Weather::BLOODMOON => Some(Pkm::LYCANROC_NIGHT),
                Weather::ZENITH => Some(Pkm::LYCANROC_DAY),
                Weather::DROUGHT => Some(Pkm::LYCANROC_DUSK),
                _ => None,
            };
            if let Some(f) = form {
                if f != name {
                    crate::models::player::transform_pokemon(sim, player, pid, f);
                }
            }
        }
        Pkm::URSALUNA => {
            if sim.weather == Weather::BLOODMOON {
                crate::models::player::transform_pokemon(sim, player, pid, Pkm::URSALUNA_BLOODMOON);
            }
        }
        Pkm::URSALUNA_BLOODMOON => {
            if sim.weather != Weather::BLOODMOON {
                crate::models::player::transform_pokemon(sim, player, pid, Pkm::URSALUNA);
            }
        }
        Pkm::JIRACHI => sim.team_effects_mut(team).add(EffectEnum::GOOD_LUCK),
        Pkm::VICTINI => sim.team_effects_mut(opponent).add(EffectEnum::VICTINI_PASSIVE),
        Pkm::MUDKIP | Pkm::MARSHTOMP | Pkm::SWAMPERT => sim.team_effects_mut(opponent).add(EffectEnum::WATER_SPRING),
        _ => {}
    }
}

// port of pokemon.ts:<Class>.onSpawn (only SMEARGLE overrides it)
pub fn on_spawn(sim: &mut Simulation, pid: Pid, entity: Eid, _is_spawn: bool) {
    if sim.pokemons[pid.0 as usize].name != Pkm::SMEARGLE {
        return;
    }
    let Some(player) = entity.player(sim) else { return };
    let (x, y) = (sim.pokemons[pid.0 as usize].position_x - 1, sim.pokemons[pid.0 as usize].position_y);
    let Some(ally) = crate::models::player::get_pokemon_at(sim, player, x, y) else { return };
    let a = &sim.pokemons[ally.0 as usize];
    if sim[entity].skill == Ability::SKETCH && !crate::data::data().inimitable_abilities.contains(&a.skill) {
        let (max_pp, skill, stars) = (a.max_pp, a.skill, a.stars);
        sim[entity].max_pp = max_pp;
        sim[entity].skill = skill;
        sim[entity].stars = stars;
    }
}
