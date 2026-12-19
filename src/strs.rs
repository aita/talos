//! Values of type `string` (IEEE 1800-2017 6.16): byte strings of any length.
//!
//! A value of type string is a handle of `STR_W` bits naming an immutable
//! byte string in a per-thread table. Strings are interned: equal contents
//! always have the same handle while the string is alive, so assignment,
//! equality (`==`, `!=`, `===`, `case`, `inside`), change detection (`@(s)`,
//! `$monitor`) and hashing work on the handle bits, and a string member of a
//! struct, an element of an array or container, a class property or a
//! mailbox message is just its handle. The empty string is handle 0, so a
//! zero-initialized place holds "" and a string is true in a condition iff
//! it is not empty. Operations that need the characters (concatenation,
//! comparisons `<` ..., methods, formatting, conversions from and to integral
//! values) look the handle up.
//!
//! `STR_W` is a width no string literal has (literals are multiples of 8
//! bits): an expression is of type string iff it is string-typed (`st`) and
//! `STR_W` bits wide (`is_str`).
//!
//! A handle is `TAG | generation << 32 | slot + 1`. Strings created before
//! the simulation starts (the constants of the design, made by elaboration)
//! live forever. The others are collected by the kernel's garbage collector
//! (gc.rs) together with class objects: every word of a string-typed place,
//! and every `STR_W`-bit window of a value that holds strings at arbitrary
//! offsets (a struct with string members), roots the string it names. The
//! generation of a slot changes when its string is freed, so a stale handle
//! kept only for comparison never names a newer string.

use crate::value::V;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;

/// width of a value of type string (a handle)
pub const STR_W: u32 = 61;
/// the bits of a handle
pub const MASK: u64 = (1 << STR_W) - 1;
/// set in every non-empty handle (tells string handles from class handles)
const TAG: u64 = 1 << 60;
const GEN_MASK: u32 = (1 << 28) - 1;

/// collections run when this many strings (or bytes) were made since the
/// last one, or more if more are live
const MIN_ALLOCS: usize = 100_000;
const MIN_BYTES: usize = 64 << 20;

/// FxHash (rustc's hasher): strings are hashed on every interning
#[derive(Default)]
struct Fx(u64);

