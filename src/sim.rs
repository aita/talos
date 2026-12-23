//! The event-driven simulation kernel (IEEE 1800 stratified scheduling).
//!
//! Regions per time slot: Active -> Inactive (#0) -> NBA -> Postponed ($strobe, $monitor, VCD).
//! Static processes (continuous assignments, always_comb, always @(...) without inner timing)
//! run to completion when triggered.  Everything else runs as a thread executing bytecode
//! lowered from the IR, so it can suspend at delays, event controls and waits.

use crate::ast::Loc;
use crate::eval::{self, Env, Ev, Flow, Target};
use crate::fmt;
use crate::ir::*;
use crate::value::{self as val, V};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::Write;
use std::rc::Rc;

#[path = "wave.rs"]
mod wave;
#[path = "dumpports.rs"]
mod dumpports;
#[path = "sim_force.rs"]
mod sim_force;

pub type ProcId = u32;
pub type ThreadId = u32;

// ------------------------------------------------------------------ bytecode for threads

#[derive(Debug, Clone)]
pub enum Op {
    /// timing-free statement; flows are mapped to jump targets
    Exec(Rc<Stmt>, Rc<FlowTargets>),
    Jmp(usize),
    /// jump if the condition is not true
    JmpIfNot(Expr, usize),
    Delay(Expr),
    Event(Rc<Vec<EvTerm>>),
    Wait(Expr),
    /// fork: join kind, branch entry points, automatic variables the branches
    /// refer to (shared with the parent or, for fork-block locals, per activation)
    Fork(ForkKind, Vec<usize>, Rc<Vec<VarId>>),
    WaitFork,
    RepeatInit(Expr),
    /// if the counter is exhausted jump (to a PopCounter), else decrement
    RepeatTest(usize),
    PopCounter,
    /// call a task containing timing: entry pc, inputs, outputs
    Call(FuncId, usize, Rc<Vec<Expr>>, Rc<Vec<(LV, VarId)>>),
    /// call a virtual task: statically bound method, vtable slot, inputs, outputs
    VCall(FuncId, u32, Rc<Vec<Expr>>, Rc<Vec<(LV, VarId)>>),
    Ret,
    /// end of a thread (or a fork branch)
    End,
    /// the thread of a pending event-controlled non-blocking assignment
    /// (see Kernel::nba_ev)
    EvNba,
}

#[derive(Debug, Default)]
pub struct FlowTargets {
    pub brk: Option<usize>,
    pub cont: Option<usize>,
    pub ret: Option<usize>,
    pub blocks: Vec<(BlockId, usize)>,
}

struct Lower<'a> {
    d: &'a Design,
    code: Vec<Op>,
    /// repeat counters of the current frame on the counter stack before each op
    rdepth: Vec<u16>,
    depth: u16,
    /// named blocks: id, first op, end label
    blocks: Vec<(BlockId, usize, usize)>,
    funcs: &'a [Func],
    task_entry: HashMap<FuncId, usize>,
    pending_tasks: Vec<FuncId>,
}

#[derive(Clone, Default)]
struct Ctx {
    brk: Option<usize>,
    cont: Option<usize>,
    ret: Option<usize>,
    blocks: Vec<(BlockId, usize)>,
}

// labels are resolved by patching: we emit placeholder targets usize::MAX - k and fix up later
impl<'a> Lower<'a> {
    fn emit(&mut self, op: Op) -> usize {
        self.code.push(op);
        self.rdepth.push(self.depth);
        self.code.len() - 1
    }
    fn here(&self) -> usize {
        self.code.len()
    }
    fn targets(ctx: &Ctx) -> Rc<FlowTargets> {
        Rc::new(FlowTargets { brk: ctx.brk, cont: ctx.cont, ret: ctx.ret, blocks: ctx.blocks.clone() })
    }

    fn timed(&self, s: &Stmt) -> bool {
        has_timing_f(s, self.funcs)
    }

    /// lower a statement; jumps to labels not yet known are patched through `fix`
    fn stmt(&mut self, s: &Stmt, ctx: &Ctx, fix: &mut Vec<(usize, Label)>) {
        ORIGINS.with(|o| o.borrow_mut().push((self.code.len(), s as *const Stmt)));
        if !self.timed(s) {
            let t = Self::targets(ctx);
            // labels in ctx that are still placeholders are resolved later via patch list
            self.emit(Op::Exec(Rc::new(s.clone()), t));
            let at = self.code.len() - 1;
            fix.push((at, Label::ExecTargets));
            return;
        }
        match s {
            Stmt::Line(_, x) => self.stmt(x, ctx, fix),
            Stmt::Block(id, l) => {
                match id {
                    Some(b) => {
                        // disable target: after the block; known only after lowering
                        let mut c = ctx.clone();
                        let lbl = self.new_label();
                        c.blocks.push((*b, lbl));
                        let start = self.here();
                        for x in l {
                            self.stmt(x, &c, fix);
                        }
                        self.bind(lbl);
                        self.blocks.push((*b, start, lbl));
                    }
                    None => {
                        for x in l {
                            self.stmt(x, ctx, fix);
                        }
                    }
                }
            }
            Stmt::If(c, a, b) => {
                let jf = self.emit(Op::JmpIfNot(c.clone(), 0));
                self.stmt(a, ctx, fix);
                let je = self.emit(Op::Jmp(0));
                let else_pc = self.here();
                self.patch(jf, else_pc);
                self.stmt(b, ctx, fix);
                let end = self.here();
                self.patch(je, end);
            }
            Stmt::Case(kind, sel, items, default) => {
                // lower into a chain of tests using a synthetic Exec that evaluates the match
                // (case selection itself has no timing): test each item in order
                let mut ends = Vec::new();
                for (labels, body) in items {
                    let cond = case_cond(*kind, sel, labels);
                    let jf = self.emit(Op::JmpIfNot(cond, 0));
                    self.stmt(body, ctx, fix);
                    ends.push(self.emit(Op::Jmp(0)));
                    let next = self.here();
                    self.patch(jf, next);
                }
                self.stmt(default, ctx, fix);
                let end = self.here();
                for j in ends {
                    self.patch(j, end);
                }
            }
            Stmt::For(init, c, step, body) => {
                self.stmt(init, ctx, fix);
                let top = self.here();
                let jf = c.as_ref().map(|c| self.emit(Op::JmpIfNot(c.clone(), 0)));
                let brk = self.new_label();
                let cont = self.new_label();
                let mut cc = ctx.clone();
                cc.brk = Some(brk);
                cc.cont = Some(cont);
                self.stmt(body, &cc, fix);
                self.bind(cont);
                self.stmt(step, ctx, fix);
                self.emit(Op::Jmp(top));
                let end = self.here();
                if let Some(j) = jf {
                    self.patch(j, end);
                }
                self.bind(brk);
            }
            Stmt::While(c, body) => {
                let top = self.here();
                let jf = self.emit(Op::JmpIfNot(c.clone(), 0));
                let brk = self.new_label();
                let mut cc = ctx.clone();
                cc.brk = Some(brk);
                cc.cont = Some(top);
                self.stmt(body, &cc, fix);
                self.emit(Op::Jmp(top));
                let end = self.here();
                self.patch(jf, end);
                self.bind(brk);
            }
            Stmt::DoWhile(body, c) => {
                let top = self.here();
                let brk = self.new_label();
                let cont = self.new_label();
                let mut cc = ctx.clone();
                cc.brk = Some(brk);
                cc.cont = Some(cont);
                self.stmt(body, &cc, fix);
                self.bind(cont);
                let jf = self.emit(Op::JmpIfNot(c.clone(), 0));
                self.emit(Op::Jmp(top));
                let end = self.here();
                self.patch(jf, end);
                self.bind(brk);
            }
            Stmt::Repeat(c, body) => {
                self.emit(Op::RepeatInit(c.clone()));
                self.depth += 1;
                let top = self.here();
                let jt = self.emit(Op::RepeatTest(0));
                let brk = self.new_label();
                let mut cc = ctx.clone();
                cc.brk = Some(brk);
                cc.cont = Some(top);
                self.stmt(body, &cc, fix);
                self.emit(Op::Jmp(top));
                self.bind(brk);
                let pop = self.emit(Op::PopCounter);
                self.depth -= 1;
                self.patch(jt, pop);
            }
            Stmt::Forever(body) => {
                let top = self.here();
                let brk = self.new_label();
                let mut cc = ctx.clone();
                cc.brk = Some(brk);
                cc.cont = Some(top);
                self.stmt(body, &cc, fix);
                self.emit(Op::Jmp(top));
                self.bind(brk);
            }
            Stmt::Timed(t, body) => {
                match t {
                    Timing::Delay(d) => {
                        self.emit(Op::Delay(d.clone()));
                    }
                    Timing::Event(ev) => {
                        self.emit(Op::Event(Rc::new(ev.clone())));
                    }
                    Timing::Repeat(n, ev) => {
                        let w = Stmt::Repeat(n.clone(), Box::new(Stmt::Timed(Timing::Event(ev.clone()), Box::new(Stmt::Null))));
                        self.stmt(&w, ctx, fix);
                    }
                    // (only the timing of a non-blocking assignment)
                    Timing::Drive(dr) => {
                        self.emit(Op::Event(Rc::new(dr.ev.clone())));
                    }
                }
                self.stmt(body, ctx, fix);
            }
            Stmt::Wait(c, body) => {
                self.emit(Op::Wait(c.clone()));
                self.stmt(body, ctx, fix);
            }
            Stmt::WaitFork => {
                self.emit(Op::WaitFork);
            }
            Stmt::Fork(kind, branches) => {
                let at = self.emit(Op::Fork(*kind, vec![], Rc::new(vec![])));
                let skip = self.emit(Op::Jmp(0));
                let mut entries = Vec::new();
                // a branch starts with its own counter stack
                let depth = std::mem::replace(&mut self.depth, 0);
                for b in branches {
                    entries.push(self.here());
                    // branches do not see the parent's break/continue targets
                    self.stmt(b, &Ctx::default(), fix);
                    self.emit(Op::End);
                }
                self.depth = depth;
                let end = self.here();
                self.patch(skip, end);
                let autos = Rc::new(self.fork_autos(branches));
                self.code[at] = Op::Fork(*kind, entries, autos);
            }
            Stmt::Task(f, ins, outs) => {
                let entry = match self.task_entry.get(f) {
                    Some(e) => *e,
                    None => {
                        self.pending_tasks.push(*f);
                        usize::MAX - *f as usize
                    }
                };
                self.emit(Op::Call(*f, entry, Rc::new(ins.clone()), Rc::new(outs.clone())));
            }
            Stmt::VTask(f, slot, ins, outs) => {
                // every implementation of the slot is lowered (see lower_program)
                self.emit(Op::VCall(*f, *slot, Rc::new(ins.clone()), Rc::new(outs.clone())));
            }
            _ => {
                let t = Self::targets(ctx);
                self.emit(Op::Exec(Rc::new(s.clone()), t));
                let at = self.code.len() - 1;
                fix.push((at, Label::ExecTargets));
            }
        }
    }

    /// automatic variables referenced by fork branches
    fn fork_autos(&self, branches: &[Stmt]) -> Vec<VarId> {
        fork_vars(branches, self.d)
    }

    fn patch(&mut self, at: usize, target: usize) {
        match &mut self.code[at] {
            Op::Jmp(t) | Op::JmpIfNot(_, t) | Op::RepeatTest(t) => *t = target,
            _ => {}
        }
    }

    // labels: indices into a side table, encoded as usize::MAX/2 + k
    fn new_label(&mut self) -> usize {
        LABELS.with(|l| {
            let mut l = l.borrow_mut();
            l.push(usize::MAX);
            LABEL_BASE + l.len() - 1
        })
    }
    fn bind(&mut self, lbl: usize) {
        let here = self.here();
        LABELS.with(|l| l.borrow_mut()[lbl - LABEL_BASE] = here);
    }
}

