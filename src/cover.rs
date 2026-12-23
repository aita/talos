//! Functional coverage (IEEE 1800-2017 §19): elaborated covergroups and the
//! coverage runtime.
//!
//! # Design
//!
//! *Types and instances.* Every covergroup declaration elaborated in a scope
//! becomes a `CgType`; declarations shared by several module instances form
//! one coverage *group* (the covergroup type of §19.11.3). A covergroup
//! handle is a 64-bit variable holding an instance number (0 = null).
//! `new(...)` calls `$__cg_new(site, inputs...)`, which builds an instance at
//! run time: constructor arguments are written to the hidden formal
//! variables of the type, then the options and bin definitions (which may use
//! them) are evaluated. `ref` arguments are kept as expressions of the
//! actual and re-read (copied into the formal) at every sample.
//!
//! *Sampling.* A covergroup with a clocking event gets a process
//! `always @(event) $__cg_tick(type)` that samples every live instance of the
//! type; `sample()` (with the arguments of `with function sample`) calls
//! `$__cg_sample(handle, ...)`; `@@(begin|end f)` puts a `$__cg_tick` at the
//! start/end of the body of `f`. Sampling evaluates each coverpoint
//! expression, then increments the matching bins: illegal bins take
//! precedence (and report an error), then ignore bins, then ordinary value
//! bins, transition bins and the default bin. Transition bins are small NFAs
//! (one state set per bin, a new attempt starts at every sample). A cross is
//! sampled when all its coverpoints were; the product of the bins each
//! coverpoint hit selects the cross bins.
//!
//! *Coverage numbers* follow §19.11: a coverpoint or cross scores
//! covered/total bins (a bin is covered with at least `at_least` hits;
//! ignore, illegal and default bins do not count), an instance the
//! weighted average of its items (`option.weight`), a type the weighted
//! average of its instances or, with `type_option.merge_instances`, the
//! union of their bins.
//!
//! Neither iverilog nor Verilator computes functional coverage; the runtime
//! never runs in compiled (JIT) code: the JIT rejects every `$__cg_*` call.

use crate::ast::{Loc, RepKind};
use crate::eval::{Env, Ev, Flow};
use crate::ir::*;
use crate::sim::Kernel;
use crate::value::{self as val, V};
use std::fmt::Write as _;
use std::rc::Rc;

#[path = "cover_db.rs"]
pub mod db;

/// unbounded repetition
pub const INF: u32 = u32::MAX;
/// limit on values enumerated for array bins, `with` clauses and cross products
const MAX_ENUM: u128 = 1 << 20;

// ------------------------------------------------------------------ elaborated form

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opt {
    Weight,
    Goal,
    Comment,
    AtLeast,
    AutoBinMax,
    PerInstance,
    Name,
    MergeInstances,
    /// width of the bins of a bin array of a real coverpoint (IEEE 1800-2023 19.5)
    RealInterval,
    /// accepted, no effect (detect_overlap, strobe, ...)
    Other,
}

impl Opt {
    pub fn from_name(s: &str) -> Option<Opt> {
        Some(match s {
            "weight" => Opt::Weight,
            "goal" => Opt::Goal,
            "comment" => Opt::Comment,
            "at_least" => Opt::AtLeast,
            "auto_bin_max" => Opt::AutoBinMax,
            "per_instance" => Opt::PerInstance,
            "name" => Opt::Name,
            "merge_instances" => Opt::MergeInstances,
            "real_interval" => Opt::RealInterval,
            "detect_overlap" | "cross_num_print_missing" | "get_inst_coverage" | "strobe" | "distribute_first" | "cross_retain_auto_bins" => Opt::Other,
            _ => return None,
        })
    }
    pub fn is_str(self) -> bool {
        matches!(self, Opt::Comment | Opt::Name)
    }
    const ALL: [Opt; 10] = [Opt::Weight, Opt::Goal, Opt::Comment, Opt::AtLeast, Opt::AutoBinMax, Opt::PerInstance, Opt::Name, Opt::MergeInstances, Opt::Other, Opt::RealInterval];
    pub fn code(self) -> i64 {
        Opt::ALL.iter().position(|o| *o == self).unwrap() as i64
    }
    fn from_code(c: i64) -> Opt {
        Opt::ALL.get(c as usize).copied().unwrap_or(Opt::Other)
    }
}

/// option assignments: (option, type_option?, value)
pub type OptDefs = Vec<(Opt, bool, Expr)>;

#[derive(Debug, Default)]
pub struct CoverDesign {
    /// covergroup types (declarations): names
    pub groups: Vec<String>,
    pub types: Vec<CgType>,
    pub sites: Vec<NewSite>,
    /// covergroups extended in a derived class: class, type in the base
    /// class, type in the derived class
    pub derived: Vec<(u32, usize, usize)>,
}

#[derive(Debug, Default)]
pub struct CgType {
    pub name: String,
    pub group: usize,
    /// scope of the declaration
    pub scope: String,
    #[allow(dead_code)]
    pub loc: Loc,
    /// constructor arguments: (ref, hidden variable)
    pub formals: Vec<(bool, VarId)>,
    /// arguments of `with function sample`
    pub sample_args: Vec<VarId>,
    pub opts: OptDefs,
    pub points: Vec<CpDef>,
    pub crosses: Vec<CrossDef>,
    /// embedded in a class: the first formal is the object (`this`)
    pub owner: bool,
    /// embedded covergroup sampled when this event property of its object is triggered
    pub ev_prop: Option<u32>,
    /// embedded covergroup whose sampling event depends on its object
    /// (`@(posedge this.b)`, `@(obj.e[i])`, possibly with constructor
    /// arguments): the event terms, evaluated per instance with `this` and
    /// the arguments bound ($__cg_obj_ev)
    pub obj_ev: Vec<crate::ir::EvTerm>,
}

