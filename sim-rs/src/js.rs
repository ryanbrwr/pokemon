//! JavaScript-compatible primitives. Every numeric result in the engine must match V8
//! bit for bit, so anything whose semantics differ between JS and Rust lives here.

#[path = "math/learner.rs"]
mod learner_math;
pub use learner_math::{tanh, exp, expm1, log, log1p};
#[path = "math/ieee754.rs"]
mod ieee754;

/// Mutable JS mulberry32 states temporarily selected by search/spending policies.
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum PolicyRandom {
    Seed {
        state: i32,
    },
    Phase {
        future: i32,
        primary: Option<i32>,
        #[serde(deserialize_with = "phase_states")]
        states: std::collections::BTreeMap<i32, i32>,
    },
}

// An internally tagged JSON enum buffers object keys as strings before decoding.
fn phase_states<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<std::collections::BTreeMap<i32, i32>, D::Error> {
    use serde::Deserialize;
    std::collections::BTreeMap::<String, i32>::deserialize(input)?
        .into_iter()
        .map(|(key, state)| {
            key.parse::<i32>()
                .map(|key| (key, state))
                .map_err(serde::de::Error::custom)
        })
        .collect()
}

impl PolicyRandom {
    fn state_at(&mut self, phase: i32) -> Option<&mut i32> {
        match self {
            Self::Seed { state } => Some(state),
            Self::Phase {
                future,
                primary,
                states,
            } => {
                if *primary == Some(phase) {
                    return None;
                }
                Some(
                    states.entry(phase).or_insert_with(|| {
                        *future ^ (phase + 1).wrapping_mul(0x9e3779b1u32 as i32)
                    }),
                )
            }
        }
    }
}

/// mulberry32, identical to `seededRandom` in engine.ts. Every upstream `Math.random()`
/// call maps to exactly one `next()` call, in the same order.
#[derive(Clone, Debug)]
pub struct Rng {
    state: i32,
    pub calls: u64,
    literal: Option<(Vec<f64>, usize)>,
    policy_random: Option<Box<PolicyRandom>>,
    policy_phase: i32,
}

impl Rng {
    pub fn new(seed: i32) -> Self {
        Rng { state: seed, calls: 0, literal: None, policy_random: None, policy_phase: 0 }
    }

    // port of game-oracle.ts:runEvent (alternate Math.random stream)
    pub fn begin_literal_draws(&mut self, values: Vec<f64>) {
        self.literal = Some((values, 0));
    }

    pub fn end_literal_draws(&mut self) -> Result<(), String> {
        if let Some((values, used)) = self.literal.take() {
            if used != values.len() {
                return Err(format!("used {used} of {} recorded literal draws", values.len()));
            }
        }
        Ok(())
    }

    pub fn set_policy_phase(&mut self, stage: f64, phase: i32) {
        self.policy_phase = (stage as i32) * 3 + phase;
    }

    /// Replace the main stream's state (simulator search continuations sample fresh futures).
    pub fn reseed(&mut self, seed: i32) {
        self.state = seed;
    }

    pub fn swap_policy_random(&mut self, stream: Option<Box<PolicyRandom>>) -> Option<Box<PolicyRandom>> {
        std::mem::replace(&mut self.policy_random, stream)
    }

    pub fn next(&mut self) -> f64 {
        if let Some((values, used)) = &mut self.literal {
            let value = values.get(*used).copied().unwrap_or(0.0);
            *used += 1;
            return value;
        }
        let state = match self.policy_random.as_mut().and_then(|r| r.state_at(self.policy_phase)) {
            Some(alternate) => alternate,
            None => {
                self.calls += 1;
                &mut self.state
            }
        };
        *state = state.wrapping_add(0x6d2b79f5u32 as i32);
        let seed = *state;
        let mut value = (seed ^ ((seed as u32) >> 15) as i32).wrapping_mul(1 | seed);
        value ^= value.wrapping_add((value ^ ((value as u32) >> 7) as i32).wrapping_mul(61 | value));
        ((value ^ ((value as u32) >> 14) as i32) as u32) as f64 / 4294967296.0
    }
}

