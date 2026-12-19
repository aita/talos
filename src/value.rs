//! 4-state values.
//!
//! A value is a pair of bit planes (a, b): 00 = 0, 10 = 1, 01 = z, 11 = x.
//! The width is not stored in the value; every operation takes it from the
//! (statically sized) expression.  Values of width <= 64 are `N`, wider are `W`
//! with little-endian 64-bit words.  Bits above the width are always zero.

use num_bigint::{BigInt, BigUint, Sign};
use num_traits::{One, Signed, ToPrimitive, Zero};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum V {
    N(u64, u64),
    W(Box<[u64]>, Box<[u64]>),
}

#[inline]
pub fn mask(w: u32) -> u64 {
    if w >= 64 {
        !0
    } else {
        (1u64 << w) - 1
    }
}

#[inline]
pub fn nwords(w: u32) -> usize {
    ((w as usize) + 63) / 64
}

#[inline]
pub fn sext(x: u64, w: u32) -> i64 {
    if w >= 64 {
        x as i64
    } else if w == 0 {
        0
    } else {
        ((x << (64 - w)) as i64) >> (64 - w)
    }
}

fn top_mask(w: u32) -> u64 {
    let r = w % 64;
    if r == 0 {
        !0
    } else {
        (1u64 << r) - 1
    }
}

