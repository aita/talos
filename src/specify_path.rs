//! Delay nodes: module path delays (IEEE 1800-2017 30.4 - 30.7) and SDF
//! PORT / INTERCONNECT delays (IEEE 1497), per bit.
//!
//! A node copies a hidden source variable to a destination variable bit
//! by bit, each transition with its own delay: for a module path output,
//! the drivers of the output write the hidden source and the delay is the
//! one of the path from the most recently changed input (several at once:
//! the smallest), chosen per output bit among the active paths (conditions
//! true; an `ifnone` path when no conditional path between the same ports
//! is), by the transition (12 values, 30.5); for a port of an instance the
//! port connection writes the hidden source (or reads it, for an output)
//! and the delay is the annotated one of that bit.
//!
//! Each bit keeps the queue of its scheduled transitions. A new transition
//! cancels the scheduled ones due at or after it; if it then ends a pulse
//! (with the last scheduled transition) shorter than the reject limit
//! (by default its own delay: the trailing delay of the pulse), both are
//! dropped; shorter than the error limit, the pulse becomes x (from its
//! leading edge with `pulsestyle_onevent`, the default, or at once with
//! `pulsestyle_ondetect`). PATHPULSE$ specparams and SDF PATHPULSE /
//! PATHPULSEPERCENT set the limits.

use crate::eval::{Env, Ev};
use crate::ir::*;
use crate::sim::Kernel;
use crate::value::V;
use std::collections::VecDeque;

/// delays of the 12 transitions 0->1, 1->0, 0->z, z->1, 1->z, z->0, 0->x,
/// x->1, 1->x, x->0, x->z, z->x (ticks)
pub type Delays12 = [u64; 12];

/// the x transitions from the first six (IEEE 1800-2017 Table 30-4)
pub fn with_x(s: [u64; 6]) -> Delays12 {
    let [r, f, rz, zr, fz, zf] = s;
    [r, f, rz, zr, fz, zf, r.min(rz), r.max(zr), f.min(fz), f.max(zf), rz.max(fz), zr.min(zf)]
}

/// the six transitions of a list of 1, 2, 3 or 6 values (30.5.1)
pub fn six<T: Copy + Default>(d: &[T]) -> [T; 6] {
    match d.len() {
        0 => [T::default(); 6],
        1 => [d[0]; 6],
        2 => [d[0], d[1], d[0], d[0], d[1], d[1]],
        3 => [d[0], d[1], d[2], d[0], d[2], d[1]],
        _ => [d[0], d[1], d[2], d[3], d[4], d[5]],
    }
}

/// expand 1, 2, 3, 6 or 12 delay values
pub fn expand(d: &[u64]) -> Delays12 {
    if d.len() >= 12 {
        let mut o = [0; 12];
        o.copy_from_slice(&d[..12]);
        return o;
    }
    with_x(six(d))
}

/// the index (in Delays12) of a transition between 4-state values (0, 1,
/// 2 = x, 3 = z); None for no transition
pub fn trans_index(from: u8, to: u8) -> Option<usize> {
    Some(match (from, to) {
        (0, 1) => 0,
        (1, 0) => 1,
        (0, 3) => 2,
        (3, 1) => 3,
        (1, 3) => 4,
        (3, 0) => 5,
        (0, 2) => 6,
        (2, 1) => 7,
        (1, 2) => 8,
        (2, 0) => 9,
        (2, 3) => 10,
        (3, 2) => 11,
        _ => return None,
    })
}

pub fn trans(d: &Delays12, from: u8, to: u8) -> u64 {
    trans_index(from, to).map_or(0, |i| d[i])
}

pub fn bit4(x: &V, i: u32) -> u8 {
    match x.bit(i) {
        (false, false) => 0,
        (true, false) => 1,
        (true, true) => 2,
        (false, true) => 3,
    }
}

fn set_bit4(x: &mut V, w: u32, i: u32, b: u8) {
    let v = match b {
        0 => V::zero(1),
        1 => V::from_u64(1, 1),
        2 => V::xall(1),
        _ => V::zall(1),
    };
    crate::value::set_bits(x, w, i as i64, 1, &v);
}

/// what a delay node connects
#[derive(Debug, Clone)]
pub enum NodeKind {
    /// the module path output (index in SpecifyDesign::outs)
    Path(usize),
    /// a port of an instance (an INTERCONNECT / PORT load)
    Port,
}

#[derive(Debug, Clone)]
pub struct DelayNode {
    pub src: VarId,
    pub dst: VarId,
    pub w: u32,
    pub kind: NodeKind,
}

/// pulse limits (reject, error) of a transition: absolute ticks, or
/// percentages of the delay
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pulse {
    Abs(u64, u64),
    Pct(f64, f64),
}

impl Pulse {
    fn limits(self, d: u64) -> (u64, u64) {
        match self {
            Pulse::Abs(r, e) => (r.min(d), e.min(d).max(r.min(d))),
            Pulse::Pct(r, e) => {
                let r = ((d as f64) * r / 100.0).round() as u64;
                let e = ((d as f64) * e / 100.0).round() as u64;
                (r.min(d), e.min(d).max(r.min(d)))
            }
        }
    }
}

