//! port of core/effects/passives.ts:PassiveEffects[Passive.KUBFU] (KubfuOnKillEffect)
use crate::core::simulation::Simulation;
use crate::effects::passives::PassiveRegistry;
use crate::effects::{EffectDecl, OnKillEffect, Origin};
use crate::enums::*;
use crate::js;

pub fn register(r: &mut PassiveRegistry) {
    r.add(Passive::KUBFU, decls);
}

fn decls(sim: &mut Simulation) -> Vec<EffectDecl> {
    vec![EffectDecl::Instance(sim.singleton("passive:KUBFU/0", || {
        OnKillEffect::new(Some(Origin::Passive(Passive::KUBFU)), |sim, args| {
            let pokemon = args.attacker;
            const SPEED_BUFF_PER_KILL: f64 = 3.0;
            const AP_BUFF_PER_KILL: f64 = 5.0;
            const MAX_BUFFS: f64 = 10.0;
            let base_speed = 50.0;
            let r = sim[pokemon].ref_to_board_pokemon;
            let mut nb_buffs_speed = js::floor((sim[r].speed - base_speed) / SPEED_BUFF_PER_KILL);
            let mut nb_buffs_ap = js::floor(sim[r].ap / AP_BUFF_PER_KILL);
            if args.attack_type == AttackType::PHYSICAL {
                if nb_buffs_speed < MAX_BUFFS {
                    pokemon.add_speed(sim, SPEED_BUFF_PER_KILL, pokemon, 0.0, false, true);
                    nb_buffs_speed += 1.0;
                }
                if nb_buffs_speed >= MAX_BUFFS && sim[pokemon].name == Pkm::KUBFU {
                    if let Some(p) = pokemon.player(sim) {
                        if !sim.players[p].items.contains(&Item::SCROLL_OF_WATERS) {
                            sim.players[p].items.push(Item::SCROLL_OF_WATERS);
                        }
                    }
                }
            } else {
                if nb_buffs_ap < MAX_BUFFS {
                    pokemon.add_ability_power(sim, AP_BUFF_PER_KILL, pokemon, 0.0, false, true);
                    nb_buffs_ap += 1.0;
                }
                if nb_buffs_ap >= MAX_BUFFS && sim[pokemon].name == Pkm::KUBFU {
                    if let Some(p) = pokemon.player(sim) {
                        if !sim.players[p].items.contains(&Item::SCROLL_OF_DARKNESS) {
                            sim.players[p].items.push(Item::SCROLL_OF_DARKNESS);
                        }
                    }
                }
            }
            let r = sim[pokemon].ref_to_board_pokemon;
            sim[r].stacks = js::at_most(MAX_BUFFS, js::max(nb_buffs_ap, nb_buffs_speed));
            sim[pokemon].stacks = sim[r].stacks; // update entity tooltip in real time
        })
    }))]
}