impl V {
    #[inline]
    pub fn zero(w: u32) -> V {
        if w <= 64 {
            V::N(0, 0)
        } else {
            let n = nwords(w);
            V::W(vec![0; n].into(), vec![0; n].into())
        }
    }
    pub fn xall(w: u32) -> V {
        if w <= 64 {
            V::N(mask(w), mask(w))
        } else {
            let mut a = vec![!0u64; nwords(w)];
            *a.last_mut().unwrap() = top_mask(w);
            V::W(a.clone().into(), a.into())
        }
    }
    pub fn zall(w: u32) -> V {
        if w <= 64 {
            V::N(0, mask(w))
        } else {
            let mut a = vec![!0u64; nwords(w)];
            *a.last_mut().unwrap() = top_mask(w);
            V::W(vec![0; nwords(w)].into(), a.into())
        }
    }
    pub fn ones(w: u32) -> V {
        if w <= 64 {
            V::N(mask(w), 0)
        } else {
            let mut a = vec![!0u64; nwords(w)];
            *a.last_mut().unwrap() = top_mask(w);
            V::W(a.into(), vec![0; nwords(w)].into())
        }
    }
    #[inline]
    pub fn from_u64(w: u32, x: u64) -> V {
        if w <= 64 {
            V::N(x & mask(w), 0)
        } else {
            let mut a = vec![0u64; nwords(w)];
            a[0] = x;
            V::W(a.into(), vec![0; nwords(w)].into())
        }
    }
    /// from a signed integer, sign-extended to w
    pub fn from_i64(w: u32, x: i64) -> V {
        if w <= 64 {
            V::N((x as u64) & mask(w), 0)
        } else {
            let fill = if x < 0 { !0 } else { 0 };
            let mut a = vec![fill; nwords(w)];
            a[0] = x as u64;
            *a.last_mut().unwrap() &= top_mask(w);
            V::W(a.into(), vec![0; nwords(w)].into())
        }
    }
    pub fn from_words(w: u32, a: &[u64], b: &[u64]) -> V {
        if w <= 64 {
            V::N(a.first().copied().unwrap_or(0) & mask(w), b.first().copied().unwrap_or(0) & mask(w))
        } else {
            let n = nwords(w);
            let mut aa = vec![0u64; n];
            let mut bb = vec![0u64; n];
            for i in 0..n {
                aa[i] = a.get(i).copied().unwrap_or(0);
                bb[i] = b.get(i).copied().unwrap_or(0);
            }
            aa[n - 1] &= top_mask(w);
            bb[n - 1] &= top_mask(w);
            V::W(aa.into(), bb.into())
        }
    }
    pub fn from_big(w: u32, a: &BigUint, b: &BigUint) -> V {
        let wa = a.to_u64_digits();
        let wb = b.to_u64_digits();
        V::from_words(w, &wa, &wb)
    }
    pub fn a_big(&self) -> BigUint {
        match self {
            V::N(a, _) => BigUint::from(*a),
            V::W(a, _) => BigUint::from_slice(&to_u32s(a)),
        }
    }
    #[inline]
    pub fn has_xz(&self) -> bool {
        match self {
            V::N(_, b) => *b != 0,
            V::W(_, b) => b.iter().any(|x| *x != 0),
        }
    }
    /// low 64 bits of the a-plane
    #[inline]
    pub fn lo(&self) -> u64 {
        match self {
            V::N(a, _) => *a,
            V::W(a, _) => a[0],
        }
    }
    pub fn a_word(&self, i: usize) -> u64 {
        match self {
            V::N(a, _) => {
                if i == 0 {
                    *a
                } else {
                    0
                }
            }
            V::W(a, _) => a.get(i).copied().unwrap_or(0),
        }
    }
    pub fn b_word(&self, i: usize) -> u64 {
        match self {
            V::N(_, b) => {
                if i == 0 {
                    *b
                } else {
                    0
                }
            }
            V::W(_, b) => b.get(i).copied().unwrap_or(0),
        }
    }
    /// bits of the a/b planes as word vectors of the given width
    pub fn words(&self, w: u32) -> (Vec<u64>, Vec<u64>) {
        let n = nwords(w).max(1);
        let mut a = vec![0; n];
        let mut b = vec![0; n];
        for i in 0..n {
            a[i] = self.a_word(i);
            b[i] = self.b_word(i);
        }
        (a, b)
    }
    pub fn bit(&self, i: u32) -> (bool, bool) {
        let wi = (i / 64) as usize;
        let s = i % 64;
        ((self.a_word(wi) >> s) & 1 == 1, (self.b_word(wi) >> s) & 1 == 1)
    }
    /// value as an unsigned integer if it has no x/z and fits in u64 (upper bits zero)
    pub fn to_u64(&self) -> Option<u64> {
        match self {
            V::N(a, b) => {
                if *b == 0 {
                    Some(*a)
                } else {
                    None
                }
            }
            V::W(a, b) => {
                if b.iter().any(|x| *x != 0) || a[1..].iter().any(|x| *x != 0) {
                    None
                } else {
                    Some(a[0])
                }
            }
        }
    }
    /// truthiness: Some(true/false) or None for x
    pub fn truth(&self) -> Option<bool> {
        match self {
            V::N(a, b) => {
                if a & !b != 0 {
                    Some(true)
                } else if *b != 0 {
                    None
                } else {
                    Some(false)
                }
            }
            V::W(a, b) => {
                if a.iter().zip(b.iter()).any(|(a, b)| a & !b != 0) {
                    Some(true)
                } else if b.iter().any(|x| *x != 0) {
                    None
                } else {
                    Some(false)
                }
            }
        }
    }
    #[inline]
    pub fn is_true(&self) -> bool {
        self.truth() == Some(true)
    }
    /// replace x/z bits by 0 (2-state conversion)
    pub fn two_state(&self) -> V {
        match self {
            V::N(a, b) => V::N(a & !b, 0),
            V::W(a, b) => {
                let aa: Vec<u64> = a.iter().zip(b.iter()).map(|(a, b)| a & !b).collect();
                V::W(aa.into(), vec![0; b.len()].into())
            }
        }
    }
    pub fn bool1(b: bool) -> V {
        V::N(b as u64, 0)
    }
    pub fn x1() -> V {
        V::N(1, 1)
    }
}

fn to_u32s(w: &[u64]) -> Vec<u32> {
    let mut out = Vec::with_capacity(w.len() * 2);
    for x in w {
        out.push(*x as u32);
        out.push((*x >> 32) as u32);
    }
    out
}

// ------------------------------------------------------------------ width conversion

