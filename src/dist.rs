//! Random number generators of IEEE 1364 (17.9.3): `$random` and the
//! `$dist_*` functions, bit-exact with the standard's reference code (and so
//! with Icarus Verilog).

fn uniform(seed: &mut i32, start: i64, end: i64) -> f64 {
    let d = 0.00000011920928955078125f64;
    if *seed == 0 {
        *seed = 259341593;
    }
    let (a, b) = if start >= end { (0.0, 2147483647.0) } else { (start as f64, end as f64) };
    *seed = seed.wrapping_mul(69069).wrapping_add(1);
    let stemp = ((*seed as u32) >> 9) | 0x3f80_0000;
    let mut c = f32::from_bits(stemp) as f64;
    c += c * d;
    (b - a) * (c - 1.0) + a
}

fn normal(seed: &mut i32, mean: i64, deviation: i64) -> f64 {
    let (mut v1, mut s) = (0.0, 1.0);
    while s >= 1.0 || s == 0.0 {
        v1 = uniform(seed, -1, 1);
        let v2 = uniform(seed, -1, 1);
        s = v1 * v1 + v2 * v2;
    }
    s = v1 * (-2.0 * s.ln() / s).sqrt();
    s * deviation as f64 + mean as f64
}

fn exponential(seed: &mut i32, mean: i64) -> f64 {
    let n = uniform(seed, 0, 1);
    if n != 0.0 {
        -n.ln() * mean as f64
    } else {
        n
    }
}

fn poisson(seed: &mut i32, mean: i64) -> i64 {
    let mut n = 0;
    let p = (-(mean as f64)).exp();
    let mut q = uniform(seed, 0, 1);
    while p < q {
        n += 1;
        q *= uniform(seed, 0, 1);
    }
    n
}

fn chi_square(seed: &mut i32, df: i64) -> f64 {
    let mut x = if df % 2 != 0 {
        let x = normal(seed, 0, 1);
        x * x
    } else {
        0.0
    };
    let mut k = 2;
    while k <= df {
        x += 2.0 * exponential(seed, 1);
        k += 2;
    }
    x
}

fn round(r: f64) -> i64 {
    if r >= 0.0 {
        (r + 0.5) as i64
    } else {
        -((-r + 0.5) as i64)
    }
}

pub fn dist_uniform(seed: &mut i32, start: i64, end: i64) -> i64 {
    if start >= end {
        return start;
    }
    let floor = |r: f64| if r >= 0.0 { r as i64 } else { (r - 1.0) as i64 };
    if end != i32::MAX as i64 {
        let end = end + 1;
        let i = floor(uniform(seed, start, end));
        i.max(start).min(end - 1)
    } else if start != i32::MIN as i64 {
        let start = start - 1;
        let i = floor(uniform(seed, start, end) + 1.0);
        i.max(start + 1).min(end)
    } else {
        let r = (uniform(seed, start, end) + 2147483648.0) / 4294967295.0;
        floor(r * 4294967296.0 - 2147483648.0)
    }
}

pub fn random(seed: &mut i32) -> i32 {
    dist_uniform(seed, i32::MIN as i64, i32::MAX as i64) as i32
}

pub fn dist_normal(seed: &mut i32, mean: i64, sd: i64) -> i64 {
    round(normal(seed, mean, sd))
}

pub fn dist_exponential(seed: &mut i32, mean: i64) -> i64 {
    if mean > 0 {
        round(exponential(seed, mean))
    } else {
        0
    }
}

pub fn dist_poisson(seed: &mut i32, mean: i64) -> i64 {
    if mean > 0 {
        poisson(seed, mean)
    } else {
        0
    }
}

pub fn dist_chi_square(seed: &mut i32, df: i64) -> i64 {
    if df > 0 {
        round(chi_square(seed, df))
    } else {
        0
    }
}

pub fn dist_t(seed: &mut i32, df: i64) -> i64 {
    if df > 0 {
        let chi2 = chi_square(seed, df);
        let root = (chi2 / df as f64).sqrt();
        round(normal(seed, 0, 1) / root)
    } else {
        0
    }
}

pub fn dist_erlang(seed: &mut i32, k: i64, mean: i64) -> i64 {
    if k > 0 {
        let mut x = 1.0;
        for _ in 0..k {
            x *= uniform(seed, 0, 1);
        }
        round(-(mean as f64) * x.ln() / k as f64)
    } else {
        0
    }
}

/// iverilog's $urandom: uniform over [0, 2^32)
pub fn urandom(seed: &mut i32) -> u32 {
    uniform(seed, 0, 1 << 32) as u32
}

/// iverilog's $urandom_range: uniform over [lo, hi]
pub fn urandom_range(seed: &mut i32, lo: i64, hi: i64) -> u32 {
    uniform(seed, lo, hi + 1).floor() as i64 as u32
}
