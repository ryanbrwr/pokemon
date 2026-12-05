//! Version-6 structured observation: a shared unit encoder pooled over unit sets.
//!
//! The extra input of a version-6 learner (`worker::observation::rich_observation`) is
//! `[GLOBAL numbers][GROUPS unit counts][count x UNIT numbers per unit, group by group]`.
//! Groups: own board, own bench, shop, then the seven opponent boards (by health, as in the
//! global block). Every unit is described by the same `UNIT` numbers (static game knowledge
//! plus its current state), encoded by one tanh layer (`unitEncoder`, UNIT_HIDDEN x UNIT),
//! and pooled per group (mean and max for board, bench, shop and all opponents together;
//! mean per opponent). The encoder reads `[state | global | pooled]`.
use super::Matrix;

/// Traits in the observation: every synergy (32 in v7, STELLAR last; 31 in 6.11.2).
pub const TRAITS: usize = crate::enums::Synergy::ALL.len();
/// Global numbers: economy and tempo (18), round history (10), held items (22),
/// own traits (TRAITS x 6), next opponent traits (TRAITS x 2), opponents (7 x 8).
pub const GLOBAL: usize = 18 + 10 + 22 + TRAITS * 6 + TRAITS * 2 + 7 * 8;
/// Numbers per unit: static descriptor (30 + TRAITS) and current state (30).
pub const UNIT: usize = 30 + TRAITS + 30;
/// The 6.11.2 layout (31 traits), which checkpoints trained before v7 expect.
pub const V6_TRAITS: usize = 31;
pub const V6_GLOBAL: usize = 18 + 10 + 22 + V6_TRAITS * 6 + V6_TRAITS * 2 + 7 * 8;
pub const V6_UNIT: usize = 30 + V6_TRAITS + 30;
/// Where a 6.11.2 vector needs zero columns inserted to read as the current layout, as
/// `(index in the 6.11.2 vector, count)`, ascending. Global: after the own-trait block and after
/// the next-opponent block. Unit: after the type one-hot (starts at 23).
pub fn v6_global_inserts() -> [(usize, usize); 2] {
    let own_end = 18 + 10 + 22 + V6_TRAITS * 6;
    [(own_end, (TRAITS - V6_TRAITS) * 6), (own_end + V6_TRAITS * 2, (TRAITS - V6_TRAITS) * 2)]
}
pub fn v6_unit_inserts() -> [(usize, usize); 1] {
    [(23 + V6_TRAITS, TRAITS - V6_TRAITS)]
}
/// Unit groups: board, bench, shop and seven opponent boards.
pub const GROUPS: usize = 10;
/// Units each group may hold.
pub const GROUP_LIMITS: [usize; GROUPS] = [12, 12, 8, 12, 12, 12, 12, 12, 12, 12];
pub const UNIT_HIDDEN: usize = 32;
/// Pooled unit encodings: mean and max for board, bench, shop and all opponents, and the mean of each opponent.
pub const POOLED: usize = UNIT_HIDDEN * (8 + 7);
/// Encoder input width: state, global numbers and pooled units.
pub const ENCODER_INPUT: usize = 18 + GLOBAL + POOLED;
pub const RICH_HIDDEN: usize = 128;

/// The unit rows of each group, after checking the layout.
pub fn groups(extra: &[f64]) -> Result<Vec<&[f64]>, String> {
    if extra.len() < GLOBAL + GROUPS {
        return Err("rich observation is too short".into());
    }
    let mut offset = GLOBAL + GROUPS;
    let mut out = Vec::with_capacity(GROUPS);
    for (g, limit) in GROUP_LIMITS.iter().enumerate() {
        let n = extra[GLOBAL + g];
        if !(0. ..=*limit as f64).contains(&n) || n.fract() != 0. {
            return Err("invalid rich observation group size".into());
        }
        let end = offset + n as usize * UNIT;
        out.push(extra.get(offset..end).ok_or("truncated rich observation")?);
        offset = end;
    }
    if offset != extra.len() {
        return Err("rich observation has trailing numbers".into());
    }
    Ok(out)
}

fn encode(units: &Matrix, x: &[f64]) -> Vec<f64> {
    units.iter().map(|w| crate::js::tanh(super::dot(x, w))).collect()
}