/// Resize a value of width `from` (signedness `s`) to width `to`.
pub fn ext(v: &V, from: u32, to: u32, s: bool) -> V {
    if from == to {
        return v.clone();
    }
    if to <= 64 && from <= 64 {
        if let V::N(a, b) = v {
            if to < from {
                return V::N(a & mask(to), b & mask(to));
            }
            // widening
            let sa = s && (a >> (from - 1)) & 1 == 1;
            let sb = s && (b >> (from - 1)) & 1 == 1;
            let hi = mask(to) & !mask(from);
            return V::N(if sa { a | hi } else { *a }, if sb { b | hi } else { *b });
        }
    }
    let (mut a, mut b) = v.words(from);
    let n = nwords(to).max(1);
    let fill_a = s && from > 0 && v.bit(from - 1).0;
    let fill_b = s && from > 0 && v.bit(from - 1).1;
    if to > from {
        // fill bits from..to
        a.resize(n, 0);
        b.resize(n, 0);
        if fill_a || fill_b {
            for i in from..to {
                let wi = (i / 64) as usize;
                let m = 1u64 << (i % 64);
                if fill_a {
                    a[wi] |= m;
                }
                if fill_b {
                    b[wi] |= m;
                }
            }
        }
    }
    V::from_words(to, &a, &b)
}

// ------------------------------------------------------------------ bitwise

pub fn not(w: u32, v: &V) -> V {
    match v {
        V::N(a, b) => V::N(!a & !b & mask(w) | b, *b),
        V::W(a, b) => {
            let n = a.len();
            let mut aa = vec![0; n];
            for i in 0..n {
                aa[i] = (!a[i] & !b[i]) | b[i];
            }
            aa[n - 1] &= top_mask(w);
            V::W(aa.into(), b.clone())
        }
    }
}

fn zip_words(w: u32, x: &V, y: &V, f: impl Fn(u64, u64, u64, u64) -> (u64, u64)) -> V {
    match (x, y) {
        (V::N(a1, b1), V::N(a2, b2)) => {
            let (a, b) = f(*a1, *b1, *a2, *b2);
            V::N(a & mask(w), b & mask(w))
        }
        _ => {
            let n = nwords(w);
            let mut aa = vec![0; n];
            let mut bb = vec![0; n];
            for i in 0..n {
                let (a, b) = f(x.a_word(i), x.b_word(i), y.a_word(i), y.b_word(i));
                aa[i] = a;
                bb[i] = b;
            }
            V::from_words(w, &aa, &bb)
        }
    }
}

pub fn and(w: u32, x: &V, y: &V) -> V {
    zip_words(w, x, y, |a1, b1, a2, b2| {
        // result is 0 where either is a known 0
        let z1 = !a1 & !b1;
        let z2 = !a2 & !b2;
        let one = a1 & !b1 & a2 & !b2;
        let zero = z1 | z2;
        let unk = !(zero | one);
        (one | unk, unk)
    })
}
pub fn or(w: u32, x: &V, y: &V) -> V {
    zip_words(w, x, y, |a1, b1, a2, b2| {
        let o1 = a1 & !b1;
        let o2 = a2 & !b2;
        let one = o1 | o2;
        let zero = !a1 & !b1 & !a2 & !b2;
        let unk = !(zero | one);
        (one | unk, unk)
    })
}
pub fn xor(w: u32, x: &V, y: &V) -> V {
    zip_words(w, x, y, |a1, b1, a2, b2| {
        let unk = b1 | b2;
        ((a1 ^ a2) | unk, unk)
    })
}
pub fn xnor(w: u32, x: &V, y: &V) -> V {
    zip_words(w, x, y, |a1, b1, a2, b2| {
        let unk = b1 | b2;
        (!(a1 ^ a2) | unk, unk)
    })
}

// ------------------------------------------------------------------ arithmetic

pub fn add(w: u32, x: &V, y: &V) -> V {
    match (x, y) {
        (V::N(a1, 0), V::N(a2, 0)) => V::N(a1.wrapping_add(*a2) & mask(w), 0),
        _ if x.has_xz() || y.has_xz() => V::xall(w),
        _ => {
            let n = nwords(w);
            let mut out = vec![0; n];
            let mut c = 0u64;
            for i in 0..n {
                let (s1, c1) = x.a_word(i).overflowing_add(y.a_word(i));
                let (s2, c2) = s1.overflowing_add(c);
                out[i] = s2;
                c = (c1 as u64) + (c2 as u64);
            }
            V::from_words(w, &out, &[])
        }
    }
}