/// the automatic variables fork branches refer to
pub fn fork_vars(branches: &[Stmt], d: &Design) -> Vec<VarId> {
    let mut r = Vec::new();
    for b in branches {
        stmt_reads(b, &mut r, d);
        stmt_writes(b, &mut r, d);
        timing_reads(b, &mut r, d);
    }
    let mut out: Vec<VarId> = r.into_iter().map(|s| s.var).filter(|v| d.vars[*v as usize].automatic).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// variables read by the delays and event controls inside a statement
/// (not sensitivities: the automatic variables a fork branch refers to)
fn timing_reads(s: &Stmt, out: &mut Vec<Sens>, d: &Design) {
    let t = |tm: &Timing, out: &mut Vec<Sens>| match tm {
        Timing::Delay(e) => expr_reads(e, out, d),
        Timing::Drive(dr) => {
            for e in [&dr.n, &dr.skew, &dr.fired] {
                expr_reads(e, out, d);
            }
            for x in dr.ev.iter().chain(dr.edge.iter().flat_map(|e| e.0.iter())) {
                expr_reads(&x.e, out, d);
            }
            if let Some((_, c)) = &dr.edge {
                expr_reads(c, out, d);
            }
        }
        Timing::Event(terms) | Timing::Repeat(_, terms) => {
            if let Timing::Repeat(n, _) = tm {
                expr_reads(n, out, d);
            }
            for x in terms {
                expr_reads(&x.e, out, d);
                if let Some(i) = &x.iff {
                    expr_reads(i, out, d);
                }
            }
        }
    };
    match s {
        Stmt::Timed(tm, b) => {
            t(tm, out);
            timing_reads(b, out, d);
        }
        Stmt::Nba(_, _, Some(tm)) => t(tm, out),
        Stmt::Block(_, l) | Stmt::Fork(_, l) => l.iter().for_each(|x| timing_reads(x, out, d)),
        Stmt::If(_, a, b) => {
            timing_reads(a, out, d);
            timing_reads(b, out, d);
        }
        Stmt::Case(_, _, items, df) => {
            items.iter().for_each(|x| timing_reads(&x.1, out, d));
            timing_reads(df, out, d);
        }
        Stmt::For(a, _, b, body) => {
            timing_reads(a, out, d);
            timing_reads(b, out, d);
            timing_reads(body, out, d);
        }
        Stmt::While(_, b) | Stmt::DoWhile(b, _) | Stmt::Repeat(_, b) | Stmt::Wait(_, b) | Stmt::Forever(b) | Stmt::Line(_, b) => timing_reads(b, out, d),
        _ => {}
    }
}

const LABEL_BASE: usize = usize::MAX / 2;
thread_local! {
    static LABELS: std::cell::RefCell<Vec<usize>> = std::cell::RefCell::new(Vec::new());
    /// the statements of the design (processes, tasks) where thread code
    /// starts each, by pc in the order lowered: the last one at a pc is the
    /// statement an Op::Exec there runs a copy of (for VPI statement callbacks)
    pub static ORIGINS: std::cell::RefCell<Vec<(usize, *const Stmt)>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl Thread {
    /// child `c` of this thread ended: the pending join (if any) completes
    fn join_done(&mut self, c: ThreadId) -> bool {
        let Some(i) = self.join_set.iter().position(|x| *x == c) else {
            return false;
        };
        self.join_set.swap_remove(i);
        match self.join {
            Some(ForkKind::All) => self.join_set.is_empty(),
            Some(ForkKind::Any) => true,
            _ => false,
        }
    }
}

/// what a `disable` means for the thread executing it
enum Disabled {
    /// it is not in the block
    No,
    /// it was started inside the block: killed
    Killed,
    /// it leaves the frames above call level .0 and continues at pc .1
    Unwind(usize, usize),
}

#[derive(Clone, Copy)]
enum Label {
    ExecTargets,
}

fn resolve_label(x: usize) -> usize {
    if x >= LABEL_BASE && x < usize::MAX - 1_000_000 {
        LABELS.with(|l| l.borrow()[x - LABEL_BASE])
    } else {
        x
    }
}

fn case_cond(kind: CaseKind, sel: &Expr, labels: &[InsideItem]) -> Expr {
    // encoded as a system call evaluated by the kernel's sysfunc
    let mut args = vec![sel.clone()];
    for l in labels {
        match l {
            InsideItem::Val(x) => args.push(x.clone()),
            InsideItem::Range(a, b) => {
                args.push(Expr::new(EK::Sys("$__range".into(), vec![a.clone(), b.clone()]), a.w, a.s));
            }
        }
    }
    let k = match kind {
        CaseKind::Case => "$__case",
        CaseKind::Casez => "$__casez",
        CaseKind::Casex => "$__casex",
        CaseKind::Inside => "$__caseinside",
    };
    Expr::new(EK::Sys(k.into(), args), 1, false)
}

/// entries of the branches of a `fork ... join_none` in a function, and the
/// automatic variables they refer to
pub type FnFork = (Vec<usize>, Rc<Vec<VarId>>);

/// where named blocks are in the thread code (for `disable`)
#[derive(Default)]
pub struct BlockMap {
    /// pc ranges [first op, end) of the lowered copies of each named block
    pub ranges: HashMap<BlockId, Vec<(usize, usize)>>,
    /// repeat counters of the frame on the counter stack before each op
    pub rdepth: Vec<u16>,
}

pub fn lower_program(d: &Design) -> (Vec<Op>, Vec<Option<usize>>, HashMap<FuncId, usize>, Vec<FnFork>, BlockMap) {
    LABELS.with(|l| l.borrow_mut().clear());
    ORIGINS.with(|o| o.borrow_mut().clear());
    let mut lw = Lower { d, code: Vec::new(), rdepth: Vec::new(), depth: 0, blocks: Vec::new(), funcs: &d.funcs, task_entry: HashMap::new(), pending_tasks: Vec::new() };
    let mut fix = Vec::new();
    let mut entries = Vec::new();
    for p in &d.procs {
        if p.sens.is_some() {
            entries.push(None);
            continue;
        }
        let e = lw.here();
        lw.stmt(&p.body, &Ctx::default(), &mut fix);
        // `always` without a static sensitivity loops forever
        if p.kind == PK::Always {
            lw.emit(Op::Jmp(e));
        }
        lw.emit(Op::End);
        entries.push(Some(e));
    }
    // virtual task implementations may be called through any slot
    for c in &d.classes {
        for &f in c.vtable.iter().chain(c.imap.iter().map(|(_, t)| t)) {
            if f != u32::MAX && d.funcs[f as usize].is_task {
                lw.pending_tasks.push(f);
            }
        }
    }
    // branches of `fork ... join_none` in functions (see Design::fn_forks)
    let mut fn_forks = Vec::new();
    for branches in &d.fn_forks {
        let mut entries = Vec::new();
        for b in branches {
            entries.push(lw.here());
            lw.stmt(b, &Ctx::default(), &mut fix);
            lw.emit(Op::End);
        }
        fn_forks.push((entries, Rc::new(lw.fork_autos(branches))));
    }
    // tasks with timing
    while let Some(f) = lw.pending_tasks.pop() {
        if lw.task_entry.contains_key(&f) {
            continue;
        }
        let e = lw.here();
        lw.task_entry.insert(f, e);
        let ret = lw.new_label();
        let ctx = Ctx { ret: Some(ret), ..Default::default() };
        // (the body itself: ORIGINS keeps pointers to its statements)
        let body = &d.funcs[f as usize].body;
        lw.stmt(body, &ctx, &mut fix);
        lw.bind(ret);
        lw.emit(Op::Ret);
    }
    let entries_map = lw.task_entry.clone();
    let mut bm = BlockMap { rdepth: std::mem::take(&mut lw.rdepth), ..Default::default() };
    for (b, start, lbl) in std::mem::take(&mut lw.blocks) {
        bm.ranges.entry(b).or_default().push((start, resolve_label(lbl)));
    }
    let mut code = lw.code;
    for op in code.iter_mut() {
        match op {
            Op::Jmp(t) | Op::JmpIfNot(_, t) | Op::RepeatTest(t) => *t = resolve_label(*t),
            Op::Exec(_, ft) => {
                let f = FlowTargets {
                    brk: ft.brk.map(resolve_label),
                    cont: ft.cont.map(resolve_label),
                    ret: ft.ret.map(resolve_label),
                    blocks: ft.blocks.iter().map(|(b, t)| (*b, resolve_label(*t))).collect(),
                };
                *ft = Rc::new(f);
            }
            Op::Call(f, entry, _, _) => {
                if *entry >= usize::MAX - 1_000_000 {
                    *entry = entries_map[f];
                }
            }
            _ => {}
        }
    }
    let _ = fix;
    (code, entries, entries_map, fn_forks, bm)
}

// ------------------------------------------------------------------ kernel state

#[derive(Debug, Clone, Copy, PartialEq)]
enum Item {
    Proc(ProcId),
    /// a thread and its wait generation when it became ready (a stale entry,
    /// of a thread killed, disabled or woken again since, is skipped)
    Thread(ThreadId, u32),
}

/// storage of an automatic variable owned by threads: shared by reference
/// between a thread and the fork branches that refer to it
type Cell = Rc<std::cell::RefCell<Vec<V>>>;

struct Call {
    ret: usize,
    /// repeat counters on the thread's counter stack at the call
    cdepth: usize,
    outs: Rc<Vec<(LV, VarId)>>,
    /// frame variables of an automatic task: the caller's cells replaced by
    /// this activation (recursion), or None when the thread did not own them
    saved: Option<Vec<(VarId, Cell)>>,
    frame: Vec<VarId>,
    /// reference formals of the task and their bindings (None: copied in
    /// and out)
    refs: Vec<(VarId, Option<eval::RefState>)>,
}

struct Thread {
    pc: usize,
    /// where the thread started (a fork branch's entry)
    start: usize,
    /// a pending `disable` of a block the thread is in: leave the frames
    /// above this call level and continue at this pc (see disable_block)
    unwind: Option<(usize, usize)>,
    calls: Vec<Call>,
    /// bindings of the reference formals of the parent the thread refers to
    refs: Vec<(VarId, eval::RefState)>,
    /// automatic variables owned by this thread: their values live in the
    /// slab while the thread runs and in the cells while it is suspended
    autos: Vec<(VarId, Cell)>,
    counters: Vec<i64>,
    parent: Option<ThreadId>,
    /// children still running (for join / wait fork)
    children: Vec<ThreadId>,
    join: Option<ForkKind>,
    /// the children of the fork statement being joined (join / join_any)
    join_set: Vec<ThreadId>,
    waiting_fork: bool,
    alive: bool,
    /// generation of the current wait; stale waiter entries are ignored
    gen: u32,
    /// previous values of the event terms being waited on
    ev_prev: Vec<V>,
    ev_terms: Option<Rc<Vec<EvTerm>>>,
    wait_cond: Option<Expr>,
    name: Rc<str>,
    /// a thread of a program block: scheduled in the reactive region set
    /// (Reactive / Re-Inactive / Re-NBA, IEEE 1800-2017 §4.4.3)
    prog: Option<u32>,
    /// the thread's random number generator (IEEE 1800-2017 §18.14)
    rs: Rs,
    /// suspended by process::suspend() (IEEE 1800-2017 9.7)
    susp: bool,
    /// it became ready while suspended (a delay expired, a join completed):
    /// resume() schedules it
    held: bool,
}

/// A process's random number generator (IEEE 1800-2017 §18.14): `ur` is the
/// state of $urandom / $urandom_range (iverilog's generator), `x` the
/// xorshift state that seeds randomize(), std::randomize(), shuffle() and
/// the generators of new threads and objects.
///
/// Hierarchical seeding: the static processes of the design get generators
/// derived from the root seed (+ntb_random_seed), their name and their rank
/// among the processes of the same name; a thread created by fork, and an
/// object of a class with random properties or constraints, is seeded with
/// the next value of the creating thread's generator. A process's random
/// sequence thus depends only on its own history (random stability): adding
/// threads or objects elsewhere does not change it.
#[derive(Clone, Copy, Debug)]
pub struct Rs {
    pub x: u32,
    pub ur: i32,
}

impl Rs {
    /// the generator of the first initial process of the top module with the
    /// default seed (the generator of all processes before per-process
    /// generators: $urandom then matches iverilog)
    const LEGACY: Rs = Rs { x: 0x12345678, ur: 0 };
    fn from_u64(s: u64) -> Rs {
        Rs { x: ((s >> 32) as u32).max(1), ur: s as u32 as i32 }
    }
    pub fn to_u64(self) -> u64 {
        ((self.x as u64) << 32) | self.ur as u32 as u64
    }
    pub fn next(&mut self) -> u32 {
        // xorshift
        let mut x = self.x;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.x = x;
        x
    }
    /// the generator of a thread or object created by this process
    pub fn child(&mut self) -> Rs {
        let a = self.next() as u64;
        let b = self.next() as u64;
        Rs::from_u64(splitmix((a << 32) | b))
    }
}

fn splitmix(s: u64) -> u64 {
    let mut z = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// FNV-1a hash of a process name
fn name_hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[derive(Clone, Copy)]
struct DynWaiter {
    tid: ThreadId,
    gen: u32,
}

#[derive(Clone)]
pub struct StaticWaiter {
    pub proc: ProcId,
    pub edge: Edge,
    pub elem: Option<u32>,
    /// a combinational process re-evaluated by the JIT settle pass; skipped
    /// while the JIT reports changes made inside a clock domain
    pub internal: bool,
}

/// the event expression of a wait on an event (unless already a constant
/// handle)
fn ev_term(t: &EvTerm) -> Option<&Expr> {
    match &t.e.k {
        EK::Sys(n, a) if n == "$__ev_state" && a.len() == 1 && !matches!(a[0].k, EK::Const(_)) => Some(&a[0]),
        _ => None,
    }
}

/// the arguments of an event expression selected by a virtual interface
/// (`$__vifsel(k, e1, ..., en)`)
fn vif_term(t: &EvTerm) -> Option<&[Expr]> {
    match &t.e.k {
        EK::Sys(n, a) if n == "$__vifsel" => Some(a),
        _ => None,
    }
}

/// an entry of the NBA region
pub enum Nba {
    W(Target, V),
    /// a write scheduled by vpi_put_value: its value changes are reported to
    /// VPI callbacks once the active region has run (Kernel::vpi_deferred)
    Vpi(Target, V),
    /// commit the shadow state of JIT clock domain d
    Jit(u32),
    /// `->> e`: trigger the event object
    Ev(u64),
}

enum Future {
    /// resume a thread (its generation: a killed thread's id may be reused)
    Wake(ThreadId, u32),
    Nba(Vec<(Target, V)>),
    /// a delayed write of vpi_put_value (see Nba::Vpi)
    VpiNba(Vec<(Target, V)>),
    /// `->> #d e`: trigger the event object in the NBA region
    Ev(u64),
    /// delayed update of a continuous assignment (process, generation)
    Assign(ProcId, u32, Vec<(Target, V)>),
    /// scheduled transitions of a delay node (specify_path.rs)
    Spec(u32),
}

struct VarMeta {
    base: usize,
    nw: usize,
    stride: usize,
    elems: usize,
}

struct Monitor {
    args: Vec<Expr>,
    fmt_args: Vec<Expr>,
    scope: Rc<str>,
    conv: char,
    last: Option<Vec<V>>,
}


pub struct Kernel {
    pub d: Rc<Design>,
    meta: Vec<VarMeta>,
    /// reference formals bound to an actual: the variable and element
    /// offset they alias (their storage, `meta`, is the actual's)
    ref_tgt: HashMap<VarId, (VarId, usize)>,
    /// the own storage of the reference formals that were ever bound
    ref_orig: HashMap<VarId, [usize; 4]>,
    pub slab: Vec<u64>,
    code: Rc<Vec<Op>>,
    /// the code of the threads of pending event-controlled non-blocking
    /// assignments, and their state: (event, occurrences still to wait
    /// for, the update)
    ev_nba_pc: usize,
    ev_nbas: HashMap<ThreadId, (Rc<Vec<EvTerm>>, u64, Vec<(Target, V)>, u64, Option<(Rc<Vec<EvTerm>>, Expr)>)>,
    /// threads waiting for the Observed region of the current time step
    /// (clocking blocks: `$__observed`)
    observed_q: Vec<(ThreadId, u32)>,
    /// see lower_program
    fn_forks: Vec<FnFork>,
    /// automatic variables of threads forked by functions still running
    /// (with the call depth of the function frame)
    fn_fork_pending: Vec<(u32, Vec<(VarId, Cell)>)>,
    entries: Vec<Option<usize>>,
    /// entry points of tasks with timing
    task_entry: HashMap<FuncId, usize>,
    /// see lower_program
    blocks: BlockMap,
    /// threads that ended (or were killed) since the last process status check
    pub thread_serial: Vec<u64>,
    /// the handle returned by process::self() for a process (by serial)
    proc_handles: HashMap<u64, u64>,
    next_serial: u64,
    /// process objects exist: thread ends notify the heap pseudo variable
    pub procs_used: bool,
    killed: std::collections::HashSet<u64>,
    threads: Vec<Thread>,
    free_threads: Vec<ThreadId>,
    pub static_waiters: Vec<Vec<StaticWaiter>>,
    dyn_waiters: Vec<Vec<DynWaiter>>,
    pub proc_scheduled: Vec<bool>,
    /// level of each combinational process (see ir::comb_levels)
    pub comb_level: Vec<Option<u32>>,
    /// pending combinational processes, bucketed by level
    pub comb_q: Vec<Vec<ProcId>>,
    comb_min: usize,
    comb_pending: usize,
    active: VecDeque<Item>,
    inactive: VecDeque<Item>,
    pub nba: Vec<Nba>,
    /// per-variable flags read by compiled code: bit0 = observed by something
    /// outside the JIT settle pass (wake-up required), bit1 = read by a settled
    /// combinational process, bit2 = written by 2-state compiled code,
    /// bit3 = read by a settled process that has not run yet (jit_started)
    pub jit_flags: Vec<u8>,
    /// per process: whether a settled `always @*` (no run at start) has been
    /// woken (an input changed) at least once; the JIT settle pass runs it
    /// only then, like the interpreter. Allocated once by the JIT (compiled
    /// code holds its address).
    pub jit_started: Vec<u8>,
    /// set while the JIT reports changes from a clock domain or settle pass
    pub skip_internal: bool,
    /// thread code statements (Op::Exec, by pc) the JIT may run (JitHook::exec)
    pub jit_ops: Vec<bool>,
    /// variables forced through VPI whose compiled writers still have to be
    /// handed back to the interpreter (JitHook::deopt)
    pub jit_deopt: Vec<VarId>,
    /// the JIT is installed (Kernel::jit is None while it runs)
    pub jit_on: bool,
    /// forced variables compiled code may have written directly (it was
    /// running when the force came, or commits a clock domain handed back to
    /// the interpreter), with their values before: see jit_force_fix
    pub jit_fix: Vec<(VarId, V)>,
    /// the same for forced elements of arrays (variable, element, value)
    pub jit_fix_el: Vec<(VarId, usize, V)>,
    /// per variable: written by a continuous assignment (computed at the
    /// first release, see released_bit)
    cont_driven: Option<Vec<bool>>,
    future: BTreeMap<u64, Vec<Future>>,
    /// emptied event lists of past time slots, reused (no allocation per time slot)
    future_pool: Vec<Vec<Future>>,
    /// the emptied NBA queue, reused
    nba_spare: Vec<Nba>,
    to_check: Vec<ThreadId>,
    pub time: u64,
    pub finished: bool,
    pub out: std::io::BufWriter<std::io::Stdout>,
    /// $strobe / $fstrobe (file descriptor) texts to format in the postponed region
    strobe_q: Vec<(Vec<Expr>, char, Rc<str>, Option<u32>)>,
    /// directories searched by $readmemb/$readmemh ($readmempath)
    readmem_path: Vec<String>,
    /// active $fmonitor tasks: file descriptor, monitor
    fmonitors: Vec<(u32, Monitor)>,
    /// deferred assertion report queue: (owner process, final, action with
    /// its arguments captured); see `$__deferred`
    deferred_q: Vec<(u64, bool, Stmt, u32)>,
    /// the process running now, as an owner of deferred assertion reports
    defer_owner: u64,
    monitor: Option<Monitor>,
    monitor_on: bool,
    /// $monitoroff was called in this time step: report a pending change once more
    monitor_flush: bool,
    /// root seed (+ntb_random_seed); None: the default seed
    root_seed: Option<u64>,
    /// generators of the static processes (by ProcId)
    proc_rs: Vec<Rs>,
    /// generator used outside processes (continuous assignments, VPI ...)
    glob_rs: Rs,
    call_depth: u32,
    files: HashMap<u32, std::io::BufWriter<std::fs::File>>,
    read_files: HashMap<u32, (Vec<u8>, usize)>,
    next_fd: u32,
    plusargs: Vec<String>,
    vcd: Option<wave::Wave>,
    /// variables selected by $dumpvars; the dump starts in the postponed region
    dump_sel: Option<wave::DumpSel>,
    /// $dumpports files
    port_dumps: Vec<dumpports::PortDump>,
    /// $dumplimit
    dump_limit: Option<u64>,
    /// --fst: dump files are written in the FST format
    pub dump_fst: bool,
    /// --wave: the $dump... tasks of the design are ignored (Some(true): said so)
    dump_cli: Option<bool>,
    vcd_path: String,
    dirty: Vec<VarId>,
    dirty_mark: Vec<bool>,
    pub max_time: Option<u64>,
    /// delta cycles allowed in one time step (0: any number)
    max_deltas: u64,
    /// rounds of running ready processes in this time step (see count_delta)
    deltas: u64,
    /// entries of `active` / of the combinational queues left in the round
    active_left: usize,
    comb_left: usize,
    /// past max_deltas: the processes and threads run since, by name
    loop_trace: Option<std::collections::BTreeSet<String>>,
    /// a signal ended the simulation: the signal and where it was, for a message
    pub interrupted: Option<(i32, String)>,
    pub stats: Stats,
    cur_thread: Option<ThreadId>,
    /// a thread is executing (its automatic variables are in the slab)
    running: bool,
    pub heap: crate::heap::Heap,
    pub errors: u32,
    /// $fatal was called (exit status 1)
    pub fatal: bool,
    pub jit: Option<Box<dyn JitHook>>,
    /// concurrent assertion runtime (None without assertions)
    pub sva: Option<Box<crate::sva::Sva>>,
    /// $timeformat: units, precision, suffix, minimum width
    timeformat: (i32, usize, String, usize),
    /// the static process being run
    cur_proc: Option<ProcId>,
    /// generation of the pending delayed update of each delayed continuous
    /// assignment: a newer evaluation cancels the older update (inertial delay)
    ca_gen: HashMap<ProcId, u32>,
    /// the values of the pending delayed update of each delayed continuous
    /// assignment (while it is pending)
    ca_pend: HashMap<ProcId, Vec<V>>,
    /// per variable: has forced / procedurally assigned bits
    forced: Vec<bool>,
    force_state: HashMap<VarId, ForceState>,
    /// elements of unpacked arrays forced through VPI
    elem_force: HashMap<(VarId, usize), ElemForce>,
    /// forced variables written or (re)forced in this time slot: like
    /// iverilog, $monitor reports them even when the value is unchanged
    force_poked: Vec<VarId>,
    /// implicit seed of $random (shared by all processes, as in Verilog)
    seed_random: i32,
    /// functional coverage runtime (None without covergroups)
    pub cover: Option<Box<crate::cover::Cover>>,
    /// code coverage runtime (see codecov.rs; created on first use)
    pub ccov: Option<Box<crate::codecov::State>>,
    /// a runtime error raised while the JIT ran interpreted code: ends the run
    /// with this error, as the interpreter would
    jit_err: Option<String>,
    /// 2-state mode (--two-state): x/z initial values became 0
    pub two_state: bool,
    /// VPI is attached (see vpi.rs): its callbacks run at the region hooks
    pub vpi_on: bool,
    /// VPI statement callbacks (cbStmt) are registered: the interpreter
    /// reports the statements it starts (Env::stmt_hook)
    pub vpi_stmt: bool,
    /// VPI: per variable, the number of value-change callbacks on it
    /// (empty while no callback was ever registered)
    pub vpi_watch: Vec<u32>,
    /// VPI: changed elements of watched variables, reported at the next
    /// safe point (never while a process is half-way through a step)
    pub vpi_changes: Vec<(VarId, usize)>,
    /// each change of a watched element with the value it changed to (a
    /// change that does not last within a process step is reported too)
    pub vpi_vals: Vec<(VarId, usize, V)>,
    /// changes made by VPI callbacks (vpi_put_value), reported once the
    /// active region has run what they woke (see crate::vpi::deferred)
    pub vpi_deferred: Vec<(VarId, usize, V)>,
    /// event objects triggered and forces / releases (variable, release)
    /// since the last VPI dispatch (cbValueChange on named events, cbForce,
    /// cbRelease); each also queues a dummy entry in vpi_changes
    pub vpi_events: Vec<u64>,
    pub vpi_forces: Vec<(VarId, bool)>,
    /// VPI: forced values of variables forced through vpi_put_value
    vpi_forced: HashMap<VarId, V>,
    /// reactive region set: threads of program blocks
    reactive_q: VecDeque<Item>,
    re_inactive: VecDeque<Item>,
    re_nba: Vec<Nba>,
    /// per program instance: initial procedures still running
    prog_live: Vec<u32>,
    /// specify blocks: path delay and timing check state
    pub specify: Option<Box<crate::specify::SpecRt>>,
}

/// Interface for natively compiled static processes.
pub trait JitHook {
    /// run process p if it was compiled; returns false if the interpreter should run it
    fn run(&mut self, k: &mut Kernel, p: ProcId) -> bool;
    /// NBA region: commit clock domain `dom` (see Nba::Jit)
    fn commit(&mut self, k: &mut Kernel, dom: u32);
    /// end of an NBA batch that contained commits: re-evaluate combinational logic
    fn settle(&mut self, k: &mut Kernel);
    /// run the thread code statement at `pc` (marked in Kernel::jit_ops) if
    /// it is compiled; false if the interpreter should run it
    fn exec(&mut self, _k: &mut Kernel, _pc: usize) -> bool {
        false
    }
    /// the variables of Kernel::jit_deopt were forced through VPI: hand
    /// everything compiled that writes them back to the interpreter
    fn deopt(&mut self, k: &mut Kernel) {
        k.jit_deopt.clear();
    }
    /// hand every compiled process back to the interpreter (VPI statement
    /// callbacks)
    fn deopt_all(&mut self, _k: &mut Kernel) {}
    /// hand back the compiled code that may assign `v` more than once in a
    /// run (a value-change callback must see each change)
    fn deopt_glitch(&mut self, _k: &mut Kernel, _v: VarId) {}
    /// a VPI deposit to `v`: hand back the settle pass if it writes `v`
    fn deopt_deposit(&mut self, _k: &mut Kernel, _v: VarId) {}
}

#[derive(Default, Debug)]
pub struct Stats {
    pub proc_runs: u64,
    pub thread_steps: u64,
    pub writes: u64,
    pub nba: u64,
    pub time_slots: u64,
    /// garbage collections, objects freed by them, objects live after the last one
    pub gc_runs: u64,
    pub gc_freed: u64,
    pub gc_live: u64,
    /// strings freed by the collections, strings live after the last one
    pub str_freed: u64,
    pub str_live: u64,
}

pub struct SimOptions {
    /// 2-state initialization: x/z initial values become 0 (--two-state)
    pub two_state: bool,
    pub max_time: Option<u64>,
    pub max_deltas: u64,
    pub plusargs: Vec<String>,
}

impl Kernel {
    pub fn new(d: Rc<Design>, opts: SimOptions) -> Kernel {
        crate::eval::set_bindings(&d.insts);
        let mut meta = Vec::with_capacity(d.vars.len());
        let mut base = 0usize;
        for v in &d.vars {
            let nw = val::nwords(v.w).max(1);
            let elems = v.elems();
            meta.push(VarMeta { base, nw, stride: 2 * nw, elems });
            base += 2 * nw * elems;
        }
        let mut slab = vec![0u64; base];
        for (i, v) in d.vars.iter().enumerate() {
            let m = &meta[i];
            for e in 0..m.elems {
                let init = match &v.arr_init {
                    Some(ai) => ai.get(e).unwrap_or(&v.init),
                    None => &v.init,
                };
                let o = m.base + e * m.stride;
                for k in 0..m.nw {
                    let (a, b) = (init.a_word(k), init.b_word(k));
                    if opts.two_state && v.kind == VKind::Logic && !d.is_four_state(i as VarId) {
                        slab[o + k] = a & !b;
                        slab[o + m.nw + k] = 0;
                    } else {
                        slab[o + k] = a;
                        slab[o + m.nw + k] = b;
                    }
                }
            }
        }
        let (mut code, entries, task_entry, fn_forks, blocks) = lower_program(&d);
        let ev_nba_pc = code.len();
        code.push(Op::EvNba);
        let comb_level = crate::ir::comb_levels(&d);
        let nvars = d.vars.len();
        let nprocs = d.procs.len();
        let mut k = Kernel {
            meta,
            ref_tgt: HashMap::new(),
            ref_orig: HashMap::new(),
            slab,
            code: Rc::new(code),
            ev_nba_pc,
            ev_nbas: HashMap::new(),
            observed_q: Vec::new(),
            entries,
            task_entry,
            fn_forks,
            blocks,
            fn_fork_pending: Vec::new(),
            thread_serial: Vec::new(),
            proc_handles: HashMap::new(),
            next_serial: 1,
            procs_used: false,
            killed: Default::default(),
            threads: Vec::new(),
            free_threads: Vec::new(),
            static_waiters: vec![Vec::new(); nvars],
            dyn_waiters: vec![Vec::new(); nvars],
            proc_scheduled: vec![false; nprocs],
            comb_q: vec![Vec::new(); comb_level.iter().flatten().map(|l| *l as usize + 1).max().unwrap_or(0)],
            comb_level,
            comb_min: usize::MAX,
            comb_pending: 0,
            active: VecDeque::new(),
            inactive: VecDeque::new(),
            nba: Vec::new(),
            jit_flags: vec![0; nvars],
            jit_started: Vec::new(),
            skip_internal: false,
            jit_ops: Vec::new(),
            jit_deopt: Vec::new(),
            jit_on: false,
            jit_fix: Vec::new(),
            jit_fix_el: Vec::new(),
            cont_driven: None,
            future: BTreeMap::new(),
            future_pool: Vec::new(),
            nba_spare: Vec::new(),
            to_check: Vec::new(),
            time: 0,
            finished: false,
            out: std::io::BufWriter::with_capacity(1 << 16, std::io::stdout()),
            strobe_q: Vec::new(),
            fmonitors: Vec::new(),
            readmem_path: Vec::new(),
            deferred_q: Vec::new(),
            defer_owner: 0,
            monitor: None,
            monitor_on: true,
            monitor_flush: false,
            root_seed: None,
            proc_rs: Vec::new(),
            glob_rs: Rs::LEGACY,
            call_depth: 0,
            files: HashMap::new(),
            read_files: HashMap::new(),
            next_fd: 3,
            plusargs: opts.plusargs,
            vcd: None,
            dump_sel: None,
            port_dumps: Vec::new(),
            dump_limit: None,
            dump_fst: false,
            dump_cli: None,
            vcd_path: "dump.vcd".into(),
            dirty: Vec::new(),
            dirty_mark: vec![false; nvars],
            max_time: opts.max_time,
            max_deltas: opts.max_deltas,
            deltas: 0,
            active_left: 0,
            comb_left: 0,
            loop_trace: None,
            interrupted: None,
            stats: Stats::default(),
            cur_thread: None,
            running: false,
            heap: crate::heap::Heap::default(),
            errors: 0,
            fatal: false,
            jit: None,
            sva: None,
            timeformat: (d.precision, 0, String::new(), 20),
            cur_proc: None,
            ca_gen: HashMap::new(),
            ca_pend: HashMap::new(),
            forced: vec![false; nvars],
            force_state: HashMap::new(),
            elem_force: HashMap::new(),
            force_poked: Vec::new(),
            seed_random: 0,
            cover: None,
            ccov: None,
            jit_err: None,
            two_state: opts.two_state,
            vpi_on: false,
            vpi_stmt: false,
            vpi_watch: Vec::new(),
            vpi_changes: Vec::new(),
            vpi_vals: Vec::new(),
            vpi_deferred: Vec::new(),
            vpi_events: Vec::new(),
            vpi_forces: Vec::new(),
            vpi_forced: HashMap::new(),
            reactive_q: VecDeque::new(),
            re_inactive: VecDeque::new(),
            re_nba: Vec::new(),
            prog_live: vec![0; d.n_programs as usize],
            specify: crate::specify::SpecRt::new(&d),
            d,
        };
        for (pi, p) in k.d.procs.iter().enumerate() {
            if let Some(sens) = &p.sens {
                for s in sens {
                    k.static_waiters[s.var as usize].push(StaticWaiter { proc: pi as ProcId, edge: s.edge, elem: s.elem, internal: false });
                }
            }
        }
        k.sva = crate::sva::Sva::new(&mut k);
        k.cover = crate::cover::Cover::new(&k);
        // +ntb_random_seed=N: seed of $urandom / $random / randomize()
        let seed = k.plusargs.iter().find_map(|p| p.strip_prefix("ntb_random_seed=").and_then(|x| x.trim().parse::<u64>().ok()));
        k.root_seed = seed;
        k.seed_procs();
        k
    }

    /// the generators of the static processes and the global one
    fn seed_procs(&mut self) {
        let root = match self.root_seed {
            Some(sd) => splitmix(sd ^ 0x5851_F42D_4C95_7F2D),
            None => 0,
        };
        let first = format!("{}.initial", self.d.top);
        let mut rank: HashMap<&str, u64> = HashMap::new();
        let mut out = Vec::with_capacity(self.d.procs.len());
        for p in &self.d.procs {
            let r = rank.entry(p.name.as_str()).or_insert(0);
            let j = *r;
            *r += 1;
            out.push(if self.root_seed.is_none() && j == 0 && p.name == first {
                Rs::LEGACY
            } else {
                Rs::from_u64(splitmix(root ^ name_hash(&p.name) ^ j.wrapping_mul(0x9E37_79B9_7F4A_7C15)))
            });
        }
        self.proc_rs = out;
        if self.root_seed.is_some() {
            self.glob_rs = Rs::from_u64(splitmix(root ^ name_hash("$root")));
        }
    }

    /// the generator of the running process (IEEE 1800-2017 §18.14)
    fn cur_rs(&mut self) -> &mut Rs {
        if let Some(p) = self.cur_proc {
            if (p as usize) < self.proc_rs.len() {
                return &mut self.proc_rs[p as usize];
            }
        } else if self.running {
            if let Some(t) = self.cur_thread {
                return &mut self.threads[t as usize].rs;
            }
        }
        &mut self.glob_rs
    }

    /// the generator of process object `h` (the running process's when `h`
    /// is not a live thread other than a static process being run)
    fn proc_rs_of(&mut self, h: Option<u64>) -> &mut Rs {
        if let Some(crate::heap::Obj::Process(tid, serial)) = h.and_then(|h| self.heap.get(h)) {
            let (tid, serial) = (*tid, *serial);
            let live = self.thread_serial.get(tid as usize) == Some(&serial) && self.threads[tid as usize].alive;
            let static_self = self.cur_proc.is_some() && self.cur_thread == Some(tid);
            if live && !static_self {
                return &mut self.threads[tid as usize].rs;
            }
        }
        self.cur_rs()
    }

    // ------------------------------------------------------------ JIT support

    /// a compiled process changed element `off` of `v`; old/new are the LSB
    /// planes packed as a | b << 1 (new2 bits 2, 3: see below)
    pub fn jit_changed(&mut self, v: VarId, off: usize, old2: u64, new2: u64) {
        // (compiled code writes no variable with forced bits but one forced
        // through VPI while it ran, or in a clock domain commit already
        // queued: jit_force_fix restores the forced value and reports what changed)
        if self.forced[v as usize] {
            return;
        }
        let (o, n) = ((old2 & 1 != 0, old2 & 2 != 0), (new2 & 1 != 0, new2 & 2 != 0));
        // bits 2 and 3 of new2: bit 0 had a posedge / negedge in between, in
        // a change that did not last (x = 0; x = 1 with x = 1 before); the
        // interpreter, assigning one by one, woke waiters on both edges.
        // Neither edge alone can be missing from old -> new: a posedge with
        // no negedge in between ends higher (0 < x, z < 1) than it started
        let (pos, neg) = (new2 & 4 != 0, new2 & 8 != 0);
        if pos && neg {
            // through 1 and 0 (or 0 and 1): a posedge and a negedge
            let (one, zero) = ((true, false), (false, false));
            let first = if o == one { zero } else { one };
            let second = if first == one { zero } else { one };
            self.notify(v, off, o, first);
            self.notify(v, off, first, second);
            if second != n {
                self.notify(v, off, second, n);
            }
            return;
        }
        self.notify(v, off, o, n);
    }

    /// a compiled process outside a clock domain made a non-blocking
    /// assignment of the bits in `mask` (contiguous) of element `off` of `v`
    pub fn jit_nba(&mut self, v: VarId, off: usize, mask: u64, a: u64, b: u64) {
        if mask == 0 {
            return;
        }
        let lo = mask.trailing_zeros();
        let n = 64 - mask.leading_zeros() - lo;
        let w = self.d.vars[v as usize].w;
        let t = Target { var: v, off, lo: lo as i64, n, full: lo == 0 && n == w, valid: true, cel: None };
        self.nba.push(Nba::W(t, V::N((a >> lo) & val::mask(n), (b >> lo) & val::mask(n))));
    }

    /// element `off` of variable `vi` changed: the settled processes waiting
    /// on it that never ran are woken now (see jit_started), even while the
    /// JIT runs (skip_internal)
    #[cold]
    fn jit_start_waiters(&mut self, vi: usize, off: usize) {
        let n = self.static_waiters[vi].len();
        for i in 0..n {
            let w = &self.static_waiters[vi][i];
            let p = w.proc as usize;
            if p < self.jit_started.len() && self.jit_started[p] == 0 && w.edge == Edge::Any && w.elem.map_or(true, |e| e as usize == off) {
                self.jit_mark_started(p);
            }
        }
        self.jit_refresh_watch(vi);
    }

    /// settled process `p` has been woken (see jit_started); bit 3 of
    /// jit_flags goes from the inputs no other such process waits on
    #[cold]
    pub fn jit_mark_started(&mut self, p: usize) {
        if self.jit_started[p] != 0 {
            return;
        }
        self.jit_started[p] = 1;
        let d = self.d.clone();
        for s in d.procs[p].sens.as_deref().unwrap_or(&[]) {
            self.jit_refresh_watch(s.var as usize);
        }
    }

    fn jit_refresh_watch(&mut self, vi: usize) {
        let started = &self.jit_started;
        if !self.static_waiters[vi].iter().any(|w| (w.proc as usize) < started.len() && started[w.proc as usize] == 0) {
            self.jit_flags[vi] &= !8;
        }
    }

    /// masked write of a 1-word element (clock-domain commit); notifies on change
    pub fn jit_write(&mut self, v: VarId, off: usize, mask: u64, a: u64, b: u64) {
        let m = &self.meta[v as usize];
        let o = m.base + off * m.stride;
        let (oa, ob) = (self.slab[o], self.slab[o + 1]);
        let na = (oa & !mask) | (a & mask);
        let nb = (ob & !mask) | (b & mask);
        if na != oa || nb != ob {
            self.slab[o] = na;
            self.slab[o + 1] = nb;
            if self.jit_flags[v as usize] & 9 != 0 {
                self.notify(v, off, (oa & 1 != 0, ob & 1 != 0), (na & 1 != 0, nb & 1 != 0));
            }
        }
    }

    /// the simulation ends, in a call made by compiled code
    fn jit_finish(&mut self) {
        self.finished = true;
        crate::interrupt::leave_compiled();
    }

    /// compiled code left a loop at `loc` (see interrupt.rs)
    pub fn jit_left_loop(&mut self, loc: crate::ast::Loc) {
        if crate::interrupt::raised() && self.jit_err.is_none() {
            self.jit_err = Some(format!("{} [at file {} line {}]", crate::interrupt::ERR, loc.file, loc.line));
            self.finished = true;
        }
    }

    /// run a statement of a compiled process with the interpreter
    pub fn jit_exec(&mut self, st: &Stmt) {
        // after a run-time error the rest of the compiled step has no effect
        // that can be seen
        if self.jit_err.is_some() {
            return;
        }
        let mut ev = Ev::new(self);
        match ev.exec(st) {
            Ok(Flow::Finish) => self.jit_finish(),
            Ok(_) => {}
            Err(e) => {
                if self.jit_err.is_none() {
                    self.jit_err = Some(e);
                }
                self.jit_finish();
            }
        }
    }

    /// evaluate an expression for compiled code (a DPI call with outputs)
    /// (the result goes to the function's result variable in the slab,
    /// where compiled code reads it)
    pub fn jit_eval(&mut self, e: &Expr) {
        match Ev::new(self).eval(e) {
            Ok(v) => {
                if let EK::Call(f, _) = &e.k {
                    if let Some(r) = self.d.funcs[*f as usize].ret {
                        self.put(r, 0, v);
                    }
                }
            }
            Err(e) => {
                if self.jit_err.is_none() {
                    self.jit_err = Some(e);
                }
                self.jit_finish();
            }
        }
    }

    /// a tagged union member access in compiled code found the tag `tag`
    /// (`unknown`: x/z) instead of the member's (`e`: `$__tagget` /
    /// `$__tagchk`): a run-time error that ends the simulation
    /// (in the process whose body is `body`)
    pub fn jit_tag_error(&mut self, e: &Expr, tag: u64, unknown: bool, body: *const Stmt) {
        if let EK::Sys(n, a) = &e.k {
            let c = |x: &Expr| match &x.k {
                EK::Const(v) => v.lo() as usize,
                _ => 0,
            };
            let names = match &a[2].k {
                EK::Const(v) => crate::value::to_str(a[2].w, v),
                _ => String::new(),
            };
            let names: Vec<&str> = names.split(',').collect();
            let cur = if unknown { None } else { Some(tag as usize) };
            let m = crate::eval::tag_mismatch(&names, c(&a[1]), cur, n == "$__tagget");
            let m = format!("{} [at file {} line {}]", m, c(&a[4]), c(&a[3]));
            let m = match self.d.procs.iter().find(|p| std::ptr::eq(&p.body, body)) {
                Some(p) => format!("{}: {}", p.name, m),
                None => m,
            };
            if self.jit_err.is_none() {
                self.jit_err = Some(m);
            }
        }
        self.jit_finish();
    }

    /// run static process `p`, which is compiled but has no function yet, with
    /// the interpreter; non-blocking assignments go to `inbox` if given
    pub fn jit_interp(&mut self, p: ProcId, inbox: Option<&mut Vec<Nba>>) {
        let d = self.d.clone();
        let saved = self.cur_proc.replace(p);
        let n0 = self.nba.len();
        let mut ev = Ev::new(self);
        let r = ev.exec(&d.procs[p as usize].body);
        self.cur_proc = saved;
        if let Some(ib) = inbox {
            ib.extend(self.nba.drain(n0..));
        }
        match r {
            Ok(Flow::Finish) => self.jit_finish(),
            Ok(_) => {}
            Err(e) => {
                if self.jit_err.is_none() {
                    self.jit_err = Some(format!("{}: {}", d.procs[p as usize].name, e));
                }
                self.jit_finish();
            }
        }
    }

    /// commit non-blocking assignments made by jit_interp
    pub fn jit_store_nba(&mut self, l: &mut Vec<Nba>) {
        for it in l.drain(..) {
            if let Nba::W(t, x) = it {
                let mut ev = Ev::new(self);
                ev.store(&t, x);
            }
        }
    }

    /// the statement Op::Exec at `pc` runs a copy of (VPI statement callbacks)
    pub fn exec_root(&self, pc: usize) -> Option<*const Stmt> {
        match self.code.get(pc) {
            Some(Op::Exec(s, _)) => Some(Rc::as_ptr(s)),
            _ => None,
        }
    }

    /// a value-change callback watches `v`: compiled code that may assign it
    /// more than once in a run goes back to the interpreter, which reports
    /// every change
    pub fn jit_deopt_glitch(&mut self, v: VarId) {
        if let Some(mut j) = self.jit.take() {
            j.deopt_glitch(self, v);
            self.jit = Some(j);
        }
    }

    /// a VPI deposit to `v` (see Jit::deopt_deposit)
    pub fn jit_deopt_deposit(&mut self, v: VarId) {
        if let Some(mut j) = self.jit.take() {
            j.deopt_deposit(self, v);
            self.jit = Some(j);
        }
    }

    /// from now on the interpreter runs everything (VPI statement callbacks)
    pub fn jit_deopt_all(&mut self) {
        if let Some(mut j) = self.jit.take() {
            j.deopt_all(self);
            self.jit = Some(j);
        }
        self.jit_ops.iter_mut().for_each(|x| *x = false);
    }

    /// run the thread code statement at `pc` compiled (see jit_ops); false if not compiled yet
    fn jit_run_op(&mut self, pc: usize) -> bool {
        match self.jit.take() {
            Some(mut j) => {
                let done = j.exec(self, pc);
                self.jit = Some(j);
                done
            }
            None => false,
        }
    }

    /// the thread code (statements of Op::Exec may be compiled, see jit_ops)
    pub fn jit_code(&self) -> Rc<Vec<Op>> {
        self.code.clone()
    }

    /// schedule static process `p` (the JIT runs it like a woken process)
    pub fn jit_schedule(&mut self, p: ProcId) {
        self.schedule_proc(p)
    }

    /// make room for `n` extra (pseudo-)processes run by the JIT; returns the first id
    pub fn jit_add_procs(&mut self, n: usize) -> ProcId {
        let first = self.proc_scheduled.len() as ProcId;
        for _ in 0..n {
            self.proc_scheduled.push(false);
            self.comb_level.push(None);
        }
        first
    }

    /// apply a write scheduled by vpi_put_value; its value changes wait in
    /// vpi_deferred
    fn vpi_store(&mut self, t: Target, x: V) {
        let n = self.vpi_vals.len();
        let mut ev = Ev::new(self);
        ev.store(&t, x);
        let ch = self.vpi_vals.split_off(n);
        self.vpi_deferred.extend(ch);
    }

    /// schedule a plain write of `x` into target `t` in the NBA region of
    /// time `at` (timing-check timers)
    pub fn nba_schedule(&mut self, at: u64, t: Target, x: V) {
        if at <= self.time {
            self.nba.push(Nba::W(t, x));
        } else {
            self.future.entry(at).or_default().push(Future::Nba(vec![(t, x)]));
        }
    }

    /// VPI: schedule a write of `x` into target `t` in the NBA region of time `at`
    pub fn vpi_schedule(&mut self, at: u64, t: Target, x: V) {
        if at <= self.time {
            self.nba.push(Nba::Vpi(t, x));
        } else {
            self.future.entry(at).or_default().push(Future::VpiNba(vec![(t, x)]));
        }
    }

    pub fn var_base(&self, v: VarId) -> (usize, usize, usize) {
        let m = &self.meta[v as usize];
        (m.base, m.nw, m.stride)
    }

    fn spawn(&mut self, pc: usize, parent: Option<ThreadId>, name: Rc<str>) -> ThreadId {
        let t = Thread {
            pc,
            start: pc,
            unwind: None,
            calls: Vec::new(),
            refs: Vec::new(),
            autos: Vec::new(),
            counters: Vec::new(),
            parent,
            children: Vec::new(),
            join: None,
            join_set: Vec::new(),
            waiting_fork: false,
            alive: true,
            gen: 0,
            ev_prev: Vec::new(),
            ev_terms: None,
            wait_cond: None,
            susp: false,
            held: false,
            name,
            prog: parent.and_then(|p| self.threads[p as usize].prog),
            // a forked thread is seeded from its parent (static processes: see init)
            rs: match parent {
                Some(p) => self.threads[p as usize].rs.child(),
                None => self.glob_rs.child(),
            },
        };
        let id = match self.free_threads.pop() {
            Some(id) => {
                let g = self.threads[id as usize].gen;
                self.threads[id as usize] = t;
                self.threads[id as usize].gen = g.wrapping_add(1);
                id
            }
            None => {
                self.threads.push(t);
                (self.threads.len() - 1) as ThreadId
            }
        };
        if self.thread_serial.len() <= id as usize {
            self.thread_serial.resize(id as usize + 1, 0);
        }
        self.thread_serial[id as usize] = self.next_serial;
        self.next_serial += 1;
        id
    }

    /// a thread ended or was killed: wake up processes awaiting it
    fn proc_ended(&mut self) {
        if self.procs_used {
            if let Some(h) = self.d.heap_var {
                self.touch(h);
            }
        }
    }

    /// state of the process object `h` (std::process::state)
    fn proc_status(&self, h: u64) -> u64 {
        match self.heap.get(h) {
            Some(crate::heap::Obj::Process(tid, serial)) => {
                let (tid, serial) = (*tid as usize, *serial);
                if self.thread_serial.get(tid) == Some(&serial) && self.threads[tid].alive {
                    if self.threads[tid].susp {
                        3
                    } else if self.cur_thread == Some(tid as ThreadId) && self.running {
                        1
                    } else {
                        2
                    }
                } else if self.killed.contains(&serial) {
                    4
                } else {
                    0
                }
            }
            _ => 0,
        }
    }

    fn schedule_proc(&mut self, p: ProcId) {
        if !self.proc_scheduled[p as usize] {
            self.proc_scheduled[p as usize] = true;
            if let Some(l) = self.comb_level[p as usize] {
                let l = l as usize;
                self.comb_q[l].push(p);
                self.comb_pending += 1;
                if l < self.comb_min {
                    self.comb_min = l;
                }
                return;
            }
            self.active.push_back(Item::Proc(p));
        }
    }

    // ------------------------------------------------------------ writes and notification

    /// called on every value change of element `off` of `v`
    #[inline]
    pub fn notify(&mut self, v: VarId, off: usize, old_lsb: (bool, bool), new_lsb: (bool, bool)) {
        self.stats.writes += 1;
        let vi = v as usize;
        if !self.vpi_watch.is_empty() && self.vpi_watch[vi] != 0 {
            self.vpi_changes.push((v, off));
            let x = self.get(v, off);
            self.vpi_vals.push((v, off, x));
        }
        if self.jit_flags[vi] & 8 != 0 {
            self.jit_start_waiters(vi, off);
        }
        if !self.static_waiters[vi].is_empty() {
            let pos = is_posedge(old_lsb, new_lsb);
            let neg = is_negedge(old_lsb, new_lsb);
            let n = self.static_waiters[vi].len();
            for i in 0..n {
                let w = &self.static_waiters[vi][i];
                if w.internal && self.skip_internal {
                    continue;
                }
                if let Some(e) = w.elem {
                    if e as usize != off {
                        continue;
                    }
                }
                let hit = match w.edge {
                    Edge::Any => true,
                    Edge::Pos => pos,
                    Edge::Neg => neg,
                };
                if hit {
                    let p = w.proc;
                    self.schedule_proc(p);
                }
            }
        }
        if !self.dyn_waiters[vi].is_empty() {
            let ws = std::mem::take(&mut self.dyn_waiters[vi]);
            let mut keep = Vec::with_capacity(ws.len());
            for w in ws {
                let t = &self.threads[w.tid as usize];
                if !t.alive || t.gen != w.gen {
                    continue;
                }
                // simple @(edge var) waits are decided immediately (edge visible even if it reverts)
                if let Some(terms) = &t.ev_terms {
                    let mut decided = None;
                    if terms.len() == 1 && terms[0].iff.is_none() {
                        if let EK::Var(tv) = terms[0].e.k {
                            if tv == v && !self.d.vars[vi].is_array() {
                                decided = Some(match terms[0].edge {
                                    Edge::Any => true,
                                    Edge::Pos => is_posedge(old_lsb, new_lsb),
                                    Edge::Neg => is_negedge(old_lsb, new_lsb),
                                });
                            }
                        }
                    }
                    match decided {
                        Some(true) => {
                            self.wake(w.tid);
                            continue;
                        }
                        Some(false) => {
                            keep.push(w);
                            continue;
                        }
                        None => {}
                    }
                }
                if !self.to_check.contains(&w.tid) {
                    self.to_check.push(w.tid);
                }
                keep.push(w);
            }
            // a thread woken above is removed lazily via gen
            let mut cur = std::mem::take(&mut self.dyn_waiters[vi]);
            keep.append(&mut cur);
            self.dyn_waiters[vi] = keep;
        }
        if self.vcd.is_some() && !self.dirty_mark[vi] {
            self.dirty_mark[vi] = true;
            self.dirty.push(v);
        }
    }

    fn wake(&mut self, tid: ThreadId) {
        if self.threads[tid as usize].susp {
            // a suspended process misses the event: on resume() it waits for
            // it again; a true wait condition is checked again on resume()
            // (IEEE 1800-2017 9.7)
            if let Some(terms) = self.threads[tid as usize].ev_terms.clone() {
                let pc = self.threads[tid as usize].pc;
                self.wait_event(tid, &terms, pc);
            }
            return;
        }
        let t = &mut self.threads[tid as usize];
        t.gen = t.gen.wrapping_add(1);
        t.ev_terms = None;
        t.wait_cond = None;
        t.ev_prev.clear();
        self.ready(tid);
    }

    /// a thread becomes runnable: the Active region, or the Reactive region
    /// for threads of program blocks
    fn ready(&mut self, tid: ThreadId) {
        let g = self.threads[tid as usize].gen;
        if self.threads[tid as usize].prog.is_some() {
            self.reactive_q.push_back(Item::Thread(tid, g));
        } else {
            self.active.push_back(Item::Thread(tid, g));
        }
    }

    /// the current thread belongs to a program block
    fn in_program(&self) -> bool {
        self.running && self.cur_thread.map_or(false, |t| self.threads[t as usize].prog.is_some())
    }

    /// all initial procedures of program `pg` ended (or $exit): its remaining
    /// threads are killed; when every program has ended, $finish is implied
    /// (IEEE 1800-2017 §24.7)
    fn program_ended(&mut self, pg: u32) {
        self.prog_live[pg as usize] = 0;
        for t in 0..self.threads.len() {
            if self.threads[t].alive && self.threads[t].prog == Some(pg) {
                self.kill_tree(t as ThreadId);
            }
        }
        if self.prog_live.iter().all(|n| *n == 0) {
            self.finished = true;
        }
    }

    /// re-evaluate complex waits after a process step
    fn check_waits(&mut self) {
        // in the order the waits were registered (first come, first served)
        let mut list = std::mem::take(&mut self.to_check);
        list.reverse();
        while let Some(tid) = list.pop().or_else(|| {
            let mut more = std::mem::take(&mut self.to_check);
            more.reverse();
            list = more;
            list.pop()
        }) {
            let t = &self.threads[tid as usize];
            if !t.alive {
                continue;
            }
            if let Some(terms) = t.ev_terms.clone() {
                let prev = t.ev_prev.clone();
                let mut fire = false;
                let mut now = Vec::with_capacity(terms.len());
                for (i, term) in terms.iter().enumerate() {
                    let x = self.eval_in(tid, &term.e);
                    let p = prev.get(i).cloned().unwrap_or_else(|| x.clone());
                    let changed = !val::ceq(term.e.w.max(1), &p, &x);
                    let is_arr = matches!(term.e.k, EK::Var(v) if self.d.vars[v as usize].is_array());
                    let hit = match term.edge {
                        Edge::Any => changed || is_arr,
                        Edge::Pos => is_posedge(p.bit(0), x.bit(0)),
                        Edge::Neg => is_negedge(p.bit(0), x.bit(0)),
                    };
                    let hit = hit && match &term.iff {
                        Some(c) => self.eval_in(tid, c).is_true(),
                        None => true,
                    };
                    fire |= hit;
                    now.push(x);
                }
                if fire {
                    self.wake(tid);
                } else {
                    self.threads[tid as usize].ev_prev = now;
                }
            } else if let Some(c) = t.wait_cond.clone() {
                if self.eval_in(tid, &c).is_true() {
                    self.wake(tid);
                }
            }
        }
    }

    fn eval_quiet(&mut self, e: &Expr) -> V {
        let mut ev = Ev::new(self);
        ev.eval(e).unwrap_or_else(|_| V::xall(e.w.max(1)))
    }

    // ------------------------------------------------------------ running

    pub fn init(&mut self) {
        // every static event variable (each element of an array of events)
        // refers to its own event object
        for vi in 0..self.d.vars.len() {
            let v = &self.d.vars[vi];
            if !v.evo.is_empty() {
                // a struct (or an array of structs) holding events
                let (n, w, offs) = (v.elems(), v.w, v.evo.clone());
                let mut ev = Ev::new(self);
                for e in 0..n {
                    let x = ev.env.get(vi as VarId, e);
                    let x = ev.with_new_events(&x, w, &offs);
                    ev.env.put(vi as VarId, e, x);
                }
                continue;
            }
            if v.kind != VKind::Event || v.ct.is_some() {
                continue;
            }
            let m = &self.meta[vi];
            let (base, stride, nw, elems) = (m.base, m.stride, m.nw, m.elems);
            for e in 0..elems {
                for k in 0..nw {
                    self.slab[base + e * stride + k] = self.heap.alloc(crate::heap::Obj::Event(0, 0));
                }
            }
        }
        // initial values of the local variables of assertions
        crate::sva::init_locals(self);
        // static initializers first, then the continuous assignments (see
        // start_procs), then the other processes
        let first: Vec<usize> = self.d.static_init.iter().map(|x| *x as usize).collect();
        let is_first: std::collections::HashSet<usize> = first.iter().copied().collect();
        let assigns = (0..self.d.procs.len()).filter(|i| !is_first.contains(i) && early_assign(&self.d.procs[*i]));
        let order: Vec<usize> = first.iter().copied().chain(assigns).collect();
        self.start_procs(order);
    }

    /// Start the procedures that are not static initializers or continuous
    /// assignments. Called after the initial evaluation of the continuous
    /// assignments has settled, so that initial procedures see the values
    /// of nets driven from constants and initialized variables at time 0
    /// (the relative order is not defined by IEEE 1800-2017 4.7; this is
    /// the order of iverilog and of other simulators).
    fn start_rest(&mut self) {
        let early: std::collections::HashSet<usize> = self.d.static_init.iter().map(|x| *x as usize).collect();
        let order: Vec<usize> = (0..self.d.procs.len()).filter(|i| !early.contains(i) && !early_assign(&self.d.procs[*i])).collect();
        self.start_procs(order);
    }

    fn start_procs(&mut self, order: Vec<usize>) {
        for i in order {
            let p = &self.d.procs[i];
            if p.kind == PK::Final {
                continue;
            }
            if p.sens.is_some() {
                if p.run_at_start {
                    self.schedule_proc(i as ProcId);
                }
            } else if let Some(e) = self.entries[i] {
                let name: Rc<str> = Rc::from(p.name.as_str());
                let t = self.spawn(e, None, name);
                self.threads[t as usize].rs = self.proc_rs[i];
                if let Some(pg) = self.d.prog_procs.get(&(i as u32)).copied() {
                    self.threads[t as usize].prog = Some(pg);
                    self.prog_live[pg as usize] += 1;
                }
                self.ready(t);
            }
        }
    }

    /// run until no events remain, $finish, or the time limit
    pub fn run(&mut self) -> Result<(), String> {
        let r = self.run_slots();
        self.finish_run(r)
    }

    fn run_slots(&mut self) -> Result<(), String> {
        loop {
            self.run_slot()?;
            if self.finished {
                break;
            }
            // advance time
            let mut next = self.future.keys().next().copied();
            if self.vpi_on {
                next = crate::vpi::next_time(next);
            }
            let next = match next {
                Some(t) => t,
                None => break,
            };
            if let Some(m) = self.max_time {
                if next > m {
                    break;
                }
            }
            if crate::interrupt::raised() {
                return Err(crate::interrupt::ERR.into());
            }
            let advanced = next != self.time;
            if advanced {
                self.deltas = 0;
            }
            self.time = next;
            self.stats.time_slots += 1;
            if advanced && self.sva.is_some() {
                crate::sva::new_slot(self);
            }
            let mut evs = self.future.remove(&next).unwrap_or_default();
            if self.vpi_on {
                crate::vpi::start_of_slot(self, advanced);
                if self.finished {
                    break;
                }
            }
            for e in evs.drain(..) {
                match e {
                    Future::Wake(t, g) => {
                        if self.threads[t as usize].alive && self.threads[t as usize].gen == g {
                            self.ready(t);
                        }
                    }
                    Future::Nba(ws) => self.nba.extend(ws.into_iter().map(|(t, x)| Nba::W(t, x))),
                    Future::VpiNba(ws) => self.nba.extend(ws.into_iter().map(|(t, x)| Nba::Vpi(t, x))),
                    Future::Ev(h) => self.nba.push(Nba::Ev(h)),
                    Future::Assign(p, g, ws) => {
                        if self.ca_gen.get(&p) == Some(&g) {
                            self.ca_pend.remove(&p);
                            let mut ev = Ev::new(self);
                            for (t, x) in ws {
                                ev.store(&t, x);
                            }
                        }
                    }
                    Future::Spec(n) => crate::specify_path::fire(self, n as usize)?,
                }
            }
            // waits on expressions of the variables written above
            if !self.to_check.is_empty() {
                self.check_waits();
            }
            self.future_pool.push(evs);
        }
        Ok(())
    }

    /// The simulation ended (`r`: how the time steps ended): final blocks,
    /// dump files. A signal ends it as $finish does.
    fn finish_run(&mut self, r: Result<(), String>) -> Result<(), String> {
        let r = match crate::interrupt::take() {
            Some(sig) => {
                let is_int = |e: &String| e.contains(crate::interrupt::ERR);
                let e = self.jit_err.take_if(|e| is_int(e)).or_else(|| r.as_ref().err().filter(|e| is_int(e)).cloned());
                self.interrupted = Some((sig, e.map_or(String::new(), |e| self.interrupted_at(&e))));
                self.finished = true;
                match r {
                    Err(e) if !is_int(&e) => Err(e),
                    _ => Ok(()),
                }
            }
            None => r,
        };
        r?;
        crate::sva::finish(self)?;
        self.run_finals()?;
        if self.dump_sel.is_some() {
            self.vcd_dump();
        }
        self.finish_dump();
        let _ = self.out.flush();
        for f in self.files.values_mut() {
            let _ = f.flush();
        }
        Ok(())
    }

    /// " in PROCESS (FILE:LINE)" of an interrupt::ERR error, as far as known
    fn interrupted_at(&self, e: &str) -> String {
        let (name, loc) = e.split_once(crate::interrupt::ERR).unwrap_or((e, ""));
        let mut out = String::new();
        let name = name.trim_end_matches(": ");
        if !name.is_empty() {
            out.push_str(&format!(" in {}", name));
        }
        // (" [at file F line L]")
        let n: Vec<usize> = loc.split(|c: char| !c.is_ascii_digit()).filter_map(|x| x.parse().ok()).collect();
        if let [f, l] = n[..] {
            if let Some(file) = self.d.files.get(f).filter(|_| l > 0) {
                out.push_str(&format!(" ({}:{})", file, l));
            }
        }
        out
    }

    /// A round of running the processes that are ready starts. More than
    /// max_deltas of them in one time step are a zero-delay loop: the
    /// processes of some further rounds are recorded for the error message.
    fn count_delta(&mut self) -> Result<(), String> {
        const TRACED: u64 = 100;
        self.deltas += 1;
        if self.deltas <= self.max_deltas || self.max_deltas == 0 {
            return Ok(());
        }
        if self.loop_trace.is_none() {
            self.loop_trace = Some(Default::default());
            // (from here on each process runs, and is recorded, by itself)
            if self.jit.is_some() {
                self.jit_deopt_all();
            }
        }
        if self.deltas <= self.max_deltas.saturating_add(TRACED) {
            return Ok(());
        }
        const SHOWN: usize = 10;
        let l = self.loop_trace.take().unwrap_or_default();
        let mut m = format!("zero-delay loop: no time advance after {} delta cycles (see --max-deltas)", self.max_deltas);
        if !l.is_empty() {
            m.push_str("; running:");
        }
        for x in l.iter().take(SHOWN) {
            m.push_str("\n  ");
            m.push_str(x);
        }
        if l.len() > SHOWN {
            m.push_str(&format!("\n  and {} more", l.len() - SHOWN));
        }
        Err(m)
    }

    /// a process or thread is about to run
    #[inline]
    fn before_item(&mut self, it: &Item) -> Result<(), String> {
        if crate::interrupt::raised() {
            return Err(crate::interrupt::ERR.into());
        }
        if self.loop_trace.is_some() {
            self.trace_item(it);
        }
        Ok(())
    }

    #[cold]
    fn trace_item(&mut self, it: &Item) {
        let d = self.d.clone();
        let at = |l: crate::ast::Loc| match d.files.get(l.file as usize) {
            Some(f) if l.line > 0 => format!(" ({}:{})", f, l.line),
            _ => String::new(),
        };
        let x = match it {
            Item::Proc(p) => match d.procs.get(*p as usize) {
                Some(p) => format!("{}{}", p.name, at(p.loc)),
                None => return,
            },
            Item::Thread(t, g) => {
                let t = &self.threads[*t as usize];
                if t.gen != *g {
                    return;
                }
                let loc = d.procs.iter().find(|p| *p.name == *t.name).map(|p| p.loc).unwrap_or_default();
                format!("{}{}", t.name, at(loc))
            }
        };
        if let Some(l) = &mut self.loop_trace {
            l.insert(x);
        }
    }

    /// the next entry of the active queue is taken
    #[inline]
    fn active_round(&mut self) -> Result<(), String> {
        if self.active_left == 0 {
            // (the entry taken is part of the round)
            self.active_left = self.active.len() + 1;
            self.count_delta()?;
        }
        self.active_left -= 1;
        Ok(())
    }

    /// the next pending combinational process is taken
    #[inline]
    fn comb_round(&mut self) -> Result<(), String> {
        if self.comb_left == 0 {
            self.comb_left = self.comb_pending.max(1);
            self.count_delta()?;
        }
        self.comb_left -= 1;
        Ok(())
    }

    /// time 0, before the procedures start: run the static initializers and
    /// the first evaluation of the continuous assignments (and what they
    /// wake) until the active and combinational queues are empty
    /// Returns the other processes woken meanwhile.
    fn settle_start(&mut self) -> Result<Vec<ProcId>, String> {
        let mut woken = Vec::new();
        loop {
            if let Some(it) = self.active.pop_front() {
                self.active_round()?;
                self.before_item(&it)?;
                match it {
                    Item::Proc(p) => {
                        self.proc_scheduled[p as usize] = false;
                        if self.starts_early(p) {
                            self.run_proc(p)?;
                        } else {
                            woken.push(p);
                        }
                    }
                    Item::Thread(t, g) => {
                        if self.threads[t as usize].gen == g {
                            self.run_thread(t)?
                        }
                    }
                }
            } else if self.comb_pending > 0 {
                while self.comb_q[self.comb_min].is_empty() {
                    self.comb_min += 1;
                }
                self.comb_round()?;
                let p = self.comb_q[self.comb_min].pop().unwrap();
                self.before_item(&Item::Proc(p))?;
                self.comb_pending -= 1;
                if self.comb_pending == 0 {
                    self.comb_min = usize::MAX;
                }
                self.proc_scheduled[p as usize] = false;
                if self.starts_early(p) {
                    self.run_proc(p)?;
                } else {
                    woken.push(p);
                }
            } else if !self.vpi_deferred.is_empty() {
                crate::vpi::deferred(self);
                continue;
            } else {
                return Ok(woken);
            }
            self.safe_point();
            if !self.vpi_changes.is_empty() {
                crate::vpi::value_changes(self);
            }
            if !self.to_check.is_empty() {
                self.check_waits();
            }
            if self.finished {
                return Ok(woken);
            }
        }
    }

    /// whether process `p`, woken before the procedures start, runs then
    /// (the others run once the procedures have started)
    fn starts_early(&self, p: ProcId) -> bool {
        self.d.procs.get(p as usize).map_or(true, early_assign)
    }

    fn run_finals(&mut self) -> Result<(), String> {
        self.finished = false;
        for i in 0..self.d.procs.len() {
            if self.d.procs[i].kind == PK::Final {
                let body = self.d.procs[i].body.clone();
                let mut ev = Ev::new(self);
                ev.exec(&body)?;
            }
        }
        Ok(())
    }

    fn run_slot(&mut self) -> Result<(), String> {
        loop {
            while let Some(it) = self.active.pop_front() {
                self.active_round()?;
                self.before_item(&it)?;
                match it {
                    Item::Proc(p) => {
                        self.proc_scheduled[p as usize] = false;
                        self.run_proc(p)?;
                    }
                    Item::Thread(t, g) => {
                        if self.threads[t as usize].gen == g {
                            self.run_thread(t)?
                        }
                    }
                }
                self.safe_point();
                if !self.vpi_changes.is_empty() {
                    crate::vpi::value_changes(self);
                }
                if !self.to_check.is_empty() {
                    self.check_waits();
                }
                if self.finished {
                    // $finish: the postponed region of this time slot still runs
                    return self.postponed();
                }
            }
            if self.comb_pending > 0 {
                // run the lowest-level pending combinational process
                while self.comb_q[self.comb_min].is_empty() {
                    self.comb_min += 1;
                }
                self.comb_round()?;
                let p = self.comb_q[self.comb_min].pop().unwrap();
                self.before_item(&Item::Proc(p))?;
                self.comb_pending -= 1;
                if self.comb_pending == 0 {
                    self.comb_min = usize::MAX;
                }
                self.proc_scheduled[p as usize] = false;
                self.run_proc(p)?;
                if !self.vpi_changes.is_empty() {
                    crate::vpi::value_changes(self);
                }
                if !self.to_check.is_empty() {
                    self.check_waits();
                }
                if self.finished {
                    // $finish: the postponed region of this time slot still runs
                    return self.postponed();
                }
                continue;
            }
            if !self.vpi_deferred.is_empty() {
                crate::vpi::deferred(self);
                if !self.to_check.is_empty() {
                    self.check_waits();
                }
                if self.finished {
                    return self.postponed();
                }
                continue;
            }
            if !self.inactive.is_empty() {
                std::mem::swap(&mut self.active, &mut self.inactive);
                continue;
            }
            if !self.nba.is_empty() {
                let spare = std::mem::take(&mut self.nba_spare);
                let mut ws = std::mem::replace(&mut self.nba, spare);
                // a write scheduled by vpi_put_value is an update event of its
                // own: the processes it wakes run before the later updates
                // (as in iverilog), so inputs written before a clock edge by
                // a test bench reach the logic they feed before the edge
                let rest = match ws.iter().position(|it| matches!(it, Nba::Vpi(..))) {
                    Some(p) if p + 1 < ws.len() => Some(ws.split_off(p + 1)),
                    _ => None,
                };
                self.stats.nba += ws.len() as u64;
                let mut committed = false;
                for it in ws.drain(..) {
                    match it {
                        Nba::W(t, x) => {
                            let mut ev = Ev::new(self);
                            ev.store(&t, x);
                        }
                        Nba::Vpi(t, x) => self.vpi_store(t, x),
                        Nba::Jit(dom) => {
                            if let Some(mut j) = self.jit.take() {
                                j.commit(self, dom);
                                self.jit = Some(j);
                            }
                            committed = true;
                        }
                        Nba::Ev(h) => {
                            let mut ev = Ev::new(self);
                            ev.ev_fire(h)?;
                        }
                    }
                }
                self.nba_spare = ws;
                if let Some(mut rest) = rest {
                    rest.append(&mut self.nba);
                    self.nba = rest;
                }
                if committed {
                    if let Some(mut j) = self.jit.take() {
                        j.settle(self);
                        self.jit = Some(j);
                    }
                }
                if !self.vpi_changes.is_empty() {
                    crate::vpi::value_changes(self);
                }
                if !self.to_check.is_empty() {
                    self.check_waits();
                }
                if self.finished {
                    return self.postponed();
                }
                continue;
            }
            // VPI: zero-delay timed callbacks and cbReadWriteSynch
            if self.vpi_on && crate::vpi::read_write(self) {
                self.count_delta()?;
                if !self.to_check.is_empty() {
                    self.check_waits();
                }
                if self.finished {
                    return self.postponed();
                }
                continue;
            }
            // Observed region: concurrent assertions; their action blocks may schedule more events
            if self.sva.as_ref().map_or(false, |s| s.wants_observed()) {
                crate::sva::observed(self)?;
                if !self.to_check.is_empty() {
                    self.check_waits();
                }
                if self.finished {
                    return self.postponed();
                }
                if !self.active.is_empty() || !self.inactive.is_empty() || !self.nba.is_empty() || self.comb_pending > 0 {
                    continue;
                }
            }
            // clocking blocks sample their inputs and trigger their events
            if !self.observed_q.is_empty() {
                self.count_delta()?;
                for (t, g) in std::mem::take(&mut self.observed_q) {
                    self.before_item(&Item::Thread(t, g))?;
                    if self.threads[t as usize].alive && self.threads[t as usize].gen == g {
                        self.run_thread(t)?;
                    }
                    if !self.to_check.is_empty() {
                        self.check_waits();
                    }
                    if self.finished {
                        return self.postponed();
                    }
                }
                continue;
            }
            // observed deferred assertions mature: their action blocks run (16.4.1)
            if self.deferred_q.iter().any(|x| !x.1) {
                self.run_deferred(false)?;
                if !self.to_check.is_empty() {
                    self.check_waits();
                }
                if self.finished {
                    return self.postponed();
                }
                continue;
            }
            // reactive region set: threads of program blocks (IEEE 1800-2017 §4.4.3, §24.3)
            if !self.reactive_q.is_empty() || !self.re_inactive.is_empty() || !self.re_nba.is_empty() {
                self.run_reactive()?;
                if self.finished {
                    return self.postponed();
                }
                continue;
            }
            break;
        }
        self.postponed()
    }

    /// Reactive, Re-Inactive and Re-NBA regions, iterated until all are empty
    fn run_reactive(&mut self) -> Result<(), String> {
        loop {
            let mut left = 0;
            while let Some(it) = self.reactive_q.pop_front() {
                if left == 0 {
                    left = self.reactive_q.len() + 1;
                    self.count_delta()?;
                }
                left -= 1;
                self.before_item(&it)?;
                match it {
                    Item::Proc(p) => {
                        self.proc_scheduled[p as usize] = false;
                        self.run_proc(p)?;
                    }
                    Item::Thread(t, g) => {
                        if self.threads[t as usize].gen == g {
                            self.run_thread(t)?
                        }
                    }
                }
                self.safe_point();
                if !self.to_check.is_empty() {
                    self.check_waits();
                }
                if self.finished {
                    return Ok(());
                }
            }
            if !self.re_inactive.is_empty() {
                std::mem::swap(&mut self.reactive_q, &mut self.re_inactive);
                continue;
            }
            if !self.re_nba.is_empty() {
                let ws = std::mem::take(&mut self.re_nba);
                self.stats.nba += ws.len() as u64;
                for it in ws {
                    match it {
                        Nba::W(t, x) => {
                            let mut ev = Ev::new(self);
                            ev.store(&t, x);
                        }
                        Nba::Vpi(t, x) => self.vpi_store(t, x),
                        Nba::Ev(h) => {
                            let mut ev = Ev::new(self);
                            ev.ev_fire(h)?;
                        }
                        Nba::Jit(_) => {}
                    }
                }
                if !self.to_check.is_empty() {
                    self.check_waits();
                }
                continue;
            }
            return Ok(());
        }
    }

    /// Runs the matured reports of the deferred assertion report queue:
    /// observed ones (`#0`) or final ones.
    fn run_deferred(&mut self, fin: bool) -> Result<(), String> {
        let (now, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.deferred_q).into_iter().partition(|x| x.1 == fin);
        self.deferred_q = keep;
        for (_, _, st, _) in now {
            let mut ev = Ev::new(self);
            match ev.exec(&st)? {
                Flow::Finish => self.finished = true,
                _ => {}
            }
        }
        Ok(())
    }

    /// $assertkill of immediate assertions: their pending deferred reports
    /// are dropped
    pub(crate) fn flush_deferred(&mut self, asserts: &[u32]) {
        self.deferred_q.retain(|x| !asserts.contains(&x.3));
    }

    /// A process reached a deferred assertion flush point (it resumed):
    /// its pending reports are dropped (16.4.2).
    fn defer_flush(&mut self, owner: u64) {
        self.defer_owner = owner;
        if !self.deferred_q.is_empty() {
            self.deferred_q.retain(|x| x.0 != owner);
        }
    }

    /// A deferred assertion action with the input values of a subroutine call
    /// evaluated now (16.4: actual arguments are evaluated when the
    /// assertion is).
    fn defer_capture(&mut self, st: &Stmt) -> Result<Stmt, String> {
        fn plain(e: &Expr) -> bool {
            !e.st && e.ct.is_none() && e.cls.is_none() && !e.is_const()
        }
        Ok(match st {
            Stmt::Line(l, b) => Stmt::Line(*l, Box::new(self.defer_capture(b)?)),
            Stmt::Sys(n, args, sc, l) => {
                let mut out = Vec::with_capacity(args.len());
                for a in args {
                    out.push(match a {
                        SysArg::E(e) if plain(e) => {
                            let mut ev = Ev::new(self);
                            let v = ev.eval(e)?;
                            let mut c = e.clone();
                            c.k = EK::Const(v);
                            SysArg::E(c)
                        }
                        a => a.clone(),
                    });
                }
                Stmt::Sys(n.clone(), out, sc.clone(), *l)
            }
            Stmt::Task(f, ins, outs) => {
                let mut out = Vec::with_capacity(ins.len());
                for e in ins {
                    out.push(if plain(e) {
                        let mut ev = Ev::new(self);
                        let v = ev.eval(e)?;
                        let mut c = e.clone();
                        c.k = EK::Const(v);
                        c
                    } else {
                        e.clone()
                    });
                }
                Stmt::Task(*f, out, outs.clone())
            }
            s => s.clone(),
        })
    }

    /// A monitor in the postponed region: its text if an argument changed.
    fn monitor_step(&mut self, m: &mut Monitor) -> Result<Option<String>, String> {
        let mut ev = Ev::new(self);
        let mut now = Vec::new();
        for a in &m.args {
            now.push(ev.eval(a)?);
        }
        let mut changed = match &m.last {
            None => true,
            Some(l) => l.iter().zip(now.iter()).zip(m.args.iter()).any(|((a, b), e)| !val::ceq(e.w.max(1), a, b)),
        };
        if !changed && !ev.env.force_poked.is_empty() {
            let mut r = Vec::new();
            for a in &m.args {
                expr_reads(a, &mut r, &ev.env.d);
            }
            changed = r.iter().any(|s| ev.env.force_poked.contains(&s.var));
        }
        if !changed {
            return Ok(None);
        }
        let s = ev.format(&m.fmt_args, m.conv, &m.scope)?;
        m.last = Some(now);
        Ok(Some(s))
    }

    fn postponed(&mut self) -> Result<(), String> {
        // after $finish no action block runs any more: pending reports never mature
        if self.finished {
            self.deferred_q.clear();
        } else if self.deferred_q.iter().any(|x| x.1) {
            self.run_deferred(true)?;
        }
        if self.vpi_on {
            crate::vpi::read_only(self);
        }
        if self.monitor_on || self.monitor_flush {
            self.monitor_flush = false;
            if let Some(mut m) = self.monitor.take() {
                if let Some(s) = self.monitor_step(&mut m)? {
                    let _ = writeln!(self.out, "{}", s);
                }
                if self.monitor.is_none() {
                    self.monitor = Some(m);
                }
            }
        }
        // $fmonitor: any number may be active, each until its file is closed
        let mut fms = std::mem::take(&mut self.fmonitors);
        for (fd, m) in fms.iter_mut() {
            if let Some(mut s) = self.monitor_step(m)? {
                s.push('\n');
                self.write_fd(*fd, &s);
            }
        }
        fms.extend(std::mem::take(&mut self.fmonitors));
        self.fmonitors = fms;
        self.force_poked.clear();
        for (a, conv, scope, fd) in std::mem::take(&mut self.strobe_q) {
            let mut ev = Ev::new(self);
            let s = ev.format(&a, conv, &scope)?;
            match fd {
                None => {
                    let _ = writeln!(self.out, "{}", s);
                }
                Some(fd) => self.write_fd(fd, &format!("{}\n", s)),
            }
        }
        if self.vcd.is_some() || self.dump_sel.is_some() {
            self.vcd_dump();
        }
        if !self.port_dumps.is_empty() {
            self.dumpports_step();
        }
        if self.sva.is_some() {
            crate::sva::preponed(self);
        }
        Ok(())
    }

    fn run_proc(&mut self, p: ProcId) -> Result<(), String> {
        // An always process is not waiting on its event control while its body
        // runs, so its own blocking writes must not wake it again (otherwise
        // e.g. a loop variable read in an `always @*` body retriggers it
        // forever). Marking it scheduled for the duration of the run makes
        // schedule_proc ignore such self-notifications. Continuous assignments
        // keep re-evaluating on their own changes; JIT pseudo-processes (ids
        // past the design's processes) are left alone.
        let guard = self.d.procs.get(p as usize).map_or(false, |x| x.kind != PK::Assign);
        if guard {
            self.proc_scheduled[p as usize] = true;
        }
        let r = self.run_proc_body(p);
        if guard {
            self.proc_scheduled[p as usize] = false;
        }
        r
    }

    fn run_proc_body(&mut self, p: ProcId) -> Result<(), String> {
        self.stats.proc_runs += 1;
        self.defer_flush(p as u64);
        if let Some(mut j) = self.jit.take() {
            let done = j.run(self, p);
            self.jit = Some(j);
            if done {
                return Ok(());
            }
        }
        let d = self.d.clone();
        let body = &d.procs[p as usize].body;
        self.cur_proc = Some(p);
        let mut ev = Ev::new(self);
        let r = ev.exec(body);
        self.cur_proc = None;
        match r {
            Ok(Flow::Finish) => self.finished = true,
            Ok(Flow::Disable(b)) => {
                // a static process disables a block other processes are in
                self.disable_block(b, None);
            }
            Ok(_) => {}
            Err(e) => return Err(format!("{}: {}", d.procs[p as usize].name, e)),
        }
        Ok(())
    }

    fn end_thread(&mut self, tid: ThreadId) {
        self.proc_ended();
        let parent = self.threads[tid as usize].parent;
        self.threads[tid as usize].alive = false;
        self.threads[tid as usize].gen = self.threads[tid as usize].gen.wrapping_add(1);
        // orphan children keep running
        self.free_threads.push(tid);
        if let Some(p) = parent {
            let pt = &mut self.threads[p as usize];
            pt.children.retain(|c| *c != tid);
            let resume = pt.join_done(tid) || (pt.waiting_fork && pt.children.is_empty());
            if resume && pt.alive {
                pt.join = None;
                pt.join_set.clear();
                pt.waiting_fork = false;
                self.ready(p);
            }
        } else if let Some(pg) = self.threads[tid as usize].prog {
            // an initial procedure of a program ended
            if self.d.prog_procs.values().any(|x| *x == pg) && self.prog_live[pg as usize] > 0 {
                self.prog_live[pg as usize] -= 1;
                if self.prog_live[pg as usize] == 0 {
                    self.program_ended(pg);
                }
            }
        }
    }

    // ------------------------------------------------------------ automatic variables of threads

    /// all elements of a variable, read without side effects
    fn raw_read(&self, v: VarId) -> Vec<V> {
        let m = &self.meta[v as usize];
        let w = self.d.vars[v as usize].w;
        (0..m.elems)
            .map(|e| {
                let o = m.base + e * m.stride;
                V::from_words(w.max(1), &self.slab[o..o + m.nw], &self.slab[o + m.nw..o + 2 * m.nw])
            })
            .collect()
    }

    /// overwrite all elements of a variable without change notification
    fn raw_write(&mut self, v: VarId, vals: &[V]) {
        let m = &self.meta[v as usize];
        let (base, nw, stride) = (m.base, m.nw, m.stride);
        for (e, x) in vals.iter().enumerate().take(m.elems) {
            let o = base + e * stride;
            for k in 0..nw {
                self.slab[o + k] = x.a_word(k);
                self.slab[o + nw + k] = x.b_word(k);
            }
        }
    }

    fn swap_in(&mut self, tid: ThreadId) {
        let autos = std::mem::take(&mut self.threads[tid as usize].autos);
        for (v, c) in &autos {
            let vals = c.borrow();
            self.raw_write(*v, &vals);
        }
        self.threads[tid as usize].autos = autos;
    }

    fn swap_out(&mut self, tid: ThreadId) {
        let autos = std::mem::take(&mut self.threads[tid as usize].autos);
        for (v, c) in &autos {
            *c.borrow_mut() = self.raw_read(*v);
        }
        self.threads[tid as usize].autos = autos;
    }

    /// the bindings of the reference formals among `vs`, which a forked
    /// thread keeps
    fn fork_refs(&self, vs: &[VarId]) -> Vec<(VarId, eval::RefState)> {
        if self.ref_tgt.is_empty() {
            return Vec::new();
        }
        vs.iter().filter(|v| self.ref_tgt.contains_key(v)).map(|&v| (v, (self.meta_of(v), self.ref_tgt.get(&v).copied()))).collect()
    }

    /// start the branches of a `fork ... join_none` executed by a function
    /// (the function cannot suspend: the branches get copies of its automatic
    /// variables and run as children of the calling thread, if any)
    fn spawn_fn_fork(&mut self, k: usize) {
        let (entries, autos) = self.fn_forks[k].clone();
        let parent = if self.running { self.cur_thread } else { None };
        let name: Rc<str> = match parent {
            Some(p) => self.threads[p as usize].name.clone(),
            None => Rc::from("fork"),
        };
        let refs = self.fork_refs(&autos);
        let mut cells: Vec<(VarId, Cell)> = Vec::with_capacity(autos.len());
        for &v in autos.iter() {
            cells.push((v, self.new_cell(v)));
        }
        if !cells.is_empty() {
            // the values are taken when the function returns (see frame_end)
            self.fn_fork_pending.push((self.call_depth, cells.clone()));
        }
        for e in entries {
            let c = self.spawn(e, parent, name.clone());
            self.threads[c as usize].autos = cells.clone();
            self.threads[c as usize].refs = refs.clone();
            self.ready(c);
            if let Some(p) = parent {
                self.threads[p as usize].children.push(c);
            }
        }
    }

    /// the values of the instance of automatic variable `v` the running
    /// code leaves to the threads it forked (they get their own containers)
    fn settled_vals(&mut self, v: VarId) -> Vec<V> {
        let mut vals = self.raw_read(v);
        if self.d.vars[v as usize].cm {
            // (structs holding containers, see sdyn.rs)
            let w = self.d.vars[v as usize].w;
            vals.iter().for_each(|x| self.heap.disown_bits(x, w));
        }
        if let Some(ct) = self.d.vars[v as usize].ct.clone() {
            for x in vals.iter_mut() {
                let h = x.lo();
                if h != 0 {
                    let o = self.heap.copy_of(h, &ct);
                    *x = V::from_u64(64, self.heap.alloc(o));
                }
            }
        }
        vals
    }

    /// `$__new_autos`: a block declaring automatic variables `vs` is
    /// entered (IEEE 1800-2017 6.21). Threads forked in the previous
    /// activation keep the instances they were forked with; the running
    /// code continues with new ones (its block initializers follow).
    fn new_autos(&mut self, vs: &[VarId]) {
        if let (Some(tid), true) = (self.cur_thread, self.running) {
            for &v in vs {
                let Some(i) = self.owned_cell(tid, v) else { continue };
                if Rc::strong_count(&self.threads[tid as usize].autos[i].1) == 1 {
                    continue;
                }
                // the forked threads' instance keeps the current values (and
                // the containers); the running thread continues with copies
                let cur = self.raw_read(v);
                let mine = self.settled_vals(v);
                self.raw_write(v, &mine);
                let prev = std::mem::replace(&mut self.threads[tid as usize].autos[i].1, Rc::new(std::cell::RefCell::new(mine)));
                *prev.borrow_mut() = cur;
            }
        }
        // threads forked by a function in this activation of the block
        if self.fn_fork_pending.is_empty() {
            return;
        }
        let depth = self.call_depth;
        let mut pend = std::mem::take(&mut self.fn_fork_pending);
        for (dp, cells) in pend.iter_mut() {
            if *dp != depth {
                continue;
            }
            let mut keep = Vec::new();
            for (v, c) in std::mem::take(cells) {
                if vs.contains(&v) {
                    *c.borrow_mut() = self.settled_vals(v);
                } else {
                    keep.push((v, c));
                }
            }
            *cells = keep;
        }
        pend.retain(|(_, c)| !c.is_empty());
        self.fn_fork_pending = pend;
    }

    fn owned_cell(&self, tid: ThreadId, v: VarId) -> Option<usize> {
        self.threads[tid as usize].autos.iter().position(|(x, _)| *x == v)
    }

    fn new_cell(&mut self, v: VarId) -> Cell {
        let vals = self.raw_read(v);
        if self.d.vars[v as usize].cm {
            // a copy: the containers of struct members are now shared (see sdyn.rs)
            let w = self.d.vars[v as usize].w;
            vals.iter().for_each(|x| self.heap.disown_bits(x, w));
        }
        Rc::new(std::cell::RefCell::new(vals))
    }

    /// free the heap objects held by the values of a container variable
    fn free_handles(&mut self, v: VarId, vals: &[V]) {
        if let Some(ct) = self.d.vars[v as usize].ct.clone() {
            for x in vals {
                let h = x.lo();
                if h != 0 {
                    self.heap.free(h, &ct);
                }
            }
        }
    }

    /// free the containers of cells no other thread refers to
    fn drop_cells(&mut self, cells: Vec<(VarId, Cell)>) {
        for (v, c) in cells {
            if self.d.vars[v as usize].ct.is_some() && Rc::strong_count(&c) == 1 {
                let vals = c.borrow().clone();
                self.free_handles(v, &vals);
            }
        }
    }

    /// evaluate an expression in the context of suspended thread `tid`
    fn eval_in(&mut self, tid: ThreadId, e: &Expr) -> V {
        if self.threads[tid as usize].autos.is_empty() || self.cur_thread == Some(tid) && self.running {
            return self.eval_quiet(e);
        }
        let mut autos: Vec<(VarId, Cell)> = self.threads[tid as usize].autos.clone();
        // a cell shared with the running thread: its current value is in the slab
        if let (Some(cur), true) = (self.cur_thread, self.running) {
            let mine = &self.threads[cur as usize].autos;
            autos.retain(|(v, c)| !mine.iter().any(|(w, d)| w == v && Rc::ptr_eq(c, d)));
        }
        let stash: Vec<Vec<V>> = autos.iter().map(|(v, _)| self.raw_read(*v)).collect();
        for (v, c) in &autos {
            let vals = c.borrow().clone();
            self.raw_write(*v, &vals);
        }
        let r = self.eval_quiet(e);
        for ((v, _), vals) in autos.iter().zip(stash) {
            self.raw_write(*v, &vals);
        }
        r
    }

    fn run_thread(&mut self, tid: ThreadId) -> Result<(), String> {
        if !self.threads[tid as usize].alive {
            return Ok(());
        }
        if self.threads[tid as usize].susp {
            self.threads[tid as usize].held = true;
            return Ok(());
        }
        let has_autos = !self.threads[tid as usize].autos.is_empty();
        if has_autos {
            self.swap_in(tid);
        }
        if !self.threads[tid as usize].refs.is_empty() || self.threads[tid as usize].calls.iter().any(|c| !c.refs.is_empty()) {
            self.ref_apply(tid);
        }
        self.running = true;
        self.defer_flush(1 << 63 | (self.threads[tid as usize].gen as u64) << 32 | tid as u64);
        let r = self.run_thread_inner(tid);
        self.running = false;
        // the bindings of reference formals hold only while the thread runs
        if !self.ref_tgt.is_empty() {
            self.ref_reset();
        }
        // a finished thread still writes back: its cells may be shared with others
        if !self.threads[tid as usize].autos.is_empty() {
            self.swap_out(tid);
            if !self.threads[tid as usize].alive {
                let cells = std::mem::take(&mut self.threads[tid as usize].autos);
                self.drop_cells(cells);
            }
        }
        r
    }

    /// Suspends thread `tid` on the event terms; it continues at `next_pc`.
    fn wait_event(&mut self, tid: ThreadId, terms: &Rc<Vec<EvTerm>>, next_pc: usize) {
        // a wait on an event waits on the event object the event
        // expression refers to now (IEEE 1800-2017 15.5.5.1:
        // assigning the variable later does not affect the wait)
        let terms: Rc<Vec<EvTerm>> = if terms.iter().any(|t| ev_term(t).is_some() || vif_term(t).is_some()) {
            let mut v: Vec<EvTerm> = terms.as_ref().clone();
            for t in v.iter_mut() {
                if let Some(a) = vif_term(t) {
                    // a member selected by a virtual interface: the instance
                    // it refers to when the wait starts
                    let k = self.eval_quiet(&a[0]).to_u64().unwrap_or(0) as usize;
                    t.e = match a.get(k) {
                        Some(x) if k > 0 => x.clone(),
                        _ => Expr::konst(t.e.w, false, V::xall(t.e.w)),
                    };
                }
                if let Some(x) = ev_term(t) {
                    let h = self.eval_quiet(x).lo();
                    t.e = Expr::new(EK::Sys("$__ev_state".into(), vec![Expr::konst(64, false, V::from_u64(64, h))]), 64, false);
                }
            }
            Rc::new(v)
        } else {
            terms.clone()
        };
        // a wait on a reference formal waits on its actual
        let terms: Rc<Vec<EvTerm>> = if self.ref_tgt.is_empty() {
            terms
        } else {
            let mut v: Option<Vec<EvTerm>> = None;
            for (i, t) in terms.iter().enumerate() {
                let e = crate::refwait::rebind(&t.e, &self.ref_tgt, &self.d);
                let iff = t.iff.as_ref().and_then(|c| crate::refwait::rebind(c, &self.ref_tgt, &self.d));
                if e.is_none() && iff.is_none() {
                    continue;
                }
                let v = v.get_or_insert_with(|| terms.as_ref().clone());
                if let Some(x) = e {
                    v[i].e = x;
                }
                if let Some(x) = iff {
                    v[i].iff = Some(x);
                }
            }
            v.map(Rc::new).unwrap_or(terms)
        };
        let mut prev = Vec::with_capacity(terms.len());
        for t in terms.iter() {
            prev.push(self.eval_quiet(&t.e));
        }
        let gen = self.threads[tid as usize].gen;
        let mut vars = Vec::new();
        for t in terms.iter() {
            let mut r = Vec::new();
            expr_reads(&t.e, &mut r, &self.d);
            if let Some(c) = &t.iff {
                expr_reads(c, &mut r, &self.d);
            }
            for s in r {
                if !vars.contains(&s.var) {
                    vars.push(s.var);
                }
            }
        }
        for v in vars {
            self.dyn_waiters[v as usize].push(DynWaiter { tid, gen });
            self.jit_flags[v as usize] |= 1;
        }
        let t = &mut self.threads[tid as usize];
        t.ev_terms = Some(terms);
        t.ev_prev = prev;
        t.pc = next_pc;
    }

    /// A non-blocking assignment `a <= repeat (count) @(e) b` (count 1 for
    /// `a <= @(e) b`): the update is made in the NBA region after `count`
    /// occurrences of the event. A detached thread waits for them.
    fn nba_ev_start(&mut self, targets: Vec<(Target, V)>, terms: &[EvTerm], count: u64, skew: u64) -> Result<(), String> {
        if count == 0 {
            return self.nba(targets, if skew > 0 { Some(skew) } else { None });
        }
        let (name, prog) = match (self.running, self.cur_thread) {
            (true, Some(t)) => (self.threads[t as usize].name.clone(), self.threads[t as usize].prog),
            _ => (Rc::from("nba"), None),
        };
        let pc = self.ev_nba_pc;
        let tid = self.spawn(pc, None, name);
        self.threads[tid as usize].prog = prog;
        let terms = Rc::new(terms.to_vec());
        self.ev_nbas.insert(tid, (terms.clone(), count - 1, targets, skew, None));
        self.wait_event(tid, &terms, pc);
        Ok(())
    }

    /// a synchronous drive with an edge skew (see `ClkDrive::edge`)
    fn nba_ev_then_start(&mut self, targets: Vec<(Target, V)>, terms: &[EvTerm], count: u64, then: &[EvTerm], cond: &Expr, skew: u64) -> Result<(), String> {
        let then = Rc::new(then.to_vec());
        let (terms, left, then) = if count == 0 {
            if Ev::new(self).truth(cond)? == Some(true) {
                return self.nba(targets, if skew > 0 { Some(skew) } else { None });
            }
            (then, 0, None)
        } else {
            (Rc::new(terms.to_vec()), count - 1, Some((then, cond.clone())))
        };
        let (name, prog) = match (self.running, self.cur_thread) {
            (true, Some(t)) => (self.threads[t as usize].name.clone(), self.threads[t as usize].prog),
            _ => (Rc::from("nba"), None),
        };
        let pc = self.ev_nba_pc;
        let tid = self.spawn(pc, None, name);
        self.threads[tid as usize].prog = prog;
        self.ev_nbas.insert(tid, (terms.clone(), left, targets, skew, then));
        self.wait_event(tid, &terms, pc);
        Ok(())
    }

    fn run_thread_inner(&mut self, tid: ThreadId) -> Result<(), String> {
        self.cur_thread = Some(tid);
        let code = self.code.clone();
        let mut pc = self.threads[tid as usize].pc;
        if let Some((m, e)) = self.threads[tid as usize].unwind.take() {
            // a block the thread was in was disabled while it was suspended
            self.unwind(tid, m, pc, e)?;
            pc = e;
        }
        let mut steps = 0u64;
        loop {
            steps += 1;
            // safe point: between statements no handle is held by a temporary
            self.safe_point();
            if crate::interrupt::raised() {
                return Err(format!("{}: {}", self.threads[tid as usize].name, crate::interrupt::ERR));
            }
            if steps > 50_000_000 {
                return Err(format!("{}: zero-delay loop (no time advance)", self.threads[tid as usize].name));
            }
            if self.vpi_stmt {
                crate::vpi::op_stmt(self, pc);
            }
            match &code[pc] {
                Op::Exec(s, ft) => {
                    let fl = if self.jit_ops.get(pc).copied().unwrap_or(false) && self.jit_run_op(pc) {
                        Flow::Normal
                    } else {
                        let mut ev = Ev::new(self);
                        match ev.exec(s) {
                            Ok(f) => f,
                            Err(e) => return Err(format!("{}: {}", self.threads[tid as usize].name, e)),
                        }
                    };
                    if !self.threads[tid as usize].alive {
                        // the thread killed itself (process::kill / disable fork of an ancestor)
                        return Ok(());
                    }
                    match fl {
                        Flow::Normal => pc += 1,
                        Flow::Finish => {
                            self.finished = true;
                            self.threads[tid as usize].pc = pc + 1;
                            return Ok(());
                        }
                        Flow::Break => pc = ft.brk.ok_or("break outside a loop")?,
                        Flow::Continue => pc = ft.cont.ok_or("continue outside a loop")?,
                        Flow::Return => match ft.ret {
                            Some(r) => pc = r,
                            None => {
                                self.end_thread(tid);
                                return Ok(());
                            }
                        },
                        Flow::Disable(b) => match self.disable_block(b, Some((tid, pc))) {
                            Disabled::No => pc += 1,
                            Disabled::Killed => return Ok(()),
                            Disabled::Unwind(m, e) => {
                                self.unwind(tid, m, pc, e)?;
                                pc = e;
                            }
                        },
                    }
                    if !self.to_check.is_empty() {
                        self.check_waits();
                    }
                    if self.finished {
                        return Ok(());
                    }
                }
                Op::Jmp(t) => pc = *t,
                Op::JmpIfNot(c, t) => {
                    let mut ev = Ev::new(self);
                    if ev.truth(c)? == Some(true) {
                        pc += 1
                    } else {
                        pc = *t
                    }
                }
                Op::Delay(e) if matches!(&e.k, EK::Sys(n, _) if n == "$__observed") => {
                    // continue in the Observed region of this time step
                    self.threads[tid as usize].pc = pc + 1;
                    let g = self.threads[tid as usize].gen;
                    self.observed_q.push((tid, g));
                    self.stats.thread_steps += steps;
                    return Ok(());
                }
                Op::Delay(e) => {
                    let mut ev = Ev::new(self);
                    let v = ev.eval(e)?;
                    let d = eval::delay_ticks(e, &v);
                    self.threads[tid as usize].pc = pc + 1;
                    if d == 0 {
                        let g = self.threads[tid as usize].gen;
                        if self.threads[tid as usize].prog.is_some() {
                            self.re_inactive.push_back(Item::Thread(tid, g));
                        } else {
                            self.inactive.push_back(Item::Thread(tid, g));
                        }
                    } else {
                        let gen = self.threads[tid as usize].gen;
                        let pool = &mut self.future_pool;
                        self.future.entry(self.time.saturating_add(d)).or_insert_with(|| pool.pop().unwrap_or_default()).push(Future::Wake(tid, gen));
                    }
                    self.stats.thread_steps += steps;
                    return Ok(());
                }
                Op::EvNba => {
                    self.stats.thread_steps += steps;
                    let Some((terms, left, parts, skew, then)) = self.ev_nbas.remove(&tid) else {
                        self.end_thread(tid);
                        return Ok(());
                    };
                    if left == 0 {
                        match then {
                            // an edge skew: the edge, unless the event was that edge
                            Some((t2, cond)) if Ev::new(self).truth(&cond)? != Some(true) => {
                                self.ev_nbas.insert(tid, (t2.clone(), 0, parts, skew, None));
                                self.wait_event(tid, &t2, pc);
                            }
                            _ => {
                                self.nba(parts, if skew > 0 { Some(skew) } else { None })?;
                                self.end_thread(tid);
                            }
                        }
                    } else {
                        self.ev_nbas.insert(tid, (terms.clone(), left - 1, parts, skew, then));
                        self.wait_event(tid, &terms, pc);
                    }
                    return Ok(());
                }
                Op::Event(terms) => {
                    self.wait_event(tid, terms, pc + 1);
                    self.stats.thread_steps += steps;
                    return Ok(());
                }
                Op::Wait(c) => {
                    let mut ev = Ev::new(self);
                    if ev.truth(c)? == Some(true) {
                        pc += 1;
                        continue;
                    }
                    let gen = self.threads[tid as usize].gen;
                    // a condition on a reference formal waits on its actual
                    let c = match self.ref_tgt.is_empty() {
                        true => None,
                        false => crate::refwait::rebind(c, &self.ref_tgt, &self.d),
                    }
                    .unwrap_or_else(|| c.clone());
                    let mut r = Vec::new();
                    expr_reads(&c, &mut r, &self.d);
                    for s in r {
                        self.dyn_waiters[s.var as usize].push(DynWaiter { tid, gen });
                        self.jit_flags[s.var as usize] |= 1;
                    }
                    let t = &mut self.threads[tid as usize];
                    t.wait_cond = Some(c);
                    t.pc = pc + 1;
                    self.stats.thread_steps += steps;
                    return Ok(());
                }
                Op::Fork(kind, entries, autos) => {
                    let name = self.threads[tid as usize].name.clone();
                    let refs = self.fork_refs(autos);
                    let mut autos = autos.to_vec();
                    for (_, s) in &refs {
                        // the actual is an automatic variable of the caller
                        if let Some((a, _)) = s.1.filter(|(a, _)| !autos.contains(a) && self.owned_cell(tid, *a).is_some()) {
                            autos.push(a);
                        }
                    }
                    // cells of the automatic variables the branches refer to
                    let mut cells: Vec<(VarId, Cell)> = Vec::with_capacity(autos.len());
                    for &v in autos.iter() {
                        let c = if self.d.vars[v as usize].fork_local {
                            let c = self.new_cell(v);
                            // each activation gets its own copy of a container
                            if let Some(ct) = self.d.vars[v as usize].ct.clone() {
                                for x in c.borrow_mut().iter_mut() {
                                    let h = x.lo();
                                    if h != 0 {
                                        let o = self.heap.copy_of(h, &ct);
                                        *x = V::from_u64(64, self.heap.alloc(o));
                                    }
                                }
                            }
                            c
                        } else if let Some(i) = self.owned_cell(tid, v) {
                            let c = self.threads[tid as usize].autos[i].1.clone();
                            *c.borrow_mut() = self.raw_read(v);
                            c
                        } else {
                            let c = self.new_cell(v);
                            self.threads[tid as usize].autos.push((v, c.clone()));
                            c
                        };
                        cells.push((v, c));
                    }
                    let mut kids = Vec::new();
                    for e in entries {
                        let c = self.spawn(*e, Some(tid), name.clone());
                        self.threads[c as usize].autos = cells.clone();
                        self.threads[c as usize].refs = refs.clone();
                        kids.push(c);
                    }
                    // children run in the active region after the parent suspends (or immediately for join_none,
                    // after the parent's next blocking point)
                    for c in &kids {
                        self.ready(*c);
                    }
                    let t = &mut self.threads[tid as usize];
                    t.children.extend(kids.iter().copied());
                    t.pc = pc + 1;
                    match kind {
                        ForkKind::None => {
                            pc += 1;
                        }
                        _ => {
                            if kids.is_empty() {
                                pc += 1;
                                continue;
                            }
                            t.join = Some(*kind);
                            t.join_set = kids;
                            self.stats.thread_steps += steps;
                            return Ok(());
                        }
                    }
                }
                Op::WaitFork => {
                    let t = &mut self.threads[tid as usize];
                    t.children.retain(|_| true);
                    let alive: Vec<ThreadId> = t.children.clone();
                    let any_alive = alive.iter().any(|c| self.threads[*c as usize].alive);
                    if !any_alive {
                        self.threads[tid as usize].children.clear();
                        pc += 1;
                        continue;
                    }
                    let t = &mut self.threads[tid as usize];
                    t.waiting_fork = true;
                    t.pc = pc + 1;
                    return Ok(());
                }
                Op::RepeatInit(e) => {
                    let mut ev = Ev::new(self);
                    let v = ev.eval(e)?;
                    let n = eval::to_i64(&v, e.w, e.s).unwrap_or(0);
                    self.threads[tid as usize].counters.push(n);
                    pc += 1;
                }
                Op::RepeatTest(t) => {
                    let c = self.threads[tid as usize].counters.last_mut().unwrap();
                    if *c <= 0 {
                        pc = *t;
                    } else {
                        *c -= 1;
                        pc += 1;
                    }
                }
                Op::PopCounter => {
                    self.threads[tid as usize].counters.pop();
                    pc += 1;
                }
                Op::Call(..) | Op::VCall(..) => {
                    let (f, entry, ins, outs, pre) = match &code[pc] {
                        Op::Call(f, entry, ins, outs) => (*f, *entry, ins.clone(), outs.clone(), None),
                        Op::VCall(f, slot, ins, outs) => {
                            // the arguments are evaluated once; the target is
                            // resolved from the object (the first input)
                            let mut ev = Ev::new(self);
                            let mut vals = Vec::with_capacity(ins.len());
                            for e in ins.iter() {
                                vals.push(ev.eval_arg(e)?);
                            }
                            let h = match vals.first() {
                                Some(crate::cont::AV::V(x)) => x.lo(),
                                _ => 0,
                            };
                            let t = ev.resolve_virtual(*f, *slot, h)?;
                            let outs = Rc::new(ev.remap_outs(*f, t, outs));
                            let entry = match self.task_entry.get(&t) {
                                Some(e) => *e,
                                None => {
                                    // a timing-free implementation: run it in place
                                    let mut ev = Ev::new(self);
                                    let fl = ev.task_vals(t, vals, &outs)?;
                                    if fl == Flow::Finish {
                                        self.finished = true;
                                        self.threads[tid as usize].pc = pc + 1;
                                        return Ok(());
                                    }
                                    pc += 1;
                                    continue;
                                }
                            };
                            (t, entry, ins.clone(), outs, Some(vals))
                        }
                        _ => unreachable!(),
                    };
                    let (f, entry) = (&f, &entry);
                    let func = &self.d.funcs[*f as usize];
                    if crate::eval::trace_calls() {
                        eprintln!("call {} (task) at {} thread {}", func.name, self.time, tid);
                    }
                    let args: Vec<(&'static str, VarId)> = func.args.clone();
                    let automatic = func.automatic;
                    let vals = match pre {
                        Some(v) => v,
                        None => {
                            let mut ev = Ev::new(self);
                            let mut vals = Vec::new();
                            for e in ins.iter() {
                                vals.push(ev.eval_arg(e)?);
                            }
                            vals
                        }
                    };
                    // reference formals: aliases of their actuals (IEEE
                    // 1800-2017 13.5.2); the frame below uses their own storage
                    let mut refs = Vec::new();
                    if !self.d.funcs[*f as usize].refs.is_empty() {
                        let frefs = self.d.funcs[*f as usize].refs.clone();
                        let crefs = Ev::new(self).const_refs(*f, &ins[..]);
                        for (lv, fv) in outs.iter().chain(crefs.iter()) {
                            if !frefs.contains(fv) {
                                continue;
                            }
                            let mut st = None;
                            if matches!(lv, LV::Var(_) | LV::Elem(..)) {
                                let mut ts = Vec::new();
                                Ev::new(self).resolve(lv, &mut ts)?;
                                if ts.len() == 1 {
                                    if let Some(prev) = self.ref_set(*fv, Some((&ts[0], matches!(lv, LV::Var(_))))) {
                                        st = self.ref_state(*fv);
                                        // (a variable of the callee's own frame, of a recursive
                                        // call: a new instance replaces it, so it is copied)
                                        if st.is_some_and(|s| s.1.is_some_and(|(a, _)| self.d.funcs[*f as usize].owns(a))) {
                                            st = None;
                                        }
                                        self.ref_restore(*fv, prev);
                                    }
                                }
                            }
                            if st.is_none() && self.d.funcs[*f as usize].static_refs.contains(fv) {
                                return Err(eval::static_ref_error(&self.d.funcs[*f as usize].name));
                            }
                            refs.push((*fv, st));
                        }
                        for &rf in &frefs {
                            self.ref_set(rf, None);
                        }
                    }
                    // automatic task: a fresh frame owned by this thread
                    let mut frame = Vec::new();
                    let mut saved = None;
                    let autos = !self.d.funcs[*f as usize].autos.is_empty();
                    if automatic || autos {
                        let func = &self.d.funcs[*f as usize];
                        frame = if automatic {
                            func.args.iter().map(|a| a.1).chain(func.locals.iter().copied()).chain(func.ret).chain(func.autos.iter().copied()).collect()
                        } else {
                            // a static task: only its automatic block variables
                            func.autos.clone()
                        };
                        frame.retain(|v| !refs.iter().any(|(f, st)| f == v && st.is_some()));
                        let mut old = Vec::new();
                        for &v in &frame {
                            let c = self.new_cell(v);
                            match self.owned_cell(tid, v) {
                                Some(i) => {
                                    let prev = std::mem::replace(&mut self.threads[tid as usize].autos[i].1, c);
                                    *prev.borrow_mut() = self.raw_read(v);
                                    old.push((v, prev));
                                }
                                None => self.threads[tid as usize].autos.push((v, c)),
                            }
                            let var = &self.d.vars[v as usize];
                            let init = if (var.kind == VKind::Event && var.ct.is_none()) || !var.evo.is_empty() {
                                // events (also those inside structs) refer to new event objects
                                let n = var.elems();
                                let mut ev = Ev::new(self);
                                (0..n).map(|_| ev.fresh_elem(v)).collect()
                            } else {
                                vec![var.init.clone(); var.elems()]
                            };
                            self.raw_write(v, &init);
                        }
                        if !old.is_empty() {
                            saved = Some(old);
                        }
                    }
                    for (rf, st) in &refs {
                        if let Some(st) = st {
                            self.ref_restore(*rf, *st);
                        }
                    }
                    let mut vals = vals.into_iter();
                    for (dir, v) in args {
                        if dir != "output" {
                            if let Some(x) = vals.next() {
                                if !refs.iter().any(|(f, st)| *f == v && st.is_some()) {
                                    Ev::new(self).put_arg(v, x)?;
                                }
                            }
                        }
                    }
                    let cdepth = self.threads[tid as usize].counters.len();
                    self.threads[tid as usize].calls.push(Call { ret: pc + 1, cdepth, outs: outs.clone(), saved, frame, refs });
                    pc = *entry;
                }
                Op::Ret => {
                    pc = self.pop_frame(tid, true)?;
                }
                Op::End => {
                    self.stats.thread_steps += steps;
                    self.end_thread(tid);
                    return Ok(());
                }
            }
        }
    }

    /// leave the innermost task frame of the running thread `tid` (copying
    /// the outputs, unless the task was disabled); returns the return pc
    fn pop_frame(&mut self, tid: ThreadId, copy_outs: bool) -> Result<usize, String> {
                    let call = self.threads[tid as usize].calls.pop().ok_or("return outside a task")?;
                    // repeat counters left by a `return` from inside a repeat loop
                    self.threads[tid as usize].counters.truncate(call.cdepth);
                    let bound = |fv: &VarId| call.refs.iter().any(|(f, st)| f == fv && st.is_some());
                    let mut outv = Vec::with_capacity(call.outs.len());
                    if copy_outs {
                        for (_, fv) in call.outs.iter() {
                            if !bound(fv) {
                                outv.push(Ev::new(self).read_formal(*fv));
                            }
                        }
                    }
                    // the reference formals get back their own storage (the
                    // caller's frame is restored next)
                    for (f, _) in &call.refs {
                        self.ref_set(*f, None);
                    }
                    // leave the frame: restore the caller's cells (recursion) or give the variables up
                    let old = call.saved.unwrap_or_default();
                    for &v in &call.frame {
                        // threads forked by the task keep the frame's last values
                        if let Some(i) = self.owned_cell(tid, v) {
                            if Rc::strong_count(&self.threads[tid as usize].autos[i].1) > 1 {
                                let vals = self.raw_read(v);
                                *self.threads[tid as usize].autos[i].1.borrow_mut() = vals;
                                continue;
                            }
                        }
                        // containers of the frame that no forked thread still uses
                        if self.d.vars[v as usize].ct.is_some() {
                            if let Some(i) = self.owned_cell(tid, v) {
                                if Rc::strong_count(&self.threads[tid as usize].autos[i].1) == 1 {
                                    let vals = self.raw_read(v);
                                    self.free_handles(v, &vals);
                                    let zero = vec![V::zero(64); vals.len()];
                                    self.raw_write(v, &zero);
                                }
                            }
                        }
                    }
                    for &v in &call.frame {
                        match (old.iter().find(|(x, _)| *x == v), self.owned_cell(tid, v)) {
                            (Some((_, c)), Some(i)) => {
                                let vals = c.borrow().clone();
                                self.raw_write(v, &vals);
                                self.threads[tid as usize].autos[i].1 = c.clone();
                            }
                            (None, Some(i)) => {
                                self.threads[tid as usize].autos.remove(i);
                            }
                            _ => {}
                        }
                    }
                    if !call.refs.is_empty() {
                        self.ref_apply(tid);
                    }
                    for ((lv, fv), x) in call.outs.iter().filter(|o| !bound(&o.1)).zip(outv) {
                        Ev::new(self).assign_formal(lv, *fv, x)?;
                    }
                    Ok(call.ret)
    }

    /// `disable b` (IEEE 1800-2017 9.6.2): every process executing block
    /// `b` stops executing it. A thread that entered the block continues
    /// after it (leaving the task frames called from inside it); a thread
    /// started inside the block (a fork branch) is killed. `cur` is the
    /// running thread and its pc; the result says what it has to do.
    fn disable_block(&mut self, b: BlockId, cur: Option<(ThreadId, usize)>) -> Disabled {
        let b = self.d.block_alias.get(&b).copied().unwrap_or(b);
        let Some(ranges) = self.blocks.ranges.get(&b).cloned() else {
            return Disabled::No;
        };
        let mut victims = Vec::new();
        let mut owners = Vec::new();
        for (t, th) in self.threads.iter().enumerate() {
            if !th.alive {
                continue;
            }
            let n = th.calls.len();
            let pos = |m: usize| match cur {
                _ if m < n => th.calls[m].ret - 1,
                Some((c, p)) if c as usize == t => p,
                _ => th.pc,
            };
            // the outermost frame executing the block
            let Some((m, (s, e))) = (0..=n).find_map(|m| {
                let p = pos(m);
                ranges.iter().find(|(s, e)| p >= *s && p < *e).map(|r| (m, *r))
            }) else {
                continue;
            };
            if m == 0 && th.start > s && th.start < e {
                victims.push(t as ThreadId);
            } else {
                owners.push((t as ThreadId, m, e));
            }
        }
        let me = cur.map(|c| c.0);
        for v in victims {
            if self.threads[v as usize].alive {
                self.kill_thread(v);
            }
        }
        let mut r = Disabled::No;
        if let Some(c) = me {
            if !self.threads[c as usize].alive {
                r = Disabled::Killed;
            }
        }
        for (t, m, e) in owners {
            if !self.threads[t as usize].alive {
                continue;
            }
            if Some(t) == me {
                r = Disabled::Unwind(m, e);
                continue;
            }
            // an import task of the thread suspended in an exported task is
            // disabled with the frames it was called from (§35.9)
            if !self.d.dpi.exports.is_empty() && crate::dpi::has_coroutines() {
                crate::dpi::thread_killed(self, t);
            }
            let th = &mut self.threads[t as usize];
            th.unwind = Some((m, e));
            th.gen = th.gen.wrapping_add(1);
            th.ev_terms = None;
            th.wait_cond = None;
            th.ev_prev.clear();
            th.join = None;
            th.join_set.clear();
            th.waiting_fork = false;
            self.ready(t);
        }
        r
    }

    /// the running thread `tid` at `pc` leaves the task frames above call
    /// level `m` and continues at `e` (in frame `m`) after a disable
    fn unwind(&mut self, tid: ThreadId, m: usize, pc: usize, e: usize) -> Result<(), String> {
        let rd = |p: usize| self.blocks.rdepth.get(p).copied().unwrap_or(0) as usize;
        let th = &self.threads[tid as usize];
        let n = th.calls.len();
        let mut drop = rd(pc);
        for k in m..n {
            drop += rd(th.calls[k].ret - 1);
        }
        let keep = (th.counters.len() + rd(e)).saturating_sub(drop);
        while self.threads[tid as usize].calls.len() > m {
            self.pop_frame(tid, false)?;
        }
        self.threads[tid as usize].counters.truncate(keep);
        Ok(())
    }

    /// kill thread `tid` and its descendants (process::kill): its parent's
    /// join or wait fork may complete
    fn kill_thread(&mut self, tid: ThreadId) {
        if self.procs_used {
            if let Some(&serial) = self.thread_serial.get(tid as usize) {
                self.killed.insert(serial);
            }
        }
        // detach from the parent's join
        if let Some(p) = self.threads[tid as usize].parent {
            self.threads[p as usize].children.retain(|c| *c != tid);
        }
        let parent = self.threads[tid as usize].parent;
        self.kill_tree(tid);
        if let Some(p) = parent {
            let pt = &mut self.threads[p as usize];
            let resume = pt.join_done(tid) || (pt.waiting_fork && pt.children.is_empty());
            if resume && pt.alive && Some(p) != self.cur_thread {
                pt.join = None;
                pt.join_set.clear();
                pt.waiting_fork = false;
                self.ready(p);
            }
        }
    }

    /// collect unreachable class objects (call only at a safe point: no
    /// handle may be held outside the places scanned here)
    fn gc(&mut self) {
        let d = self.d.clone();
        let mut m = crate::gc::Marker::new(&self.heap, &d.classes);
        // variables (automatic ones of the running thread included; stale
        // values of suspended threads' automatics only keep garbage alive)
        for (vi, v) in d.vars.iter().enumerate() {
            if v.kind == VKind::Handle || (v.kind == VKind::Event && v.ct.is_some()) {
                let meta = &self.meta[vi];
                for e in 0..meta.elems {
                    m.root(self.slab[meta.base + e * meta.stride], v.ct.as_ref());
                }
            } else if v.hh {
                // structs holding handles at any bit offset
                let meta = &self.meta[vi];
                for e in 0..meta.elems {
                    let x = V::from_words(v.w, &self.slab[meta.base + e * meta.stride..][..meta.nw], &[]);
                    crate::gc::any_handles(&x, v.w, |h| m.root(h, None));
                }
            } else if v.kind == VKind::Event {
                // events (each word a handle)
                let meta = &self.meta[vi];
                for e in 0..meta.elems {
                    for k in 0..meta.nw {
                        m.root(self.slab[meta.base + e * meta.stride + k], None);
                    }
                }
            } else if v.kind == VKind::Str {
                let meta = &self.meta[vi];
                for e in 0..meta.elems {
                    let x = V::from_words(v.w, &self.slab[meta.base + e * meta.stride..][..meta.nw], &[]);
                    m.root_strs(&x, v.w);
                }
            }
        }
        // automatic variables of suspended threads and of their callers' frames
        let handle_vals = |m: &mut crate::gc::Marker, v: VarId, vals: &[V]| {
            let var = &d.vars[v as usize];
            if var.kind == VKind::Handle || (var.kind == VKind::Event && var.ct.is_some()) {
                for x in vals {
                    m.root(x.lo(), var.ct.as_ref());
                }
            } else if var.hh {
                for x in vals {
                    crate::gc::any_handles(x, var.w, |h| m.root(h, None));
                }
            } else if var.kind == VKind::Event {
                for x in vals {
                    crate::gc::ev_words(x, var.w, |h| m.root(h, None));
                }
            } else if var.kind == VKind::Str {
                for x in vals {
                    m.root_strs(x, var.w);
                }
            }
        };
        for t in self.threads.iter().filter(|t| t.alive) {
            for (v, c) in &t.autos {
                handle_vals(&mut m, *v, &c.borrow());
            }
            for call in &t.calls {
                for (v, c) in call.saved.iter().flatten() {
                    handle_vals(&mut m, *v, &c.borrow());
                }
            }
            // the event objects a thread waits on
            for term in t.ev_terms.iter().flat_map(|x| x.iter()) {
                if let EK::Sys(n, a) = &term.e.k {
                    if let (true, Some(EK::Const(h))) = (n == "$__ev_state", a.first().map(|x| &x.k)) {
                        m.root(h.lo(), None);
                    }
                }
            }
        }
        // pending non-blocking and delayed assignments
        let target = |m: &mut crate::gc::Marker, t: &Target, x: &V| match &t.cel {
            Some((h, _, desc)) => {
                m.root(*h, None);
                if desc.econt.is_some() {
                    m.root(x.lo(), desc.econt.as_ref());
                } else if desc.ecls.is_some() || desc.eev {
                    m.root(x.lo(), None);
                } else if desc.ehh {
                    crate::gc::any_handles(x, desc.ew, |h| m.root(h, None));
                } else if desc.est {
                    m.root_strs(x, desc.ew);
                }
            }
            None => handle_vals(m, t.var, std::slice::from_ref(x)),
        };
        for n in &self.nba {
            if let Nba::W(t, x) | Nba::Vpi(t, x) = n {
                target(&mut m, t, x);
            }
        }
        for f in self.future.values().flatten() {
            if let Future::Nba(ws) | Future::VpiNba(ws) | Future::Assign(_, _, ws) = f {
                for (t, x) in ws {
                    target(&mut m, t, x);
                }
            }
        }
        for (_, _, ws, _, _) in self.ev_nbas.values() {
            for (t, x) in ws {
                target(&mut m, t, x);
            }
        }
        // values captured by pending deferred assertion reports (a struct
        // holding strings or handles)
        for (_, _, st, _) in &self.deferred_q {
            let mut st = st;
            while let Stmt::Line(_, b) = st {
                st = b;
            }
            let args: Vec<&Expr> = match st {
                Stmt::Sys(_, a, _, _) => a.iter().filter_map(|a| if let SysArg::E(e) = a { Some(e) } else { None }).collect(),
                Stmt::Task(_, a, _) => a.iter().collect(),
                _ => Vec::new(),
            };
            for e in args {
                if let EK::Const(x) = &e.k {
                    crate::gc::any_handles(x, e.w, |h| m.root(h, None));
                }
            }
        }
        // automatic variables captured by threads forked in functions
        for (_, cells) in &self.fn_fork_pending {
            for (v, c) in cells {
                handle_vals(&mut m, *v, &c.borrow());
            }
        }
        // values of continuous assignments to string variables waiting for their delay
        for xs in self.ca_pend.values() {
            for x in xs {
                m.root(x.lo(), None);
            }
        }
        if let Some(c) = &self.cover {
            c.gc_roots(&d, &mut |h, ct| m.root(h, ct));
        }
        // local variables of pending assertion threads
        if let Some(s) = &self.sva {
            s.gc_roots(&d, &mut |h| m.root(h, None));
        }
        let (live, strs) = m.finish();
        strs.sweep();
        let freed = self.heap.sweep(&live, &d.classes);
        self.heap.gc_done(freed);
        self.stats.gc_runs = self.heap.gc.runs;
        self.stats.gc_freed = self.heap.gc.freed;
        self.stats.gc_live = self.heap.gc.live as u64;
        let (_, sf, sl) = crate::strs::stats();
        (self.stats.str_freed, self.stats.str_live) = (sf, sl as u64);
    }

    /// the thread running now (None in static processes)
    pub fn current_thread(&self) -> Option<ThreadId> {
        self.cur_thread
    }

    fn kill_tree(&mut self, tid: ThreadId) {
        let kids = std::mem::take(&mut self.threads[tid as usize].children);
        for c in kids {
            self.kill_tree(c);
        }
        if self.threads[tid as usize].alive && !self.d.dpi.exports.is_empty() && crate::dpi::has_coroutines() {
            // an imported task suspended in an exported task is disabled
            crate::dpi::thread_killed(self, tid);
        }
        if self.threads[tid as usize].alive {
            self.threads[tid as usize].alive = false;
            self.threads[tid as usize].gen = self.threads[tid as usize].gen.wrapping_add(1);
            self.threads[tid as usize].parent = None;
            self.free_threads.push(tid);
            if self.procs_used {
                self.killed.insert(self.thread_serial[tid as usize]);
            }
            self.proc_ended();
        }
    }

    // ------------------------------------------------------------ system tasks

    fn display_args(&self, args: &[SysArg]) -> Vec<Expr> {
        args.iter()
            .map(|a| match a {
                SysArg::E(e) => e.clone(),
                SysArg::Empty => {
                    let mut e = Expr::konst(8, false, V::N(b' ' as u64, 0));
                    e.st = true;
                    e
                }
                SysArg::Arr(v) => Expr::new(EK::Var(*v), self.d.vars[*v as usize].w, false),
                SysArg::Scope(s) => {
                    let (w, v) = val::from_str(s);
                    let mut e = Expr::konst(w, false, v);
                    e.st = true;
                    e
                }
            })
            .collect()
    }

    /// A $monitor / $fmonitor display list.
    fn new_monitor(&self, args: &[SysArg], conv: char, scope: &str) -> Monitor {
        let a = self.display_args(args);
        let watched: Vec<Expr> = a.iter().filter(|e| !(e.st && e.is_const()) && !matches!(&e.k, EK::Sys(n, _) if matches!(n.as_str(), "$time" | "$stime" | "$realtime" | "$__time" | "$__stime" | "$__realtime"))).cloned().collect();
        // %v: a change of strength alone is a change, too
        let mut watched = watched;
        if a.iter().any(|e| eval::is_string_lit(e) && has_v_conv(&val::to_str(e.w, &eval_const(e)))) {
            let mut extra = Vec::new();
            for e in &watched {
                let u = match &e.k {
                    EK::Var(u) => Some(*u),
                    EK::Slice { base, idx: None, .. } => match base.k {
                        EK::Var(u) => Some(u),
                        _ => None,
                    },
                    _ => None,
                };
                if let Some(sv) = u.and_then(|u| self.d.str_of.get(&u)) {
                    extra.push(Expr::new(EK::Var(*sv), self.d.vars[*sv as usize].w, false));
                }
            }
            watched.extend(extra);
        }
        Monitor { args: watched, fmt_args: a, scope: Rc::from(scope), conv, last: None }
    }

    fn fd_arg(&mut self, args: &[SysArg]) -> Result<u32, String> {
        match args.first() {
            Some(SysArg::E(e)) => {
                let mut ev = Ev::new(self);
                Ok(ev.eval(e)?.lo() as u32)
            }
            _ => Err("missing file descriptor".into()),
        }
    }

    fn write_fd(&mut self, fd: u32, s: &str) {
        if fd & 0x8000_0000 == 0 {
            // multichannel descriptor: bit 0 = stdout
            if fd & 1 != 0 {
                let _ = self.out.write_all(s.as_bytes());
            }
            for b in 1..31 {
                if fd & (1 << b) != 0 {
                    if let Some(f) = self.files.get_mut(&(1 << b)) {
                        let _ = f.write_all(s.as_bytes());
                    }
                }
            }
        } else if fd == 0x8000_0001 {
            let _ = self.out.write_all(s.as_bytes());
        } else if fd == 0x8000_0002 {
            let _ = self.out.flush();
            eprint!("{}", s);
        } else if let Some(f) = self.files.get_mut(&fd) {
            let _ = f.write_all(s.as_bytes());
        }
    }

    fn sys(&mut self, name: &str, args: &[SysArg], scope: &str, loc: Loc) -> Result<Flow, String> {
        let conv = match name.chars().last().unwrap_or('d') {
            'b' => 'b',
            'h' => 'h',
            'o' => 'o',
            _ => 'd',
        };
        match name {
            "$__sva_tick" | "$__sva_queue" | "$assertcontrol" => return crate::sva::systask(self, name, args, scope, loc),
            "$__cg_tick" | "$__cg_tick_site" | "$__cg_tick_obj" | "$__cg_opt" => return crate::cover::systask(self, name, args),
            "$__sp_tchk" | "$__sp_node" | "$sdf_annotate" => return crate::specify::systask(self, name, args, scope),
            "$__dpi" | "$__dpi_co_start" | "$__dpi_co_args" | "$__dpi_co_resume" => return crate::dpi::systask(self, name, args),
            "$display" | "$displayb" | "$displayh" | "$displayo" | "$write" | "$writeb" | "$writeh" | "$writeo" => {
                let a = self.display_args(args);
                let mut ev = Ev::new(self);
                let s = ev.format(&a, conv, scope)?;
                let _ = self.out.write_all(s.as_bytes());
                if name.starts_with("$display") {
                    let _ = self.out.write_all(b"\n");
                }
            }
            "$fdisplay" | "$fdisplayb" | "$fdisplayh" | "$fdisplayo" | "$fwrite" | "$fwriteb" | "$fwriteh" | "$fwriteo" => {
                let fd = self.fd_arg(args)?;
                let a = self.display_args(&args[1..]);
                let mut ev = Ev::new(self);
                let mut s = ev.format(&a, conv, scope)?;
                if name.starts_with("$fdisplay") {
                    s.push('\n');
                }
                self.write_fd(fd, &s);
            }
            "$strobe" | "$strobeb" | "$strobeh" | "$strobeo" => {
                // evaluated in the postponed region: capture the args now, format later
                // (values must be the ones at the end of the time slot)
                let a = self.display_args(args);
                let tid = self.cur_thread;
                let _ = tid;
                self.strobes_pending(a, conv, scope.to_string());
            }
            "$fstrobe" | "$fstrobeb" | "$fstrobeh" | "$fstrobeo" => {
                let fd = self.fd_arg(args)?;
                let a = self.display_args(&args[1..]);
                self.strobe_q.push((a, conv, Rc::from(scope), Some(fd)));
            }
            "$fmonitor" | "$fmonitorb" | "$fmonitorh" | "$fmonitoro" => {
                let fd = self.fd_arg(args)?;
                let m = self.new_monitor(&args[1..], conv, scope);
                self.fmonitors.push((fd, m));
            }
            "$monitor" | "$monitorb" | "$monitorh" | "$monitoro" => {
                self.monitor = Some(self.new_monitor(args, conv, scope));
            }
            "$__new_autos" => {
                let vs: Vec<VarId> = args
                    .iter()
                    .filter_map(|a| match a {
                        SysArg::E(Expr { k: EK::Const(v), .. }) => Some(v.lo() as VarId),
                        _ => None,
                    })
                    .collect();
                self.new_autos(&vs);
            }
            "$__spawn" => {
                let k = match args.first() {
                    Some(SysArg::E(Expr { k: EK::Const(v), .. })) => v.lo() as usize,
                    _ => 0,
                };
                self.spawn_fn_fork(k);
            }
            "$monitoron" => self.monitor_on = true,
            "$monitoroff" => {
                // a change seen while the monitor was on is still reported at
                // the end of this time step (as iverilog does)
                self.monitor_flush = self.monitor_flush || self.monitor_on;
                self.monitor_on = false;
            }
            "$finish" | "$stop" => {
                return Ok(Flow::Finish);
            }
            "$exit" => {
                // end the program of the calling thread (IEEE 1800-2017 §24.7)
                match self.cur_thread.and_then(|t| if self.running { self.threads[t as usize].prog } else { None }) {
                    Some(pg) => self.program_ended(pg),
                    None => return Ok(Flow::Finish),
                }
            }
            crate::endless::TASK => {
                // (with its location: compiled code calls the task directly)
                let m = "endless loop: its condition stays true and nothing in the loop changes it or lets time advance";
                return Err(if loc.line > 0 { format!("{} [at file {} line {}]", m, loc.file, loc.line) } else { m.into() });
            }
            "$info" | "$warning" | "$error" | "$fatal" => {
                let skip = if name == "$fatal" && matches!(args.first(), Some(SysArg::E(e)) if !e.st) { 1 } else { 0 };
                let a = self.display_args(&args[skip.min(args.len())..]);
                let mut ev = Ev::new(self);
                let s = ev.format(&a, 'd', scope)?;
                let sev = match name {
                    "$info" => "INFO",
                    "$warning" => "WARNING",
                    "$error" => "ERROR",
                    _ => "FATAL",
                };
                if name == "$error" || name == "$fatal" {
                    self.errors += 1;
                }
                let file = self.d.files.get(loc.file as usize).cloned().unwrap_or_default();
                let _ = writeln!(self.out, "{}: {}:{}: {}", sev, file, loc.line, s);
                if name == "$fatal" {
                    self.fatal = true;
                    return Ok(Flow::Finish);
                }
            }
            "$__deferred" => {
                let i = match args.first() {
                    Some(SysArg::E(e)) => eval_const(e).to_u64().unwrap_or(0) as usize,
                    _ => 0,
                };
                // the immediate assertion (for $assertkill)
                let a = match args.get(1) {
                    Some(SysArg::E(e)) => eval_const(e).to_u64().unwrap_or(0) as u32,
                    _ => u32::MAX,
                };
                let d = self.d.clone();
                let (fin, st) = &d.deferred_actions[i];
                let st = self.defer_capture(st)?;
                let owner = self.defer_owner;
                self.deferred_q.push((owner, *fin, st, a));
            }
            "$__unique_viol" => {
                // a matured violation report of a unique / unique0 /
                // priority if or case statement (12.4.2.1)
                let text = |i: usize| match args.get(i) {
                    Some(SysArg::E(e)) => val::to_str(e.w, &eval_const(e)),
                    _ => String::new(),
                };
                let file = self.d.files.get(loc.file as usize).cloned().unwrap_or_default();
                let _ = writeln!(self.out, "WARNING: {}:{}: '{}' statement violated in {}: {}", file, loc.line, text(0), scope, text(1));
            }
            "$__assert_fail" => {
                self.errors += 1;
                let file = self.d.files.get(loc.file as usize).cloned().unwrap_or_default();
                let _ = writeln!(self.out, "ERROR: {}:{}: assertion failed in {}", file, loc.line, scope);
            }
            "$readmemh" | "$readmemb" => self.readmem(name == "$readmemh", args, loc)?,
            "$readmempath" => {
                // directories ("a:b:c") searched for relative $readmem files (an
                // Icarus Verilog extension)
                let file = self.d.files.get(loc.file as usize).cloned().unwrap_or_default();
                let warn = format!("WARNING: {}:{}: ", file, loc.line);
                let (w, v) = match args.first() {
                    Some(SysArg::E(e)) => {
                        let mut ev = Ev::new(self);
                        (e.w, ev.eval(e)?)
                    }
                    _ => (0, V::zero(1)),
                };
                let mut bytes = Vec::new();
                if !v.has_xz() {
                    for k in (0..w.div_ceil(8)).rev() {
                        let b = val::get_bits(&v, w, 8 * k as i64, 8).lo() as u8;
                        if b != 0 || !bytes.is_empty() {
                            bytes.push(b);
                        }
                    }
                }
                if bytes.is_empty() {
                    let _ = writeln!(self.out, "{}$readmempath's argument has an empty or undefined value.", warn);
                } else if bytes.iter().any(|b| !(0x20..0x7f).contains(b)) {
                    let mut q = String::from("\"");
                    for b in &bytes {
                        if (0x20..0x7f).contains(b) {
                            q.push(*b as char);
                        } else {
                            q.push_str(&format!("\\{:03o}", b));
                        }
                    }
                    q.push('"');
                    let _ = writeln!(self.out, "{}$readmempath's argument contains non-printable characters.\n{:w$}{}", warn, "", q, w = warn.len());
                } else {
                    self.readmem_path.clear();
                    for dir in String::from_utf8_lossy(&bytes).split(':') {
                        if std::path::Path::new(dir).is_dir() {
                            self.readmem_path.push(dir.to_string());
                        } else {
                            let _ = writeln!(self.out, "{}$readmempath could not find directory \"{}\"!", warn, dir);
                        }
                    }
                }
            }
            "$writememh" | "$writememb" => self.writemem(name == "$writememh", args)?,
            "$fclose" => {
                let fd = self.fd_arg(args)?;
                // closing a file cancels its $fmonitor and $fstrobe tasks
                self.fmonitors.retain(|(f, _)| !fd_closes(*f, fd));
                self.strobe_q.retain(|(.., f)| f.map_or(true, |f| !fd_closes(f, fd)));
                if fd & 0x8000_0000 != 0 {
                    if let Some(mut f) = self.files.remove(&fd) {
                        let _ = f.flush();
                    }
                    self.read_files.remove(&fd);
                } else {
                    // a multichannel descriptor closes every channel whose bit is set (21.3.1)
                    self.mcd_close(fd);
                }
            }
            "$fflush" => {
                let _ = self.out.flush();
                for f in self.files.values_mut() {
                    let _ = f.flush();
                }
            }
            "$dumpfile" | "$dumpvars" | "$dumpon" | "$dumpoff" | "$dumpall" | "$dumplimit" | "$dumpflush" if self.dump_cli.is_some() => self.dump_ignored(name),
            "$dumpfile" => {
                if let Some(SysArg::E(e)) = args.first() {
                    let mut ev = Ev::new(self);
                    let v = ev.eval(e)?;
                    self.vcd_path = val::to_str(e.w, &v);
                }
            }
            "$dumpvars" => self.dumpvars(args)?,
            "$dumpon" | "$dumpoff" | "$dumpall" | "$dumplimit" | "$dumpflush" => self.dump_control(name, args)?,
            "$dumpports" => self.dumpports(args)?,
            "$dumpportsoff" | "$dumpportson" | "$dumpportsall" | "$dumpportsflush" | "$dumpportslimit" => self.dumpports_control(name, args)?,
            "$timeformat" => {
                let mut ev = Ev::new(self);
                let mut vals = Vec::new();
                for a in args {
                    vals.push(match a {
                        SysArg::E(e) => Some((ev.eval(e)?, e.clone())),
                        _ => None,
                    });
                }
                let num = |i: usize, d: i64| -> i64 { vals.get(i).cloned().flatten().and_then(|(x, e)| eval::to_i64(&x, e.w, e.s)).unwrap_or(d) };
                let p = self.d.precision;
                self.timeformat = (num(0, p as i64) as i32, num(1, 0).max(0) as usize, match vals.get(2).cloned().flatten() {
                    Some((x, e)) => val::to_str(e.w, &x),
                    None => String::new(),
                }, num(3, 20).max(0) as usize);
                let w = num(3, 20);
                if w < 0 {
                    let file = self.d.files.get(loc.file as usize).cloned().unwrap_or_default();
                    let _ = writeln!(self.out, "WARNING: {}:{}: $timeformat's minimum width argument ({}) is negative, using 0.", file, loc.line, w);
                }
            }
            "$printtimescale" => {
                let sc = match args.first() {
                    Some(SysArg::Scope(s)) => s.clone(),
                    _ => scope.to_string(),
                };
                let (u, p) = self.scope_ts(&sc);
                let inst = self.d.time_units.iter().filter(|(n, _)| sc == *n || sc.starts_with(&format!("{}.", n))).map(|(n, _)| n.clone()).max_by_key(|n| n.len()).unwrap_or(sc);
                let _ = writeln!(self.out, "Time scale of ({}) is {} / {}", inst, unit_str(u), unit_str(p));
            }
            "$__fill" => {}
            "$system" | "$fscanf" | "$sscanf" | "$value$plusargs" | "$test$plusargs" | "$fgets" | "$fread" | "$fseek" | "$rewind" | "$ungetc" | "$fputc" => {
                // a system function called as a task: the result is discarded
                let es: Vec<Expr> = args
                    .iter()
                    .map(|a| match a {
                        SysArg::E(e) => e.clone(),
                        SysArg::Arr(v) => Expr::new(EK::Var(*v), 0, false),
                        _ => Expr::konst(1, false, V::zero(1)),
                    })
                    .collect();
                self.sysfunc(name, &es, 32)?;
            }
            "$__force" | "$__force_apply" => {
                let k = match args.first() {
                    Some(SysArg::E(e)) => {
                        let mut ev = Ev::new(self);
                        ev.eval(e)?.lo() as usize
                    }
                    _ => return Err("bad force".into()),
                };
                if name == "$__force" {
                    self.force_exec(k)?;
                } else {
                    self.force_apply(k);
                }
            }
            _ => {
                if self.vpi_on {
                    if let Some(r) = crate::vpi::call_systf(self, name, args, None, scope, loc) {
                        return r.map(|_| if self.finished { Flow::Finish } else { Flow::Normal });
                    }
                }
                return Err(format!("line {}: unsupported system task {}", loc.line, name));
            }
        }
        Ok(Flow::Normal)
    }

    /// time unit and precision of the module instance containing `scope`
    fn scope_ts(&self, scope: &str) -> (i32, i32) {
        let mut best: Option<(usize, (i32, i32))> = None;
        for (n, ts) in &self.d.time_units {
            if (scope == n || (scope.len() > n.len() && scope.starts_with(n.as_str()) && scope.as_bytes()[n.len()] == b'.')) && best.map(|b| n.len() > b.0).unwrap_or(true) {
                best = Some((n.len(), *ts));
            }
        }
        best.map(|b| b.1).unwrap_or((self.d.precision, self.d.precision))
    }

    fn strobes_pending(&mut self, a: Vec<Expr>, conv: char, scope: String) {
        // strobe values are those at the end of the time slot: format in the postponed region
        self.strobe_q.push((a, conv, Rc::from(scope.as_str()), None));
    }

    fn readmem(&mut self, hex: bool, args: &[SysArg], loc: Loc) -> Result<(), String> {
        let (fname, v) = match (args.first(), args.get(1)) {
            (Some(SysArg::E(f)), Some(SysArg::Arr(v))) => {
                let mut ev = Ev::new(self);
                let fv = ev.eval(f)?;
                (val::to_str(f.w, &fv), *v)
            }
            _ => return Err(format!("line {}: $readmem expects (file, memory)", loc.line)),
        };
        let (start, end) = self.mem_range(args)?;
        let var = self.d.vars[v as usize].clone();
        let (l, r) = var.udims[0];
        let lo = l.min(r);
        // with a start and an end address the words go from start towards
        // end, also downwards (IEEE 1800-2017 21.4); only that range is loaded
        let step = match (start, end) {
            (Some(s), Some(e)) if s > e => -1,
            _ => 1,
        };
        let (rlo, rhi) = match (start, end) {
            (Some(s), Some(e)) => (s.min(e), s.max(e)),
            (Some(s), None) => (s, l.max(r)),
            _ => (lo, l.max(r)),
        };
        // a relative name not found as is: the $readmempath directories
        let mut found = std::fs::read_to_string(&fname);
        if found.is_err() && !std::path::Path::new(&fname).is_absolute() {
            for dir in &self.readmem_path {
                if let Ok(t) = std::fs::read_to_string(std::path::Path::new(dir).join(&fname)) {
                    found = Ok(t);
                    break;
                }
            }
        }
        let text = match found {
            Ok(t) => t,
            Err(e) => {
                let _ = writeln!(self.out, "WARNING: {}:{}: $readmem: {}: {}", self.d.files.get(loc.file as usize).cloned().unwrap_or_default(), loc.line, fname, e);
                return Ok(());
            }
        };
        let text = strip_comments(&text);
        let mut addr = start.unwrap_or(lo);
        let radix = if hex { 4 } else { 1 };
        let w = var.w;
        for tok in text.split_whitespace() {
            if let Some(a) = tok.strip_prefix('@') {
                addr = i64::from_str_radix(a, 16).map_err(|_| format!("bad address {}", tok))?;
                continue;
            }
            let mut a = vec![0u64; val::nwords(w).max(1)];
            let mut b = vec![0u64; val::nwords(w).max(1)];
            let mut av = V::from_words(w.max(1), &a, &b);
            let mut bitpos = 0u32;
            for c in tok.chars().rev() {
                if c == '_' {
                    continue;
                }
                let (da, db) = match c.to_ascii_lowercase() {
                    'x' => ((1u64 << radix) - 1, (1u64 << radix) - 1),
                    'z' | '?' => (0, (1u64 << radix) - 1),
                    d => (d.to_digit(16).ok_or_else(|| format!("bad digit in {}", tok))? as u64, 0),
                };
                if bitpos < w {
                    val::set_bits(&mut av, w, bitpos as i64, radix.min(w - bitpos), &V::N(da, db));
                }
                bitpos += radix;
            }
            let _ = (&mut a, &mut b);
            // element offset for this address (first dimension only)
            if var.udims.len() == 1 {
                if addr >= lo && addr <= l.max(r) && addr >= rlo && addr <= rhi {
                    let off = (addr - lo) as usize;
                    self.put(v, off, av);
                }
            }
            addr += step;
        }
        Ok(())
    }

    /// the optional start and end addresses (arguments 3 and 4) of
    /// $readmemh / $readmemb / $writememh / $writememb
    fn mem_range(&mut self, args: &[SysArg]) -> Result<(Option<i64>, Option<i64>), String> {
        let mut ev = Ev::new(self);
        let mut at = |k: usize| -> Result<Option<i64>, String> {
            match args.get(k) {
                Some(SysArg::E(e)) => Ok(Some(ev.eval(e)?.lo() as i64)),
                _ => Ok(None),
            }
        };
        Ok((at(2)?, at(3)?))
    }

    /// open (create) a file on a free multichannel descriptor channel, as
    /// $fopen without a mode and vpi_mcd_open do; 0 if it cannot be opened
    /// or all 30 channels are in use
    pub fn mcd_open(&mut self, name: &str) -> u32 {
        let Some(bit) = (1..31).find(|b| !self.files.contains_key(&(1u32 << b))) else {
            return 0;
        };
        match std::fs::File::create(name) {
            Ok(f) => {
                self.files.insert(1 << bit, std::io::BufWriter::new(f));
                1 << bit
            }
            Err(_) => 0,
        }
    }

    /// the channels (bits 1 to 30) of `mcd` that are open
    pub fn mcd_open_channels(&self, mcd: u32) -> u32 {
        (1..31).map(|b| 1u32 << b).filter(|c| mcd & c != 0 && self.files.contains_key(c)).sum()
    }

    /// write to the files of the channels (bits 1 to 30) of `mcd`
    pub fn mcd_write(&mut self, mcd: u32, b: &[u8]) {
        for c in (1..31).map(|b| 1u32 << b).filter(|c| mcd & c != 0) {
            if let Some(f) = self.files.get_mut(&c) {
                let _ = f.write_all(b);
            }
        }
    }

    /// flush the files of the channels (bits 1 to 30) of `mcd`
    pub fn mcd_flush(&mut self, mcd: u32) {
        for c in (1..31).map(|b| 1u32 << b).filter(|c| mcd & c != 0) {
            if let Some(f) = self.files.get_mut(&c) {
                let _ = f.flush();
            }
        }
    }

    /// close the files of the channels (bits 1 to 30) of `mcd`; returns the
    /// channels of `mcd` that were not open
    pub fn mcd_close(&mut self, mcd: u32) -> u32 {
        let mut unclosed = mcd;
        for c in (1..31).map(|b| 1u32 << b).filter(|c| mcd & c != 0) {
            if let Some(mut f) = self.files.remove(&c) {
                let _ = f.flush();
                unclosed &= !c;
            }
        }
        unclosed
    }

    fn writemem(&mut self, hex: bool, args: &[SysArg]) -> Result<(), String> {
        let (fname, v) = match (args.first(), args.get(1)) {
            (Some(SysArg::E(f)), Some(SysArg::Arr(v))) => {
                let mut ev = Ev::new(self);
                let fv = ev.eval(f)?;
                (val::to_str(f.w, &fv), *v)
            }
            _ => return Err("$writemem expects (file, memory)".into()),
        };
        let n = self.meta[v as usize].elems;
        let w = self.d.vars[v as usize].w;
        // the words from the start address (default: the lowest one) to the
        // end address (default: the highest one), also downwards (21.4)
        let (start, end) = self.mem_range(args)?;
        let (lo, hi) = match self.d.vars[v as usize].udims[..] {
            [(l, r)] => (l.min(r), l.max(r)),
            // several unpacked dimensions: every word in storage order
            _ => (0, n as i64 - 1),
        };
        let a = start.unwrap_or(lo);
        let b = end.unwrap_or(hi);
        let addrs: Vec<i64> = if a <= b { (a..=b).collect() } else { (b..=a).rev().collect() };
        let mut s = String::new();
        for addr in addrs {
            if addr < lo || addr > hi || (addr - lo) as usize >= n {
                continue;
            }
            let x = self.get(v, (addr - lo) as usize);
            s.push_str(&fmt::format(if hex { 'h' } else { 'b' }, None, &x, w, false));
            s.push('\n');
        }
        std::fs::write(&fname, s).map_err(|e| e.to_string())
    }

    // ------------------------------------------------------------ VCD

}


/// a power of ten of a second as text: -9 -> "1ns", -8 -> "10ns"
/// a format string with a %v conversion
fn has_v_conv(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            i += 1;
            while i < b.len() && (b[i] == b'-' || b[i] == b'.' || b[i].is_ascii_digit()) {
                i += 1;
            }
            if i < b.len() && (b[i] == b'v' || b[i] == b'V') {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// closing descriptor `fd` closes (some channel of) descriptor `f`
fn fd_closes(f: u32, fd: u32) -> bool {
    if fd & 0x8000_0000 != 0 {
        f == fd
    } else {
        f & 0x8000_0000 == 0 && f & fd != 0
    }
}

fn eval_const(e: &Expr) -> V {
    match &e.k {
        EK::Const(v) => v.clone(),
        _ => V::zero(e.w.max(1)),
    }
}

/// text read into a variable: a string, or the bytes of `w` bits
fn text_val(string: bool, w: u32, b: &[u8]) -> V {
    if string {
        crate::strs::val(&b.iter().copied().filter(|c| *c != 0).collect::<Vec<u8>>())
    } else {
        crate::strs::bytes_bits(b, w)
    }
}

pub fn unit_str(e: i32) -> String {
    let base = e.div_euclid(3) * 3;
    let base = base.clamp(-15, 0);
    let mag = 10u64.pow((e - base).max(0) as u32);
    let u = match base {
        0 => "s",
        -3 => "ms",
        -6 => "us",
        -9 => "ns",
        -12 => "ps",
        _ => "fs",
    };
    format!("{}{}", mag, u)
}

fn vcd_id(mut k: usize) -> String {
    let mut s = String::new();
    loop {
        s.push((33 + (k % 94)) as u8 as char);
        k /= 94;
        if k == 0 {
            break;
        }
    }
    s
}

fn strip_comments(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'*' {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            i += 2;
        } else {
            out.push(b[i] as char);
            i += 1;
        }
    }
    out
}

#[inline]
pub(crate) fn is_posedge(o: (bool, bool), n: (bool, bool)) -> bool {
    // 0->1, 0->x/z, x/z->1
    let ov = if o.1 { 2 } else { o.0 as u8 };
    let nv = if n.1 { 2 } else { n.0 as u8 };
    (ov == 0 && nv != 0) || (ov == 2 && nv == 1)
}
#[inline]
pub(crate) fn is_negedge(o: (bool, bool), n: (bool, bool)) -> bool {
    let ov = if o.1 { 2 } else { o.0 as u8 };
    let nv = if n.1 { 2 } else { n.0 as u8 };
    (ov == 1 && nv != 1) || (ov == 2 && nv == 0)
}


impl Kernel {
    #[inline]
    fn put_raw(&mut self, v: VarId, off: usize, x: V) {
        let (v, off) = if self.ref_tgt.is_empty() { (v, off) } else { self.ref_alias(v, off) };
        let m = &self.meta[v as usize];
        if off >= m.elems {
            return;
        }
        let o = m.base + off * m.stride;
        let nw = m.nw;
        // bit 2 of jit_flags: written by 2-state compiled code (--two-state), which assumes a zero b plane
        let two = self.d.vars[v as usize].two_state || self.jit_flags[v as usize] & 4 != 0;
        let x = if two && x.has_xz() { x.two_state() } else { x };
        match x {
            V::N(a, b) if nw == 1 => {
                let (oa, ob) = (self.slab[o], self.slab[o + 1]);
                if oa == a && ob == b {
                    return;
                }
                self.slab[o] = a;
                self.slab[o + 1] = b;
                if oa ^ a == 1 << 63 && oa << 1 == 0 && ob == b && self.d.vars[v as usize].kind == VKind::Real {
                    return self.notify_zero_sign(v, off);
                }
                self.notify(v, off, ((oa & 1) != 0, (ob & 1) != 0), ((a & 1) != 0, (b & 1) != 0));
            }
            _ => {
                let mut changed = false;
                let (oa0, ob0) = (self.slab[o], self.slab[o + nw]);
                for k in 0..nw {
                    let (a, b) = (x.a_word(k), x.b_word(k));
                    if self.slab[o + k] != a || self.slab[o + nw + k] != b {
                        changed = true;
                        self.slab[o + k] = a;
                        self.slab[o + nw + k] = b;
                    }
                }
                if changed {
                    let (a0, b0) = (self.slab[o], self.slab[o + nw]);
                    self.notify(v, off, ((oa0 & 1) != 0, (ob0 & 1) != 0), ((a0 & 1) != 0, (b0 & 1) != 0));
                }
            }
        }
    }

    /// A real variable changed between 0.0 and -0.0: equal values, so no
    /// update event (event controls do not wake, as in iverilog and
    /// Verilator), but the continuous assignments reading it propagate the
    /// new sign; the assignment that wrote it is not run again, so feedback
    /// through a negation settles.
    #[cold]
    fn notify_zero_sign(&mut self, v: VarId, off: usize) {
        let vi = v as usize;
        for i in 0..self.static_waiters[vi].len() {
            let w = &self.static_waiters[vi][i];
            if (w.internal && self.skip_internal) || w.elem.map_or(false, |e| e as usize != off) {
                continue;
            }
            let p = w.proc;
            if Some(p) != self.cur_proc && self.d.procs.get(p as usize).map_or(false, |x| x.kind == PK::Assign) {
                self.schedule_proc(p);
            }
        }
    }

    /// the variable and element a write to `v` goes to (`v` may be a
    /// reference formal bound to an actual)
    fn ref_alias(&self, v: VarId, off: usize) -> (VarId, usize) {
        match self.ref_tgt.get(&v) {
            Some(&(a, o)) => (a, o + off),
            None => (v, off),
        }
    }

    fn meta_of(&self, v: VarId) -> [usize; 4] {
        let m = &self.meta[v as usize];
        [m.base, m.nw, m.stride, m.elems]
    }

    fn set_meta(&mut self, v: VarId, m: [usize; 4]) {
        self.meta[v as usize] = VarMeta { base: m[0], nw: m[1], stride: m[2], elems: m[3] };
    }

    /// the bindings of the reference formals of the calls of thread `tid`
    /// (applied while it runs)
    fn ref_apply(&mut self, tid: ThreadId) {
        let calls = &self.threads[tid as usize].calls;
        let mut todo: Vec<_> = self.threads[tid as usize].refs.iter().map(|(f, b)| (*f, Some(*b))).collect();
        for c in calls {
            for (f, b) in &c.refs {
                todo.push((*f, *b));
            }
        }
        for (f, b) in todo {
            match b {
                Some(s) => self.ref_restore(f, s),
                None => {
                    self.ref_set(f, None);
                }
            }
        }
    }

    /// every reference formal gets back its own storage
    fn ref_reset(&mut self) {
        let bound: Vec<VarId> = self.ref_tgt.keys().copied().collect();
        for f in bound {
            self.ref_set(f, None);
        }
    }

    /// a write to a variable with forced / procedurally assigned bits: the
    /// written value is kept as the underlying value, the forced bits win
    fn put_forced(&mut self, v: VarId, x: V) {
        if let Some(st) = self.force_state.get_mut(&v) {
            let w = self.d.vars[v as usize].w;
            if !val::ceq(w, &st.under, &x) && st.fbits.iter().any(|b| b.is_some()) {
                self.force_poked.push(v);
            }
            st.under = x;
        }
        self.force_update(v);
    }

    /// recompute and store the value of a forced variable
    fn force_update(&mut self, v: VarId) {
        let st = match self.force_state.get(&v) {
            Some(s) => s,
            None => return,
        };
        let w = self.d.vars[v as usize].w;
        let mut x = st.under.clone();
        let bits: Vec<(u32, Option<(u32, i64)>, Option<(u32, i64)>)> = (0..w).map(|b| (b, st.fbits[b as usize], st.abits[b as usize])).collect();
        for (b, f, a) in bits {
            if let Some((k, lo)) = f.or(a) {
                if k == VPI_FORCE {
                    let y = self.vpi_forced.get(&v).cloned().unwrap_or_else(|| V::zero(w));
                    let bit = val::get_bits(&y, w, b as i64, 1);
                    val::set_bits(&mut x, w, b as i64, 1, &bit);
                } else if let Some(fv) = self.d.forces[k as usize].val {
                    let y = self.get(fv, 0);
                    let fw = self.d.vars[fv as usize].w;
                    let bit = val::get_bits(&y, fw, b as i64 - lo, 1);
                    val::set_bits(&mut x, w, b as i64, 1, &bit);
                }
            }
        }
        self.put_raw(v, 0, x);
    }

    /// execute force / release / assign / deassign statement k
    fn force_exec(&mut self, k: usize) -> Result<(), String> {
        let fs = self.d.forces[k].clone();
        let mut ts = Vec::new();
        let mut ev = Ev::new(self);
        ev.resolve(&fs.target, &mut ts)?;
        let t = match ts.pop() {
            Some(t) if t.valid => t,
            _ => return Ok(()),
        };
        let v = t.var;
        if self.d.vars[v as usize].is_array() {
            self.force_elem_exec(k, fs.kind == ForceKind::Release, &t);
            return Ok(());
        }
        let w = self.d.vars[v as usize].w;
        if !self.force_state.contains_key(&v) {
            let under = self.get(v, 0);
            self.force_state.insert(v, ForceState { fbits: vec![None; w as usize], abits: vec![None; w as usize], under });
            self.forced[v as usize] = true;
        }
        let reverts = self.release_reverts(v);
        let cur = self.get(v, 0);
        let st = self.force_state.get_mut(&v).unwrap();
        let (lo, hi) = (t.lo.max(0) as usize, ((t.lo + t.n as i64) as usize).min(w as usize));
        for b in lo..hi {
            match fs.kind {
                ForceKind::Force => st.fbits[b] = Some((k as u32, t.lo)),
                ForceKind::Assign => st.abits[b] = Some((k as u32, t.lo)),
                ForceKind::Release => {
                    if st.fbits[b].take().is_some() && !reverts && st.abits[b].is_none() {
                        // a released variable keeps its value until the next assignment
                        val::set_bits(&mut st.under, w, b as i64, 1, &val::get_bits(&cur, w, b as i64, 1));
                    }
                }
                ForceKind::Deassign => {
                    if st.abits[b].take().is_some() && st.fbits[b].is_none() {
                        val::set_bits(&mut st.under, w, b as i64, 1, &val::get_bits(&cur, w, b as i64, 1));
                    }
                }
            }
        }
        if matches!(fs.kind, ForceKind::Force | ForceKind::Release) {
            self.force_poked.push(v);
            if self.vpi_on {
                self.vpi_forces.push((v, fs.kind == ForceKind::Release));
                self.vpi_changes.push((VarId::MAX, 0));
            }
        }
        self.force_update(v);
        Ok(())
    }

    /// the value of force k changed: update its target if it is still in effect
    fn force_apply(&mut self, k: usize) {
        let target = &self.d.forces[k].target;
        let mut root = target;
        while let LV::Slice { base, .. } = root {
            root = base;
        }
        if let LV::Var(v) = root {
            let v = *v;
            let active = match self.force_state.get(&v) {
                Some(st) => st.fbits.iter().chain(st.abits.iter()).any(|x| matches!(x, Some((j, _)) if *j as usize == k)),
                None => false,
            };
            if active {
                self.force_update(v);
            }
        } else if let LV::Elem(..) = root {
            self.force_elem_apply(k);
        }
    }
}

/// force "statement" index of a force made through VPI (vpi_put_value with vpiForceFlag)
const VPI_FORCE: u32 = u32::MAX;

impl Kernel {
    /// VPI force (or release when `release`) of bits [lo, lo+n) of variable v
    pub fn vpi_force(&mut self, v: VarId, lo: i64, n: u32, x: &V, release: bool) {
        let w = self.d.vars[v as usize].w;
        if !self.force_state.contains_key(&v) {
            if release {
                return;
            }
            let under = self.get(v, 0);
            self.force_state.insert(v, ForceState { fbits: vec![None; w as usize], abits: vec![None; w as usize], under });
            self.forced[v as usize] = true;
        }
        let reverts = self.release_reverts(v);
        let cur = self.get(v, 0);
        if !release {
            let fv = self.vpi_forced.entry(v).or_insert_with(|| V::zero(w));
            val::set_bits(fv, w, lo, n, x);
        }
        let st = self.force_state.get_mut(&v).unwrap();
        let (a, b) = (lo.max(0) as usize, ((lo + n as i64).max(0) as usize).min(w as usize));
        for i in a..b {
            if release {
                if matches!(st.fbits[i], Some((VPI_FORCE, _))) {
                    st.fbits[i] = None;
                    if !reverts && st.abits[i].is_none() {
                        val::set_bits(&mut st.under, w, i as i64, 1, &val::get_bits(&cur, w, i as i64, 1));
                    }
                }
            } else {
                st.fbits[i] = Some((VPI_FORCE, 0));
            }
        }
        self.force_poked.push(v);
        self.force_update(v);
        self.vpi_forces.push((v, release));
        self.vpi_changes.push((VarId::MAX, 0));
        if !release && self.jit_on {
            self.jit_force_hit(v);
        }
    }

    /// a write to an element of an array with forced bits: the written
    /// value is kept as the underlying value, the forced bits win
    fn put_elem_forced(&mut self, v: VarId, off: usize, x: V) {
        let w = self.d.vars[v as usize].w;
        let Some(ef) = self.elem_force.get_mut(&(v, off)) else { return };
        ef.under = x.clone();
        let mut y = x;
        for i in 0..w as usize {
            if ef.fbits[i] {
                val::set_bits(&mut y, w, i as i64, 1, &val::get_bits(&ef.fval, w, i as i64, 1));
            }
        }
        self.put_raw(v, off, y);
    }

    /// force / release bits `lo..lo+n` of element `off` of the array `v` through VPI
    pub fn vpi_force_elem(&mut self, v: VarId, off: usize, lo: i64, n: u32, x: &V, release: bool) {
        let w = self.d.vars[v as usize].w;
        let key = (v, off);
        if !self.elem_force.contains_key(&key) {
            if release {
                return;
            }
            let under = self.get(v, off);
            self.elem_force.insert(key, ElemForce { fbits: vec![false; w as usize], fval: V::zero(w), under, owner: vec![None; w as usize] });
        }
        let reverts = self.release_reverts(v);
        let cur = self.get(v, off);
        let ef = self.elem_force.get_mut(&key).unwrap();
        let (a, b) = (lo.max(0) as usize, ((lo + n as i64).max(0) as usize).min(w as usize));
        let mut y = cur;
        if release {
            for i in a..b {
                // (as for a variable: only what VPI forced, see vpi_force)
                if ef.fbits[i] && matches!(ef.owner[i], Some((VPI_FORCE, _)) | None) {
                    ef.fbits[i] = false;
                    ef.owner[i] = None;
                    if reverts {
                        val::set_bits(&mut y, w, i as i64, 1, &val::get_bits(&ef.under, w, i as i64, 1));
                    }
                }
            }
            if !ef.fbits.iter().any(|f| *f) {
                self.elem_force.remove(&key);
            }
        } else {
            val::set_bits(&mut ef.fval, w, lo, n, x);
            for i in a..b {
                ef.fbits[i] = true;
                ef.owner[i] = Some((VPI_FORCE, 0));
            }
            val::set_bits(&mut y, w, lo, n, x);
        }
        self.put_raw(v, off, y);
        self.vpi_forces.push((v, release));
        self.vpi_changes.push((VarId::MAX, 0));
        if !release && self.jit_on {
            self.jit_force_hit(v);
        }
    }

    /// whether released bits of `v` go back to the value of its driver at
    /// once (a net, or a variable written by a continuous assignment) rather
    /// than keeping their value until the next assignment (IEEE 1800-2017 10.6.2)
    fn release_reverts(&mut self, v: VarId) -> bool {
        if self.d.vars[v as usize].is_net {
            return true;
        }
        if self.cont_driven.is_none() {
            let mut cd = vec![false; self.d.vars.len()];
            for p in &self.d.procs {
                if p.kind == PK::Assign {
                    let mut wr = Vec::new();
                    stmt_writes(&p.body, &mut wr, &self.d);
                    for w in wr {
                        cd[w.var as usize] = true;
                    }
                }
            }
            self.cont_driven = Some(cd);
        }
        self.cont_driven.as_ref().unwrap()[v as usize]
    }

    /// `v` was forced through VPI: compiled code writes variables directly,
    /// so the code that writes it goes back to the interpreter, which honours
    /// forces (JitHook::deopt). While compiled code runs (the kernel does not
    /// hold the JIT then) it may still write `v`: jit_force_fix undoes that
    /// when it returns.
    fn jit_force_hit(&mut self, v: VarId) {
        self.jit_deopt.push(v);
        match self.jit.take() {
            Some(mut j) => {
                j.deopt(self);
                self.jit = Some(j);
            }
            None => self.jit_snapshot_forced(&[v]),
        }
    }

    /// remember the values of the variables of `vars` that have forced bits,
    /// before compiled code that may write them runs (see jit_force_fix)
    pub fn jit_snapshot_forced(&mut self, vars: &[VarId]) {
        if !self.elem_force.is_empty() {
            let keys: Vec<(VarId, usize)> = self.elem_force.keys().filter(|k| vars.contains(&k.0)).copied().collect();
            for (v, off) in keys {
                if !self.jit_fix_el.iter().any(|f| f.0 == v && f.1 == off) {
                    let x = self.get(v, off);
                    self.jit_fix_el.push((v, off, x));
                }
            }
        }
        for &v in vars {
            if self.forced[v as usize] && !self.jit_fix.iter().any(|f| f.0 == v) {
                let x = self.get(v, 0);
                self.jit_fix.push((v, x));
            }
        }
    }

    /// compiled code has returned (see jit_snapshot_forced): what it wrote
    /// into a forced variable becomes the underlying value, as for a write
    /// by the interpreter (put_forced), and the forced bits are restored;
    /// changes (of bits not forced) are reported now
    pub fn jit_force_fix(&mut self) {
        for (v, off, before) in std::mem::take(&mut self.jit_fix_el) {
            let wrote = self.get(v, off);
            let m = &self.meta[v as usize];
            let o = m.base + off * m.stride;
            for k in 0..m.nw {
                self.slab[o + k] = before.a_word(k);
                self.slab[o + m.nw + k] = before.b_word(k);
            }
            self.put_elem_forced(v, off, wrote);
        }
        for (v, before) in std::mem::take(&mut self.jit_fix) {
            let wrote = self.get(v, 0);
            let m = &self.meta[v as usize];
            let o = m.base;
            for k in 0..m.nw {
                self.slab[o + k] = before.a_word(k);
                self.slab[o + m.nw + k] = before.b_word(k);
            }
            self.put_forced(v, wrote);
        }
    }
}

/// an element of an unpacked array with bits forced through VPI
struct ElemForce {
    /// per bit: forced
    fbits: Vec<bool>,
    /// per forced bit: the force statement that forced it and the lsb of
    /// its target (VPI_FORCE: forced through VPI, the value is in fval)
    owner: Vec<Option<(u32, i64)>>,
    /// the forced values (of the forced bits)
    fval: V,
    /// the value written by ordinary assignments / drivers
    under: V,
}

struct ForceState {
    /// per bit: the force in effect (statement, lsb offset of its target)
    fbits: Vec<Option<(u32, i64)>>,
    /// per bit: the procedural continuous assignment in effect
    abits: Vec<Option<(u32, i64)>>,
    /// the value written by ordinary assignments / drivers
    under: V,
}

impl Env for Kernel {
    #[inline]
    fn stmt_hook_on(&self) -> bool {
        self.vpi_stmt
    }
    fn stmt_hook(&mut self, s: &Stmt) {
        crate::vpi::exec_stmt(self, s);
    }
    fn ref_set(&mut self, f: VarId, t: Option<(&Target, bool)>) -> Option<eval::RefState> {
        let prev = (self.meta_of(f), self.ref_tgt.get(&f).copied());
        let orig = *self.ref_orig.entry(f).or_insert(prev.0);
        match t {
            None => {
                self.set_meta(f, orig);
                self.ref_tgt.remove(&f);
            }
            Some((t, whole)) => {
                if !t.valid || !t.full || t.lo != 0 || t.cel.is_some() {
                    return None;
                }
                let (fv, av) = (&self.d.vars[f as usize], &self.d.vars[t.var as usize]);
                if fv.w != av.w || fv.kind != av.kind || self.forced[t.var as usize] {
                    return None;
                }
                if let Some(&(a, _)) = self.ref_tgt.get(&t.var) {
                    // the actual is itself a bound reference formal
                    if self.forced[a as usize] {
                        return None;
                    }
                }
                let am = self.meta_of(t.var);
                let new = if whole {
                    if fv.elems() != av.elems() || t.off != 0 {
                        return None;
                    }
                    am
                } else {
                    // an element, or the first of the elements of a
                    // sub-array or slice that an array formal aliases (see
                    // elab_ref.rs)
                    let n = fv.elems();
                    if t.off + n > am[3] {
                        return None;
                    }
                    [am[0] + t.off * am[2], am[1], am[2], n]
                };
                if new[1] != orig[1] {
                    return None;
                }
                let off = if whole { 0 } else { t.off };
                let tgt = match self.ref_tgt.get(&t.var) {
                    Some(&(a, o)) => (a, o + off),
                    None => (t.var, off),
                };
                self.set_meta(f, new);
                self.ref_tgt.insert(f, tgt);
            }
        }
        Some(prev)
    }
    fn ref_state(&self, f: VarId) -> Option<eval::RefState> {
        Some((self.meta_of(f), self.ref_tgt.get(&f).copied()))
    }
    fn ref_restore(&mut self, f: VarId, s: eval::RefState) {
        self.set_meta(f, s.0);
        match s.1 {
            Some(t) => self.ref_tgt.insert(f, t),
            None => self.ref_tgt.remove(&f),
        };
    }
    fn nba_ev(&mut self, targets: Vec<(Target, V)>, terms: &[EvTerm], count: u64) -> Result<(), String> {
        self.nba_ev_start(targets, terms, count, 0)
    }
    fn nba_ev_skew(&mut self, targets: Vec<(Target, V)>, terms: &[EvTerm], count: u64, skew: u64) -> Result<(), String> {
        self.nba_ev_start(targets, terms, count, skew)
    }
    fn nba_ev_then(&mut self, targets: Vec<(Target, V)>, terms: &[EvTerm], count: u64, then: &[EvTerm], cond: &Expr, skew: u64) -> Result<(), String> {
        self.nba_ev_then_start(targets, terms, count, then, cond, skew)
    }
    fn var(&self, v: VarId) -> &Var {
        &self.d.vars[v as usize]
    }
    fn str_var(&self, v: VarId) -> Option<VarId> {
        self.d.str_of.get(&v).copied()
    }
    fn func(&self, f: FuncId) -> &Func {
        &self.d.funcs[f as usize]
    }
    #[inline]
    fn get(&mut self, v: VarId, off: usize) -> V {
        let m = &self.meta[v as usize];
        let o = m.base + off * m.stride;
        let w = self.d.vars[v as usize].w;
        if m.nw == 1 {
            V::N(self.slab[o], self.slab[o + 1])
        } else {
            V::from_words(w, &self.slab[o..o + m.nw], &self.slab[o + m.nw..o + 2 * m.nw])
        }
    }
    #[inline]
    fn put(&mut self, v: VarId, off: usize, x: V) {
        let (v, off) = if self.ref_tgt.is_empty() { (v, off) } else { self.ref_alias(v, off) };
        if self.forced[v as usize] {
            return self.put_forced(v, x);
        }
        if !self.elem_force.is_empty() && self.elem_force.contains_key(&(v, off)) {
            return self.put_elem_forced(v, off, x);
        }
        self.put_raw(v, off, x)
    }
    fn put_bits(&mut self, v: VarId, off: usize, lo: i64, n: u32, x: &V) {
        let w = self.d.vars[v as usize].w;
        let mut cur = if self.forced[v as usize] {
            self.force_state[&v].under.clone()
        } else if let Some(ef) = self.elem_force.get(&(v, off)) {
            ef.under.clone()
        } else {
            self.get(v, off)
        };
        val::set_bits(&mut cur, w, lo, n, x);
        self.put(v, off, cur);
    }
    fn time(&self) -> u64 {
        self.time
    }

    fn seed(&mut self, k: usize) -> Option<&mut i32> {
        if k == 0 {
            Some(&mut self.seed_random)
        } else {
            Some(&mut self.cur_rs().ur)
        }
    }
    fn random(&mut self) -> u32 {
        self.cur_rs().next()
    }
    fn systask(&mut self, name: &str, args: &[SysArg], scope: &str, loc: Loc) -> Result<Flow, String> {
        self.sys(name, args, scope, loc)
    }
    fn sysfunc(&mut self, name: &str, args: &[Expr], w: u32) -> Result<V, String> {
        match name {
            "$__case" | "$__casez" | "$__casex" | "$__caseinside" => {
                let kind = match name {
                    "$__case" => CaseKind::Case,
                    "$__casez" => CaseKind::Casez,
                    "$__casex" => CaseKind::Casex,
                    _ => CaseKind::Inside,
                };
                let sel = &args[0];
                let mut ev = Ev::new(self);
                let x = ev.eval(sel)?;
                for l in &args[1..] {
                    let item = match &l.k {
                        EK::Sys(n, ab) if n == "$__range" => InsideItem::Range(ab[0].clone(), ab[1].clone()),
                        _ => InsideItem::Val(l.clone()),
                    };
                    if ev.case_match(kind, sel, &x, &item)? {
                        return Ok(V::bool1(true));
                    }
                }
                Ok(V::bool1(false))
            }
            n if n.starts_with("$__fill") => Ok(match n.as_bytes()[7] {
                b'0' => V::zero(w),
                b'1' => V::ones(w),
                b'x' => V::xall(w),
                _ => V::zall(w),
            }),
            "$test$plusargs" => {
                let mut ev = Ev::new(self);
                let a = ev.eval(&args[0])?;
                let s = val::to_str(args[0].w, &a);
                Ok(V::from_u64(w, self.plusargs.iter().any(|p| p.starts_with(&s)) as u64))
            }
            "$value$plusargs" => {
                let mut ev = Ev::new(self);
                let a = ev.eval(&args[0])?;
                let fmt_s = val::to_str(args[0].w, &a);
                let (prefix, conv) = match fmt_s.find('%') {
                    // a field width (`%0b`, `%8h`) does not change the conversion
                    Some(p) => (fmt_s[..p].to_string(), fmt_s[p + 1..].chars().find(|c| !c.is_ascii_digit()).unwrap_or('d').to_ascii_lowercase()),
                    None => (fmt_s.clone(), 'd'),
                };
                let found = self.plusargs.iter().find(|p| p.starts_with(&prefix)).cloned();
                match found {
                    Some(p) => {
                        let rest = &p[prefix.len()..];
                        if let Some(target) = args.get(1) {
                            let lv = expr_as_lv(target).ok_or("bad $value$plusargs target")?;
                            let tv = &self.d.vars[lv_var(&lv) as usize];
                            let (tw, tstr) = (tv.w, tv.kind == VKind::Str);
                            let x = match conv {
                                'd' | 'h' | 'x' | 'o' | 'b' => {
                                    let conv = if conv == 'x' { 'h' } else { conv };
                                    if !rest.is_empty() && rest.bytes().all(|c| c == b'_') {
                                        // only separators: no digit to convert (as iverilog: x)
                                        V::xall(tw)
                                    } else {
                                        let mut pos = 0;
                                        let (items, _) = crate::scan::scan(rest.as_bytes(), &mut pos, &format!("%{}", conv));
                                        match items.into_iter().next() {
                                            Some(crate::scan::Item::Num(v, nw, neg)) => val::ext(&v, nw, tw, neg),
                                            _ => V::zero(tw),
                                        }
                                    }
                                }
                                's' => text_val(tstr, tw, rest.as_bytes()),
                                _ => V::zero(tw),
                            };
                            let mut ev = Ev::new(self);
                            ev.assign_val(&lv, x, tw)?;
                        }
                        Ok(V::from_u64(w, 1))
                    }
                    None => Ok(V::zero(w)),
                }
            }
            "$fopen" => {
                let mut ev = Ev::new(self);
                let a = ev.eval(&args[0])?;
                let fname = val::to_str(args[0].w, &a);
                let mode = match args.get(1) {
                    Some(m) => {
                        let mv = ev.eval(m)?;
                        Some(val::to_str(m.w, &mv))
                    }
                    None => None,
                };
                match mode.as_deref() {
                    Some(m) if m.starts_with('r') => match std::fs::read(&fname) {
                        Ok(bytes) => {
                            let fd = 0x8000_0000 | self.next_fd;
                            self.next_fd += 1;
                            self.read_files.insert(fd, (bytes, 0));
                            Ok(V::from_u64(w, fd as u64))
                        }
                        Err(_) => Ok(V::zero(w)),
                    },
                    Some(m) => {
                        let f = if m.starts_with('a') {
                            std::fs::OpenOptions::new().append(true).create(true).open(&fname)
                        } else {
                            std::fs::File::create(&fname)
                        };
                        match f {
                            Ok(f) => {
                                let fd = 0x8000_0000 | self.next_fd;
                                self.next_fd += 1;
                                self.files.insert(fd, std::io::BufWriter::new(f));
                                Ok(V::from_u64(w, fd as u64))
                            }
                            Err(_) => Ok(V::zero(w)),
                        }
                    }
                    // multichannel descriptor
                    None => Ok(V::from_u64(w, self.mcd_open(&fname) as u64)),
                }
            }
            "$feof" => {
                let mut ev = Ev::new(self);
                let fd = ev.eval(&args[0])?.lo() as u32;
                Ok(V::from_u64(w, match self.read_files.get(&fd) {
                    Some((b, p)) => (*p >= b.len()) as u64,
                    None => 1,
                }))
            }
            "$fgetc" => {
                let mut ev = Ev::new(self);
                let fd = ev.eval(&args[0])?.lo() as u32;
                Ok(match self.read_files.get_mut(&fd) {
                    Some((b, p)) if *p < b.len() => {
                        *p += 1;
                        V::from_u64(w, b[*p - 1] as u64)
                    }
                    _ => V::from_i64(w, -1),
                })
            }
            "$fscanf" | "$sscanf" => {
                let mut ev = Ev::new(self);
                let src = ev.eval(&args[0])?;
                let fv = ev.eval(&args[1])?;
                let fmt_s = val::to_str(args[1].w, &fv);
                let (items, n) = if name == "$sscanf" {
                    let s = val::to_str(args[0].w, &src);
                    let mut p = 0;
                    crate::scan::scan(s.as_bytes(), &mut p, &fmt_s)
                } else {
                    let fd = src.lo() as u32;
                    match self.read_files.get_mut(&fd) {
                        Some((b, p)) => crate::scan::scan(b, p, &fmt_s),
                        None => (Vec::new(), -1),
                    }
                };
                for (it, target) in items.into_iter().zip(args[2..].iter()) {
                    let lv = match expr_as_lv(target) {
                        Some(l) => l,
                        None => continue,
                    };
                    let var = &self.d.vars[lv_var(&lv) as usize];
                    let (tw, real, tstr) = (var.w, var.kind == VKind::Real, var.kind == VKind::Str);
                    let x = match it {
                        crate::scan::Item::Num(v, w, neg) => {
                            if real {
                                V::N(val::to_f64(w, true, &v).to_bits(), 0)
                            } else {
                                val::ext(&v, w, tw, neg)
                            }
                        }
                        crate::scan::Item::Str(s) => text_val(tstr, tw, s.as_bytes()),
                        crate::scan::Item::Real(f) => {
                            if real {
                                V::N(f.to_bits(), 0)
                            } else {
                                val::from_f64(tw, f)
                            }
                        }
                    };
                    let mut ev = Ev::new(self);
                    ev.assign_val(&lv, x, tw)?;
                }
                Ok(V::from_i64(w, n as i64))
            }
            "$ferror" => {
                // no I/O error is recorded: code 0 and an empty message
                if let Some(lv) = args.get(1).and_then(expr_as_lv) {
                    let tw = self.d.vars[lv_var(&lv) as usize].w;
                    let mut ev = Ev::new(self);
                    ev.assign_val(&lv, V::zero(tw), tw)?;
                }
                Ok(V::zero(w))
            }
            "$fgets" => {
                let lv = expr_as_lv(&args[0]).ok_or("bad $fgets target")?;
                let mut ev = Ev::new(self);
                let fd = ev.eval(&args[1])?.lo() as u32;
                let tv = &self.d.vars[lv_var(&lv) as usize];
                let (tw, tstr) = (tv.w, tv.kind == VKind::Str);
                let line = match self.read_files.get_mut(&fd) {
                    Some((b, p)) if *p < b.len() => {
                        // a string holds a whole line
                        let max = if tstr { usize::MAX } else { (tw / 8).max(1) as usize };
                        let start = *p;
                        while *p < b.len() && *p - start < max {
                            *p += 1;
                            if b[*p - 1] == b'\n' {
                                break;
                            }
                        }
                        b[start..*p].to_vec()
                    }
                    _ => return Ok(V::zero(w)),
                };
                let mut ev = Ev::new(self);
                ev.assign_val(&lv, text_val(tstr, tw, &line), tw)?;
                Ok(V::from_u64(w, line.len() as u64))
            }
            "$fread" => {
                // binary read into a variable (MSB first) or each element of a memory
                let mut ev = Ev::new(self);
                let fd = ev.eval(&args[1])?.lo() as u32;
                let v = match &args[0].k {
                    EK::Var(v) | EK::Elem(v, _) => *v,
                    _ => return Err("bad $fread target".into()),
                };
                let var = self.d.vars[v as usize].clone();
                let nbytes = ((var.w + 7) / 8) as usize;
                let (first, count) = if var.is_array() && matches!(args[0].k, EK::Var(_)) {
                    let lo = var.udims[0].0.min(var.udims[0].1);
                    let mut ev = Ev::new(self);
                    let start = match args.get(2) {
                        Some(e) => eval::to_i64(&ev.eval(e)?, e.w, e.s).unwrap_or(lo) - lo,
                        None => 0,
                    };
                    let n = match args.get(3) {
                        Some(e) => eval::to_i64(&ev.eval(e)?, e.w, e.s).unwrap_or(0),
                        None => var.elems() as i64 - start,
                    };
                    (start.max(0) as usize, n.max(0) as usize)
                } else {
                    (0, 1)
                };
                let mut total = 0usize;
                for k in 0..count {
                    let bytes = match self.read_files.get_mut(&fd) {
                        Some((b, p)) if *p < b.len() => {
                            let e = (*p + nbytes).min(b.len());
                            let x = b[*p..e].to_vec();
                            *p = e;
                            x
                        }
                        _ => break,
                    };
                    total += bytes.len();
                    let mut x = V::zero(var.w);
                    for (j, byte) in bytes.iter().enumerate() {
                        let lo = var.w as i64 - 8 * (j as i64 + 1);
                        val::set_bits(&mut x, var.w, lo, 8, &V::from_u64(8, *byte as u64));
                    }
                    if var.is_array() && matches!(args[0].k, EK::Var(_)) {
                        self.put(v, first + k, x);
                    } else if let Some(lv) = expr_as_lv(&args[0]) {
                        let mut ev = Ev::new(self);
                        ev.assign_val(&lv, x, var.w)?;
                    }
                }
                Ok(V::from_u64(w, total as u64))
            }
            "$ftell" => {
                let mut ev = Ev::new(self);
                let fd = ev.eval(&args[0])?.lo() as u32;
                use std::io::Seek;
                Ok(match self.read_files.get(&fd) {
                    Some((_, p)) => V::from_u64(w, *p as u64),
                    None => match self.files.get_mut(&fd).map(|f| f.stream_position()) {
                        // a file open for writing
                        Some(Ok(p)) if fd & 0x8000_0000 != 0 => V::from_u64(w, p),
                        _ => V::from_i64(w, -1),
                    },
                })
            }
            "$fseek" | "$rewind" => {
                let mut ev = Ev::new(self);
                let fd = ev.eval(&args[0])?.lo() as u32;
                let off = match args.get(1) {
                    Some(e) => eval::to_i64(&ev.eval(e)?, e.w, e.s).unwrap_or(0),
                    None => 0,
                };
                let whence = match args.get(2) {
                    Some(e) => eval::to_i64(&ev.eval(e)?, e.w, e.s).unwrap_or(0),
                    None => 0,
                };
                Ok(match self.read_files.get_mut(&fd) {
                    Some((b, p)) => {
                        let base = match whence {
                            1 => *p as i64,
                            2 => b.len() as i64,
                            _ => 0,
                        };
                        *p = (base + off).clamp(0, b.len() as i64) as usize;
                        V::zero(w)
                    }
                    None => {
                        use std::io::{Seek, SeekFrom};
                        let to = match whence {
                            1 => SeekFrom::Current(off),
                            2 => SeekFrom::End(off),
                            _ => SeekFrom::Start(off.max(0) as u64),
                        };
                        match self.files.get_mut(&fd).map(|f| f.seek(to)) {
                            Some(Ok(_)) if fd & 0x8000_0000 != 0 => V::zero(w),
                            _ => V::from_i64(w, -1),
                        }
                    }
                })
            }
            "$countdrivers" => {
                // the drivers of a net bit: 1 if it has more than one; the
                // optional outputs get whether the bit is forced and the
                // numbers of drivers driving 0, 1 or x, 0, 1 and x
                let (v, bit) = match &args[0].k {
                    EK::Var(v) => (*v, 0i64),
                    EK::Slice { base, idx, mul, c } => {
                        let v = match base.k {
                            EK::Var(v) => v,
                            _ => return Err("bad $countdrivers net".into()),
                        };
                        let k = match idx {
                            Some(i) => {
                                let mut ev = Ev::new(self);
                                let x = ev.eval(i)?;
                                match eval::to_i64(&x, i.w, i.s) {
                                    Some(k) => k,
                                    None => return Ok(V::xall(w)),
                                }
                            }
                            None => 0,
                        };
                        (v, mul * k + c)
                    }
                    _ => return Err("bad $countdrivers net".into()),
                };
                let nw = self.d.vars[v as usize].w as i64;
                if bit < 0 || bit >= nw {
                    return Ok(V::xall(w));
                }
                let forced = self.force_state.get(&v).map_or(false, |st| st.fbits[bit as usize].is_some()) || self.vpi_forced.contains_key(&v);
                let mut n = [0i64; 3];
                let mut count = |b: (bool, bool)| match b {
                    (false, false) => n[0] += 1,
                    (true, false) => n[1] += 1,
                    (true, true) => n[2] += 1,
                    _ => {}
                };
                if let Some(ni) = self.d.switches.nets.iter().position(|x| x.var == v) {
                    // a switch network: the drivers of every bit joined to this one
                    let sw = &self.d.switches;
                    let mut seen = vec![(ni as u32, bit as u32)];
                    let mut k = 0;
                    while k < seen.len() {
                        let (a, ab) = seen[k];
                        k += 1;
                        for s in &sw.sws {
                            if !matches!(s.kind, crate::switch::SwKind::Tran | crate::switch::SwKind::RTran) {
                                continue;
                            }
                            for (p, q) in [(s.a, s.b), (s.b, s.a)] {
                                if p.0 == a && ab >= p.1 && ab < p.1 + s.n {
                                    let t = (q.0, q.1 + ab - p.1);
                                    if !seen.contains(&t) {
                                        seen.push(t);
                                    }
                                }
                            }
                        }
                    }
                    let d = self.d.clone();
                    for (a, ab) in seen {
                        let net = &d.switches.nets[a as usize];
                        for (dv, _, _) in &net.drivers {
                            count(self.get(*dv, 0).bit(ab));
                        }
                        for (gv, pos) in &net.gates {
                            if *pos == ab {
                                let x = self.get(*gv, 0).lo() as u8;
                                count(crate::switch::level(crate::switch::dec(x)));
                            }
                        }
                    }
                } else if let Some(srcs) = self.d.drv_src.get(&v) {
                    for (dv, pos) in srcs.clone() {
                        if pos < 0 {
                            count(self.get(dv, 0).bit(bit as u32));
                        } else if pos == bit {
                            let x = self.get(dv, 0).lo() as u8;
                            count(crate::switch::level(crate::switch::dec(x)));
                        }
                    }
                } else if self.d.single_drv.contains(&v) {
                    let x = match self.force_state.get(&v) {
                        Some(st) => st.under.clone(),
                        None => self.get(v, 0),
                    };
                    count(x.bit(bit as u32));
                }
                let total = n[0] + n[1] + n[2];
                let outs = [forced as i64, total, n[0], n[1], n[2]];
                for (a, x) in args[1..].iter().zip(outs) {
                    if let Some(lv) = expr_as_lv(a) {
                        let tw = self.d.vars[lv_var(&lv) as usize].w;
                        let mut ev = Ev::new(self);
                        ev.assign_val(&lv, V::from_i64(tw, x), tw)?;
                    }
                }
                Ok(V::from_u64(w, (total > 1) as u64))
            }
            "$fputc" => {
                // $fputc(c, fd) (an extension, as in iverilog): writes the
                // character c to file descriptor fd; 0, or -1 (EOF) if fd is
                // not open for writing
                let mut ev = Ev::new(self);
                let c = ev.eval(&args[0])?.lo() as u8;
                let fd = ev.eval(&args[1])?.lo() as u32;
                let ok = match fd {
                    0x8000_0001 => self.out.write_all(&[c]).is_ok(),
                    0x8000_0002 => {
                        let _ = self.out.flush();
                        std::io::stderr().write_all(&[c]).is_ok()
                    }
                    _ if fd & 0x8000_0000 != 0 => self.files.get_mut(&fd).map_or(false, |f| f.write_all(&[c]).is_ok()),
                    _ => false,
                };
                Ok(V::from_i64(w, if ok { 0 } else { -1 }))
            }
            "$ungetc" => {
                let mut ev = Ev::new(self);
                let c = ev.eval(&args[0])?.lo();
                let fd = ev.eval(&args[1])?.lo() as u32;
                Ok(match self.read_files.get_mut(&fd) {
                    Some((b, p)) if *p > 0 => {
                        *p -= 1;
                        b[*p] = c as u8;
                        V::zero(w)
                    }
                    Some((b, _)) => {
                        // pushed back before the first character read
                        b.insert(0, c as u8);
                        V::zero(w)
                    }
                    None => V::from_i64(w, -1),
                })
            }
            "$system" => {
                let cmd = match args.first() {
                    Some(a) => {
                        let mut ev = Ev::new(self);
                        let x = ev.eval(a)?;
                        val::to_str(a.w, &x)
                    }
                    None => String::new(),
                };
                let _ = self.out.flush();
                let st = std::process::Command::new("sh").arg("-c").arg(&cmd).status();
                Ok(V::from_i64(w, st.ok().and_then(|s| s.code()).map(|c| (c as i64) << 8).unwrap_or(-1)))
            }
            n if n.starts_with("$__str_") => Ev::new(self).string_method(&n[7..], args, w),
            "$__2state" => {
                let mut ev = Ev::new(self);
                Ok(ev.eval(&args[0])?.two_state())
            }
            n if n.starts_with("$__sva_") => crate::sva::sysfunc(self, n, args, w),
            n if n.starts_with("$__cg_") => crate::cover::sysfunc(self, n, args, w),
            n if n.starts_with("$__sw_") => crate::switch::sysfunc(self, n, args, w),
            "$__h_proc_self" => {
                self.procs_used = true;
                let tid = self.cur_thread.unwrap_or(0);
                let serial = self.thread_serial.get(tid as usize).copied().unwrap_or(0);
                // one handle per process: process::self() == process::self()
                if let Some(&h) = self.proc_handles.get(&serial) {
                    if matches!(self.heap.get(h), Some(crate::heap::Obj::Process(t, s)) if *t == tid && *s == serial) {
                        return Ok(V::from_u64(64, h));
                    }
                }
                let h = self.heap.alloc(crate::heap::Obj::Process(tid, serial));
                self.proc_handles.insert(serial, h);
                Ok(V::from_u64(64, h))
            }
            "$__h_proc_suspend" | "$__h_proc_resume" => {
                let mut ev = Ev::new(self);
                let h = ev.eval(&args[0])?.lo();
                let Some(crate::heap::Obj::Process(tid, serial)) = self.heap.get(h) else {
                    return Err("null process handle".into());
                };
                let (tid, serial) = (*tid, *serial);
                if self.thread_serial.get(tid as usize) != Some(&serial) || !self.threads[tid as usize].alive {
                    // a finished or killed process: no effect
                    return Ok(V::zero(w));
                }
                let me = self.running && self.cur_thread == Some(tid);
                if name == "$__h_proc_suspend" {
                    self.threads[tid as usize].susp = true;
                    self.proc_ended();
                    return Ok(V::bool1(me));
                }
                if self.threads[tid as usize].susp {
                    let t = &mut self.threads[tid as usize];
                    t.susp = false;
                    let held = std::mem::take(&mut t.held);
                    if t.wait_cond.is_some() {
                        // the wait condition may have become true meanwhile
                        if !self.to_check.contains(&tid) {
                            self.to_check.push(tid);
                        }
                    } else if held {
                        // the delay expired (or the join completed) meanwhile
                        self.ready(tid);
                    }
                    // status() changed: wake processes waiting on it
                    self.proc_ended();
                }
                Ok(V::zero(w))
            }
            "$__h_proc_status" | "$__h_proc_done" | "$__h_proc_kill" => {
                let mut ev = Ev::new(self);
                let h = ev.eval(&args[0])?.lo();
                if self.heap.get(h).is_none() {
                    return Err("null process handle".into());
                }
                let st = self.proc_status(h);
                Ok(match name {
                    "$__h_proc_status" => V::from_u64(w, st),
                    "$__h_proc_done" => V::bool1(st == 0 || st == 4),
                    _ => {
                        if let Some(crate::heap::Obj::Process(tid, serial)) = self.heap.get(h) {
                            let (tid, serial) = (*tid, *serial);
                            if self.thread_serial.get(tid as usize) == Some(&serial) && self.threads[tid as usize].alive {
                                self.kill_thread(tid);
                            }
                        }
                        V::zero(w)
                    }
                })
            }
            "$__dpi_co_req" => crate::dpi::co_req(self, args),
            _ => {
                if self.vpi_on {
                    let a: Vec<SysArg> = args.iter().map(|e| SysArg::E(e.clone())).collect();
                    if let Some(r) = crate::vpi::call_systf(self, name, &a, Some(w), "", Loc::default()) {
                        return r;
                    }
                }
                Err(format!("unsupported system function {}", name))
            }
        }
    }
    fn nba(&mut self, targets: Vec<(Target, V)>, delay: Option<u64>) -> Result<(), String> {
        if let (Some(p), Some(d)) = (self.cur_proc, delay) {
            if self.d.procs.get(p as usize).map(|x| x.kind) == Some(PK::Assign) {
                // delayed continuous assignment: replaces a pending update;
                // the same value again keeps the pending update and its time
                if let Some(pv) = self.ca_pend.get(&p) {
                    if pv.len() == targets.len() && pv.iter().zip(&targets).all(|(a, (_, b))| a == b) {
                        return Ok(());
                    }
                }
                let g = self.ca_gen.entry(p).or_insert(0);
                *g = g.wrapping_add(1);
                let g = *g;
                if d == 0 {
                    self.ca_pend.remove(&p);
                    let mut ev = Ev::new(self);
                    for (t, x) in targets {
                        ev.store(&t, x);
                    }
                } else {
                    self.ca_pend.insert(p, targets.iter().map(|(_, x)| x.clone()).collect());
                    self.future.entry(self.time.saturating_add(d)).or_default().push(Future::Assign(p, g, targets));
                }
                return Ok(());
            }
        }
        match delay {
            None | Some(0) if self.in_program() => self.re_nba.extend(targets.into_iter().map(|(t, x)| Nba::W(t, x))),
            None | Some(0) => self.nba.extend(targets.into_iter().map(|(t, x)| Nba::W(t, x))),
            Some(d) => self.future.entry(self.time.saturating_add(d)).or_default().push(Future::Nba(targets)),
        }
        Ok(())
    }
    fn ev_fired(&mut self, h: u64) -> Result<(), String> {
        if self.vpi_on {
            self.vpi_events.push(h);
            self.vpi_changes.push((VarId::MAX, 0));
        }
        // toggle the pseudo variable (a change, also for waits that compare
        // its value)
        if let Some(v) = self.d.ev_var {
            let x = self.get(v, 0);
            self.put(v, 0, V::N(x.lo() ^ 1, 0));
        }
        crate::cover::event_fired(self, h)
    }
    fn ev_nb(&mut self, h: u64, delay: Option<u64>) -> Result<(), String> {
        match delay {
            None | Some(0) if self.in_program() => self.re_nba.push(Nba::Ev(h)),
            None | Some(0) => self.nba.push(Nba::Ev(h)),
            Some(d) => self.future.entry(self.time.saturating_add(d)).or_default().push(Future::Ev(h)),
        }
        Ok(())
    }
    fn rng_get(&mut self, h: Option<u64>) -> u64 {
        self.proc_rs_of(h).to_u64()
    }
    fn rng_set(&mut self, h: Option<u64>, s: u64) {
        *self.proc_rs_of(h) = Rs { x: ((s >> 32) as u32).max(1), ur: s as u32 as i32 };
    }
    fn disable_fork(&mut self) -> Result<(), String> {
        if let (Some(tid), true) = (self.cur_thread, self.running) {
            let kids = std::mem::take(&mut self.threads[tid as usize].children);
            for c in kids {
                self.kill_tree(c);
            }
        }
        Ok(())
    }
    fn frame_end(&mut self, f: FuncId) {
        if self.fn_fork_pending.is_empty() {
            return;
        }
        let func = &self.d.funcs[f as usize];
        let mine = |v: VarId| func.args.iter().any(|a| a.1 == v) || func.locals.contains(&v) || func.ret == Some(v);
        // (the threads forked by this activation, not by an outer recursive one)
        let depth = self.call_depth;
        let (done, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.fn_fork_pending).into_iter().partition(|(dp, cells)| *dp >= depth && cells.iter().any(|(v, _)| mine(*v)));
        self.fn_fork_pending = keep;
        for (_, cells) in done {
            for (v, c) in cells {
                *c.borrow_mut() = self.settled_vals(v);
            }
        }
    }
    fn call_depth(&mut self) -> &mut u32 {
        &mut self.call_depth
    }
    fn heap(&mut self) -> &mut crate::heap::Heap {
        &mut self.heap
    }
    fn touch(&mut self, v: VarId) {
        if Some(v) == self.d.heap_var {
            // the heap pseudo variable changes its value (seen also by waits
            // on several terms, which compare values)
            let x = self.get(v, 0);
            self.put(v, 0, V::N(x.lo() ^ 1, 0));
            return;
        }
        self.notify(v, 0, (false, false), (false, false));
    }
    fn time_format(&self, scope: &str) -> Option<(i32, i32, usize, String, usize)> {
        let (u, _) = self.scope_ts(scope);
        let (tu, tp, suf, tw) = self.timeformat.clone();
        Some((u, tu, tp, suf, tw))
    }
    fn classes(&self) -> &[ClassRt] {
        &self.d.classes
    }
    fn heap_var(&self) -> Option<VarId> {
        self.d.heap_var
    }
    fn safe_point(&mut self) {
        if self.call_depth == 0 {
            // no expression is being evaluated: the shadow stack is empty
            self.heap.gc.temps.clear();
        }
        if self.heap.since_gc >= self.heap.gc.next || crate::strs::due() {
            self.gc();
        }
    }
    fn warn(&mut self, msg: &str) {
        let _ = writeln!(self.out, "Warning: {}", msg);
    }
}

impl Kernel {
    /// wake delay node `n` (specify_path.rs) at time `t`
    pub fn schedule_spec(&mut self, t: u64, n: u32) {
        self.future.entry(t).or_default().push(Future::Spec(n));
    }

    /// run the whole simulation
    pub fn simulate(&mut self) -> Result<(), String> {
        // the strings made so far (constants of the design) are permanent
        crate::strs::seal();
        if self.vpi_on {
            crate::vpi::start_of_simulation(self);
        }
        self.init();
        let r = match self.settle_start() {
            Ok(woken) => {
                self.start_rest();
                for p in woken {
                    self.schedule_proc(p);
                }
                if self.finished {
                    Ok(())
                } else {
                    self.run()
                }
            }
            Err(e) => self.finish_run(Err(e)),
        };
        if self.vpi_on {
            crate::vpi::end_of_simulation(self);
        }
        match self.jit_err.take() {
            Some(e) => Err(e),
            None => r,
        }
    }
}

/// a continuous assignment evaluated before the procedures start (see
/// Kernel::start_rest)
fn early_assign(p: &Proc) -> bool {
    p.kind == PK::Assign
}

fn expr_as_lv(e: &Expr) -> Option<LV> {
    match &e.k {
        EK::Var(v) => Some(LV::Var(*v)),
        EK::Elem(v, i) => Some(LV::Elem(*v, i.clone())),
        _ => None,
    }
}

fn lv_var(lv: &LV) -> VarId {
    match lv {
        LV::Var(v) | LV::Elem(v, _) => *v,
        LV::Slice { base, .. } => lv_var(base),
        LV::Concat(l) => lv_var(&l[0].0),
        LV::CElem(b, _) => crate::ir::root_var(b).unwrap_or(0),
        LV::Prop(..) => 0,
    }
}