impl Hasher for Fx {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        let mut c = bytes.chunks_exact(8);
        for w in &mut c {
            h = (h.rotate_left(5) ^ u64::from_le_bytes(w.try_into().unwrap())).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
        for &b in c.remainder() {
            h = (h.rotate_left(5) ^ b as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
        self.0 = h;
    }
    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.0 = (self.0.rotate_left(5) ^ i as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.0 = (self.0.rotate_left(5) ^ i as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
}

#[derive(Default)]
struct Table {
    /// contents by slot (an empty string in a free slot)
    strs: Vec<Rc<[u8]>>,
    gens: Vec<u32>,
    free: Vec<u32>,
    index: HashMap<Rc<[u8]>, u32, BuildHasherDefault<Fx>>,
    /// slots below this hold the permanent strings
    sealed: usize,
    /// strings and bytes made since the last collection, and the amounts
    /// that trigger the next one
    since: usize,
    since_bytes: usize,
    next: usize,
    next_bytes: usize,
    live_bytes: usize,
    runs: u64,
    freed: u64,
}

thread_local! {
    static T: RefCell<Table> = RefCell::new(Table { next: MIN_ALLOCS, next_bytes: MIN_BYTES, ..Default::default() });
}

/// the slot of a handle that names a live string
#[inline]
fn slot_in(t: &Table, h: u64) -> Option<usize> {
    if h & TAG == 0 {
        return None;
    }
    let s = (h & 0xFFFF_FFFF) as usize;
    let i = s.checked_sub(1)?;
    (t.gens.get(i).copied() == Some(((h >> 32) as u32) & GEN_MASK)).then_some(i)
}

/// a word that may be a string handle
#[inline]
pub fn maybe(h: u64) -> bool {
    h & TAG != 0 && h & !MASK == 0
}

/// a word names a live string
pub fn is_live(h: u64) -> bool {
    maybe(h) && T.with(|t| slot_in(&t.borrow(), h).is_some())
}

/// the handle of a byte string (made if new)
pub fn intern(b: &[u8]) -> u64 {
    if b.is_empty() {
        return 0;
    }
    T.with(|t| {
        let mut t = t.borrow_mut();
        if let Some(&i) = t.index.get(b) {
            return TAG | ((t.gens[i as usize] as u64) << 32) | (i as u64 + 1);
        }
        let rc: Rc<[u8]> = Rc::from(b);
        t.since += 1;
        t.since_bytes += b.len();
        t.live_bytes += b.len();
        let i = match t.free.pop() {
            Some(i) => {
                t.strs[i as usize] = rc.clone();
                i
            }
            None => {
                t.strs.push(rc.clone());
                t.gens.push(0);
                (t.strs.len() - 1) as u32
            }
        };
        t.index.insert(rc, i);
        TAG | ((t.gens[i as usize] as u64) << 32) | (i as u64 + 1)
    })
}

/// the string value (handle) of a byte string
#[inline]
pub fn val(b: &[u8]) -> V {
    V::N(intern(b), 0)
}

/// the contents of a string (empty for "" and for a handle naming nothing)
pub fn get(h: u64) -> Rc<[u8]> {
    T.with(|t| {
        let t = t.borrow();
        match slot_in(&t, h & MASK) {
            Some(i) => t.strs[i].clone(),
            None => Rc::from(&b""[..]),
        }
    })
}

/// apply `f` to the contents of a string (`f` must not make strings)
pub fn with<R>(h: u64, f: impl FnOnce(&[u8]) -> R) -> R {
    T.with(|t| {
        let t = t.borrow();
        match slot_in(&t, h & MASK) {
            Some(i) => f(&t.strs[i]),
            None => f(b""),
        }
    })
}

/// the length of a string
pub fn len(h: u64) -> usize {
    if h == 0 {
        return 0;
    }
    with(h, |b| b.len())
}

/// the contents of a string as text (invalid UTF-8 replaced)
pub fn text(h: u64) -> String {
    if h == 0 {
        return String::new();
    }
    with(h, |b| String::from_utf8_lossy(b).into_owned())
}

/// the bytes of an integral value of `w` bits read as a string: the
/// characters from the most significant byte down, NUL bytes left out
/// (IEEE 1800-2017 6.16)
pub fn bits_bytes(w: u32, v: &V) -> Vec<u8> {
    let nb = w.div_ceil(8);
    let mut out = Vec::with_capacity(nb as usize);
    for k in (0..nb).rev() {
        let (word, bit) = ((8 * k) / 64, (8 * k) % 64);
        let mut c = v.a_word(word as usize) >> bit;
        if bit > 56 {
            c |= v.a_word(word as usize + 1) << (64 - bit);
        }
        let c = (c & 0xff) as u8;
        if c != 0 {
            out.push(c);
        }
    }
    out
}

/// an integral value of `w` bits converted to a string
pub fn from_bits(w: u32, v: &V) -> V {
    val(&bits_bytes(w, v))
}

/// the bits of a byte string as an integral value of `w` bits: the last
/// character in the least significant byte, truncated on the left or
/// zero-filled
pub fn bytes_bits(b: &[u8], w: u32) -> V {
    let mut x = V::zero(w);
    let n = (w.div_ceil(8) as usize).min(b.len());
    if w <= 64 {
        let mut a = 0u64;
        for &c in &b[b.len() - n..] {
            a = (a << 8) | c as u64;
        }
        return V::N(a & crate::value::mask(w), 0);
    }
    if let V::W(a, _) = &mut x {
        for (k, &c) in b.iter().rev().take(n).enumerate() {
            let (word, bit) = ((8 * k) / 64, (8 * k) % 64);
            a[word] |= (c as u64) << bit;
        }
        let r = w % 64;
        if r != 0 {
            *a.last_mut().unwrap() &= (1u64 << r) - 1;
        }
    }
    x
}

/// a string converted to an integral value of `w` bits
pub fn to_bits(h: u64, w: u32) -> V {
    if h == 0 {
        return V::zero(w);
    }
    with(h, |b| bytes_bits(b, w))
}

/// the strings made from now on can be collected (the ones made so far,
/// the constants of the design, live forever)
pub fn seal() {
    T.with(|t| {
        let mut t = t.borrow_mut();
        t.sealed = t.strs.len();
        t.since = 0;
        t.since_bytes = 0;
    })
}

/// enough strings were made since the last collection to run one
#[inline]
pub fn due() -> bool {
    T.with(|t| {
        let t = t.borrow();
        t.since >= t.next || t.since_bytes >= t.next_bytes
    })
}

/// marks of live strings, by slot, for a collection
pub struct Marks(Vec<bool>);

impl Marks {
    pub fn new() -> Marks {
        Marks(T.with(|t| vec![false; t.borrow().strs.len()]))
    }
    /// a word that may be a string handle (in its low STR_W bits)
    #[inline]
    pub fn mark(&mut self, h: u64) {
        let h = h & MASK;
        if h & TAG == 0 {
            return;
        }
        T.with(|t| {
            if let Some(i) = slot_in(&t.borrow(), h) {
                self.0[i] = true;
            }
        })
    }
    /// every `STR_W`-bit window, at any bit offset, of a value of `w` bits
    /// holding strings at arbitrary offsets (a struct with string members)
    pub fn mark_any(&mut self, x: &V, w: u32) {
        if w <= 64 {
            for o in 0..=w.saturating_sub(STR_W) {
                self.mark(x.a_word(0) >> o);
            }
            return;
        }
        let nw = w.div_ceil(64) as usize;
        for o in 0..=(w - STR_W) as usize {
            let (i, b) = (o / 64, o % 64);
            let lo = x.a_word(i) >> b;
            self.mark(if b == 0 || i + 1 >= nw { lo } else { lo | (x.a_word(i + 1) << (64 - b)) });
        }
    }
    /// free the strings not marked (made since `seal`); returns their number
    pub fn sweep(self) -> usize {
        T.with(|t| {
            let mut t = t.borrow_mut();
            let mut freed = 0;
            for i in t.sealed..self.0.len() {
                if self.0[i] || t.strs[i].is_empty() {
                    continue;
                }
                let s = std::mem::replace(&mut t.strs[i], Rc::from(&b""[..]));
                t.index.remove(&s);
                t.live_bytes -= s.len();
                t.gens[i] = (t.gens[i] + 1) & GEN_MASK;
                t.free.push(i as u32);
                freed += 1;
            }
            let live = t.strs.len() - t.free.len();
            t.since = 0;
            t.since_bytes = 0;
            t.next = MIN_ALLOCS.max(live);
            t.next_bytes = MIN_BYTES.max(t.live_bytes);
            t.runs += 1;
            t.freed += freed as u64;
            freed
        })
    }
}

/// statistics: collections run, strings freed, strings live
pub fn stats() -> (u64, u64, usize) {
    T.with(|t| {
        let t = t.borrow();
        (t.runs, t.freed, t.strs.len() - t.free.len())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interning() {
        let a = intern(b"hello");
        assert_eq!(a, intern(b"hello"));
        assert_ne!(a, intern(b"world"));
        assert_eq!(intern(b""), 0);
        assert_eq!(&*get(a), b"hello");
        assert_eq!(a & MASK, a);
        let v = to_bits(a, 16);
        assert_eq!(v.lo(), 0x6c6f);
        assert_eq!(from_bits(40, &to_bits(a, 40)).lo(), a);
        let long = vec![b'x'; 100_000];
        let h = intern(&long);
        assert_eq!(len(h), 100_000);
    }
}