pub fn sub(w: u32, x: &V, y: &V) -> V {
    match (x, y) {
        (V::N(a1, 0), V::N(a2, 0)) => V::N(a1.wrapping_sub(*a2) & mask(w), 0),
        _ if x.has_xz() || y.has_xz() => V::xall(w),
        _ => {
            let n = nwords(w);
            let mut out = vec![0; n];
            let mut br = 0u64;
            for i in 0..n {
                let (s1, b1) = x.a_word(i).overflowing_sub(y.a_word(i));
                let (s2, b2) = s1.overflowing_sub(br);
                out[i] = s2;
                br = (b1 as u64) + (b2 as u64);
            }
            V::from_words(w, &out, &[])
        }
    }
}

pub fn neg(w: u32, x: &V) -> V {
    sub(w, &V::zero(w), x)
}

fn to_bigint(w: u32, v: &V, s: bool) -> BigInt {
    let u = v.a_big();
    if s && w > 0 && u.bit((w - 1) as u64) {
        BigInt::from_biguint(Sign::Plus, u) - (BigInt::one() << w)
    } else {
        BigInt::from_biguint(Sign::Plus, u)
    }
}

fn from_bigint(w: u32, x: &BigInt) -> V {
    let m = BigInt::one() << w;
    let mut r = x % &m;
    if r.is_negative() {
        r += &m;
    }
    V::from_big(w, &r.to_biguint().unwrap(), &BigUint::zero())
}

pub fn mul(w: u32, x: &V, y: &V) -> V {
    match (x, y) {
        (V::N(a1, 0), V::N(a2, 0)) => V::N(a1.wrapping_mul(*a2) & mask(w), 0),
        _ if x.has_xz() || y.has_xz() => V::xall(w),
        _ => from_bigint(w, &(to_bigint(w, x, false) * to_bigint(w, y, false))),
    }
}

pub fn div(w: u32, s: bool, x: &V, y: &V) -> V {
    if x.has_xz() || y.has_xz() {
        return V::xall(w);
    }
    match (x, y) {
        (V::N(a1, _), V::N(a2, _)) => {
            if *a2 == 0 {
                return V::xall(w);
            }
            if s {
                let q = sext(*a1, w).wrapping_div(sext(*a2, w));
                V::N((q as u64) & mask(w), 0)
            } else {
                V::N(a1 / a2, 0)
            }
        }
        _ => {
            let d = to_bigint(w, y, s);
            if d.is_zero() {
                return V::xall(w);
            }
            from_bigint(w, &(to_bigint(w, x, s) / d))
        }
    }
}

pub fn rem(w: u32, s: bool, x: &V, y: &V) -> V {
    if x.has_xz() || y.has_xz() {
        return V::xall(w);
    }
    match (x, y) {
        (V::N(a1, _), V::N(a2, _)) => {
            if *a2 == 0 {
                return V::xall(w);
            }
            if s {
                let q = sext(*a1, w).wrapping_rem(sext(*a2, w));
                V::N((q as u64) & mask(w), 0)
            } else {
                V::N(a1 % a2, 0)
            }
        }
        _ => {
            let d = to_bigint(w, y, s);
            if d.is_zero() {
                return V::xall(w);
            }
            from_bigint(w, &(to_bigint(w, x, s) % d))
        }
    }
}