/// JS `Math.round`: rounds half toward +infinity (Rust's `round` rounds half away from zero).
#[inline]
pub fn round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let f = x.floor();
    let r = if x - f >= 0.5 { f + 1.0 } else { f };
    // JS returns -0 for inputs in [-0.5, -0]
    if r == 0.0 && x.is_sign_negative() { -0.0 } else { r }
}

/// JS `Math.pow` uses the platform power function with V8 special cases for
/// square roots and unit bases raised to infinite exponents.
#[inline]
pub fn pow(x: f64, y: f64) -> f64 {
    if y.is_infinite() && x.abs() == 1.0 {
        f64::NAN
    } else if y == 0.5 && x >= 0.0 && x.is_finite() {
        x.abs().sqrt()
    } else {
        x.powf(y)
    }
}

#[inline]
pub fn sqrt(x: f64) -> f64 {
    x.sqrt()
}

#[inline]
pub fn atan2(y: f64, x: f64) -> f64 {
    ieee754::atan2(y, x)
}

/// JS `Math.max(a, b)` for non-NaN inputs (NaN propagates like JS).
#[inline]
pub fn max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else if a > b { a } else if b > a { b } else if a == 0.0 && b == 0.0 && (a.is_sign_negative() && b.is_sign_negative()) { a } else if a == 0.0 && b == 0.0 { 0.0 } else { a }
}

#[inline]
pub fn min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else if a < b { a } else if b < a { b } else if a == 0.0 && b == 0.0 && (a.is_sign_negative() || b.is_sign_negative()) { -0.0 } else { a }
}

/// upstream `min(lower)(value)` = `Math.max(lower, value)` (a lower bound).
#[inline]
pub fn at_least(lower: f64, value: f64) -> f64 {
    max(lower, value)
}

/// upstream `max(upper)(value)` = `Math.min(upper, value)` (an upper bound).
#[inline]
pub fn at_most(upper: f64, value: f64) -> f64 {
    min(upper, value)
}

#[inline]
pub fn clamp(x: f64, lo: f64, hi: f64) -> f64 {
    min(max(x, lo), hi)
}

/// upstream `roundToNDigits(value, digits, "closest")`.
pub fn round_to_n_digits(value: f64, digits: i32) -> f64 {
    let factor = pow(10.0, digits as f64);
    round(value * factor) / factor
}

/// Store a number into a colyseus schema field of the given integer type. Upstream assigns
/// raw JS numbers (no coercion happens server-side), so this is the identity; it exists to
/// mark the places where a typed field is written.
#[inline]
pub fn field(x: f64) -> f64 {
    x
}


/// JS `Math.floor` / `Math.ceil` / `Math.abs` / `Math.sign` (thin wrappers so ports read like the TS).
#[inline]
pub fn floor(x: f64) -> f64 {
    x.floor()
}
#[inline]
pub fn ceil(x: f64) -> f64 {
    x.ceil()
}
#[inline]
pub fn abs(x: f64) -> f64 {
    x.abs()
}
#[inline]
pub fn sign(x: f64) -> f64 {
    if x.is_nan() { f64::NAN } else if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { x }
}
#[inline]
pub fn cos(x: f64) -> f64 {
    ieee754::cos(x)
}
#[inline]
pub fn sin(x: f64) -> f64 {
    ieee754::sin(x)
}

