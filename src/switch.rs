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
//!
//! Every net with strength (resolved from several drivers, drive strengths,
//! gates, or a switch network) keeps its value with strength in a hidden
//! variable (`net$str`, 8 bits per bit, see `enc`), which `%v` displays and
//! MOS switches read: nmos / pmos / cmos pass the strength of their data
//! input (supply as strong), rnmos / rpmos / rcmos reduce it (Table 28-8).
//! Gates whose output strength depends on their inputs (bufif, notif, MOS
//! switches: H / L for an unknown control) compute a strength-encoded
//! output (`$__sw_gate`) that the resolution of the net combines.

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
    /// gate drivers: (8-bit strength-encoded variable, driven bit)
    pub gates: Vec<(VarId, u32)>,
    /// the strength variable of the net (8 bits per bit, see `enc`)
    pub sv: VarId,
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

/// combine two driven values on a wired-logic net (`and`: wand / triand,
/// else wor / trior; IEEE 1800-2017 28.12.4): levels weaker than what the
/// other value guarantees are eliminated as for a wire, and where a 0 and
/// a 1 of equal strength meet, the wired function decides (0 for and, 1 for
/// or) instead of giving x
pub fn combine_wired(a: Rg, b: Rg, and: bool) -> Rg {
    let (x, y) = match (a, b) {
        (None, x) | (x, None) => return x,
        (Some(a), Some(b)) => match (trim(a, guarantee(b)), trim(b, guarantee(a))) {
            (Some(x), Some(y)) => (x, y),
            (x, None) | (None, x) => return x,
        },
    };
    // the strongest 0 / 1 level of a value (0: none)
    let s0 = |r: (i8, i8)| if r.0 < 0 { -r.0 } else { 0 };
    let s1 = |r: (i8, i8)| if r.1 > 0 { r.1 } else { 0 };
    // the levels of r on the losing side (1 for and) up to strength t removed
    let cut = |r: (i8, i8), t: i8| -> Rg {
        // (mirror the 0 side onto the 1 side for or)
        let (lo, hi) = if and { r } else { (-r.1, -r.0) };
        let out = if hi <= 0 || t == 0 {
            Some((lo, hi))
        } else if hi <= t {
            // the 1 side is gone: the 0 side is left (if any)
            if lo < 0 {
                Some((lo, -(t.min(-lo))))
            } else {
                None
            }
        } else if lo > 0 && lo <= t {
            Some((t + 1, hi))
        } else {
            Some((lo, hi))
        };
        out.map(|(lo, hi)| if and { (lo, hi) } else { (-hi, -lo) })
    };
    // the strength up to which the other value's dominating side (0 for
    // and) removes this one's losing side: only an other value that is
    // certainly on the dominating side does (0 and x is 0, 1 and x is x)
    let t = |o: (i8, i8)| {
        let (d, l) = if and { (s0(o), s1(o)) } else { (s1(o), s0(o)) };
        if l > 0 {
            0
        } else {
            d
        }
    };
    let (x2, y2) = (cut(x, t(y)), cut(y, t(x)));
    match (x2, y2) {
        (Some(p), Some(q)) => Some((p.0.min(q.0), p.1.max(q.1))),
        (p, None) | (None, p) => p,
    }
}

/// strength reduction of a resistive device (Table 28-8)
pub fn reduce(s: i8) -> i8 {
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
pub fn driven(b: (bool, bool), s0: u8, s1: u8) -> Rg {
    let (s0, s1) = (s0 as i8, s1 as i8);
    match b {
        (false, false) if s0 > 0 => Some((-s0, -s0)),
        (true, false) if s1 > 0 => Some((s1, s1)),
        (true, true) => Some((-s0, s1)),
        _ => None,
    }
}

/// a value with strength as a 4-state bit
pub fn level(r: Rg) -> (bool, bool) {
    match r {
        None | Some((0, 0)) => (false, true),
        Some((lo, _)) if lo > 0 => (true, false),
        Some((_, hi)) if hi < 0 => (false, false),
        _ => (true, true),
    }
}

/// solve island `isl`: the values with strength of its nets (8 bits per bit)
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
        let gvals: Vec<(V, u32)> = net.gates.iter().map(|(v, pos)| (k.get(*v, 0), *pos)).collect();
        for b in 0..net.w {
            let mut r = net.pull.map(|p| Some(p)).unwrap_or(None);
            for (x, s0, s1) in &vals {
                r = combine(r, driven(x.bit(b), *s0, *s1));
            }
            for (x, pos) in &gvals {
                if *pos == b {
                    r = combine(r, dec(x.lo() as u8));
                }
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
        } else {
            // supply strength passes a switch as strong (§28.13)
            lo = lo.clamp(-6, 6);
            hi = hi.clamp(-6, 6);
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
            enc_vec(&cur[base[j]..base[j] + w as usize])
        })
        .collect()
}