/// x ** y ; x has width w (signedness s), y self-determined (yw, ys)
pub fn pow(w: u32, s: bool, x: &V, yw: u32, ys: bool, y: &V) -> V {
    if x.has_xz() || y.has_xz() {
        return V::xall(w);
    }
    let base = to_bigint(w, x, s);
    let e = to_bigint(yw, y, ys);
    if e.is_negative() {
        // 1800 table 11-4
        if base.is_zero() {
            return V::xall(w);
        }
        if base == BigInt::one() {
            return V::from_u64(w, 1);
        }
        if base == -BigInt::one() {
            let odd = (&e % 2u32) != BigInt::zero();
            return from_bigint(w, &if odd { -BigInt::one() } else { BigInt::one() });
        }
        return V::zero(w);
    }
    // modular exponentiation by squaring
    let m = BigInt::one() << w;
    let mut result = BigInt::one();
    let mut b = ((base % &m) + &m) % &m;
    let mut e = e.to_biguint().unwrap();
    while !e.is_zero() {
        if e.bit(0) {
            result = (result * &b) % &m;
        }
        b = (&b * &b) % &m;
        e >>= 1;
    }
    from_bigint(w, &result)
}

// ------------------------------------------------------------------ shifts

/// shift amount as u64, None if x/z
fn shamt(v: &V) -> Option<u64> {
    if v.has_xz() {
        return None;
    }
    match v {
        V::N(a, _) => Some(*a),
        V::W(a, _) => {
            if a[1..].iter().any(|x| *x != 0) {
                Some(u64::MAX)
            } else {
                Some(a[0])
            }
        }
    }
}

pub fn shl(w: u32, x: &V, y: &V) -> V {
    let k = match shamt(y) {
        Some(k) => k,
        None => return V::xall(w),
    };
    if k >= w as u64 {
        return V::zero(w);
    }
    let k = k as u32;
    match x {
        V::N(a, b) => V::N((a << k) & mask(w), (b << k) & mask(w)),
        V::W(..) => {
            let (a, b) = x.words(w);
            V::from_words(w, &shl_words(&a, k), &shl_words(&b, k))
        }
    }
}

fn shl_words(a: &[u64], k: u32) -> Vec<u64> {
    let n = a.len();
    let ws = (k / 64) as usize;
    let bs = k % 64;
    let mut out = vec![0; n];
    for i in (ws..n).rev() {
        let src = i - ws;
        let mut v = a[src] << bs;
        if bs > 0 && src > 0 {
            v |= a[src - 1] >> (64 - bs);
        }
        out[i] = v;
    }
    out
}

fn shr_words(a: &[u64], k: u32, fill: bool) -> Vec<u64> {
    let n = a.len();
    let ws = (k / 64) as usize;
    let bs = k % 64;
    let mut out = vec![if fill { !0 } else { 0 }; n];
    for i in 0..n {
        let src = i + ws;
        if src >= n {
            break;
        }
        let mut v = a[src] >> bs;
        if bs > 0 {
            let next = if src + 1 < n { a[src + 1] } else if fill { !0 } else { 0 };
            v |= next << (64 - bs);
        } else if false {
        }
        out[i] = v;
    }
    out
}

pub fn shr(w: u32, x: &V, y: &V) -> V {
    let k = match shamt(y) {
        Some(k) => k,
        None => return V::xall(w),
    };
    if k >= w as u64 {
        return V::zero(w);
    }
    let k = k as u32;
    match x {
        V::N(a, b) => V::N(a >> k, b >> k),
        V::W(..) => {
            let (a, b) = x.words(w);
            V::from_words(w, &shr_words(&a, k, false), &shr_words(&b, k, false))
        }
    }
}

/// arithmetic shift right when s, else logical
pub fn ashr(w: u32, s: bool, x: &V, y: &V) -> V {
    if !s {
        return shr(w, x, y);
    }
    let k = match shamt(y) {
        Some(k) => k,
        None => return V::xall(w),
    };
    let (sa, sb) = if w > 0 { x.bit(w - 1) } else { (false, false) };
    let k = std::cmp::min(k, w as u64) as u32;
    match x {
        V::N(a, b) => {
            let fill = |v: u64, s: bool| {
                if k >= 64 {
                    if s {
                        !0
                    } else {
                        0
                    }
                } else {
                    let r = v >> k;
                    if s {
                        r | (mask(w) & !(mask(w) >> k))
                    } else {
                        r
                    }
                }
            };
            V::N(fill(*a, sa) & mask(w), fill(*b, sb) & mask(w))
        }
        V::W(..) => {
            // sign-extend into full words then shift
            let ext_a = ext(&V::from_words(w, &x.words(w).0, &[]), w, nwords(w) as u32 * 64, true);
            let ext_b = ext(&V::from_words(w, &x.words(w).1, &[]), w, nwords(w) as u32 * 64, true);
            let (ea, _) = ext_a.words(nwords(w) as u32 * 64);
            let (eb, _) = ext_b.words(nwords(w) as u32 * 64);
            V::from_words(w, &shr_words(&ea, k, sa), &shr_words(&eb, k, sb))
        }
    }
}

