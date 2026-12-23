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
//! *Multiple clocks* (16.13). Every boolean leaf, cycle delay and
//! tick-counting property operator (`nexttime`, `always`, `eventually`,
//! `until`, `if`) carries the clock that flows to it. An assertion is
//! stepped once per time step in which any of its clocks ticked, with the
//! set of clocks that ticked; a term of a clock that did not tick waits
//! unchanged, so a term "starting" at a step is evaluated at the first tick
//! of its clock at or after that step. `##1` hands over to the next step
//! (the first tick of the next clock strictly later), `##0` and `|->` to
//! the current one, `|=>` to the next. A singly clocked assertion is only
//! stepped at the ticks of its clock, where nothing waits.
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
use crate::heap::{Key, Obj};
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

/// merge descriptor of `and` / `intersect` in an assertion without local
/// variables
pub const NOM: u32 = u32::MAX;

/// sequence (never matches empty)
#[derive(Debug, Clone)]
pub enum SeqE {
    /// one tick of a clock (local clock index, see AssertDef::clocks)
    True(u32),
    /// boolean leaf (index into AssertDef::leaves)
    Bool(u32),
    /// a ##[lo:hi] b; the clock whose ticks the delay counts
    Then(Box<SeqE>, u32, u32, Box<SeqE>, u32),
    /// ##[lo:hi] b: b starts lo..hi ticks of the clock after the attempt
    /// starts
    Delay(u32, u32, Box<SeqE>, u32),
    Or(Vec<SeqE>),
    /// a and b; the merge descriptor (index into AssertDef::merges, or NOM)
    And(Box<SeqE>, Box<SeqE>, u32),
    Inter(Box<SeqE>, Box<SeqE>, u32),
    First(Box<SeqE>),
    /// leaf throughout seq
    Thru(u32, Box<SeqE>),
    /// consecutive repetition [*lo:hi], lo >= 1
    Rep(Box<SeqE>, u32, u32),
    /// match items (index into AssertDef::blocks) run at each match
    Match(Box<SeqE>, u32),
    /// assignments run when the sequence starts
    Init(u32, Box<SeqE>),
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
    /// p until q: strong, with; the clock of the operator
    Until(Box<PropE>, Box<PropE>, bool, bool, u32),
    Always(u32, u32, Box<PropE>, bool, u32),
    Eventually(u32, u32, Box<PropE>, bool, u32),
    Next(u32, Box<PropE>, bool, u32),
    /// assignments run when the property starts
    Init(u32, Box<PropE>),
    /// abort operators (16.12.14): condition leaf, property, accept (else
    /// reject), synchronous (checked at clock ticks only)
    Abort(u32, Box<PropE>, bool, bool),
}

/// a sequence match item (IEEE 1800-2017 16.10, 16.11)
#[derive(Debug, Clone)]
pub enum MatchItem {
    /// an assignment to a local variable (run at once)
    Assign(Stmt),
    /// a subroutine call (index into AssertDef::calls)
    Call(u32),
}

/// a subroutine call attached to a sequence: its arguments are evaluated at
/// the match (sampled values, local variables) into `args`' variables; the
/// call runs later, in the Reactive region, like an action block
#[derive(Debug, Clone)]
pub struct CallDef {
    pub args: Vec<(VarId, Expr)>,
    /// arguments that are whole unpacked arrays, containers or class
    /// handles: the variable and the assignment that copies the argument
    /// into it at the match
    pub aggs: Vec<(VarId, Stmt)>,
    pub stmt: Stmt,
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
    /// the clocks of the assertion (clock ids): a sequence or property
    /// clocked by several of them (16.13) refers to them by their index
    /// in this list
    pub clocks: Vec<u32>,
    /// the clocks (bits of indices into `clocks`) at whose ticks attempts
    /// start
    pub start: u64,
    /// per leaf: the clock (index into `clocks`) at whose ticks it is
    /// evaluated
    pub leaf_clk: Vec<u32>,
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
    /// `expect` whose action block has timing controls: the waiting process
    /// runs it (`done` is set to 1 on success, 2 on failure, 3 otherwise)
    pub proc_actions: bool,
    /// a tracked sequence whose `.triggered` is read in procedural code:
    /// incremented at the start of the time step after a match (the
    /// triggered state ended)
    pub end: Option<VarId>,
    /// a tracked sequence some of whose arguments read local variables of
    /// the assertion that reads its `.triggered`: the condition a matched
    /// thread (its local variables loaded) must meet with the values of
    /// those local variables where `.triggered` is read
    pub pcond: Option<Expr>,
    /// local variables (16.10): every thread of an attempt carries its own
    /// copy of their values (a valuation); the variables only hold a
    /// valuation while a leaf or match item is evaluated
    pub locals: Vec<VarId>,
    /// match item and initialization blocks
    pub blocks: Vec<Vec<MatchItem>>,
    pub calls: Vec<CallDef>,
    /// per `and` / `intersect`: the local variables (indices into `locals`)
    /// whose value after the match comes from the right operand
    pub merges: Vec<Vec<u32>>,
    /// sampled value functions of expressions reading local variables
    pub hist: Vec<HistDef>,
}

/// A sampled value function (`$past`, `$rose`, ...) applied to an expression
/// that reads local variables (16.10): the values the expression had at the
/// previous clock ticks of the thread are kept in hidden local variables of
/// the thread. At each tick a thread goes on to the next one, the value of
/// the expression (with the thread's local variables as they are at the end
/// of the tick and the sampled values of the tick) is shifted in, if the
/// gating condition holds. Before the thread's first tick the history holds
/// the value of the expression at time 0 with the local variables at their
/// initial values.
#[derive(Debug, Clone)]
pub struct HistDef {
    pub e: Expr,
    pub gate: Option<Expr>,
    /// the hidden variables (indices into `locals`) holding the values at
    /// the previous tick, the one before, ...
    pub slots: Vec<u32>,
    /// a clocking event of its own: at each of its ticks the histories of
    /// all the pending threads of the assertion move (with the threads'
    /// local variables as they are then); None: the thread's own ticks
    pub clock: Option<u32>,
    /// a whole unpacked array, container or class handle (`e` is unused):
    /// the statements that shift the history variables and that initialize
    /// them, run on the thread's local variables
    pub agg: Option<(Stmt, Stmt)>,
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
    /// variables of procedures that `$sampled` reads with their current
    /// values (16.5.1)
    pub current: Vec<VarId>,
}

impl SvaDesign {
    pub fn is_empty(&self) -> bool {
        self.asserts.is_empty() && self.samplers.is_empty() && self.extra_sampled.is_empty()
    }
}

// ------------------------------------------------------------------ hash-consed terms
//
// Local variables: a term is stepped with a valuation (an interned vector of
// local variable values; 0 is the empty valuation of assertions without
// local variables). A step returns a *closed* residual, whose own steps do
// not depend on the valuation they are given: the valuation a thread needs
// later is stored in the term (`With`), and matches carry the valuations of
// the threads that matched. Residuals are stepped with valuation 0.

const DEAD: u32 = u32::MAX;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum S {
    True(u32),
    Bool(u32),
    Then(u32, u32, u32, u32, u32),
    Delay(u32, u32, u32, u32),
    Or(Vec<u32>),
    And(u32, u32, u32),
    Inter(u32, u32, u32),
    First(u32),
    Thru(u32, u32),
    /// residual of throughout: the leaf is evaluated with the valuation
    /// given (the one at the start), the residual sequence is closed
    ThruR(u32, u32),
    Rep(u32, u32, u32),
    /// step the term with this valuation
    With(u32, u32),
    /// `and` whose operand matched with valuation .0 and whose other
    /// operand's residual .1 runs on: merge descriptor, matched operand is
    /// the left one
    AndW(u32, u32, u32, bool),
    Match(u32, u32),
    Init(u32, u32),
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
    Until(u32, u32, bool, bool, u32),
    Always(u32, u32, u32, bool, u32),
    Eventually(u32, u32, u32, bool, u32),
    Next(u32, u32, bool, u32),
    With(u32, u32),
    Init(u32, u32),
    /// condition leaf, property (residual), accept, synchronous
    Abort(u32, u32, bool, bool),
}

/// result of a property step: true (nonvacuous?), false, pending residual
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PR {
    T(bool),
    F,
    Pend(u32),
}

/// a subroutine call of a match item: call index, argument values
type PendCall = (u32, Rc<[V]>);

/// evaluation of the leaves and match items of one assertion at a tick
trait SEval {
    fn leaf(&mut self, l: u32, vals: &[V]) -> bool;
    /// run a block of match items on a valuation: the new valuation; the
    /// subroutine calls go to `calls`
    fn items(&mut self, blk: u32, vals: &[V], calls: &mut Vec<PendCall>) -> Vec<V>;
    /// a thread goes on to the next tick: the valuation with the histories
    /// of the sampled value functions of local variables shifted
    fn advance(&mut self, vals: &[V]) -> Vec<V>;
}

#[derive(Default)]
struct Arena {
    s: Vec<S>,
    s_ix: FxMap<S, u32>,
    p: Vec<P>,
    p_ix: FxMap<P, u32>,
    /// valuations (0: empty)
    vals: Vec<Rc<[V]>>,
    vals_ix: FxMap<Rc<[V]>, u32>,
    /// sets of matching valuations (0: no match, 1: the empty valuation)
    msets: Vec<Rc<[u32]>>,
    ms_ix: FxMap<Rc<[u32]>, u32>,
    /// merge descriptors of the assertion
    merges: Vec<Vec<u32>>,
    /// per-tick memo of steps with valuation 0, valid when the stamp equals
    /// `stamp`: residual, matches
    s_memo: Vec<(u32, u32, u32)>,
    p_memo: Vec<(u32, PR)>,
    /// the range of subroutine calls made by the memoized steps (only kept
    /// when the assertion has match items with calls)
    s_memo_log: Vec<(u32, u32)>,
    p_memo_log: Vec<(u32, u32)>,
    has_calls: bool,
    /// the assertion has sampled value functions of local variables:
    /// valuations are advanced when a thread goes on to the next tick
    has_hist: bool,
    adv_memo: FxMap<u32, u32>,
    /// per-tick memo of steps with other valuations
    s_memo_v: FxMap<(u32, u32), (u32, u32, u32, u32)>,
    p_memo_v: FxMap<(u32, u32), (PR, u32, u32)>,
    items_memo: FxMap<(u32, u32), (u32, u32, u32)>,
    /// leaf values of the current tick (stamp, value)
    leaf: Vec<(u32, bool)>,
    leaf_v: FxMap<(u32, u32), bool>,
    /// Multiply-clocked assertions (16.13): the clock (index into the
    /// assertion's clocks) of each leaf, and the clocks that ticked at the
    /// current step (bits). The assertion is stepped at every tick of any of
    /// its clocks; a term clocked by a clock that did not tick waits
    /// unchanged. A singly clocked assertion always has tick 1.
    lclk: Vec<u32>,
    tick: u64,
    /// subroutine calls of the current tick; a memoized step that is
    /// reused repeats its calls (each thread runs them)
    log: Vec<PendCall>,
    stamp: u32,
}

