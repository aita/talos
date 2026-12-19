//! Variables a process shares with other writers (see jit::shared_outputs).
//!
//! The JIT's settle pass runs a settled combinational process again after
//! every clock edge, where the interpreter runs it only when woken. That is
//! the same only if nothing else wrote the process's outputs in between: a
//! flop model's `always @(notifier) q <= 1'bx;` run again would undo the
//! clock domain's later `q <= d`. This module finds, per process, whether one
//! of its outputs has another writer that such a run could overwrite
//! observably.

use crate::ir::*;
use std::collections::{HashMap, HashSet};

/// One write: variable, constant element (None: any element) and constant
/// bit range [lo, hi) (None: any bit).
#[derive(Clone, Copy)]
struct W {
    var: VarId,
    elem: Option<u32>,
    bits: Option<(i64, i64)>,
}

fn lv_writes(d: &Design, l: &LV, out: &mut Vec<W>) {
    // (returns the index in `out` of the write a slice of `l` narrows)
    fn go(d: &Design, l: &LV, out: &mut Vec<W>) -> Option<usize> {
        match l {
            LV::Var(v) => {
                out.push(W { var: *v, elem: None, bits: None });
                Some(out.len() - 1)
            }
            LV::Elem(v, idx) => {
                out.push(W { var: *v, elem: const_elem(d, *v, idx), bits: None });
                Some(out.len() - 1)
            }
            LV::Slice { base, idx, c, w, .. } => {
                let k = go(d, base, out)?;
                // (bits of a slice of the whole variable; a variable index:
                // any bit)
                out[k].bits = match (idx, out[k].bits) {
                    (None, Some((lo, _))) => Some((lo + c, lo + c + *w as i64)),
                    (None, None) if !matches!(**base, LV::Slice { .. }) => Some((*c, c + *w as i64)),
                    _ => None,
                };
                Some(k)
            }
            LV::Concat(parts) => {
                parts.iter().for_each(|(p, _)| {
                    go(d, p, out);
                });
                None
            }
            LV::CElem(b, _) => {
                if let Some(v) = root_var(b) {
                    out.push(W { var: v, elem: None, bits: None });
                }
                None
            }
            LV::Prop(..) => {
                if let Some(h) = d.heap_var {
                    out.push(W { var: h, elem: None, bits: None });
                }
                None
            }
        }
    }
    go(d, l, out);
}

/// the writes of a statement (tasks called: their outputs; their bodies are
/// writers of their own, see shared_outputs)
fn stmt_w(d: &Design, s: &Stmt, out: &mut Vec<W>) {
    match s {
        Stmt::Block(_, l) | Stmt::Fork(_, l) => l.iter().for_each(|x| stmt_w(d, x, out)),
        Stmt::Assign(l, _) | Stmt::Nba(l, _, _) => lv_writes(d, l, out),
        Stmt::If(_, a, b) => {
            stmt_w(d, a, out);
            stmt_w(d, b, out)
        }
        Stmt::Case(_, _, items, def) => {
            items.iter().for_each(|(_, b)| stmt_w(d, b, out));
            stmt_w(d, def, out)
        }
        Stmt::For(a, _, b, c) => {
            stmt_w(d, a, out);
            stmt_w(d, b, out);
            stmt_w(d, c, out)
        }
        Stmt::While(_, b) | Stmt::DoWhile(b, _) | Stmt::Repeat(_, b) | Stmt::Forever(b) | Stmt::Line(_, b) | Stmt::Timed(_, b) | Stmt::Wait(_, b) => stmt_w(d, b, out),
        Stmt::VTask(_, _, _, outs) | Stmt::Task(_, _, outs) => outs.iter().for_each(|(l, _)| lv_writes(d, l, out)),
        _ => {
            // (whatever else stmt_writes knows of, without bit ranges)
            let mut more = Vec::new();
            stmt_writes(s, &mut more, d);
            out.extend(more.into_iter().map(|x| W { var: x.var, elem: x.elem, bits: None }));
        }
    }
}

fn overlap(a: &W, b: &W) -> bool {
    let el = a.elem.is_none() || b.elem.is_none() || a.elem == b.elem;
    let bits = match (a.bits, b.bits) {
        (Some(x), Some(y)) => x.0 < y.1 && y.0 < x.1,
        _ => true,
    };
    el && bits
}

/// Per process of `d`: whether it writes bits of a variable that another
/// process, or a task or function body, also writes. A variable every writer
/// assigns before reading it and no other process reads (a loop index the
/// `always @*` blocks of a module share) does not count when all of them run
/// to completion when triggered (static sensitivity, no timing controls):
/// nothing observes the value a repeated run leaves in it.
pub fn shared_outputs(d: &Design) -> Vec<bool> {
    let writes: Vec<Vec<W>> = d
        .procs
        .iter()
        .map(|p| {
            let mut w = Vec::new();
            stmt_w(d, &p.body, &mut w);
            w
        })
        .collect();
    // per variable: (writer, write); writer None: a task or function body
    let mut by_var: HashMap<VarId, Vec<(Option<usize>, W)>> = HashMap::new();
    for (i, w) in writes.iter().enumerate() {
        for x in w {
            by_var.entry(x.var).or_default().push((Some(i), *x));
        }
    }
    for f in &d.funcs {
        let mut w = Vec::new();
        stmt_w(d, &f.body, &mut w);
        for x in w {
            by_var.entry(x.var).or_default().push((None, x));
        }
    }
    // variables read by each process (its sensitivity included), and read
    // before being written
    let mut read_by: HashMap<VarId, Vec<usize>> = HashMap::new();
    let mut early: HashSet<VarId> = HashSet::new();
    for (i, p) in d.procs.iter().enumerate() {
        let mut r = Vec::new();
        stmt_reads(&p.body, &mut r, d);
        r.extend(p.sens.iter().flatten().cloned());
        for s in r {
            let l = read_by.entry(s.var).or_default();
            if !l.contains(&i) {
                l.push(i);
            }
        }
        let mut e = Vec::new();
        stmt_reads_before_write(&p.body, &mut e, d);
        for s in e {
            early.insert(s.var);
        }
    }
    let temp = |v: VarId| {
        let ws = &by_var[&v];
        let comb = |p: usize| d.procs[p].sens.is_some();
        !early.contains(&v)
            && ws.iter().all(|w| w.0.map_or(false, comb))
            && read_by.get(&v).map_or(true, |rs| rs.iter().all(|&r| comb(r) && ws.iter().any(|w| w.0 == Some(r))))
    };
    writes
        .iter()
        .enumerate()
        .map(|(i, w)| w.iter().any(|x| by_var[&x.var].iter().any(|(o, y)| *o != Some(i) && overlap(x, y)) && !temp(x.var)))
        .collect()
}
