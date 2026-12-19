//! Concurrent assertions (IEEE 1800-2017 §16): elaborated form and runtime.
//!
//! # Design
//!
//! *Sampling.* Assertions see the values variables had at the beginning of
//! the time slot (the Preponed region). Values cannot change between the end
//! of a slot and the start of the next one, so the kernel copies the
//! variables read by assertions and sampled-value functions into a snapshot
//! at the end of each slot (and once at time 0, before anything runs).
//!
//! *Clocks.* Each distinct clocking event becomes a tiny process
//! (`always @(posedge clk) $__sva_tick(id)`), so the kernel's ordinary
//! event machinery (and the JIT) detect clock edges. A tick only marks the
//! clock; the assertions are evaluated later in the same slot, in the
//! Observed region (when the active, inactive and NBA regions are empty),
//! using the sampled values. Pass/fail action blocks then run (Reactive).
//!
//! *Evaluation.* Sequences and properties are evaluated by derivatives:
//! a hash-consed term describes what remains to be matched/proved, and each
//! clock tick rewrites ("steps") the term with the sampled values of that
//! tick. A sequence step yields the residual sequence (an `Or` of all live
//! threads) and whether a match ends at this tick; a property step yields
//! true, false or a pending residual property. Every tick starts one new
//! attempt; attempts whose residual terms are identical are merged (only
//! their start times are kept apart), so the work per tick is bounded by the
//! number of distinct states, not the number of attempts. Steps are memoized
//! per tick.
//!
//! Empty matches are removed during elaboration (`seq ##1 b[*0:1] ##1 c`
//! becomes `(seq ##1 b ##1 c) or (seq ##1 c)` following §16.9.2.1), so
//! runtime sequences always consume at least one tick.

use crate::ast::Loc;
use crate::eval::{Env, Ev, Flow, Target};
use crate::ir::*;
use crate::sim::Kernel;
use crate::value::{self as val, V};
use std::collections::{HashMap, VecDeque};
use std::hash::{BuildHasherDefault, Hasher};

/// small fast hasher for the hash-consing tables (keys are small integers)
#[derive(Default)]
struct Fx(u64);

impl Hasher for Fx {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(*b as u64);
        }
    }
    fn write_u8(&mut self, n: u8) {
        self.write_u64(n as u64)
    }
    fn write_u32(&mut self, n: u32) {
        self.write_u64(n as u64)
    }
    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64)
    }
    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<Fx>>;
use std::io::Write;
use std::rc::Rc;

/// unbounded range end ($)
pub const INF: u32 = u32::MAX;

fn dec(n: u32) -> u32 {
    if n == INF {
        INF
    } else {
        n - 1
    }
}

// ------------------------------------------------------------------ elaborated form

/// sequence (never matches empty)
#[derive(Debug, Clone)]
pub enum SeqE {
    True,
    /// boolean leaf (index into AssertDef::leaves)
    Bool(u32),
    /// a ##[lo:hi] b
    Then(Box<SeqE>, u32, u32, Box<SeqE>),
    /// ##[lo:hi] b: b starts lo..hi ticks after the attempt starts
    Delay(u32, u32, Box<SeqE>),
    Or(Vec<SeqE>),
    And(Box<SeqE>, Box<SeqE>),
    Inter(Box<SeqE>, Box<SeqE>),
    First(Box<SeqE>),
    /// leaf throughout seq
    Thru(u32, Box<SeqE>),
    /// consecutive repetition [*lo:hi], lo >= 1
    Rep(Box<SeqE>, u32, u32),
}