/// runtime state of a node
#[derive(Default)]
pub struct NodeRt {
    /// port nodes: the delays and pulse limits of each bit
    pub delays: Vec<Delays12>,
    pub pulse: Vec<Option<Pulse>>,
    /// per bit: the scheduled transitions (due time, value)
    q: Vec<VecDeque<(u64, u8)>>,
}

impl NodeRt {
    pub fn new(w: u32, port: bool) -> NodeRt {
        let w = w.max(1) as usize;
        NodeRt { delays: if port { vec![[0; 12]; w] } else { vec![] }, pulse: if port { vec![None; w] } else { vec![] }, q: vec![VecDeque::new(); w] }
    }
}

/// runtime state of a path output: the last value of each path source and
/// the time of the last change (an edge, for an edge-sensitive path) of
/// each of its bits; the current delays of the paths
pub struct OutRt {
    src: Vec<Vec<(Option<V>, Vec<Option<u64>>)>>,
    pub delays: Vec<Delays12>,
    pub pulse: Vec<Option<Pulse>>,
}

impl OutRt {
    pub fn new(o: &crate::specify::PathOut) -> OutRt {
        OutRt {
            src: o.paths.iter().map(|p| p.srcs.iter().map(|s| (None, vec![None; s.e.w.max(1) as usize])).collect()).collect(),
            delays: o.paths.iter().map(|p| p.delays).collect(),
            pulse: o.paths.iter().map(|p| p.pulse).collect(),
        }
    }
}

fn eval(k: &mut Kernel, e: &Expr) -> Result<V, String> {
    let mut ev = Ev::new(k);
    ev.eval(e)
}

fn edge_ok(edge: Edge, o: u8, n: u8) -> bool {
    if edge == Edge::Any {
        return o != n;
    }
    let (o, n) = (o.min(2), n.min(2));
    match edge {
        Edge::Any => false,
        Edge::Pos => (o == 0 && n != 0) || (o == 2 && n == 1),
        Edge::Neg => (o == 1 && n != 1) || (o == 2 && n == 0),
    }
}

/// record the changes of the path sources of output `o`
fn sources(k: &mut Kernel, rt: &mut crate::specify::SpecRt, o: usize) -> Result<(), String> {
    let d = k.d.clone();
    let po = &d.specify.outs[o];
    let now = k.time;
    for (pi, p) in po.paths.iter().enumerate() {
        for (si, s) in p.srcs.iter().enumerate() {
            let x = eval(k, &s.e)?;
            let w = s.e.w.max(1);
            let slot = &mut rt.outs[o].src[pi][si];
            // before the first evaluation a source is x
            let old = slot.0.take().unwrap_or_else(|| V::xall(w));
            if p.edge != Edge::Any && !p.parallel {
                // a vector source of an edge-sensitive full path: the
                // edge of its least significant bit
                if edge_ok(p.edge, bit4(&old, 0), bit4(&x, 0)) {
                    slot.1[0] = Some(now);
                }
            } else {
                for b in 0..w {
                    if edge_ok(p.edge, bit4(&old, b), bit4(&x, b)) {
                        slot.1[b as usize] = Some(now);
                    }
                }
            }
            slot.0 = Some(x);
        }
    }
    Ok(())
}

/// the delay (and pulse limits) of the transition from -> to of bit b of
/// path output o
fn path_delay(k: &mut Kernel, rt: &crate::specify::SpecRt, o: usize, b: u32, from: u8, to: u8, conds: &mut [Option<bool>]) -> Result<(u64, Option<Pulse>), String> {
    let d = k.d.clone();
    let po = &d.specify.outs[o];
    let now = k.time;
    let ps = &po.bit_paths[b as usize];
    let mut truth = |k: &mut Kernel, pi: usize| -> Result<bool, String> {
        if let Some(t) = conds[pi] {
            return Ok(t);
        }
        let t = match &po.paths[pi].cond {
            None => true,
            // x / z counts as true
            Some(c) => eval(k, c)?.truth() != Some(false),
        };
        conds[pi] = Some(t);
        Ok(t)
    };
    let mut active = Vec::new();
    for &pi in ps {
        let p = &po.paths[pi];
        if !p.ifnone && truth(k, pi)? {
            active.push(pi);
        }
    }
    for &pi in ps {
        let p = &po.paths[pi];
        if p.ifnone {
            let same = |q: &crate::specify::PathDesc| q.srcs.iter().map(|s| &s.name).eq(p.srcs.iter().map(|s| &s.name));
            if !active.iter().any(|&ai| po.paths[ai].cond.is_some() && same(&po.paths[ai])) {
                active.push(pi);
            }
        }
    }
    // the time the sources of path pi last changed, for this output bit
    let time = |pi: usize| -> Option<u64> {
        let p = &po.paths[pi];
        let s = &rt.outs[o].src[pi];
        if p.parallel {
            let j = p.dst_bits.iter().position(|&x| x == b)?;
            s.first().and_then(|x| x.1.get(j).copied().flatten())
        } else {
            s.iter().flat_map(|x| x.1.iter().copied().flatten()).max()
        }
    };
    let latest = active.iter().filter_map(|&pi| time(pi)).max();
    let mut best: Option<(u64, Option<Pulse>)> = None;
    for &pi in &active {
        if latest.is_some() && time(pi) != latest {
            continue;
        }
        let dd = trans(&rt.outs[o].delays[pi], from, to);
        // measured from the source change
        let dd = match latest {
            Some(t) => (t + dd).saturating_sub(now),
            None => dd,
        };
        if best.map_or(true, |(x, _)| dd < x) {
            best = Some((dd, rt.outs[o].pulse[pi]));
        }
    }
    Ok(best.unwrap_or((0, None)))
}

