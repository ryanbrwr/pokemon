//! port of core/pokemon-state.ts (the shared base of MovingState/AttackingState/IdleState).
//! None of these methods depend on the concrete state, so they are free functions.

use crate::core::board::{self, Cell};
use crate::core::pokemon_entity::{Eid, StateKind, Team};
use crate::core::simulation::Simulation;
use crate::effects::{self, HookKind};
use crate::enums::*;
use crate::data::{effect_cfg, status_cfg, synergy_cfg, weather_cfg};
use crate::js::{self, at_least, at_most};
use crate::models::status;
use crate::utils::distance::{distance_c, distance_m};
use crate::utils::random::pick_random_in;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DamageResult {
    pub death: bool,
    pub taken_damage: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HealResult {
    pub heal_received: f64,
    pub overheal: f64,
}

// port of pokemon-state.ts:attack
pub fn attack(sim: &mut Simulation, pokemon: Eid, target: Option<Eid>, is_triple_attack: bool) {
    let Some(target) = target else { return };
    if !(sim[target].hp > 0.0) {
        return;
    }
    let mut damage = sim[pokemon].atk;
    let mut physical_damage = 0.0;
    let mut special_damage = 0.0;
    let mut true_damage = 0.0;
    let mut total_taken_damage = 0.0;
    let mut attack_type = if sim[pokemon].effects.has(EffectEnum::SPECIAL_ATTACKS) { AttackType::SPECIAL } else { AttackType::PHYSICAL };

    let mut crit_chance = sim[pokemon].crit_chance / 100.0;
    if pokemon.player_has_item(sim, Item::LONG_WAND) && pokemon.has_synergy(sim, Synergy::FAIRY) && sim[pokemon].range > 1.0 {
        let distance = distance_m(sim[pokemon].position_x, sim[pokemon].position_y, sim[target].position_x, sim[target].position_y);
        crit_chance += 0.01 * distance as f64;
    }
    if sim[target].effects.has(EffectEnum::IMMUNITY_CRIT_ATTACKS) {
        crit_chance = 0.0;
    }
    let crit = sim.chance(crit_chance, Some(pokemon));
    let mut crit_reduction_factor = 1.0;
    let nb_black_augurite = target.player_item_count(sim, Item::BLACK_AUGURITE);

    if crit {
        let has_crit_negation = sim[target].items.has(Item::ROCKY_HELMET);
        if has_crit_negation {
            crit_reduction_factor = 0.0;
        } else if sim[target].effects.has(EffectEnum::BATTLE_ARMOR) {
            crit_reduction_factor -= effect_cfg("BATTLE_ARMOR", "critDamageReductionPercent") / 100.0;
        } else if sim[target].effects.has(EffectEnum::MOUTAIN_RESISTANCE) {
            crit_reduction_factor -= effect_cfg("MOUTAIN_RESISTANCE", "critDamageReductionPercent") / 100.0;
        } else if sim[target].effects.has(EffectEnum::DIAMOND_STORM) {
            crit_reduction_factor -= effect_cfg("DIAMOND_STORM", "critDamageReductionPercent") / 100.0;
        }
        crit_reduction_factor -= 0.1 * nb_black_augurite;
        crit_reduction_factor = at_least(0.0, crit_reduction_factor);
        if !has_crit_negation {
            sim[target].count.crit += 1.0;
        }
    }

    if sim[target].effects.has(EffectEnum::WONDER_ROOM) {
        attack_type = AttackType::SPECIAL;
    }
    if attack_type == AttackType::SPECIAL {
        damage = js::ceil(damage * (1.0 + sim[pokemon].ap / 100.0));
    }

    let mut is_attack_successful = true;
    let mut has_attack_killed = false;
    let mut dodge_chance = sim[target].dodge;
    if sim[pokemon].status.blinded {
        dodge_chance += status_cfg("BLINDED", "accuracyReductionPercent") / 100.0;
    }

    if (sim[target].status.flyaway_dodge || sim.chance_cap(dodge_chance, Some(target), 0.9))
        && !sim[pokemon].items.has(Item::XRAY_VISION)
        && !sim[pokemon].effects.has(EffectEnum::LOCK_ON)
        && !sim[target].status.paralysis
        && !sim[target].status.sleep
        && !sim[target].status.freeze
        && !sim[target].status.locked
    {
        is_attack_successful = false;
        damage = 0.0;
        sim[target].count.dodge_count += 1.0;
    }

    if sim[target].status.protect || sim[target].status.skydiving {
        is_attack_successful = false;
        damage = 0.0;
    }

    if is_attack_successful && pokemon.has_synergy(sim, Synergy::FAIRY) {
        let r = effects::synergies::apply_wand_effects(sim, pokemon, target, crit);
        total_taken_damage += r.taken_damage;
        if r.death {
            has_attack_killed = true;
        }
    }

    let stars = sim[pokemon].stars;
    let ap = sim[pokemon].ap;
    if sim[pokemon].effects.has(EffectEnum::CHARGE) {
        let tier_factor = js::by_stars(&[1.0, 1.0, 1.0, 2.0, 3.0], stars, 3.0);
        let charge_damage = damage * tier_factor * sim[pokemon].count.ult * (1.0 + ap / 100.0);
        special_damage += js::ceil(charge_damage);
    }
    if sim[pokemon].passive == Passive::SPOT_PANDA && sim[target].status.confusion {
        special_damage += 1.0 * damage * (1.0 + ap / 100.0);
    }

    let mut true_damage_part = 0.0;
    let mut additional_true_damage = 0.0;
    {
        let e = &sim[pokemon].effects;
        if e.has(EffectEnum::STEEL_SURGE) {
            true_damage_part += effect_cfg("STEEL_SURGE", "trueDamagePercent") / 100.0;
        } else if e.has(EffectEnum::STEEL_SPIKE) {
            true_damage_part += effect_cfg("STEEL_SPIKE", "trueDamagePercent") / 100.0;
        } else if e.has(EffectEnum::CORKSCREW_CRASH) {
            true_damage_part += effect_cfg("CORKSCREW_CRASH", "trueDamagePercent") / 100.0;
        } else if e.has(EffectEnum::MAX_MELTDOWN) {
            true_damage_part += effect_cfg("MAX_MELTDOWN", "trueDamagePercent") / 100.0;
        }
    }
    if sim[pokemon].items.has(Item::RED_ORB) {
        true_damage_part += 0.25;
    }
    if sim[pokemon].effects.has(EffectEnum::STEELY_SPIRIT_BONUS) {
        true_damage_part += 0.1;
    }
    if sim[pokemon].effects.has(EffectEnum::LOCK_ON) {
        additional_true_damage += sim[pokemon].atk * js::by_stars(&[2.0, 2.0, 2.0, 5.0], stars, 5.0) * (1.0 + ap / 100.0);
        sim[pokemon].effects.delete(EffectEnum::LOCK_ON);
    }
    if sim[pokemon].effects.has(EffectEnum::RAINBOW_BEAN_STEEL) {
        true_damage_part += 0.1;
    }

    let crit_power = sim[pokemon].crit_power;
    if true_damage_part > 0.0 {
        // Apply true damage part
        true_damage = damage * true_damage_part * if crit { crit_power } else { 1.0 };
        damage = at_least(0.0, damage * (1.0 - true_damage_part));
    }
    true_damage += additional_true_damage * if crit { crit_power } else { 1.0 };

    if crit {
        // apply crit reduction AFTER true damage has been applied
        damage *= 1.0 + (crit_power - 1.0) * crit_reduction_factor;
    }
    if attack_type == AttackType::SPECIAL {
        special_damage += damage;
    } else {
        physical_damage = damage;
    }
    if sim[pokemon].effects.has(EffectEnum::STONE_EDGE) {
        let stone_edge_mult = js::by_stars(&[1.0, 1.0, 2.0, 4.0], stars, 4.0);
        physical_damage += sim[pokemon].def * (stone_edge_mult + ap / 100.0);
    }
    // Punching Glove is ON_HIT, so it needs the attack to land
    if is_attack_successful && sim[pokemon].items.has(Item::PUNCHING_GLOVE) {
        physical_damage += 0.08 * sim[target].max_hp;
    }

    // rounding damage after all computations done
    physical_damage = js::round(physical_damage);
    special_damage = js::round(special_damage);
    true_damage = js::round(true_damage);
    let total_damage = physical_damage + special_damage + true_damage;

    if is_attack_successful && sim[pokemon].items.has(Item::RAZOR_FANG) {
        status::trigger_armor_reduction(sim, target, 2000.0);
    }
    if physical_damage > 0.0 {
        let r = target.handle_damage(sim, physical_damage, AttackType::PHYSICAL, Some(pokemon), true, false);
        total_taken_damage += r.taken_damage;
        if r.death {
            has_attack_killed = true;
        }
    }
    if special_damage > 0.0 {
        let r = target.handle_special_damage(sim, special_damage, AttackType::SPECIAL, Some(pokemon), false, false);
        total_taken_damage += r.taken_damage;
        if r.death {
            has_attack_killed = true;
        }
    }
    if true_damage > 0.0 {
        let r = target.handle_damage(sim, true_damage, AttackType::TRUE, Some(pokemon), true, false);
        total_taken_damage += r.taken_damage;
        if r.death {
            has_attack_killed = true;
        }
    }

    pokemon.on_attack(
        sim,
        &effects::OnAttackArgs {
            pokemon,
            target: Some(target),
            physical_damage,
            special_damage,
            true_damage,
            total_damage,
            total_taken_damage,
            crit,
            is_attack_successful,
            is_triple_attack,
            has_attack_killed,
        },
    );
    if is_attack_successful {
        pokemon.on_hit(sim, target, total_taken_damage, physical_damage, special_damage, true_damage);
    }
}

// port of pokemon-state.ts:handleHeal
pub fn handle_heal(sim: &mut Simulation, pokemon: Eid, heal: f64, origin: effects::HealOrigin, ap_boost: f64, crit: bool) -> HealResult {
    let mut heal = heal;
    if sim[pokemon].status.wound {
        if sim.weather == Weather::BLOODMOON && pokemon.player_has_item(sim, Item::BLOOD_STONE) {
            let nb = pokemon.player_item_count(sim, Item::BLOOD_STONE);
            if nb > 0.0 {
                pokemon.add_shield(sim, js::round(0.3 * nb * heal), pokemon, ap_boost, crit);
            }
        }
        return HealResult::default();
    }
    if sim[pokemon].hp > 0.0 && !sim[pokemon].status.protect {
        let caster = origin.caster();
        if let (true, Some(c)) = (ap_boost > 0.0, caster) {
            heal *= 1.0 + (ap_boost * sim[c].ap) / 100.0;
        }
        if let (true, Some(c)) = (crit, caster) {
            heal *= sim[c].crit_power;
        }
        if sim[pokemon].effects.has(EffectEnum::BUFF_HEAL_RECEIVED) {
            heal *= 1.3;
        }
        if sim[pokemon].status.burn {
            heal *= 1.0 - status_cfg("BURN", "reductionPercent") / 100.0;
        }
        if sim[pokemon].status.enraged {
            heal *= 1.0 - status_cfg("RAGE", "reductionPercent") / 100.0;
        }
        if sim.weather == Weather::ZENITH {
            heal *= 1.0 + weather_cfg("ZENITH", "healingBonusPercent") / 100.0;
        }
        heal = js::round(heal);
        let missing_hp = sim[pokemon].max_hp - sim[pokemon].hp;
        let heal_received = at_most(missing_hp, heal);
        let overheal = at_least(0.0, heal - missing_hp);
        sim[pokemon].hp += heal_received;
        if heal_received > 0.0 {
            // broadcastToSpectators(POKEMON_HEAL) dropped (visual); environmental dps meter dropped
            if let Some(c) = caster {
                sim[c].heal_done += heal_received;
            }
        }
        if overheal > 0.0 && pokemon.has_synergy_effect(sim, Synergy::GRASS) {
            let overheal_factor = synergy_cfg("GRASS", "overhealConversionPercent") / 100.0;
            pokemon.add_max_hp(sim, overheal_factor * overheal, pokemon, 0.0, false, false);
        }
        if heal_received > 0.0 {
            let args = effects::OnHealReceivedArgs { pokemon, heal_received, origin };
            for effect in pokemon.get_effects(sim, HookKind::OnHealReceived) {
                effect.on_heal_received(sim, &args);
            }
        }
        return HealResult { heal_received, overheal };
    }
    HealResult::default()
}

// port of pokemon-state.ts:addShield
pub fn add_shield(sim: &mut Simulation, pokemon: Eid, shield: f64, caster: Eid, ap_boost: f64, crit: bool) {
    if !(sim[pokemon].hp > 0.0) {
        return;
    }
    let mut shield = shield;
    if ap_boost > 0.0 {
        shield *= 1.0 + (sim[caster].ap * ap_boost) / 100.0;
    }
    if crit {
        shield *= sim[caster].crit_power;
    }
    let shield_factor = 1.0 - status_cfg("RAGE", "reductionPercent") / 100.0;
    if sim[pokemon].status.enraged && shield > 0.0 {
        shield *= shield_factor;
    }
    shield = js::round(shield);
    let p = &mut sim[pokemon];
    p.shield = at_least(0.0, p.shield + shield);
    if shield > 0.0 {
        sim[caster].shield_done += shield;
    } else if shield < 0.0 && sim[pokemon].shield <= 0.0 {
        let args = effects::OnShieldDepletedArgs { pokemon, attacker: Some(caster), damage: -shield };
        for effect in pokemon.get_effects(sim, HookKind::OnShieldDepleted) {
            effect.on_shield_depleted(sim, &args);
        }
    }
    if shield > 0.0 {
        let args = effects::OnShieldGainedArgs { pokemon, shield_amount_gained: shield };
        for effect in pokemon.get_effects(sim, HookKind::OnShieldGained) {
            effect.on_shield_gained(sim, &args);
        }
    }
}

// port of pokemon-state.ts:handleDamage
pub fn handle_damage(
    sim: &mut Simulation,
    pokemon: Eid,
    incoming_damage: f64,
    attack_type: AttackType,
    attacker: Option<Eid>,
    should_target_gain_mana: bool,
    is_retaliation: bool,
) -> DamageResult {
    handle_damage_effect(sim, pokemon, incoming_damage, attack_type, attacker, None, should_target_gain_mana, is_retaliation)
}

// port of pokemon-state.ts:handleDamage with its `effect` argument (environmental damage source)
#[allow(clippy::too_many_arguments)]
pub fn handle_damage_effect(
    sim: &mut Simulation,
    pokemon: Eid,
    incoming_damage: f64,
    attack_type: AttackType,
    attacker: Option<Eid>,
    effect: Option<EffectEnum>,
    should_target_gain_mana: bool,
    is_retaliation: bool,
) -> DamageResult {
    let mut death = false;
    let mut taken_damage = 0.0;
    let mut damage = incoming_damage;

    if damage.is_nan() {
        return DamageResult::default();
    }
    if sim[pokemon].hp <= 0.0 || sim[pokemon].status.resurrecting {
        sim[pokemon].status.possessed_cooldown = 0.0;
        return DamageResult::default();
    }
    if let Some(a) = attacker {
        if sim[a].status.enraged {
            damage *= status_cfg("RAGE", "damageMultiplier");
        }
    }
    if let Some(a) = attacker {
        if sim[a].effects.has(EffectEnum::DOUBLE_DAMAGE) {
            damage *= 2.0;
        }
    }

    if sim[pokemon].status.protect || sim[pokemon].status.skydiving {
        death = false;
        taken_damage = 0.0;
    } else {
        if let Some(a) = attacker {
            let s = &sim[a].status;
            let (ef, pf, gf, ff) = (s.electric_field, s.psychic_field, s.grass_field, s.fairy_field);
            if ef {
                damage *= 1.0 + status_cfg("ELECTRIC_FIELD", "damageBonusPercent") / 100.0;
            }
            if pf {
                damage *= 1.0 + status_cfg("PSYCHIC_FIELD", "damageBonusPercent") / 100.0;
            }
            if gf {
                damage *= 1.0 + status_cfg("GRASS_FIELD", "damageBonusPercent") / 100.0;
            }
            if ff {
                damage *= 1.0 + status_cfg("FAIRY_FIELD", "damageBonusPercent") / 100.0;
            }
            if sim[a].passive == Passive::HISUIAN_TYPHLOSION && (sim[pokemon].status.burn || sim[pokemon].status.silence) {
                damage *= 1.2;
            }
        }
        if sim.weather == Weather::MISTY && attack_type == AttackType::SPECIAL {
            damage *= 1.0 + weather_cfg("MISTY", "specialDamageBonusPercent") / 100.0;
        }
        if sim.weather == Weather::BLOODMOON && attack_type == AttackType::PHYSICAL {
            damage *= 1.0 + weather_cfg("BLOODMOON", "physicalDamageBonusPercent") / 100.0;
        }
        if sim[pokemon].status.freeze {
            if let Some(a) = attacker {
                if sim[a].effects.has(EffectEnum::SHEER_COLD) {
                    damage *= 1.0 + effect_cfg("SHEER_COLD", "frozenDamageBonusPercent") / 100.0;
                }
            }
        }

        let armor_factor = 1.0 - status_cfg("ARMOR_BREAK", "effectivenessReductionPercent") / 100.0;
        let mut def = if sim[pokemon].status.armor_reduction { js::round(sim[pokemon].def * armor_factor) } else { sim[pokemon].def };
        let mut spe_def = if sim[pokemon].status.armor_reduction { js::round(sim[pokemon].spe_def * armor_factor) } else { sim[pokemon].spe_def };
        if sim[pokemon].effects.has(EffectEnum::WONDER_ROOM) {
            std::mem::swap(&mut def, &mut spe_def);
        }

        if sim[pokemon].status.reflect && attack_type == AttackType::PHYSICAL {
            if let Some(a) = attacker {
                if !sim[a].items.has(Item::PROTECTIVE_PADS) && !is_retaliation {
                    let reflect_crit = sim[pokemon].effects.has(EffectEnum::ABILITY_CRIT) && sim.chance(sim[pokemon].crit_chance / 100.0, Some(pokemon));
                    let reflect_factor = js::by_stars(&[0.5, 0.75, 1.0, 1.5, 2.0], sim[pokemon].stars, 2.0);
                    let reflect_damage =
                        js::round(reflect_factor * damage * (1.0 + sim[pokemon].ap / 100.0) * if reflect_crit { sim[pokemon].crit_power } else { 1.0 });
                    a.handle_damage(sim, reflect_damage, AttackType::SPECIAL, Some(pokemon), true, true);
                    // we allow human healing from retaliation abilities
                    if pokemon.has_synergy_effect(sim, Synergy::HUMAN) {
                        effects::synergies::human_heal_effect_apply(sim, pokemon, a, reflect_damage, false);
                    }
                }
            }
            return DamageResult { death: false, taken_damage: 0.0 };
        }

        let mut reduced_damage = damage;
        match attack_type {
            AttackType::PHYSICAL => reduced_damage = damage / (1.0 + crate::core::ARMOR_FACTOR * def),
            AttackType::SPECIAL => reduced_damage = damage / (1.0 + crate::core::ARMOR_FACTOR * spe_def),
            AttackType::TRUE => reduced_damage = damage,
            _ => {}
        }

        if attack_type != AttackType::TRUE {
            if sim[pokemon].items.has(Item::POKE_DOLL) {
                reduced_damage *= 0.7;
            }
            let e = &sim[pokemon].effects;
            if e.has(EffectEnum::GUTS) || e.has(EffectEnum::STURDY) || e.has(EffectEnum::DEFIANT) || e.has(EffectEnum::COACHING) {
                let mut damage_blocked = if e.has(EffectEnum::COACHING) {
                    effect_cfg("COACHING", "damageBlocked")
                } else if e.has(EffectEnum::DEFIANT) {
                    effect_cfg("DEFIANT", "damageBlocked")
                } else if e.has(EffectEnum::STURDY) {
                    effect_cfg("STURDY", "damageBlocked")
                } else {
                    effect_cfg("GUTS", "damageBlocked")
                };
                if e.has(EffectEnum::RAINBOW_BEAN_FIGHTING) {
                    damage_blocked += 1.0;
                }
                reduced_damage -= damage_blocked;
                sim[pokemon].count.fighting_block_count += 1.0;
            }
            if sim[pokemon].passive == Passive::WONDER_GUARD {
                reduced_damage -= 20.0;
            }
        }

        reduced_damage = at_least(1.0, js::ceil(reduced_damage)); // should deal 1 damage at least

        if attack_type == AttackType::PHYSICAL {
            sim[pokemon].physical_damage_reduced += at_least(0.0, damage - reduced_damage);
        } else if attack_type == AttackType::SPECIAL {
            sim[pokemon].special_damage_reduced += at_least(0.0, damage - reduced_damage);
        }
        if reduced_damage.is_nan() {
            reduced_damage = 0.0;
        }

        let mut residual_damage = reduced_damage;

        if sim[pokemon].shield > 0.0 {
            let mut damage_on_shield;
            if sim[pokemon].status.flinch {
                let bypass_factor = status_cfg("FLINCH", "shieldBypassPercent") / 100.0;
                damage_on_shield = js::ceil(reduced_damage * (1.0 - bypass_factor));
                residual_damage = js::ceil(reduced_damage * bypass_factor);
            } else {
                damage_on_shield = reduced_damage;
                residual_damage = 0.0;
            }
            if let Some(a) = attacker {
                if sim[a].items.has(Item::PROTECTIVE_PADS) && pokemon != a {
                    // double damage on shield, bonus damage capped at 50% of the shield value
                    damage_on_shield += at_most(js::round(sim[pokemon].shield / 2.0), damage_on_shield);
                }
            }
            if damage_on_shield >= sim[pokemon].shield {
                residual_damage += damage_on_shield - sim[pokemon].shield;
                damage_on_shield = sim[pokemon].shield;
                let args = effects::OnShieldDepletedArgs { pokemon, attacker, damage: reduced_damage };
                for effect in pokemon.get_effects(sim, HookKind::OnShieldDepleted) {
                    effect.on_shield_depleted(sim, &args);
                }
            }
            sim[pokemon].shield_damage_taken += damage_on_shield;
            taken_damage += damage_on_shield;
            let p = &mut sim[pokemon];
            p.shield = at_least(0.0, p.shield - damage_on_shield);
        }

        taken_damage += js::min(residual_damage, sim[pokemon].hp);

        for effect in pokemon.get_effects(sim, HookKind::BeforeTakingDamage) {
            let args = effects::BeforeTakingDamageArgs {
                pokemon,
                attacker,
                residual_damage,
                taken_damage,
                damage_before_reduction: damage,
                attack_type: Some(attack_type),
                is_retaliation,
            };
            let r = effect.before_taking_damage(sim, &args);
            if let Some(d) = r.new_death {
                death = d;
            }
            if let Some(t) = r.new_taken_damage {
                taken_damage = t;
            }
            if let Some(rd) = r.new_residual_damage {
                residual_damage = rd;
            }
        }

        if sim[pokemon].items.has(Item::SHINY_CHARM) && sim[pokemon].hp - residual_damage < 0.3 * sim[pokemon].max_hp {
            death = false;
            taken_damage = 0.0;
            residual_damage = 0.0;
            pokemon.add_pp(sim, 50.0, pokemon, 0.0, false);
            status::trigger_protect(sim, pokemon, 1500.0);
            pokemon.remove_item(sim, Item::SHINY_CHARM, false);
        }

        if sim[pokemon].hp - residual_damage <= 0.0 && !sim[pokemon].items.has(Item::COVER_BAND) {
            // is about to die, check adjacent ally with Cover band
            let team = sim[pokemon].team;
            let cover_ally = sim
                .board
                .get_adjacent_cells(sim[pokemon].position_x, sim[pokemon].position_y, false)
                .into_iter()
                .filter_map(|c| c.value)
                .find(|ally| sim[*ally].team == team && sim[*ally].items.has(Item::COVER_BAND) && sim[*ally].hp > 0.0);
            if let Some(cover) = cover_ally {
                // cover ally takes the hit instead
                return cover.handle_damage(sim, incoming_damage, attack_type, attacker, should_target_gain_mana, is_retaliation);
            }
        }

        let p = &mut sim[pokemon];
        p.hp = js::max(0.0, p.hp - residual_damage);
        if sim[pokemon].passive == Passive::DESTRUCTION && residual_damage > 0.0 && sim[pokemon].hp > 0.0 && sim[pokemon].hp < 0.2 * sim[pokemon].max_hp {
            crate::effects::passives::transform_to_cocoon(sim, pokemon);
        }

        if should_target_gain_mana {
            pokemon.add_pp(sim, js::ceil(residual_damage / 10.0), pokemon, 0.0, false);
        }

        if taken_damage > 0.0 {
            if sim[pokemon].hp > 0.0 {
                pokemon.on_damage_received(sim, attacker, taken_damage, damage, attack_type, is_retaliation);
            }
            if let Some(a) = attacker {
                a.on_damage_dealt(sim, pokemon, taken_damage, attack_type, is_retaliation);
                if pokemon != a {
                    // do not count self damage
                    match attack_type {
                        AttackType::PHYSICAL => sim[a].physical_damage = at_most(65535.0, sim[a].physical_damage + taken_damage),
                        AttackType::SPECIAL => sim[a].special_damage = at_most(65535.0, sim[a].special_damage + taken_damage),
                        AttackType::TRUE => sim[a].true_damage = at_most(65535.0, sim[a].true_damage + taken_damage),
                        _ => {}
                    }
                }
            } else if let Some(effect) = effect.filter(|e| BOARD_EFFECTS.contains(e) || *e == EffectEnum::CURSE) {
                // board effect damage has no attacker: credit it to the team opposing the victim
                // (only the dps meter entry is kept: its size feeds board.getFallenAlliesCount)
                let team = if sim[pokemon].team == Team::BLUE_TEAM { Team::RED_TEAM } else { Team::BLUE_TEAM };
                sim.get_effect_dps(team, effect);
            }
        }

        if sim[pokemon].hp <= 0.0 {
            if sim[pokemon].status.resurrection {
                status::trigger_resurrection(sim, pokemon);
                let args = effects::OnDeathArgs { pokemon, attacker };
                for effect in pokemon.get_effects(sim, HookKind::OnResurrecting) {
                    effect.on_resurrecting(sim, &args);
                }
                for c in sim.board.for_each_cell() {
                    if let Some(entity) = c.value {
                        if sim[entity].target_entity_id == Some(pokemon) {
                            // switch aggro immediately to reduce retarget lag after resurrection
                            sim[entity].cooldown = 0.0;
                            entity.to_moving_state(sim);
                        }
                    }
                }
            } else {
                death = true;
            }
        }

        if death {
            trigger_death(sim, pokemon, attacker, attack_type);
        }
    }

    taken_damage = js::round(taken_damage);
    DamageResult { death, taken_damage }
}

// port of pokemon-state.ts:triggerDeath
pub fn trigger_death(sim: &mut Simulation, pokemon: Eid, attacker: Option<Eid>, attack_type: AttackType) {
    sim[pokemon].hp = 0.0; // prevent in-flight damage from killing the unit a second time
    sim[pokemon].team = sim[pokemon].base_team;
    pokemon.on_death(sim, attacker);
    let (x, y) = (sim[pokemon].position_x, sim[pokemon].position_y);
    board::set_entity_on_cell(sim, x, y, None);
    if let Some(a) = attacker {
        if pokemon != a {
            a.on_kill(sim, pokemon, attack_type);
        }
    }
    let mut effects_removed = vec![];
    let team = sim[pokemon].team;
    let mates: Vec<Eid> = sim.board.entities().into_iter().filter(|p| sim[*p].team == team).collect();
    match sim[pokemon].passive {
        Passive::ELECTRIC_TERRAIN => {
            for p in mates {
                if sim[p].status.electric_field {
                    status::remove_electric_field(sim, p);
                }
            }
            effects_removed.push(EffectEnum::ELECTRIC_TERRAIN);
        }
        Passive::PSYCHIC_TERRAIN => {
            for p in mates {
                if sim[p].status.psychic_field {
                    status::remove_psychic_field(sim, p);
                }
            }
            effects_removed.push(EffectEnum::PSYCHIC_TERRAIN);
        }
        Passive::GRASSY_TERRAIN => {
            for p in mates {
                if sim[p].status.grass_field {
                    sim[p].status.grass_field = false;
                }
            }
            effects_removed.push(EffectEnum::GRASSY_TERRAIN);
        }
        Passive::MISTY_TERRAIN => {
            for p in mates {
                if sim[p].status.fairy_field {
                    sim[p].status.fairy_field = false;
                }
            }
            effects_removed.push(EffectEnum::MISTY_TERRAIN);
        }
        _ => {}
    }
    for x in effects_removed {
        if sim[pokemon].base_team == Team::BLUE_TEAM {
            sim.blue_effects.delete(x);
        } else {
            sim.red_effects.delete(x);
        }
    }
    sim.red_team.delete(pokemon);
    sim.blue_team.delete(pokemon);
}

// port of pokemon-state.ts:updateCommands
pub fn update_commands(sim: &mut Simulation, pokemon: Eid, dt: f64) {
    // A command can enqueue or cancel commands, so execute the original snapshot.
    // A single pending command needs only an Rc clone to keep that snapshot alive.
    match sim[pokemon].commands.as_slice() {
        [] => return,
        [command] => command.clone().update(sim, dt),
        commands => {
            let snapshot = commands.to_vec();
            for command in snapshot {
                command.update(sim, dt);
            }
        }
    }
    sim[pokemon].commands.retain(|c| !c.executed.get());
}

// port of pokemon-state.ts:update (the part shared by every state)
pub fn update(sim: &mut Simulation, pokemon: Eid, dt: f64, player: Option<usize>) {
    update_commands(sim, pokemon, dt);
    status::update_all_status(sim, dt, pokemon);

    let mut i = 0;
    while i < sim[pokemon].effects_set.slot_count() {
        if let Some(effect) = sim[pokemon].effects_set.slot(i) {
            if effect.kind() == HookKind::Periodic {
                effect.periodic_update(sim, dt, pokemon);
            }
        }
        i += 1;
    }

    {
        let p = &sim[pokemon];
        if (p.status.resurrecting || p.status.freeze || (p.status.sleep && p.passive != Passive::COMATOSE)) && p.state != StateKind::Idle {
            pokemon.to_idle_state(sim);
        }
    }

    if pokemon.has_synergy_effect(sim, Synergy::GRASS) {
        if sim[pokemon].grass_heal_cooldown - dt <= 0.0 {
            let e = &sim[pokemon].effects;
            let heal = if e.has(EffectEnum::SPORE) || e.has(EffectEnum::OVERGROW) {
                effect_cfg("SPORE", "heal")
            } else if e.has(EffectEnum::GROWTH) {
                effect_cfg("GROWTH", "heal")
            } else {
                effect_cfg("INGRAIN", "heal")
            };
            pokemon.handle_heal(sim, heal, pokemon, 0.0, false);
            sim[pokemon].grass_heal_cooldown = synergy_cfg("GRASS", "healIntervalSeconds") * 1000.0;
        } else {
            sim[pokemon].grass_heal_cooldown -= dt;
        }
    }

    if sim.weather == Weather::SANDSTORM {
        sim[pokemon].sandstorm_damage_timer -= dt;
        if sim[pokemon].sandstorm_damage_timer <= 0.0 && !sim.finished {
            sim[pokemon].sandstorm_damage_timer = 1000.0;
            let mut sandstorm_damage = weather_cfg("SANDSTORM", "damagePerSecond");
            let nb_smooth_rocks = player.map(|p| sim.players[p].items.iter().filter(|i| **i == Item::SMOOTH_ROCK).count() as f64).unwrap_or(0.0);
            if nb_smooth_rocks > 0.0 {
                sandstorm_damage = at_least(0.0, sandstorm_damage - nb_smooth_rocks);
                pokemon.add_speed(sim, nb_smooth_rocks, pokemon, 0.0, false, false);
            }
            if !pokemon.has_synergy(sim, Synergy::GROUND) && !sim[pokemon].effects.has(EffectEnum::IMMUNITY_WEATHER) {
                handle_damage_effect(sim, pokemon, sandstorm_damage, AttackType::SPECIAL, None, Some(EffectEnum::SANDSTORM), false, false);
            }
        }
    }

    if sim[pokemon].one_second_cooldown <= 0.0 {
        update_each_second(sim, pokemon);
        sim[pokemon].one_second_cooldown = 1000.0;
    } else {
        let p = &mut sim[pokemon];
        p.one_second_cooldown = at_least(0.0, p.one_second_cooldown - dt);
    }

    if sim[pokemon].fairy_splash_cooldown > 0.0 {
        let p = &mut sim[pokemon];
        p.fairy_splash_cooldown = at_least(0.0, p.fairy_splash_cooldown - dt);
    }

    if sim[pokemon].items.has(Item::FLAME_ORB) && !sim[pokemon].status.burn && !sim.finished {
        status::trigger_burn(sim, pokemon, 60000.0, Some(pokemon));
    }
}

// port of pokemon-state.ts:updateEachSecond
pub fn update_each_second(sim: &mut Simulation, pokemon: Eid) {
    let mut passive_pp_gain = 10.0;
    if sim.weather == Weather::RAIN {
        passive_pp_gain += weather_cfg("RAIN", "ppPerSecond");
    } else if sim.weather == Weather::DROUGHT {
        passive_pp_gain -= weather_cfg("DROUGHT", "ppPerSecond");
    }
    pokemon.add_pp(sim, passive_pp_gain, pokemon, 0.0, false);
    if sim[pokemon].effects.has(EffectEnum::RAIN_DANCE) {
        pokemon.add_pp(sim, effect_cfg("RAIN_DANCE", "ppPerSecond"), pokemon, 0.0, false);
    }
    if sim[pokemon].effects.has(EffectEnum::DRIZZLE) {
        pokemon.add_pp(sim, effect_cfg("DRIZZLE", "ppPerSecond"), pokemon, 0.0, false);
    }
    if sim[pokemon].effects.has(EffectEnum::PRIMORDIAL_SEA) {
        pokemon.add_pp(sim, effect_cfg("PRIMORDIAL_SEA", "ppPerSecond"), pokemon, 0.0, false);
    }
    if sim.weather == Weather::RAIN {
        let nb_damp_rocks = pokemon.player_item_count(sim, Item::DAMP_ROCK);
        if nb_damp_rocks > 0.0 {
            pokemon.add_pp(sim, 2.0 * nb_damp_rocks, pokemon, 0.0, false);
        }
    }
    if sim.weather == Weather::ZENITH && (js::floor(sim.room_time / 1000.0) % 2.0) == 0.0 {
        let nb_sun_stones = pokemon.player_item_count(sim, Item::SUN_STONE);
        if nb_sun_stones > 0.0 {
            pokemon.handle_heal(sim, 5.0 * nb_sun_stones, pokemon, 0.0, false);
        }
    }
    if sim[pokemon].passive == Passive::ILLUMISE_VOLBEAT {
        let others: Vec<Eid> = sim.board.entities().into_iter().filter(|p| sim[*p].passive == Passive::ILLUMISE_VOLBEAT && *p != pokemon).collect();
        for _ in others {
            pokemon.add_pp(sim, 5.0, pokemon, 0.0, false);
        }
    }
    {
        let e = &sim[pokemon].effects;
        if e.has(EffectEnum::LIGHT_PULSE) || e.has(EffectEnum::ETERNAL_LIGHT) || e.has(EffectEnum::MAX_ILLUMINATION) {
            pokemon.add_pp(sim, effect_cfg("LIGHT_PULSE", "ppPerSecond"), pokemon, 0.0, false);
        }
    }
    if sim[pokemon].items.has(Item::METRONOME) {
        pokemon.add_pp(sim, 5.0, pokemon, 0.0, false);
    }
    let immune = |sim: &Simulation| sim[pokemon].effects.has(EffectEnum::IMMUNITY_BOARD_EFFECTS);
    if sim[pokemon].effects.has(EffectEnum::STEALTH_ROCKS) && !pokemon.has_synergy(sim, Synergy::ROCK) && !immune(sim) {
        let (dps, dur) = (effect_cfg("STEALTH_ROCKS", "damagePerSecond"), effect_cfg("STEALTH_ROCKS", "durationSeconds"));
        handle_damage_effect(sim, pokemon, dps, AttackType::PHYSICAL, None, Some(EffectEnum::STEALTH_ROCKS), true, false);
        status::trigger_wound(sim, pokemon, dur * 1000.0, None);
    }
    if sim[pokemon].effects.has(EffectEnum::SPIKES) && !pokemon.has_synergy(sim, Synergy::FLYING) && !pokemon.has_synergy(sim, Synergy::STEEL) && !immune(sim) {
        let (dps, dur) = (effect_cfg("SPIKES", "damagePerSecond"), effect_cfg("SPIKES", "durationSeconds"));
        handle_damage_effect(sim, pokemon, dps, AttackType::TRUE, None, Some(EffectEnum::SPIKES), true, false);
        status::trigger_armor_reduction(sim, pokemon, dur * 1000.0);
    }
    if sim[pokemon].effects.has(EffectEnum::TOXIC_SPIKES) && !pokemon.has_synergy(sim, Synergy::POISON) && !immune(sim) {
        let duration = effect_cfg("TOXIC_SPIKES", "durationSeconds") * 1000.0;
        status::trigger_poison(sim, pokemon, duration, None);
    }
    if sim[pokemon].effects.has(EffectEnum::HAIL) && !pokemon.has_synergy(sim, Synergy::ICE) && !immune(sim) {
        let (damage, dur) = (effect_cfg("HAIL", "damage"), effect_cfg("HAIL", "durationSeconds"));
        handle_damage_effect(sim, pokemon, damage, AttackType::SPECIAL, None, Some(EffectEnum::HAIL), true, false);
        status::trigger_freeze(sim, pokemon, dur * 1000.0, None);
        sim[pokemon].effects.delete(EffectEnum::HAIL);
    }
    if sim[pokemon].effects.has(EffectEnum::EMBER) && !(pokemon.has_synergy(sim, Synergy::FIRE) || pokemon.has_synergy(sim, Synergy::FLYING)) && !immune(sim) {
        let (dps, dur) = (effect_cfg("EMBER", "damagePerSecond"), effect_cfg("EMBER", "durationSeconds"));
        handle_damage_effect(sim, pokemon, dps, AttackType::SPECIAL, None, Some(EffectEnum::EMBER), true, false);
        status::trigger_burn(sim, pokemon, dur * 1000.0, None);
    }
    if let Some(p) = pokemon.player(sim) {
        if sim.players[p].atlas_has_node("ludicolo") {
            pokemon.add_speed(sim, 1.0, pokemon, 0.0, false, false);
        }
    }
}

// port of pokemon-state.ts:getTargetsAtRange
pub fn get_targets_at_range(sim: &Simulation, pokemon: Eid) -> Vec<Eid> {
    let mut targets = vec![];
    let p = &sim[pokemon];
    let (px, py, range) = (p.position_x as f64, p.position_y as f64, p.range);
    let mut x = at_least(0.0, px - range);
    while x <= at_most((sim.board.columns - 1) as f64, px + range) {
        let mut y = at_least(0.0, py - range);
        while y <= at_most((sim.board.rows - 1) as f64, py + range) {
            if x.fract() == 0.0 && y.fract() == 0.0 {
                if let Some(v) = sim.board.get_entity_on_cell(x as i32, y as i32) {
                    if v.is_targettable(sim, pokemon) {
                        targets.push(v);
                    }
                }
            }
            y += 1.0;
        }
        x += 1.0;
    }
    targets
}

// port of pokemon-state.ts:getNearestTargetAtRange (Chebyshev distance)
pub fn get_nearest_target_at_range(sim: &mut Simulation, pokemon: Eid) -> Option<Eid> {
    let targets = get_targets_at_range(sim, pokemon);
    let mut distance = sim[pokemon].range + 1.0;
    let mut candidates: Vec<Eid> = vec![];
    for t in targets {
        let d = distance_c(sim[pokemon].position_x, sim[pokemon].position_y, sim[t].position_x, sim[t].position_y) as f64;
        if d < distance {
            distance = d;
            candidates = vec![t];
        } else if d == distance {
            candidates.push(t);
        }
    }
    if candidates.is_empty() {
        return None;
    }
    let holders: Vec<Eid> = candidates.iter().copied().filter(|p| sim[*p].items.has(Item::POKE_DOLL)).collect();
    let list = if !holders.is_empty() { holders } else { candidates };
    pick_random_in(&mut sim.rng, &list)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TargetCoordinate {
    pub x: i32,
    pub y: i32,
    pub target: Eid,
}

// port of pokemon-state.ts:getNearestTargetAtSight (Manhattan distance)
pub fn get_nearest_target_at_sight(sim: &mut Simulation, pokemon: Eid) -> Option<TargetCoordinate> {
    let mut distance = 999;
    let mut candidates: Vec<TargetCoordinate> = vec![];
    let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
    for c in sim.board.for_each_cell() {
        if let Some(v) = c.value {
            if v.is_targettable(sim, pokemon) {
                let d = distance_m(px, py, c.x, c.y);
                if d < distance {
                    distance = d;
                    candidates = vec![TargetCoordinate { x: c.x, y: c.y, target: v }];
                } else if d == distance {
                    candidates.push(TargetCoordinate { x: c.x, y: c.y, target: v });
                }
            }
        }
    }
    if candidates.is_empty() {
        return None;
    }
    pick_random_in(&mut sim.rng, &candidates)
}

// port of pokemon-state.ts:getFarthestTarget (targettableBy defaults to pokemon)
pub fn get_farthest_target(sim: &Simulation, pokemon: Eid, targettable_by: Option<Eid>) -> Option<Eid> {
    let by = targettable_by.unwrap_or(pokemon);
    let mut farthest = None;
    let mut max_distance = 0;
    let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
    for c in sim.board.for_each_cell() {
        if let Some(enemy) = c.value {
            if enemy.is_targettable(sim, by) {
                let d = distance_m(px, py, c.x, c.y);
                if d > max_distance {
                    farthest = Some(enemy);
                    max_distance = d;
                }
            }
        }
    }
    farthest
}

// port of pokemon-state.ts:getNearestAllies
pub fn get_nearest_allies(sim: &Simulation, pokemon: Eid) -> Vec<Eid> {
    let mut nearest = vec![];
    let mut min_distance = 999;
    let (px, py, team) = (sim[pokemon].position_x, sim[pokemon].position_y, sim[pokemon].team);
    for c in sim.board.for_each_cell() {
        if let Some(v) = c.value {
            if sim[v].team == team && v != pokemon {
                let d = distance_c(px, py, sim[v].position_x, sim[v].position_y);
                if d < min_distance {
                    nearest = vec![v];
                    min_distance = d;
                } else if d == min_distance {
                    nearest.push(v);
                }
            }
        }
    }
    nearest
}

// port of pokemon-state.ts:getMostSurroundedCoordinateAvailablePlace
pub fn get_most_surrounded_coordinate_available_place(sim: &Simulation, team: Team) -> Option<(i32, i32)> {
    get_most_surrounded_coordinate_available_place_any(sim, Some(team))
}

// port of pokemon-state.ts:getMostSurroundedCoordinateAvailablePlace (`team: Team | undefined`, undefined counts every unit)
pub fn get_most_surrounded_coordinate_available_place_any(sim: &Simulation, team: Option<Team>) -> Option<(i32, i32)> {
    let mut empty: Vec<(i32, i32, i32)> = vec![];
    for c in sim.board.for_each_cell() {
        if c.value.is_none() {
            let n = sim.board.get_adjacent_cells(c.x, c.y, false).iter().filter(|cell| cell.value.map(|v| team.map(|t| sim[v].team == t).unwrap_or(true)).unwrap_or(false)).count() as i32;
            empty.push((c.x, c.y, n));
        }
    }
    empty.sort_by_key(|e| -e.2);
    empty.first().map(|e| (e.0, e.1))
}

// port of pokemon-state.ts:getNearestAvailablePlaceCoordinates
pub fn get_nearest_available_place_coordinates(sim: &mut Simulation, pokemon: Eid, max_range: Option<f64>) -> Option<Cell> {
    let mut candidates: Vec<Cell> = vec![];
    let mut min_distance = 999;
    let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
    for c in sim.board.for_each_cell() {
        let d = distance_m(px, py, c.x, c.y);
        if c.value.is_none() && max_range.map(|m| d as f64 <= m).unwrap_or(true) {
            if d < min_distance {
                candidates = vec![c];
                min_distance = d;
            } else if d == min_distance {
                candidates.push(c);
            }
        }
    }
    pick_random_in(&mut sim.rng, &candidates)
}

// port of pokemon-state.ts:getTargetWhenConfused
pub fn get_target_when_confused(sim: &mut Simulation, pokemon: Eid) -> Option<Eid> {
    let mut distance = sim[pokemon].range + 1.0;
    let mut candidates: Vec<Eid> = vec![];
    let bypass_chance_percent = status_cfg("CONFUSION", "bypassChancePercent");
    let chance_to_bypass_confusion = sim.chance(bypass_chance_percent / 100.0, Some(pokemon));
    let should_also_target_allies = !chance_to_bypass_confusion;
    let (px, py) = (sim[pokemon].position_x, sim[pokemon].position_y);
    for c in sim.board.for_each_cell() {
        if let Some(pkm) = c.value {
            if pkm != pokemon && pkm.is_targettable_by(sim, pokemon, true, should_also_target_allies) {
                let d = distance_m(px, py, c.x, c.y) as f64;
                if d < distance {
                    distance = d;
                    candidates = vec![pkm];
                } else if d == distance {
                    candidates.push(pkm);
                }
            }
        }
    }
    if should_also_target_allies {
        candidates.push(pokemon); // sometimes attack itself when confused
    }
    if candidates.is_empty() {
        return None;
    }
    pick_random_in(&mut sim.rng, &candidates)
}