/// a `new` call: the type, a default instance name and the `ref` actuals
#[derive(Debug)]
pub struct NewSite {
    pub ty: usize,
    /// instance name; `nidx` index values passed after the inputs are appended as `[i]`
    pub name: String,
    pub nidx: usize,
    pub refs: Vec<Option<Expr>>,
    #[allow(dead_code)]
    pub loc: Loc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BKind {
    Bins,
    Ignore,
    Illegal,
}

#[derive(Debug)]
pub enum BArr {
    One,
    /// `[]`: one bin per value / transition
    Each,
    /// `[n]`: values distributed over n bins
    Count(Expr),
}

/// a value or range (None bound = `$`)
#[derive(Debug, Clone)]
pub enum Rng {
    Val(Expr),
    /// the elements of a queue or dynamic array (`bins b = arr`)
    Arr(Expr),
    Range(Option<Expr>, Option<Expr>),
}

#[derive(Debug)]
pub struct StepDef {
    pub set: Vec<Rng>,
    pub rep: RepKind,
    pub lo: Expr,
    pub hi: Expr,
}

#[derive(Debug)]
pub enum BSpec {
    Values(Vec<Rng>),
    /// all values of the coverpoint (`= cp with (...)`)
    Domain,
    Default,
    DefaultSeq,
    Trans(Vec<Vec<StepDef>>),
}

#[derive(Debug)]
pub struct BinDef {
    pub name: String,
    pub kind: BKind,
    pub wildcard: bool,
    pub arr: BArr,
    pub spec: BSpec,
    pub with: Option<Expr>,
    pub iff: Option<Expr>,
    pub loc: Loc,
}

#[derive(Debug)]
pub struct CpDef {
    pub name: String,
    pub loc: Loc,
    pub e: Expr,
    pub w: u32,
    pub s: bool,
    pub enm: Option<Rc<EnumInfo>>,
    pub iff: Option<Expr>,
    pub bins: Vec<BinDef>,
    pub opts: OptDefs,
    /// the `item` variable of `with` clauses
    pub item: Option<VarId>,
    /// a real coverpoint: values are ordered keys of the doubles (`rkey`)
    pub real: bool,
}

#[derive(Debug)]
pub enum Sel {
    /// cross item position, bin name, intersect set
    Binsof(usize, Option<String>, Option<Vec<Rng>>),
    Not(Box<Sel>),
    And(Box<Sel>, Box<Sel>),
    Or(Box<Sel>, Box<Sel>),
    /// `with (expr) [matches n]`: the variables standing for the cross items
    /// in `expr`; matches None = 1, Some(None) = `$` (all value tuples)
    With(Box<Sel>, Vec<VarId>, Expr, Option<Option<Expr>>),
    /// cross_set_expression: a queue of packed value tuples, the bit offset
    /// of each item's field, matches
    Set(Expr, Vec<u32>, Option<Option<Expr>>),
    /// every cross product (the cross's own name)
    All,
}

#[derive(Debug)]
pub struct XBinDef {
    pub name: String,
    /// `bins b[]`: one bin per selected cross product
    pub arr: bool,
    pub kind: BKind,
    pub sel: Sel,
    pub iff: Option<Expr>,
    pub loc: Loc,
}

#[derive(Debug)]
pub struct CrossDef {
    pub name: String,
    #[allow(dead_code)]
    pub loc: Loc,
    /// coverpoint indices
    pub items: Vec<usize>,
    pub iff: Option<Expr>,
    pub bins: Vec<XBinDef>,
    pub opts: OptDefs,
}

/// item code of a cross in `$__cg_cov` / `$__cg_ctl` / `$__cg_opt` (coverpoints: their index)
pub const CROSS_BIT: i64 = 1 << 16;

// ------------------------------------------------------------------ runtime

#[derive(Debug, Clone)]
struct Opts {
    weight: i64,
    goal: i64,
    at_least: i64,
    auto_bin_max: i64,
    per_instance: bool,
    merge: bool,
    comment: String,
}

impl Default for Opts {
    fn default() -> Self {
        Opts { weight: 1, goal: 100, at_least: 1, auto_bin_max: 64, per_instance: false, merge: false, comment: String::new() }
    }
}

impl Opts {
    fn set(&mut self, o: Opt, v: &V, w: u32, name: &mut Option<String>) {
        if o.is_str() {
            let s = val::to_str(w, v);
            match o {
                Opt::Comment => self.comment = s,
                _ => *name = Some(s),
            }
            return;
        }
        let n = crate::eval::to_i64(v, w, false).unwrap_or(0);
        match o {
            Opt::Weight => self.weight = n,
            Opt::Goal => self.goal = n,
            Opt::AtLeast => self.at_least = n,
            Opt::AutoBinMax => self.auto_bin_max = n,
            Opt::PerInstance => self.per_instance = n != 0,
            Opt::MergeInstances => self.merge = n != 0,
            _ => {}
        }
    }
}

/// a set of values: ranges and wildcard patterns (value, care mask)
#[derive(Debug, Clone, Default)]
struct VSet {
    r: Vec<(i128, i128)>,
    wild: Vec<(u128, u128)>,
}

impl VSet {
    fn is_empty(&self) -> bool {
        self.r.is_empty() && self.wild.is_empty()
    }
    fn contains(&self, v: i128, w: u32) -> bool {
        let u = (v as u128) & mask128(w);
        self.r.iter().any(|&(a, b)| a <= v && v <= b) || self.wild.iter().any(|&(x, m)| u & m == x & m)
    }
    fn single(v: i128) -> VSet {
        VSet { r: vec![(v, v)], wild: vec![] }
    }
    /// remove the values of `x` (its ranges) from the ranges of self
    fn subtract(&mut self, x: &[(i128, i128)]) {
        for &(a, b) in x {
            let mut out = Vec::new();
            for &(lo, hi) in &self.r {
                if b < lo || a > hi {
                    out.push((lo, hi));
                    continue;
                }
                if lo < a {
                    out.push((lo, a - 1));
                }
                if hi > b {
                    out.push((b + 1, hi));
                }
            }
            self.r = out;
        }
    }
    fn count(&self, w: u32) -> u128 {
        self.r.iter().map(|&(a, b)| (b - a) as u128 + 1).fold(0u128, |x, y| x.saturating_add(y)) + self.wild.iter().map(|&(_, m)| 1u128 << (w - (m & mask128(w)).count_ones()).min(127)).sum::<u128>()
    }
    /// values in order (with duplicates), wildcard patterns expanded
    fn values(&self, w: u32, s: bool, l: Loc) -> Result<Vec<i128>, String> {
        if self.count(w) > MAX_ENUM {
            return Err(format!("line {}: too many values in a bin specification", l.line));
        }
        let mut out = Vec::new();
        for &(a, b) in &self.r {
            let mut v = a;
            while v <= b {
                out.push(v);
                v += 1;
            }
        }
        for &(x, m) in &self.wild {
            let m = m & mask128(w);
            let free: Vec<u32> = (0..w).filter(|i| m >> i & 1 == 0).collect();
            for k in 0..(1u128 << free.len()) {
                let mut u = x & m;
                for (j, b) in free.iter().enumerate() {
                    u |= (k >> j & 1) << b;
                }
                out.push(from_bits(u, w, s));
            }
        }
        Ok(out)
    }
    fn intersects(&self, o: &VSet, w: u32, s: bool) -> bool {
        for &(a, b) in &self.r {
            if o.r.iter().any(|&(c, d)| a <= d && c <= b) {
                return true;
            }
        }
        // wildcard patterns: compare small sets value by value
        if self.wild.is_empty() && o.wild.is_empty() {
            return false;
        }
        let (small, other) = if self.count(w) <= o.count(w) { (self, o) } else { (o, self) };
        match small.values(w, s, Loc::default()) {
            Ok(vs) => vs.iter().any(|&v| other.contains(v, w)),
            Err(_) => true,
        }
    }
}

/// the widest coverpoint (values are kept as i128)
pub const MAX_CP_W: u32 = 127;

fn mask128(w: u32) -> u128 {
    if w >= 128 {
        u128::MAX
    } else {
        (1u128 << w) - 1
    }
}

/// the low 128 bits of the a-plane of a value
fn v128(v: &V) -> u128 {
    v.a_word(0) as u128 | (v.a_word(1) as u128) << 64
}

fn v_of(w: u32, u: u128) -> V {
    let u = u & mask128(w);
    V::from_words(w, &[u as u64, (u >> 64) as u64], &[0, 0])
}

fn from_bits(u: u128, w: u32, s: bool) -> i128 {
    let w = w.min(MAX_CP_W);
    let u = u & mask128(w);
    if s && w > 0 && (u >> (w - 1)) & 1 == 1 {
        (u | !mask128(w)) as i128
    } else {
        u as i128
    }
}

/// an order-preserving integer key of a double (real coverpoints)
fn rkey(f: f64) -> i128 {
    let f = if f == 0.0 { 0.0 } else { f };
    let b = f.to_bits();
    (if b >> 63 == 1 { !b } else { b | 1 << 63 }) as i128
}

/// the value of `e` in the value space of coverpoint `cp`; None for x/z
fn cp_value(k: &mut Kernel, e: &Expr, cp: &CpDef) -> R<Option<i128>> {
    let v = ev(k, e)?;
    if v.has_xz() {
        return Ok(None);
    }
    Ok(Some(if cp.real {
        if e.real {
            rkey(f64::from_bits(v.lo()))
        } else {
            rkey(val::to_f64(e.w, e.s, &v))
        }
    } else {
        from_bits(v128(&v), e.w, e.s)
    }))
}

fn domain(w: u32, s: bool) -> (i128, i128) {
    if s {
        (-(1i128 << (w - 1)), (1i128 << (w - 1)) - 1)
    } else {
        (0, i128::MAX >> (127 - w.min(127)))
    }
}

#[derive(Debug, Clone)]
struct TElem {
    set: VSet,
    neg: bool,
    min: u32,
    max: u32,
}

#[derive(Debug, Clone)]
enum M {
    Set(VSet),
    /// alternatives of a transition bin, and the live NFA states (alt, pos, count)
    Trans(Vec<Vec<TElem>>, Vec<(u32, u32, u32)>),
    Default,
    DefaultSeq,
}

#[derive(Debug, Clone)]
struct RBin {
    name: String,
    def: usize,
    m: M,
    hits: u64,
}

impl RBin {
    fn set_contains(&self, v: i128, w: u32) -> bool {
        matches!(&self.m, M::Set(s) if s.contains(v, w))
    }
    /// advance a transition bin by one sample; true when a transition ends here
    fn step(&mut self, v: i128, w: u32) -> bool {
        let (alts, states) = match &mut self.m {
            M::Trans(a, s) => (a, s),
            _ => return false,
        };
        fn eps(el: &[TElem], a: u32, p: u32, c: u32, out: &mut Vec<(u32, u32, u32)>, hit: &mut bool) {
            if p as usize == el.len() {
                *hit = true;
                return;
            }
            out.push((a, p, c));
            if c >= el[p as usize].min {
                eps(el, a, p + 1, 0, out, hit);
            }
        }
        let mut cur = std::mem::take(states);
        let mut dummy = false;
        for a in 0..alts.len() {
            eps(&alts[a], a as u32, 0, 0, &mut cur, &mut dummy);
        }
        cur.sort_unstable();
        cur.dedup();
        let mut next = Vec::new();
        let mut hit = false;
        for (a, p, c) in cur {
            let el = &alts[a as usize];
            let e = &el[p as usize];
            if e.set.contains(v, w) != e.neg && c < e.max {
                let cap = if e.max == INF { e.min.max(1) } else { e.max };
                eps(el, a, p, (c + 1).min(cap), &mut next, &mut hit);
            }
        }
        next.sort_unstable();
        next.dedup();
        *states = next;
        hit
    }
    fn intersects(&self, o: &VSet, w: u32, s: bool) -> bool {
        match &self.m {
            M::Set(x) => x.intersects(o, w, s),
            M::Trans(alts, _) => alts.iter().flatten().any(|e| !e.neg && e.set.intersects(o, w, s)),
            _ => false,
        }
    }
}

#[derive(Debug)]
struct PInst {
    opts: Opts,
    /// type options (`type_option.weight/goal/comment`)
    topts: Opts,
    on: bool,
    auto: bool,
    bins: Vec<RBin>,
    ignore: Vec<RBin>,
    illegal: Vec<RBin>,
    dflt: Option<RBin>,
    /// `bins b[] = default`: one bin per value that hit the default bin
    dvals: Option<Vec<(i128, u64)>>,
    dseq: Option<RBin>,
    /// bins hit by the last sample (for crosses); None: not sampled
    hit: Option<Vec<usize>>,
}

#[derive(Debug)]
struct XBin {
    name: String,
    def: usize,
    tuples: Vec<usize>,
    hits: u64,
}

#[derive(Debug)]
struct XInst {
    opts: Opts,
    topts: Opts,
    on: bool,
    dims: Vec<usize>,
    /// automatic cross bins: tuple, hits
    auto: Vec<(usize, u64)>,
    /// tuple -> index in `auto` (u32::MAX: none)
    auto_of: Vec<u32>,
    user: Vec<XBin>,
    ignore: Vec<XBin>,
    illegal: Vec<XBin>,
}

#[derive(Debug)]
struct Inst {
    ty: usize,
    site: usize,
    name: String,
    args: Vec<V>,
    on: bool,
    opts: Opts,
    topts: Opts,
    points: Vec<PInst>,
    crosses: Vec<XInst>,
    /// values of the object-dependent sampling event terms (CgType::obj_ev)
    /// at the last check
    ev_prev: Vec<V>,
    /// the object-dependent sampling event occurred since the last sample
    ev_hit: bool,
}

pub struct Cover {
    insts: Vec<Inst>,
}

impl Cover {
    pub fn new(k: &Kernel) -> Option<Box<Cover>> {
        if k.d.cover.types.is_empty() {
            return None;
        }
        Some(Box::new(Cover { insts: Vec::new() }))
    }
}

impl Cover {
    /// handles held by the stored constructor arguments of the instances
    pub fn gc_roots(&self, d: &Design, root: &mut dyn FnMut(u64, Option<&Rc<crate::ir::CTy>>)) {
        for it in &self.insts {
            for ((is_ref, v), x) in d.cover.types[it.ty].formals.iter().zip(it.args.iter()) {
                let var = &d.vars[*v as usize];
                if !*is_ref && var.kind == crate::ir::VKind::Handle {
                    root(x.lo(), var.ct.as_ref());
                }
            }
        }
    }
}

type R<T> = Result<T, String>;

fn ev(k: &mut Kernel, e: &Expr) -> R<V> {
    Ev::new(k).eval(e)
}

fn ev_i64(k: &mut Kernel, e: &Expr) -> R<i64> {
    let v = ev(k, e)?;
    crate::eval::to_i64(&v, e.w, e.s).ok_or_else(|| "x/z value in a coverage expression".to_string())
}

fn ev_true(k: &mut Kernel, e: &Option<Expr>) -> R<bool> {
    match e {
        None => Ok(true),
        Some(e) => Ok(ev(k, e)?.is_true()),
    }
}

fn file_line(k: &Kernel, l: Loc) -> String {
    format!("{}:{}", k.d.files.get(l.file as usize).cloned().unwrap_or_default(), l.line)
}

fn fmt_val(v: i128, enm: &Option<Rc<EnumInfo>>, w: u32) -> String {
    if let Some(e) = enm {
        if let Some((n, _)) = e.items.iter().find(|(_, x)| x.to_u64().map(|u| u as u128 & mask128(w)) == Some((v as u128) & mask128(w))) {
            return n.clone();
        }
    }
    v.to_string()
}

/// write the constructor arguments (inputs stored, refs re-read) and sample arguments
fn bind_args(k: &mut Kernel, d: &Design, inst_ty: usize, args: &[V], site_refs: Option<&[Option<Expr>]>) -> R<()> {
    let ty = &d.cover.types[inst_ty];
    for (i, (is_ref, v)) in ty.formals.iter().enumerate() {
        if *is_ref {
            if let Some(Some(e)) = site_refs.and_then(|r| r.get(i)) {
                let x = ev(k, e)?;
                let w = d.vars[*v as usize].w;
                k.put(*v, 0, val::ext(&x, e.w, w, e.s));
            }
        } else if let Some(x) = args.get(i) {
            k.put(*v, 0, x.clone());
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ instance construction

fn eval_set(k: &mut Kernel, rs: &[Rng], cp: &CpDef, wildcard: bool) -> R<VSet> {
    let (dmin, dmax) = domain(cp.w, cp.s);
    let mut out = VSet::default();
    for r in rs {
        match r {
            Rng::Val(e) => {
                let x = match cp_value(k, e, cp)? {
                    Some(x) => x,
                    None => {
                        if wildcard && !cp.real {
                            let v = ev(k, e)?;
                            let a = v.a_word(0) as u128 | (v.a_word(1) as u128) << 64;
                            let b = v.b_word(0) as u128 | (v.b_word(1) as u128) << 64;
                            let care = !b;
                            out.wild.push((a & care, care & mask128(cp.w)));
                        }
                        continue;
                    }
                };
                if x >= dmin && x <= dmax {
                    out.r.push((x, x));
                }
            }
            Rng::Arr(e) => {
                let (ew, es) = e.ct.as_ref().map(|c| (c.ew, c.es)).unwrap_or((e.w, e.s));
                if let crate::heap::Obj::Seq(q) = Ev::new(k).eval_cont(e)? {
                    for v in q {
                        if v.has_xz() {
                            continue;
                        }
                        let x = if cp.real { rkey(val::to_f64(ew, es, &v)) } else { from_bits(v128(&v), ew, es) };
                        if x >= dmin && x <= dmax {
                            out.r.push((x, x));
                        }
                    }
                }
            }
            Rng::Range(a, b) => {
                let lo = match a {
                    Some(e) => cp_value(k, e, cp)?.ok_or("x/z value in a coverage expression")?,
                    None => dmin,
                };
                let hi = match b {
                    Some(e) => cp_value(k, e, cp)?.ok_or("x/z value in a coverage expression")?,
                    None => dmax,
                };
                let (lo, hi) = (lo.max(dmin), hi.min(dmax));
                if lo <= hi {
                    out.r.push((lo, hi));
                }
            }
        }
    }
    Ok(out)
}

fn domain_set(cp: &CpDef) -> VSet {
    match &cp.enm {
        Some(e) => VSet { r: e.items.iter().filter_map(|(_, v)| v.to_u64()).map(|u| from_bits(u as u128, cp.w, cp.s)).map(|v| (v, v)).collect(), wild: vec![] },
        None => {
            let (a, b) = domain(cp.w, cp.s);
            VSet { r: vec![(a, b)], wild: vec![] }
        }
    }
}

/// filter a set by a `with` clause
fn filter_with(k: &mut Kernel, set: &VSet, cp: &CpDef, with: &Expr, l: Loc) -> R<VSet> {
    let item = cp.item.ok_or("with clause without an item variable")?;
    let mut out = VSet::default();
    for v in set.values(cp.w, cp.s, l)? {
        k.put(item, 0, v_of(cp.w, v as u128));
        if ev(k, with)?.is_true() {
            match out.r.last_mut() {
                Some(last) if last.1 + 1 == v => last.1 = v,
                _ => out.r.push((v, v)),
            }
        }
    }
    Ok(out)
}

/// expand a transition set into NFA alternatives
fn trans_alts(steps: &[(VSet, RepKind, u32, u32)]) -> R<Vec<Vec<TElem>>> {
    let mut alts: Vec<Vec<TElem>> = vec![vec![]];
    for (set, rep, lo, hi) in steps {
        let mut choices: Vec<Vec<TElem>> = Vec::new();
        match rep {
            RepKind::Consec => choices.push(vec![TElem { set: set.clone(), neg: false, min: *lo, max: *hi }]),
            RepKind::Goto | RepKind::NonConsec => {
                for n in *lo..=*hi {
                    let mut c = Vec::new();
                    for _ in 0..n {
                        c.push(TElem { set: set.clone(), neg: true, min: 0, max: INF });
                        c.push(TElem { set: set.clone(), neg: false, min: 1, max: 1 });
                    }
                    if *rep == RepKind::NonConsec {
                        c.push(TElem { set: set.clone(), neg: true, min: 0, max: INF });
                    }
                    choices.push(c);
                }
            }
        }
        let mut next = Vec::new();
        for a in &alts {
            for c in &choices {
                let mut x = a.clone();
                x.extend(c.iter().cloned());
                next.push(x);
            }
        }
        if next.len() > 256 {
            return Err("transition bin with too many alternatives".into());
        }
        alts = next;
    }
    Ok(alts)
}

fn rep_text(rep: RepKind, lo: u32, hi: u32) -> String {
    if rep == RepKind::Consec && lo == 1 && hi == 1 {
        return String::new();
    }
    let op = match rep {
        RepKind::Consec => "*",
        RepKind::Goto => "->",
        RepKind::NonConsec => "=",
    };
    if lo == hi {
        format!("[{}{}]", op, lo)
    } else {
        format!("[{}{}:{}]", op, lo, hi)
    }
}

/// the bins of a bin array of a real coverpoint: (first key, last key, text).
/// `[a:b]` is cut into intervals of the given width (Err: into `n` equal
/// ones) that do not hold their upper bound, except for the last one.
fn real_bins(k: &mut Kernel, rs: &[Rng], cp: &CpDef, by: Result<f64, usize>) -> R<Vec<(i128, i128, String)>> {
    let num = |k: &mut Kernel, e: &Option<Expr>| -> R<f64> {
        let e = e.as_ref().ok_or("an array of real bins needs bounded ranges")?;
        let v = ev(k, e)?;
        Ok(if e.real { f64::from_bits(v.lo()) } else { val::to_f64(e.w, e.s, &v) })
    };
    // (12 digits: without the rounding errors of the sums)
    let text = |x: f64| format!("{:.12}", x).parse::<f64>().unwrap_or(x).to_string();
    let mut out = Vec::new();
    if by.is_err() && !matches!(rs, [Rng::Range(..)]) {
        return Err("a real bin array of a fixed size takes one range".into());
    }
    for r in rs {
        match r {
            Rng::Range(a, b) => {
                let (a, b) = (num(k, a)?, num(k, b)?);
                if a.is_nan() || b.is_nan() || a > b {
                    continue;
                }
                let (n, step) = match by {
                    Ok(w) if w > 0.0 => ((((b - a) / w - 1e-9).ceil()).max(1.0), w),
                    Ok(_) => return Err("type_option.real_interval must be positive".into()),
                    Err(n) => (n as f64, (b - a) / n as f64),
                };
                if n > MAX_ENUM as f64 {
                    return Err("too many bins".into());
                }
                let n = n as usize;
                for i in 0..n {
                    let lo = a + step * i as f64;
                    let hi = if i + 1 == n { b } else { a + step * (i + 1) as f64 };
                    let last = rkey(hi) - (i + 1 < n) as i128;
                    if rkey(lo) <= last {
                        out.push((rkey(lo), last, format!("{}:{}", text(lo), text(hi))));
                    }
                }
            }
            _ => {
                for (a, _) in eval_set(k, std::slice::from_ref(r), cp, false)?.r {
                    let b = a as u64;
                    let f = f64::from_bits(if b >> 63 == 1 { b & !(1 << 63) } else { !b });
                    out.push((a, a, f.to_string()));
                }
            }
        }
    }
    Ok(out)
}

fn build_point(k: &mut Kernel, cp: &CpDef, gopts: &Opts, tyname: &str, interval: f64) -> R<PInst> {
    let mut interval = interval;
    let mut opts = Opts { at_least: gopts.at_least, auto_bin_max: gopts.auto_bin_max, ..Opts::default() };
    let mut topts = Opts::default();
    let mut nm = None;
    for (o, is_type, e) in &cp.opts {
        let v = ev(k, e)?;
        if *o == Opt::RealInterval {
            interval = f64::from_bits(v.lo());
        } else if *is_type {
            topts.set(*o, &v, e.w, &mut nm);
        } else {
            opts.set(*o, &v, e.w, &mut nm);
        }
    }
    let mut p = PInst { opts, topts, on: true, auto: false, bins: vec![], ignore: vec![], illegal: vec![], dflt: None, dvals: None, dseq: None, hit: None };
    // values excluded from all bins: unconditional, non-wildcard ignore/illegal value bins
    let mut excl: Vec<(i128, i128)> = Vec::new();
    for b in &cp.bins {
        if b.kind != BKind::Bins && b.iff.is_none() && !b.wildcard {
            let set = match &b.spec {
                BSpec::Values(rs) => eval_set(k, rs, cp, false)?,
                BSpec::Domain => domain_set(cp),
                _ => continue,
            };
            let set = match &b.with {
                Some(wexpr) => filter_with(k, &set, cp, wexpr, b.loc)?,
                None => set,
            };
            excl.extend(set.r);
        }
    }
    let w = cp.w;
    let mut explicit = false;
    for (di, b) in cp.bins.iter().enumerate() {
        let mk = |name: String, m: M| RBin { name, def: di, m, hits: 0 };
        match &b.spec {
            BSpec::Default => {
                p.dflt = Some(mk(b.name.clone(), M::Default));
                if !matches!(b.arr, BArr::One) {
                    p.dvals = Some(Vec::new());
                }
                continue;
            }
            BSpec::DefaultSeq => {
                p.dseq = Some(mk(b.name.clone(), M::DefaultSeq));
                continue;
            }
            _ => {}
        }
        let mut out: Vec<RBin> = Vec::new();
        match &b.spec {
            BSpec::Values(rs) if cp.real && !matches!(b.arr, BArr::One) => {
                let by = match &b.arr {
                    BArr::Count(n) => match ev_i64(k, n)? {
                        n if n > 0 => Err(n as usize),
                        _ => return Err(format!("{}: line {}: bin array size must be positive", tyname, b.loc.line)),
                    },
                    _ => Ok(interval),
                };
                for (lo, hi, text) in real_bins(k, rs, cp, by)? {
                    let mut s = VSet { r: vec![(lo, hi)], wild: vec![] };
                    if b.kind == BKind::Bins {
                        s.subtract(&excl);
                    }
                    if !s.is_empty() {
                        out.push(mk(format!("{}[{}]", b.name, text), M::Set(s)));
                    }
                }
            }
            BSpec::Values(_) | BSpec::Domain => {
                let set = match &b.spec {
                    BSpec::Values(rs) => eval_set(k, rs, cp, b.wildcard)?,
                    _ => domain_set(cp),
                };
                let set = match &b.with {
                    Some(wexpr) => filter_with(k, &set, cp, wexpr, b.loc)?,
                    None => set,
                };
                let strip = |mut s: VSet| {
                    if b.kind == BKind::Bins {
                        s.subtract(&excl);
                    }
                    s
                };
                match &b.arr {
                    BArr::One => out.push(mk(b.name.clone(), M::Set(strip(set)))),
                    BArr::Each => {
                        let mut seen = std::collections::HashSet::new();
                        for v in set.values(w, cp.s, b.loc)? {
                            if seen.insert(v) {
                                out.push(mk(format!("{}[{}]", b.name, fmt_val(v, &cp.enm, w)), M::Set(strip(VSet::single(v)))));
                            }
                        }
                    }
                    BArr::Count(n) => {
                        let n = ev_i64(k, n)?;
                        if n <= 0 {
                            return Err(format!("{}: line {}: bin array size must be positive", tyname, b.loc.line));
                        }
                        let vals = set.values(w, cp.s, b.loc)?;
                        let n = (n as usize).min(vals.len());
                        if n > 0 {
                            let per = vals.len() / n;
                            for i in 0..n {
                                let end = if i == n - 1 { vals.len() } else { (i + 1) * per };
                                let mut s = VSet::default();
                                for &v in &vals[i * per..end] {
                                    match s.r.last_mut() {
                                        Some(last) if last.1 + 1 == v => last.1 = v,
                                        _ => s.r.push((v, v)),
                                    }
                                }
                                out.push(mk(format!("{}[{}]", b.name, i), M::Set(strip(s))));
                            }
                        }
                    }
                }
                // a bin whose values were all excluded is removed
                if b.kind == BKind::Bins {
                    out.retain(|x| !matches!(&x.m, M::Set(s) if s.is_empty()));
                }
            }
            BSpec::Trans(sets) => {
                let mut esets = Vec::new();
                for steps in sets {
                    let mut es = Vec::new();
                    for st in steps {
                        let set = eval_set(k, &st.set, cp, b.wildcard)?;
                        let lo = ev_i64(k, &st.lo)?.max(0) as u32;
                        let hi = ev_i64(k, &st.hi)?.max(lo as i64) as u32;
                        es.push((set, st.rep, lo, hi));
                    }
                    esets.push(es);
                }
                match &b.arr {
                    BArr::One => {
                        let mut alts = Vec::new();
                        for es in &esets {
                            alts.extend(trans_alts(es)?);
                        }
                        out.push(mk(b.name.clone(), M::Trans(alts, vec![])));
                    }
                    _ => {
                        // one bin per sequence of single values
                        for es in &esets {
                            let mut seqs: Vec<(Vec<(VSet, RepKind, u32, u32)>, String)> = vec![(vec![], String::new())];
                            for (set, rep, lo, hi) in es {
                                let vals = set.values(w, cp.s, b.loc)?;
                                let mut next = Vec::new();
                                for (sq, txt) in &seqs {
                                    for &v in &vals {
                                        let mut s2 = sq.clone();
                                        s2.push((VSet::single(v), *rep, *lo, *hi));
                                        let t = format!("{}{}{}{}", txt, if txt.is_empty() { "" } else { "=>" }, fmt_val(v, &cp.enm, w), rep_text(*rep, *lo, *hi));
                                        next.push((s2, t));
                                    }
                                }
                                if next.len() as u128 > MAX_ENUM {
                                    return Err(format!("line {}: too many transition bins", b.loc.line));
                                }
                                seqs = next;
                            }
                            for (sq, txt) in seqs {
                                out.push(mk(format!("{}[{}]", b.name, txt), M::Trans(trans_alts(&sq)?, vec![])));
                            }
                        }
                    }
                }
            }
            _ => unreachable!(),
        }
        match b.kind {
            BKind::Bins => {
                explicit = true;
                p.bins.extend(out);
            }
            BKind::Ignore => p.ignore.extend(out),
            BKind::Illegal => p.illegal.extend(out),
        }
    }
    if !explicit && cp.real {
        return Err("a real coverpoint needs explicit bins".into());
    }
    if !explicit {
        // automatic bins (§19.5.3)
        p.auto = true;
        if let Some(e) = &cp.enm {
            for (n, v) in &e.items {
                if let Some(u) = v.to_u64() {
                    let mut s = VSet::single(from_bits(u as u128, w, cp.s));
                    s.subtract(&excl);
                    p.bins.push(RBin { name: format!("auto[{}]", n), def: usize::MAX, m: M::Set(s), hits: 0 });
                }
            }
        } else {
            let (dmin, _) = domain(w, cp.s);
            let n = 1u128 << w;
            let abm = p.opts.auto_bin_max.max(1) as u128;
            let nb = abm.min(n);
            let per = n / nb;
            for i in 0..nb {
                let lo = dmin + (i * per) as i128;
                let hi = if i == nb - 1 { dmin + n as i128 - 1 } else { lo + per as i128 - 1 };
                let name = if lo == hi { format!("auto[{}]", lo) } else { format!("auto[{}:{}]", lo, hi) };
                let mut s = VSet { r: vec![(lo, hi)], wild: vec![] };
                s.subtract(&excl);
                p.bins.push(RBin { name, def: usize::MAX, m: M::Set(s), hits: 0 });
            }
        }
        p.bins.retain(|x| !matches!(&x.m, M::Set(s) if s.is_empty()));
    }
    Ok(p)
}

/// precomputed data of a selection node, in visiting order
enum SelData {
    /// binsof: the intersect set
    Isect(Option<VSet>),
    /// with / cross set: the selected cross products
    Tuples(Vec<bool>),
}

fn sel_eval(sel: &Sel, t: usize, tuple: &[usize], pts: &[&PInst], cps: &[&CpDef], sets: &[SelData], path: &mut usize) -> bool {
    match sel {
        Sel::Binsof(i, bn, _) => {
            let idx = *path;
            *path += 1;
            let b = &pts[*i].bins[tuple[*i]];
            let name_ok = match bn {
                Some(n) => b.name == *n || (b.name.starts_with(n.as_str()) && b.name[n.len()..].starts_with('[')),
                None => true,
            };
            name_ok
                && match &sets[idx] {
                    SelData::Isect(Some(s)) => b.intersects(s, cps[*i].w, cps[*i].s),
                    _ => true,
                }
        }
        Sel::Not(a) => !sel_eval(a, t, tuple, pts, cps, sets, path),
        Sel::And(a, b) => {
            let x = sel_eval(a, t, tuple, pts, cps, sets, path);
            let y = sel_eval(b, t, tuple, pts, cps, sets, path);
            x && y
        }
        Sel::Or(a, b) => {
            let x = sel_eval(a, t, tuple, pts, cps, sets, path);
            let y = sel_eval(b, t, tuple, pts, cps, sets, path);
            x || y
        }
        Sel::With(a, ..) => {
            let x = sel_eval(a, t, tuple, pts, cps, sets, path);
            let idx = *path;
            *path += 1;
            x && matches!(&sets[idx], SelData::Tuples(v) if v[t])
        }
        Sel::Set(..) => {
            let idx = *path;
            *path += 1;
            matches!(&sets[idx], SelData::Tuples(v) if v[t])
        }
        Sel::All => true,
    }
}

/// the values of a bin (none for transition bins)
fn bin_values(b: &RBin, cp: &CpDef) -> R<Vec<i128>> {
    match &b.m {
        M::Set(s) => s.values(cp.w, cp.s, cp.loc),
        _ => Ok(vec![]),
    }
}

fn threshold(k: &mut Kernel, m: &Option<Option<Expr>>) -> R<Option<u128>> {
    Ok(match m {
        None => Some(1),
        Some(None) => None,
        Some(Some(e)) => Some(ev_i64(k, e)?.max(0) as u128),
    })
}

/// precompute the data of the nodes of a selection, in visiting order
fn sel_sets(k: &mut Kernel, sel: &Sel, pts: &[&PInst], cps: &[&CpDef], dims: &[usize], out: &mut Vec<SelData>) -> R<()> {
    match sel {
        Sel::Binsof(i, _, is) => {
            let s = match is {
                Some(rs) => Some(eval_set(k, rs, cps[*i], false)?),
                None => None,
            };
            out.push(SelData::Isect(s));
        }
        Sel::Not(a) => sel_sets(k, a, pts, cps, dims, out)?,
        Sel::And(a, b) | Sel::Or(a, b) => {
            sel_sets(k, a, pts, cps, dims, out)?;
            sel_sets(k, b, pts, cps, dims, out)?;
        }
        Sel::With(a, vars, e, m) => {
            let start = out.len();
            sel_sets(k, a, pts, cps, dims, out)?;
            let thr = threshold(k, m)?;
            let total: usize = dims.iter().product();
            let mut sel = vec![false; total];
            let mut tuple = Vec::new();
            for t in 0..total {
                decode(t, dims, &mut tuple);
                let mut path = start;
                if !sel_eval(a, t, &tuple, pts, cps, out, &mut path) {
                    continue;
                }
                // value tuples of this cross product
                let mut vals = Vec::new();
                let mut n: u128 = 1;
                for (i, p) in pts.iter().enumerate() {
                    let v = bin_values(&p.bins[tuple[i]], cps[i])?;
                    n = n.saturating_mul(v.len() as u128);
                    vals.push(v);
                }
                if n > MAX_ENUM {
                    return Err("cross bin with clause: too many value tuples".into());
                }
                let need = thr.unwrap_or(n);
                if n == 0 || need > n {
                    continue;
                }
                let mut idx = vec![0usize; vals.len()];
                let (mut ok, mut seen) = (0u128, 0u128);
                loop {
                    for (i, v) in vars.iter().enumerate() {
                        k.put(*v, 0, v_of(cps[i].w, vals[i][idx[i]] as u128));
                    }
                    seen += 1;
                    if ev(k, e)?.is_true() {
                        ok += 1;
                    }
                    // stop when decided
                    if ok >= need || n - seen + ok < need {
                        break;
                    }
                    let mut j = idx.len();
                    while j > 0 {
                        j -= 1;
                        idx[j] += 1;
                        if idx[j] < vals[j].len() {
                            break;
                        }
                        idx[j] = 0;
                    }
                }
                sel[t] = ok >= need;
            }
            out.push(SelData::Tuples(sel));
        }
        Sel::Set(e, offs, m) => {
            let thr = threshold(k, m)?;
            let total: usize = dims.iter().product();
            let ew = e.ct.as_ref().map(|c| c.ew).unwrap_or(e.w);
            let mut q = match Ev::new(k).eval_cont(e)? {
                crate::heap::Obj::Seq(q) => q.into_iter().filter(|v| !v.has_xz()).map(|v| v.words(ew).0).collect::<Vec<_>>(),
                _ => vec![],
            };
            q.sort();
            q.dedup();
            // per cross product: the number of its value tuples in the set
            let mut cnt = vec![0u128; total];
            for words in &q {
                let v = V::from_words(ew, words, &vec![0; words.len()]);
                let mut lists: Vec<Vec<usize>> = Vec::new();
                for (i, p) in pts.iter().enumerate() {
                    let f = val::get_bits(&v, ew, offs[i] as i64, cps[i].w);
                    let x = from_bits(v128(&f), cps[i].w, cps[i].s);
                    lists.push((0..p.bins.len()).filter(|&b| p.bins[b].set_contains(x, cps[i].w)).collect());
                }
                // every combination of matching bins
                let mut idx = vec![0usize; lists.len()];
                if lists.iter().any(|l| l.is_empty()) {
                    continue;
                }
                loop {
                    let mut t = 0;
                    for i in 0..lists.len() {
                        t = t * dims[i] + lists[i][idx[i]];
                    }
                    cnt[t] += 1;
                    let mut j = idx.len();
                    let mut done = true;
                    while j > 0 {
                        j -= 1;
                        idx[j] += 1;
                        if idx[j] < lists[j].len() {
                            done = false;
                            break;
                        }
                        idx[j] = 0;
                    }
                    if done {
                        break;
                    }
                }
            }
            let mut tuple = Vec::new();
            let mut sel = vec![false; total];
            for t in 0..total {
                if cnt[t] == 0 {
                    continue;
                }
                sel[t] = match thr {
                    Some(n) => cnt[t] >= n,
                    None => {
                        decode(t, dims, &mut tuple);
                        let mut n: u128 = 1;
                        for (i, p) in pts.iter().enumerate() {
                            n = n.saturating_mul(bin_values(&p.bins[tuple[i]], cps[i])?.len() as u128);
                        }
                        cnt[t] >= n
                    }
                };
            }
            out.push(SelData::Tuples(sel));
        }
        Sel::All => {}
    }
    Ok(())
}

fn decode(mut t: usize, dims: &[usize], out: &mut Vec<usize>) {
    out.clear();
    out.resize(dims.len(), 0);
    for i in (0..dims.len()).rev() {
        out[i] = t % dims[i];
        t /= dims[i];
    }
}

fn build_cross(k: &mut Kernel, x: &CrossDef, ty: &CgType, points: &[PInst], gopts: &Opts) -> R<XInst> {
    let mut opts = Opts { at_least: gopts.at_least, ..Opts::default() };
    let mut topts = Opts::default();
    let mut nm = None;
    for (o, is_type, e) in &x.opts {
        let v = ev(k, e)?;
        if *is_type {
            topts.set(*o, &v, e.w, &mut nm);
        } else {
            opts.set(*o, &v, e.w, &mut nm);
        }
    }
    let pts: Vec<&PInst> = x.items.iter().map(|&i| &points[i]).collect();
    let cps: Vec<&CpDef> = x.items.iter().map(|&i| &ty.points[i]).collect();
    let dims: Vec<usize> = pts.iter().map(|p| p.bins.len()).collect();
    let total = dims.iter().try_fold(1usize, |a, &d| a.checked_mul(d)).filter(|&n| n as u128 <= MAX_ENUM).ok_or_else(|| format!("cross {}: too many cross products", x.name))?;
    let mut xi = XInst { opts, topts, on: true, dims: dims.clone(), auto: vec![], auto_of: vec![u32::MAX; total], user: vec![], ignore: vec![], illegal: vec![] };
    let mut claimed = vec![false; total];
    let mut tuple = Vec::new();
    for (di, b) in x.bins.iter().enumerate() {
        let mut sets = Vec::new();
        sel_sets(k, &b.sel, &pts, &cps, &dims, &mut sets)?;
        let mut tuples = Vec::new();
        for t in 0..total {
            decode(t, &dims, &mut tuple);
            let mut path = 0;
            if sel_eval(&b.sel, t, &tuple, &pts, &cps, &sets, &mut path) {
                tuples.push(t);
                claimed[t] = true;
            }
        }
        let xbs = if b.arr {
            // one bin per cross product, named by its bins
            tuples
                .iter()
                .map(|&t| {
                    decode(t, &dims, &mut tuple);
                    let names: Vec<&str> = pts.iter().zip(&tuple).map(|(p, &i)| p.bins[i].name.as_str()).collect();
                    XBin { name: format!("{}[<{}>]", b.name, names.join(",")), def: di, tuples: vec![t], hits: 0 }
                })
                .collect()
        } else {
            vec![XBin { name: b.name.clone(), def: di, tuples, hits: 0 }]
        };
        for xb in xbs {
            match b.kind {
                BKind::Bins => {
                    if !xb.tuples.is_empty() {
                        xi.user.push(xb)
                    }
                }
                BKind::Ignore => xi.ignore.push(xb),
                BKind::Illegal => xi.illegal.push(xb),
            }
        }
    }
    for t in 0..total {
        if !claimed[t] {
            xi.auto_of[t] = xi.auto.len() as u32;
            xi.auto.push((t, 0));
        }
    }
    Ok(xi)
}

/// the covergroup type `new` call `site` creates for the object `this`: the
/// one of the most derived class that extends the covergroup
fn site_type(k: &mut Kernel, d: &Design, site: usize, this: u64) -> usize {
    let mut ty = d.cover.sites[site].ty;
    if d.cover.derived.is_empty() || !d.cover.types[ty].owner {
        return ty;
    }
    let mut chain = Vec::new();
    let mut c = match k.heap.get(this) {
        Some(crate::heap::Obj::Class(c, ..)) => Some(*c),
        _ => None,
    };
    while let Some(x) = c {
        chain.push(x);
        c = d.classes[x as usize].parent;
    }
    for x in chain.into_iter().rev() {
        if let Some(t) = d.cover.derived.iter().find(|t| t.0 == x && t.1 == ty) {
            ty = t.2;
        }
    }
    ty
}

fn create(k: &mut Kernel, c: &mut Cover, site: usize, tid: usize, args: Vec<V>, idx: Vec<i64>) -> R<u64> {
    let d = k.d.clone();
    let st = &d.cover.sites[site];
    let ty = &d.cover.types[tid];
    let mut interval = 1.0;
    bind_args(k, &d, tid, &args, Some(&st.refs))?;
    let mut opts = Opts::default();
    let mut topts = Opts::default();
    let mut name = None;
    for (o, is_type, e) in &ty.opts {
        let v = ev(k, e)?;
        if *o == Opt::RealInterval {
            interval = f64::from_bits(v.lo());
        } else if *is_type {
            topts.set(*o, &v, e.w, &mut None);
            if *o == Opt::MergeInstances {
                opts.set(*o, &v, e.w, &mut None);
            }
        } else {
            opts.set(*o, &v, e.w, &mut name);
        }
    }
    let mut points = Vec::new();
    for cp in &ty.points {
        points.push(build_point(k, cp, &opts, &ty.name, interval).map_err(|m| format!("covergroup {}: coverpoint {}: {}", ty.name, cp.name, m))?);
    }
    let mut crosses = Vec::new();
    for x in &ty.crosses {
        crosses.push(build_cross(k, x, ty, &points, &opts)?);
    }
    let name = name.unwrap_or_else(|| {
        let base: String = st.name.clone() + &idx.iter().map(|i| format!("[{}]", i)).collect::<String>();
        // a name given to several instances gets a suffix
        let mut n = base.clone();
        let mut k = 0;
        while c.insts.iter().any(|i| i.name == n) {
            k += 1;
            n = format!("{}_{}", base, k);
        }
        n
    });
    // type options set at run time by an earlier instance apply to the new one
    if let Some(prev) = c.insts.iter().find(|i| d.cover.types[i.ty].group == ty.group) {
        topts = prev.topts.clone();
        opts.merge = prev.opts.merge;
        for (p, q) in points.iter_mut().zip(&prev.points) {
            p.topts = q.topts.clone();
        }
        for (x, y) in crosses.iter_mut().zip(&prev.crosses) {
            x.topts = y.topts.clone();
        }
    }
    c.insts.push(Inst { ty: tid, site, name, args, on: true, opts, topts, points, crosses, ev_prev: Vec::new(), ev_hit: false });
    db::on_create(&d, c);
    Ok(c.insts.len() as u64)
}

// ------------------------------------------------------------------ sampling

fn sample(k: &mut Kernel, c: &mut Cover, ii: usize, sargs: &[V]) -> R<()> {
    let d = k.d.clone();
    let ty = &d.cover.types[c.insts[ii].ty];
    if !c.insts[ii].on {
        return Ok(());
    }
    // an embedded covergroup whose object was collected
    if ty.owner && k.heap.get(c.insts[ii].args.first().map(|x| x.lo()).unwrap_or(0)).is_none() {
        return Ok(());
    }
    // ref actuals are re-read through the `new` call that created the instance
    let refs = Some(&d.cover.sites[c.insts[ii].site].refs[..]);
    let args = c.insts[ii].args.clone();
    bind_args(k, &d, c.insts[ii].ty, &args, refs)?;
    for (v, x) in ty.sample_args.iter().zip(sargs) {
        k.put(*v, 0, x.clone());
    }
    for (pi, cp) in ty.points.iter().enumerate() {
        let p = &mut c.insts[ii].points[pi];
        p.hit = None;
        if !p.on || !ev_true(k, &cp.iff)? {
            continue;
        }
        let x = ev(k, &cp.e)?;
        if x.has_xz() {
            continue;
        }
        let v = if cp.real {
            let f = f64::from_bits(x.lo());
            if f.is_nan() {
                continue;
            }
            rkey(f)
        } else {
            from_bits(v128(&x), cp.w, cp.s)
        };
        let w = cp.w;
        // bin guards
        let mut guard = vec![true; cp.bins.len()];
        for (i, b) in cp.bins.iter().enumerate() {
            if b.iff.is_some() {
                guard[i] = ev_true(k, &b.iff)?;
            }
        }
        let inst_name = c.insts[ii].name.clone();
        let p = &mut c.insts[ii].points[pi];
        let ok = |b: &RBin| b.def == usize::MAX || guard[b.def];
        // transition bins advance on every sample
        let mut ill = Vec::new();
        for b in p.illegal.iter_mut() {
            let m = if matches!(b.m, M::Trans(..)) { b.step(v, w) } else { b.set_contains(v, w) };
            if m && ok(b) {
                b.hits += 1;
                ill.push(b.name.clone());
            }
        }
        let mut ignored = false;
        for b in p.ignore.iter_mut() {
            let m = if matches!(b.m, M::Trans(..)) { b.step(v, w) } else { b.set_contains(v, w) };
            if m && ok(b) {
                b.hits += 1;
                ignored = true;
            }
        }
        let mut trans_done = Vec::new();
        for (i, b) in p.bins.iter_mut().enumerate() {
            if matches!(b.m, M::Trans(..)) && b.step(v, w) {
                trans_done.push(i);
            }
        }
        if !ill.is_empty() {
            for n in ill {
                k.errors += 1;
                let def = cp.bins.iter().find(|b| b.kind == BKind::Illegal && (n == b.name || n.starts_with(&format!("{}[", b.name)))).map(|b| b.loc).unwrap_or(cp.loc);
                let fl = file_line(k, def);
                let _ = std::io::Write::write_fmt(&mut k.out, format_args!("ERROR: {}: illegal bin {} of coverpoint {} hit in covergroup {} (value {})\n", fl, n, cp.name, inst_name, fmt_val(v, &cp.enm, w)));
            }
            continue;
        }
        if ignored {
            continue;
        }
        let mut hit = Vec::new();
        let mut any_val = false;
        for (i, b) in p.bins.iter_mut().enumerate() {
            let m = match &b.m {
                M::Set(s) => {
                    let m = s.contains(v, w);
                    any_val |= m;
                    m
                }
                M::Trans(..) => trans_done.contains(&i),
                _ => false,
            };
            if m && (b.def == usize::MAX || guard[b.def]) {
                b.hits += 1;
                hit.push(i);
            }
        }
        if !any_val {
            if let Some(b) = &mut p.dflt {
                if guard[b.def] {
                    b.hits += 1;
                    if let Some(dv) = &mut p.dvals {
                        match dv.binary_search_by_key(&v, |x| x.0) {
                            Ok(i) => dv[i].1 += 1,
                            Err(i) => dv.insert(i, (v, 1)),
                        }
                    }
                }
            }
        }
        if trans_done.is_empty() {
            if let Some(b) = &mut p.dseq {
                if guard[b.def] {
                    b.hits += 1;
                }
            }
        }
        p.hit = Some(hit);
    }
    for (xi, x) in ty.crosses.iter().enumerate() {
        if !c.insts[ii].crosses[xi].on {
            continue;
        }
        let hits: Option<Vec<Vec<usize>>> = x.items.iter().map(|&i| c.insts[ii].points[i].hit.clone()).collect();
        let hits = match hits {
            Some(h) if h.iter().all(|l| !l.is_empty()) => h,
            _ => continue,
        };
        if !ev_true(k, &x.iff)? {
            continue;
        }
        let mut guard = vec![true; x.bins.len()];
        for (i, b) in x.bins.iter().enumerate() {
            if b.iff.is_some() {
                guard[i] = ev_true(k, &b.iff)?;
            }
        }
        let inst_name = c.insts[ii].name.clone();
        let xs = &mut c.insts[ii].crosses[xi];
        // all combinations of the bins hit by each coverpoint
        let mut idx = vec![0usize; hits.len()];
        loop {
            let mut t = 0usize;
            for (j, l) in hits.iter().enumerate() {
                t = t * xs.dims[j] + l[idx[j]];
            }
            let mut ill = false;
            for b in xs.illegal.iter_mut() {
                if guard[b.def] && b.tuples.binary_search(&t).is_ok() {
                    b.hits += 1;
                    ill = true;
                    k.errors += 1;
                    let fl = file_line(k, x.bins[b.def].loc);
                    let _ = std::io::Write::write_fmt(&mut k.out, format_args!("ERROR: {}: illegal cross bin {} of cross {} hit in covergroup {}\n", fl, b.name, x.name, inst_name));
                }
            }
            let mut ign = false;
            for b in xs.ignore.iter_mut() {
                if guard[b.def] && b.tuples.binary_search(&t).is_ok() {
                    b.hits += 1;
                    ign = true;
                }
            }
            if !ill && !ign {
                for b in xs.user.iter_mut() {
                    if guard[b.def] && b.tuples.binary_search(&t).is_ok() {
                        b.hits += 1;
                    }
                }
                let a = xs.auto_of[t];
                if a != u32::MAX {
                    xs.auto[a as usize].1 += 1;
                }
            }
            // next combination
            let mut j = hits.len();
            loop {
                if j == 0 {
                    break;
                }
                j -= 1;
                idx[j] += 1;
                if idx[j] < hits[j].len() {
                    break;
                }
                idx[j] = 0;
                if j == 0 {
                    j = usize::MAX;
                    break;
                }
            }
            if j == usize::MAX {
                break;
            }
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ coverage numbers

fn pct(cov: usize, tot: usize) -> Option<f64> {
    if tot == 0 {
        None
    } else {
        Some(100.0 * cov as f64 / tot as f64)
    }
}

fn covered(hits: u64, at_least: i64) -> bool {
    hits as i64 >= at_least.max(1)
}

impl PInst {
    fn counts(&self) -> (usize, usize) {
        (self.bins.iter().filter(|b| covered(b.hits, self.opts.at_least)).count(), self.bins.len())
    }
}

impl XInst {
    fn counts(&self) -> (usize, usize) {
        let a = self.opts.at_least;
        let c = self.auto.iter().filter(|x| covered(x.1, a)).count() + self.user.iter().filter(|x| covered(x.hits, a)).count();
        (c, self.auto.len() + self.user.len())
    }
}

/// coverage items of an instance: (weight, counts)
fn items(i: &Inst) -> Vec<(i64, (usize, usize))> {
    i.points.iter().map(|p| (p.opts.weight, p.counts())).chain(i.crosses.iter().map(|x| (x.opts.weight, x.counts()))).collect()
}

fn wavg(l: impl Iterator<Item = (i64, Option<f64>)>) -> f64 {
    let (mut s, mut n) = (0.0, 0.0);
    for (w, p) in l {
        if let Some(p) = p {
            if w > 0 {
                s += w as f64 * p;
                n += w as f64;
            }
        }
    }
    if n == 0.0 {
        0.0
    } else {
        s / n
    }
}

fn inst_cov(i: &Inst) -> f64 {
    wavg(items(i).into_iter().map(|(w, (c, t))| (w, pct(c, t))))
}

/// merged bins of item `it` over instances: (name, hits) in first-seen order
fn merged_bins(insts: &[&Inst], it: usize) -> Vec<(String, u64)> {
    let mut out: Vec<(String, u64)> = Vec::new();
    let mut add = |n: &str, h: u64| match out.iter_mut().find(|x| x.0 == n) {
        Some(x) => x.1 += h,
        None => out.push((n.to_string(), h)),
    };
    for i in insts {
        let np = i.points.len();
        if it < np {
            for b in &i.points[it].bins {
                add(&b.name, b.hits);
            }
        } else if let Some(x) = i.crosses.get(it - np) {
            for b in &x.user {
                add(&b.name, b.hits);
            }
            for (t, h) in &x.auto {
                add(&format!("\u{0}{}", t), *h);
            }
        }
    }
    out
}

fn item_topts(i: &Inst, it: usize) -> Option<&Opts> {
    let np = i.points.len();
    if it < np {
        Some(&i.points[it].topts)
    } else {
        i.crosses.get(it - np).map(|x| &x.topts)
    }
}

fn item_opts(i: &Inst, it: usize) -> Option<&Opts> {
    let np = i.points.len();
    if it < np {
        Some(&i.points[it].opts)
    } else {
        i.crosses.get(it - np).map(|x| &x.opts)
    }
}

impl Cover {
    fn group_insts(&self, d: &Design, g: usize) -> Vec<&Inst> {
        self.insts.iter().filter(|i| d.cover.types[i.ty].group == g).collect()
    }

    /// type coverage of item `it` of group `g`
    fn type_item_cov(&self, d: &Design, g: usize, it: usize) -> Option<f64> {
        let insts = self.group_insts(d, g);
        let first = insts.first()?;
        if first.opts.merge {
            let al = item_opts(first, it)?.at_least;
            let bins = merged_bins(&insts, it);
            pct(bins.iter().filter(|b| covered(b.1, al)).count(), bins.len())
        } else {
            let l: Vec<f64> = insts.iter().filter_map(|i| items(i).get(it).and_then(|(_, (c, t))| pct(*c, *t))).collect();
            if l.is_empty() {
                None
            } else {
                Some(l.iter().sum::<f64>() / l.len() as f64)
            }
        }
    }

    fn type_cov(&self, d: &Design, g: usize) -> f64 {
        let insts = self.group_insts(d, g);
        let first = match insts.first() {
            Some(f) => f,
            None => return 0.0,
        };
        let n = first.points.len() + first.crosses.len();
        // items weighted by type_option.weight (§19.7.1)
        let typed = (0..n).any(|it| item_topts(first, it).map_or(false, |o| o.weight != 1));
        if first.opts.merge || typed {
            wavg((0..n).map(|it| (item_topts(first, it).map(|o| o.weight).unwrap_or(1), self.type_item_cov(d, g, it))))
        } else {
            let all_zero = insts.iter().all(|i| i.opts.weight <= 0);
            wavg(insts.iter().map(|i| (if all_zero { 1 } else { i.opts.weight }, Some(inst_cov(i)))))
        }
    }

    fn total_cov(&self, d: &Design) -> f64 {
        let gs: Vec<usize> = (0..d.cover.groups.len()).filter(|g| !self.group_insts(d, *g).is_empty()).collect();
        // covergroup types weighted by type_option.weight
        wavg(gs.iter().map(|g| (self.group_insts(d, *g)[0].topts.weight, Some(self.type_cov(d, *g)))))
    }

    fn inst(&self, h: u64, what: &str) -> R<usize> {
        if h == 0 || h as usize > self.insts.len() {
            return Err(format!("{} on a null covergroup handle", what));
        }
        Ok(h as usize - 1)
    }
}

// ------------------------------------------------------------------ kernel interface

fn with_cover<T>(k: &mut Kernel, f: impl FnOnce(&mut Kernel, &mut Cover) -> R<T>) -> R<T> {
    let mut c = k.cover.take().ok_or("no covergroups in the design")?;
    let r = f(k, &mut c);
    k.cover = Some(c);
    r
}

fn real(f: f64) -> V {
    V::N(f.to_bits(), 0)
}

/// event object `ev` was triggered: sample the embedded covergroups whose
/// sampling event is an event property of their object that refers to it
pub fn event_fired(k: &mut Kernel, ev: u64) -> Result<(), String> {
    if k.cover.is_none() {
        return Ok(());
    }
    let d = k.d.clone();
    with_cover(k, |k, c| {
        for ii in 0..c.insts.len() {
            let ty = &d.cover.types[c.insts[ii].ty];
            let (Some(idx), true) = (ty.ev_prop, ty.owner) else {
                continue;
            };
            let Some(obj) = c.insts[ii].args.first().map(|x| x.lo()) else {
                continue;
            };
            let hit = match k.heap.get(obj) {
                Some(crate::heap::Obj::Class(_, f, _)) => f.get(idx as usize).map(|x| x.lo()) == Some(ev),
                _ => false,
            };
            if hit {
                sample(k, c, ii, &[])?;
            }
        }
        Ok(())
    })
}

/// is instance `ii` one of those an object-dependent sampling event
/// process watches: kind 0 = of covergroup type `id`, 1 = created by `new`
/// call site `id`
fn obj_ev_inst(c: &Cover, kind: i64, id: usize, ii: usize) -> bool {
    if kind == 0 {
        c.insts[ii].ty == id
    } else {
        c.insts[ii].site == id
    }
}

/// evaluate the object-dependent sampling event of the watched instances
/// whose object is alive, with `this` and the constructor arguments bound;
/// an instance whose event occurred since the last check is marked for
/// sampling. Returns whether an instance was marked.
fn obj_ev_check(k: &mut Kernel, c: &mut Cover, d: &Design, kind: i64, id: usize) -> R<bool> {
    let mut any = false;
    for ii in 0..c.insts.len() {
        if !obj_ev_inst(c, kind, id, ii) {
            continue;
        }
        let ty = c.insts[ii].ty;
        let terms = &d.cover.types[ty].obj_ev;
        let args = c.insts[ii].args.clone();
        match args.first() {
            Some(h) if k.heap.get(h.lo()).is_some() => {}
            _ => continue,
        }
        bind_args(k, d, ty, &args, Some(&d.cover.sites[c.insts[ii].site].refs))?;
        let mut fire = false;
        let mut now = Vec::with_capacity(terms.len());
        for (i, t) in terms.iter().enumerate() {
            let p = c.insts[ii].ev_prev.get(i).cloned();
            let x = match ev(k, &t.e) {
                Ok(x) => x,
                // e.g. a null handle in the event expression
                Err(_) => p.clone().unwrap_or_else(|| V::xall(t.e.w.max(1))),
            };
            let p = p.unwrap_or_else(|| x.clone());
            let hit = match t.edge {
                Edge::Any => !val::ceq(t.e.w.max(1), &p, &x),
                Edge::Pos => crate::sim::is_posedge(p.bit(0), x.bit(0)),
                Edge::Neg => crate::sim::is_negedge(p.bit(0), x.bit(0)),
            };
            fire |= hit && ev_true(k, &t.iff)?;
            now.push(x);
        }
        c.insts[ii].ev_prev = now;
        if fire && c.insts[ii].on && !c.insts[ii].ev_hit {
            c.insts[ii].ev_hit = true;
            any = true;
        }
    }
    Ok(any)
}

/// `$__cg_tick(type)`, `$__cg_opt(handle, item, option, value)`
pub fn systask(k: &mut Kernel, name: &str, args: &[SysArg]) -> Result<Flow, String> {
    let es: Vec<&Expr> = args.iter().filter_map(|a| if let SysArg::E(e) = a { Some(e) } else { None }).collect();
    match name {
        "$__cg_tick" => {
            let ty = ev_i64(k, es[0])? as usize;
            with_cover(k, |k, c| {
                for ii in 0..c.insts.len() {
                    if c.insts[ii].ty == ty {
                        sample(k, c, ii, &[])?;
                    }
                }
                Ok(())
            })?;
        }
        "$__cg_tick_obj" => {
            // an object-dependent sampling event occurred (see $__cg_obj_ev):
            // sample the instances it occurred for
            let (kind, id) = (ev_i64(k, es[0])?, ev_i64(k, es[1])? as usize);
            with_cover(k, |k, c| {
                for ii in 0..c.insts.len() {
                    if !obj_ev_inst(c, kind, id, ii) || !c.insts[ii].ev_hit {
                        continue;
                    }
                    c.insts[ii].ev_hit = false;
                    sample(k, c, ii, &[])?;
                }
                Ok(())
            })?;
        }
        "$__cg_tick_site" => {
            // the instances created by one `new` call, with an optional guard
            let site = ev_i64(k, es[0])? as usize;
            let guard = es.get(1).map(|e| (*e).clone());
            let d = k.d.clone();
            with_cover(k, |k, c| {
                for ii in 0..c.insts.len() {
                    if c.insts[ii].site != site {
                        continue;
                    }
                    if let Some(g) = &guard {
                        let args = c.insts[ii].args.clone();
                        bind_args(k, &d, c.insts[ii].ty, &args, Some(&d.cover.sites[site].refs))?;
                        if !c.insts[ii].on || !ev_true(k, &Some(g.clone()))? {
                            continue;
                        }
                    }
                    sample(k, c, ii, &[])?;
                }
                Ok(())
            })?;
        }
        "$__cg_opt" => {
            let h = ev(k, es[0])?.lo();
            let item = ev_i64(k, es[1])?;
            let o = Opt::from_code(ev_i64(k, es[2])?);
            let v = ev(k, es[3])?;
            let w = es[3].w;
            let is_type = match es.get(4) {
                Some(e) => ev_i64(k, e)? != 0,
                None => false,
            };
            if is_type {
                let d = k.d.clone();
                return with_cover(k, |_, c| {
                    let ii = c.inst(h, "option assignment")?;
                    let g = d.cover.types[c.insts[ii].ty].group;
                    for inst in c.insts.iter_mut().filter(|i| d.cover.types[i.ty].group == g) {
                        let t = if item < 0 {
                            if o == Opt::MergeInstances {
                                inst.opts.set(o, &v, w, &mut None);
                            }
                            &mut inst.topts
                        } else if item & CROSS_BIT != 0 {
                            match inst.crosses.get_mut((item & !CROSS_BIT) as usize) {
                                Some(x) => &mut x.topts,
                                None => continue,
                            }
                        } else {
                            match inst.points.get_mut(item as usize) {
                                Some(p) => &mut p.topts,
                                None => continue,
                            }
                        };
                        t.set(o, &v, w, &mut None);
                    }
                    Ok(Flow::Normal)
                });
            }
            with_cover(k, |_, c| {
                let ii = c.inst(h, "option assignment")?;
                let inst = &mut c.insts[ii];
                let mut nm = None;
                if item < 0 {
                    inst.opts.set(o, &v, w, &mut nm);
                    if let Some(n) = nm {
                        inst.name = n;
                    }
                    // the covergroup's at_least is the default of its items
                    if o == Opt::AtLeast {
                        let al = inst.opts.at_least;
                        inst.points.iter_mut().for_each(|p| p.opts.at_least = al);
                        inst.crosses.iter_mut().for_each(|x| x.opts.at_least = al);
                    }
                } else if item & CROSS_BIT != 0 {
                    if let Some(x) = inst.crosses.get_mut((item & !CROSS_BIT) as usize) {
                        x.opts.set(o, &v, w, &mut nm);
                    }
                } else if let Some(p) = inst.points.get_mut(item as usize) {
                    p.opts.set(o, &v, w, &mut nm);
                }
                Ok(())
            })?;
        }
        _ => return Err(format!("unsupported system task {}", name)),
    }
    Ok(Flow::Normal)
}

pub fn sysfunc(k: &mut Kernel, name: &str, args: &[Expr], _w: u32) -> Result<V, String> {
    match name {
        "$__cg_new" => {
            let site = ev_i64(k, &args[0])? as usize;
            let d = k.d.clone();
            let nidx = d.cover.sites[site].nidx;
            let mut vals = Vec::new();
            for a in &args[1..args.len() - nidx] {
                vals.push(ev(k, a)?);
            }
            let mut idx = Vec::new();
            for a in &args[args.len() - nidx..] {
                idx.push(ev_i64(k, a)?);
            }
            // inputs are stored per formal (refs get a placeholder)
            let tid = site_type(k, &d, site, vals.first().map_or(0, |v| v.lo()));
            let ty = &d.cover.types[tid];
            let mut it = vals.into_iter();
            let full: Vec<V> = ty.formals.iter().map(|(r, v)| if *r { V::zero(d.vars[*v as usize].w) } else { it.next().unwrap_or(V::zero(1)) }).collect();
            let h = with_cover(k, |k, c| {
                let h = create(k, c, site, tid, full, idx)?;
                // an object-dependent sampling event: its values at creation
                let ii = c.insts.len() - 1;
                if !ty.obj_ev.is_empty() {
                    let args = c.insts[ii].args.clone();
                    bind_args(k, &d, c.insts[ii].ty, &args, Some(&d.cover.sites[site].refs))?;
                    let mut now = Vec::with_capacity(ty.obj_ev.len());
                    for t in &ty.obj_ev {
                        now.push(ev(k, &t.e).unwrap_or_else(|_| V::xall(t.e.w.max(1))));
                    }
                    c.insts[ii].ev_prev = now;
                }
                Ok(h)
            })?;
            Ok(V::from_u64(64, h))
        }
        "$__cg_obj_ev" => {
            // the wait of the checker of an object-dependent sampling event
            // (see elab_cover::cg_obj_procs): evaluated after every change of
            // a variable the event reads, so an edge that reverts in the same
            // time step still counts; never true (the checker keeps waiting)
            let (kind, id, hits) = (ev_i64(k, &args[0])?, ev_i64(k, &args[1])? as usize, ev_i64(k, &args[2])? as VarId);
            if k.cover.is_none() {
                return Ok(V::zero(1));
            }
            let d = k.d.clone();
            if with_cover(k, |k, c| obj_ev_check(k, c, &d, kind, id))? {
                // wake the sampler
                let n = k.get(hits, 0);
                k.put(hits, 0, val::add(32, &n, &V::from_u64(32, 1)));
            }
            Ok(V::zero(1))
        }
        "$__cg_sample" => {
            let h = ev(k, &args[0])?.lo();
            let mut vals = Vec::new();
            for a in &args[1..] {
                vals.push(ev(k, a)?);
            }
            with_cover(k, |k, c| {
                let ii = c.inst(h, "sample()")?;
                sample(k, c, ii, &vals)
            })?;
            Ok(V::zero(1))
        }
        "$__cg_cov" => {
            // handle, 0 = type / 1 = instance, item (-1: whole covergroup)
            let h = ev(k, &args[0])?.lo();
            let inst_only = ev_i64(k, &args[1])? != 0;
            let item = ev_i64(k, &args[2])?;
            let d = k.d.clone();
            let mut cnt = (0, 0);
            let f = with_cover(k, |_, c| {
                let ii = c.inst(h, "get_coverage()")?;
                if args.len() == 5 {
                    let it = if item < 0 {
                        None
                    } else if item & CROSS_BIT != 0 {
                        Some(c.insts[ii].points.len() + (item & !CROSS_BIT) as usize)
                    } else {
                        Some(item as usize)
                    };
                    cnt = db::counts(&d, c, ii, inst_only, it);
                }
                let i = &c.insts[ii];
                let g = d.cover.types[i.ty].group;
                let it = if item < 0 {
                    None
                } else if item & CROSS_BIT != 0 {
                    Some(i.points.len() + (item & !CROSS_BIT) as usize)
                } else {
                    Some(item as usize)
                };
                Ok(match (inst_only, it) {
                    (true, None) => inst_cov(i),
                    (true, Some(it)) => items(i).get(it).and_then(|(_, (c, t))| pct(*c, *t)).unwrap_or(0.0),
                    (false, None) => c.type_cov(&d, g),
                    (false, Some(it)) => c.type_item_cov(&d, g, it).unwrap_or(0.0),
                })
            })?;
            // get_coverage(ref covered, ref total)
            for (e, n) in args.iter().skip(3).zip([cnt.0, cnt.1]) {
                let lv = match &e.k {
                    EK::Var(v) => LV::Var(*v),
                    EK::Elem(v, i) => LV::Elem(*v, i.clone()),
                    _ => continue,
                };
                let mut ev = Ev::new(k);
                ev.assign_val(&lv, V::from_u64(32, n as u64), 32)?;
            }
            Ok(real(f))
        }
        "$__cg_db" => db::sysfunc(k, args),
        n if n.starts_with("$__cg_cc_") => crate::codecov::sysfunc(k, n, args),
        "$__cg_tcov" => {
            let ty = ev_i64(k, &args[0])? as usize;
            let d = k.d.clone();
            let f = with_cover(k, |_, c| Ok(c.type_cov(&d, d.cover.types[ty].group)))?;
            Ok(real(f))
        }
        "$__cg_total" => {
            let d = k.d.clone();
            let f = match &k.cover {
                Some(c) => c.total_cov(&d),
                None => 0.0,
            };
            Ok(real(f))
        }
        "$__cg_ctl" => {
            // handle, item, 0 = start / 1 = stop
            let h = ev(k, &args[0])?.lo();
            let item = ev_i64(k, &args[1])?;
            let on = ev_i64(k, &args[2])? == 0;
            with_cover(k, |_, c| {
                let ii = c.inst(h, if on { "start()" } else { "stop()" })?;
                let i = &mut c.insts[ii];
                if item < 0 {
                    i.on = on;
                } else if item & CROSS_BIT != 0 {
                    if let Some(x) = i.crosses.get_mut((item & !CROSS_BIT) as usize) {
                        x.on = on;
                    }
                } else if let Some(p) = i.points.get_mut(item as usize) {
                    p.on = on;
                }
                Ok(())
            })?;
            Ok(V::zero(1))
        }
        "$__cg_name" => {
            let h = ev(k, &args[0])?.lo();
            let s = val::to_str(args[1].w, &ev(k, &args[1])?);
            with_cover(k, |_, c| {
                let ii = c.inst(h, "set_inst_name()")?;
                c.insts[ii].name = s;
                Ok(())
            })?;
            Ok(V::zero(1))
        }
        "$__cg_control" => {
            // $coverage_control(control, type, scope arguments): SV_COV_START 0,
            // STOP 1, RESET 2, CHECK 3; FSM state (21), statement (22) and
            // toggle (23) coverage: see codecov.rs; any other type: the
            // functional coverage of covergroups (as $coverage_get, see
            // cover_db.rs), in the whole design
            let ctl = ev_i64(k, &args[0])?;
            let ty = ev_i64(k, &args[1])?;
            if !(0..=3).contains(&ctl) {
                return Ok(V::from_i64(32, -1));
            }
            if crate::codecov::is_code_type(ty) {
                return Ok(V::from_i64(32, crate::codecov::control(k, ctl, ty, &args[2..])?));
            }
            let r = match &mut k.cover {
                None => 0,
                Some(c) => {
                    for i in c.insts.iter_mut() {
                        match ctl {
                            0 => i.on = true,
                            1 => i.on = false,
                            2 => {
                                for p in i.points.iter_mut() {
                                    if let Some(dv) = &mut p.dvals {
                                        dv.clear();
                                    }
                                    for b in p.bins.iter_mut().chain(p.ignore.iter_mut()).chain(p.illegal.iter_mut()).chain(p.dflt.iter_mut()).chain(p.dseq.iter_mut()) {
                                        b.hits = 0;
                                        if let M::Trans(_, s) = &mut b.m {
                                            s.clear();
                                        }
                                    }
                                }
                                for x in i.crosses.iter_mut() {
                                    x.auto.iter_mut().for_each(|a| a.1 = 0);
                                    x.user.iter_mut().chain(x.ignore.iter_mut()).chain(x.illegal.iter_mut()).for_each(|b| b.hits = 0);
                                }
                            }
                            _ => {}
                        }
                    }
                    1
                }
            };
            Ok(V::from_i64(32, r))
        }
        _ => Err(format!("unsupported system function {}", name)),
    }
}

// ------------------------------------------------------------------ report

fn cross_bin_name(x: &CrossDef, ty: &CgType, inst: &Inst, t: usize) -> String {
    let mut tuple = Vec::new();
    let xi = &inst.crosses[ty.crosses.iter().position(|c| std::ptr::eq(c, x)).unwrap()];
    decode(t, &xi.dims, &mut tuple);
    let names: Vec<&str> = x.items.iter().zip(&tuple).map(|(&p, &b)| inst.points[p].bins[b].name.as_str()).collect();
    format!("<{}>", names.join(","))
}

fn mark(hits: u64, al: i64) -> &'static str {
    if covered(hits, al) {
        ""
    } else {
        "  (uncovered)"
    }
}

/// all bins of item `it` of an instance: (kind, name, hits), cross bins named by tuple
fn item_bins(ty: &CgType, i: &Inst, it: usize) -> Vec<(&'static str, String, u64)> {
    let mut out = Vec::new();
    let np = i.points.len();
    if it < np {
        let p = &i.points[it];
        out.extend(p.bins.iter().map(|b| ("bin", b.name.clone(), b.hits)));
        match (&p.dflt, &p.dvals) {
            (Some(b), Some(dv)) => {
                let cp = &ty.points[it];
                out.extend(dv.iter().map(|(v, h)| ("default", format!("{}[{}]", b.name, fmt_val(*v, &cp.enm, cp.w)), *h)));
            }
            _ => out.extend(p.dflt.iter().map(|b| ("default", b.name.clone(), b.hits))),
        }
        out.extend(p.dseq.iter().map(|b| ("default", b.name.clone(), b.hits)));
        out.extend(p.ignore.iter().map(|b| ("ignore_bins", b.name.clone(), b.hits)));
        out.extend(p.illegal.iter().map(|b| ("illegal_bins", b.name.clone(), b.hits)));
    } else {
        let x = &ty.crosses[it - np];
        let xi = &i.crosses[it - np];
        out.extend(xi.user.iter().map(|b| ("bin", b.name.clone(), b.hits)));
        out.extend(xi.auto.iter().map(|(t, h)| ("bin", cross_bin_name(x, ty, i, *t), *h)));
        out.extend(xi.ignore.iter().map(|b| ("ignore_bins", b.name.clone(), b.hits)));
        out.extend(xi.illegal.iter().map(|b| ("illegal_bins", b.name.clone(), b.hits)));
    }
    out
}

/// ` [goal G%: met|not met]` for a goal other than the default 100
fn goal_note(goal: i64, p: Option<f64>) -> String {
    if goal == 100 {
        return String::new();
    }
    let met = p.map_or(false, |p| p + 1e-9 >= goal as f64);
    format!(" [goal {}%: {}]", goal, if met { "met" } else { "not met" })
}

fn fmt_pct(p: Option<f64>) -> String {
    match p {
        Some(p) => format!("{:.2}%", p),
        None => "n/a".into(),
    }
}

fn report_bins(out: &mut String, bins: &[(&'static str, String, u64)], al: i64, ind: &str) {
    let width = bins.iter().map(|b| b.0.len() + b.1.len()).max().unwrap_or(0);
    for (kind, name, h) in bins {
        let pad = width - kind.len() - name.len();
        let m = if *kind == "bin" { mark(*h, al) } else { "" };
        let _ = writeln!(out, "{}{} {}{} {:>6}{}", ind, kind, name, " ".repeat(pad), h, m);
    }
}

/// The end-of-simulation coverage report (`--coverage`): per covergroup type
/// the coverage of every coverpoint and cross with the hit counts of their
/// bins summed over all instances, then the instances with
/// `option.per_instance` set.
pub fn report(k: &Kernel) -> String {
    let d = &k.d;
    let mut out = String::new();
    let _ = writeln!(out, "=== functional coverage report ===");
    let c = match &k.cover {
        Some(c) => c,
        None => {
            let _ = writeln!(out, "no covergroups");
            return out;
        }
    };
    for (g, gname) in d.cover.groups.iter().enumerate() {
        let insts = c.group_insts(d, g);
        let first = match insts.first() {
            Some(f) => f,
            None => {
                let _ = writeln!(out, "covergroup {}: no instances", gname);
                continue;
            }
        };
        let ty = &d.cover.types[first.ty];
        let names: Vec<&str> = insts.iter().map(|i| i.name.as_str()).collect();
        let tc = Some(c.type_cov(d, g));
        let _ = writeln!(out, "covergroup {}: {}{} (instance{}: {}{})", gname, fmt_pct(tc), goal_note(first.topts.goal, tc), if insts.len() == 1 { "" } else { "s" }, names.join(" "), if first.opts.merge { "; merged" } else { "" });
        if insts.len() == 1 && !first.opts.comment.is_empty() {
            let _ = writeln!(out, "  comment: {}", first.opts.comment);
        }
        let np = ty.points.len();
        for it in 0..np + ty.crosses.len() {
            let (kind, name) = if it < np { ("coverpoint", &ty.points[it].name) } else { ("cross", &ty.crosses[it - np].name) };
            let al = item_opts(first, it).map(|o| o.at_least).unwrap_or(1);
            // bins summed over the instances, by name
            let mut bins: Vec<(&'static str, String, u64)> = Vec::new();
            for i in &insts {
                for (kd, n, h) in item_bins(&d.cover.types[i.ty], i, it) {
                    match bins.iter_mut().find(|b| b.0 == kd && b.1 == n) {
                        Some(b) => b.2 += h,
                        None => bins.push((kd, n, h)),
                    }
                }
            }
            let nb = bins.iter().filter(|b| b.0 == "bin").count();
            let cov = bins.iter().filter(|b| b.0 == "bin" && covered(b.2, al)).count();
            let summed = if insts.len() > 1 && !first.opts.merge { "hits summed over instances: " } else { "" };
            let ic = c.type_item_cov(d, g, it);
            let _ = writeln!(out, "  {} {}: {}{} ({}{}/{} bins covered)", kind, name, fmt_pct(ic), goal_note(item_topts(first, it).map_or(100, |o| o.goal), ic), summed, cov, nb);
            report_bins(&mut out, &bins, al, "    ");
            let unc: Vec<&str> = bins.iter().filter(|b| b.0 == "bin" && !covered(b.2, al)).map(|b| b.1.as_str()).collect();
            if !unc.is_empty() {
                let _ = writeln!(out, "    uncovered bins: {}", unc.join(" "));
            }
        }
        for i in &insts {
            if !i.opts.per_instance {
                continue;
            }
            let ity = &d.cover.types[i.ty];
            let ic = Some(inst_cov(i));
            let _ = writeln!(out, "  instance {}: {}{}", i.name, fmt_pct(ic), goal_note(i.opts.goal, ic));
            if !i.opts.comment.is_empty() {
                let _ = writeln!(out, "    comment: {}", i.opts.comment);
            }
            for it in 0..i.points.len() + i.crosses.len() {
                let (kind, name) = if it < np { ("coverpoint", &ity.points[it].name) } else { ("cross", &ity.crosses[it - np].name) };
                let (cv, tot) = items(i)[it].1;
                let al = item_opts(i, it).map(|o| o.at_least).unwrap_or(1);
                let _ = writeln!(out, "    {} {}: {}{} ({}/{} bins covered)", kind, name, fmt_pct(pct(cv, tot)), goal_note(item_opts(i, it).map_or(100, |o| o.goal), pct(cv, tot)), cv, tot);
                report_bins(&mut out, &item_bins(ity, i, it), al, "      ");
            }
        }
    }
    let _ = writeln!(out, "total coverage: {}", fmt_pct(Some(c.total_cov(d))));
    out
}