// ------------------------------------------------------------------ strength values
//
// A net with strength keeps a hidden "strength variable" of 8 bits per bit:
// the range [lo, hi] as (lo + 8) | (hi + 8) << 4 (0x88: high impedance).

pub fn enc(r: Rg) -> u8 {
    match r {
        None => 0x88,
        Some((lo, hi)) => ((lo + 8) as u8) | (((hi + 8) as u8) << 4),
    }
}

pub fn dec(b: u8) -> Rg {
    let lo = (b & 15) as i8 - 8;
    let hi = (b >> 4) as i8 - 8;
    if !(-7..=7).contains(&lo) || !(-7..=7).contains(&hi) || lo > hi || (lo == 0 && hi == 0) {
        return None;
    }
    Some((lo, hi))
}

/// the strength-encoded value of bits (LSB first)
pub fn enc_vec(rs: &[Rg]) -> V {
    let w = rs.len() as u32 * 8;
    let mut x = V::zero(w.max(8));
    for (b, r) in rs.iter().enumerate() {
        val::set_bits(&mut x, w.max(8), b as i64 * 8, 8, &V::from_u64(8, enc(*r) as u64));
    }
    x
}

/// bit `b` of a strength-encoded value
pub fn get_enc(x: &V, w8: u32, b: u32) -> Rg {
    dec(val::get_bits(x, w8, b as i64 * 8, 8).lo() as u8)
}

/// a 4-state bit as a strong value (supply for `sup`)
pub fn strong(b: (bool, bool), s: u8) -> Rg {
    driven(b, s, s)
}

/// a value with strength in the %v format (IEEE 1800 21.2.1.5): St1, Pu0,
/// HiZ, StX, WeH, 65X (strength of the 0 and the 1 part), 631 (a 1 of
/// strong to weak strength)
pub fn fmt_v(r: Rg) -> String {
    const N: [&str; 8] = ["Hi", "Sm", "Me", "We", "La", "Pu", "St", "Su"];
    let (lo, hi) = match r {
        None | Some((0, 0)) => return "HiZ".into(),
        Some(x) => x,
    };
    if lo > 0 {
        if lo == hi {
            format!("{}1", N[hi as usize])
        } else {
            format!("{}{}1", hi, lo)
        }
    } else if hi < 0 {
        if lo == hi {
            format!("{}0", N[(-lo) as usize])
        } else {
            format!("{}{}0", -lo, -hi)
        }
    } else if lo == 0 {
        format!("{}H", N[hi as usize])
    } else if hi == 0 {
        format!("{}L", N[(-lo) as usize])
    } else if -lo == hi {
        format!("{}X", N[hi as usize])
    } else {
        format!("{}{}X", -lo, hi)
    }
}

/// the %v text of the bits `off .. off + n` (MSB first, `_`-separated) of a
/// variable with strength variable value `sv` (8 * its width bits)
pub fn fmt_v_bits(sv: &V, sw: u32, off: u32, n: u32) -> String {
    (0..n).rev().map(|b| fmt_v(get_enc(sv, sw, off + b))).collect::<Vec<_>>().join("_")
}

/// the %v text of a plain 4-state value: strong (HiZ for z)
pub fn fmt_v_value(x: &V, n: u32) -> String {
    (0..n).rev().map(|b| fmt_v(strong(x.bit(b), 6))).collect::<Vec<_>>().join("_")
}

/// resolution of the drivers of a net with strength (IEEE 1800 28.12):
/// `code` is the net type (see elab::net_code), `prev` the current net
/// value (trireg charge), `drv` the drivers: (strength0, strength1, value)
/// or, for strength 0x100 | bit << 9, an 8-bit strength-encoded gate output
fn resolve_s(w: u32, code: i64, prev: &V, drv: &[(i64, V)]) -> Vec<Rg> {
    let mut out = Vec::with_capacity(w as usize);
    for b in 0..w {
        let mut rs: Vec<Rg> = Vec::with_capacity(drv.len());
        for (st, x) in drv {
            if st & 0x100 != 0 {
                if (st >> 9) as u32 == b {
                    rs.push(dec(x.lo() as u8));
                }
            } else {
                rs.push(driven(x.bit(b), (st & 15) as u8, ((st >> 4) & 15) as u8));
            }
        }
        let r = match code {
            1 | 2 => rs.into_iter().fold(None, |r, x| combine_wired(r, x, code == 1)),
            _ => {
                let mut r = match code {
                    3 => Some((-5, -5)),
                    4 => Some((5, 5)),
                    5 => Some((-7, -7)),
                    6 => Some((7, 7)),
                    _ => None,
                };
                for x in rs {
                    r = combine(r, x);
                }
                if r.is_none() && code == 7 {
                    // trireg: the charge of the last driven value (medium)
                    r = driven(prev.bit(b), 2, 2);
                }
                r
            }
        };
        out.push(r);
    }
    out
}

