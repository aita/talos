//! Constrained randomization (IEEE 1800-2017 clause 18): `obj.randomize()`
//! with class constraints and inline `with` constraints, `std::randomize()`,
//! rand_mode / constraint_mode, pre_randomize / post_randomize.
//!
//! Solver.  The random variables (scalar properties, elements of fixed-size
//! array properties, sizes and elements of dynamic arrays and queues,
//! variables given to std::randomize, recursively the properties of `rand`
//! object handles) get domains: sorted lists of disjoint intervals of their
//! natural (signed or unsigned) values.  Constraints are translated into a
//! native expression tree that is evaluated on 128-bit patterns with the
//! IR's width rules, so a solution satisfies exactly the IR semantics.
//!
//! Distribution.  The variables linked by constraints form independent
//! groups.  A small group (at most 4096 assignments of its propagated
//! domains, no randc, `dist` or `solve before`) is enumerated and one of its
//! solutions is drawn uniformly; the other groups are searched one after the
//! other, so that their choices are independent.  The search is not uniform
//! over the solutions of a large group.
//!
//! Random state.  randomize() of an object uses the object's own generator:
//! objects of classes with random properties or constraints get one at
//! new(), seeded from the creating process's generator (others when
//! srandom() or get_randstate() is first called); std::randomize() uses the
//! generator of the running process (see sim::Rs, IEEE 1800-2017 §18.14),
//! which is also the state of `process::get_randstate()` / `set_randstate()`
//! together with its $urandom seed.
//!
//! The search assigns one variable at a time: `solve before` order first,
//! randc variables next, then the smallest domain.  Values are sampled at
//! random (honouring `dist` weights; randc variables walk their permutation
//! deck).  After each assignment every constraint whose variables are all
//! assigned is checked, and the others are propagated: comparisons whose
//! sides are linear in the variables (and provably free of overflow under
//! the current domains) narrow the bounds of the unassigned variables,
//! `inside` sets and `!=` narrow single variables, and `&&`, `||`, `->`,
//! `!` are followed when the other side is decided.  A dead end backtracks;
//! after a node budget the search restarts with fresh random choices.
//! Dynamic array sizes are solved first (with the constraints that do not
//! involve elements), then the arrays are resized and everything is solved
//! again with the elements.  Soft constraints are all kept when possible,
//! otherwise kept greedily in priority order.  When no solution is found the
//! variables keep their values, a warning is printed and randomize() returns 0.

use crate::cont::AV;
use crate::eval::{Env, Ev, R};
use crate::heap::Obj;
use crate::ir::*;
use crate::value::{self as val, V};
use std::collections::HashMap;
use std::rc::Rc;

type Val = u128;

fn mask(w: u32) -> Val {
    if w >= 128 {
        !0
    } else {
        (1u128 << w) - 1
    }
}

fn sx(v: Val, w: u32) -> i128 {
    if w == 0 || w >= 128 {
        v as i128
    } else {
        ((v << (128 - w)) as i128) >> (128 - w)
    }
}

/// the low bound of the `default` item of a distribution
pub const DIST_DEFAULT: &str = "$__dist_default";

/// the values of a `w`-bit type outside the ranges `r`
fn gaps(r: &[(i128, i128, f64)], w: u32, signed: bool) -> Vec<(i128, i128)> {
    let (mut at, max) = if signed { (-(1i128 << (w - 1)), (1i128 << (w - 1)) - 1) } else { (0, (1i128 << w) - 1) };
    let mut r: Vec<_> = r.iter().map(|x| (x.0, x.1)).collect();
    r.sort_unstable();
    let mut out = Vec::new();
    for (a, b) in r {
        if a > at {
            out.push((at, (a - 1).min(max)));
        }
        at = at.max(b + 1);
    }
    if at <= max {
        out.push((at, max));
    }
    out
}

/// natural value of a pattern
fn nat(v: Val, w: u32, s: bool) -> i128 {
    if s {
        sx(v & mask(w), w)
    } else {
        (v & mask(w)) as i128
    }
}

/// natural range of a width
fn range_of(w: u32, s: bool) -> (i128, i128) {
    let w = w.min(120);
    if s {
        (-(1i128 << (w - 1)), (1i128 << (w - 1)) - 1)
    } else {
        (0, (1i128 << w) - 1)
    }
}

fn v2u(v: &V, w: u32) -> Val {
    let lo = v.lo() as Val;
    let hi = if w > 64 { v.a_word(1) as Val } else { 0 };
    (lo | (hi << 64)) & mask(w)
}

fn u2v(x: Val, w: u32) -> V {
    if w <= 64 {
        V::N((x as u64) & val::mask(w), 0)
    } else {
        V::from_words(w, &[x as u64, (x >> 64) as u64], &[0, 0])
    }
}

// ---------------------------------------------------------------- domains

/// a set of natural values: sorted disjoint inclusive intervals
#[derive(Clone, Debug)]
struct Dom(Vec<(i128, i128)>);

impl Dom {
    fn size(&self) -> u128 {
        self.0.iter().map(|(a, b)| (b - a) as u128 + 1).fold(0u128, |x, y| x.saturating_add(y))
    }
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    fn contains(&self, x: i128) -> bool {
        self.0.iter().any(|(a, b)| *a <= x && x <= *b)
    }
    fn clip(&mut self, lo: i128, hi: i128) {
        self.0 = self.0.iter().filter_map(|(a, b)| {
            let (a, b) = ((*a).max(lo), (*b).min(hi));
            if a <= b {
                Some((a, b))
            } else {
                None
            }
        }).collect();
    }
    fn intersect(&mut self, o: &Dom) {
        let mut out = Vec::new();
        for (a, b) in &self.0 {
            for (c, d) in &o.0 {
                let (lo, hi) = ((*a).max(*c), (*b).min(*d));
                if lo <= hi {
                    out.push((lo, hi));
                }
            }
        }
        out.sort();
        self.0 = out;
    }
    fn remove(&mut self, x: i128) {
        let mut out = Vec::with_capacity(self.0.len() + 1);
        for (a, b) in &self.0 {
            if x < *a || x > *b {
                out.push((*a, *b));
            } else {
                if *a < x {
                    out.push((*a, x - 1));
                }
                if x < *b {
                    out.push((x + 1, *b));
                }
            }
        }
        self.0 = out;
    }
    fn nth(&self, mut k: u128) -> i128 {
        for (a, b) in &self.0 {
            let n = (b - a) as u128 + 1;
            if k < n {
                return a + k as i128;
            }
            k -= n;
        }
        self.0.last().map(|x| x.1).unwrap_or(0)
    }
    fn from_points(mut v: Vec<i128>) -> Dom {
        v.sort();
        v.dedup();
        let mut out: Vec<(i128, i128)> = Vec::new();
        for x in v {
            match out.last_mut() {
                Some(l) if l.1 + 1 == x => l.1 = x,
                _ => out.push((x, x)),
            }
        }
        Dom(out)
    }
    /// the union of intervals
    fn union(mut v: Vec<(i128, i128)>) -> Dom {
        v.sort();
        let mut out: Vec<(i128, i128)> = Vec::new();
        for (a, b) in v {
            match out.last_mut() {
                Some(l) if a <= l.1.saturating_add(1) => l.1 = l.1.max(b),
                _ => out.push((a, b)),
            }
        }
        Dom(out)
    }
    fn min(&self) -> i128 {
        self.0.first().map(|x| x.0).unwrap_or(0)
    }
    fn max(&self) -> i128 {
        self.0.last().map(|x| x.1).unwrap_or(0)
    }
}

// ---------------------------------------------------------------- native expressions

#[derive(Clone, Debug)]
struct SE {
    k: SK,
    w: u32,
    s: bool,
}

#[derive(Clone, Debug)]
enum SK {
    K(Val),
    V(usize),
    Un(UOp, Box<SE>),
    Bin(BOp, Box<SE>, Box<SE>),
    Cond(Box<SE>, Box<SE>, Box<SE>),
    Ext(Box<SE>),
    Slice(Box<SE>, Option<Box<SE>>, i64, i64),
    Concat(Vec<SE>),
    Inside(Box<SE>, Vec<(SE, Option<SE>)>),
    Ones(Box<SE>),
    OneHot(Box<SE>, bool),
    /// real arithmetic (operands and value as IEEE 754 double bit patterns)
    /// and conversions between real and integral values
    Real(RK, Vec<SE>),
    /// an IR expression evaluated by the interpreter (variables written to
    /// storage first), with variable bindings, and the random variables it reads
    Opaque(Rc<Expr>, Rc<Vec<(VarId, V)>>, Rc<Vec<usize>>),
}

/// a real operation
#[derive(Clone, Copy, Debug, PartialEq)]
enum RK {
    Bin(BOp),
    Neg,
    LNot,
    /// integral operand -> real
    ToReal,
    /// real -> integral value of the node's width (rounded)
    FromReal,
}

/// the value of a real operation on operand values (pattern, width, signedness)
fn real_eval(op: RK, w: u32, args: &[(Val, u32, bool)]) -> Option<Val> {
    let f = |i: usize| f64::from_bits(args[i].0 as u64);
    let b = |x: f64| x.to_bits() as Val;
    Some(match op {
        RK::Bin(o) => {
            let (x, y) = (f(0), f(1));
            match o {
                BOp::Add => b(x + y),
                BOp::Sub => b(x - y),
                BOp::Mul => b(x * y),
                BOp::Div => b(x / y),
                BOp::Pow => b(x.powf(y)),
                BOp::Lt => (x < y) as Val,
                BOp::Le => (x <= y) as Val,
                BOp::Gt => (x > y) as Val,
                BOp::Ge => (x >= y) as Val,
                BOp::Eq | BOp::Ceq | BOp::Weq => (x == y) as Val,
                BOp::Ne | BOp::Cne | BOp::Wne => (x != y) as Val,
                BOp::LAnd => (x != 0.0 && y != 0.0) as Val,
                BOp::LOr => (x != 0.0 || y != 0.0) as Val,
                BOp::Impl => (x == 0.0 || y != 0.0) as Val,
                BOp::Equiv => ((x != 0.0) == (y != 0.0)) as Val,
                _ => return None,
            }
        }
        RK::Neg => b(-f(0)),
        RK::LNot => (f(0) == 0.0) as Val,
        RK::ToReal => {
            let (v, aw, s) = args[0];
            b(nat(v, aw, s) as f64)
        }
        RK::FromReal => {
            let x = f(0).round();
            if !x.is_finite() {
                return None;
            }
            (x as i128 as Val) & mask(w)
        }
    })
}

/// a real value as an integer that keeps the order of finite values (the
/// domain of a real random variable)
fn rkey(bits: u64) -> i128 {
    if bits >> 63 == 1 {
        -((bits & !(1u64 << 63)) as i128)
    } else {
        bits as i128
    }
}

/// the bit pattern of a real given by its order key
fn rbits(k: i128) -> u64 {
    if k < 0 {
        ((-k) as u64) | (1u64 << 63)
    } else {
        k as u64
    }
}

/// the largest order key of a finite real
const RKEY_MAX: i128 = 0x7FEF_FFFF_FFFF_FFFF;

impl SE {
    fn k(x: Val, w: u32, s: bool) -> SE {
        SE { k: SK::K(x & mask(w)), w, s }
    }
    fn bool1(b: bool) -> SE {
        SE::k(b as Val, 1, false)
    }
    fn as_k(&self) -> Option<Val> {
        if let SK::K(x) = self.k {
            Some(x)
        } else {
            None
        }
    }
    /// the dependencies of the opaque subexpressions
    fn opaques(&self, out: &mut Vec<Rc<Vec<usize>>>) {
        match &self.k {
            SK::K(_) | SK::V(_) => {}
            SK::Un(_, a) | SK::Ext(a) | SK::Ones(a) | SK::OneHot(a, _) => a.opaques(out),
            SK::Bin(_, a, b) => {
                a.opaques(out);
                b.opaques(out);
            }
            SK::Cond(a, b, c) => {
                a.opaques(out);
                b.opaques(out);
                c.opaques(out);
            }
            SK::Slice(a, i, ..) => {
                a.opaques(out);
                if let Some(i) = i {
                    i.opaques(out);
                }
            }
            SK::Concat(l) => l.iter().for_each(|x| x.opaques(out)),
            SK::Inside(a, l) => {
                a.opaques(out);
                for (x, y) in l {
                    x.opaques(out);
                    if let Some(y) = y {
                        y.opaques(out);
                    }
                }
            }
            SK::Real(_, l) => l.iter().for_each(|x| x.opaques(out)),
            SK::Opaque(_, _, d) => out.push(d.clone()),
        }
    }

    fn vars(&self, out: &mut Vec<usize>) {
        match &self.k {
            SK::K(_) => {}
            SK::V(i) => out.push(*i),
            SK::Un(_, a) | SK::Ext(a) | SK::Ones(a) | SK::OneHot(a, _) => a.vars(out),
            SK::Bin(_, a, b) => {
                a.vars(out);
                b.vars(out);
            }
            SK::Cond(a, b, c) => {
                a.vars(out);
                b.vars(out);
                c.vars(out);
            }
            SK::Slice(a, i, ..) => {
                a.vars(out);
                if let Some(i) = i {
                    i.vars(out);
                }
            }
            SK::Concat(l) => l.iter().for_each(|x| x.vars(out)),
            SK::Inside(a, l) => {
                a.vars(out);
                for (x, y) in l {
                    x.vars(out);
                    if let Some(y) = y {
                        y.vars(out);
                    }
                }
            }
            SK::Real(_, l) => l.iter().for_each(|x| x.vars(out)),
            SK::Opaque(_, _, d) => out.extend(d.iter().copied()),
        }
    }
}

// ---------------------------------------------------------------- problem

/// where a random variable lives
#[derive(Clone, Debug)]
enum Loc {
    /// property of an object; bit offset inside it (-1: the whole property)
    Prop(u64, u32, i64),
    /// a variable word
    Var(VarId, usize),
    /// element of a container object
    El(u64, usize),
    /// the size of the dynamic array / queue held by property (object, index)
    Size(u64, u32),
}

#[derive(Clone, Debug)]
struct RVar {
    loc: Loc,
    w: u32,
    s: bool,
    randc: bool,
    enm: Option<Rc<EnumInfo>>,
    /// current value (kept when the variable is not solved)
    cur: i128,
    /// a real variable: values are order keys (`rkey`) of doubles
    real: bool,
}

/// a random property
#[derive(Clone, Debug)]
enum PK {
    Scalar(usize),
    /// fixed-size array laid out in the property: element width, element variables (LSB first)
    Packed(u32, Vec<usize>),
    /// dynamic array / queue: element storage, size variable, element variables (phase 2)
    Cont(Rc<CTy>, usize, Vec<usize>),
}

#[derive(Clone, Debug)]
struct Con {
    e: SE,
    vars: Vec<usize>,
    soft: bool,
}

#[derive(Default)]
struct Prob {
    vars: Vec<RVar>,
    props: HashMap<(u64, u32), PK>,
    statics: HashMap<(VarId, usize), usize>,
    /// phase 2: container sizes are known and elements are variables
    phase2: bool,
    /// loop / iterator variables bound to native expressions
    subst: HashMap<VarId, SE>,
    /// variable bindings in effect (object handles, loop variables)
    binds: Vec<(VarId, V)>,
    cons: Vec<Con>,
    /// dist weights per variable: (low, high, weight of each value)
    dists: HashMap<usize, Vec<(i128, i128, f64)>>,
    /// solve-before rank per variable
    rank: HashMap<usize, u32>,
    befores: Vec<(Vec<usize>, Vec<usize>)>,
}

enum CE {
    Deferred,
    Err(String),
}

impl From<String> for CE {
    fn from(s: String) -> CE {
        CE::Err(s)
    }
}

type CR<T> = Result<T, CE>;