// ------------------------------------------------------------------ comparison

/// logical equality; None = x
pub fn eq(w: u32, x: &V, y: &V) -> Option<bool> {
    match (x, y) {
        (V::N(a1, 0), V::N(a2, 0)) => Some(a1 == a2),
        _ => {
            let n = nwords(w).max(1);
            // a known differing bit makes the result 0 even with x elsewhere
            let mut unk = false;
            for i in 0..n {
                let (a1, b1, a2, b2) = (x.a_word(i), x.b_word(i), y.a_word(i), y.b_word(i));
                let known = !(b1 | b2);
                if (a1 ^ a2) & known != 0 {
                    return Some(false);
                }
                if b1 | b2 != 0 {
                    unk = true;
                }
            }
            if unk {
                None
            } else {
                Some(true)
            }
        }
    }
}

/// case equality (===)
pub fn ceq(w: u32, x: &V, y: &V) -> bool {
    let n = nwords(w).max(1);
    (0..n).all(|i| x.a_word(i) == y.a_word(i) && x.b_word(i) == y.b_word(i))
}

/// wildcard equality (==?): x/z bits in y are don't-care
pub fn weq(w: u32, x: &V, y: &V) -> Option<bool> {
    let n = nwords(w).max(1);
    let mut unk = false;
    for i in 0..n {
        let care = !y.b_word(i);
        let (a1, b1, a2) = (x.a_word(i), x.b_word(i), y.a_word(i));
        if (a1 ^ a2) & care & !b1 != 0 {
            return Some(false);
        }
        if b1 & care != 0 {
            unk = true;
        }
    }
    if unk {
        None
    } else {
        Some(true)
    }
}

/// x < y ; None = x
pub fn lt(w: u32, s: bool, x: &V, y: &V) -> Option<bool> {
    if x.has_xz() || y.has_xz() {
        return None;
    }
    Some(match (x, y) {
        (V::N(a1, _), V::N(a2, _)) => {
            if s {
                sext(*a1, w) < sext(*a2, w)
            } else {
                a1 < a2
            }
        }
        _ => to_bigint(w, x, s) < to_bigint(w, y, s),
    })
}

pub fn opt1(r: Option<bool>) -> V {
    match r {
        Some(b) => V::bool1(b),
        None => V::x1(),
    }
}

// ------------------------------------------------------------------ reductions

pub fn red_and(w: u32, x: &V) -> Option<bool> {
    let n = nwords(w).max(1);
    let mut unk = false;
    for i in 0..n {
        let m = if i == n - 1 { top_mask(w) } else { !0 };
        let (a, b) = (x.a_word(i), x.b_word(i));
        if !a & !b & m != 0 {
            return Some(false);
        }
        if b & m != 0 {
            unk = true;
        }
    }
    if unk {
        None
    } else {
        Some(true)
    }
}
pub fn red_or(w: u32, x: &V) -> Option<bool> {
    let n = nwords(w).max(1);
    let mut unk = false;
    for i in 0..n {
        let (a, b) = (x.a_word(i), x.b_word(i));
        if a & !b != 0 {
            return Some(true);
        }
        if b != 0 {
            unk = true;
        }
    }
    let _ = w;
    if unk {
        None
    } else {
        Some(false)
    }
}
pub fn red_xor(w: u32, x: &V) -> Option<bool> {
    if x.has_xz() {
        return None;
    }
    let n = nwords(w).max(1);
    let mut p = 0u32;
    for i in 0..n {
        p += x.a_word(i).count_ones();
    }
    Some(p % 2 == 1)
}