#[derive(Debug, Clone)]
pub enum PropE {
    /// sequence property, strong?
    Seq(SeqE, bool),
    Not(Box<PropE>),
    And(Box<PropE>, Box<PropE>),
    Or(Box<PropE>, Box<PropE>),
    /// antecedent |-> (true) or |=> (false) consequent
    Imp(SeqE, Box<PropE>, bool),
    If(u32, Box<PropE>, Option<Box<PropE>>),
    /// p until q: strong, with
    Until(Box<PropE>, Box<PropE>, bool, bool),
    Always(u32, u32, Box<PropE>, bool),
    Eventually(u32, u32, Box<PropE>, bool),
    Next(u32, Box<PropE>, bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AKind {
    Assert,
    Assume,
    Cover,
    /// a named sequence whose `.triggered` is used: tracks all its matches
    Track,
}

#[derive(Debug, Clone)]
pub struct AssertDef {
    pub kind: AKind,
    /// full hierarchical name
    pub name: String,
    pub loc: Loc,
    #[allow(dead_code)]
    pub scope: Rc<str>,
    pub clock: u32,
    /// disable iff condition (current, not sampled, values)
    pub disable: Option<Expr>,
    pub prop: PropE,
    pub leaves: Vec<Expr>,
    pub pass: Option<Stmt>,
    pub fail: Option<Stmt>,
    /// in procedural code: attempts start only when the statement was executed
    pub procedural: bool,
    /// `expect`: set to 1 when the attempt completes (the waiting process
    /// resumes); a tracked sequence: incremented at each match (`@seq`)
    pub done: Option<VarId>,
}

/// history of a sampled expression at the ticks of a clock ($past, $rose ...)
#[derive(Debug, Clone)]
pub struct SamplerDef {
    pub clock: u32,
    pub e: Expr,
    pub depth: u32,
    pub gate: Option<Expr>,
}

/// an immediate assertion, for the assertion control tasks (IEEE 1800-2017
/// 20.12)
#[derive(Debug, Clone)]
pub struct ImmDef {
    /// full hierarchical name
    pub name: String,
    /// assertion_type bit: 2 simple, 4 observed deferred, 8 final deferred
    pub atype: u64,
    /// directive_type bit: 1 assert, 2 cover, 4 assume
    pub dtype: u64,
    /// control bits read by the assertion statement (IMM_ON, IMM_PASS,
    /// IMM_FAIL) and the lock (IMM_LOCK)
    pub ctl: VarId,
}

pub const IMM_ON: u32 = 0;
pub const IMM_PASS: u32 = 1;
pub const IMM_FAIL: u32 = 2;
pub const IMM_LOCK: u32 = 3;
/// width of the control variable of an immediate assertion
pub const IMM_CTL_W: u32 = 4;

#[derive(Debug, Default)]
pub struct SvaDesign {
    pub asserts: Vec<AssertDef>,
    pub imm: Vec<ImmDef>,
    /// clock descriptions (for messages)
    pub clocks: Vec<String>,
    pub samplers: Vec<SamplerDef>,
    /// expressions evaluated with sampled values outside assertions ($sampled)
    pub extra_sampled: Vec<Expr>,
}

impl SvaDesign {
    pub fn is_empty(&self) -> bool {
        self.asserts.is_empty() && self.samplers.is_empty() && self.extra_sampled.is_empty()
    }
}

// ------------------------------------------------------------------ hash-consed terms

const DEAD: u32 = u32::MAX;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum S {
    True,
    Bool(u32),
    Then(u32, u32, u32, u32),
    Delay(u32, u32, u32),
    Or(Vec<u32>),
    And(u32, u32),
    Inter(u32, u32),
    First(u32),
    Thru(u32, u32),
    Rep(u32, u32, u32),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum P {
    Seq(u32, bool),
    Not(u32),
    And(u32, u32),
    Or(u32, u32),
    /// antecedent residual, consequent, overlapping, antecedent matched already
    Imp(u32, u32, bool, bool),
    If(u32, u32, Option<u32>),
    Until(u32, u32, bool, bool),
    Always(u32, u32, u32, bool),
    Eventually(u32, u32, u32, bool),
    Next(u32, u32, bool),
}

/// result of a property step: true (nonvacuous?), false, pending residual
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PR {
    T(bool),
    F,
    Pend(u32),
}

#[derive(Default)]
struct Arena {
    s: Vec<S>,
    s_ix: FxMap<S, u32>,
    p: Vec<P>,
    p_ix: FxMap<P, u32>,
    /// per-tick memo of steps, valid when the stamp equals `stamp`
    s_memo: Vec<(u32, u32, bool)>,
    p_memo: Vec<(u32, PR)>,
    /// leaf values of the current tick (stamp, value)
    leaf: Vec<(u32, bool)>,
    stamp: u32,
}

/// leaf evaluator
type LeafFn<'a> = dyn FnMut(u32) -> bool + 'a;

impl Arena {
    fn ms(&mut self, s: S) -> u32 {
        // normalizations
        let s = match s {
            S::Delay(0, 0, b) => return b,
            S::Or(mut v) => {
                let mut flat = Vec::with_capacity(v.len());
                for x in v.drain(..) {
                    if x == DEAD {
                        continue;
                    }
                    match &self.s[x as usize] {
                        S::Or(inner) => flat.extend(inner.iter().copied()),
                        _ => flat.push(x),
                    }
                }
                flat.sort_unstable();
                flat.dedup();
                match flat.len() {
                    0 => return DEAD,
                    1 => return flat[0],
                    _ => S::Or(flat),
                }
            }
            S::And(a, b) if a > b => S::And(b, a),
            S::Inter(a, b) if a > b => S::Inter(b, a),
            s => s,
        };
        if let Some(&id) = self.s_ix.get(&s) {
            return id;
        }
        let id = self.s.len() as u32;
        self.s.push(s.clone());
        self.s_ix.insert(s, id);
        id
    }

    /// a | b without allocating in the common cases
    fn or2(&mut self, a: u32, b: u32) -> u32 {
        if a == DEAD || a == b {
            b
        } else if b == DEAD {
            a
        } else {
            self.ms(S::Or(vec![a, b]))
        }
    }

    fn mp(&mut self, p: P) -> u32 {
        let p = match p {
            P::And(a, b) if a > b => P::And(b, a),
            P::Or(a, b) if a > b => P::Or(b, a),
            p => p,
        };
        if let Some(&id) = self.p_ix.get(&p) {
            return id;
        }
        let id = self.p.len() as u32;
        self.p.push(p.clone());
        self.p_ix.insert(p, id);
        id
    }

    fn build_s(&mut self, e: &SeqE) -> u32 {
        let s = match e {
            SeqE::True => S::True,
            SeqE::Bool(l) => S::Bool(*l),
            SeqE::Then(a, lo, hi, b) => {
                let (a, b) = (self.build_s(a), self.build_s(b));
                S::Then(a, *lo, *hi, b)
            }
            SeqE::Delay(lo, hi, b) => {
                let b = self.build_s(b);
                if *lo == 0 && *hi == 0 {
                    return b;
                }
                S::Delay(*lo, *hi, b)
            }
            SeqE::Or(l) => {
                let v = l.iter().map(|x| self.build_s(x)).collect();
                S::Or(v)
            }
            SeqE::And(a, b) => {
                let (a, b) = (self.build_s(a), self.build_s(b));
                S::And(a, b)
            }
            SeqE::Inter(a, b) => {
                let (a, b) = (self.build_s(a), self.build_s(b));
                S::Inter(a, b)
            }
            SeqE::First(a) => S::First(self.build_s(a)),
            SeqE::Thru(l, a) => S::Thru(*l, self.build_s(a)),
            SeqE::Rep(a, lo, hi) => S::Rep(self.build_s(a), *lo, *hi),
        };
        self.ms(s)
    }

    fn build_p(&mut self, e: &PropE) -> u32 {
        let p = match e {
            PropE::Seq(s, strong) => P::Seq(self.build_s(s), *strong),
            PropE::Not(a) => P::Not(self.build_p(a)),
            PropE::And(a, b) => {
                let (a, b) = (self.build_p(a), self.build_p(b));
                P::And(a, b)
            }
            PropE::Or(a, b) => {
                let (a, b) = (self.build_p(a), self.build_p(b));
                P::Or(a, b)
            }
            PropE::Imp(s, p, ov) => {
                let s = self.build_s(s);
                P::Imp(s, self.build_p(p), *ov, false)
            }
            PropE::If(l, a, b) => {
                let a = self.build_p(a);
                let b = b.as_ref().map(|b| self.build_p(b));
                P::If(*l, a, b)
            }
            PropE::Until(a, b, s, w) => {
                let (a, b) = (self.build_p(a), self.build_p(b));
                P::Until(a, b, *s, *w)
            }
            PropE::Always(lo, hi, a, s) => P::Always(*lo, *hi, self.build_p(a), *s),
            PropE::Eventually(lo, hi, a, s) => P::Eventually(*lo, *hi, self.build_p(a), *s),
            PropE::Next(n, a, s) => P::Next(*n, self.build_p(a), *s),
        };
        self.mp(p)
    }

    fn new_tick(&mut self, nleaves: usize) {
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            // wrapped: invalidate everything
            self.s_memo.iter_mut().for_each(|m| m.0 = 0);
            self.p_memo.iter_mut().for_each(|m| m.0 = 0);
            self.leaf.iter_mut().for_each(|m| m.0 = 0);
            self.stamp = 1;
        }
        if self.leaf.len() < nleaves {
            self.leaf.resize(nleaves, (0, false));
        }
    }

    fn leaf(&mut self, l: u32, ev: &mut LeafFn) -> bool {
        let (st, v) = self.leaf[l as usize];
        if st == self.stamp {
            return v;
        }
        let b = ev(l);
        self.leaf[l as usize] = (self.stamp, b);
        b
    }

    /// start b lo..hi ticks from now
    fn step_delay(&mut self, lo: u32, hi: u32, b: u32, ev: &mut LeafFn) -> (u32, bool) {
        let (mut r, mut m) = (DEAD, false);
        if lo == 0 {
            (r, m) = self.step_s(b, ev);
        }
        if hi > 0 {
            let d = self.ms(S::Delay(lo.saturating_sub(1), dec(hi), b));
            r = self.or2(r, d);
        }
        (r, m)
    }

    /// consume the current tick: (residual starting next tick, match ending now)
    fn step_s(&mut self, id: u32, ev: &mut LeafFn) -> (u32, bool) {
        if id == DEAD {
            return (DEAD, false);
        }
        if let Some(&(st, r, m)) = self.s_memo.get(id as usize) {
            if st == self.stamp {
                return (r, m);
            }
        }
        let node = match &self.s[id as usize] {
            S::Or(_) => S::Or(Vec::new()),
            n => n.clone(),
        };
        let r = match node {
            S::True => (DEAD, true),
            S::Bool(l) => (DEAD, self.leaf(l, ev)),
            S::Then(a, lo, hi, b) => {
                let (ra, ma) = self.step_s(a, ev);
                let mut r = DEAD;
                let mut m = false;
                if ra != DEAD {
                    r = self.ms(S::Then(ra, lo, hi, b));
                }
                if ma {
                    let (rd, md) = self.step_delay(lo, hi, b, ev);
                    r = self.or2(r, rd);
                    m = md;
                }
                (r, m)
            }
            S::Delay(lo, hi, b) => self.step_delay(lo, hi, b, ev),
            S::Or(_) => {
                let n = match &self.s[id as usize] {
                    S::Or(l) => l.len(),
                    _ => 0,
                };
                let mut res = Vec::with_capacity(n);
                let mut m = false;
                for i in 0..n {
                    let x = match &self.s[id as usize] {
                        S::Or(l) => l[i],
                        _ => DEAD,
                    };
                    let (r, mx) = self.step_s(x, ev);
                    if r != DEAD {
                        res.push(r);
                    }
                    m |= mx;
                }
                let r = match res.len() {
                    0 => DEAD,
                    1 => res[0],
                    2 => self.or2(res[0], res[1]),
                    _ => self.ms(S::Or(res)),
                };
                (r, m)
            }
            S::And(a, b) => {
                let (ra, ma) = self.step_s(a, ev);
                let (rb, mb) = self.step_s(b, ev);
                let mut res = Vec::new();
                if ra != DEAD && rb != DEAD {
                    res.push(self.ms(S::And(ra, rb)));
                }
                if ma {
                    res.push(rb);
                }
                if mb {
                    res.push(ra);
                }
                (self.ms(S::Or(res)), ma && mb)
            }
            S::Inter(a, b) => {
                let (ra, ma) = self.step_s(a, ev);
                let (rb, mb) = self.step_s(b, ev);
                let r = if ra != DEAD && rb != DEAD { self.ms(S::Inter(ra, rb)) } else { DEAD };
                (r, ma && mb)
            }
            S::First(a) => {
                let (ra, ma) = self.step_s(a, ev);
                if ma {
                    (DEAD, true)
                } else if ra == DEAD {
                    (DEAD, false)
                } else {
                    (self.ms(S::First(ra)), false)
                }
            }
            S::Thru(l, a) => {
                if !self.leaf(l, ev) {
                    (DEAD, false)
                } else {
                    let (ra, ma) = self.step_s(a, ev);
                    let r = if ra == DEAD { DEAD } else { self.ms(S::Thru(l, ra)) };
                    (r, ma)
                }
            }
            S::Rep(a, lo, hi) => {
                let (ra, ma) = self.step_s(a, ev);
                let mut res = Vec::new();
                let mut m = false;
                let next = if hi > 1 { Some(self.ms(S::Rep(a, lo.saturating_sub(1).max(1), dec(hi)))) } else { None };
                if ra != DEAD {
                    if let Some(n) = next {
                        res.push(self.ms(S::Then(ra, 1, 1, n)));
                    }
                    if lo <= 1 {
                        res.push(ra);
                    }
                }
                if ma {
                    if lo <= 1 {
                        m = true;
                    }
                    if let Some(n) = next {
                        res.push(n);
                    }
                }
                (self.ms(S::Or(res)), m)
            }
        };
        if self.s_memo.len() <= id as usize {
            self.s_memo.resize(self.s.len().max(id as usize + 1), (0, 0, false));
        }
        self.s_memo[id as usize] = (self.stamp, r.0, r.1);
        r
    }

    fn and_r(&mut self, x: PR, y: PR) -> PR {
        match (x, y) {
            (PR::F, _) | (_, PR::F) => PR::F,
            (PR::T(a), PR::T(b)) => PR::T(a || b),
            (PR::T(_), PR::Pend(q)) | (PR::Pend(q), PR::T(_)) => PR::Pend(q),
            (PR::Pend(a), PR::Pend(b)) => PR::Pend(if a == b { a } else { self.mp(P::And(a, b)) }),
        }
    }

    fn or_r(&mut self, x: PR, y: PR) -> PR {
        match (x, y) {
            (PR::T(a), _) | (_, PR::T(a)) => PR::T(a),
            (PR::F, PR::F) => PR::F,
            (PR::F, PR::Pend(q)) | (PR::Pend(q), PR::F) => PR::Pend(q),
            (PR::Pend(a), PR::Pend(b)) => PR::Pend(if a == b { a } else { self.mp(P::Or(a, b)) }),
        }
    }

    fn step_p(&mut self, id: u32, ev: &mut LeafFn) -> PR {
        if let Some(&(st, r)) = self.p_memo.get(id as usize) {
            if st == self.stamp {
                return r;
            }
        }
        let r = match self.p[id as usize].clone() {
            P::Seq(s, strong) => {
                let (r, m) = self.step_s(s, ev);
                if m {
                    PR::T(true)
                } else if r == DEAD {
                    PR::F
                } else {
                    PR::Pend(self.mp(P::Seq(r, strong)))
                }
            }
            P::Not(a) => match self.step_p(a, ev) {
                PR::T(_) => PR::F,
                PR::F => PR::T(true),
                PR::Pend(q) => PR::Pend(self.mp(P::Not(q))),
            },
            P::And(a, b) => {
                let x = self.step_p(a, ev);
                let y = self.step_p(b, ev);
                self.and_r(x, y)
            }
            P::Or(a, b) => {
                let x = self.step_p(a, ev);
                let y = self.step_p(b, ev);
                self.or_r(x, y)
            }
            P::Imp(s, p, ov, nv) => {
                let (r, m) = self.step_s(s, ev);
                let ante = if r == DEAD { PR::T(nv || m) } else { PR::Pend(self.mp(P::Imp(r, p, ov, nv || m))) };
                if m {
                    let cons = if ov { self.step_p(p, ev) } else { PR::Pend(p) };
                    match (ante, cons) {
                        (PR::T(_), PR::T(_)) => PR::T(true),
                        (a, c) => self.and_r(a, c),
                    }
                } else {
                    ante
                }
            }
            P::If(l, a, b) => {
                if self.leaf(l, ev) {
                    self.step_p(a, ev)
                } else {
                    match b {
                        Some(b) => self.step_p(b, ev),
                        None => PR::T(false),
                    }
                }
            }
            P::Until(a, b, _strong, with) => {
                let rq = self.step_p(b, ev);
                let rp = self.step_p(a, ev);
                if with {
                    let o = self.or_r(rq, PR::Pend(id));
                    self.and_r(rp, o)
                } else {
                    let o = self.and_r(rp, PR::Pend(id));
                    self.or_r(rq, o)
                }
            }
            P::Always(lo, hi, a, strong) => {
                let now = if lo == 0 { self.step_p(a, ev) } else { PR::T(false) };
                if hi == 0 {
                    now
                } else {
                    let rest = PR::Pend(self.mp(P::Always(lo.saturating_sub(1), dec(hi), a, strong)));
                    self.and_r(now, rest)
                }
            }
            P::Eventually(lo, hi, a, strong) => {
                let now = if lo == 0 { self.step_p(a, ev) } else { PR::F };
                if hi == 0 {
                    now
                } else {
                    let rest = PR::Pend(self.mp(P::Eventually(lo.saturating_sub(1), dec(hi), a, strong)));
                    self.or_r(now, rest)
                }
            }
            P::Next(n, a, strong) => {
                if n == 0 {
                    self.step_p(a, ev)
                } else {
                    PR::Pend(self.mp(P::Next(n - 1, a, strong)))
                }
            }
        };
        if self.p_memo.len() <= id as usize {
            self.p_memo.resize(self.p.len().max(id as usize + 1), (0, PR::F));
        }
        self.p_memo[id as usize] = (self.stamp, r);
        r
    }

    /// value of a pending property when the simulation ends: weak
    /// obligations hold, strong ones fail
    fn end_value(&self, id: u32) -> bool {
        match &self.p[id as usize] {
            P::Seq(_, strong) | P::Until(_, _, strong, _) | P::Always(_, _, _, strong) | P::Eventually(_, _, _, strong) | P::Next(_, _, strong) => !strong,
            P::Not(a) => !self.end_value(*a),
            P::And(a, b) => self.end_value(*a) && self.end_value(*b),
            P::Or(a, b) => self.end_value(*a) || self.end_value(*b),
            P::Imp(..) | P::If(..) => true,
        }
    }
}

// ------------------------------------------------------------------ runtime state

#[derive(Default, Debug, Clone)]
pub struct Counts {
    pub attempts: u64,
    pub pass: u64,
    pub vacuous: u64,
    pub fail: u64,
    pub disabled: u64,
}

struct ARt {
    arena: Arena,
    root: u32,
    /// pending attempts: residual property and the start times merged into it
    attempts: Vec<(u32, Vec<u64>)>,
    enabled: bool,
    /// assertion control: locked, pass actions on nonvacuous / vacuous
    /// success, fail action on
    locked: bool,
    pass_nv: bool,
    pass_v: bool,
    fail_on: bool,
    counts: Counts,
    /// Track: residual of all running threads, and the time of the last match
    track: u32,
    track_root: u32,
}

/// sampled (Preponed) copies of the variables assertions read
struct Snapshot {
    /// per variable: offset into buf, or u32::MAX
    at: Vec<u32>,
    vars: Vec<VarId>,
    buf: Vec<u64>,
}

pub struct Sampled {
    snap: Snapshot,
    hist: Vec<VecDeque<V>>,
    /// per assertion (sequence trackers): time of the last match
    trig: Vec<Option<u64>>,
}

pub struct Sva {
    sampled: Sampled,
    rts: Vec<ARt>,
    ticked: Vec<bool>,
    any_tick: bool,
    /// assertion indices per clock, sequence trackers first
    by_clock: Vec<Vec<usize>>,
    samplers_by_clock: Vec<Vec<usize>>,
    /// assertions with a disable condition and pending attempts
    watch_disable: bool,
    has_disable: bool,
    /// procedural assertions reached since their last clock tick
    /// (an attempt starts at the assertion's next clock tick, which for a
    /// contextually clocked assertion is the current time slot)
    queued: Vec<bool>,
    /// buffers reused across ticks
    next: Vec<(u32, Vec<u64>)>,
    ix: FxMap<u32, usize>,
    actions: Vec<Action>,
}

enum Outcome {
    Pass(bool),
    /// no action (turned off or killed); a waiting `expect` resumes
    Quiet,
    Fail,
    /// strong obligation pending at the end of simulation
    EndFail,
}

impl Sva {
    pub fn new(k: &mut Kernel) -> Option<Box<Sva>> {
        let d = k.d.clone();
        let sd = &d.sva;
        if sd.is_empty() {
            return None;
        }
        // variables read with sampled values
        let mut reads = Vec::new();
        for a in &sd.asserts {
            for l in &a.leaves {
                expr_reads(l, &mut reads, &d);
            }
        }
        for s in &sd.samplers {
            expr_reads(&s.e, &mut reads, &d);
            if let Some(g) = &s.gate {
                expr_reads(g, &mut reads, &d);
            }
        }
        for e in &sd.extra_sampled {
            expr_reads(e, &mut reads, &d);
        }
        let mut vars: Vec<VarId> = reads.iter().map(|s| s.var).collect();
        vars.sort_unstable();
        vars.dedup();
        let mut at = vec![u32::MAX; d.vars.len()];
        let mut n = 0usize;
        for &v in &vars {
            at[v as usize] = n as u32;
            let (_, _, stride) = k.var_base(v);
            n += stride * d.vars[v as usize].elems();
        }
        let snap = Snapshot { at, vars, buf: vec![0; n] };
        let mut sva = Sva {
            sampled: Sampled { snap, hist: Vec::new(), trig: vec![None; sd.asserts.len()] },
            rts: Vec::new(),
            ticked: vec![false; sd.clocks.len()],
            any_tick: false,
            by_clock: vec![Vec::new(); sd.clocks.len()],
            samplers_by_clock: vec![Vec::new(); sd.clocks.len()],
            watch_disable: false,
            has_disable: sd.asserts.iter().any(|a| a.disable.is_some()),
            queued: vec![false; sd.asserts.len()],
            next: Vec::new(),
            ix: FxMap::default(),
            actions: Vec::new(),
        };
        sva.sampled.snap.take(k);
        // initial history: the default sampled values (values at time 0)
        for (i, s) in sd.samplers.iter().enumerate() {
            let x = {
                let mut env = SEnv { k, s: &sva.sampled };
                Ev::new(&mut env).eval(&s.e).unwrap_or_else(|_| V::xall(s.e.w.max(1)))
            };
            sva.sampled.hist.push(std::iter::repeat(x).take(s.depth.max(1) as usize).collect());
            sva.samplers_by_clock[s.clock as usize].push(i);
        }
        for (i, a) in sd.asserts.iter().enumerate() {
            let mut arena = Arena::default();
            let root = arena.build_p(&a.prop);
            let track_root = match &a.prop {
                PropE::Seq(s, _) if a.kind == AKind::Track => arena.build_s(s),
                _ => DEAD,
            };
            sva.rts.push(ARt { arena, root, attempts: Vec::new(), enabled: true, locked: false, pass_nv: true, pass_v: true, fail_on: true, counts: Counts::default(), track: DEAD, track_root });
            let _ = i;
        }
        for kind_first in [true, false] {
            for (i, a) in sd.asserts.iter().enumerate() {
                if (a.kind == AKind::Track) == kind_first {
                    sva.by_clock[a.clock as usize].push(i);
                }
            }
        }
        Some(Box::new(sva))
    }

    pub fn wants_observed(&self) -> bool {
        self.any_tick || self.watch_disable
    }

}

impl Snapshot {
    fn take(&mut self, k: &Kernel) {
        for &v in &self.vars {
            let (base, _, stride) = k.var_base(v);
            let n = stride * k.d.vars[v as usize].elems();
            let o = self.at[v as usize] as usize;
            self.buf[o..o + n].copy_from_slice(&k.slab[base..base + n]);
        }
    }
}

/// Environment that reads variables with their sampled values.
struct SEnv<'a> {
    k: &'a mut Kernel,
    s: &'a Sampled,
}

impl<'a> SEnv<'a> {
    fn sampler(&mut self, name: &str, args: &[Expr], w: u32) -> Result<V, String> {
        let id = match args.first().map(|a| &a.k) {
            Some(EK::Const(c)) => c.lo() as usize,
            _ => return Err(format!("bad {}", name)),
        };
        let d = self.k.d.clone();
        Ok(match name {
            "$__sva_past" => {
                let n = args.get(1).and_then(|a| if let EK::Const(c) = &a.k { Some(c.lo()) } else { None }).unwrap_or(1);
                self.s.hist[id].get(n.max(1) as usize - 1).cloned().unwrap_or_else(|| V::xall(w))
            }
            "$__sva_rose" | "$__sva_fell" | "$__sva_stable" | "$__sva_changed" => {
                let e = &d.sva.samplers[id].e;
                // in an action block: the last two samples of the history
                let shifted = matches!(args.get(1).map(|a| &a.k), Some(EK::Const(c)) if c.lo() == 1);
                let cur = if shifted { self.s.hist[id][0].clone() } else { Ev::new(self).eval(e)? };
                let prev = &self.s.hist[id][if shifted { 1 } else { 0 }];
                V::bool1(match name {
                    "$__sva_rose" => cur.bit(0) == (true, false) && prev.bit(0) != (true, false),
                    "$__sva_fell" => cur.bit(0) == (false, false) && prev.bit(0) != (false, false),
                    "$__sva_stable" => val::ceq(e.w.max(1), &cur, prev),
                    _ => !val::ceq(e.w.max(1), &cur, prev),
                })
            }
            _ => return Err(format!("unsupported system function {}", name)),
        })
    }
}

impl<'a> Env for SEnv<'a> {
    fn var(&self, v: VarId) -> &Var {
        self.k.var(v)
    }
    fn func(&self, f: FuncId) -> &Func {
        self.k.func(f)
    }
    fn get(&mut self, v: VarId, off: usize) -> V {
        let o = self.s.snap.at[v as usize];
        if o == u32::MAX {
            return self.k.get(v, off);
        }
        let (_, nw, stride) = self.k.var_base(v);
        let o = o as usize + off * stride;
        let b = &self.s.snap.buf;
        if nw == 1 {
            V::N(b[o], b[o + 1])
        } else {
            V::from_words(self.k.d.vars[v as usize].w, &b[o..o + nw], &b[o + nw..o + 2 * nw])
        }
    }
    fn put(&mut self, v: VarId, off: usize, x: V) {
        self.k.put(v, off, x)
    }
    // containers are not snapshotted: assertions see their current contents
    fn heap(&mut self) -> &mut crate::heap::Heap {
        self.k.heap()
    }
    fn time(&self) -> u64 {
        self.k.time
    }
    fn random(&mut self) -> u32 {
        self.k.random()
    }
    fn systask(&mut self, name: &str, args: &[SysArg], scope: &str, loc: Loc) -> Result<Flow, String> {
        self.k.systask(name, args, scope, loc)
    }
    fn sysfunc(&mut self, name: &str, args: &[Expr], w: u32) -> Result<V, String> {
        match name {
            "$__sva_sampled" => Ev::new(self).eval(&args[0]),
            "$__sva_triggered" => {
                let id = match args.first().map(|a| &a.k) {
                    Some(EK::Const(c)) => c.lo() as usize,
                    _ => 0,
                };
                Ok(V::bool1(self.s.trig.get(id).copied().flatten() == Some(self.k.time)))
            }
            n if n.starts_with("$__sva_") => self.sampler(n, args, w),
            _ => self.k.sysfunc(name, args, w),
        }
    }
    fn nba(&mut self, targets: Vec<(Target, V)>, delay: Option<u64>) -> Result<(), String> {
        self.k.nba(targets, delay)
    }
    fn ev_fired(&mut self, h: u64) -> Result<(), String> {
        self.k.ev_fired(h)
    }
    fn ev_nb(&mut self, h: u64, delay: Option<u64>) -> Result<(), String> {
        self.k.ev_nb(h, delay)
    }
    fn call_depth(&mut self) -> &mut u32 {
        self.k.call_depth()
    }
}

fn truth(e: &Expr, x: &V) -> bool {
    if e.real {
        f64::from_bits(x.lo()) != 0.0
    } else {
        x.truth() == Some(true)
    }
}

// ------------------------------------------------------------------ kernel hooks

/// end of a time slot: the current values become the next slot's sampled values
pub fn preponed(k: &mut Kernel) {
    if let Some(s) = k.sva.take() {
        let mut s = s;
        s.sampled.snap.take(k);
        k.sva = Some(s);
    }
}

/// system functions of the assertion runtime used in procedural code
pub fn sysfunc(k: &mut Kernel, name: &str, args: &[Expr], w: u32) -> Result<V, String> {
    let sva = match k.sva.take() {
        Some(s) => s,
        None => return Err(format!("{} without assertion runtime", name)),
    };
    let r = {
        let mut env = SEnv { k, s: &sva.sampled };
        env.sysfunc(name, args, w)
    };
    k.sva = Some(sva);
    r
}

fn arg_const(args: &[SysArg], i: usize) -> Option<u64> {
    match args.get(i) {
        Some(SysArg::E(e)) => match &e.k {
            EK::Const(c) => c.to_u64(),
            _ => None,
        },
        _ => None,
    }
}

/// system tasks: clock ticks and assertion control
pub fn systask(k: &mut Kernel, name: &str, args: &[SysArg], scope: &str, loc: Loc) -> Result<Flow, String> {
    if name == "$assertcontrol" {
        return assert_control(k, args, scope, loc);
    }
    let mut sva = match k.sva.take() {
        Some(s) => s,
        None => return Ok(Flow::Normal),
    };
    match name {
        "$__sva_tick" => {
            let c = arg_const(args, 0).unwrap_or(0) as usize;
            if let Some(t) = sva.ticked.get_mut(c) {
                *t = true;
                sva.any_tick = true;
            }
        }
        "$__sva_queue" => {
            let a = arg_const(args, 0).unwrap_or(0) as usize;
            if let Some(q) = sva.queued.get_mut(a) {
                *q = true;
            }
        }
        _ => {}
    }
    k.sva = Some(sva);
    Ok(Flow::Normal)
}

/// control flags of one assertion
#[derive(Clone, Copy)]
struct Ctl {
    on: bool,
    pass_nv: bool,
    pass_v: bool,
    fail_on: bool,
    locked: bool,
}

impl Ctl {
    /// applies control_type `op` (IEEE 1800-2017 Table 20-5); true for Kill.
    /// A locked assertion only reacts to Lock and Unlock.
    fn apply(&mut self, op: u64) -> bool {
        match op {
            1 => self.locked = true,
            2 => self.locked = false,
            _ if self.locked => {}
            3 => self.on = true,
            4 => self.on = false,
            5 => {
                self.on = false;
                return true;
            }
            6 => (self.pass_nv, self.pass_v) = (true, true),
            7 => (self.pass_nv, self.pass_v) = (false, false),
            8 => self.fail_on = true,
            9 => self.fail_on = false,
            10 => self.pass_nv = true,
            11 => self.pass_v = false,
            _ => {}
        }
        false
    }
}

/// is the assertion `aname` selected by the list of scopes and assertions
/// given to an assertion control task called from `scope`? An assertion
/// named in the list is selected whatever the levels; one inside a listed
/// scope only if it is fewer than `levels` module instance levels below it
/// (levels 0: all levels)
fn ctl_selects(d: &Design, names: &[String], scope: &str, levels: u64, aname: &str) -> bool {
    if names.is_empty() {
        return true;
    }
    names.iter().any(|n| {
        let full = if n.contains('.') || scope.is_empty() { n.clone() } else { format!("{}.{}", scope, n) };
        if aname == n || aname == full {
            return true;
        }
        [&full, n].iter().any(|base| {
            let pre = format!("{}.", base);
            if !aname.starts_with(&pre) {
                return false;
            }
            if levels == 0 {
                return true;
            }
            // module instances strictly between the scope and the assertion
            let depth = d.insts.iter().filter(|i| i.path.starts_with(&pre) && aname.starts_with(&i.path) && aname.as_bytes().get(i.path.len()) == Some(&b'.')).count() as u64;
            depth < levels
        })
    })
}

/// `$assertcontrol(control_type [, assertion_type [, directive_type [,
/// levels [, list]]]])` (IEEE 1800-2017 20.12); $asserton, $assertoff, ...
/// are elaborated into it. Omitted types select all (255, 7).
fn assert_control(k: &mut Kernel, args: &[SysArg], scope: &str, loc: Loc) -> Result<Flow, String> {
    let num = |k: &mut Kernel, i: usize, def: u64| -> Result<Option<u64>, String> {
        match args.get(i) {
            Some(SysArg::E(e)) => {
                let v = Ev::new(k).eval(e)?;
                Ok(if v.has_xz() { None } else { Some(v.lo()) })
            }
            _ => Ok(Some(def)),
        }
    };
    let op = num(k, 0, 0)?;
    let atype = num(k, 1, 255)?;
    let dtype = num(k, 2, 7)?;
    let levels = num(k, 3, 0)?;
    let warn = |k: &mut Kernel, msg: String| {
        let file = k.d.files.get(loc.file as usize).cloned().unwrap_or_default();
        let _ = writeln!(k.out, "WARNING: {}:{}: $assertcontrol: {}", file, loc.line, msg);
    };
    let (op, atype, dtype, levels) = match (op, atype, dtype, levels) {
        (Some(op), Some(a), Some(dt), Some(l)) => (op, a, dt, l),
        _ => {
            warn(k, "an argument is unknown (x or z); ignored".into());
            return Ok(Flow::Normal);
        }
    };
    if !(1..=11).contains(&op) {
        warn(k, format!("invalid control_type {}; ignored", op));
        return Ok(Flow::Normal);
    }
    let names: Vec<String> = args
        .iter()
        .skip(4)
        .filter_map(|a| match a {
            SysArg::Scope(s) => Some(s.clone()),
            _ => None,
        })
        .collect();
    let d = k.d.clone();
    // concurrent assertions and expect statements
    if let Some(mut sva) = k.sva.take() {
        let mut quiet = Vec::new();
        for (i, a) in d.sva.asserts.iter().enumerate() {
            if a.kind == AKind::Track {
                continue;
            }
            let at = if is_expect(a) { 16 } else { 1 };
            let dt = match a.kind {
                AKind::Cover => 2,
                AKind::Assume => 4,
                _ => 1,
            };
            if atype & at == 0 || dtype & dt == 0 || !ctl_selects(&d, &names, scope, levels, &a.name) {
                continue;
            }
            let rt = &mut sva.rts[i];
            let mut c = Ctl { on: rt.enabled, pass_nv: rt.pass_nv, pass_v: rt.pass_v, fail_on: rt.fail_on, locked: rt.locked };
            if c.apply(op) {
                // Kill: running attempts are aborted, pending procedural
                // attempts flushed (a waiting expect resumes)
                let running = !rt.attempts.is_empty();
                rt.attempts.clear();
                if (std::mem::take(&mut sva.queued[i]) || running) && is_expect(a) {
                    quiet.push(Action { a: i, start: k.time, out: Outcome::Quiet });
                }
            }
            (rt.enabled, rt.pass_nv, rt.pass_v, rt.fail_on, rt.locked) = (c.on, c.pass_nv, c.pass_v, c.fail_on, c.locked);
        }
        k.sva = Some(sva);
        run_actions(k, &quiet)?;
    }
    // immediate assertions: their control bits
    let mut killed = Vec::new();
    for (i, a) in d.sva.imm.iter().enumerate() {
        if atype & a.atype == 0 || dtype & a.dtype == 0 || !ctl_selects(&d, &names, scope, levels, &a.name) {
            continue;
        }
        let bits = k.get(a.ctl, 0).lo();
        let bit = |n: u32| bits >> n & 1 != 0;
        let mut c = Ctl { on: bit(IMM_ON), pass_nv: bit(IMM_PASS), pass_v: false, fail_on: bit(IMM_FAIL), locked: bit(IMM_LOCK) };
        if c.apply(op) {
            killed.push(i as u32);
        }
        let nb = (c.on as u64) << IMM_ON | (c.pass_nv as u64) << IMM_PASS | (c.fail_on as u64) << IMM_FAIL | (c.locked as u64) << IMM_LOCK;
        if nb != bits {
            k.put(a.ctl, 0, V::from_u64(IMM_CTL_W, nb));
        }
    }
    // Kill flushes the pending reports of deferred assertions
    if !killed.is_empty() {
        k.flush_deferred(&killed);
    }
    Ok(Flow::Normal)
}

/// an `expect` statement: a procedural assertion whose process waits for it
fn is_expect(a: &AssertDef) -> bool {
    a.kind != AKind::Track && a.done.is_some()
}

struct Action {
    a: usize,
    start: u64,
    out: Outcome,
}

/// Observed region: evaluate the assertions of the clocks that ticked
pub fn observed(k: &mut Kernel) -> Result<(), String> {
    let mut sva = match k.sva.take() {
        Some(s) => s,
        None => return Ok(()),
    };
    let d = k.d.clone();
    let now = k.time;
    let mut actions = std::mem::take(&mut sva.actions);
    actions.clear();
    sva.any_tick = false;
    for c in 0..sva.ticked.len() {
        if !sva.ticked[c] {
            continue;
        }
        sva.ticked[c] = false;
        for oi in 0..sva.by_clock[c].len() {
            let ai = sva.by_clock[c][oi];
            let def = &d.sva.asserts[ai];
            if def.disable.is_some() && check_disable(k, def) {
                let rt = &mut sva.rts[ai];
                rt.counts.disabled += rt.attempts.iter().map(|a| a.1.len() as u64).sum::<u64>();
                rt.attempts.clear();
                rt.track = DEAD;
                if rt.enabled {
                    rt.counts.disabled += 1;
                }
                continue;
            }
            let Sva { sampled, rts, next, ix, queued, .. } = &mut *sva;
            let rt = &mut rts[ai];
            rt.arena.new_tick(def.leaves.len());
            let mut evf = |l: u32| -> bool {
                let e = &def.leaves[l as usize];
                let mut env = SEnv { k, s: sampled };
                match Ev::new(&mut env).eval(e) {
                    Ok(x) => truth(e, &x),
                    Err(_) => false,
                }
            };
            if def.kind == AKind::Track {
                let (r1, m1) = rt.arena.step_s(rt.track, &mut evf);
                let (r2, m2) = rt.arena.step_s(rt.track_root, &mut evf);
                rt.track = rt.arena.or2(r1, r2);
                if m1 || m2 {
                    sampled.trig[ai] = Some(now);
                    if def.done.is_some() {
                        actions.push(Action { a: ai, start: now, out: Outcome::Pass(true) });
                    }
                }
                continue;
            }
            let has_pass = def.pass.is_some() || def.done.is_some();
            let is_cover = def.kind == AKind::Cover;
            let outcome = |rt: &mut ARt, actions: &mut Vec<Action>, r: PR, start: u64| match r {
                PR::T(nv) => {
                    if nv {
                        rt.counts.pass += 1;
                    } else {
                        rt.counts.vacuous += 1;
                    }
                    if has_pass && (nv || !is_cover) {
                        // pass actions turned off ($assertpassoff, $assertvacuousoff)
                        let on = if nv { rt.pass_nv } else { rt.pass_v };
                        if on {
                            actions.push(Action { a: ai, start, out: Outcome::Pass(nv) });
                        } else if def.done.is_some() {
                            actions.push(Action { a: ai, start, out: Outcome::Quiet });
                        }
                    }
                }
                PR::F => {
                    rt.counts.fail += 1;
                    if !is_cover {
                        // fail action (or the default error) turned off: $assertfailoff
                        let out = if rt.fail_on { Outcome::Fail } else { Outcome::Quiet };
                        if rt.fail_on || def.done.is_some() {
                            actions.push(Action { a: ai, start, out });
                        }
                    }
                }
                PR::Pend(_) => {}
            };
            next.clear();
            ix.clear();
            let old = std::mem::take(&mut rt.attempts);
            for (pid, starts) in old {
                match rt.arena.step_p(pid, &mut evf) {
                    PR::Pend(q) => match ix.get(&q) {
                        Some(&i) => next[i].1.extend(starts),
                        None => {
                            ix.insert(q, next.len());
                            next.push((q, starts));
                        }
                    },
                    r => {
                        for st in starts {
                            outcome(rt, &mut actions, r, st);
                        }
                    }
                }
            }
            let go = !def.procedural || std::mem::take(&mut queued[ai]);
            if go && !rt.enabled && is_expect(def) {
                // an expect statement turned off: the process goes on
                actions.push(Action { a: ai, start: now, out: Outcome::Quiet });
            }
            if rt.enabled && go {
                rt.counts.attempts += 1;
                match rt.arena.step_p(rt.root, &mut evf) {
                    PR::Pend(q) => match ix.get(&q) {
                        Some(&i) => next[i].1.push(now),
                        None => next.push((q, vec![now])),
                    },
                    r => outcome(rt, &mut actions, r, now),
                }
            }
            std::mem::swap(&mut rt.attempts, next);
        }
        // update the histories of the sampled-value functions on this clock
        for oi in 0..sva.samplers_by_clock[c].len() {
            let si = sva.samplers_by_clock[c][oi];
            let s = &d.sva.samplers[si];
            let (x, go) = {
                let mut env = SEnv { k, s: &sva.sampled };
                let go = match &s.gate {
                    Some(g) => Ev::new(&mut env).eval(g).map(|x| truth(g, &x)).unwrap_or(false),
                    None => true,
                };
                (Ev::new(&mut env).eval(&s.e).unwrap_or_else(|_| V::xall(s.e.w.max(1))), go)
            };
            if go {
                let h = &mut sva.sampled.hist[si];
                h.push_front(x);
                h.pop_back();
            }
        }
    }
    // asynchronous disable of pending attempts (the condition uses current values)
    if sva.has_disable {
        let mut watch = false;
        for (ai, def) in d.sva.asserts.iter().enumerate() {
            if def.disable.is_none() || sva.rts[ai].attempts.is_empty() {
                continue;
            }
            if check_disable(k, def) {
                let rt = &mut sva.rts[ai];
                rt.counts.disabled += rt.attempts.iter().map(|a| a.1.len() as u64).sum::<u64>();
                rt.attempts.clear();
            } else {
                watch = true;
            }
        }
        sva.watch_disable = watch;
    }
    // report in start-time order within each assertion
    actions.sort_by_key(|a| (a.a, a.start));
    k.sva = Some(sva);
    let r = run_actions(k, &actions);
    if let Some(s) = &mut k.sva {
        s.actions = actions;
    }
    r
}

fn check_disable(k: &mut Kernel, def: &AssertDef) -> bool {
    match &def.disable {
        Some(e) => match Ev::new(k).eval(e) {
            Ok(x) => truth(e, &x),
            Err(_) => false,
        },
        None => false,
    }
}

fn run_actions(k: &mut Kernel, actions: &[Action]) -> Result<(), String> {
    let d = k.d.clone();
    for a in actions {
        let def = &d.sva.asserts[a.a];
        if let Some(v) = def.done {
            let w = d.vars[v as usize].w;
            let ve = Expr::new(EK::Var(v), w, false);
            let one = Expr::konst(w, false, V::from_u64(w, 1));
            let nv = if def.kind == AKind::Track { Expr::new(EK::Bin(BOp::Add, Box::new(ve), Box::new(one)), w, false) } else { one };
            Ev::new(k).exec(&Stmt::Assign(LV::Var(v), nv))?;
        }
        if def.kind == AKind::Track {
            continue;
        }
        let st = match (&a.out, def.kind) {
            (Outcome::Quiet, _) => continue,
            (Outcome::Pass(nv), AKind::Cover) => {
                if !*nv {
                    continue;
                }
                &def.pass
            }
            (Outcome::Pass(_), _) => &def.pass,
            (_, AKind::Cover) => continue,
            (out, _) => {
                if def.fail.is_none() {
                    report_fail(k, def, a.start, matches!(out, Outcome::EndFail));
                    continue;
                }
                &def.fail
            }
        };
        if let Some(st) = st {
            match Ev::new(k).exec(st) {
                Ok(Flow::Finish) => {
                    k.finished = true;
                    return Ok(());
                }
                Ok(_) => {}
                Err(e) => return Err(format!("{}: {}", def.name, e)),
            }
        }
    }
    Ok(())
}

fn report_fail(k: &mut Kernel, def: &AssertDef, start: u64, at_end: bool) {
    k.errors += 1;
    let file = k.d.files.get(def.loc.file as usize).cloned().unwrap_or_default();
    let what = if at_end { "pending strong obligation at end of simulation".to_string() } else { format!("failed at time {}", k.time) };
    let _ = writeln!(k.out, "ERROR: {}:{}: Assertion failed: {} (started at time {}, {})", file, def.loc.line, def.name, start, what);
}

/// end of simulation: strong obligations still pending fail
pub fn finish(k: &mut Kernel) -> Result<(), String> {
    let mut sva = match k.sva.take() {
        Some(s) => s,
        None => return Ok(()),
    };
    let d = k.d.clone();
    let mut actions = Vec::new();
    for (ai, def) in d.sva.asserts.iter().enumerate() {
        if matches!(def.kind, AKind::Track | AKind::Cover) {
            continue;
        }
        let rt = &mut sva.rts[ai];
        for (pid, starts) in std::mem::take(&mut rt.attempts) {
            if !rt.arena.end_value(pid) {
                for s in starts {
                    rt.counts.fail += 1;
                    if rt.fail_on {
                        actions.push(Action { a: ai, start: s, out: Outcome::EndFail });
                    }
                }
            }
        }
    }
    actions.sort_by_key(|a| (a.a, a.start));
    k.sva = Some(sva);
    run_actions(k, &actions)
}

/// summary for --stats
pub fn summary(k: &Kernel) -> Vec<String> {
    let mut out = Vec::new();
    let sva = match &k.sva {
        Some(s) => s,
        None => return out,
    };
    let d = &k.d;
    let mut tot = Counts::default();
    let (mut na, mut nc) = (0, 0);
    for (i, def) in d.sva.asserts.iter().enumerate() {
        let c = &sva.rts[i].counts;
        match def.kind {
            AKind::Track => {}
            AKind::Cover => {
                nc += 1;
                out.push(format!("cover {}: {} hits in {} attempts", def.name, c.pass, c.attempts));
            }
            _ => {
                na += 1;
                tot.attempts += c.attempts;
                tot.pass += c.pass;
                tot.vacuous += c.vacuous;
                tot.fail += c.fail;
                tot.disabled += c.disabled;
            }
        }
    }
    out.insert(
        0,
        format!(
            "assertions: {} ({} covers); attempts {}, passed {} (+{} vacuous), failed {}, disabled {}",
            na, nc, tot.attempts, tot.pass, tot.vacuous, tot.fail, tot.disabled
        ),
    );
    out
}