/// search state
struct St {
    asg: Vec<Option<i128>>,
    doms: Vec<Dom>,
    trail: Vec<(usize, Dom)>,
    nodes: u64,
    budget: u64,
    rng: u64,
    var_cons: Vec<Vec<usize>>,
    /// a dead end was declared after trying sampled values only
    incomplete: bool,
    /// variables whose domain changed since the last propagation step
    changed: Vec<usize>,
    /// bits known from hard constraints (mask, value), used when sampling
    fixed: Vec<(Val, Val)>,
    /// the variables of the group being searched (None: all)
    only: Option<Vec<bool>>,
}

impl St {
    fn rand(&mut self) -> u64 {
        // xorshift64*
        let mut x = self.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u128) -> u128 {
        if n == 0 {
            return 0;
        }
        let r = ((self.rand() as u128) << 64) | self.rand() as u128;
        r % n
    }
    fn set_dom(&mut self, v: usize, d: Dom) {
        let old = std::mem::replace(&mut self.doms[v], d);
        self.trail.push((v, old));
        self.changed.push(v);
    }
}

/// TALOS_RAND_DEBUG set: report solver statistics on stderr
fn debug() -> bool {
    static D: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *D.get_or_init(|| std::env::var("TALOS_RAND_DEBUG").is_ok())
}

/// key of a container variable (not a property) among the random containers
const CVAR: u64 = u64::MAX;
const SIZE_CAP: i128 = 4096;

impl<'a, E: Env> Ev<'a, E> {
    /// `randomize()`: 1 on success, 0 when the constraints cannot be satisfied
    pub fn randomize(&mut self, rc: &RandCall) -> R<V> {
        // the hidden `this` variables of inline and class constraints hold the
        // objects only while randomize() runs: restore them afterwards (to 0,
        // or to the values of an enclosing randomize()) so that they do not
        // keep the objects alive
        let mut hidden: Vec<VarId> = self.env.classes().iter().filter(|c| c.builtin.is_none() && c.this_var != 0).map(|c| c.this_var).collect();
        hidden.extend(rc.with_this);
        let saved: Vec<(VarId, V)> = hidden.into_iter().map(|v| (v, self.env.get(v, 0))).collect();
        let r = self.randomize_x(rc);
        for (v, x) in saved {
            self.env.put(v, 0, x);
        }
        r
    }

    fn randomize_x(&mut self, rc: &RandCall) -> R<V> {
        let root = match &rc.obj {
            Some(o) => {
                let h = self.eval(o)?.lo();
                if self.class_of(h).is_none() {
                    return Err("randomize() of a null object handle".into());
                }
                Some(h)
            }
            None => None,
        };
        if let (Some(h), Some(wv)) = (root, rc.with_this) {
            self.env.put(wv, 0, V::from_u64(64, h));
        }
        // objects taking part: the root and, recursively, the objects of its rand handles
        let mut objs: Vec<u64> = Vec::new();
        if let Some(h) = root {
            self.call_hook(h, true)?;
            objs.push(h);
            let mut k = 0;
            while k < objs.len() {
                let o = objs[k];
                k += 1;
                let only_listed = o == root.unwrap() && !rc.vars.is_empty();
                if only_listed {
                    continue;
                }
                for (idx, f) in self.fields_of(o).into_iter().enumerate() {
                    if f.rand == 0 || self.rand_off(o, idx as u32) {
                        continue;
                    }
                    let mut subs = Vec::new();
                    if f.cls.is_some() {
                        subs.push(self.prop_get(o, idx as u32)?.lo());
                    } else if let Some(ct) = f.ct.as_ref().filter(|c| c.ecls.is_some()) {
                        // a rand array of handles: each object is randomized
                        let hc = self.prop_get(o, idx as u32)?.lo();
                        let _ = ct;
                        match self.env.heap().get(hc) {
                            Some(Obj::Seq(q)) => subs.extend(q.iter().map(|x| x.lo())),
                            Some(Obj::Map(m, _)) => subs.extend(m.values().map(|x| x.lo())),
                            _ => {}
                        }
                    }
                    for sub in subs {
                        if sub != 0 && self.class_of(sub).is_some() && !objs.contains(&sub) {
                            self.call_hook(sub, true)?;
                            objs.push(sub);
                        }
                    }
                }
            }
        }
        let mut p = Prob::default();
        // random variables
        for &o in &objs {
            let listed = Some(o) == root && !rc.vars.is_empty();
            if listed {
                continue;
            }
            let fields = self.fields_of(o);
            for (idx, f) in fields.iter().enumerate() {
                if f.rand != 0 && f.cls.is_none() && !self.rand_off(o, idx as u32) {
                    self.add_prop_var(&mut p, o, idx as u32, f)?;
                }
            }
        }
        // static random properties of the objects' classes (enabled ones, once)
        for &o in &objs {
            if Some(o) == root && !rc.vars.is_empty() {
                continue;
            }
            let c = self.class_of(o).unwrap();
            for (v, mv) in self.env.classes()[c as usize].static_rand.clone() {
                if self.env.get(mv, 0).lo() != 0 && !p.statics.contains_key(&(v, 0)) {
                    let var = self.env.var(v).clone();
                    self.add_listed_var(&mut p, &Expr::new(EK::Var(v), var.w, var.signed))?;
                }
            }
        }
        for x in &rc.vars {
            self.add_listed_var(&mut p, x)?;
        }
        // constraint sources: (items, bindings)
        let mut sources: Vec<(Rc<Vec<RC>>, Vec<(VarId, V)>)> = Vec::new();
        for &o in &objs {
            let c = self.class_of(o).unwrap();
            let cl = self.env.classes()[c as usize].clone();
            let off: Vec<String> = match self.env.heap().get(o) {
                Some(Obj::Class(_, _, Some(m))) => m.cons_off.clone(),
                _ => vec![],
            };
            for cr in &cl.cons {
                if off.contains(&cr.name) {
                    continue;
                }
                if let Some((_, mv)) = cl.static_cons.iter().find(|x| x.0 == cr.name) {
                    if self.env.get(*mv, 0).lo() == 0 {
                        continue;
                    }
                }
                let tv = self.env.classes()[cr.owner as usize].this_var;
                sources.push((Rc::new(cr.items.clone()), vec![(tv, V::from_u64(64, o))]));
            }
        }
        if !rc.with.is_empty() {
            let b = match (root, rc.with_this) {
                (Some(h), Some(wv)) => vec![(wv, V::from_u64(64, h))],
                _ => vec![],
            };
            sources.push((Rc::new(rc.with.clone()), b));
        }
        // an object seeded with srandom() uses its own generator
        let own = root.and_then(|h| match self.env.heap().get_mut(h) {
            Some(Obj::Class(_, _, Some(m))) => m.rng.as_mut().map(|r| {
                let s = *r;
                *r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                s
            }),
            _ => None,
        });
        let seed = match own {
            Some(s) => s,
            None => ((self.env.random() as u64) << 32) | self.env.random() as u64,
        };
        let ok = self.solve_all(&mut p, &sources, seed | 1)?;
        if !ok {
            let what = match root.and_then(|h| self.class_of(h)) {
                Some(c) => format!("{}.randomize()", self.env.classes()[c as usize].name),
                None => "std::randomize()".into(),
            };
            self.env.warn(&format!("{}: the constraints cannot be satisfied; variables unchanged", what));
            return Ok(V::from_u64(32, 0));
        }
        for &o in &objs {
            self.call_hook(o, false)?;
        }
        Ok(V::from_u64(32, 1))
    }

    fn call_hook(&mut self, h: u64, pre: bool) -> R<()> {
        let c = match self.class_of(h) {
            Some(c) => c,
            None => return Ok(()),
        };
        let f = if pre { self.env.classes()[c as usize].pre_rand } else { self.env.classes()[c as usize].post_rand };
        if let Some(f) = f {
            self.call_vals(f, vec![AV::V(V::from_u64(64, h))], false)?;
        }
        Ok(())
    }

    fn fields_of(&mut self, h: u64) -> Vec<FieldRt> {
        match self.class_of(h) {
            Some(c) => self.env.classes()[c as usize].fields.clone(),
            None => vec![],
        }
    }

    fn rand_off(&mut self, h: u64, idx: u32) -> bool {
        match self.env.heap().get(h) {
            Some(Obj::Class(_, _, Some(m))) => m.rand_off.contains(&idx),
            _ => false,
        }
    }

    fn new_var(&mut self, p: &mut Prob, loc: Loc, w: u32, s: bool, randc: bool, enm: Option<Rc<EnumInfo>>) -> usize {
        let cur = self.read_loc(&loc, w, s);
        p.vars.push(RVar { loc, w, s, randc, enm, cur, real: false });
        p.vars.len() - 1
    }

    /// a real random variable (IEEE 1800-2023 18.4)
    fn new_real_var(&mut self, p: &mut Prob, loc: Loc) -> usize {
        let cur = rkey(self.read_loc(&loc, 64, false) as u64);
        p.vars.push(RVar { loc, w: 64, s: false, randc: false, enm: None, cur, real: true });
        p.vars.len() - 1
    }

    /// the handle stored in a container slot (a property, or a variable for CVAR)
    fn cslot_get(&mut self, h: u64, idx: u32) -> u64 {
        if h == CVAR {
            self.env.get(idx, 0).lo()
        } else {
            self.prop_get(h, idx).map(|x| x.lo()).unwrap_or(0)
        }
    }

    fn cslot_set(&mut self, h: u64, idx: u32, hc: u64) {
        if h == CVAR {
            self.env.put(idx, 0, V::from_u64(64, hc));
        } else {
            self.prop_set(h, idx, V::from_u64(64, hc));
        }
    }

    fn read_loc(&mut self, loc: &Loc, w: u32, s: bool) -> i128 {
        let v = match loc {
            Loc::Prop(h, idx, off) => {
                let x = self.prop_get(*h, *idx).unwrap_or_else(|_| V::zero(w));
                if *off < 0 {
                    x
                } else {
                    let fw = self.fields_of(*h).get(*idx as usize).map(|f| f.w).unwrap_or(w);
                    val::get_bits(&x, fw, *off, w)
                }
            }
            Loc::Var(v, off) => self.env.get(*v, *off),
            Loc::El(hc, k) => match self.env.heap().get(*hc) {
                Some(Obj::Seq(q)) => q.get(*k).cloned().unwrap_or_else(|| V::zero(w)),
                _ => V::zero(w),
            },
            Loc::Size(h, idx) => {
                let hc = self.cslot_get(*h, *idx);
                V::from_u64(32, self.env.heap().get(hc).map(|o| o.len()).unwrap_or(0) as u64)
            }
        };
        nat(v2u(&v, w), w, s)
    }

    fn write_loc(&mut self, loc: &Loc, w: u32, x: i128) {
        let v = u2v(x as Val & mask(w), w);
        match loc {
            Loc::Prop(h, idx, off) => {
                if *off < 0 {
                    self.prop_set(*h, *idx, v);
                } else {
                    let fw = self.fields_of(*h).get(*idx as usize).map(|f| f.w).unwrap_or(w);
                    if let Ok(mut cur) = self.prop_get(*h, *idx) {
                        val::set_bits(&mut cur, fw, *off, w, &v);
                        self.prop_set(*h, *idx, cur);
                    }
                }
            }
            Loc::Var(var, off) => self.env.put(*var, *off, v),
            Loc::El(hc, k) => {
                if let Some(Obj::Seq(q)) = self.env.heap().get_mut(*hc) {
                    if let Some(y) = q.get_mut(*k) {
                        *y = v;
                    }
                }
            }
            Loc::Size(..) => {}
        }
    }

    /// register a random property
    fn add_prop_var(&mut self, p: &mut Prob, h: u64, idx: u32, f: &FieldRt) -> R<()> {
        if p.props.contains_key(&(h, idx)) {
            return Ok(());
        }
        let randc = f.rand == 2;
        if let Some(ct) = &f.ct {
            if ct.is_assoc() || ct.econt.is_some() || ct.ecls.is_some() || ct.ereal || ct.est {
                return Ok(());
            }
            let sv = self.new_var(p, Loc::Size(h, idx), 32, true, false, None);
            p.props.insert((h, idx), PK::Cont(ct.clone(), sv, vec![]));
            return Ok(());
        }
        if f.kind == VKind::Real {
            let v = self.new_real_var(p, Loc::Prop(h, idx, -1));
            p.props.insert((h, idx), PK::Scalar(v));
            return Ok(());
        }
        if f.kind != VKind::Logic {
            return Ok(());
        }
        if let Some((ew, n, es, enm)) = &f.leaf {
            let mut elems = Vec::new();
            for k in 0..*n {
                elems.push(self.new_var(p, Loc::Prop(h, idx, (k * ew) as i64), *ew, *es, randc, enm.clone()));
            }
            p.props.insert((h, idx), PK::Packed(*ew, elems));
            return Ok(());
        }
        let v = self.new_var(p, Loc::Prop(h, idx, -1), f.w, f.s, randc, f.enm.clone());
        p.props.insert((h, idx), PK::Scalar(v));
        Ok(())
    }

    /// a variable given in the argument list of randomize()
    fn add_listed_var(&mut self, p: &mut Prob, x: &Expr) -> R<()> {
        match &x.k {
            // randomize(null)
            EK::Const(_) => Ok(()),
            EK::Prop(b, idx) => {
                let h = self.eval(b)?.lo();
                let fields = self.fields_of(h);
                let f = fields.get(*idx as usize).cloned().ok_or("invalid property")?;
                self.add_prop_var(p, h, *idx, &f)
            }
            EK::Var(v) => {
                let var = self.env.var(*v).clone();
                if let (Some(ct), true) = (&var.ct, var.udims.is_empty()) {
                    if ct.is_assoc() || ct.econt.is_some() || ct.ecls.is_some() || ct.ereal || ct.est {
                        return Err(format!("std::randomize of {} is not supported (element type)", var.name));
                    }
                    let key = (CVAR, *v);
                    if !p.props.contains_key(&key) {
                        let sv = self.new_var(p, Loc::Size(CVAR, *v), 32, true, false, None);
                        p.props.insert(key, PK::Cont(ct.clone(), sv, vec![]));
                    }
                    return Ok(());
                }
                if var.ct.is_some() || !matches!(var.kind, VKind::Logic | VKind::Real) {
                    return Err(format!("std::randomize of {} is not supported (only integral and real variables and fixed-size arrays)", var.name));
                }
                for off in 0..var.elems() {
                    if var.kind == VKind::Real {
                        let i = self.new_real_var(p, Loc::Var(*v, off));
                        p.statics.insert((*v, off), i);
                        continue;
                    }
                    let i = self.new_var(p, Loc::Var(*v, off), var.w, var.signed, false, var.enm.clone());
                    p.statics.insert((*v, off), i);
                }
                Ok(())
            }
            EK::Elem(v, idx) => {
                let mut iv = Vec::new();
                for i in idx {
                    iv.push(self.eval(i)?);
                }
                let var = self.env.var(*v).clone();
                let off = crate::eval::elem_offset(&var, &iv, idx).ok_or("randomize: array index out of range")?;
                if var.kind == VKind::Real {
                    let i = self.new_real_var(p, Loc::Var(*v, off));
                    p.statics.insert((*v, off), i);
                    return Ok(());
                }
                let i = self.new_var(p, Loc::Var(*v, off), var.w, var.signed, false, var.enm.clone());
                p.statics.insert((*v, off), i);
                Ok(())
            }
            _ => Err("randomize(): unsupported argument (a variable or property is expected)".into()),
        }
    }

    // ------------------------------------------------------------ phases