/// Pools encoded units into `out` (POOLED numbers). Returns each group's encodings.
fn pool(units: &Matrix, groups: &[&[f64]], out: &mut Vec<f64>) -> Vec<Vec<Vec<f64>>> {
    let encoded: Vec<Vec<Vec<f64>>> = groups
        .iter()
        .map(|g| g.chunks(UNIT).map(|x| encode(units, x)).collect())
        .collect();
    let mut stats = |sets: &[&Vec<Vec<f64>>], max: bool| {
        let n: usize = sets.iter().map(|s| s.len()).sum();
        for k in 0..UNIT_HIDDEN {
            let values = sets.iter().flat_map(|s| s.iter().map(move |h| h[k]));
            out.push(if n == 0 {
                0.
            } else if max {
                values.fold(f64::NEG_INFINITY, f64::max)
            } else {
                values.sum::<f64>() / n as f64
            });
        }
    };
    for g in 0..3 {
        stats(&[&encoded[g]], false);
        stats(&[&encoded[g]], true);
    }
    let rivals: Vec<_> = encoded[3..].iter().collect();
    stats(&rivals, false);
    stats(&rivals, true);
    for g in 3..GROUPS {
        stats(&[&encoded[g]], false);
    }
    encoded
}

/// `[state | global | pooled]`, the version-6 encoder input.
pub fn input(units: &Matrix, state: &[f64], extra: &[f64]) -> Result<Vec<f64>, String> {
    let groups = groups(extra)?;
    let mut out = Vec::with_capacity(ENCODER_INPUT);
    out.extend_from_slice(state);
    out.extend_from_slice(&extra[..GLOBAL]);
    pool(units, &groups, &mut out);
    Ok(out)
}

/// Accumulates the unit-encoder gradient given the gradient of the pooled numbers.
pub fn backward(units: &Matrix, extra: &[f64], d_pooled: &[f64], grad: &mut Matrix) -> Result<(), String> {
    let groups = groups(extra)?;
    let mut scratch = Vec::with_capacity(POOLED);
    let encoded = pool(units, &groups, &mut scratch);
    // Gradient reaching each unit's encoding.
    let mut d: Vec<Vec<Vec<f64>>> = encoded
        .iter()
        .map(|g| vec![vec![0.; UNIT_HIDDEN]; g.len()])
        .collect();
    let mut block = 0;
    let spread = |sets: &[usize], max: bool, block: usize, d: &mut Vec<Vec<Vec<f64>>>| {
        let n: usize = sets.iter().map(|&g| encoded[g].len()).sum();
        if n == 0 {
            return;
        }
        for k in 0..UNIT_HIDDEN {
            let signal = d_pooled[block * UNIT_HIDDEN + k];
            if signal == 0. {
                continue;
            }
            if max {
                let mut best = (sets[0], 0, f64::NEG_INFINITY);
                for &g in sets {
                    for (i, h) in encoded[g].iter().enumerate() {
                        if h[k] > best.2 {
                            best = (g, i, h[k]);
                        }
                    }
                }
                d[best.0][best.1][k] += signal;
            } else {
                for &g in sets {
                    for row in d[g].iter_mut() {
                        row[k] += signal / n as f64;
                    }
                }
            }
        }
    };
    for g in 0..3 {
        spread(&[g], false, block, &mut d);
        spread(&[g], true, block + 1, &mut d);
        block += 2;
    }
    let rivals: Vec<usize> = (3..GROUPS).collect();
    spread(&rivals, false, block, &mut d);
    spread(&rivals, true, block + 1, &mut d);
    block += 2;
    for g in 3..GROUPS {
        spread(&[g], false, block, &mut d);
        block += 1;
    }
    for (g, rows) in groups.iter().enumerate() {
        for (i, x) in rows.chunks(UNIT).enumerate() {
            for k in 0..UNIT_HIDDEN {
                let pre = d[g][i][k] * (1. - encoded[g][i][k].powi(2));
                if pre != 0. {
                    for (w, v) in grad[k].iter_mut().zip(x) {
                        *w += pre * v;
                    }
                }
            }
        }
    }
    Ok(())
}