/// upstream `roundToNDigits(value, digits, mode)` from utils/number.ts.
pub fn round_to_n_digits_mode(value: f64, digits: i32, mode: RoundMode) -> f64 {
    let factor = pow(10.0, digits as f64);
    let scaled = value * factor;
    let rounded = match mode {
        RoundMode::Up => scaled.ceil(),
        RoundMode::Down => scaled.floor(),
        RoundMode::Closest => round(scaled),
    };
    rounded / factor
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoundMode {
    Up,
    Down,
    Closest,
}

/// `[a, b, c, d][stars - 1] ?? default` (stars is 1-based; out of range or non-integer gives the default).
#[inline]
pub fn by_stars(values: &[f64], stars: f64, default: f64) -> f64 {
    let i = stars - 1.0;
    if i >= 0.0 && i.fract() == 0.0 && (i as usize) < values.len() { values[i as usize] } else { default }
}

/// Serialize a number exactly like `JSON.stringify` does (NaN/Infinity become null, -0 becomes 0).
pub fn json_number(x: f64) -> String {
    if !x.is_finite() {
        return "null".to_string();
    }
    if x == 0.0 {
        return "0".to_string();
    }
    let a = x.abs();
    if (1e-6..1e21).contains(&a) {
        // Rust's Display prints the shortest round-trip digits without an exponent, like JS here.
        format!("{}", x)
    } else {
        // JS switches to exponent form: shortest digits, "e+NN"/"e-NN".
        let s = format!("{:e}", x);
        let (m, e) = s.split_once('e').unwrap();
        let e: i32 = e.parse().unwrap();
        if e >= 0 { format!("{}e+{}", m, e) } else { format!("{}e{}", m, e) }
    }
}

/// Append `json_number(x)` to `out` (integer fast path without allocation).
pub fn write_json_number(out: &mut String, x: f64) {
    if x.is_finite() && x.fract() == 0.0 && x.abs() < 1e15 {
        let mut n = x as i64;
        if n == 0 {
            out.push('0');
            return;
        }
        if n < 0 {
            out.push('-');
            n = -n;
        }
        let mut digits = [0u8; 20];
        let mut i = digits.len();
        while n != 0 {
            i -= 1;
            digits[i] = b'0' + (n % 10) as u8;
            n /= 10;
        }
        for d in &digits[i..] {
            out.push(*d as char);
        }
    } else if x.is_finite() && (1e-6..1e21).contains(&x.abs()) {
        use std::fmt::Write;
        let _ = write!(out, "{}", x);
    } else {
        out.push_str(&json_number(x));
    }
}

/// Byte-buffer variant of [`write_json_number`] (used by the trace writer's hot loop).
pub fn write_json_number_bytes(out: &mut Vec<u8>, x: f64) {
    if x.is_finite() && x.fract() == 0.0 && x.abs() < 1e15 {
        let mut n = x as i64;
        if n == 0 {
            out.push(b'0');
            return;
        }
        if n < 0 {
            out.push(b'-');
            n = -n;
        }
        let mut digits = [0u8; 20];
        let mut i = digits.len();
        while n != 0 {
            i -= 1;
            digits[i] = b'0' + (n % 10) as u8;
            n /= 10;
        }
        out.extend_from_slice(&digits[i..]);
    } else if x.is_finite() && (1e-6..1e21).contains(&x.abs()) {
        use std::io::Write;
        let _ = write!(out, "{}", x);
    } else {
        out.extend_from_slice(json_number(x).as_bytes());
    }
}

/// The 1e-6 rounding the oracle applies to traced fields: `Math.round(v * 1e6) / 1e6`.
#[inline]
pub fn trace_round(v: f64) -> f64 {
    round(v * 1e6) / 1e6
}

/// Insertion-ordered map with JS `Map` iteration semantics: entries deleted during
/// iteration are skipped, entries added during iteration are visited.
#[derive(Clone, Debug)]
pub struct OrderedMap<K: PartialEq + Copy, V: Copy> {
    slots: Vec<Option<(K, V)>>,
    live: usize,
}

impl<K: PartialEq + Copy, V: Copy> Default for OrderedMap<K, V> {
    fn default() -> Self {
        OrderedMap { slots: Vec::new(), live: 0 }
    }
}

impl<K: PartialEq + Copy, V: Copy> OrderedMap<K, V> {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn len(&self) -> usize {
        self.live
    }
    /// JS `map.size`
    pub fn size(&self) -> usize {
        self.live
    }
    pub fn is_empty(&self) -> bool {
        self.live == 0
    }
    fn position(&self, key: K) -> Option<usize> {
        self.slots.iter().position(|s| matches!(s, Some((k, _)) if *k == key))
    }
    pub fn has(&self, key: K) -> bool {
        self.position(key).is_some()
    }
    pub fn get(&self, key: K) -> Option<V> {
        self.position(key).and_then(|i| self.slots[i].map(|(_, v)| v))
    }
    /// JS `map.set`: updates in place if present, appends otherwise.
    pub fn set(&mut self, key: K, value: V) {
        if let Some(i) = self.position(key) {
            self.slots[i] = Some((key, value));
        } else {
            self.slots.push(Some((key, value)));
            self.live += 1;
        }
    }
    pub fn delete(&mut self, key: K) -> bool {
        if let Some(i) = self.position(key) {
            self.slots[i] = None;
            self.live -= 1;
            true
        } else {
            false
        }
    }
    /// Live entry at slot index `i` (for cursor-style iteration that tolerates mutation).
    pub fn slot(&self, i: usize) -> Option<(K, V)> {
        self.slots.get(i).copied().flatten()
    }
    pub fn slot_count(&self) -> usize {
        self.slots.len()
    }
    /// Snapshot of live entries in order (use when the loop body does not mutate the map,
    /// or when upstream itself iterates over a copy such as `[...map.values()]`).
    pub fn entries(&self) -> Vec<(K, V)> {
        self.slots.iter().flatten().copied().collect()
    }
    pub fn keys(&self) -> Vec<K> {
        self.slots.iter().flatten().map(|(k, _)| *k).collect()
    }
    pub fn values(&self) -> Vec<V> {
        self.slots.iter().flatten().map(|(_, v)| *v).collect()
    }
    /// Drop tombstones. Only call when no cursor iteration is in progress.
    pub fn compact(&mut self) {
        if self.slots.len() > self.live * 2 + 8 {
            self.slots.retain(|s| s.is_some());
        }
    }
}

/// Insertion-ordered set with JS `Set` semantics (same mutation-during-iteration rules).
#[derive(Clone, Debug)]
pub struct OrderedSet<T: PartialEq + Copy> {
    map: OrderedMap<T, ()>,
}

impl<T: PartialEq + Copy> Default for OrderedSet<T> {
    fn default() -> Self {
        OrderedSet { map: OrderedMap::default() }
    }
}

impl<T: PartialEq + Copy> OrderedSet<T> {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn has(&self, v: T) -> bool {
        self.map.has(v)
    }
    pub fn add(&mut self, v: T) {
        if !self.map.has(v) {
            self.map.set(v, ());
        }
    }
    pub fn delete(&mut self, v: T) -> bool {
        self.map.delete(v)
    }
    pub fn len(&self) -> usize {
        self.map.len()
    }
    pub fn size(&self) -> usize {
        self.map.len()
    }
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
    pub fn values(&self) -> Vec<T> {
        self.map.keys()
    }
    pub fn clear(&mut self) {
        self.map = OrderedMap::default();
    }
    pub fn slot(&self, i: usize) -> Option<T> {
        self.map.slot(i).map(|(k, _)| k)
    }
    pub fn slot_count(&self) -> usize {
        self.map.slot_count()
    }
}

impl<T: PartialEq + Copy> FromIterator<T> for OrderedSet<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        let mut s = OrderedSet::new();
        for v in iter {
            s.add(v);
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_sort_matches_v8_for_rounded_duplicate_scores() {
        let quaxly = 29.218455882352945;
        let mut options = [(0, 42.), (1, quaxly), (2, 49.), (3, quaxly), (4, quaxly), (5, 11.)];
        sort_short_by(&mut options, |a, b| a.1 + 18. - b.1 - 18. < 0.);
        assert_eq!(options.map(|(id, _)| id), [5, 4, 3, 1, 0, 2]);
    }

    #[test]
    fn rng_matches_engine_ts() {
        // Values from engine.ts seededRandom(2026) in Node.
        let mut r = Rng::new(2026);
        let got: Vec<f64> = (0..3).map(|_| r.next()).collect();
        let expected = include_str!("../parity/data/rng-2026.txt");
        let want: Vec<f64> = expected.split_whitespace().map(|s| s.parse().unwrap()).collect();
        assert_eq!(got, want[..3]);
    }

    #[test]
    fn json_numbers_like_js() {
        assert_eq!(json_number(5.0), "5");
        assert_eq!(json_number(-0.0), "0");
        assert_eq!(json_number(0.1), "0.1");
        assert_eq!(json_number(1e-6), "0.000001");
        assert_eq!(json_number(1.5e-7), "1.5e-7");
        assert_eq!(json_number(1e21), "1e+21");
        assert_eq!(json_number(123456.789), "123456.789");
        assert_eq!(json_number(f64::NAN), "null");
    }

    #[test]
    fn by_stars_defaults() {
        assert_eq!(by_stars(&[1.0, 2.0, 3.0], 2.0, 9.0), 2.0);
        assert_eq!(by_stars(&[1.0, 2.0, 3.0], 4.0, 9.0), 9.0);
        assert_eq!(by_stars(&[1.0, 2.0, 3.0], 0.0, 9.0), 9.0);
    }

    #[test]
    fn js_round_half_up() {
        assert_eq!(round(2.5), 3.0);
        assert_eq!(round(-2.5), -2.0);
        assert_eq!(round(-0.4), 0.0);
    }

    #[test]
    fn map_iteration_semantics() {
        let mut m: OrderedMap<u32, u32> = OrderedMap::new();
        m.set(1, 10);
        m.set(2, 20);
        m.set(3, 30);
        let mut seen = vec![];
        let mut i = 0;
        while i < m.slot_count() {
            if let Some((k, _)) = m.slot(i) {
                seen.push(k);
                if k == 1 {
                    m.delete(2);
                    m.set(4, 40);
                }
            }
            i += 1;
        }
        assert_eq!(seen, vec![1, 3, 4]);
    }
}

#[cfg(test)]
mod pow_tests {
    #[test]
    fn pow_matches_v8_sample() {
        let worker_sample = std::env::var_os("PAC_V8_POW_SAMPLE");
        let default_sample = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("parity/data/pow-sample.bin");
        let sample = worker_sample.as_deref().map(std::path::Path::new).unwrap_or(&default_sample);
        // The original corpus records macOS V8. The Linux worker differs on 356 of its exponents.
        let linux_overrides: std::collections::HashMap<usize, u64> =
            if worker_sample.is_none() && cfg!(all(target_os = "linux", target_arch = "x86_64")) {
                include_str!("../parity/math/linux-x64-pow-overrides.txt").lines().map(|line| {
                    let (index, bits) = line.split_once(' ').unwrap();
                    (index.parse().unwrap(), u64::from_str_radix(bits, 16).unwrap())
                }).collect()
            } else {
                Default::default()
            };
        let bytes = std::fs::read(sample).unwrap();
        assert!(!bytes.is_empty() && bytes.len() % 24 == 0);
        for (index, row) in bytes.chunks_exact(24).enumerate() {
            let read = |i| f64::from_le_bytes(row[i..i + 8].try_into().unwrap());
            let (x, y) = (read(0), read(8));
            let expected = linux_overrides.get(&index).copied().map(f64::from_bits).unwrap_or_else(|| read(16));
            let actual = super::pow(x, y);
            assert!(actual.to_bits() == expected.to_bits() || (actual.is_nan() && expected.is_nan()),
                "Math.pow({x}, {y}): expected {expected:e}, got {actual:e}");
        }
    }
}

/// V8 sorts short arrays by detecting a run and extending it with binary insertion.
/// Comparison order matters for random comparators and non-associative score arithmetic.
pub(crate) fn sort_short_by<T>(items: &mut [T], mut less: impl FnMut(&T, &T) -> bool) {
    if items.len() < 2 {
        return;
    }
    let descending = less(&items[1], &items[0]);
    let mut run = 2;
    while run < items.len() && less(&items[run], &items[run - 1]) == descending {
        run += 1;
    }
    if descending {
        items[..run].reverse();
    }
    for n in run..items.len() {
        let (mut left, mut right) = (0, n);
        while left < right {
            let middle = (left + right) / 2;
            if less(&items[n], &items[middle]) {
                right = middle;
            } else {
                left = middle + 1;
            }
        }
        items[left..=n].rotate_right(1);
    }
}
