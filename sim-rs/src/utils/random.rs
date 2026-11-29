//! port of utils/random.ts. Every function consumes exactly the `Math.random()` calls upstream does.
use crate::js::{self, Rng};

// port of utils/random.ts:chance
pub fn chance(rng: &mut Rng, probability: f64, luck: Option<f64>, cap: f64) -> bool {
    if probability == 0.0 {
        return false; // prevent return true if 100% luck and 0 probability
    }
    rng.next() < js::at_most(cap, js::pow(probability, 1.0 - luck.unwrap_or(0.0) / 100.0))
}

// port of utils/random.ts:randomBetween
pub fn random_between(rng: &mut Rng, min: f64, max: f64) -> f64 {
    js::floor(rng.next() * (max - min + 1.0) + min)
}

// port of utils/random.ts:pickRandomIn (always consumes one call, even on an empty list)
pub fn pick_random_in<T: Clone>(rng: &mut Rng, list: &[T]) -> Option<T> {
    let i = js::floor(rng.next() * list.len() as f64);
    list.get(i as usize).cloned()
}

// port of utils/random.ts:shuffleArray (Durstenfeld, in place)
pub fn shuffle_array<T>(rng: &mut Rng, array: &mut [T]) {
    let mut i = array.len() as i64 - 1;
    while i > 0 {
        let j = js::floor(rng.next() * (i + 1) as f64) as usize;
        array.swap(i as usize, j);
        i -= 1;
    }
}

// port of utils/random.ts:pickNRandomIn
pub fn pick_n_random_in<T: Clone>(rng: &mut Rng, array: &[T], number: usize) -> Vec<T> {
    let mut options = array.to_vec();
    shuffle_array(rng, &mut options);
    let mut selection = vec![];
    while selection.len() < number && !options.is_empty() {
        selection.push(options.pop().unwrap());
    }
    selection
}

// port of utils/random.ts:randomWeighted (weights in insertion order)
pub fn random_weighted<T: Clone>(rng: &mut Rng, weights: &[(T, f64)], total_weight: Option<f64>, ap: f64, ap_scaling: f64, luck: f64) -> Option<T> {
    let total = total_weight.unwrap_or_else(|| weights.iter().map(|(_, w)| *w).sum());
    let mut random = rng.next() * total * (1.0 + ap * (ap_scaling / 100.0)) * (1.0 + luck / 100.0);
    for (item, weight) in weights {
        random -= *weight;
        if random < 0.0 {
            return Some(item.clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shuffle_consumes_len_minus_one() {
        let mut r = Rng::new(1);
        let mut v = vec![1, 2, 3, 4, 5];
        shuffle_array(&mut r, &mut v);
        assert_eq!(r.calls, 4);
        let mut sorted = v.clone();
        sorted.sort();
        assert_eq!(sorted, vec![1, 2, 3, 4, 5]);
    }
    #[test]
    fn pick_on_empty_consumes() {
        let mut r = Rng::new(1);
        let v: Vec<i32> = vec![];
        assert_eq!(pick_random_in(&mut r, &v), None);
        assert_eq!(r.calls, 1);
    }
    #[test]
    fn chance_zero_consumes_nothing() {
        let mut r = Rng::new(1);
        assert!(!chance(&mut r, 0.0, Some(50.0), 1.0));
        assert_eq!(r.calls, 0);
    }
}