pub fn popcount(w: u32, x: &V) -> u64 {
    let n = nwords(w).max(1);
    (0..n).map(|i| (x.a_word(i) & !x.b_word(i)).count_ones() as u64).sum()
}

// ------------------------------------------------------------------ bit fields

/// Extract `n` bits starting at bit `lo` of a value of width `w`.
/// Bits outside [0, w) read as x.
pub fn get_bits(v: &V, w: u32, lo: i64, n: u32) -> V {
    if lo >= 0 && (lo as u64) + (n as u64) <= w as u64 {
        let lo = lo as u32;
        if let V::N(a, b) = v {
            return V::N((a >> lo) & mask(n), (b >> lo) & mask(n));
        }
        if n <= 64 {
            let wi = (lo / 64) as usize;
            let s = lo % 64;
            let get = |f: &dyn Fn(usize) -> u64| {
                let mut x = f(wi) >> s;
                if s > 0 && s + n > 64 {
                    x |= f(wi + 1) << (64 - s);
                }
                x & mask(n)
            };
            return V::N(get(&|i| v.a_word(i)), get(&|i| v.b_word(i)));
        }
        let (a, b) = v.words(w);
        return V::from_words(n, &shr_words(&a, lo, false), &shr_words(&b, lo, false));
    }
    // partially out of range: bit by bit
    let mut a = vec![0u64; nwords(n).max(1)];
    let mut b = vec![0u64; nwords(n).max(1)];
    for i in 0..n {
        let src = lo + i as i64;
        let (ba, bb) = if src >= 0 && src < w as i64 { v.bit(src as u32) } else { (true, true) };
        if ba {
            a[(i / 64) as usize] |= 1 << (i % 64);
        }
        if bb {
            b[(i / 64) as usize] |= 1 << (i % 64);
        }
    }
    V::from_words(n, &a, &b)
}

/// Write `n` bits of `x` into `v` (width w) at bit `lo`; out-of-range bits are dropped.
pub fn set_bits(v: &mut V, w: u32, lo: i64, n: u32, x: &V) {
    if lo >= 0 && (lo as u64) + (n as u64) <= w as u64 {
        if let (V::N(a, b), V::N(xa, xb)) = (&mut *v, x) {
            let lo = lo as u32;
            let m = mask(n) << lo;
            *a = (*a & !m) | ((xa << lo) & m);
            *b = (*b & !m) | ((xb << lo) & m);
            return;
        }
    }
    let (mut a, mut b) = v.words(w);
    for i in 0..n {
        let dst = lo + i as i64;
        if dst < 0 || dst >= w as i64 {
            continue;
        }
        let (ba, bb) = x.bit(i);
        let wi = (dst / 64) as usize;
        let m = 1u64 << (dst % 64);
        if ba {
            a[wi] |= m
        } else {
            a[wi] &= !m
        }
        if bb {
            b[wi] |= m
        } else {
            b[wi] &= !m
        }
    }
    *v = V::from_words(w, &a, &b);
}

/// Concatenate parts given most-significant first.
pub fn concat(parts: &[(V, u32)], total: u32) -> V {
    if total <= 64 {
        let mut a = 0u64;
        let mut b = 0u64;
        for (v, w) in parts {
            let (pa, pb) = match v {
                V::N(a, b) => (*a, *b),
                V::W(a, b) => (a[0], b[0]),
            };
            a = if *w >= 64 { pa } else { (a << w) | pa };
            b = if *w >= 64 { pb } else { (b << w) | pb };
        }
        return V::N(a & mask(total), b & mask(total));
    }
    let mut out = V::zero(total);
    let mut pos = total as i64;
    for (v, w) in parts {
        pos -= *w as i64;
        set_bits(&mut out, total, pos, *w, v);
    }
    out
}

/// Decimal string of an unsigned or signed value (no x/z).
pub fn to_dec_string(w: u32, s: bool, v: &V) -> String {
    match v {
        V::N(a, _) => {
            if s {
                sext(*a, w).to_string()
            } else {
                a.to_string()
            }
        }
        _ => to_bigint(w, v, s).to_string(),
    }
}