impl Arena {
    fn new(merges: Vec<Vec<u32>>, has_calls: bool, has_hist: bool, lclk: Vec<u32>) -> Arena {
        let mut a = Arena { merges, has_calls, has_hist, lclk, tick: 1, ..Default::default() };
        a.val(Vec::new());
        a.mset(Vec::new());
        a.mset(vec![0]);
        a
    }

    /// did clock c tick at the current step
    #[inline]
    fn on(&self, c: u32) -> bool {
        self.tick >> c & 1 != 0
    }

    fn val(&mut self, v: Vec<V>) -> u32 {
        let v: Rc<[V]> = v.into();
        if let Some(&id) = self.vals_ix.get(&v) {
            return id;
        }
        let id = self.vals.len() as u32;
        self.vals.push(v.clone());
        self.vals_ix.insert(v, id);
        id
    }

    fn mset(&mut self, mut v: Vec<u32>) -> u32 {
        v.sort_unstable();
        v.dedup();
        let v: Rc<[u32]> = v.into();
        if let Some(&id) = self.ms_ix.get(&v) {
            return id;
        }
        let id = self.msets.len() as u32;
        self.msets.push(v.clone());
        self.ms_ix.insert(v, id);
        id
    }

    fn one(&mut self, v: u32) -> u32 {
        if v == 0 {
            1
        } else {
            self.mset(vec![v])
        }
    }

    fn munion(&mut self, a: u32, b: u32) -> u32 {
        if a == 0 || a == b {
            b
        } else if b == 0 {
            a
        } else {
            let mut v = self.msets[a as usize].to_vec();
            v.extend(self.msets[b as usize].iter().copied());
            self.mset(v)
        }
    }

    fn mlist(&self, m: u32) -> Rc<[u32]> {
        self.msets[m as usize].clone()
    }

    /// valuation after `and`/`intersect`: the left operand's values, with
    /// those of the variables listed in the descriptor taken from the right
    fn merge(&mut self, l: u32, r: u32, mid: u32) -> u32 {
        let list = &self.merges[mid as usize];
        if list.is_empty() || l == r {
            return l;
        }
        let mut v = self.vals[l as usize].to_vec();
        let rv = &self.vals[r as usize];
        for &i in list {
            v[i as usize] = rv[i as usize].clone();
        }
        self.val(v)
    }

    /// matches of `and`/`intersect` when both operands match at this tick
    fn merge_all(&mut self, ma: u32, mb: u32, mid: u32) -> u32 {
        if ma == 0 || mb == 0 {
            return 0;
        }
        if mid == NOM {
            return ma;
        }
        let (la, lb) = (self.mlist(ma), self.mlist(mb));
        let mut out = Vec::with_capacity(la.len() * lb.len());
        for &x in la.iter() {
            for &y in lb.iter() {
                out.push(self.merge(x, y, mid));
            }
        }
        self.mset(out)
    }

