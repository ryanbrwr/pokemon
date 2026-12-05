//! port of core/abilities/order-up.ts
use crate::abilities::ability_strategy::{default_process, AbilityStrategy};
use crate::abilities::registry::AbilityRegistry;
use crate::core::pokemon_entity::Eid;
use crate::core::simulation::Simulation;
#[allow(unused_imports)]
use crate::core::simulation_command::SimulationCommand;
#[allow(unused_imports)]
use crate::enums::*;
#[allow(unused_imports)]
use crate::js::{self, by_stars};
#[allow(unused_imports)]
use crate::models::status;

pub struct OrderUpStrategy;

impl AbilityStrategy for OrderUpStrategy {

    // port of order-up.ts:OrderUpStrategy.process
    fn process(&self, sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, crit: bool, _prevent: bool) {
        default_process(sim, pokemon, target, crit, false);
        let Some(target) = target else { return };
        let damage = by_stars(&[30.0, 60.0, 100.0, 200.0], sim[pokemon].stars, 200.0);
        target.handle_special_damage(sim, damage, AttackType::SPECIAL, Some(pokemon), crit, true);

        let team = sim[pokemon].team;
        let mut pokemons_eating: crate::js::OrderedSet<Eid> =
            sim.board.cells.iter().flatten().copied().filter(|e| sim[*e].team == team && sim[*e].effects.has(EffectEnum::RICE)).collect();
        pokemons_eating.add(pokemon);

        if sim[pokemon].items.has(Item::TATSUGIRI_CURLY) {
            for p in pokemons_eating.values() {
                p.add_max_hp(sim, 50.0, p, 0.0, false, false);
                p.add_attack(sim, 8.0, p, 0.0, false, false);
            }
        } else if sim[pokemon].items.has(Item::TATSUGIRI_DROOPY) {
            for p in pokemons_eating.values() {
                p.add_max_hp(sim, 50.0, p, 0.0, false, false);
                p.add_defense(sim, 8.0, p, 0.0, false, false);
            }
        } else if sim[pokemon].items.has(Item::TATSUGIRI_STRETCHY) {
            for p in pokemons_eating.values() {
                p.add_max_hp(sim, 50.0, p, 0.0, false, false);
                p.add_speed(sim, 25.0, p, 0.0, false, false);
            }
        } else if let Some(p) = pokemon.player(sim) {
            let tatsugiri_on_board = sim.players[p].board.keys().into_iter().map(|pid| sim[pid].name).find(|n| get_base_alt_form(*n) == Pkm::TATSUGIRI_CURLY);
            if tatsugiri_on_board.is_none() {
                // room.spawnOnBench(player, form, "fishing") (a no-op in the combat oracle's room)
                let forms = [Pkm::TATSUGIRI_CURLY, Pkm::TATSUGIRI_DROOPY, Pkm::TATSUGIRI_STRETCHY];
                let form = forms[(sim.stage_level % 3.0) as usize];
                crate::core::room_hooks::with_hooks(sim, (), |h, sim| h.spawn_on_bench(sim, p, Some(form), crate::core::room_hooks::SpawnAnim::Fishing));
            }
        }
    }
}

// port of config/game/pokemons.ts:getBaseAltForm
fn get_base_alt_form(pkm: Pkm) -> Pkm {
    let by_pkm = &crate::data::data().config["pokemons"]["PkmAltFormsByPkm"];
    let Some(m) = by_pkm.as_object() else { return pkm };
    if m.contains_key(pkm.as_str()) {
        return pkm;
    }
    for (base, forms) in m {
        if forms.as_array().map(|a| a.iter().any(|f| f.as_str() == Some(pkm.as_str()))).unwrap_or(false) {
            return Pkm::parse(base).unwrap_or(pkm);
        }
    }
    pkm
}

pub fn register(r: &mut AbilityRegistry) {
    r.add(Ability::ORDER_UP, OrderUpStrategy);
}