/// The real value of an integer value; x and z bits count as 0
/// (IEEE 1800-2017 6.12.2).
pub fn to_f64(w: u32, s: bool, v: &V) -> f64 {
    match v {
        V::N(a, b) => {
            let a = a & !b;
            if s {
                sext(a, w) as f64
            } else {
                a as f64
            }
        }
        V::W(a, b) => {
            let a: Vec<u64> = a.iter().zip(b.iter()).map(|(a, b)| a & !b).collect();
            let n = a.len();
            to_bigint(w, &V::W(a.into(), vec![0; n].into()), s).to_f64().unwrap_or(0.0)
        }
    }
}

pub fn from_f64(w: u32, f: f64) -> V {
    if !f.is_finite() {
        return V::xall(w);
    }
    let r = f.round();
    if r.abs() < 9.0e18 {
        V::from_i64(w, r as i64)
    } else {
        // exact: a double this large is an integer
        let bi = <BigInt as num_traits::FromPrimitive>::from_f64(r).unwrap_or_default();
        from_bigint(w, &bi)
    }
}

/// string value: 8 bits per character, first character most significant
pub fn from_str(s: &str) -> (u32, V) {
    let bytes = s.as_bytes();
    let w = std::cmp::max(8, 8 * bytes.len() as u32);
    let mut v = V::zero(w);
    let n = bytes.len();
    for (i, c) in bytes.iter().enumerate() {
        set_bits(&mut v, w, (8 * (n - 1 - i)) as i64, 8, &V::N(*c as u64, 0));
    }
    (w, v)
}

/// a byte string as a value of `w` bits: a string handle for `STR_W` bits
/// (see strs.rs), else the bytes, the last one in the least significant
/// byte, truncated on the left or zero-filled
pub fn bytes_val(w: u32, b: &[u8]) -> V {
    if w == crate::strs::STR_W {
        crate::strs::val(b)
    } else {
        crate::strs::bytes_bits(b, w)
    }
}

/// text as a value of `w` bits (see bytes_val)
pub fn str_val(w: u32, s: &str) -> V {
    bytes_val(w, s.as_bytes())
}

/// the bytes of a value read as a string (see to_str)
pub fn to_bytes(w: u32, v: &V) -> Vec<u8> {
    if w == crate::strs::STR_W {
        return crate::strs::get(v.lo()).to_vec();
    }
    crate::strs::bits_bytes(w, v)
}

/// bytes of a value read as a string (NULs skipped); a value of `STR_W`
/// bits is a string handle (see strs.rs)
pub fn to_str(w: u32, v: &V) -> String {
    if w == crate::strs::STR_W {
        return crate::strs::text(v.lo());
    }
    let nb = (w + 7) / 8;
    let mut out = Vec::new();
    for k in (0..nb).rev() {
        let c = get_bits(v, w.max(8 * nb), 8 * k as i64, 8).lo() as u8;
        if c != 0 {
            out.push(c);
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn basic() {
        assert_eq!(add(8, &V::N(200, 0), &V::N(100, 0)), V::N(44, 0));
        let w = V::from_u64(100, u64::MAX);
        let r = add(100, &w, &V::from_u64(100, 1));
        assert_eq!(r.a_word(1), 1);
        assert_eq!(r.a_word(0), 0);
        assert_eq!(to_dec_string(8, true, &V::N(0xff, 0)), "-1");
        let e = ext(&V::N(0x80, 0), 8, 100, true);
        assert_eq!(e.a_word(1), (1u64 << 36) - 1);
        assert_eq!(get_bits(&V::N(0xf0, 0), 8, 4, 4), V::N(0xf, 0));
        let (w, s) = from_str("AB");
        assert_eq!(w, 16);
        assert_eq!(s, V::N(0x4142, 0));
        assert_eq!(ashr(8, true, &V::N(0x80, 0), &V::N(2, 0)), V::N(0xe0, 0));
    }
}