/// the output of a gate with strength: `code` 0 bufif1, 1 bufif0, 2 notif1,
/// 3 notif0, 4 nmos, 5 pmos, 6 rnmos, 7 rpmos; `st` its strengths (s0 | s1
/// << 4); `ds` the strength-encoded data input (MOS switches) if it has one
fn gate_out(code: i64, d: (bool, bool), c: (bool, bool), st: i64, ds: Option<Rg>) -> Rg {
    let (s0, s1) = ((st & 15) as u8, ((st >> 4) & 15) as u8);
    let on_level = matches!(code, 0 | 2 | 4 | 6);
    let ctl = match c {
        (b, false) => Some(b == on_level),
        _ => None,
    };
    if code < 4 {
        let v = match d {
            (false, false) => (code >= 2, false),
            (true, false) => (code < 2, false),
            _ => (true, true),
        };
        return match ctl {
            Some(false) => None,
            Some(true) => driven(v, s0, s1),
            None => {
                let (lo, hi) = match v {
                    (false, false) => (-(s0 as i8), 0),
                    (true, false) => (0, s1 as i8),
                    _ => (-(s0 as i8), s1 as i8),
                };
                if lo == 0 && hi == 0 {
                    None
                } else {
                    Some((lo, hi))
                }
            }
        };
    }
    // MOS switches pass the strength of the data input, reduced (§28.13)
    let (mut lo, mut hi) = match ds.unwrap_or_else(|| strong(d, 6)) {
        None => return None,
        Some(x) => x,
    };
    if code >= 6 {
        lo = reduce(lo);
        hi = reduce(hi);
    } else {
        lo = lo.clamp(-6, 6);
        hi = hi.clamp(-6, 6);
    }
    match ctl {
        Some(false) => None,
        Some(true) => Some((lo, hi)),
        None => Some((lo.min(0), hi.max(0))),
    }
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
        "$__sw_res" => {
            // strength resolution: code, net, then (strength, driver) pairs
            let mut ev = crate::eval::Ev::new(k);
            let code = ev.eval(&args[0])?.lo() as i64;
            let prev = ev.eval(&args[1])?;
            let mut drv = Vec::with_capacity(args.len() / 2);
            let mut i = 2;
            while i + 1 < args.len() {
                let st = ev.eval(&args[i])?.lo() as i64;
                drv.push((st, ev.eval(&args[i + 1])?));
                i += 2;
            }
            Ok(enc_vec(&resolve_s(args[1].w, code, &prev, &drv)))
        }
        "$__sw_val" => {
            // the 4-state value of a strength-encoded value
            let mut ev = crate::eval::Ev::new(k);
            let x = ev.eval(&args[0])?;
            let w = args[0].w / 8;
            let mut out = V::zall(w);
            for b in 0..w {
                let (a, bb) = level(get_enc(&x, args[0].w, b));
                val::set_bits(&mut out, w, b as i64, 1, &V::N(a as u64, bb as u64));
            }
            Ok(out)
        }
        "$__sw_strong" => {
            // a plain value as strong (or supply, args[1]) values
            let mut ev = crate::eval::Ev::new(k);
            let x = ev.eval(&args[0])?;
            let s = ev.eval(&args[1])?.lo() as u8;
            let rs: Vec<Rg> = (0..args[0].w).map(|b| strong(x.bit(b), s)).collect();
            Ok(enc_vec(&rs))
        }
        "$__sw_gate" => {
            // code, data, control, strengths[, strength variable of the data, bit]
            let mut ev = crate::eval::Ev::new(k);
            let code = ev.eval(&args[0])?.lo() as i64;
            let dv = ev.eval(&args[1])?;
            let cv = ev.eval(&args[2])?;
            let st = ev.eval(&args[3])?.lo() as i64;
            let ds = if args.len() > 5 {
                let sv = ev.eval(&args[4])?;
                let bit = ev.eval(&args[5])?.lo() as u32;
                Some(get_enc(&sv, args[4].w, bit))
            } else {
                None
            };
            Ok(V::from_u64(8, enc(gate_out(code, dv.bit(0), cv.bit(0), st, ds)) as u64))
        }
        _ => Err(format!("unsupported system function {}", name)),
    }
}