    fn ms(&mut self, s: S) -> u32 {
        // normalizations
        let s = match s {
            S::Delay(0, 0, b, _) => return b,
            S::With(_, DEAD) => return DEAD,
            S::With(0, x) => return x,
            S::With(v, x) => match &self.s[x as usize] {
                S::With(..) => return x,
                _ => S::With(v, x),
            },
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
            S::And(a, b, NOM) if a > b => S::And(b, a, NOM),
            S::Inter(a, b, NOM) if a > b => S::Inter(b, a, NOM),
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

    fn with(&mut self, v: u32, x: u32) -> u32 {
        self.ms(S::With(v, x))
    }

    fn mp(&mut self, p: P) -> u32 {
        let p = match p {
            P::With(0, x) => return x,
            P::With(v, x) => match &self.p[x as usize] {
                P::With(..) => return x,
                _ => P::With(v, x),
            },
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

    fn pwith(&mut self, v: u32, x: u32) -> u32 {
        self.mp(P::With(v, x))
    }

    fn build_s(&mut self, e: &SeqE) -> u32 {
        let s = match e {
            SeqE::True(c) => S::True(*c),
            SeqE::Bool(l) => S::Bool(*l),
            SeqE::Then(a, lo, hi, b, c) => {
                let (a, b) = (self.build_s(a), self.build_s(b));
                S::Then(a, *lo, *hi, b, *c)
            }
            SeqE::Delay(lo, hi, b, c) => {
                let b = self.build_s(b);
                if *lo == 0 && *hi == 0 {
                    return b;
                }
                S::Delay(*lo, *hi, b, *c)
            }
            SeqE::Or(l) => {
                let v = l.iter().map(|x| self.build_s(x)).collect();
                S::Or(v)
            }
            SeqE::And(a, b, m) => {
                let (a, b) = (self.build_s(a), self.build_s(b));
                S::And(a, b, *m)
            }
            SeqE::Inter(a, b, m) => {
                let (a, b) = (self.build_s(a), self.build_s(b));
                S::Inter(a, b, *m)
            }
            SeqE::First(a) => S::First(self.build_s(a)),
            SeqE::Thru(l, a) => S::Thru(*l, self.build_s(a)),
            SeqE::Rep(a, lo, hi) => S::Rep(self.build_s(a), *lo, *hi),
            SeqE::Match(a, b) => S::Match(self.build_s(a), *b),
            SeqE::Init(b, a) => S::Init(*b, self.build_s(a)),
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
            PropE::Until(a, b, s, w, c) => {
                let (a, b) = (self.build_p(a), self.build_p(b));
                P::Until(a, b, *s, *w, *c)
            }
            PropE::Always(lo, hi, a, s, c) => P::Always(*lo, *hi, self.build_p(a), *s, *c),
            PropE::Eventually(lo, hi, a, s, c) => P::Eventually(*lo, *hi, self.build_p(a), *s, *c),
            PropE::Next(n, a, s, c) => P::Next(*n, self.build_p(a), *s, *c),
            PropE::Init(b, a) => P::Init(*b, self.build_p(a)),
            PropE::Abort(l, a, acc, sync) => P::Abort(*l, self.build_p(a), *acc, *sync),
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
        if self.vals.len() > 1 || !self.items_memo.is_empty() {
            self.s_memo_v.clear();
            self.p_memo_v.clear();
            self.items_memo.clear();
            self.leaf_v.clear();
            self.adv_memo.clear();
        }
        self.log.clear();
    }

    fn replay(&mut self, lo: u32, hi: u32) {
        for i in lo..hi {
            let c = self.log[i as usize].clone();
            self.log.push(c);
        }
    }

    fn leaf(&mut self, l: u32, v: u32, ev: &mut dyn SEval) -> bool {
        if v != 0 {
            if let Some(&b) = self.leaf_v.get(&(l, v)) {
                return b;
            }
            let vals = self.vals[v as usize].clone();
            let b = ev.leaf(l, &vals);
            self.leaf_v.insert((l, v), b);
            return b;
        }
        let (st, x) = self.leaf[l as usize];
        if st == self.stamp {
            return x;
        }
        let b = ev.leaf(l, &[]);
        self.leaf[l as usize] = (self.stamp, b);
        b
    }

    /// run a block of match items on valuation v
    fn items(&mut self, blk: u32, v: u32, ev: &mut dyn SEval) -> u32 {
        if let Some(&(r, lo, hi)) = self.items_memo.get(&(blk, v)) {
            self.replay(lo, hi);
            return r;
        }
        let lo = self.log.len() as u32;
        let vals = self.vals[v as usize].clone();
        let out = ev.items(blk, &vals, &mut self.log);
        let r = self.val(out);
        self.items_memo.insert((blk, v), (r, lo, self.log.len() as u32));
        r
    }

    /// the valuation of a thread with valuation v at the next tick
    #[inline]
    fn adv(&mut self, v: u32, ev: &mut dyn SEval) -> u32 {
        if !self.has_hist || v == 0 {
            return v;
        }
        self.adv_slow(v, ev)
    }

    fn adv_slow(&mut self, v: u32, ev: &mut dyn SEval) -> u32 {
        if let Some(&r) = self.adv_memo.get(&v) {
            return r;
        }
        let vals = self.vals[v as usize].clone();
        let out = ev.advance(&vals);
        let r = self.val(out);
        self.adv_memo.insert(v, r);
        r
    }

    /// start b lo..hi ticks of clock c from now (a tick of c), with
    /// valuation v
    fn step_delay(&mut self, lo: u32, hi: u32, b: u32, c: u32, v: u32, ev: &mut dyn SEval) -> (u32, u32) {
        let (mut r, mut m) = (DEAD, 0);
        if lo == 0 {
            (r, m) = self.step_s(b, v, ev);
        }
        if hi > 0 {
            let d = self.ms(S::Delay(lo.saturating_sub(1), dec(hi), b, c));
            let v = self.adv(v, ev);
            let d = self.with(v, d);
            r = self.or2(r, d);
        }
        (r, m)
    }

    /// consume the current tick with valuation v: (closed residual starting
    /// next tick, valuations of the matches ending now)
    fn step_s(&mut self, id: u32, v: u32, ev: &mut dyn SEval) -> (u32, u32) {
        if id == DEAD {
            return (DEAD, 0);
        }
        if v == 0 {
            if let Some(&(st, r, m)) = self.s_memo.get(id as usize) {
                if st == self.stamp {
                    if self.has_calls {
                        let (lo, hi) = self.s_memo_log[id as usize];
                        self.replay(lo, hi);
                    }
                    return (r, m);
                }
            }
        } else if let Some(&(r, m, lo, hi)) = self.s_memo_v.get(&(id, v)) {
            self.replay(lo, hi);
            return (r, m);
        }
        let log0 = self.log.len() as u32;
        let node = match &self.s[id as usize] {
            S::Or(_) => S::Or(Vec::new()),
            n => n.clone(),
        };
        let r = match node {
            // a term of a clock that did not tick waits (16.13)
            S::True(c) | S::Delay(_, _, _, c) if !self.on(c) => (self.with(v, id), 0),
            S::Bool(l) | S::Thru(l, _) | S::ThruR(l, _) if !self.on(self.lclk[l as usize]) => (self.with(v, id), 0),
            S::True(_) => (DEAD, self.one(v)),
            S::Bool(l) => {
                let m = if self.leaf(l, v, ev) { self.one(v) } else { 0 };
                (DEAD, m)
            }
            S::Then(a, lo, hi, b, c) => {
                let (ra, ma) = self.step_s(a, v, ev);
                let mut r = DEAD;
                let mut m = 0;
                if ra != DEAD {
                    r = self.ms(S::Then(ra, lo, hi, b, c));
                }
                if ma == 1 {
                    // the common case: one match, no local variables
                    let (rd, md) = self.step_delay(lo, hi, b, c, 0, ev);
                    r = self.or2(r, rd);
                    m = md;
                } else if ma != 0 {
                    for &mv in self.mlist(ma).iter() {
                        let (rd, md) = self.step_delay(lo, hi, b, c, mv, ev);
                        r = self.or2(r, rd);
                        m = self.munion(m, md);
                    }
                }
                (r, m)
            }
            S::Delay(lo, hi, b, c) => self.step_delay(lo, hi, b, c, v, ev),
            S::Or(_) => {
                let n = match &self.s[id as usize] {
                    S::Or(l) => l.len(),
                    _ => 0,
                };
                let mut res = Vec::with_capacity(n);
                let mut m = 0;
                for i in 0..n {
                    let x = match &self.s[id as usize] {
                        S::Or(l) => l[i],
                        _ => DEAD,
                    };
                    let (r, mx) = self.step_s(x, v, ev);
                    if r != DEAD {
                        res.push(r);
                    }
                    m = self.munion(m, mx);
                }
                let r = match res.len() {
                    0 => DEAD,
                    1 => res[0],
                    2 => self.or2(res[0], res[1]),
                    _ => self.ms(S::Or(res)),
                };
                (r, m)
            }
            S::And(a, b, mid) => {
                let (ra, ma) = self.step_s(a, v, ev);
                let (rb, mb) = self.step_s(b, v, ev);
                let mut res = Vec::new();
                if ra != DEAD && rb != DEAD {
                    res.push(self.ms(S::And(ra, rb, mid)));
                }
                if mid == NOM {
                    if ma != 0 {
                        res.push(rb);
                    }
                    if mb != 0 {
                        res.push(ra);
                    }
                } else {
                    if rb != DEAD {
                        for &x in self.mlist(ma).iter() {
                            let x = self.adv(x, ev);
                            res.push(self.ms(S::AndW(x, rb, mid, true)));
                        }
                    }
                    if ra != DEAD {
                        for &y in self.mlist(mb).iter() {
                            let y = self.adv(y, ev);
                            res.push(self.ms(S::AndW(y, ra, mid, false)));
                        }
                    }
                }
                let m = self.merge_all(ma, mb, mid);
                (self.ms(S::Or(res)), m)
            }
            S::AndW(x, rb, mid, left) => {
                let (r, mb) = self.step_s(rb, 0, ev);
                let res = if r == DEAD {
                    DEAD
                } else {
                    let x2 = self.adv(x, ev);
                    self.ms(S::AndW(x2, r, mid, left))
                };
                let mut out = Vec::new();
                for &y in self.mlist(mb).iter() {
                    out.push(if left { self.merge(x, y, mid) } else { self.merge(y, x, mid) });
                }
                (res, self.mset(out))
            }
            S::Inter(a, b, mid) => {
                let (ra, ma) = self.step_s(a, v, ev);
                let (rb, mb) = self.step_s(b, v, ev);
                let r = if ra != DEAD && rb != DEAD { self.ms(S::Inter(ra, rb, mid)) } else { DEAD };
                (r, self.merge_all(ma, mb, mid))
            }
            S::First(a) => {
                let (ra, ma) = self.step_s(a, v, ev);
                if ma != 0 {
                    (DEAD, ma)
                } else if ra == DEAD {
                    (DEAD, 0)
                } else {
                    (self.ms(S::First(ra)), 0)
                }
            }
            S::Thru(l, a) | S::ThruR(l, a) => {
                if !self.leaf(l, v, ev) {
                    (DEAD, 0)
                } else {
                    let resid = matches!(node, S::ThruR(..));
                    let (ra, ma) = self.step_s(a, if resid { 0 } else { v }, ev);
                    let r = if ra == DEAD {
                        DEAD
                    } else {
                        let t = self.ms(S::ThruR(l, ra));
                        let v = self.adv(v, ev);
                        self.with(v, t)
                    };
                    (r, ma)
                }
            }
            S::Rep(a, lo, hi) => {
                let (ra, ma) = self.step_s(a, v, ev);
                let mut res = Vec::new();
                let mut m = 0;
                let next = if hi > 1 { Some(self.ms(S::Rep(a, lo.saturating_sub(1).max(1), dec(hi)))) } else { None };
                if ra != DEAD {
                    if let Some(n) = next {
                        // ##1: the clock is not used
                        res.push(self.ms(S::Then(ra, 1, 1, n, 0)));
                    }
                    if lo <= 1 {
                        res.push(ra);
                    }
                }
                if ma != 0 {
                    if lo <= 1 {
                        m = ma;
                    }
                    if let Some(n) = next {
                        for &x in self.mlist(ma).iter() {
                            let x = self.adv(x, ev);
                            res.push(self.with(x, n));
                        }
                    }
                }
                (self.ms(S::Or(res)), m)
            }
            S::With(w, x) => self.step_s(x, w, ev),
            S::Match(a, blk) => {
                let (ra, ma) = self.step_s(a, v, ev);
                let r = if ra == DEAD { DEAD } else { self.ms(S::Match(ra, blk)) };
                let mut out = Vec::new();
                for &x in self.mlist(ma).iter() {
                    out.push(self.items(blk, x, ev));
                }
                (r, self.mset(out))
            }
            S::Init(blk, a) => {
                let v2 = self.items(blk, v, ev);
                self.step_s(a, v2, ev)
            }
        };
        let log1 = self.log.len() as u32;
        if v == 0 {
            if self.s_memo.len() <= id as usize {
                self.s_memo.resize(self.s.len().max(id as usize + 1), (0, 0, 0));
            }
            self.s_memo[id as usize] = (self.stamp, r.0, r.1);
            if self.has_calls {
                if self.s_memo_log.len() <= id as usize {
                    self.s_memo_log.resize(self.s.len().max(id as usize + 1), (0, 0));
                }
                self.s_memo_log[id as usize] = (log0, log1);
            }
        } else {
            self.s_memo_v.insert((id, v), (r.0, r.1, log0, log1));
        }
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

    fn step_p(&mut self, id: u32, v: u32, ev: &mut dyn SEval) -> PR {
        if v == 0 {
            if let Some(&(st, r)) = self.p_memo.get(id as usize) {
                if st == self.stamp {
                    if self.has_calls {
                        let (lo, hi) = self.p_memo_log[id as usize];
                        self.replay(lo, hi);
                    }
                    return r;
                }
            }
        } else if let Some(&(r, lo, hi)) = self.p_memo_v.get(&(id, v)) {
            self.replay(lo, hi);
            return r;
        }
        let log0 = self.log.len() as u32;
        let r = match self.p[id as usize].clone() {
            // an operator of a clock that did not tick waits (16.13)
            P::Until(.., c) | P::Always(.., c) | P::Eventually(.., c) | P::Next(.., c) if !self.on(c) => PR::Pend(self.pwith(v, id)),
            P::If(l, ..) if !self.on(self.lclk[l as usize]) => PR::Pend(self.pwith(v, id)),
            P::Seq(s, strong) => {
                let (r, m) = self.step_s(s, v, ev);
                if m != 0 {
                    PR::T(true)
                } else if r == DEAD {
                    PR::F
                } else {
                    PR::Pend(self.mp(P::Seq(r, strong)))
                }
            }
            P::Not(a) => match self.step_p(a, v, ev) {
                PR::T(_) => PR::F,
                PR::F => PR::T(true),
                PR::Pend(q) => PR::Pend(self.mp(P::Not(q))),
            },
            P::And(a, b) => {
                let x = self.step_p(a, v, ev);
                let y = self.step_p(b, v, ev);
                self.and_r(x, y)
            }
            P::Or(a, b) => {
                let x = self.step_p(a, v, ev);
                let y = self.step_p(b, v, ev);
                self.or_r(x, y)
            }
            P::Imp(s, p, ov, nv) => {
                let (r, m) = self.step_s(s, v, ev);
                let ante = if r == DEAD { PR::T(nv || m != 0) } else { PR::Pend(self.mp(P::Imp(r, p, ov, nv || m != 0))) };
                if m != 0 {
                    // the consequent starts with the valuation of each match
                    let mut cons: Option<PR> = None;
                    for &x in self.mlist(m).iter() {
                        let c = if ov {
                            self.step_p(p, x, ev)
                        } else {
                            let x = self.adv(x, ev);
                            PR::Pend(self.pwith(x, p))
                        };
                        cons = Some(match cons {
                            None => c,
                            Some(o) => self.and_r(o, c),
                        });
                    }
                    match (ante, cons.unwrap_or(PR::T(true))) {
                        (PR::T(_), PR::T(_)) => PR::T(true),
                        (a, c) => self.and_r(a, c),
                    }
                } else {
                    ante
                }
            }
            P::If(l, a, b) => {
                if self.leaf(l, v, ev) {
                    self.step_p(a, v, ev)
                } else {
                    match b {
                        Some(b) => self.step_p(b, v, ev),
                        None => PR::T(false),
                    }
                }
            }
            P::Until(a, b, _strong, with, _) => {
                let rq = self.step_p(b, v, ev);
                let rp = self.step_p(a, v, ev);
                let va = self.adv(v, ev);
                let again = PR::Pend(self.pwith(va, id));
                if with {
                    let o = self.or_r(rq, again);
                    self.and_r(rp, o)
                } else {
                    let o = self.and_r(rp, again);
                    self.or_r(rq, o)
                }
            }
            P::Always(lo, hi, a, strong, c) => {
                let now = if lo == 0 { self.step_p(a, v, ev) } else { PR::T(false) };
                if hi == 0 {
                    now
                } else {
                    let n = self.mp(P::Always(lo.saturating_sub(1), dec(hi), a, strong, c));
                    let va = self.adv(v, ev);
                    let rest = PR::Pend(self.pwith(va, n));
                    self.and_r(now, rest)
                }
            }
            P::Eventually(lo, hi, a, strong, c) => {
                let now = if lo == 0 { self.step_p(a, v, ev) } else { PR::F };
                if hi == 0 {
                    now
                } else {
                    let n = self.mp(P::Eventually(lo.saturating_sub(1), dec(hi), a, strong, c));
                    let va = self.adv(v, ev);
                    let rest = PR::Pend(self.pwith(va, n));
                    self.or_r(now, rest)
                }
            }
            P::Next(n, a, strong, c) => {
                if n == 0 {
                    self.step_p(a, v, ev)
                } else {
                    let x = self.mp(P::Next(n - 1, a, strong, c));
                    let va = self.adv(v, ev);
                    PR::Pend(self.pwith(va, x))
                }
            }
            P::With(w, x) => self.step_p(x, w, ev),
            P::Abort(l, a, acc, sync) => {
                // the abort condition (sampled) at a tick of the evaluation,
                // including its first one, ends it: accepted or rejected;
                // otherwise the property goes on. A synchronous one is only
                // checked at the ticks of its clock.
                if (!sync || self.on(self.lclk[l as usize])) && self.leaf(l, v, ev) {
                    if acc { PR::T(self.nonvacuous(a)) } else { PR::F }
                } else {
                    match self.step_p(a, v, ev) {
                        PR::Pend(q) => PR::Pend(self.mp(P::Abort(l, q, acc, sync))),
                        r => r,
                    }
                }
            }
            P::Init(blk, a) => {
                let v2 = self.items(blk, v, ev);
                self.step_p(a, v2, ev)
            }
        };
        let log1 = self.log.len() as u32;
        if v == 0 {
            if self.p_memo.len() <= id as usize {
                self.p_memo.resize(self.p.len().max(id as usize + 1), (0, PR::F));
            }
            self.p_memo[id as usize] = (self.stamp, r);
            if self.has_calls {
                if self.p_memo_log.len() <= id as usize {
                    self.p_memo_log.resize(self.p.len().max(id as usize + 1), (0, 0));
                }
                self.p_memo_log[id as usize] = (log0, log1);
            }
        } else {
            self.p_memo_v.insert((id, v), (r, log0, log1));
        }
        r
    }

    /// Asynchronous abort conditions (accept_on / reject_on) of a pending
    /// property in a time step without a tick of its clock: the abort
    /// operators being evaluated (not those of property templates that have
    /// not started yet) whose condition holds end their evaluation.
    fn abort_p(&mut self, id: u32, v: u32, ev: &mut dyn SEval, memo: &mut FxMap<(u32, u32), PR>) -> PR {
        if let Some(&r) = memo.get(&(id, v)) {
            return r;
        }
        let r = match self.p[id as usize].clone() {
            P::Not(a) => match self.abort_p(a, v, ev, memo) {
                PR::T(_) => PR::F,
                PR::F => PR::T(true),
                PR::Pend(q) => PR::Pend(if q == a { id } else { self.mp(P::Not(q)) }),
            },
            P::And(a, b) => {
                let x = self.abort_p(a, v, ev, memo);
                let y = self.abort_p(b, v, ev, memo);
                self.and_r(x, y)
            }
            P::Or(a, b) => {
                let x = self.abort_p(a, v, ev, memo);
                let y = self.abort_p(b, v, ev, memo);
                self.or_r(x, y)
            }
            P::With(w, x) => match self.abort_p(x, w, ev, memo) {
                PR::Pend(q) => PR::Pend(if q == x { id } else { self.pwith(w, q) }),
                r => r,
            },
            P::Abort(l, a, acc, sync) => {
                if !sync && self.leaf(l, v, ev) {
                    if acc { PR::T(self.nonvacuous(a)) } else { PR::F }
                } else {
                    match self.abort_p(a, v, ev, memo) {
                        PR::Pend(q) => PR::Pend(if q == a { id } else { self.mp(P::Abort(l, q, acc, sync)) }),
                        r => r,
                    }
                }
            }
            _ => PR::Pend(id),
        };
        memo.insert((id, v), r);
        r
    }

    /// whether the evaluation of a property (pending or not started) is
    /// nonvacuous so far: an accepted abort operator is nonvacuous when the
    /// evaluation of its operand is (16.14.8); an implication only once its
    /// antecedent matched
    fn nonvacuous(&self, id: u32) -> bool {
        match &self.p[id as usize] {
            P::Imp(_, _, _, nv) => *nv,
            P::Not(a) | P::With(_, a) | P::Init(_, a) | P::Abort(_, a, _, _) => self.nonvacuous(*a),
            P::And(a, b) | P::Or(a, b) => self.nonvacuous(*a) || self.nonvacuous(*b),
            P::If(_, a, b) => self.nonvacuous(*a) || b.map(|b| self.nonvacuous(b)).unwrap_or(false),
            P::Seq(..) | P::Until(..) | P::Always(..) | P::Eventually(..) | P::Next(..) => true,
        }
    }

    /// whether a term holds an asynchronous abort operator
    fn has_async_abort(&self, id: u32) -> bool {
        match &self.p[id as usize] {
            P::Abort(_, _, _, false) => true,
            P::Not(a) | P::With(_, a) | P::Init(_, a) | P::Abort(_, a, _, _) | P::Always(_, _, a, _, _) | P::Eventually(_, _, a, _, _) | P::Next(_, a, _, _) => self.has_async_abort(*a),
            P::And(a, b) | P::Or(a, b) | P::Until(a, b, _, _, _) => self.has_async_abort(*a) || self.has_async_abort(*b),
            P::Imp(_, p, _, _) => self.has_async_abort(*p),
            P::If(_, a, b) => self.has_async_abort(*a) || b.map(|b| self.has_async_abort(b)).unwrap_or(false),
            P::Seq(..) => false,
        }
    }

    /// value of a pending property when the simulation ends: weak
    /// obligations hold, strong ones fail
    fn end_value(&self, id: u32) -> bool {
        match &self.p[id as usize] {
            P::Seq(_, strong) | P::Until(_, _, strong, _, _) | P::Always(_, _, _, strong, _) | P::Eventually(_, _, _, strong, _) | P::Next(_, _, strong, _) => !strong,
            P::Not(a) => !self.end_value(*a),
            P::And(a, b) => self.end_value(*a) && self.end_value(*b),
            P::Or(a, b) => self.end_value(*a) || self.end_value(*b),
            P::With(_, a) | P::Init(_, a) | P::Abort(_, a, _, _) => self.end_value(*a),
            P::Imp(..) | P::If(..) => true,
        }
    }

    fn size(&self) -> usize {
        self.s.len() + self.p.len() + self.vals.len() + self.msets.len()
    }

    /// Copy the terms reachable from `roots` (property ids) and `sroots`
    /// (sequence ids) and the valuations `vroots` into a fresh arena: terms
    /// with local variable values accumulate as the simulation runs.
    fn compact(&mut self, roots: &mut [&mut u32], sroots: &mut [&mut u32], vroots: &mut [&mut u32]) {
        let mut n = Arena::new(std::mem::take(&mut self.merges), self.has_calls, self.has_hist, std::mem::take(&mut self.lclk));
        n.tick = self.tick;
        let mut cp = Copier { s: FxMap::default(), p: FxMap::default(), v: FxMap::default() };
        for r in roots.iter_mut() {
            **r = cp.p(self, &mut n, **r);
        }
        for r in sroots.iter_mut() {
            **r = cp.s(self, &mut n, **r);
        }
        for r in vroots.iter_mut() {
            **r = cp.v(self, &mut n, **r);
        }
        n.stamp = self.stamp.wrapping_add(1).max(1);
        *self = n;
    }
}

struct Copier {
    s: FxMap<u32, u32>,
    p: FxMap<u32, u32>,
    v: FxMap<u32, u32>,
}

impl Copier {
    fn v(&mut self, o: &Arena, n: &mut Arena, id: u32) -> u32 {
        if id == 0 {
            return 0;
        }
        if let Some(&x) = self.v.get(&id) {
            return x;
        }
        let x = n.val(o.vals[id as usize].to_vec());
        self.v.insert(id, x);
        x
    }

    fn s(&mut self, o: &Arena, n: &mut Arena, id: u32) -> u32 {
        if id == DEAD {
            return DEAD;
        }
        if let Some(&x) = self.s.get(&id) {
            return x;
        }
        let t = match o.s[id as usize].clone() {
            S::True(c) => S::True(c),
            S::Bool(l) => S::Bool(l),
            S::Then(a, lo, hi, b, c) => S::Then(self.s(o, n, a), lo, hi, self.s(o, n, b), c),
            S::Delay(lo, hi, b, c) => S::Delay(lo, hi, self.s(o, n, b), c),
            S::Or(l) => S::Or(l.iter().map(|&x| self.s(o, n, x)).collect()),
            S::And(a, b, m) => S::And(self.s(o, n, a), self.s(o, n, b), m),
            S::Inter(a, b, m) => S::Inter(self.s(o, n, a), self.s(o, n, b), m),
            S::First(a) => S::First(self.s(o, n, a)),
            S::Thru(l, a) => S::Thru(l, self.s(o, n, a)),
            S::ThruR(l, a) => S::ThruR(l, self.s(o, n, a)),
            S::Rep(a, lo, hi) => S::Rep(self.s(o, n, a), lo, hi),
            S::With(v, a) => S::With(self.v(o, n, v), self.s(o, n, a)),
            S::AndW(v, a, m, l) => S::AndW(self.v(o, n, v), self.s(o, n, a), m, l),
            S::Match(a, b) => S::Match(self.s(o, n, a), b),
            S::Init(b, a) => S::Init(b, self.s(o, n, a)),
        };
        let x = n.ms(t);
        self.s.insert(id, x);
        x
    }

    fn p(&mut self, o: &Arena, n: &mut Arena, id: u32) -> u32 {
        if let Some(&x) = self.p.get(&id) {
            return x;
        }
        let t = match o.p[id as usize].clone() {
            P::Seq(s, st) => P::Seq(self.s(o, n, s), st),
            P::Not(a) => P::Not(self.p(o, n, a)),
            P::And(a, b) => P::And(self.p(o, n, a), self.p(o, n, b)),
            P::Or(a, b) => P::Or(self.p(o, n, a), self.p(o, n, b)),
            P::Imp(s, p, ov, nv) => P::Imp(self.s(o, n, s), self.p(o, n, p), ov, nv),
            P::If(l, a, b) => P::If(l, self.p(o, n, a), b.map(|b| self.p(o, n, b))),
            P::Until(a, b, s, w, c) => P::Until(self.p(o, n, a), self.p(o, n, b), s, w, c),
            P::Always(lo, hi, a, s, c) => P::Always(lo, hi, self.p(o, n, a), s, c),
            P::Eventually(lo, hi, a, s, c) => P::Eventually(lo, hi, self.p(o, n, a), s, c),
            P::Next(k, a, s, c) => P::Next(k, self.p(o, n, a), s, c),
            P::With(v, a) => P::With(self.v(o, n, v), self.p(o, n, a)),
            P::Init(b, a) => P::Init(b, self.p(o, n, a)),
            P::Abort(l, a, acc, sync) => P::Abort(l, self.p(o, n, a), acc, sync),
        };
        let x = n.mp(t);
        self.p.insert(id, x);
        x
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
    /// initial valuation of the local variables
    v0: u32,
    /// arena size that triggers the next compaction
    gc_at: usize,
    /// the property has an asynchronous abort operator (accept_on, reject_on)
    async_abort: bool,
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
    /// per sequence tracker with a `pcond`: the layout of its valuations
    /// and the valuations of the threads that matched at its last match
    pmatch: Vec<Option<(Rc<Layout>, Vec<Rc<[V]>>)>>,
    /// per clock: the time of its last tick, and of the last tick before
    /// the current time (for `.matched`, 16.13.5)
    last_tick: Vec<Option<u64>>,
    prev_tick: Vec<Option<u64>>,
}

pub struct Sva {
    sampled: Sampled,
    rts: Vec<ARt>,
    /// per assertion: the layout of its valuations
    lays: Vec<Rc<Layout>>,
    ticked: Vec<bool>,
    any_tick: bool,
    /// assertions stepped in the current Observed region (by index)
    stepped: Vec<bool>,
    todo: Vec<usize>,
    /// assertion indices per clock, sequence trackers first
    by_clock: Vec<Vec<usize>>,
    samplers_by_clock: Vec<Vec<usize>>,
    /// assertions with a disable condition and pending attempts
    watch_disable: bool,
    /// assertions with asynchronous abort operators: any, and whether one
    /// has pending attempts
    has_abort: bool,
    watch_abort: bool,
    has_disable: bool,
    /// procedural assertions reached since their last clock tick
    /// (an attempt starts at the assertion's next clock tick, which for a
    /// contextually clocked assertion is the current time slot)
    queued: Vec<bool>,
    /// buffers reused across ticks
    next: Vec<(u32, Vec<u64>)>,
    ix: FxMap<u32, usize>,
    actions: Vec<Action>,
    /// subroutine calls of match items to run (assertion, call, arguments)
    calls: Vec<(usize, u32, Rc<[V]>)>,
    /// assertions with sampled value functions of local variables with a
    /// clocking event of their own
    own_hist: Vec<usize>,
    /// sequence trackers with an `end` variable that matched in the
    /// current time step
    ending: Vec<usize>,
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
            for it in a.blocks.iter().flatten() {
                if let MatchItem::Assign(st) = it {
                    stmt_reads(st, &mut reads, &d);
                }
            }
            for c in &a.calls {
                for (_, e) in &c.args {
                    expr_reads(e, &mut reads, &d);
                }
                for (_, st) in &c.aggs {
                    stmt_reads(st, &mut reads, &d);
                }
            }
        }
        for s in &sd.samplers {
            expr_reads(&s.e, &mut reads, &d);
            if let Some(g) = &s.gate {
                expr_reads(g, &mut reads, &d);
            }
        }
        for h in sd.asserts.iter().flat_map(|a| &a.hist) {
            expr_reads(&h.e, &mut reads, &d);
            if let Some(g) = &h.gate {
                expr_reads(g, &mut reads, &d);
            }
            if let Some((sh, init)) = &h.agg {
                stmt_reads(sh, &mut reads, &d);
                stmt_reads(init, &mut reads, &d);
            }
        }
        let of_asserts: std::collections::HashSet<VarId> = reads.iter().map(|s| s.var).collect();
        for e in &sd.extra_sampled {
            expr_reads(e, &mut reads, &d);
        }
        reads.retain(|s| of_asserts.contains(&s.var) || !sd.current.contains(&s.var));
        // local variables hold valuations, not sampled values
        let mut lv = vec![false; d.vars.len()];
        for a in &sd.asserts {
            for &v in &a.locals {
                lv[v as usize] = true;
            }
            for c in &a.calls {
                for v in c.args.iter().map(|a| a.0).chain(c.aggs.iter().map(|a| a.0)) {
                    lv[v as usize] = true;
                }
            }
        }
        let mut vars: Vec<VarId> = reads.iter().map(|s| s.var).filter(|&v| !lv[v as usize]).collect();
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
            sampled: Sampled { snap, hist: Vec::new(), trig: vec![None; sd.asserts.len()], pmatch: vec![None; sd.asserts.len()], last_tick: vec![None; sd.clocks.len()], prev_tick: vec![None; sd.clocks.len()] },
            rts: Vec::new(),
            lays: Vec::new(),
            ticked: vec![false; sd.clocks.len()],
            any_tick: false,
            stepped: vec![false; sd.asserts.len()],
            todo: Vec::new(),
            by_clock: vec![Vec::new(); sd.clocks.len()],
            samplers_by_clock: vec![Vec::new(); sd.clocks.len()],
            watch_disable: false,
            has_abort: false,
            watch_abort: false,
            has_disable: sd.asserts.iter().any(|a| a.disable.is_some()),
            queued: vec![false; sd.asserts.len()],
            next: Vec::new(),
            ix: FxMap::default(),
            actions: Vec::new(),
            calls: Vec::new(),
            ending: Vec::new(),
            own_hist: sd.asserts.iter().enumerate().filter(|(_, a)| a.hist.iter().any(|h| h.clock.is_some())).map(|(i, _)| i).collect(),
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
        for a in &sd.asserts {
            let (lay, merges) = Layout::new(a, &d);
            let mut arena = Arena::new(merges, !a.calls.is_empty(), !a.hist.is_empty(), a.leaf_clk.clone());
            let root = arena.build_p(&a.prop);
            let track_root = match &a.prop {
                PropE::Seq(s, _) if a.kind == AKind::Track => arena.build_s(s),
                _ => DEAD,
            };
            // the initial valuation is set by `init_locals`
            let gc_at = arena.size() + 4096;
            let async_abort = arena.has_async_abort(root);
            sva.has_abort |= async_abort;
            sva.rts.push(ARt { arena, root, attempts: Vec::new(), enabled: true, locked: false, pass_nv: true, pass_v: true, fail_on: true, counts: Counts::default(), track: DEAD, track_root, v0: 0, gc_at, async_abort });
            let lay = Rc::new(lay);
            if a.pcond.is_some() {
                sva.sampled.pmatch[sva.lays.len()] = Some((lay.clone(), Vec::new()));
            }
            sva.lays.push(lay);
        }
        for kind_first in [true, false] {
            for (i, a) in sd.asserts.iter().enumerate() {
                if (a.kind == AKind::Track) == kind_first {
                    for &c in &a.clocks {
                        sva.by_clock[c as usize].push(i);
                    }
                }
            }
        }
        Some(Box::new(sva))
    }

    pub fn wants_observed(&self) -> bool {
        self.any_tick || self.watch_disable || self.watch_abort
    }

    /// the class-like objects referred to by the local variables of pending
    /// threads (every valuation of the arenas: unreachable ones only keep
    /// garbage alive until the next compaction)
    pub fn gc_roots(&self, d: &Design, f: &mut dyn FnMut(u64)) {
        // sampled values and histories: a word may be a string handle
        // (strings are the only objects sampled values keep alive)
        let mut g = |x: u64| {
            if crate::strs::maybe(x) {
                f(x)
            }
        };
        for x in &self.sampled.snap.buf {
            g(*x);
        }
        for x in self.sampled.hist.iter().flatten() {
            match x {
                V::N(a, _) => g(*a),
                V::W(a, _) => a.iter().for_each(|w| g(*w)),
            }
        }
        for (rt, lay) in self.rts.iter().zip(&self.lays) {
            if lay.handles {
                for vals in &rt.arena.vals {
                    lay.roots(d, vals, f);
                }
            }
        }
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
            // s.matched (16.13.5): s matched after the previous tick of the
            // clock where it is read (argument 2), up to now
            "$__sva_ptrig" | "$__sva_matched" | "$__sva_pmatched" => {
                let arg = |i: usize| match args.get(i).map(|a| &a.k) {
                    Some(EK::Const(c)) => c.lo() as usize,
                    _ => 0,
                };
                let id = arg(0);
                let last = self.s.trig.get(id).copied().flatten();
                let hit = if name == "$__sva_ptrig" {
                    last == Some(self.k.time)
                } else {
                    let prev = self.s.prev_tick.get(arg(1)).copied().flatten();
                    matches!(last, Some(t) if t <= self.k.time && prev.map_or(true, |p| t > p))
                };
                if !hit || name == "$__sva_matched" {
                    return Ok(V::bool1(hit));
                }
                let d = self.k.d.clone();
                let (Some(c), Some((lay, vals))) = (&d.sva.asserts[id].pcond, &self.s.pmatch[id]) else {
                    return Ok(V::bool1(false));
                };
                for v in vals {
                    lay.load(self.k, v);
                    if Ev::new(&mut *self).eval(c).map(|x| truth(c, &x)).unwrap_or(false) {
                        return Ok(V::bool1(true));
                    }
                }
                Ok(V::bool1(false))
            }
            // sampled value functions of local variables: current value, value at the previous tick
            "$__sva_lrose" | "$__sva_lfell" | "$__sva_lstable" | "$__sva_lchanged" => {
                let cur = Ev::new(&mut *self).eval(&args[0])?;
                let prev = Ev::new(&mut *self).eval(&args[1])?;
                Ok(V::bool1(match name {
                    "$__sva_lrose" => cur.bit(0) == (true, false) && prev.bit(0) != (true, false),
                    "$__sva_lfell" => cur.bit(0) == (false, false) && prev.bit(0) != (false, false),
                    "$__sva_lstable" => val::ceq(args[0].w.max(1), &cur, &prev),
                    _ => !val::ceq(args[0].w.max(1), &cur, &prev),
                }))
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

/// the leaves and match items of an assertion, evaluated with sampled
/// values; local variables are loaded with the valuation of the thread
struct AEval<'a> {
    k: &'a mut Kernel,
    s: &'a Sampled,
    def: &'a AssertDef,
    lay: &'a Layout,
}

impl AEval<'_> {
    #[inline]
    fn load(&mut self, vals: &[V]) {
        if self.lay.plain {
            for (&v, x) in self.def.locals.iter().zip(vals) {
                self.k.put(v, 0, x.clone());
            }
        } else {
            self.lay.load(self.k, vals);
        }
    }

    fn store(&mut self) -> Vec<V> {
        if self.lay.plain {
            self.def.locals.iter().map(|&v| self.k.get(v, 0)).collect()
        } else {
            self.lay.store(self.k)
        }
    }

    #[inline]
    fn eval(&mut self, e: &Expr) -> Result<V, String> {
        let mut env = SEnv { k: self.k, s: self.s };
        Ev::new(&mut env).eval(e)
    }
}

impl SEval for AEval<'_> {
    fn leaf(&mut self, l: u32, vals: &[V]) -> bool {
        self.load(vals);
        let e = &self.def.leaves[l as usize];
        match self.eval(e) {
            Ok(x) => truth(e, &x),
            Err(_) => false,
        }
    }

    fn items(&mut self, blk: u32, vals: &[V], calls: &mut Vec<PendCall>) -> Vec<V> {
        self.load(vals);
        let def = self.def;
        for it in &def.blocks[blk as usize] {
            match it {
                MatchItem::Assign(st) => {
                    let mut env = SEnv { k: self.k, s: self.s };
                    let _ = Ev::new(&mut env).exec(st);
                }
                MatchItem::Call(c) => {
                    let cd = &def.calls[*c as usize];
                    let mut args: Vec<V> = cd.args.iter().map(|(_, e)| self.eval(e).unwrap_or_else(|_| V::xall(e.w.max(1)))).collect();
                    for (v, st) in &cd.aggs {
                        let mut env = SEnv { k: self.k, s: self.s };
                        let _ = Ev::new(&mut env).exec(st);
                        capture_var(self.k, *v, &mut args);
                    }
                    calls.push((*c, args.into()));
                }
            }
        }
        self.store()
    }

    fn advance(&mut self, vals: &[V]) -> Vec<V> {
        self.shift(vals, &|h| h.clock.is_none())
    }
}

impl AEval<'_> {
    /// the valuation with the histories selected by `sel` shifted (when
    /// their gating condition holds): the value of each expression, with
    /// the valuation's local variables and the sampled values, goes in
    fn shift(&mut self, vals: &[V], sel: &dyn Fn(&HistDef) -> bool) -> Vec<V> {
        self.load(vals);
        let mut out = vals.to_vec();
        let mut aggs = Vec::new();
        for (h, slots) in self.def.hist.iter().zip(&self.lay.hist) {
            if !sel(h) {
                continue;
            }
            if let Some(g) = &h.gate {
                if !self.eval(g).map(|x| truth(g, &x)).unwrap_or(false) {
                    continue;
                }
            }
            if let Some((sh, _)) = &h.agg {
                aggs.push(sh);
                continue;
            }
            let x = self.eval(&h.e).unwrap_or_else(|_| V::xall(h.e.w.max(1)));
            for k in (1..slots.len()).rev() {
                out[slots[k] as usize] = vals[slots[k - 1] as usize].clone();
            }
            out[slots[0] as usize] = x;
        }
        if !aggs.is_empty() {
            // the expressions read the thread's own local variables, which
            // the scalar shifts above left alone
            self.load(&out);
            for sh in aggs {
                let mut env = SEnv { k: self.k, s: self.s };
                let _ = Ev::new(&mut env).exec(sh);
            }
            out = self.store();
        }
        out
    }
}

/// The histories of sampled value functions of local variables with a
/// clocking event of their own that ticked (`ticked`): every valuation of
/// the assertion's arena is shifted in place, so that every pending thread
/// moves on; the initial valuation is kept.
fn shift_own(k: &mut Kernel, sva: &mut Sva, def: &AssertDef, ai: usize, ticked: &[bool]) {
    if !def.hist.iter().any(|h| matches!(h.clock, Some(c) if ticked[c as usize])) {
        return;
    }
    let Sva { sampled, rts, lays, .. } = sva;
    let rt = &mut rts[ai];
    let mut ev = AEval { k, s: sampled, def, lay: &lays[ai] };
    let v0 = rt.arena.vals[rt.v0 as usize].clone();
    let sel = |h: &HistDef| matches!(h.clock, Some(c) if ticked[c as usize]);
    let a = &mut rt.arena;
    for i in 1..a.vals.len() {
        let vals = a.vals[i].clone();
        a.vals[i] = ev.shift(&vals, &sel).into();
    }
    a.vals_ix.clear();
    for (i, v) in a.vals.iter().enumerate() {
        a.vals_ix.entry(v.clone()).or_insert(i as u32);
    }
    // per-tick memos of steps with valuations
    a.new_tick(0);
    a.s_memo_v.clear();
    a.p_memo_v.clear();
    a.items_memo.clear();
    a.leaf_v.clear();
    a.adv_memo.clear();
    rt.v0 = a.val(v0.to_vec());
}

// ------------------------------------------------------------------ valuations

/// Where the values of a thread's local variables are kept in its valuation:
/// one value per element of each local variable. Scalars, class handles and
/// events are kept as they are; a container (which has value semantics) is
/// kept as a self-contained encoding of its contents (see `enc_obj`), so
/// that each thread has its own copy and valuations can be compared and
/// hashed as values.
struct Layout {
    /// per slot: variable, element, container type
    slots: Vec<(VarId, usize, Option<Rc<CTy>>)>,
    /// one slot per local variable, none a container
    plain: bool,
    /// per sampled value function of local variables: its history slots
    hist: Vec<Vec<u32>>,
    /// some slot can hold a handle of a class-like object or contain one
    handles: bool,
}

impl Layout {
    /// the layout of an assertion's valuations and its merge descriptors
    /// in slots
    fn new(def: &AssertDef, d: &Design) -> (Layout, Vec<Vec<u32>>) {
        let mut slots = Vec::new();
        let mut first = Vec::new();
        let mut handles = false;
        for &v in &def.locals {
            let var = &d.vars[v as usize];
            first.push(slots.len() as u32);
            handles |= var.kind == VKind::Handle || var.kind == VKind::Event || var.kind == VKind::Str || var.hh;
            for e in 0..var.elems() {
                slots.push((v, e, var.ct.clone()));
            }
        }
        first.push(slots.len() as u32);
        let plain = slots.len() == def.locals.len() && slots.iter().all(|s| s.2.is_none());
        let hist = def.hist.iter().map(|h| h.slots.iter().map(|&i| first[i as usize]).collect()).collect();
        let merges = def.merges.iter().map(|m| m.iter().flat_map(|&i| first[i as usize]..first[i as usize + 1]).collect()).collect();
        (Layout { slots, plain, hist, handles }, merges)
    }

    fn load(&self, k: &mut Kernel, vals: &[V]) {
        for ((v, e, ct), x) in self.slots.iter().zip(vals) {
            match ct {
                None => k.put(*v, *e, x.clone()),
                Some(ct) => {
                    let h = k.get(*v, *e).lo();
                    let heap = k.heap();
                    let o = match x {
                        V::W(a, _) => dec_obj(heap, a, &mut 0, ct),
                        _ => Obj::empty(ct),
                    };
                    if heap.slot_of(h).is_some() {
                        heap.replace(h, o, ct);
                    } else {
                        let h = heap.alloc(o);
                        k.put(*v, *e, V::N(h, 0));
                    }
                }
            }
        }
    }

    fn store(&self, k: &mut Kernel) -> Vec<V> {
        self.slots
            .iter()
            .map(|(v, e, ct)| {
                let x = k.get(*v, *e);
                match ct {
                    None => {
                        let var = &k.d.vars[*v as usize];
                        if var.cm {
                            // a copy (see sdyn.rs)
                            let w = var.w;
                            k.heap().disown_bits(&x, w);
                        }
                        x
                    }
                    Some(ct) => enc_cont(k.heap(), x.lo(), ct),
                }
            })
            .collect()
    }

    /// the class-like objects a valuation refers to
    fn roots(&self, d: &Design, vals: &[V], f: &mut dyn FnMut(u64)) {
        for ((v, _, ct), x) in self.slots.iter().zip(vals) {
            let var = &d.vars[*v as usize];
            match ct {
                Some(ct) => {
                    if let V::W(a, _) = x {
                        enc_roots(a, &mut 0, ct, f);
                    }
                }
                None if var.kind == VKind::Handle || var.kind == VKind::Str => f(x.lo()),
                None if var.hh => crate::gc::any_handles(x, var.w, &mut *f),
                None if var.kind == VKind::Event => crate::gc::ev_words(x, var.w, &mut *f),
                None => {}
            }
        }
    }
}

/// append the value of every element of variable v (a container's
/// contents encoded, see `enc_obj`)
fn capture_var(k: &mut Kernel, v: VarId, out: &mut Vec<V>) {
    let d = k.d.clone();
    let var = &d.vars[v as usize];
    for e in 0..var.elems() {
        let x = k.get(v, e);
        out.push(match &var.ct {
            Some(ct) => enc_cont(k.heap(), x.lo(), ct),
            None => x,
        });
    }
}

/// set variable v from the values `capture_var` appended at `vals[*p..]`
fn restore_var(k: &mut Kernel, v: VarId, vals: &[V], p: &mut usize) {
    let d = k.d.clone();
    let var = &d.vars[v as usize];
    for e in 0..var.elems() {
        let x = vals.get(*p).cloned().unwrap_or_else(|| V::N(0, 0));
        *p += 1;
        match &var.ct {
            None => k.put(v, e, x),
            Some(ct) => {
                let h = k.get(v, e).lo();
                let heap = k.heap();
                let o = match &x {
                    V::W(a, _) => dec_obj(heap, a, &mut 0, ct),
                    _ => Obj::empty(ct),
                };
                if heap.slot_of(h).is_some() {
                    heap.replace(h, o, ct);
                } else {
                    let h = heap.alloc(o);
                    k.put(v, e, V::N(h, 0));
                }
            }
        }
    }
}

// The encoding of a container value: a sequence of words
//   dynamic array / queue:  0, length, elements
//   associative array:      1, length, has default, [default], (key, element)...
//   element:                a nested container: its length in words and its
//                           encoding (0 words: empty); otherwise a value:
//                           its number of words * 2 (+1 for a wide value),
//                           the a-plane and b-plane words
//   key:                    0, low and high words of an integral key; or
//                           1, the length in bytes and the bytes of a string
// An empty container (no elements, no default) is encoded as V::N(0, 0),
// any other as V::W(words, zeros).

fn enc_val(x: &V, out: &mut Vec<u64>) {
    match x {
        V::N(a, b) => out.extend([2, *a, *b]),
        V::W(a, b) => {
            out.push(a.len() as u64 * 2 + 1);
            out.extend(a.iter());
            out.extend(b.iter());
        }
    }
}

fn dec_val(w: &[u64], p: &mut usize) -> V {
    let t = w[*p];
    let n = (t / 2) as usize;
    let x = if t & 1 == 0 {
        V::N(w[*p + 1], w[*p + 2])
    } else {
        V::W(w[*p + 1..*p + 1 + n].into(), w[*p + 1 + n..*p + 1 + 2 * n].into())
    };
    *p += 1 + 2 * n;
    x
}

fn enc_elem(heap: &crate::heap::Heap, x: &V, ct: &CTy, out: &mut Vec<u64>) {
    match &ct.econt {
        Some(et) => {
            let at = out.len();
            out.push(0);
            if let Some(o) = heap.get(x.lo()) {
                enc_obj(heap, o, et, out);
            }
            out[at] = (out.len() - at - 1) as u64;
        }
        None => enc_val(x, out),
    }
}

fn enc_obj(heap: &crate::heap::Heap, o: &Obj, ct: &CTy, out: &mut Vec<u64>) {
    match o {
        Obj::Seq(q) if !q.is_empty() => {
            out.extend([0, q.len() as u64]);
            for x in q {
                enc_elem(heap, x, ct, out);
            }
        }
        Obj::Map(m, dv) if !m.is_empty() || dv.is_some() => {
            out.extend([1, m.len() as u64, dv.is_some() as u64]);
            if let Some(dv) = dv {
                enc_elem(heap, dv, ct, out);
            }
            for (key, x) in m {
                match key {
                    Key::Int(i) => out.extend([0, *i as u64, (*i >> 64) as u64]),
                    Key::Str(st) => {
                        out.extend([1, st.len() as u64]);
                        out.extend(st.as_bytes().chunks(8).map(|c| c.iter().rev().fold(0u64, |a, &b| a << 8 | b as u64)));
                    }
                }
                enc_elem(heap, x, ct, out);
            }
        }
        _ => {}
    }
}

/// the encoding of the container behind handle h
fn enc_cont(heap: &crate::heap::Heap, h: u64, ct: &CTy) -> V {
    let mut out = Vec::new();
    if let Some(o) = heap.get(h) {
        enc_obj(heap, o, ct, &mut out);
    }
    if out.is_empty() {
        V::N(0, 0)
    } else {
        let z = vec![0; out.len()];
        V::W(out.into(), z.into())
    }
}

fn dec_elem(heap: &mut crate::heap::Heap, w: &[u64], p: &mut usize, ct: &CTy) -> V {
    match &ct.econt {
        Some(et) => {
            let n = w[*p] as usize;
            *p += 1;
            let end = *p + n;
            let h = if n == 0 {
                0
            } else {
                let o = dec_obj(heap, w, p, et);
                heap.alloc(o)
            };
            *p = end;
            V::N(h, 0)
        }
        None => dec_val(w, p),
    }
}

/// a container object from its encoding (nested containers are allocated)
fn dec_obj(heap: &mut crate::heap::Heap, w: &[u64], p: &mut usize, ct: &CTy) -> Obj {
    let (tag, n) = (w[*p], w[*p + 1] as usize);
    *p += 2;
    if tag == 0 {
        let mut q = VecDeque::with_capacity(n);
        for _ in 0..n {
            q.push_back(dec_elem(heap, w, p, ct));
        }
        return Obj::Seq(q);
    }
    let has_def = w[*p] != 0;
    *p += 1;
    let dv = if has_def { Some(dec_elem(heap, w, p, ct)) } else { None };
    let mut m = std::collections::BTreeMap::new();
    for _ in 0..n {
        let key = if w[*p] == 0 {
            let k = (w[*p + 1] as u128 | (w[*p + 2] as u128) << 64) as i128;
            *p += 3;
            Key::Int(k)
        } else {
            let len = w[*p + 1] as usize;
            *p += 2;
            let mut b = Vec::with_capacity(len);
            for i in 0..len {
                b.push((w[*p + i / 8] >> (8 * (i % 8))) as u8);
            }
            *p += len.div_ceil(8);
            Key::Str(String::from_utf8_lossy(&b).into_owned())
        };
        m.insert(key, dec_elem(heap, w, p, ct));
    }
    Obj::Map(m, dv)
}

/// the class-like objects referred to by the elements of an encoded container
fn enc_roots(w: &[u64], p: &mut usize, ct: &CTy, f: &mut dyn FnMut(u64)) {
    let elem = |p: &mut usize, f: &mut dyn FnMut(u64)| match &ct.econt {
        Some(et) => {
            let n = w[*p] as usize;
            *p += 1;
            let end = *p + n;
            if n > 0 {
                enc_roots(w, p, et, f);
            }
            *p = end;
        }
        None => {
            let x = dec_val(w, p);
            if ct.ecls.is_some() || ct.eev || ct.est {
                f(x.lo());
            } else if ct.ehh {
                crate::gc::any_handles(&x, ct.ew, &mut *f);
            }
        }
    };
    let (tag, n) = (w[*p], w[*p + 1] as usize);
    *p += 2;
    if tag == 0 {
        for _ in 0..n {
            elem(p, f);
        }
        return;
    }
    let has_def = w[*p] != 0;
    *p += 1;
    if has_def {
        elem(p, f);
    }
    for _ in 0..n {
        if w[*p] == 0 {
            if ct.kcls.is_some() {
                f(w[*p + 1]);
            }
            *p += 3;
        } else {
            *p += 2 + (w[*p + 1] as usize).div_ceil(8);
        }
        elem(p, f);
    }
}

// ------------------------------------------------------------------ kernel hooks

/// After the variables were initialized (event variables have their event
/// objects): the initial valuation of every assertion with local variables.
/// Unassigned local variables start with their type's default value (the
/// initial value of the variable), containers empty; the histories of the
/// sampled value functions of local variables start with the value of their
/// expression at time 0.
pub fn init_locals(k: &mut Kernel) {
    let mut sva = match k.sva.take() {
        Some(s) => s,
        None => return,
    };
    let d = k.d.clone();
    for (ai, def) in d.sva.asserts.iter().enumerate() {
        if def.locals.is_empty() {
            continue;
        }
        let Sva { sampled, rts, lays, .. } = &mut *sva;
        let lay = &lays[ai];
        let mut vals: Vec<V> = lay.slots.iter().map(|(v, e, ct)| if ct.is_some() { V::N(0, 0) } else { k.get(*v, *e) }).collect();
        if !def.hist.is_empty() {
            let mut ev = AEval { k, s: sampled, def, lay };
            ev.load(&vals);
            let mut aggs = Vec::new();
            for (h, slots) in def.hist.iter().zip(&lay.hist) {
                if let Some((_, init)) = &h.agg {
                    aggs.push(init);
                    continue;
                }
                let x = ev.eval(&h.e).unwrap_or_else(|_| V::xall(h.e.w.max(1)));
                for &sl in slots {
                    vals[sl as usize] = x.clone();
                }
            }
            if !aggs.is_empty() {
                ev.load(&vals);
                for st in aggs {
                    let mut env = SEnv { k: ev.k, s: ev.s };
                    let _ = Ev::new(&mut env).exec(st);
                }
                vals = ev.store();
            }
        }
        rts[ai].v0 = rts[ai].arena.val(vals);
    }
    k.sva = Some(sva);
}

/// the start of a new time step: the triggered state of the sequences that
/// matched in the previous one ended
pub fn new_slot(k: &mut Kernel) {
    let ending = match &mut k.sva {
        Some(s) if !s.ending.is_empty() => std::mem::take(&mut s.ending),
        _ => return,
    };
    let d = k.d.clone();
    for ai in ending {
        if let Some(v) = d.sva.asserts[ai].end {
            let w = d.vars[v as usize].w;
            let ve = Expr::new(EK::Var(v), w, false);
            let one = Expr::konst(w, false, V::from_u64(w, 1));
            let _ = Ev::new(k).exec(&Stmt::Assign(LV::Var(v), Expr::new(EK::Bin(BOp::Add, Box::new(ve), Box::new(one)), w, false)));
        }
    }
}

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
        [&full, n].iter().any(|base| below(d, base, levels, aname))
    })
}

/// is assertion `aname` inside scope `base`, fewer than `levels` module
/// instance levels below it (levels 0: all levels)
fn below(d: &Design, base: &str, levels: u64, aname: &str) -> bool {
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
}

/// the module instance a task called from scope `scope` is in
fn call_inst<'a>(d: &'a Design, scope: &str) -> Option<&'a str> {
    d.insts.iter().map(|i| i.path.as_str()).filter(|p| scope == *p || (scope.starts_with(*p) && scope.as_bytes().get(p.len()) == Some(&b'.'))).max_by_key(|p| p.len())
}

