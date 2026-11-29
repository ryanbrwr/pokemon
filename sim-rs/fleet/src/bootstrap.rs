// CPython _random.Random: init_by_array([seed]) and 53-bit random() used by random.choices.
pub struct Random {
    state: [u32; 624],
    index: usize,
}
impl Random {
    pub fn new(seed: u32) -> Self {
        let mut s = Self {
            state: [0; 624],
            index: 624,
        };
        s.state[0] = 19650218;
        for i in 1..624 {
            let prev = s.state[i - 1];
            s.state[i] = 1812433253u32
                .wrapping_mul(prev ^ (prev >> 30))
                .wrapping_add(i as u32);
        }
        let mut i = 1;
        for _ in 0..624 {
            let prev = s.state[i - 1];
            s.state[i] =
                (s.state[i] ^ (prev ^ (prev >> 30)).wrapping_mul(1664525)).wrapping_add(seed);
            i += 1;
            if i >= 624 {
                s.state[0] = s.state[623];
                i = 1;
            }
        }
        for _ in 0..623 {
            let prev = s.state[i - 1];
            s.state[i] = (s.state[i] ^ (prev ^ (prev >> 30)).wrapping_mul(1566083941))
                .wrapping_sub(i as u32);
            i += 1;
            if i >= 624 {
                s.state[0] = s.state[623];
                i = 1;
            }
        }
        s.state[0] = 0x80000000;
        s
    }
    fn word(&mut self) -> u32 {
        if self.index == 624 {
            for k in 0..624 {
                let y = (self.state[k] & 0x80000000) | (self.state[(k + 1) % 624] & 0x7fffffff);
                self.state[k] = self.state[(k + 397) % 624]
                    ^ (y >> 1)
                    ^ if y & 1 == 1 { 0x9908b0df } else { 0 };
            }
            self.index = 0;
        }
        let mut y = self.state[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c5680;
        y ^= (y << 15) & 0xefc60000;
        y ^ (y >> 18)
    }
    pub fn random(&mut self) -> f64 {
        let a = self.word() >> 5;
        let b = self.word() >> 6;
        (a as f64 * 67108864. + b as f64) / 9007199254740992.
    }
}
/// Python random.sample(range(population),k) uses the pool algorithm for these
/// holdout sizes, and rejection of previously chosen indices for small samples.
impl Random {
    pub fn sample(&mut self, population: usize, k: usize) -> Vec<usize> {
        let mut picks = vec![];
        let mut setsize = 21;
        if k > 5 {
            let mut bound = 1;
            while bound < k * 3 {
                bound *= 4;
            }
            setsize += bound;
        }
        if population <= setsize {
            let mut pool = (0..population).collect::<Vec<_>>();
            for i in 0..k {
                let pos = self.below(population - i);
                picks.push(pool[pos]);
                pool[pos] = pool[population - i - 1];
            }
        } else {
            let mut selected = std::collections::HashSet::new();
            while picks.len() < k {
                let pos = self.below(population);
                if selected.insert(pos) {
                    picks.push(pos);
                }
            }
        }
        picks
    }
    pub fn below(&mut self, n: usize) -> usize {
        let bits = usize::BITS - n.leading_zeros();
        loop {
            let x = (self.word() >> (32 - bits)) as usize;
            if x < n {
                return x;
            }
        }
    }
}
pub fn sample(population: usize, k: usize, seed: u32) -> Vec<usize> {
    Random::new(seed).sample(population, k)
}

pub fn interval(
    values: &[f64],
    seed: u32,
    count: usize,
    low: usize,
    high: usize,
) -> (f64, Option<f64>, Option<f64>) {
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    if values.len() < 2 {
        return (mean, None, None);
    }
    let boot = means(values, seed, count);
    (mean, Some(boot[low]), Some(boot[high]))
}

pub fn means(values: &[f64], seed: u32, count: usize) -> Vec<f64> {
    let mut r = Random::new(seed);
    let n = values.len();
    let mut boot = Vec::with_capacity(count);
    for _ in 0..count {
        let mut sum = 0.;
        for _ in 0..n {
            let i = (r.random() * n as f64) as usize;
            sum += values[i];
        }
        boot.push(sum / n as f64);
    }
    boot.sort_unstable_by(f64::total_cmp);
    boot
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cpython_benchmark_seeds_and_quantiles() {
        let mut rng = Random::new(88831);
        let expected = [1818122350, 1423007245, 3775907383, 3491973111];
        assert_eq!(std::array::from_fn::<_, 4, _>(|_| rng.word()), expected);
        assert_eq!(
            interval(
                &[0.125, 0.3125, 0.34375, 0.40625, 0.875, 1.0],
                88831,
                12000,
                300,
                11700
            ),
            (
                0.5104166666666666,
                Some(0.2760416666666667),
                Some(0.7604166666666666)
            )
        );
    }
}
/// Mirrored seed resampling within each fixed opponent, as in compare-league.py.
pub fn stratified_interval(groups: &[Vec<f64>]) -> (f64, [f64; 2]) {
    let avg = |r: &[f64]| r.iter().sum::<f64>() / r.len() as f64;
    let mean = groups.iter().map(|v| avg(v)).sum::<f64>() / groups.len() as f64;
    let mut rng = Random::new(88831);
    let mut boot: Vec<_> = (0..12000)
        .map(|_| {
            groups
                .iter()
                .map(|g| {
                    let n = g.len();
                    (0..n)
                        .map(|_| g[(rng.random() * n as f64) as usize])
                        .sum::<f64>()
                        / n as f64
                })
                .sum::<f64>()
                / groups.len() as f64
        })
        .collect();
    boot.sort_by(f64::total_cmp);
    (mean, [boot[300], boot[11700]])
}