/// `$__sp_node(id)`: the source of node id (or a path source) changed
pub fn update(k: &mut Kernel, id: usize) -> Result<(), String> {
    let d = k.d.clone();
    let nd = &d.specify.nodes[id];
    let mut rt = k.specify.take().ok_or("no specify state")?;
    let r = (|| -> Result<(), String> {
        let (out, ondetect) = match nd.kind {
            NodeKind::Path(o) => {
                sources(k, &mut rt, o)?;
                (Some(o), d.specify.outs[o].ondetect)
            }
            NodeKind::Port => (None, false),
        };
        let now = k.time;
        let w = nd.w.max(1);
        let src = k.get(nd.src, 0);
        let cur = k.get(nd.dst, 0);
        let mut conds = vec![None; out.map_or(0, |o| d.specify.outs[o].paths.len())];
        let mut new = cur.clone();
        let mut write = false;
        for b in 0..w {
            let v = bit4(&src, b);
            let cb = bit4(&cur, b);
            let tgt = rt.nodes[id].q[b as usize].back().map_or(cb, |e| e.1);
            if v == tgt {
                continue;
            }
            let (dl, pl) = match out {
                Some(o) => path_delay(k, &rt, o, b, tgt, v, &mut conds)?,
                None => (trans(&rt.nodes[id].delays[b as usize], tgt, v), rt.nodes[id].pulse[b as usize]),
            };
            let due = now + dl;
            let q = &mut rt.nodes[id].q[b as usize];
            // a transition due earlier cancels the later ones
            q.retain(|e| e.0 < due);
            let tgt = q.back().map_or(cb, |e| e.1);
            if v == tgt {
                continue;
            }
            if let Some(&(pd, _)) = q.back() {
                let (rej, err) = pl.map_or((dl, dl), |p| p.limits(dl));
                let width = due - pd;
                if width < rej {
                    // the pulse is rejected
                    q.pop_back();
                    let tgt = q.back().map_or(cb, |e| e.1);
                    if v != tgt {
                        q.push_back((due, v));
                        if due > now {
                            k.schedule_spec(due, id as u32);
                        }
                    }
                    continue;
                }
                if width < err {
                    // the pulse becomes x: from its leading edge, or now
                    if ondetect {
                        q.pop_back();
                        q.push_back((now, 2));
                    } else {
                        q.back_mut().unwrap().1 = 2;
                    }
                }
            }
            if dl == 0 && q.is_empty() {
                set_bit4(&mut new, w, b, v);
                write = true;
                continue;
            }
            q.push_back((due, v));
            k.schedule_spec(due, id as u32);
        }
        // transitions due now (an x pulse on detection)
        for b in 0..w {
            let q = &mut rt.nodes[id].q[b as usize];
            while let Some(&(t, v)) = q.front() {
                if t > now {
                    break;
                }
                q.pop_front();
                set_bit4(&mut new, w, b, v);
                write = true;
            }
        }
        if write {
            let mut ev = Ev::new(k);
            ev.assign_val(&LV::Var(nd.dst), new, w)?;
        }
        Ok(())
    })();
    k.specify = Some(rt);
    r
}

/// the scheduled transitions of node id due now
pub fn fire(k: &mut Kernel, id: usize) -> Result<(), String> {
    let d = k.d.clone();
    let nd = &d.specify.nodes[id];
    let now = k.time;
    let w = nd.w.max(1);
    let mut rt = match k.specify.take() {
        Some(r) => r,
        None => return Ok(()),
    };
    let mut new = k.get(nd.dst, 0);
    let mut write = false;
    for b in 0..w {
        let q = &mut rt.nodes[id].q[b as usize];
        while let Some(&(t, v)) = q.front() {
            if t > now {
                break;
            }
            q.pop_front();
            set_bit4(&mut new, w, b, v);
            write = true;
        }
    }
    k.specify = Some(rt);
    if write {
        let mut ev = Ev::new(k);
        ev.assign_val(&LV::Var(nd.dst), new, w)?;
    }
    Ok(())
}