/// the assertions selected by an assertion control task called from
/// `scope`: with a list, its scopes and assertions (see `ctl_selects`);
/// with `levels` but no list, the module instance of the call and the
/// given number of levels below it (20.12, as `$dumpvars(levels)` without
/// a list dumps the calling scope); with neither, every assertion
fn ctl_target(d: &Design, names: &[String], scope: &str, levels: Option<u64>, aname: &str) -> bool {
    match (names.is_empty(), levels) {
        (true, Some(l)) => match call_inst(d, scope) {
            Some(base) => below(d, base, l, aname),
            None => true,
        },
        _ => ctl_selects(d, names, scope, levels.unwrap_or(0), aname),
    }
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
    let levels_given = matches!(args.get(3), Some(SysArg::E(_)));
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
    let lv = if levels_given { Some(levels) } else { None };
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
            if atype & at == 0 || dtype & dt == 0 || !ctl_target(&d, &names, scope, lv, &a.name) {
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
        if atype & a.atype == 0 || dtype & a.dtype == 0 || !ctl_target(&d, &names, scope, lv, &a.name) {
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

/// count the result of an attempt and queue its action
fn outcome(def: &AssertDef, ai: usize, rt: &mut ARt, actions: &mut Vec<Action>, r: PR, start: u64) {
    let has_pass = def.pass.is_some() || def.done.is_some();
    let is_cover = def.kind == AKind::Cover;
    match r {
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
    }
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
    let ticked = std::mem::replace(&mut sva.ticked, vec![false; d.sva.clocks.len()]);
    // the assertions of the clocks that ticked, each stepped once (an
    // assertion of several clocks sees which of them ticked); sequence
    // trackers first, so that `.triggered` / `.matched` see this time
    // step's matches
    let mut todo = std::mem::take(&mut sva.todo);
    todo.clear();
    let mut nticked = 0;
    for (c, _) in ticked.iter().enumerate().filter(|x| *x.1) {
        nticked += 1;
        let st = &mut sva.sampled;
        if st.last_tick[c] != Some(now) {
            st.prev_tick[c] = st.last_tick[c];
            st.last_tick[c] = Some(now);
        }
        for &ai in &sva.by_clock[c] {
            if !sva.stepped[ai] {
                sva.stepped[ai] = true;
                todo.push(ai);
            }
        }
    }
    if nticked > 1 {
        todo.sort_unstable_by_key(|&ai| (d.sva.asserts[ai].kind != AKind::Track, ai));
    }
    {
        for &ai in &todo {
            let def = &d.sva.asserts[ai];
            // the clocks of the assertion that ticked
            let mask = if def.clocks.len() == 1 { 1 } else { def.clocks.iter().enumerate().filter(|x| ticked[*x.1 as usize]).fold(0u64, |m, x| m | 1 << x.0) };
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
            let Sva { sampled, rts, lays, next, ix, queued, calls, ending, .. } = &mut *sva;
            let rt = &mut rts[ai];
            rt.arena.new_tick(def.leaves.len());
            rt.arena.tick = mask;
            let mut evf = AEval { k, s: sampled, def, lay: &lays[ai] };
            // subroutine calls of match items made by the steps of `n`
            // attempts (the log entries from `lo` on)
            let take_calls = |rt: &mut ARt, calls: &mut Vec<(usize, u32, Rc<[V]>)>, lo: usize, n: usize| {
                if rt.arena.log.len() > lo {
                    for _ in 0..n {
                        calls.extend(rt.arena.log[lo..].iter().map(|(c, a)| (ai, *c, a.clone())));
                    }
                }
            };
            if def.kind == AKind::Track {
                let (r1, m1) = rt.arena.step_s(rt.track, 0, &mut evf);
                let (r2, m2) = if def.start & mask != 0 { rt.arena.step_s(rt.track_root, rt.v0, &mut evf) } else { (DEAD, 0) };
                rt.track = rt.arena.or2(r1, r2);
                take_calls(rt, calls, 0, 1);
                if let Some((_, pv)) = sampled.pmatch[ai].as_mut().filter(|_| m1 != 0 || m2 != 0) {
                    pv.clear();
                    for m in [m1, m2] {
                        for &v in rt.arena.mlist(m).iter() {
                            pv.push(rt.arena.vals[v as usize].clone());
                        }
                    }
                }

                if rt.arena.size() > rt.gc_at {
                    rt.arena.compact(&mut [&mut rt.root], &mut [&mut rt.track, &mut rt.track_root], &mut [&mut rt.v0]);
                    rt.gc_at = 2 * rt.arena.size() + 4096;
                }
                if m1 != 0 || m2 != 0 {
                    sampled.trig[ai] = Some(now);
                    if def.end.is_some() && !ending.contains(&ai) {
                        ending.push(ai);
                    }
                    if def.done.is_some() {
                        actions.push(Action { a: ai, start: now, out: Outcome::Pass(true) });
                    }
                }
                continue;
            }
            let outcome = |rt: &mut ARt, actions: &mut Vec<Action>, r: PR, start: u64| outcome(def, ai, rt, actions, r, start);
            next.clear();
            ix.clear();
            let old = std::mem::take(&mut rt.attempts);
            for (pid, starts) in old {
                let lo = rt.arena.log.len();
                let r = rt.arena.step_p(pid, 0, &mut evf);
                take_calls(rt, calls, lo, starts.len());
                match r {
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
            // an attempt starts at a tick of a leading clock
            let go = def.start & mask != 0 && (!def.procedural || std::mem::take(&mut queued[ai]));
            if go && !rt.enabled && is_expect(def) {
                // an expect statement turned off: the process goes on
                actions.push(Action { a: ai, start: now, out: Outcome::Quiet });
            }
            if rt.enabled && go {
                rt.counts.attempts += 1;
                let lo = rt.arena.log.len();
                let r = rt.arena.step_p(rt.root, rt.v0, &mut evf);
                take_calls(rt, calls, lo, 1);
                match r {
                    PR::Pend(q) => match ix.get(&q) {
                        Some(&i) => next[i].1.push(now),
                        None => next.push((q, vec![now])),
                    },
                    r => outcome(rt, &mut actions, r, now),
                }
            }
            std::mem::swap(&mut rt.attempts, next);
            if rt.arena.size() > rt.gc_at {
                let ARt { arena, root, attempts, track, track_root, v0, .. } = rt;
                let mut roots: Vec<&mut u32> = attempts.iter_mut().map(|a| &mut a.0).collect();
                roots.push(root);
                arena.compact(&mut roots, &mut [track, track_root], &mut [v0]);
                rt.gc_at = 2 * rt.arena.size() + 4096;
            }
        }
    }
    // update the histories of the sampled-value functions of the clocks
    // that ticked, after all assertions saw the previous values
    for c in (0..ticked.len()).filter(|&c| ticked[c]) {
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
    // histories of sampled value functions of local variables with a
    // clocking event of their own: after the assertions of the time step
    // were evaluated (so the value of the previous tick is seen at a tick)
    for oi in 0..sva.own_hist.len() {
        let ai = sva.own_hist[oi];
        shift_own(k, &mut sva, &d.sva.asserts[ai], ai, &ticked);
    }

    // asynchronous abort conditions of the pending attempts of assertions
    // whose clock did not tick (16.12.14: checked at every time step, with
    // sampled values)
    if sva.has_abort {
        let mut watch = false;
        for (ai, def) in d.sva.asserts.iter().enumerate() {
            let Sva { sampled, rts, lays, next, ix, stepped, .. } = &mut *sva;
            let rt = &mut rts[ai];
            if !rt.async_abort || rt.attempts.is_empty() {
                continue;
            }
            if !stepped[ai] {
                rt.arena.new_tick(def.leaves.len());
                rt.arena.tick = 0;
                let mut evf = AEval { k, s: sampled, def, lay: &lays[ai] };
                let mut memo = FxMap::default();
                next.clear();
                ix.clear();
                for (pid, starts) in std::mem::take(&mut rt.attempts) {
                    match rt.arena.abort_p(pid, 0, &mut evf, &mut memo) {
                        PR::Pend(q) => match ix.get(&q) {
                            Some(&i) => next[i].1.extend(starts),
                            None => {
                                ix.insert(q, next.len());
                                next.push((q, starts));
                            }
                        },
                        r => {
                            for st in starts {
                                outcome(def, ai, rt, &mut actions, r, st);
                            }
                        }
                    }
                }
                std::mem::swap(&mut rt.attempts, next);
            }
            watch |= !rt.attempts.is_empty();
        }
        sva.watch_abort = watch;
    }
    for &ai in &todo {
        sva.stepped[ai] = false;
    }
    sva.todo = todo;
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
    let calls = std::mem::take(&mut sva.calls);
    k.sva = Some(sva);
    run_calls(k, &calls)?;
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

/// subroutine calls of match items (16.11): the arguments were evaluated
/// at the match
fn run_calls(k: &mut Kernel, calls: &[(usize, u32, Rc<[V]>)]) -> Result<(), String> {
    if calls.is_empty() {
        return Ok(());
    }
    let d = k.d.clone();
    for (ai, c, args) in calls {
        let def = &d.sva.asserts[*ai];
        let cd = &def.calls[*c as usize];
        for ((v, _), x) in cd.args.iter().zip(args.iter()) {
            k.put(*v, 0, x.clone());
        }
        let mut p = cd.args.len();
        for (v, _) in &cd.aggs {
            restore_var(k, *v, args, &mut p);
        }
        match Ev::new(k).exec(&cd.stmt) {
            Ok(Flow::Finish) => {
                k.finished = true;
                return Ok(());
            }
            Ok(_) => {}
            Err(e) => return Err(format!("{}: {}", def.name, e)),
        }
    }
    Ok(())
}

fn run_actions(k: &mut Kernel, actions: &[Action]) -> Result<(), String> {
    let d = k.d.clone();
    for a in actions {
        let def = &d.sva.asserts[a.a];
        if let Some(v) = def.done {
            let w = d.vars[v as usize].w;
            let ve = Expr::new(EK::Var(v), w, false);
            let code = match (&a.out, def.proc_actions) {
                (Outcome::Pass(_), _) | (_, false) => 1,
                (Outcome::Fail | Outcome::EndFail, true) => 2,
                (Outcome::Quiet, true) => 3,
            };
            let one = Expr::konst(w, false, V::from_u64(w, code));
            let nv = if def.kind == AKind::Track { Expr::new(EK::Bin(BOp::Add, Box::new(ve), Box::new(one)), w, false) } else { one };
            Ev::new(k).exec(&Stmt::Assign(LV::Var(v), nv))?;
        }
        if def.kind == AKind::Track {
            continue;
        }
        if def.proc_actions {
            // the waiting process runs the action block; the default
            // error message of a failure without one is reported here
            if def.fail.is_none() && matches!(a.out, Outcome::Fail | Outcome::EndFail) {
                report_fail(k, def, a.start, matches!(a.out, Outcome::EndFail));
            }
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