    fn solve_all(&mut self, p: &mut Prob, sources: &[(Rc<Vec<RC>>, Vec<(VarId, V)>)], seed: u64) -> R<bool> {
        let has_cont = p.props.values().any(|k| matches!(k, PK::Cont(..)));
        let mut rng = seed;
        for attempt in 0..4 {
            p.phase2 = false;
            self.build(p, sources)?;
            if !has_cont {
                return match self.solve(p, rng)? {
                    Some(a) => {
                        self.commit(p, &a);
                        Ok(true)
                    }
                    None => Ok(false),
                };
            }
            // sizes not constrained keep the current size
            let mut used = vec![false; p.vars.len()];
            for c in &p.cons {
                for v in &c.vars {
                    used[*v] = true;
                }
            }
            let sizes: Vec<usize> = p.props.values().filter_map(|k| if let PK::Cont(_, s, _) = k { Some(*s) } else { None }).collect();
            let a1 = match self.solve_with_doms(p, rng, &|v, d: &mut Dom, rv: &RVar| {
                if sizes.contains(&v) {
                    if used[v] {
                        d.clip(0, SIZE_CAP);
                    } else {
                        *d = Dom(vec![(rv.cur, rv.cur)]);
                    }
                }
            })? {
                Some(a) => a,
                None => return Ok(false),
            };
            // resize the containers, then solve with the elements
            let snapshot = self.resize(p, &a1);
            p.phase2 = true;
            self.build(p, sources)?;
            rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407 + attempt);
            let fixed: Vec<(usize, i128)> = sizes.iter().map(|s| (*s, a1[*s])).collect();
            match self.solve_with_doms(p, rng, &|v, d: &mut Dom, _rv: &RVar| {
                if let Some((_, x)) = fixed.iter().find(|(s, _)| *s == v) {
                    *d = Dom(vec![(*x, *x)]);
                }
            })? {
                Some(a) => {
                    self.commit(p, &a);
                    return Ok(true);
                }
                None => {
                    self.restore(p, snapshot);
                }
            }
        }
        Ok(false)
    }

    /// resize random containers to the solved sizes; returns the previous contents
    fn resize(&mut self, p: &mut Prob, a: &[i128]) -> Vec<(u64, u32, V, Option<Obj>)> {
        let mut snap = Vec::new();
        let keys: Vec<(u64, u32)> = p.props.iter().filter(|(_, k)| matches!(k, PK::Cont(..))).map(|(k, _)| *k).collect();
        for (h, idx) in keys {
            let (ct, sv) = match &p.props[&(h, idx)] {
                PK::Cont(ct, sv, _) => (ct.clone(), *sv),
                _ => unreachable!(),
            };
            let n = a[sv].max(0) as usize;
            let old_h = self.cslot_get(h, idx);
            let old = if old_h != 0 { self.env.heap().get(old_h).cloned() } else { None };
            snap.push((h, idx, V::from_u64(64, old_h), old));
            let mut hc = old_h;
            if hc == 0 {
                hc = self.env.heap().alloc(Obj::empty(&ct));
                self.cslot_set(h, idx, hc);
            }
            let have = match self.env.heap().get(hc) {
                Some(Obj::Seq(q)) => q.len(),
                _ => n,
            };
            let fresh: Vec<V> = (have..n).map(|_| self.fresh_celem(&ct)).collect();
            if let Some(Obj::Seq(q)) = self.env.heap().get_mut(hc) {
                q.truncate(n);
                q.extend(fresh);
            }
            let mut elems = Vec::new();
            for k in 0..n {
                elems.push(self.new_var(p, Loc::El(hc, k), ct.ew, ct.es, false, ct.eenm.clone()));
            }
            p.props.insert((h, idx), PK::Cont(ct, sv, elems));
        }
        snap
    }

    fn restore(&mut self, p: &mut Prob, snap: Vec<(u64, u32, V, Option<Obj>)>) {
        for (h, idx, hv, old) in snap {
            let cur = self.cslot_get(h, idx);
            match old {
                Some(o) => {
                    if let Some(x) = self.env.heap().get_mut(cur) {
                        *x = o;
                    }
                }
                None => {
                    self.cslot_set(h, idx, hv.lo());
                }
            }
            if let Some(PK::Cont(_, _, el)) = p.props.get_mut(&(h, idx)) {
                el.clear();
            }
        }
    }

    fn commit(&mut self, p: &Prob, a: &[i128]) {
        for (i, v) in p.vars.iter().enumerate() {
            if let Some(x) = a.get(i) {
                let x = if v.real { rbits(*x) as i128 } else { *x };
                self.write_loc(&v.loc, v.w, x);
            }
        }
        // randc decks: the values used are removed
        for (i, v) in p.vars.iter().enumerate() {
            if v.randc {
                let key = randc_key(&v.loc);
                if let Some(d) = self.env.heap().randc_get_mut(&key) {
                    let x = a[i] as u64;
                    if let Some(pos) = d.iter().position(|y| *y == x) {
                        d.remove(pos);
                    }
                }
            }
        }
        self.heap_touch();
    }

    // ------------------------------------------------------------ building constraints

    fn build(&mut self, p: &mut Prob, sources: &[(Rc<Vec<RC>>, Vec<(VarId, V)>)]) -> R<()> {
        p.cons.clear();
        p.dists.clear();
        p.befores.clear();
        p.rank.clear();
        for (items, binds) in sources {
            for (v, x) in binds {
                self.env.put(*v, 0, x.clone());
            }
            p.binds = binds.clone();
            let guard = SE::bool1(true);
            for it in items.iter() {
                self.flatten(p, it, &guard, false)?;
            }
        }
        // solve-before ranks
        for _ in 0..8 {
            let mut changed = false;
            for (a, b) in p.befores.clone() {
                let ra = a.iter().map(|v| p.rank.get(v).copied().unwrap_or(0)).max().unwrap_or(0);
                for v in b {
                    let r = p.rank.entry(v).or_insert(0);
                    if *r < ra + 1 {
                        *r = ra + 1;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        Ok(())
    }

    fn add_con(&mut self, p: &mut Prob, guard: &SE, e: SE, soft: bool) {
        let e = to_bool(e);
        let e = if guard.as_k() == Some(1) {
            e
        } else {
            fold(SE { k: SK::Bin(BOp::Impl, Box::new(guard.clone()), Box::new(e)), w: 1, s: false })
        };
        if e.as_k() == Some(1) {
            return;
        }
        let mut vars = Vec::new();
        e.vars(&mut vars);
        vars.sort();
        vars.dedup();
        // the arguments of a function call are solved before the other
        // variables of the constraint
        let mut ops = Vec::new();
        e.opaques(&mut ops);
        for d in ops {
            let rest: Vec<usize> = vars.iter().copied().filter(|v| !d.contains(v)).collect();
            if !rest.is_empty() && d.len() < p.vars.len() {
                p.befores.push((d.to_vec(), rest));
            }
        }
        p.cons.push(Con { e, vars, soft });
    }

    fn flatten(&mut self, p: &mut Prob, it: &RC, guard: &SE, soft_ctx: bool) -> R<()> {
        macro_rules! conv {
            ($e:expr) => {
                match self.conv(p, $e) {
                    Ok(x) => x,
                    Err(CE::Deferred) => return Ok(()),
                    Err(CE::Err(m)) => return Err(m),
                }
            };
        }
        match it {
            RC::Expr(e, soft) => {
                let x = conv!(e);
                self.add_con(p, guard, x, *soft || soft_ctx);
            }
            RC::Impl(c, items) => {
                let c = to_bool(conv!(c));
                let g = and(guard.clone(), c);
                if g.as_k() == Some(0) {
                    return Ok(());
                }
                for x in items {
                    self.flatten(p, x, &g, soft_ctx)?;
                }
            }
            RC::If(c, t, e) => {
                let c = to_bool(conv!(c));
                let gt = and(guard.clone(), c.clone());
                let ge = and(guard.clone(), not(c));
                if gt.as_k() != Some(0) {
                    for x in t {
                        self.flatten(p, x, &gt, soft_ctx)?;
                    }
                }
                if ge.as_k() != Some(0) {
                    for x in e {
                        self.flatten(p, x, &ge, soft_ctx)?;
                    }
                }
            }
            RC::Foreach(arr, iv, items) => {
                let n = match self.cont_len(p, arr)? {
                    Some(n) => n,
                    None => return Ok(()),
                };
                for k in 0..n {
                    self.bind_loop(p, *iv, k as i64);
                    for x in items {
                        self.flatten(p, x, guard, soft_ctx)?;
                    }
                }
                p.subst.remove(iv);
            }
            RC::ForRange(iv, a, b, items) => {
                let (lo, hi) = (*a.min(b), *a.max(b));
                let order: Vec<i64> = if a <= b { (lo..=hi).collect() } else { (lo..=hi).rev().collect() };
                for k in order {
                    self.bind_loop(p, *iv, k);
                    for x in items {
                        self.flatten(p, x, guard, soft_ctx)?;
                    }
                }
                p.subst.remove(iv);
            }
            RC::Dist(x, items) => {
                let xe = conv!(x);
                let mut set = Vec::new();
                let mut ws = Vec::new();
                let mut rest = None;
                for (lo, hi, w, per_range) in items {
                    if matches!(&lo.k, EK::Sys(n, _) if n == DIST_DEFAULT) {
                        let wv = self.eval(w)?;
                        rest = Some(crate::eval::to_i64(&wv, w.w, w.s).unwrap_or(1).max(0) as f64);
                        continue;
                    }
                    let l = conv!(lo);
                    let h = match hi {
                        Some(h) => Some(conv!(h)),
                        None => None,
                    };
                    let wv = self.eval(w)?;
                    let wt = crate::eval::to_i64(&wv, w.w, w.s).unwrap_or(1).max(0) as f64;
                    if let (Some(lk), true) = (l.as_k(), h.as_ref().map(|h| h.as_k().is_some()).unwrap_or(true)) {
                        let ln = nat(lk, l.w, l.s);
                        let hn = h.as_ref().map(|h| nat(h.as_k().unwrap(), h.w, h.s)).unwrap_or(ln);
                        let n = (hn - ln + 1).max(1) as f64;
                        ws.push((ln.min(hn), ln.max(hn), if *per_range { wt / n } else { wt }));
                    }
                    set.push((l, h));
                }
                // `default :/ w`: w is spread over the values of the type of x
                // that no item names; no value is excluded
                if let Some(wt) = rest {
                    if xe.w > 126 {
                        return Err("the default item of a distribution of more than 126 bits is not supported".into());
                    }
                    let gaps = gaps(&ws, xe.w, xe.s);
                    let n: f64 = gaps.iter().map(|(a, b)| (b - a + 1) as f64).sum();
                    ws.extend(gaps.into_iter().map(|(a, b)| (a, b, wt / n)));
                }
                if rest.is_none_or(|w| w == 0.0) {
                    let ins = SE { k: SK::Inside(Box::new(xe.clone()), set), w: 1, s: false };
                    self.add_con(p, guard, ins, soft_ctx);
                }
                if let Some(v) = plain_var(&xe, p) {
                    p.dists.insert(v, ws.into_iter().filter(|w| w.2 > 0.0).collect());
                }
            }
            RC::Unique(xs) => {
                let mut items = Vec::new();
                for x in xs {
                    if x.ct.is_some() {
                        match self.cont_elems(p, x)? {
                            Some(l) => items.extend(l),
                            None => return Ok(()),
                        }
                    } else if let Some(l) = self.packed_elems(p, x)? {
                        items.extend(l);
                    } else {
                        items.push(conv!(x));
                    }
                }
                let w = items.iter().map(|x| x.w).max().unwrap_or(1);
                for i in 0..items.len() {
                    for j in i + 1..items.len() {
                        let (a, b) = (&items[i], &items[j]);
                        let s = a.s && b.s;
                        let e = SE { k: SK::Bin(BOp::Ne, Box::new(ext(a.clone(), w, s)), Box::new(ext(b.clone(), w, s))), w: 1, s: false };
                        self.add_con(p, guard, e, soft_ctx);
                    }
                }
            }
            RC::Before(a, b) => {
                let mut va = Vec::new();
                for x in a {
                    let e = conv!(x);
                    e.vars(&mut va);
                }
                let mut vb = Vec::new();
                for x in b {
                    let e = conv!(x);
                    e.vars(&mut vb);
                }
                p.befores.push((va, vb));
            }
        }
        Ok(())
    }

    /// elements of a fixed-size array property, if `x` is one
    fn packed_elems(&mut self, p: &Prob, x: &Expr) -> R<Option<Vec<SE>>> {
        let EK::Prop(b, idx) = &x.k else { return Ok(None) };
        if self.mentions_random(p, b)? {
            return Ok(None);
        }
        let h = self.eval(b)?.lo();
        if let Some(PK::Packed(ew, el)) = p.props.get(&(h, *idx)) {
            return Ok(Some(el.iter().map(|i| SE { k: SK::V(*i), w: *ew, s: false }).collect()));
        }
        let fields = self.fields_of(h);
        if let Some(FieldRt { leaf: Some((ew, n, es, _)), .. }) = fields.get(*idx as usize) {
            if x.w > 120 {
                return Ok(None);
            }
            let v = v2u(&self.eval(x)?, x.w);
            let mut out = Vec::new();
            for k in 0..*n {
                out.push(SE::k((v >> (k * ew)) & mask(*ew), *ew, *es));
            }
            return Ok(Some(out));
        }
        Ok(None)
    }

    fn bind_loop(&mut self, p: &mut Prob, iv: VarId, k: i64) {
        let w = self.env.var(iv).w;
        self.env.put(iv, 0, V::from_i64(w, k));
        p.subst.insert(iv, SE::k(k as Val, w, true));
        p.binds.retain(|(v, _)| *v != iv);
        p.binds.push((iv, V::from_i64(w, k)));
    }

    /// the random container a storage expression designates
    fn rand_cont(&mut self, p: &Prob, e: &Expr) -> R<Option<(u64, u32)>> {
        if let EK::Var(v) = &e.k {
            if p.props.contains_key(&(CVAR, *v)) {
                return Ok(Some((CVAR, *v)));
            }
        }
        if let EK::Prop(b, idx) = &e.k {
            if self.mentions_random(p, b)? {
                return Ok(None);
            }
            let h = self.eval(b)?.lo();
            if let Some(PK::Cont(..)) = p.props.get(&(h, *idx)) {
                return Ok(Some((h, *idx)));
            }
        }
        Ok(None)
    }

    /// length of a container for a foreach (None: a random container in phase 1)
    fn cont_len(&mut self, p: &Prob, arr: &Expr) -> R<Option<usize>> {
        if let Some(key) = self.rand_cont(p, arr)? {
            if !p.phase2 {
                return Ok(None);
            }
            if let Some(PK::Cont(_, _, el)) = p.props.get(&key) {
                return Ok(Some(el.len()));
            }
        }
        let h = self.handle_of(arr)?;
        Ok(Some(self.env.heap().get(h).map(|o| o.len()).unwrap_or(0)))
    }

    /// elements of a container as native expressions (None: unknown yet)
    fn cont_elems(&mut self, p: &mut Prob, arr: &Expr) -> R<Option<Vec<SE>>> {
        let ct = arr.ct.clone().unwrap();
        if let Some(key) = self.rand_cont(p, arr)? {
            if !p.phase2 {
                return Ok(None);
            }
            if let Some(PK::Cont(_, _, el)) = p.props.get(&key) {
                return Ok(Some(el.iter().map(|i| SE { k: SK::V(*i), w: ct.ew, s: ct.es }).collect()));
            }
        }
        let h = self.handle_of(arr)?;
        let items: Vec<V> = match self.env.heap().get(h) {
            Some(Obj::Seq(q)) => q.iter().cloned().collect(),
            Some(Obj::Map(m, _)) => m.values().cloned().collect(),
            _ => vec![],
        };
        Ok(Some(items.iter().map(|x| SE::k(v2u(x, ct.ew), ct.ew, ct.es)).collect()))
    }

    // ------------------------------------------------------------ IR -> native

    /// does an expression read random variables
    fn mentions_random(&mut self, p: &Prob, e: &Expr) -> R<bool> {
        Ok(match &e.k {
            EK::Const(_) => false,
            EK::Var(v) => p.statics.keys().any(|(x, _)| x == v) || matches!(p.subst.get(v), Some(se) if se.as_k().is_none()),
            EK::Elem(v, idx) => p.statics.keys().any(|(x, _)| x == v) || idx.iter().any(|i| self.mentions_random(p, i).unwrap_or(true)),
            EK::Prop(b, idx) => {
                if self.mentions_random(p, b)? {
                    return Ok(true);
                }
                let h = self.eval(b)?.lo();
                p.props.contains_key(&(h, *idx))
            }
            EK::Call(_, args) | EK::VCall(_, _, args) => {
                // a method may read the properties of the object passed to it
                args.iter().any(|a| a.cls.is_some()) || args.iter().any(|a| self.mentions_random(p, a).unwrap_or(true))
            }
            EK::Randomize(_) | EK::New(..) | EK::DynCast(..) | EK::AssignE(..) => true,
            _ => {
                let mut r = false;
                for c in children(e) {
                    if self.mentions_random(p, c)? {
                        r = true;
                        break;
                    }
                }
                r
            }
        })
    }

    /// a part of a property at a known bit offset: (object, property, offset)
    fn prop_slice(&mut self, p: &mut Prob, e: &Expr) -> CR<Option<(u64, u32, i64)>> {
        match &e.k {
            EK::Prop(b, pidx) => {
                if self.mentions_random(p, b)? {
                    return Ok(None);
                }
                Ok(Some((self.eval(b)?.lo(), *pidx, 0)))
            }
            EK::Slice { base, idx, mul, c } => {
                let Some((h, pidx, o)) = self.prop_slice(p, base)? else { return Ok(None) };
                let off = match idx {
                    None => *c,
                    Some(i) => match self.conv(p, i)?.as_k() {
                        Some(k) => mul * nat(k, i.w, i.s) as i64 + c,
                        None => return Ok(None),
                    },
                };
                Ok(Some((h, pidx, o + off)))
            }
            _ => Ok(None),
        }
    }

    fn konst(&mut self, e: &Expr) -> CR<SE> {
        let v = self.eval(e)?;
        Ok(SE::k(v2u(&v, e.w), e.w, e.s))
    }

    fn opaque(&mut self, p: &mut Prob, e: &Expr) -> CR<SE> {
        // a function call reads the random variables of its arguments
        // (they are solved before it, IEEE 1800-2017 18.5.12); the handle
        // of the object of a method is not one
        if let EK::Call(_, args) | EK::VCall(_, _, args) = &e.k {
            let mut deps = Vec::new();
            let mut ok = true;
            for a in args.iter() {
                if a.cls.is_some() || a.ct.is_some() || !self.mentions_random(p, a)? {
                    continue;
                }
                match self.conv(p, a) {
                    Ok(se) => se.vars(&mut deps),
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                deps.sort_unstable();
                deps.dedup();
                return Ok(SE { k: SK::Opaque(Rc::new(e.clone()), Rc::new(p.binds.clone()), Rc::new(deps)), w: e.w, s: e.s });
            }
        }
        // the random variables an opaque expression reads: all of them, conservatively
        let deps: Vec<usize> = (0..p.vars.len()).filter(|i| !matches!(p.vars[*i].loc, Loc::Size(..)) || !p.phase2).collect();
        Ok(SE { k: SK::Opaque(Rc::new(e.clone()), Rc::new(p.binds.clone()), Rc::new(deps)), w: e.w, s: e.s })
    }

    fn conv(&mut self, p: &mut Prob, e: &Expr) -> CR<SE> {
        let (w, s) = (e.w, e.s);
        let mk = |k: SK| fold(SE { k, w, s });
        if e.real || e.st {
            if !self.mentions_random(p, e)? {
                return self.konst(e);
            }
            if e.st {
                return Err(CE::Err("string values depending on random variables in constraints are not supported".into()));
            }
        }
        // real operations
        match &e.k {
            EK::Bin(op, a, b) if a.real || b.real => {
                let a = self.conv(p, a)?;
                let b = self.conv(p, b)?;
                return Ok(fold(SE { k: SK::Real(RK::Bin(*op), vec![a, b]), w, s }));
            }
            EK::Un(op @ (UOp::Neg | UOp::LNot), a) if a.real => {
                let a = self.conv(p, a)?;
                let rk = if *op == UOp::Neg { RK::Neg } else { RK::LNot };
                return Ok(fold(SE { k: SK::Real(rk, vec![a]), w, s }));
            }
            EK::ToReal(a) => {
                let a = self.conv(p, a)?;
                return Ok(fold(SE { k: SK::Real(RK::ToReal, vec![a]), w, s }));
            }
            EK::FromReal(a) => {
                let a = self.conv(p, a)?;
                return Ok(fold(SE { k: SK::Real(RK::FromReal, vec![a]), w, s }));
            }
            EK::Inside(a, items) if a.real => {
                // a == x || (a >= lo && a <= hi) || ...
                let x = self.conv(p, a)?;
                let cmp = |op: BOp, y: SE| fold(SE { k: SK::Real(RK::Bin(op), vec![x.clone(), y]), w: 1, s: false });
                let mut acc: Option<SE> = None;
                for it in items {
                    let t = match it {
                        InsideItem::Val(v) => cmp(BOp::Eq, self.conv_as_real(p, v)?),
                        InsideItem::Range(lo, hi) => {
                            let l = cmp(BOp::Ge, self.conv_as_real(p, lo)?);
                            let h = cmp(BOp::Le, self.conv_as_real(p, hi)?);
                            and(l, h)
                        }
                    };
                    acc = Some(match acc {
                        None => t,
                        Some(a) => fold(SE { k: SK::Bin(BOp::LOr, Box::new(a), Box::new(t)), w: 1, s: false }),
                    });
                }
                let acc = acc.unwrap_or_else(|| SE::bool1(false));
                return Ok(acc);
            }
            _ => {}
        }
        Ok(match &e.k {
            EK::Const(v) => SE::k(v2u(v, w), w, s),
            EK::Var(v) => {
                if let Some(se) = p.subst.get(v) {
                    let mut x = se.clone();
                    x.w = w;
                    x.s = s;
                    return Ok(fold(x));
                }
                match p.statics.get(&(*v, 0)) {
                    Some(i) if !self.env.var(*v).is_array() => SE { k: SK::V(*i), w, s },
                    _ => self.konst(e)?,
                }
            }
            EK::Elem(v, idx) => {
                if p.statics.keys().any(|(x, _)| x == v) {
                    let mut iv = Vec::new();
                    for i in idx {
                        let c = self.conv(p, i)?;
                        match c.as_k() {
                            Some(k) => iv.push(u2v(k, i.w)),
                            None => return self.opaque(p, e),
                        }
                    }
                    let var = self.env.var(*v).clone();
                    match crate::eval::elem_offset(&var, &iv, idx).and_then(|o| p.statics.get(&(*v, o))) {
                        Some(i) => SE { k: SK::V(*i), w, s },
                        None => SE::k(0, w, s),
                    }
                } else if idx.iter().any(|i| self.mentions_random(p, i).unwrap_or(true)) {
                    self.opaque(p, e)?
                } else {
                    self.konst(e)?
                }
            }
            EK::Prop(b, idx) => {
                if self.mentions_random(p, b)? {
                    return self.opaque(p, e);
                }
                let h = self.eval(b)?.lo();
                match p.props.get(&(h, *idx)).cloned() {
                    Some(PK::Scalar(i)) => SE { k: SK::V(i), w, s },
                    Some(PK::Packed(ew, el)) => {
                        let parts = el.iter().rev().map(|i| SE { k: SK::V(*i), w: ew, s: false }).collect();
                        SE { k: SK::Concat(parts), w, s }
                    }
                    Some(PK::Cont(..)) => return Err(CE::Err("a dynamic array used as a value in a constraint".into())),
                    None => self.konst(e)?,
                }
            }
            EK::Slice { base, idx, mul, c } => {
                // elements (or whole rows) of a fixed-size array property
                if let Some((h, pidx, off)) = self.prop_slice(p, e)? {
                    if let Some(PK::Packed(ew, el)) = p.props.get(&(h, pidx)).cloned() {
                        let ew64 = ew as i64;
                        let (k0, n) = (off / ew64, (w / ew) as i64);
                        if w % ew == 0 && off >= 0 && off % ew64 == 0 && ((k0 + n) as usize) <= el.len() {
                            if n == 1 {
                                return Ok(SE { k: SK::V(el[k0 as usize]), w, s });
                            }
                            let parts = (k0..k0 + n).rev().map(|k| SE { k: SK::V(el[k as usize]), w: ew, s: false }).collect();
                            return Ok(SE { k: SK::Concat(parts), w, s });
                        }
                    }
                }
                let b = self.conv(p, base)?;
                let i = match idx {
                    Some(i) => Some(Box::new(self.conv(p, i)?)),
                    None => None,
                };
                mk(SK::Slice(Box::new(b), i, *mul, *c))
            }
            EK::CIdx(b, i) => {
                if let Some(key) = self.rand_cont(p, b)? {
                    if !p.phase2 {
                        return Err(CE::Deferred);
                    }
                    let ic = self.conv(p, i)?;
                    let k = match ic.as_k() {
                        Some(k) => nat(k, i.w, i.s),
                        None => return Err(CE::Err("an array index depending on random variables in a constraint is not supported".into())),
                    };
                    if let Some(PK::Cont(_, _, el)) = p.props.get(&key) {
                        if k >= 0 && (k as usize) < el.len() {
                            return Ok(SE { k: SK::V(el[k as usize]), w, s });
                        }
                    }
                    return Ok(SE::k(0, w, s));
                }
                if self.mentions_random(p, i)? {
                    return self.opaque(p, e);
                }
                self.konst(e)?
            }
            EK::CCall(cc) => {
                if let Some(key) = self.rand_cont(p, &cc.base)? {
                    match cc.m {
                        CM::Size => {
                            if !p.phase2 {
                                if let Some(PK::Cont(_, sv, _)) = p.props.get(&key) {
                                    return Ok(ext(SE { k: SK::V(*sv), w: 32, s: true }, w, s));
                                }
                            }
                            let n = match p.props.get(&key) {
                                Some(PK::Cont(_, _, el)) => el.len(),
                                _ => 0,
                            };
                            return Ok(SE::k(n as Val, w, s));
                        }
                        CM::Sum | CM::Product | CM::And | CM::Or | CM::Xor => {
                            if !p.phase2 {
                                return Err(CE::Deferred);
                            }
                            return self.reduce(p, cc, w, s);
                        }
                        _ => return Err(CE::Err("unsupported array method on a random array in a constraint".into())),
                    }
                }
                if matches!(cc.m, CM::Sum | CM::Product | CM::And | CM::Or | CM::Xor) && cc.base.ct.is_some() && self.mentions_random(p, e)? {
                    return self.reduce(p, cc, w, s);
                }
                if self.mentions_random(p, e)? {
                    return self.opaque(p, e);
                }
                self.konst(e)?
            }
            EK::Un(op, a) => {
                let a = self.conv(p, a)?;
                mk(SK::Un(*op, Box::new(a)))
            }
            EK::Bin(op, a, b) => {
                let a = self.conv(p, a)?;
                let b = self.conv(p, b)?;
                mk(SK::Bin(*op, Box::new(a), Box::new(b)))
            }
            EK::Cond(c, a, b) => {
                let c = self.conv(p, c)?;
                let a = self.conv(p, a)?;
                let b = self.conv(p, b)?;
                mk(SK::Cond(Box::new(c), Box::new(a), Box::new(b)))
            }
            EK::Ext(a) => {
                let a = self.conv(p, a)?;
                mk(SK::Ext(Box::new(a)))
            }
            EK::Concat(l) => {
                let mut v = Vec::new();
                for x in l {
                    v.push(self.conv(p, x)?);
                }
                mk(SK::Concat(v))
            }
            EK::Repl(n, a) => {
                let a = self.conv(p, a)?;
                mk(SK::Concat((0..*n).map(|_| a.clone()).collect()))
            }
            EK::Inside(a, items) => {
                let a = self.conv(p, a)?;
                let mut v = Vec::new();
                for it in items {
                    match it {
                        InsideItem::Val(x) => {
                            if let Some(ct) = &x.ct {
                                let _ = ct;
                                match self.cont_elems(p, x)? {
                                    Some(l) => v.extend(l.into_iter().map(|y| (y, None))),
                                    None => return Err(CE::Deferred),
                                }
                            } else {
                                v.push((self.conv(p, x)?, None));
                            }
                        }
                        InsideItem::Range(x, y) => v.push((self.conv(p, x)?, Some(self.conv(p, y)?))),
                    }
                }
                mk(SK::Inside(Box::new(a), v))
            }
            EK::Sys(n, args) if n == "$__2state" && args.len() == 1 => {
                let a = self.conv(p, &args[0])?;
                let mut a = a;
                a.w = w;
                a.s = s;
                a
            }
            EK::Sys(n, args) if (n == "$countones" || n == "$onehot" || n == "$onehot0") && args.len() == 1 && self.mentions_random(p, e)? => {
                let a = self.conv(p, &args[0])?;
                match n.as_str() {
                    "$countones" => mk(SK::Ones(Box::new(a))),
                    "$onehot" => mk(SK::OneHot(Box::new(a), false)),
                    _ => mk(SK::OneHot(Box::new(a), true)),
                }
            }
            _ => {
                if self.mentions_random(p, e)? {
                    self.opaque(p, e)?
                } else {
                    self.konst(e)?
                }
            }
        })
    }

    /// a value converted to real
    fn conv_as_real(&mut self, p: &mut Prob, e: &Expr) -> CR<SE> {
        let x = self.conv(p, e)?;
        if e.real {
            return Ok(x);
        }
        Ok(fold(SE { k: SK::Real(RK::ToReal, vec![x]), w: 64, s: false }))
    }

    /// sum / product / and / or / xor of a container's elements (optionally `with`)
    fn reduce(&mut self, p: &mut Prob, cc: &CCall, w: u32, s: bool) -> CR<SE> {
        let ct = cc.base.ct.clone().unwrap();
        let elems = match self.cont_elems(p, &cc.base)? {
            Some(l) => l,
            None => return Err(CE::Deferred),
        };
        let op = match cc.m {
            CM::Sum => BOp::Add,
            CM::Product => BOp::Mul,
            CM::And => BOp::And,
            CM::Or => BOp::Or,
            _ => BOp::Xor,
        };
        let mut acc: Option<SE> = None;
        for (k, el) in elems.into_iter().enumerate() {
            let term = match &cc.with {
                Some((iv, xv, we)) => {
                    let mut el = el;
                    el.w = ct.ew;
                    el.s = ct.es;
                    p.subst.insert(*iv, el);
                    p.subst.insert(*xv, SE::k(k as Val, 32, true));
                    let r = self.conv(p, we);
                    p.subst.remove(iv);
                    p.subst.remove(xv);
                    r?
                }
                None => el,
            };
            let term = ext(term, w, s);
            acc = Some(match acc {
                None => term,
                Some(a) => fold(SE { k: SK::Bin(op, Box::new(a), Box::new(term)), w, s }),
            });
        }
        Ok(acc.unwrap_or_else(|| match op {
            BOp::Mul => SE::k(1, w, s),
            BOp::And => SE::k(!0, w, s),
            _ => SE::k(0, w, s),
        }))
    }

    // ------------------------------------------------------------ evaluation

    fn ev(&mut self, p: &Prob, e: &SE, a: &[Option<i128>]) -> Option<Val> {
        let w = e.w;
        let m = mask(w);
        Some(match &e.k {
            SK::K(x) => *x,
            SK::V(i) if p.vars[*i].real => rbits(a[*i]?) as Val,
            SK::V(i) => (a[*i]? as Val) & m,
            SK::Real(op, l) => {
                let mut args = Vec::with_capacity(l.len());
                for x in l {
                    args.push((self.ev(p, x, a)? & mask(x.w), x.w, x.s));
                }
                return real_eval(*op, w, &args);
            }
            SK::Un(op, x) => {
                let v = self.ev(p, x, a)?;
                let xw = x.w;
                match op {
                    UOp::Neg => v.wrapping_neg() & m,
                    UOp::Not => !v & m,
                    UOp::LNot => (v & mask(xw) == 0) as Val,
                    UOp::RAnd => (v & mask(xw) == mask(xw)) as Val,
                    UOp::ROr => (v & mask(xw) != 0) as Val,
                    UOp::RXor => ((v & mask(xw)).count_ones() & 1) as Val,
                    UOp::RNand => (v & mask(xw) != mask(xw)) as Val,
                    UOp::RNor => (v & mask(xw) == 0) as Val,
                    UOp::RXnor => (1 - ((v & mask(xw)).count_ones() & 1)) as Val,
                }
            }
            SK::Bin(op, x, y) => {
                match op {
                    BOp::LAnd => {
                        let l = self.ev(p, x, a).map(|v| v != 0);
                        if l == Some(false) {
                            return Some(0);
                        }
                        let r = self.ev(p, y, a).map(|v| v != 0);
                        return match (l, r) {
                            (_, Some(false)) => Some(0),
                            (Some(true), Some(true)) => Some(1),
                            _ => None,
                        };
                    }
                    BOp::LOr | BOp::Impl => {
                        let l = self.ev(p, x, a).map(|v| v != 0);
                        let l = if *op == BOp::Impl { l.map(|b| !b) } else { l };
                        if l == Some(true) {
                            return Some(1);
                        }
                        let r = self.ev(p, y, a).map(|v| v != 0);
                        return match (l, r) {
                            (_, Some(true)) => Some(1),
                            (Some(false), Some(false)) => Some(0),
                            _ => None,
                        };
                    }
                    BOp::Equiv => {
                        let l = self.ev(p, x, a)? != 0;
                        let r = self.ev(p, y, a)? != 0;
                        return Some((l == r) as Val);
                    }
                    _ => {}
                }
                let u = self.ev(p, x, a)? & mask(x.w);
                let v = self.ev(p, y, a)? & mask(y.w);
                let sg = x.s && y.s;
                let cw = x.w;
                let cmp = |o: BOp| -> Val {
                    let (l, r) = if sg { (sx(u, cw), sx(v, cw)) } else { (u as i128, v as i128) };
                    let b = match o {
                        BOp::Lt => {
                            if sg {
                                l < r
                            } else {
                                u < v
                            }
                        }
                        BOp::Le => {
                            if sg {
                                l <= r
                            } else {
                                u <= v
                            }
                        }
                        BOp::Gt => {
                            if sg {
                                l > r
                            } else {
                                u > v
                            }
                        }
                        _ => {
                            if sg {
                                l >= r
                            } else {
                                u >= v
                            }
                        }
                    };
                    b as Val
                };
                match op {
                    BOp::Add => u.wrapping_add(v) & m,
                    BOp::Sub => u.wrapping_sub(v) & m,
                    BOp::Mul => u.wrapping_mul(v) & m,
                    BOp::Div | BOp::Mod => {
                        if v & m == 0 {
                            return None;
                        }
                        if sg {
                            let (l, r) = (sx(u, w), sx(v, w));
                            let q = if *op == BOp::Div { l.wrapping_div(r) } else { l.wrapping_rem(r) };
                            (q as Val) & m
                        } else if *op == BOp::Div {
                            (u / v) & m
                        } else {
                            (u % v) & m
                        }
                    }
                    BOp::Pow => {
                        let mut r: Val = 1;
                        let mut b = u;
                        let mut ex = v;
                        if y.s && sx(v, y.w) < 0 {
                            return Some(0);
                        }
                        let mut n = 0;
                        while ex > 0 && n < 200 {
                            if ex & 1 == 1 {
                                r = r.wrapping_mul(b);
                            }
                            b = b.wrapping_mul(b);
                            ex >>= 1;
                            n += 1;
                        }
                        r & m
                    }
                    BOp::And => u & v & m,
                    BOp::Or => (u | v) & m,
                    BOp::Xor => (u ^ v) & m,
                    BOp::Xnor => !(u ^ v) & m,
                    BOp::Shl | BOp::Ashl => {
                        if v >= w as Val {
                            0
                        } else {
                            (u << v) & m
                        }
                    }
                    BOp::Shr => {
                        if v >= 128 {
                            0
                        } else {
                            (u & m) >> v
                        }
                    }
                    BOp::Ashr => {
                        if x.s {
                            let sv = sx(u, w);
                            let sh = v.min(127) as u32;
                            ((sv >> sh) as Val) & m
                        } else if v >= 128 {
                            0
                        } else {
                            (u & m) >> v
                        }
                    }
                    BOp::Eq | BOp::Ceq | BOp::Weq => (u == v) as Val,
                    BOp::Ne | BOp::Cne | BOp::Wne => (u != v) as Val,
                    BOp::Lt | BOp::Le | BOp::Gt | BOp::Ge => cmp(*op),
                    _ => return None,
                }
            }
            SK::Cond(c, x, y) => {
                if self.ev(p, c, a)? & mask(c.w) != 0 {
                    self.ev(p, x, a)?
                } else {
                    self.ev(p, y, a)?
                }
            }
            SK::Ext(x) => {
                let v = self.ev(p, x, a)? & mask(x.w);
                if e.s && x.w < w {
                    (sx(v, x.w) as Val) & m
                } else {
                    v & m
                }
            }
            SK::Slice(b, i, mul, c) => {
                let v = self.ev(p, b, a)?;
                let off = match i {
                    None => *c,
                    Some(i) => {
                        let iv = self.ev(p, i, a)?;
                        *mul * nat(iv, i.w, i.s) as i64 + c
                    }
                };
                if off < 0 || off >= 128 {
                    0
                } else {
                    (v >> off) & m
                }
            }
            SK::Concat(l) => {
                let mut r: Val = 0;
                for x in l {
                    let v = self.ev(p, x, a)? & mask(x.w);
                    r = if x.w >= 128 { v } else { (r << x.w) | v };
                }
                r & m
            }
            SK::Inside(x, items) => {
                let v = self.ev(p, x, a)?;
                let mut unk = false;
                for (lo, hi) in items {
                    let cw = x.w.max(lo.w).max(hi.as_ref().map(|h| h.w).unwrap_or(0));
                    let l = match self.ev(p, lo, a) {
                        Some(l) => l,
                        None => {
                            unk = true;
                            continue;
                        }
                    };
                    let hit = match hi {
                        None => (v & mask(cw)) == (l & mask(cw)),
                        Some(h) => match self.ev(p, h, a) {
                            Some(hv) => {
                                let sg = x.s && lo.s && h.s;
                                if sg {
                                    let (vv, ll, hh) = (sx(v, cw), sx(l, cw), sx(hv, cw));
                                    ll <= vv && vv <= hh
                                } else {
                                    let (vv, ll, hh) = (v & mask(cw), l & mask(cw), hv & mask(cw));
                                    ll <= vv && vv <= hh
                                }
                            }
                            None => {
                                unk = true;
                                false
                            }
                        },
                    };
                    if hit {
                        return Some(1);
                    }
                }
                if unk {
                    return None;
                }
                0
            }
            SK::Ones(x) => (self.ev(p, x, a)? & mask(x.w)).count_ones() as Val & m,
            SK::OneHot(x, zero_ok) => {
                let c = (self.ev(p, x, a)? & mask(x.w)).count_ones();
                (c == 1 || (*zero_ok && c == 0)) as Val
            }
            SK::Opaque(ex, binds, deps) => {
                if deps.iter().any(|d| a[*d].is_none()) {
                    return None;
                }
                for d in deps.iter() {
                    let rv = &p.vars[*d];
                    if !matches!(rv.loc, Loc::Size(..)) {
                        let (loc, vw) = (rv.loc.clone(), rv.w);
                        let x = a[*d].unwrap();
                        let x = if rv.real { rbits(x) as i128 } else { x };
                        self.write_loc(&loc, vw, x);
                    }
                }
                for (v, x) in binds.iter() {
                    self.env.put(*v, 0, x.clone());
                }
                match self.eval(ex) {
                    Ok(v) if !v.has_xz() => v2u(&v, w),
                    _ => return None,
                }
            }
        })
    }

    // ------------------------------------------------------------ search

    fn solve(&mut self, p: &Prob, seed: u64) -> R<Option<Vec<i128>>> {
        self.solve_with_doms(p, seed, &|_, _: &mut Dom, _: &RVar| {})
    }

    /// solve with all soft constraints if possible, else keep them greedily by priority
    fn solve_with_doms(&mut self, p: &Prob, seed: u64, adj: &dyn Fn(usize, &mut Dom, &RVar)) -> R<Option<Vec<i128>>> {
        let hard: Vec<usize> = (0..p.cons.len()).filter(|i| !p.cons[*i].soft).collect();
        let softs: Vec<usize> = (0..p.cons.len()).filter(|i| p.cons[*i].soft).collect();
        let mut all = hard.clone();
        all.extend(softs.iter().copied());
        if let Some(a) = self.search(p, &all, seed, adj)? {
            return Ok(Some(a));
        }
        if softs.is_empty() {
            return Ok(None);
        }
        // later constraints have higher priority
        let mut kept = hard;
        for s in softs.iter().rev() {
            let mut t = kept.clone();
            t.push(*s);
            if self.search(p, &t, seed ^ (*s as u64 + 1), adj)?.is_some() {
                kept = t;
            }
        }
        self.search(p, &kept, seed ^ 0x55, adj)
    }

    fn init_dom(&self, p: &Prob, v: usize) -> Dom {
        let rv = &p.vars[v];
        if let Some(e) = &rv.enm {
            return Dom::from_points(e.items.iter().map(|(_, x)| nat(v2u(x, e.w), rv.w, rv.s)).collect());
        }
        if let Loc::Size(..) = rv.loc {
            return Dom(vec![(0, SIZE_CAP)]);
        }
        if rv.real {
            return Dom(vec![(-RKEY_MAX, RKEY_MAX)]);
        }
        let (lo, hi) = range_of(rv.w, rv.s);
        Dom(vec![(lo, hi)])
    }

    fn search(&mut self, p: &Prob, active: &[usize], seed: u64, adj: &dyn Fn(usize, &mut Dom, &RVar)) -> R<Option<Vec<i128>>> {
        let n = p.vars.len();
        let mut var_cons = vec![Vec::new(); n];
        for &c in active {
            for v in &p.cons[c].vars {
                var_cons[*v].push(c);
            }
        }
        let mut st = St { asg: vec![None; n], doms: Vec::with_capacity(n), trail: Vec::new(), nodes: 0, budget: 0, rng: seed | 1, var_cons, incomplete: false, changed: Vec::new(), fixed: vec![(0, 0); n], only: None };
        for &c in active {
            if !p.cons[c].soft {
                collect_fixed(&p.cons[c].e, true, &mut st.fixed);
            }
        }
        let mut enumerated: Vec<(usize, i128)> = Vec::new();
        let mut comps: Vec<Vec<usize>> = Vec::new();
        for restart in 0..24u64 {
            st.asg = vec![None; n];
            st.doms = (0..n)
                .map(|v| {
                    let mut d = self.init_dom(p, v);
                    adj(v, &mut d, &p.vars[v]);
                    d
                })
                .collect();
            st.trail.clear();
            st.nodes = 0;
            st.incomplete = false;
            st.budget = 4000 + 40 * n as u64 + 2000 * restart;
            // constant constraints and initial propagation
            let mut ok = true;
            for &c in active {
                if p.cons[c].vars.is_empty() {
                    if self.ev(p, &p.cons[c].e, &st.asg) != Some(1) {
                        return Ok(None);
                    }
                }
            }
            if !self.propagate(p, &mut st, active.to_vec()) {
                ok = false;
            }
            if !ok || st.doms.iter().any(|d| d.is_empty()) {
                return Ok(None);
            }
            st.trail.clear();
            // small independent groups of constrained variables: a uniformly
            // chosen solution of each (drawn once, kept over restarts)
            if restart == 0 {
                match self.uniform_groups(p, &mut st, active) {
                    Some((pre, cs)) => {
                        enumerated = pre;
                        comps = cs;
                    }
                    None => return Ok(None),
                }
            }
            for &(v, x) in &enumerated {
                st.asg[v] = Some(x);
                st.doms[v] = Dom(vec![(x, x)]);
            }
            // the other groups are searched one after the other: they are
            // independent, so a dead end in one never backtracks into
            // (and biases) the choices made in another
            let mut r = Some(true);
            for c in &comps {
                let mut only = vec![false; n];
                c.iter().for_each(|v| only[*v] = true);
                st.only = Some(only);
                r = self.dfs(p, &mut st);
                // a dead end after sampled values only: sample this group again
                while r == Some(false) && st.incomplete {
                    st.nodes += 1;
                    if st.nodes > st.budget {
                        r = None;
                        break;
                    }
                    st.incomplete = false;
                    r = self.dfs(p, &mut st);
                }
                if r != Some(true) {
                    break;
                }
            }
            st.only = None;
            if r == Some(true) {
                r = self.dfs(p, &mut st);
            }
            if debug() {
                eprintln!("search: vars={} cons={} restart={} nodes={} result={:?}", n, active.len(), restart, st.nodes, r);
            }
            match r {
                Some(true) => {
                    return Ok(Some(st.asg.iter().enumerate().map(|(i, x)| x.unwrap_or(p.vars[i].cur)).collect()));
                }
                Some(false) if !st.incomplete => return Ok(None),
                _ => {
                    // budget exhausted: restart
                    st.rng = st.rng.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(restart + 1);
                }
            }
        }
        Ok(None)
    }

    /// Uniform distribution over small problems.  The search below picks
    /// values one variable at a time, which is not uniform over the solution
    /// set (with `a < b`, a = 0 is as likely as a = 14).  Variables linked by
    /// the active constraints form independent groups; a group whose
    /// propagated domains span at most UNIFORM_MAX assignments, with no
    /// randc variable, `dist` or `solve before` (which define their own
    /// distribution), is enumerated and one of its solutions is drawn
    /// uniformly (reservoir sampling); the solution of the whole problem is
    /// then uniform over the product of the groups.  Larger groups are left
    /// to the search.  Returns the assignments chosen, or None when a group
    /// has no solution.
    fn uniform_groups(&mut self, p: &Prob, st: &mut St, active: &[usize]) -> Option<(Vec<(usize, i128)>, Vec<Vec<usize>>)> {
        const UNIFORM_MAX: u128 = 4096;
        let n = p.vars.len();
        // union-find over the variables of each constraint
        let mut up: Vec<usize> = (0..n).collect();
        fn find(up: &mut [usize], mut x: usize) -> usize {
            while up[x] != x {
                up[x] = up[up[x]];
                x = up[x];
            }
            x
        }
        for &c in active {
            let vs = &p.cons[c].vars;
            for w in vs.iter().skip(1) {
                let (a, b) = (find(&mut up, vs[0]), find(&mut up, *w));
                if a != b {
                    up[a] = b;
                }
            }
        }
        let mut groups: HashMap<usize, (Vec<usize>, Vec<usize>)> = HashMap::new();
        for &c in active {
            if let Some(&v0) = p.cons[c].vars.first() {
                let r = find(&mut up, v0);
                groups.entry(r).or_default().1.push(c);
            }
        }
        for v in 0..n {
            let r = find(&mut up, v);
            if let Some(g) = groups.get_mut(&r) {
                g.0.push(v);
            }
        }
        let mut keys: Vec<usize> = groups.keys().copied().collect();
        keys.sort_unstable();
        let mut out = Vec::new();
        let mut rest = Vec::new();
        for k in keys {
            let (vs, cs) = &groups[&k];
            if vs.iter().any(|v| p.vars[*v].randc || p.dists.contains_key(v) || p.rank.contains_key(v) || st.asg[*v].is_some()) {
                rest.push(vs.clone());
                continue;
            }
            let mut total: u128 = 1;
            for v in vs {
                total = total.saturating_mul(st.doms[*v].size());
            }
            if total > UNIFORM_MAX || total == 0 {
                rest.push(vs.clone());
                continue;
            }
            let mut asg: Vec<Option<i128>> = vec![None; n];
            let mut count: u128 = 0;
            let mut pick: Option<Vec<i128>> = None;
            for t in 0..total {
                let mut r = t;
                for v in vs {
                    let d = &st.doms[*v];
                    let sz = d.size();
                    asg[*v] = Some(d.nth(r % sz));
                    r /= sz;
                }
                if cs.iter().all(|c| self.ev(p, &p.cons[*c].e, &asg) == Some(1)) {
                    count += 1;
                    if st.below(count) == 0 {
                        pick = Some(vs.iter().map(|v| asg[*v].unwrap()).collect());
                    }
                }
            }
            if debug() {
                eprintln!("uniform: vars {:?} total {} solutions {} pick {:?}", vs, total, count, pick);
            }
            match pick {
                Some(x) => out.extend(vs.iter().copied().zip(x)),
                None => return None,
            }
        }
        Some((out, rest))
    }

    /// Some(true): solved; Some(false): proven unsatisfiable in this subtree; None: budget exhausted
    fn dfs(&mut self, p: &Prob, st: &mut St) -> Option<bool> {
        let v = match self.pick(p, st) {
            Some(v) => v,
            None => return Some(true),
        };
        let cands = self.candidates(p, st, v);
        let complete = cands.1;
        for x in cands.0 {
            st.nodes += 1;
            if st.nodes > st.budget {
                return None;
            }
            let mark = st.trail.len();
            st.asg[v] = Some(x);
            let old = st.doms[v].clone();
            st.set_dom(v, Dom(vec![(x, x)]));
            let _ = old;
            if self.consistent(p, st, v) {
                match self.dfs(p, st) {
                    Some(true) => return Some(true),
                    None => {
                        self.undo(st, mark);
                        st.asg[v] = None;
                        return None;
                    }
                    Some(false) => {}
                }
            }
            self.undo(st, mark);
            st.asg[v] = None;
        }
        if !complete {
            // sampled values only: a dead end, but not a proof
            st.incomplete = true;
        }
        Some(false)
    }

    fn undo(&mut self, st: &mut St, mark: usize) {
        while st.trail.len() > mark {
            let (v, d) = st.trail.pop().unwrap();
            st.doms[v] = d;
        }
    }

    fn pick(&mut self, p: &Prob, st: &St) -> Option<usize> {
        let mut best: Option<(u32, u8, u128, usize)> = None;
        for v in 0..p.vars.len() {
            if st.asg[v].is_some() || st.only.as_ref().map(|o| !o[v]).unwrap_or(false) {
                continue;
            }
            let rank = p.rank.get(&v).copied().unwrap_or(0);
            let rc = if p.vars[v].randc { 0 } else { 1 };
            let key = (rank, rc, st.doms[v].size(), v);
            if best.map(|b| key < b).unwrap_or(true) {
                best = Some(key);
            }
        }
        best.map(|b| b.3)
    }

    /// values to try for a variable, and whether they cover its whole domain
    fn candidates(&mut self, p: &Prob, st: &mut St, v: usize) -> (Vec<i128>, bool) {
        let d = st.doms[v].clone();
        let size = d.size();
        let rv = &p.vars[v];
        if rv.randc && rv.w <= 16 {
            let key = randc_key(&rv.loc);
            let (w, s) = (rv.w, rv.s);
            let deck = self.env.heap().randc_get(&key).cloned().unwrap_or_default();
            let mut c: Vec<i128> = deck.iter().map(|x| nat(*x as Val, w, s)).filter(|x| d.contains(*x)).collect();
            if c.is_empty() {
                // a new cycle: all values in a random order
                let n = 1u64 << w;
                let mut all: Vec<u64> = (0..n).collect();
                for i in (1..all.len()).rev() {
                    let j = st.below(i as u128 + 1) as usize;
                    all.swap(i, j);
                }
                c = all.iter().map(|x| nat(*x as Val, w, s)).filter(|x| d.contains(*x)).collect();
                self.env.heap().randc_insert(key, all);
            }
            return (c, true);
        }
        let dist = p.dists.get(&v);
        if size <= 64 {
            let mut vals: Vec<i128> = (0..size).map(|k| d.nth(k)).collect();
            match dist {
                Some(ws) if !ws.is_empty() => {
                    // weighted order without replacement
                    let mut out = Vec::with_capacity(vals.len());
                    let mut wts: Vec<f64> = vals.iter().map(|x| ws.iter().filter(|(a, b, _)| a <= x && x <= b).map(|t| t.2).sum::<f64>()).collect();
                    while !vals.is_empty() {
                        let tot: f64 = wts.iter().sum();
                        let k = if tot <= 0.0 {
                            st.below(vals.len() as u128) as usize
                        } else {
                            let r = (st.rand() >> 11) as f64 / (1u64 << 53) as f64 * tot;
                            let mut acc = 0.0;
                            let mut k = wts.len() - 1;
                            for (i, wt) in wts.iter().enumerate() {
                                acc += wt;
                                if r < acc {
                                    k = i;
                                    break;
                                }
                            }
                            k
                        };
                        out.push(vals.swap_remove(k));
                        wts.swap_remove(k);
                    }
                    return (out, true);
                }
                _ => {
                    for i in (1..vals.len()).rev() {
                        let j = st.below(i as u128 + 1) as usize;
                        vals.swap(i, j);
                    }
                    return (vals, true);
                }
            }
        }
        let mut out = Vec::new();
        if rv.real {
            // uniform values of an interval of the domain
            for _ in 0..24 {
                let (a, b) = d.0[st.below(d.0.len() as u128) as usize];
                let (fa, fb) = (f64::from_bits(rbits(a)), f64::from_bits(rbits(b)));
                let r = (st.rand() >> 11) as f64 / (1u64 << 53) as f64;
                let x = fa + (fb - fa) * r;
                let x = if x.is_finite() { x } else { fa / 2.0 + fb / 2.0 * r };
                let k = rkey(x.to_bits()).clamp(a, b);
                if !out.contains(&k) {
                    out.push(k);
                }
            }
            return (out, false);
        }
        for _ in 0..24 {
            let x = match dist {
                Some(ws) if !ws.is_empty() => {
                    // pick a dist item by weight (restricted to the domain), then a value in it
                    let items: Vec<(Dom, f64)> = ws
                        .iter()
                        .map(|(a, b, wt)| {
                            let mut dd = d.clone();
                            dd.clip(*a, *b);
                            let n = dd.size() as f64;
                            (dd, wt * n)
                        })
                        .filter(|(dd, wt)| !dd.is_empty() && *wt > 0.0)
                        .collect();
                    if items.is_empty() {
                        d.nth(st.below(size))
                    } else {
                        let tot: f64 = items.iter().map(|x| x.1).sum();
                        let r = (st.rand() >> 11) as f64 / (1u64 << 53) as f64 * tot;
                        let mut acc = 0.0;
                        let mut k = items.len() - 1;
                        for (i, it) in items.iter().enumerate() {
                            acc += it.1;
                            if r < acc {
                                k = i;
                                break;
                            }
                        }
                        let dd = &items[k].0;
                        dd.nth(st.below(dd.size()))
                    }
                }
                _ => d.nth(st.below(size)),
            };
            // honour bits fixed by the constraints
            let (fm, fv) = st.fixed[v];
            let x = if fm != 0 {
                let m = mask(rv.w);
                let y = nat(((x as Val & m) & !fm) | (fv & m), rv.w, rv.s);
                if d.contains(y) {
                    y
                } else {
                    x
                }
            } else {
                x
            };
            if !out.contains(&x) {
                out.push(x);
            }
        }
        (out, false)
    }

    /// after assigning `v`: check the constraints that became fully assigned and
    /// propagate the others
    fn consistent(&mut self, p: &Prob, st: &mut St, v: usize) -> bool {
        let cons = st.var_cons[v].clone();
        self.propagate(p, st, cons)
    }

    /// propagate constraints until no domain changes (bounded work)
    fn propagate(&mut self, p: &Prob, st: &mut St, start: Vec<usize>) -> bool {
        let mut queued = vec![false; p.cons.len()];
        let mut q = std::collections::VecDeque::new();
        for c in start {
            if !queued[c] {
                queued[c] = true;
                q.push_back(c);
            }
        }
        st.changed.clear();
        let mut steps = 0usize;
        let cap = 8 * p.cons.len() + 64;
        while let Some(c) = q.pop_front() {
            queued[c] = false;
            let con = &p.cons[c];
            let done = con.vars.iter().all(|x| st.asg[*x].is_some());
            if done {
                if self.ev(p, &con.e, &st.asg) != Some(1) {
                    return false;
                }
                continue;
            }
            if !self.narrow(p, st, &con.e, true) {
                st.changed.clear();
                return false;
            }
            steps += 1;
            let ch = std::mem::take(&mut st.changed);
            if steps > cap {
                continue;
            }
            for u in ch {
                if st.doms[u].is_empty() {
                    return false;
                }
                for &c2 in &st.var_cons[u] {
                    if c2 != c && !queued[c2] {
                        queued[c2] = true;
                        q.push_back(c2);
                    }
                }
            }
        }
        true
    }

    /// narrow domains so that `e` can be `pos`; false on a conflict
    fn narrow(&mut self, p: &Prob, st: &mut St, e: &SE, pos: bool) -> bool {
        match &e.k {
            SK::K(x) => return (*x != 0) == pos,
            SK::Bin(BOp::LAnd, a, b) if pos => return self.narrow(p, st, a, true) && self.narrow(p, st, b, true),
            SK::Bin(BOp::LOr, a, b) if !pos => return self.narrow(p, st, a, false) && self.narrow(p, st, b, false),
            SK::Bin(BOp::LOr, a, b) | SK::Bin(BOp::Impl, a, b) if pos => {
                let impl_ = matches!(e.k, SK::Bin(BOp::Impl, ..));
                let la = self.ev(p, a, &st.asg).map(|x| x != 0);
                // left side makes the right side required
                let need_b = if impl_ { la == Some(true) } else { la == Some(false) };
                if need_b {
                    return self.narrow(p, st, b, true);
                }
                let lb = self.ev(p, b, &st.asg).map(|x| x != 0);
                if lb == Some(false) {
                    return self.narrow(p, st, a, !impl_);
                }
                if la.is_none() && lb.is_none() {
                    // neither side decided: a variable both sides narrow
                    // takes the union of the two narrowings
                    return self.narrow_either(p, st, a, !impl_, b);
                }
                return true;
            }
            SK::Bin(BOp::Impl, a, b) if !pos => return self.narrow(p, st, a, true) && self.narrow(p, st, b, false),
            SK::Un(UOp::LNot, a) => return self.narrow(p, st, a, !pos),
            SK::Bin(op @ (BOp::Lt | BOp::Le | BOp::Gt | BOp::Ge | BOp::Eq | BOp::Ne | BOp::Ceq | BOp::Cne), a, b) => {
                let op = if pos { *op } else { negate(*op) };
                return self.narrow_cmp(p, st, op, a, b);
            }
            SK::Inside(a, items) if pos => return self.narrow_inside(p, st, a, items),
            SK::Real(RK::Bin(op @ (BOp::Lt | BOp::Le | BOp::Gt | BOp::Ge | BOp::Eq | BOp::Ne | BOp::Ceq | BOp::Cne)), l) => {
                let op = if pos { *op } else { negate(*op) };
                return self.narrow_rcmp(p, st, op, &l[0], &l[1]);
            }
            SK::Real(RK::Bin(BOp::LAnd), l) if pos => {
                let t = |x: &SE| SE { k: SK::Real(RK::Bin(BOp::Ne), vec![x.clone(), SE::k(0f64.to_bits() as Val, 64, false)]), w: 1, s: false };
                return self.narrow(p, st, &t(&l[0]), true) && self.narrow(p, st, &t(&l[1]), true);
            }
            SK::V(i) if st.asg[*i].is_none() => {
                let mut d = st.doms[*i].clone();
                if pos {
                    d.remove(0);
                } else {
                    d = if d.contains(0) { Dom(vec![(0, 0)]) } else { Dom(vec![]) };
                }
                let empty = d.is_empty();
                st.set_dom(*i, d);
                return !empty;
            }
            _ => {}
        }
        // anything else: decided values must agree
        match self.ev(p, e, &st.asg) {
            Some(x) => (x != 0) == pos,
            None => true,
        }
    }

    /// narrow so that `a` is `apos` or `b` is true
    fn narrow_either(&mut self, p: &Prob, st: &mut St, a: &SE, apos: bool, b: &SE) -> bool {
        let (mark, nch) = (st.trail.len(), st.changed.len());
        let trial = |me: &mut Self, st: &mut St, e: &SE, pos: bool| -> Option<Vec<(usize, Dom)>> {
            let ok = me.narrow(p, st, e, pos);
            let mut vs: Vec<usize> = st.trail[mark..].iter().map(|x| x.0).collect();
            vs.sort_unstable();
            vs.dedup();
            let r = if ok && vs.iter().all(|v| !st.doms[*v].is_empty()) { Some(vs.into_iter().map(|v| (v, st.doms[v].clone())).collect()) } else { None };
            me.undo(st, mark);
            st.changed.truncate(nch);
            r
        };
        let da = trial(self, st, a, apos);
        let db = trial(self, st, b, true);
        match (da, db) {
            (None, None) => false,
            (None, Some(_)) => self.narrow(p, st, b, true),
            (Some(_), None) => self.narrow(p, st, a, apos),
            (Some(da), Some(db)) => {
                for (v, d1) in &da {
                    if let Some((_, d2)) = db.iter().find(|x| x.0 == *v) {
                        let mut u = d1.0.clone();
                        u.extend(d2.0.iter().cloned());
                        let u = Dom::union(u);
                        if u.size() != st.doms[*v].size() {
                            st.set_dom(*v, u);
                        }
                    }
                }
                true
            }
        }
    }

    /// narrow by a comparison of real values `a op b`: one side a random
    /// variable (real, or integral converted to real) with arithmetic by
    /// decided values, the other side decided
    fn narrow_rcmp(&mut self, p: &Prob, st: &mut St, op: BOp, a: &SE, b: &SE) -> bool {
        let whole = |a: &SE, b: &SE| SE { k: SK::Real(RK::Bin(op), vec![a.clone(), b.clone()]), w: 1, s: false };
        let (mut op, mut x, mut c) = match (self.ev(p, a, &st.asg), self.ev(p, b, &st.asg)) {
            (None, Some(c)) => (op, a.clone(), f64::from_bits(c as u64)),
            (Some(c), None) => (flip(op), b.clone(), f64::from_bits(c as u64)),
            _ => {
                return match self.ev(p, &whole(a, b), &st.asg) {
                    Some(v) => v != 0,
                    None => true,
                }
            }
        };
        // undo arithmetic by decided values: x + k op c  <=>  x op c - k ...
        loop {
            if c.is_nan() {
                return true;
            }
            let SK::Real(RK::Bin(ar @ (BOp::Add | BOp::Sub | BOp::Mul | BOp::Div)), l) = &x.k else { break };
            let (ka, kb) = (self.ev(p, &l[0], &st.asg), self.ev(p, &l[1], &st.asg));
            let (y, k, k_left) = match (ka, kb) {
                (None, Some(k)) => (l[0].clone(), f64::from_bits(k as u64), false),
                (Some(k), None) => (l[1].clone(), f64::from_bits(k as u64), true),
                _ => return true,
            };
            match (ar, k_left) {
                (BOp::Add, _) => c -= k,
                (BOp::Sub, false) => c += k,
                (BOp::Sub, true) => {
                    c = k - c;
                    op = flip(op);
                }
                (BOp::Mul, _) if k != 0.0 && k.is_finite() => {
                    c /= k;
                    if k < 0.0 {
                        op = flip(op);
                    }
                }
                (BOp::Div, false) if k != 0.0 && k.is_finite() => {
                    c *= k;
                    if k < 0.0 {
                        op = flip(op);
                    }
                }
                _ => return true,
            }
            x = y;
        }
        if c.is_nan() {
            return true;
        }
        let (v, int) = match &x.k {
            SK::V(i) if p.vars[*i].real => (*i, false),
            SK::Real(RK::ToReal, l) => match plain_var(&l[0], p) {
                Some(i) if !p.vars[i].real => (i, true),
                _ => return true,
            },
            _ => return true,
        };
        if st.asg[v].is_some() {
            return true;
        }
        let mut d = st.doms[v].clone();
        let before = d.size();
        if int {
            // integral values: c rounded towards the allowed side
            let big = 1e36;
            let cl = c.clamp(-big, big);
            let (fl, ce) = (cl.floor() as i128, cl.ceil() as i128);
            match op {
                BOp::Lt => d.clip(i128::MIN / 4, ce - 1),
                BOp::Le => d.clip(i128::MIN / 4, fl),
                BOp::Gt => d.clip(fl + 1, i128::MAX / 4),
                BOp::Ge => d.clip(ce, i128::MAX / 4),
                BOp::Eq | BOp::Ceq => {
                    if fl == ce && c.is_finite() {
                        d.clip(fl, fl)
                    } else {
                        d = Dom(vec![])
                    }
                }
                _ => {
                    if fl == ce && c.is_finite() {
                        d.remove(fl)
                    }
                }
            }
        } else {
            let k = rkey(c.to_bits());
            let k = if c.is_infinite() { k.clamp(-RKEY_MAX - 1, RKEY_MAX + 1) } else { k };
            match op {
                BOp::Lt => d.clip(i128::MIN / 4, k - 1),
                BOp::Le => d.clip(i128::MIN / 4, k),
                BOp::Gt => d.clip(k + 1, i128::MAX / 4),
                BOp::Ge => d.clip(k, i128::MAX / 4),
                BOp::Eq | BOp::Ceq => d.clip(k, k),
                _ => d.remove(k),
            }
        }
        if d.is_empty() {
            return false;
        }
        if d.size() != before {
            st.set_dom(v, d);
        }
        true
    }

    /// the natural value of `e` (in its own width and signedness) as a linear
    /// form of the unassigned variables, if it is one without overflow
    /// (checked later with `no_wrap` against `minw`): adds to (terms, k)
    #[allow(clippy::too_many_arguments)]
    fn linear(&mut self, p: &Prob, st: &St, e: &SE, out: &mut Vec<(usize, i128)>, k: &mut i128, mul: i128, minw: &mut u32) -> bool {
        if mul.abs() > 1 << 64 {
            return false;
        }
        match &e.k {
            SK::K(x) => {
                *k += mul * nat(*x, e.w, e.s);
                true
            }
            SK::Opaque(_, _, deps) if deps.iter().all(|d| st.asg[*d].is_some()) => {
                // a function of variables already chosen: a constant
                match self.ev(p, e, &st.asg) {
                    Some(x) => {
                        *k += mul * nat(x, e.w, e.s);
                        true
                    }
                    None => false,
                }
            }
            SK::V(i) => {
                let rv = &p.vars[*i];
                if rv.w != e.w || rv.s != e.s || rv.real {
                    return false;
                }
                match st.asg[*i] {
                    Some(x) => *k += mul * x,
                    None => out.push((*i, mul)),
                }
                true
            }
            SK::Ext(a) => {
                // value preserving extensions only (unsigned into wider
                // signed: a plain variable or constant)
                let zx = !a.s && e.s && uns_width(a).map(|w| w < e.w).unwrap_or(false);
                if (a.s != e.s && !zx) || a.w > e.w {
                    return false;
                }
                self.linear(p, st, a, out, k, mul, minw)
            }
            SK::Bin(op @ (BOp::Add | BOp::Sub), a, b) => {
                if a.s != e.s || b.s != e.s {
                    return false;
                }
                *minw = (*minw).min(e.w);
                let m2 = if *op == BOp::Sub { -mul } else { mul };
                self.linear(p, st, a, out, k, mul, minw) && self.linear(p, st, b, out, k, m2, minw)
            }
            SK::Bin(BOp::Mul, a, b) => {
                if a.s != e.s || b.s != e.s {
                    return false;
                }
                *minw = (*minw).min(e.w);
                if let Some(c) = self.ev(p, b, &st.asg) {
                    let c = nat(c, b.w, b.s);
                    return self.linear(p, st, a, out, k, mul * c, minw);
                }
                if let Some(c) = self.ev(p, a, &st.asg) {
                    let c = nat(c, a.w, a.s);
                    return self.linear(p, st, b, out, k, mul * c, minw);
                }
                false
            }
            SK::Un(UOp::Neg, a) => {
                if a.s != e.s {
                    return false;
                }
                *minw = (*minw).min(e.w);
                self.linear(p, st, a, out, k, -mul, minw)
            }
            _ => match self.ev(p, e, &st.asg) {
                Some(x) => {
                    *k += mul * nat(x, e.w, e.s);
                    true
                }
                None => false,
            },
        }
    }

    /// range of a linear form under the current domains
    fn lin_range(&self, st: &St, terms: &[(usize, i128)], k: i128) -> (i128, i128) {
        let (mut lo, mut hi) = (k, k);
        for (v, c) in terms {
            let d = &st.doms[*v];
            let (a, b) = (d.min().saturating_mul(*c), d.max().saturating_mul(*c));
            lo = lo.saturating_add(a.min(b));
            hi = hi.saturating_add(a.max(b));
        }
        (lo, hi)
    }

    /// is every sub-sum of a linear form within the natural range of (w, s)
    fn no_wrap(&self, st: &St, terms: &[(usize, i128)], k: i128, w: u32, s: bool) -> bool {
        let (rlo, rhi) = range_of(w, s);
        let (mut neg, mut pos) = (k.min(0), k.max(0));
        for (v, c) in terms {
            let d = &st.doms[*v];
            let (a, b) = (d.min().saturating_mul(*c), d.max().saturating_mul(*c));
            neg = neg.saturating_add(a.min(b).min(0));
            pos = pos.saturating_add(a.max(b).max(0));
        }
        neg >= rlo && pos <= rhi
    }

    fn narrow_cmp(&mut self, p: &Prob, st: &mut St, op: BOp, a: &SE, b: &SE) -> bool {
        let cw = a.w;
        let cs = a.s && b.s;
        let mut ta = Vec::new();
        let mut ka = 0i128;
        let mut tb = Vec::new();
        let mut kb = 0i128;
        let mut minw = cw;
        let lin = a.s == cs && b.s == cs && self.linear(p, st, a, &mut ta, &mut ka, 1, &mut minw) && self.linear(p, st, b, &mut tb, &mut kb, 1, &mut minw);
        if !lin {
            return match self.ev(p, &SE { k: SK::Bin(op, Box::new(a.clone()), Box::new(b.clone())), w: 1, s: false }, &st.asg) {
                Some(x) => x != 0,
                None => true,
            };
        }
        // values in the comparison's interpretation equal the natural sums when nothing wraps
        if !self.no_wrap(st, &ta, ka, minw, cs) || !self.no_wrap(st, &tb, kb, minw, cs) {
            // (in)equality modulo 2^w: solve for the last unassigned variable
            if matches!(op, BOp::Eq | BOp::Ceq | BOp::Ne) && minw == cw && cw <= 120 {
                let mut terms: Vec<(usize, i128)> = Vec::new();
                for (v, c) in ta.iter().cloned().chain(tb.iter().map(|(v, c)| (*v, -*c))) {
                    match terms.iter_mut().find(|t| t.0 == v) {
                        Some(t) => t.1 += c,
                        None => terms.push((v, c)),
                    }
                }
                let m = mask(cw);
                terms.retain(|t| (t.1 as Val) & m != 0);
                if let [(v, c)] = terms[..] {
                    if c & 1 == 1 {
                        // c*x == -k (mod 2^w)
                        let k = (ka - kb) as Val & m;
                        let r = (k.wrapping_neg() & m).wrapping_mul(inv_odd(c as Val & m)) & m;
                        let cands = [r as i128, r as i128 - (1i128 << cw)];
                        let mut d = st.doms[v].clone();
                        let before = d.size();
                        if op == BOp::Ne {
                            for x in cands {
                                d.remove(x);
                            }
                        } else {
                            let pts: Vec<i128> = cands.into_iter().filter(|x| d.contains(*x)).collect();
                            d = Dom::from_points(pts);
                        }
                        if d.is_empty() {
                            return false;
                        }
                        if d.size() != before {
                            st.set_dom(v, d);
                        }
                        return true;
                    }
                }
            }
            return match self.ev(p, &SE { k: SK::Bin(op, Box::new(a.clone()), Box::new(b.clone())), w: 1, s: false }, &st.asg) {
                Some(x) => x != 0,
                None => true,
            };
        }
        // a - b (op) 0
        let mut terms: Vec<(usize, i128)> = Vec::new();
        for (v, c) in ta.into_iter().chain(tb.into_iter().map(|(v, c)| (v, -c))) {
            match terms.iter_mut().find(|t| t.0 == v) {
                Some(t) => t.1 += c,
                None => terms.push((v, c)),
            }
        }
        terms.retain(|t| t.1 != 0);
        let k = ka - kb;
        if terms.is_empty() {
            return cmp0(op, k);
        }
        // range of the whole form, and the contribution of each term
        let contrib: Vec<(i128, i128)> = terms
            .iter()
            .map(|(v, c)| {
                let d = &st.doms[*v];
                let (a, b) = (d.min().saturating_mul(*c), d.max().saturating_mul(*c));
                (a.min(b), a.max(b))
            })
            .collect();
        let tlo = contrib.iter().fold(k, |acc, x| acc.saturating_add(x.0));
        let thi = contrib.iter().fold(k, |acc, x| acc.saturating_add(x.1));
        let exact = contrib.iter().all(|x| x.0 > i128::MIN / 4 && x.1 < i128::MAX / 4) && tlo > i128::MIN / 4 && thi < i128::MAX / 4;
        for j in 0..terms.len() {
            let (v, c) = terms[j];
            let others_empty = terms.len() == 1;
            let (olo, ohi) = if exact {
                (tlo - contrib[j].0, thi - contrib[j].1)
            } else {
                let others: Vec<(usize, i128)> = terms.iter().enumerate().filter(|(i, _)| *i != j).map(|(_, t)| *t).collect();
                self.lin_range(st, &others, k)
            };
            // c*x + [olo, ohi] (op) 0
            let mut d = st.doms[v].clone();
            let before = d.size();
            match op {
                BOp::Lt | BOp::Le => {
                    // c*x <= -olo (- 1 for <)
                    let r = -olo - if op == BOp::Lt { 1 } else { 0 };
                    bound(&mut d, c, r, true);
                }
                BOp::Gt | BOp::Ge => {
                    // c*x >= -ohi (+ 1 for >)
                    let r = -ohi + if op == BOp::Gt { 1 } else { 0 };
                    bound(&mut d, c, r, false);
                }
                BOp::Eq | BOp::Ceq => {
                    bound(&mut d, c, -olo, true);
                    bound(&mut d, c, -ohi, false);
                    if others_empty {
                        if (-k) % c == 0 {
                            let x = -k / c;
                            d = if d.contains(x) { Dom(vec![(x, x)]) } else { Dom(vec![]) };
                        } else {
                            d = Dom(vec![]);
                        }
                    }
                }
                _ => {
                    if others_empty && (-k) % c == 0 {
                        d.remove(-k / c);
                    }
                }
            }
            if d.is_empty() {
                return false;
            }
            if d.size() != before {
                st.set_dom(v, d);
            }
        }
        true
    }

    fn narrow_inside(&mut self, p: &Prob, st: &mut St, a: &SE, items: &[(SE, Option<SE>)]) -> bool {
        let mut terms = Vec::new();
        let mut k = 0i128;
        let mut minw = a.w;
        let lin = self.linear(p, st, a, &mut terms, &mut k, 1, &mut minw);
        if !lin || terms.len() != 1 || terms[0].1 != 1 || !self.no_wrap(st, &terms, k, minw, a.s) {
            return match self.ev(p, &SE { k: SK::Inside(Box::new(a.clone()), items.to_vec()), w: 1, s: false }, &st.asg) {
                Some(x) => x != 0,
                None => true,
            };
        }
        let v = terms[0].0;
        let mut set = Vec::new();
        for (lo, hi) in items {
            let l = match self.ev(p, lo, &st.asg) {
                Some(x) => x,
                None => return true,
            };
            let h = match hi {
                Some(h) => match self.ev(p, h, &st.asg) {
                    Some(x) => x,
                    None => return true,
                },
                None => l,
            };
            let cw = a.w.max(lo.w).max(hi.as_ref().map(|x| x.w).unwrap_or(0));
            let sg = a.s && lo.s && hi.as_ref().map(|x| x.s).unwrap_or(lo.s);
            let (ln, hn) = (nat(l, cw, sg), nat(h, cw, sg));
            if ln <= hn {
                set.push((ln - k, hn - k));
            }
        }
        set.sort();
        let mut merged: Vec<(i128, i128)> = Vec::new();
        for (x, y) in set {
            match merged.last_mut() {
                Some(l) if x <= l.1.saturating_add(1) => l.1 = l.1.max(y),
                _ => merged.push((x, y)),
            }
        }
        let mut d = st.doms[v].clone();
        let before = d.size();
        d.intersect(&Dom(merged));
        if d.is_empty() {
            return false;
        }
        if d.size() != before {
            st.set_dom(v, d);
        }
        true
    }
}

/// a variable or constant, possibly zero-extended: the width of its value
fn uns_width(e: &SE) -> Option<u32> {
    match &e.k {
        SK::V(_) | SK::K(_) if !e.s => Some(e.w),
        SK::Ext(x) if !e.s && !x.s && x.w <= e.w => uns_width(x),
        _ => None,
    }
}

/// inverse of an odd number modulo 2^128
fn inv_odd(c: Val) -> Val {
    let mut x = c;
    for _ in 0..7 {
        x = x.wrapping_mul(2u128.wrapping_sub(c.wrapping_mul(x)));
    }
    x
}

/// bits of variables fixed by a constraint `e` (== `pos`)
fn collect_fixed(e: &SE, pos: bool, out: &mut [(Val, Val)]) {
    // a slice of a variable at a constant offset: (var, offset, width)
    fn slice_of(e: &SE) -> Option<(usize, u32, u32)> {
        match &e.k {
            SK::Slice(b, None, _, off) if *off >= 0 && (*off as u32) + e.w <= b.w => match b.k {
                SK::V(i) => Some((i, *off as u32, e.w)),
                _ => None,
            },
            SK::V(i) => Some((*i, 0, e.w)),
            _ => None,
        }
    }
    let mut put = |i: usize, off: u32, w: u32, k: Val| {
        if off + w > 120 {
            return;
        }
        let m = mask(w) << off;
        let (fm, fv) = out[i];
        out[i] = (fm | m, (fv & !m) | ((k << off) & m));
    };
    match &e.k {
        SK::Bin(BOp::LAnd, a, b) if pos => {
            collect_fixed(a, true, out);
            collect_fixed(b, true, out);
        }
        SK::Un(UOp::LNot, a) => collect_fixed(a, !pos, out),
        SK::Bin(BOp::Eq | BOp::Ceq, a, b) if pos => {
            let (x, k) = match (a.as_k(), b.as_k()) {
                (None, Some(k)) => (a, k),
                (Some(k), None) => (b, k),
                _ => return,
            };
            // a zero-extended slice equal to a value that fits in it
            let x = match &x.k {
                SK::Ext(y) if !x.s && y.w < x.w && y.w < 128 && k >> y.w == 0 => &**y,
                _ => x,
            };
            if let SK::Slice(..) = x.k {
                if let Some((i, off, w)) = slice_of(x) {
                    put(i, off, w, k & mask(w));
                }
            }
        }
        SK::Slice(..) if e.w == 1 => {
            if let Some((i, off, _)) = slice_of(e) {
                put(i, off, 1, pos as Val);
            }
        }
        _ => {}
    }
}

fn randc_key(loc: &Loc) -> (u64, u32, i64) {
    match loc {
        Loc::Prop(h, i, o) => (*h, *i, *o),
        Loc::Var(v, o) => (u64::MAX, *v, *o as i64),
        Loc::El(h, k) => (*h, u32::MAX, *k as i64),
        Loc::Size(h, i) => (*h, *i, -2),
    }
}

/// restrict c*x (<= r if `le`, >= r otherwise)
fn bound(d: &mut Dom, c: i128, r: i128, le: bool) {
    // c*x <= r  <=>  x <= floor(r/c) (c > 0)  or  x >= ceil(r/c) (c < 0)
    let fl = |a: i128, b: i128| -> i128 {
        let q = a / b;
        if (a % b != 0) && ((a < 0) != (b < 0)) {
            q - 1
        } else {
            q
        }
    };
    let ce = |a: i128, b: i128| -> i128 { -fl(-a, b) };
    let (le, c, r) = if c < 0 { (!le, -c, -r) } else { (le, c, r) };
    if le {
        d.clip(i128::MIN / 4, fl(r, c));
    } else {
        d.clip(ce(r, c), i128::MAX / 4);
    }
}

fn cmp0(op: BOp, k: i128) -> bool {
    match op {
        BOp::Lt => k < 0,
        BOp::Le => k <= 0,
        BOp::Gt => k > 0,
        BOp::Ge => k >= 0,
        BOp::Eq | BOp::Ceq => k == 0,
        _ => k != 0,
    }
}

/// `a op b` as `b op' a`
fn flip(op: BOp) -> BOp {
    match op {
        BOp::Lt => BOp::Gt,
        BOp::Le => BOp::Ge,
        BOp::Gt => BOp::Lt,
        BOp::Ge => BOp::Le,
        o => o,
    }
}

fn negate(op: BOp) -> BOp {
    match op {
        BOp::Lt => BOp::Ge,
        BOp::Le => BOp::Gt,
        BOp::Gt => BOp::Le,
        BOp::Ge => BOp::Lt,
        BOp::Eq => BOp::Ne,
        BOp::Ne => BOp::Eq,
        BOp::Ceq => BOp::Cne,
        _ => BOp::Ceq,
    }
}

/// a variable used directly (through value preserving extensions)
fn plain_var(e: &SE, p: &Prob) -> Option<usize> {
    match &e.k {
        SK::V(i) => {
            let rv = &p.vars[*i];
            if rv.w <= e.w && (rv.s == e.s || (!rv.s && e.w > rv.w)) {
                Some(*i)
            } else {
                None
            }
        }
        SK::Ext(a) => plain_var(a, p).filter(|i| {
            let rv = &p.vars[*i];
            rv.s == e.s || (!rv.s && e.w > rv.w)
        }),
        _ => None,
    }
}

fn to_bool(e: SE) -> SE {
    if e.w == 1 {
        let mut e = e;
        e.s = false;
        return e;
    }
    fold(SE { k: SK::Bin(BOp::Ne, Box::new(e.clone()), Box::new(SE::k(0, e.w, e.s))), w: 1, s: false })
}

fn and(a: SE, b: SE) -> SE {
    fold(SE { k: SK::Bin(BOp::LAnd, Box::new(a), Box::new(b)), w: 1, s: false })
}

fn not(a: SE) -> SE {
    fold(SE { k: SK::Un(UOp::LNot, Box::new(a)), w: 1, s: false })
}

fn ext(e: SE, w: u32, s: bool) -> SE {
    if e.w == w && e.s == s {
        return e;
    }
    let mut inner = e;
    if inner.w == w {
        inner.s = s;
        return inner;
    }
    fold(SE { k: SK::Ext(Box::new(inner)), w, s })
}

/// constant folding (and simplification of decided logical operators)
fn fold(e: SE) -> SE {
    let all_k = match &e.k {
        SK::K(_) | SK::V(_) | SK::Opaque(..) => return e,
        SK::Un(_, a) | SK::Ext(a) | SK::Ones(a) | SK::OneHot(a, _) => a.as_k().is_some(),
        SK::Real(_, l) => l.iter().all(|x| x.as_k().is_some()),
        SK::Bin(op, a, b) => {
            match (op, a.as_k(), b.as_k()) {
                (BOp::LAnd, Some(0), _) | (BOp::LAnd, _, Some(0)) => return SE::bool1(false),
                (BOp::LOr, Some(x), _) | (BOp::LOr, _, Some(x)) if x != 0 => return SE::bool1(true),
                (BOp::Impl, Some(0), _) => return SE::bool1(true),
                (BOp::Impl, _, Some(x)) if x != 0 => return SE::bool1(true),
                (BOp::LAnd, Some(_), None) => return to_bool((**b).clone()),
                (BOp::LAnd, None, Some(_)) => return to_bool((**a).clone()),
                (BOp::Impl, Some(_), None) => return to_bool((**b).clone()),
                _ => {}
            }
            a.as_k().is_some() && b.as_k().is_some()
        }
        SK::Cond(c, a, b) => {
            if let Some(cv) = c.as_k() {
                let mut r = if cv & mask(c.w) != 0 { (**a).clone() } else { (**b).clone() };
                r.w = e.w;
                r.s = e.s;
                return r;
            }
            a.as_k().is_some() && b.as_k().is_some()
        }
        SK::Slice(b, i, mul, c) => {
            // a part of a concatenation (a row of an array): its operands
            let off = match i {
                None => Some(*c),
                Some(i) => i.as_k().map(|k| mul * nat(k, i.w, i.s) as i64 + c),
            };
            if let (Some(_), Some(off)) = (i, off) {
                if off >= 0 && off + e.w as i64 <= b.w as i64 {
                    // a constant index: a fixed part select
                    return fold(SE { k: SK::Slice(b.clone(), None, 0, off), w: e.w, s: e.s });
                }
            }
            if let (SK::Slice(bb, None, _, o1), Some(off)) = (&b.k, off) {
                if i.is_none() && off >= 0 && off + e.w as i64 <= b.w as i64 {
                    // a part of a part
                    return fold(SE { k: SK::Slice(bb.clone(), None, 0, o1 + off), w: e.w, s: e.s });
                }
            }
            if let (SK::Concat(l), Some(off)) = (&b.k, off) {
                let (lo, hi) = (off, off + e.w as i64);
                let mut pos = 0i64;
                let mut parts = Vec::new();
                let mut whole = true;
                for x in l.iter().rev() {
                    let end = pos + x.w as i64;
                    if lo >= pos && hi <= end && matches!(x.k, SK::Concat(_)) {
                        // inside a nested concatenation
                        return fold(SE { k: SK::Slice(Box::new(x.clone()), None, 0, lo - pos), w: e.w, s: e.s });
                    }
                    if pos >= lo && end <= hi {
                        parts.push(x.clone());
                    } else if pos < hi && end > lo {
                        whole = false;
                    }
                    pos = end;
                }
                if whole && !parts.is_empty() && parts.iter().map(|x| x.w as i64).sum::<i64>() == e.w as i64 {
                    if parts.len() == 1 {
                        let mut r = parts.pop().unwrap();
                        r.w = e.w;
                        r.s = e.s;
                        return r;
                    }
                    parts.reverse();
                    return SE { k: SK::Concat(parts), w: e.w, s: e.s };
                }
            }
            b.as_k().is_some() && i.as_ref().map(|i| i.as_k().is_some()).unwrap_or(true)
        }
        SK::Concat(l) => l.iter().all(|x| x.as_k().is_some()),
        SK::Inside(a, l) => a.as_k().is_some() && l.iter().all(|(x, y)| x.as_k().is_some() && y.as_ref().map(|y| y.as_k().is_some()).unwrap_or(true)),
    };
    if !all_k {
        return e;
    }
    // evaluate without variables
    let v = eval_const(&e);
    match v {
        Some(x) => SE::k(x, e.w, e.s),
        None => e,
    }
}

/// evaluation of a variable-free native expression
fn eval_const(e: &SE) -> Option<Val> {
    struct NoEnv;
    // a tiny evaluator sharing the semantics of Ev::ev for constant trees
    fn go(e: &SE) -> Option<Val> {
        let w = e.w;
        let m = mask(w);
        Some(match &e.k {
            SK::K(x) => *x,
            SK::V(_) | SK::Opaque(..) => return None,
            SK::Real(op, l) => {
                let mut args = Vec::with_capacity(l.len());
                for x in l {
                    args.push((go(x)? & mask(x.w), x.w, x.s));
                }
                return real_eval(*op, w, &args);
            }
            SK::Un(op, x) => {
                let v = go(x)?;
                let xw = x.w;
                match op {
                    UOp::Neg => v.wrapping_neg() & m,
                    UOp::Not => !v & m,
                    UOp::LNot => (v & mask(xw) == 0) as Val,
                    UOp::RAnd => (v & mask(xw) == mask(xw)) as Val,
                    UOp::ROr => (v & mask(xw) != 0) as Val,
                    UOp::RXor => ((v & mask(xw)).count_ones() & 1) as Val,
                    UOp::RNand => (v & mask(xw) != mask(xw)) as Val,
                    UOp::RNor => (v & mask(xw) == 0) as Val,
                    UOp::RXnor => (1 - ((v & mask(xw)).count_ones() & 1)) as Val,
                }
            }
            SK::Bin(op, x, y) => {
                let u = go(x)? & mask(x.w);
                let v = go(y)? & mask(y.w);
                let sg = x.s && y.s;
                let cw = x.w;
                let lt = |a: Val, b: Val| if sg { sx(a, cw) < sx(b, cw) } else { a < b };
                match op {
                    BOp::LAnd => ((u != 0) && (v != 0)) as Val,
                    BOp::LOr => ((u != 0) || (v != 0)) as Val,
                    BOp::Impl => ((u == 0) || (v != 0)) as Val,
                    BOp::Equiv => ((u != 0) == (v != 0)) as Val,
                    BOp::Add => u.wrapping_add(v) & m,
                    BOp::Sub => u.wrapping_sub(v) & m,
                    BOp::Mul => u.wrapping_mul(v) & m,
                    BOp::Div | BOp::Mod => {
                        if v & m == 0 {
                            return None;
                        }
                        if sg {
                            let (l, r) = (sx(u, w), sx(v, w));
                            ((if *op == BOp::Div { l.wrapping_div(r) } else { l.wrapping_rem(r) }) as Val) & m
                        } else if *op == BOp::Div {
                            (u / v) & m
                        } else {
                            (u % v) & m
                        }
                    }
                    BOp::And => u & v & m,
                    BOp::Or => (u | v) & m,
                    BOp::Xor => (u ^ v) & m,
                    BOp::Xnor => !(u ^ v) & m,
                    BOp::Shl | BOp::Ashl => {
                        if v >= w as Val {
                            0
                        } else {
                            (u << v) & m
                        }
                    }
                    BOp::Shr => {
                        if v >= 128 {
                            0
                        } else {
                            u >> v
                        }
                    }
                    BOp::Ashr => {
                        if x.s {
                            ((sx(u, w) >> v.min(127) as u32) as Val) & m
                        } else if v >= 128 {
                            0
                        } else {
                            u >> v
                        }
                    }
                    BOp::Eq | BOp::Ceq | BOp::Weq => (u == v) as Val,
                    BOp::Ne | BOp::Cne | BOp::Wne => (u != v) as Val,
                    BOp::Lt => lt(u, v) as Val,
                    BOp::Gt => lt(v, u) as Val,
                    BOp::Le => (!lt(v, u)) as Val,
                    BOp::Ge => (!lt(u, v)) as Val,
                    BOp::Pow => return None,
                }
            }
            SK::Cond(c, x, y) => {
                if go(c)? & mask(c.w) != 0 {
                    go(x)?
                } else {
                    go(y)?
                }
            }
            SK::Ext(x) => {
                let v = go(x)? & mask(x.w);
                if e.s && x.w < w {
                    (sx(v, x.w) as Val) & m
                } else {
                    v & m
                }
            }
            SK::Slice(b, i, mul, c) => {
                let v = go(b)?;
                let off = match i {
                    None => *c,
                    Some(i) => *mul * nat(go(i)?, i.w, i.s) as i64 + c,
                };
                if !(0..128).contains(&off) {
                    0
                } else {
                    (v >> off) & m
                }
            }
            SK::Concat(l) => {
                let mut r: Val = 0;
                for x in l {
                    let v = go(x)? & mask(x.w);
                    r = if x.w >= 128 { v } else { (r << x.w) | v };
                }
                r & m
            }
            SK::Inside(x, items) => {
                let v = go(x)?;
                for (lo, hi) in items {
                    let cw = x.w.max(lo.w).max(hi.as_ref().map(|h| h.w).unwrap_or(0));
                    let l = go(lo)?;
                    let hit = match hi {
                        None => (v & mask(cw)) == (l & mask(cw)),
                        Some(h) => {
                            let hv = go(h)?;
                            if x.s && lo.s && h.s {
                                sx(l, cw) <= sx(v, cw) && sx(v, cw) <= sx(hv, cw)
                            } else {
                                (l & mask(cw)) <= (v & mask(cw)) && (v & mask(cw)) <= (hv & mask(cw))
                            }
                        }
                    };
                    if hit {
                        return Some(1);
                    }
                }
                0
            }
            SK::Ones(x) => (go(x)? & mask(x.w)).count_ones() as Val & m,
            SK::OneHot(x, z) => {
                let c = (go(x)? & mask(x.w)).count_ones();
                (c == 1 || (*z && c == 0)) as Val
            }
        })
    }
    let _ = NoEnv;
    go(e)
}

/// direct sub-expressions of an IR expression
fn children(e: &Expr) -> Vec<&Expr> {
    match &e.k {
        EK::Un(_, a) | EK::Ext(a) | EK::Repl(_, a) | EK::ToReal(a) | EK::FromReal(a) => vec![a],
        EK::Bin(_, a, b) => vec![a, b],
        EK::Cond(a, b, c) => vec![a, b, c],
        EK::Concat(l) | EK::Sys(_, l) | EK::Call(_, l) | EK::VCall(_, _, l) => l.iter().collect(),
        EK::Slice { base, idx, .. } => {
            let mut v = vec![base.as_ref()];
            if let Some(i) = idx {
                v.push(i);
            }
            v
        }
        EK::Inside(a, items) => {
            let mut v = vec![a.as_ref()];
            for it in items {
                match it {
                    InsideItem::Val(x) => v.push(x),
                    InsideItem::Range(x, y) => {
                        v.push(x);
                        v.push(y);
                    }
                }
            }
            v
        }
        EK::EnumMethod(_, _, a, b) => {
            let mut v = vec![a.as_ref()];
            if let Some(b) = b {
                v.push(b);
            }
            v
        }
        EK::CIdx(a, b) => vec![a, b],
        EK::CSlice(a, b, c) => vec![a, b, c],
        EK::CCall(cc) => {
            let mut v = vec![&cc.base];
            v.extend(cc.args.iter());
            if let Some((_, _, w)) = &cc.with {
                v.push(w);
            }
            v
        }
        EK::Prop(b, _) => vec![b],
        EK::Elem(_, idx) => idx.iter().collect(),
        _ => vec![],
    }
}
