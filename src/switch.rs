//! Bidirectional switch networks (IEEE 1800-2017 §28.8, §28.12-28.14):
//! `tran`, `rtran`, `tranif0/1`, `rtranif0/1` with signal strengths.
//!
//! Nets joined by switches form islands. Every net of an island is computed
//! by `$__sw_net(k)`, which solves the island bit by bit: each node (net
//! bit) starts with the combination of its own drivers, then values flow
//! through the switches that are on until nothing changes. Resistive
//! switches reduce strengths (supply/strong -> pull -> weak -> medium ->
//! small), a switch whose control is x or z passes an ambiguous value (the
//! value or high impedance).
//!
//! A value with strength is a range [lo, hi] on the scale -7 (supply 0) ..
//! 0 (high impedance) .. 7 (supply 1): an unambiguous strong 1 is [6, 6],
//! a strong x [-6, 6], an H of strong strength [0, 6]. Combining two values
//! drops the levels of each that are weaker than the strength the other one
//! is guaranteed to have (its weakest level; none if it may be high
//! impedance) and takes the bounding range of what remains (§28.12.4).

use crate::eval::Env;
use crate::ir::*;
use crate::sim::Kernel;
use crate::value::{self as val, V};

/// a net of a switch network
#[derive(Debug, Clone)]
pub struct SwNet {
    pub var: VarId,
    pub w: u32,
    /// implicit driver of the net type: tri0 / tri1 / supply0 / supply1
    pub pull: Option<(i8, i8)>,
    /// driver variables with their (strength0, strength1)
    pub drivers: Vec<(VarId, u8, u8)>,
    pub island: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwKind {
    Tran,
    RTran,
    TranIf0,
    TranIf1,
    RTranIf0,
    RTranIf1,
}

impl SwKind {
    pub fn from_name(n: &str) -> Option<SwKind> {
        Some(match n {
            "tran" => SwKind::Tran,
            "rtran" => SwKind::RTran,
            "tranif0" => SwKind::TranIf0,
            "tranif1" => SwKind::TranIf1,
            "rtranif0" => SwKind::RTranIf0,
            "rtranif1" => SwKind::RTranIf1,
            _ => return None,
        })
    }
    fn resistive(self) -> bool {
        matches!(self, SwKind::RTran | SwKind::RTranIf0 | SwKind::RTranIf1)
    }
}

/// a switch between bits [a_lo, a_lo+n) of net a and [b_lo, b_lo+n) of net b
#[derive(Debug, Clone)]
pub struct Sw {
    pub kind: SwKind,
    pub a: (u32, u32),
    pub b: (u32, u32),
    pub n: u32,
    /// control of tranif / rtranif: one bit, or one bit per switched bit
    pub ctl: Option<Expr>,
}

#[derive(Debug, Default)]
pub struct SwitchDesign {
    pub nets: Vec<SwNet>,
    pub sws: Vec<Sw>,
    /// per island: its nets and switches
    pub islands: Vec<(Vec<u32>, Vec<u32>)>,
}

type Rg = Option<(i8, i8)>;

/// the levels of `s` at least as strong as `g`
fn trim(s: (i8, i8), g: i8) -> Rg {
    if g == 0 {
        return Some(s);
    }
    let (lo, hi) = s;
    let mut pts: Vec<i8> = Vec::new();
    // 0 side: strengths -lo (strongest) down to -hi (or 1)
    if lo < 0 {
        let strongest = -lo;
        let keep_from = (if hi < 0 { -hi } else { 1 }).max(g);
        if strongest >= keep_from {
            pts.push(-strongest);
            pts.push(-keep_from);
        }
    }
    if hi > 0 {
        let strongest = hi;
        let keep_from = (if lo > 0 { lo } else { 1 }).max(g);
        if strongest >= keep_from {
            pts.push(keep_from);
            pts.push(strongest);
        }
    }
    let a = *pts.iter().min()?;
    let b = *pts.iter().max()?;
    Some((a, b))
}

/// the strength every level of `s` has at least (0 if it may be high impedance)
fn guarantee(s: (i8, i8)) -> i8 {
    let (lo, hi) = s;
    if lo <= 0 && hi >= 0 {
        0
    } else {
        lo.abs().min(hi.abs())
    }
}

/// combine two driven values (None: no contribution)
pub fn combine(a: Rg, b: Rg) -> Rg {
    match (a, b) {
        (None, x) | (x, None) => x,
        (Some(a), Some(b)) => {
            match (trim(a, guarantee(b)), trim(b, guarantee(a))) {
                (Some(x), Some(y)) => Some((x.0.min(y.0), x.1.max(y.1))),
                (x, None) | (None, x) => x,
            }
        }
    }
}

/// strength reduction of a resistive device (Table 28-8)
fn reduce(s: i8) -> i8 {
    let m = match s.abs() {
        7 | 6 => 5,
        5 => 3,
        4 | 3 => 2,
        2 | 1 => 1,
        _ => 0,
    };
    m * s.signum()
}

/// the value of a driver bit with strengths (s0, s1)
fn driven(b: (bool, bool), s0: u8, s1: u8) -> Rg {
    let (s0, s1) = (s0 as i8, s1 as i8);
    match b {
        (false, false) if s0 > 0 => Some((-s0, -s0)),
        (true, false) if s1 > 0 => Some((s1, s1)),
        (true, true) => Some((-s0, s1)),
        _ => None,
    }
}

/// a value with strength as a 4-state bit
fn level(r: Rg) -> (bool, bool) {
    match r {
        None | Some((0, 0)) => (false, true),
        Some((lo, _)) if lo > 0 => (true, false),
        Some((_, hi)) if hi < 0 => (false, false),
        _ => (true, true),
    }
}

/// solve island `isl`: the values of its nets
fn solve(k: &mut Kernel, isl: usize) -> Vec<V> {
    let d = k.d.clone();
    let sd = &d.switches;
    let (nets, sws) = &sd.islands[isl];
    // node index of (net, bit)
    let mut base = Vec::with_capacity(nets.len());
    let mut n = 0usize;
    for &ni in nets {
        base.push(n);
        n += sd.nets[ni as usize].w as usize;
    }
    let pos = |ni: u32| nets.iter().position(|x| *x == ni).unwrap();
    // own drivers
    let mut own: Vec<Rg> = vec![None; n];
    for (j, &ni) in nets.iter().enumerate() {
        let net = &sd.nets[ni as usize];
        let vals: Vec<(V, u8, u8)> = net.drivers.iter().map(|(v, s0, s1)| (k.get(*v, 0), *s0, *s1)).collect();
        for b in 0..net.w {
            let mut r = net.pull.map(|p| Some(p)).unwrap_or(None);
            for (x, s0, s1) in &vals {
                r = combine(r, driven(x.bit(b), *s0, *s1));
            }
            own[base[j] + b as usize] = r;
        }
    }
    // edges: (node a, node b, resistive, ambiguous)
    let mut edges: Vec<(usize, usize, bool, bool)> = Vec::new();
    for &si in sws {
        let s = &sd.sws[si as usize];
        let cv = s.ctl.as_ref().map(|c| {
            let mut ev = crate::eval::Ev::new(k);
            (ev.eval(c).unwrap_or_else(|_| V::xall(c.w.max(1))), c.w)
        });
        for i in 0..s.n {
            let state = match &cv {
                None => Some(true),
                Some((c, cw)) => {
                    let bit = c.bit(if *cw == s.n { i } else { 0 });
                    let on_level = matches!(s.kind, SwKind::TranIf1 | SwKind::RTranIf1);
                    match bit {
                        (b, false) => Some(b == on_level),
                        _ => None,
                    }
                }
            };
            let (a, b) = (base[pos(s.a.0)] + (s.a.1 + i) as usize, base[pos(s.b.0)] + (s.b.1 + i) as usize);
            match state {
                Some(false) => {}
                Some(true) => edges.push((a, b, s.kind.resistive(), false)),
                None => edges.push((a, b, s.kind.resistive(), true)),
            }
        }
    }
    let pass = |r: Rg, res: bool, amb: bool| -> Rg {
        let (mut lo, mut hi) = r?;
        if res {
            lo = reduce(lo);
            hi = reduce(hi);
        }
        if amb {
            lo = lo.min(0);
            hi = hi.max(0);
        }
        if lo == 0 && hi == 0 {
            return None;
        }
        Some((lo, hi))
    };
    let mut cur = own.clone();
    for _ in 0..(2 * n + 8) {
        let mut next = own.clone();
        for &(a, b, res, amb) in &edges {
            next[b] = combine(next[b], pass(cur[a], res, amb));
            next[a] = combine(next[a], pass(cur[b], res, amb));
        }
        if next == cur {
            break;
        }
        cur = next;
    }
    nets.iter()
        .enumerate()
        .map(|(j, &ni)| {
            let w = sd.nets[ni as usize].w;
            let mut x = V::zall(w);
            for b in 0..w {
                let (a, bb) = level(cur[base[j] + b as usize]);
                val::set_bits(&mut x, w, b as i64, 1, &V::N(a as u64, bb as u64));
            }
            x
        })
        .collect()
}

/// `$__sw_net(k)`: the value of switch-network net k
pub fn sysfunc(k: &mut Kernel, name: &str, args: &[Expr], _w: u32) -> Result<V, String> {
    match name {
        "$__sw_net" => {
            let mut ev = crate::eval::Ev::new(k);
            let id = ev.eval(&args[0])?.lo() as usize;
            let d = k.d.clone();
            let isl = d.switches.nets[id].island as usize;
            let vals = solve(k, isl);
            let j = d.switches.islands[isl].0.iter().position(|x| *x as usize == id).unwrap();
            Ok(vals[j].clone())
        }
        _ => Err(format!("unsupported system function {}", name)),
    }
}
