//! A small deterministic PRNG for the fuzzers: xoshiro256** seeded through
//! splitmix64, with the few helpers the generators need (modelled on
//! Python's `random`: `randint` is inclusive, `random` is in [0, 1)).

pub struct Rng {
    s: [u64; 4],
}

impl Rng {
    pub fn new(seed: u64) -> Rng {
        let mut x = seed;
        let mut next = || {
            x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = x;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        };
        Rng {
            s: [next(), next(), next(), next()],
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        let s = &mut self.s;
        let r = s[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        r
    }

    /// uniform in [0, n), n > 0 (rejection sampling: no modulo bias)
    pub fn below(&mut self, n: u64) -> u64 {
        assert!(n > 0, "Rng::below(0)");
        let zone = u64::MAX - (u64::MAX - n + 1) % n;
        loop {
            let v = self.next_u64();
            if v <= zone {
                return v % n;
            }
        }
    }

    /// uniform in [a, b] (both included)
    pub fn randint(&mut self, a: i64, b: i64) -> i64 {
        assert!(a <= b, "Rng::randint({a}, {b})");
        let span = (b as i128 - a as i128 + 1) as u64;
        (a as i128 + self.below(span) as i128) as i64
    }

    /// uniform in [0, n), as usize
    pub fn index(&mut self, n: usize) -> usize {
        self.below(n as u64) as usize
    }

    /// uniform in [0, 1)
    pub fn random(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
    }

    /// uniform in [a, b)
    pub fn uniform(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.random()
    }

    /// `k` random bits (k <= 128)
    pub fn bits(&mut self, k: u32) -> u128 {
        assert!(k <= 128);
        if k == 0 {
            return 0;
        }
        let v = (self.next_u64() as u128) << 64 | self.next_u64() as u128;
        v >> (128 - k)
    }

    /// a random element (the slice must not be empty)
    pub fn choice<T: Clone>(&mut self, xs: &[T]) -> T {
        xs[self.index(xs.len())].clone()
    }

    /// a random character of `s`
    pub fn char_of(&mut self, s: &str) -> char {
        let cs: Vec<char> = s.chars().collect();
        cs[self.index(cs.len())]
    }

    /// `k` distinct elements in random order (k <= xs.len())
    pub fn sample<T: Clone>(&mut self, xs: &[T], k: usize) -> Vec<T> {
        let mut v = xs.to_vec();
        for i in 0..k {
            let j = i + self.index(v.len() - i);
            v.swap(i, j);
        }
        v.truncate(k);
        v
    }
}

/// all-ones of `w` bits (w <= 128)
pub fn mask(w: u32) -> u128 {
    if w >= 128 {
        u128::MAX
    } else {
        (1u128 << w) - 1
    }
}
