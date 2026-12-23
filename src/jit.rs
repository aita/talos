//! Cranelift JIT for statically scheduled processes (`talos run --jit`).
//!
//! Compiled code works directly on the kernel's value slab (variables of at
//! most 128 bits) with the interpreter's 4-state semantics: every value is a
//! pair of a/b bit planes (see value.rs), operators follow eval.rs/value.rs
//! (bitwise operators per bit, arithmetic and relational operators all-x on
//! any x/z input, ?: with an unknown condition merges both arms, unknown or
//! out-of-range indices read x and drop writes). The code generator tracks
//! which b planes are statically zero (constants, 2-state variables), so
//! known values cost what they cost in 2-state code. With --two-state the
//! same generator treats every b plane as zero and the kernel strips x/z from
//! the variables compiled code writes; processes 2-state code cannot run (z
//! constants, resolved nets) are compiled as 4-state code instead, with the
//! interpreter's results (see install, xproc).
//!
//! * Combinational processes are compiled one function each. When the kernel
//!   schedules one (an input changed), it runs natively and reports changed
//!   outputs through `rt_changed`, which wakes readers as the interpreter would.
//! * Edge-triggered processes are grouped into clock domains, one per
//!   (signal, edge). A domain runs all its processes in the Active region;
//!   their non-blocking assignments go to a shadow copy (scalars) or a log
//!   (array elements). In the NBA region the domain commits the shadow state
//!   and then *settles*: every compiled, acyclic combinational process runs
//!   once in level order (only those that running again with unchanged
//!   inputs leaves unaffected, see settle_idempotent; the kernel runs the
//!   others when woken, as it would). Changes are reported to the kernel only for
//!   variables observed by something outside the settle pass, so a synchronous
//!   design runs a clock cycle with no kernel scheduling at all. An `always @*`
//!   runs there only once an input has changed (Kernel::jit_started): the
//!   interpreter never runs one whose inputs keep their initial values.
//!   A change that lasts only a moment (x = 5; x = 0 in one clock edge, or
//!   two non-blocking assignments) is reported as the interpreter would.
//! * In 4-state code only the fast versions of the settle pass and clock
//!   domains (all b planes zero) are compiled up front; general versions and
//!   the functions of combinational processes the kernel runs are compiled
//!   when first needed, after the interpreter ran them a few times (see Lazy).
//! * Everything else (testbench threads, processes with unsupported
//!   constructs) stays with the interpreter. System tasks inside compiled
//!   processes call back into the interpreter.
//! * Compiled code never writes a variable the design forces (procedural
//!   force / assign). A VPI force can hit any variable: it hands the compiled
//!   code that may write the variable back to the interpreter for the rest of
//!   the run (Jit::deopt: processes, clock domains, the settle pass, thread
//!   statements), which then applies the force; nothing changes for runs
//!   without VPI forces.

use crate::ir::*;
use crate::sim::{Kernel, Nba, Op, ProcId};
use crate::value as val;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types::I128, types::I32, types::I64, AbiParam, Type, Block, FuncRef, InstBuilder, MemFlagsData as MemFlags, StackSlotData, StackSlotKind, Value};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{FuncId, Linkage, Module};
use std::collections::HashMap;

type Fun = extern "C" fn(*mut Ctx);

/// Context passed to compiled functions. Field offsets are used by the code generator.
#[repr(C)]
pub struct Ctx {
    slab: *mut u64,        // 0
    kernel: *mut Kernel,   // 8
    flags: *const u8,      // 16
    fmask: u64,            // 24: which jit_flags bits require rt_changed
    shadow: *mut u64,      // 32: the running clock domain's shadow, SHADOW_STRIDE bytes per slot
    log: *mut Vec<LogEnt>, // 40: the running clock domain's log
    time: u64,             // 48
    inbox: *mut Vec<Nba>,  // 56: the running clock domain's interpreted non-blocking assignments
    lazy: *mut Lazy,       // 64
}
const OFF_SLAB: i32 = 0;
const OFF_FLAGS: i32 = 16;
const OFF_SHADOW: i32 = 32;
const OFF_TIME: i32 = 48;

/// a non-blocking write to an array element inside a clock domain
#[derive(Clone, Copy)]
struct LogEnt {
    var: VarId,
    off: u32,
    mask: u64,
    a: u64,
    b: u64,
}

fn mk(w: u32) -> i64 {
    if w >= 64 {
        -1
    } else {
        ((1u64 << w) - 1) as i64
    }
}

// ------------------------------------------------------------------ runtime helpers

extern "C" fn rt_changed(ctx: *mut Ctx, var: i64, off: i64, old2: i64, new2: i64) {
    unsafe { (*(*ctx).kernel).jit_changed(var as VarId, off as usize, old2 as u64, new2 as u64) }
}

extern "C" fn rt_start(ctx: *mut Ctx, p: i64) {
    unsafe { (*(*ctx).kernel).jit_mark_started(p as usize) }
}

extern "C" fn rt_nba(ctx: *mut Ctx, var: i64, off: i64, mask: i64, a: i64, b: i64) {
    unsafe { (*(*ctx).kernel).jit_nba(var as VarId, off as usize, mask as u64, a as u64, b as u64) }
}

extern "C" fn rt_log(ctx: *mut Ctx, var: i64, off: i64, mask: i64, a: i64, b: i64) {
    unsafe { (*(*ctx).log).push(LogEnt { var: var as VarId, off: off as u32, mask: mask as u64, a: a as u64, b: b as u64 }) }
}

extern "C" fn rt_tagerr(ctx: *mut Ctx, e: i64, tag: i64, unknown: i64, body: i64) {
    unsafe { (*(*ctx).kernel).jit_tag_error(&*(e as *const Expr), tag as u64, unknown != 0, body as *const Stmt) }
}

/// a loop at line `loc` (file << 32 | line) was left: see Cg::poll
extern "C" fn rt_leave(ctx: *mut Ctx, loc: i64) {
    unsafe { (*(*ctx).kernel).jit_left_loop(crate::ast::Loc { line: loc as u32, file: (loc >> 32) as u16 }) }
}

/// run a statement with the interpreter; with the low bit set, `st` is an
/// expression to evaluate instead (a DPI call, see dpi_interp)
extern "C" fn rt_exec(ctx: *mut Ctx, st: i64) {
    unsafe {
        if st & 1 != 0 {
            (*(*ctx).kernel).jit_eval(&*((st & !1) as *const Expr))
        } else {
            (*(*ctx).kernel).jit_exec(&*(st as *const Stmt))
        }
    }
}

/// a ** b in w bits; flags bit0: a signed, bit1: b signed, bits 8..: width of b
/// (0 ** negative, x in 4-state, is handled by the caller)
extern "C" fn rt_pow(a: i64, b: i64, w: i64, flags: i64) -> i64 {
    let w = w as u32;
    let bw = (flags >> 8) as u32;
    let m = mk(w) as u64;
    let sa = if flags & 1 != 0 { val::sext(a as u64, w) } else { a };
    let sb = if flags & 2 != 0 { val::sext(b as u64, bw) } else { b };
    if flags & 2 != 0 && sb < 0 {
        // (-1 only of a signed base: an unsigned 64-bit base of all ones
        // is 2**64 - 1, whose negative powers are 0)
        let r: i64 = match sa {
            1 => 1,
            -1 if flags & 1 != 0 => {
                if sb % 2 == 0 {
                    1
                } else {
                    -1
                }
            }
            _ => 0,
        };
        return (r as u64 & m) as i64;
    }
    let (mut base, mut e, mut r) = (a as u64, b as u64, 1u64);
    while e > 0 {
        if e & 1 == 1 {
            r = r.wrapping_mul(base);
        }
        base = base.wrapping_mul(base);
        e >>= 1;
    }
    (r & m) as i64
}

/// a lazy entry's function is not compiled yet: interpret the process, or
/// compile and run its function (see Lazy)
extern "C" fn rt_lazy(ctx: *mut Ctx, li: i64) {
    unsafe {
        let lz = &mut *(*ctx).lazy;
        let li = li as usize;
        let e = &mut lz.ents[li];
        e.count += 1;
        if e.interp && e.count <= lz.interp_limit {
            let k = &mut *(*ctx).kernel;
            for &p in &e.procs {
                // (a guarded body: see Kernel::jit_started)
                if k.jit_started[p] == 0 {
                    continue;
                }
                let inbox = if e.dom.is_some() { Some(&mut *(*ctx).inbox) } else { None };
                k.jit_interp(p as ProcId, inbox);
            }
            return;
        }
        let f = lz.compile(li);
        f(ctx);
    }
}

/// the general version of unit `li` asks for a specialization (see Spec)
extern "C" fn rt_respec(ctx: *mut Ctx, li: i64) {
    unsafe {
        let lz = &mut *(*ctx).lazy;
        let li = li as usize;
        let e = &mut lz.ents[li];
        let calls = e.cell[1];
        e.cell[0] = 0;
        e.cell[1] = 0;
        if e.respecs >= MAX_RESPEC {
            return;
        }
        if e.xprone.is_some() && calls > 8 * lz.gen.respec_after as u64 {
            // the specialized check fails rarely: keep it
            return;
        }
        // sample the promoted elements with x/z bits now
        let d = lz.gen.d.clone();
        let bodies: Vec<&Stmt> = e.procs.iter().map(|&i| &d.procs[i].body).collect();
        let (keys, _) = promo_keys(&d, &bodies, &lz.gen.promotable);
        let slab = (*ctx).slab;
        let nb = keys.iter().filter(|k| !d.vars[k.0 as usize].two_state).count();
        for (v, k) in keys {
            let var = &d.vars[v as usize];
            if var.two_state {
                continue;
            }
            // (slab element: a plane then b plane, one or two words each)
            let nw = if var.w > 64 { 2 } else { 1 };
            let at = lz.gen.base[v as usize] + k as usize * 2 * nw + nw;
            if (0..nw).any(|i| *slab.add(at + i) != 0) {
                *e.samples.entry((v, k)).or_insert(0) += 1;
            }
        }
        e.nsamples += 1;
        if e.nsamples < SAMPLES {
            return;
        }
        let mut xs = e.xprone.clone().unwrap_or_default();
        let n0 = xs.len();
        for (k, n) in e.samples.drain() {
            if n * 2 >= e.nsamples {
                xs.insert(k);
            }
        }
        e.nsamples = 0;
        e.respecs += 1;
        if xs.len() == n0 && e.xprone.is_some() {
            return;
        }
        if xs.len() * 4 > nb {
            // unknown values everywhere: the general version is as good
            e.respecs = MAX_RESPEC;
            return;
        }
        if lz.timing {
            let mut names: Vec<String> = xs.iter().map(|(v, k)| if d.vars[*v as usize].is_array() { format!("{}[{}]", d.vars[*v as usize].name, k) } else { d.vars[*v as usize].name.clone() }).collect();
            names.sort();
            eprintln!("jit: l{} specialized at time {}, unknown: {}", li, (*ctx).time, names.join(" "));
        }
        e.xprone = Some(xs);
        lz.compile(li);
    }
}

// ------------------------------------------------------------------ what can be compiled

struct Check<'a> {
    d: &'a Design,
    calls: Vec<FuncId_>,
    /// the process is edge-triggered (its NBAs go to a clock domain's shadow)
    edge: bool,
    /// 4-state code: z constants and the drivers of resolved nets compile
    four: bool,
}
type FuncId_ = crate::ir::FuncId;

fn var_ok(v: &Var) -> bool {
    // (copies of a struct holding containers are tracked by the
    // interpreter, see sdyn.rs)
    v.kind == VKind::Logic && v.w <= 128 && v.w > 0 && !v.cm
}

/// Cranelift type holding a value of width w
fn ty(w: u32) -> Type {
    if w > 64 {
        I128
    } else {
        I64
    }
}

fn mkw(w: u32) -> i128 {
    if w >= 128 {
        -1
    } else {
        ((1u128 << w) - 1) as i128
    }
}

impl<'a> Check<'a> {
    fn narrow(&mut self, e: &Expr, what: &str) -> Result<(), String> {
        if e.w > 64 {
            return Err(format!("{}-bit {}", e.w, what));
        }
        self.e(e)
    }

    fn e(&mut self, e: &Expr) -> Result<(), String> {
        if e.w > 128 || e.w == 0 || e.real || e.st {
            return Err(format!("{}-bit or non-integral expression", e.w));
        }
        match &e.k {
            // z bits (tri-state drivers) need 4-state evaluation
            EK::Const(c) if !self.four && (0..e.w).any(|i| c.bit(i) == (false, true)) => Err("high-impedance constant".into()),
            EK::Const(_) => Ok(()),
            EK::Var(v) => {
                let var = &self.d.vars[*v as usize];
                if var.is_array() || !var_ok(var) {
                    return Err(format!("variable {}", var.name));
                }
                Ok(())
            }
            EK::Elem(v, idx) => {
                let var = &self.d.vars[*v as usize];
                if !var_ok(var) || idx.len() != var.udims.len() {
                    return Err(format!("array {}", var.name));
                }
                idx.iter().try_for_each(|x| self.narrow(x, "index"))
            }
            EK::Slice { base, idx, .. } => {
                self.e(base)?;
                if let Some(i) = idx {
                    self.narrow(i, "index")?;
                }
                Ok(())
            }
            EK::Un(_, a) | EK::Ext(a) | EK::Repl(_, a) => self.e(a),
            EK::Bin(op, a, b) => {
                if matches!(op, BOp::Div | BOp::Mod | BOp::Pow) && (e.w > 64 || a.w > 64 || b.w > 64) {
                    return Err(format!("{}-bit division or power", e.w.max(a.w).max(b.w)));
                }
                self.e(a)?;
                self.e(b)
            }
            EK::Cond(c, a, b) => {
                self.e(c)?;
                self.e(a)?;
                self.e(b)
            }
            EK::Concat(l) => l.iter().try_for_each(|x| self.e(x)),
            EK::Inside(a, items) => {
                self.narrow(a, "inside operand")?;
                for it in items {
                    match it {
                        InsideItem::Val(x) => self.narrow(x, "inside item")?,
                        InsideItem::Range(x, y) => {
                            self.narrow(x, "inside item")?;
                            self.narrow(y, "inside item")?
                        }
                    }
                }
                Ok(())
            }
            EK::Sys(n, args) => match n.as_str() {
                "$time" | "$stime" => Ok(()),
                "$__2state" => args.iter().try_for_each(|x| self.e(x)),
                "$countones" | "$onehot" | "$onehot0" | "$isunknown" | "$clog2" => args.iter().try_for_each(|x| self.narrow(x, "argument")),
                // a tagged union member access (see Cg::tag_access)
                "$__tagget" | "$__tagchk" if args.len() == 5 && args[1..].iter().all(|x| matches!(x.k, EK::Const(_))) => self.narrow(&args[0], "tagged union"),
                _ => Err(format!("system function {}", n)),
            },
            // the interpreter evaluates the whole call (see dpi_interp)
            EK::Call(f, _) if dpi_interp(self.d, *f) => Ok(()),
            EK::Call(f, args) => {
                if self.calls.contains(f) || self.calls.len() > 8 {
                    return Err("recursive function".into());
                }
                let func = &self.d.funcs[*f as usize];
                if func.is_task || func.args.iter().any(|(dir, _)| *dir != "input") {
                    return Err(format!("function {} with outputs", func.name));
                }
                for v in func.args.iter().map(|a| a.1).chain(func.ret).chain(func.locals.iter().copied()) {
                    let var = &self.d.vars[v as usize];
                    // (a struct holding events gets new event objects per call)
                    if var.is_array() || !var_ok(var) || !var.evo.is_empty() {
                        return Err(format!("function {} variable {}", func.name, var.name));
                    }
                }
                args.iter().try_for_each(|x| self.e(x))?;
                self.calls.push(*f);
                let r = self.s(&func.body, true);
                self.calls.pop();
                r
            }
            _ => Err("expression kind".into()),
        }
    }

    fn lv(&mut self, l: &LV, nba: bool) -> Result<(), String> {
        match l {
            LV::Var(v) => {
                let var = &self.d.vars[*v as usize];
                if var.is_array() || !var_ok(var) || self.d.is_forceable(*v) || (!self.four && self.d.is_four_state(*v)) {
                    return Err(format!("target {}", var.name));
                }
                if nba && var.w > 64 && !self.edge {
                    return Err(format!("non-blocking assignment to {}-bit {}", var.w, var.name));
                }
                Ok(())
            }
            LV::Elem(v, idx) => {
                let var = &self.d.vars[*v as usize];
                if !var_ok(var) || idx.len() != var.udims.len() || self.d.is_forceable(*v) || (!self.four && self.d.is_four_state(*v)) {
                    return Err(format!("target {}", var.name));
                }
                if nba && var.w > 64 {
                    return Err(format!("non-blocking assignment to {}-bit element of {}", var.w, var.name));
                }
                idx.iter().try_for_each(|x| self.narrow(x, "index"))
            }
            LV::Slice { base, idx, .. } => {
                self.lv(base, nba)?;
                if let Some(i) = idx {
                    self.narrow(i, "index")?;
                }
                Ok(())
            }
            LV::Concat(parts) => {
                if parts.iter().map(|p| p.1).sum::<u32>() > 128 {
                    return Err("wide concatenation target".into());
                }
                parts.iter().try_for_each(|(p, _)| self.lv(p, nba))
            }
            LV::CElem(..) | LV::Prop(..) => Err("container element target".into()),
        }
    }

    fn s(&mut self, s: &Stmt, in_func: bool) -> Result<(), String> {
        match s {
            Stmt::Block(_, l) => l.iter().try_for_each(|x| self.s(x, in_func)),
            Stmt::Line(_, x) => self.s(x, in_func),
            Stmt::Null | Stmt::Break | Stmt::Continue => Ok(()),
            Stmt::Return(None) if in_func => Ok(()),
            Stmt::Assign(l, e) => {
                self.lv(l, false)?;
                self.e(e)
            }
            Stmt::Nba(l, e, None) => {
                if in_func {
                    return Err("non-blocking assignment in a function".into());
                }
                self.lv(l, true)?;
                self.e(e)
            }
            Stmt::If(c, a, b) => {
                self.e(c)?;
                self.s(a, in_func)?;
                self.s(b, in_func)
            }
            Stmt::Case(_, sel, items, def) => {
                self.narrow(sel, "case selector")?;
                for (labels, body) in items {
                    for it in labels {
                        match it {
                            InsideItem::Val(x) => self.narrow(x, "case item")?,
                            InsideItem::Range(x, y) => {
                                self.narrow(x, "case item")?;
                                self.narrow(y, "case item")?
                            }
                        }
                    }
                    self.s(body, in_func)?;
                }
                self.s(def, in_func)
            }
            Stmt::For(a, c, b, body) => {
                self.s(a, in_func)?;
                if let Some(c) = c {
                    self.e(c)?;
                }
                self.s(b, in_func)?;
                self.s(body, in_func)
            }
            Stmt::While(c, b) | Stmt::DoWhile(b, c) => {
                self.e(c)?;
                self.s(b, in_func)
            }
            Stmt::Repeat(c, b) => {
                self.narrow(c, "repeat count")?;
                self.s(b, in_func)
            }
            Stmt::Sys(n, ..) if n.starts_with("$__cg_") => Err("functional coverage".into()),
            Stmt::Sys(..) if !in_func => Ok(()),
            // a call of a DPI import task or void function: the interpreter
            // runs the whole statement (marshaling, outputs)
            Stmt::Task(f, ..) if dpi_direct(self.d, *f) => Ok(()),
            // the body of a DPI import function: the interpreter runs it (it
            // marshals the formals the compiled code has stored) and stores the result
            Stmt::Sys(n, ..) if n == "$__dpi" => Ok(()),
            _ => Err("statement kind".into()),
        }
    }
}

/// Whether settled process `p` may run again while none of the variables it
/// is sensitive to changed without anything observable happening. The settle
/// pass runs a settled process after every clock edge (once started), where
/// the interpreter runs it only when woken: that is the same only for a
/// process with no side effects (system tasks, $time, functions writing
/// globals) whose result depends on nothing but what it is sensitive to: it
/// does not read a variable it is not sensitive to, nor one it writes itself
/// (`n = n + 1`), before assigning it.
fn settle_idempotent(d: &Design, p: &Proc) -> bool {
    use std::collections::HashSet;
    struct A<'a> {
        d: &'a Design,
        seen: HashSet<u32>,
        /// elements assigned by the process (None: any; functions assign
        /// their own variables only)
        writes: Vec<(VarId, Option<u32>)>,
    }
    impl A<'_> {
        fn lv(&mut self, l: &LV, own: Option<&[VarId]>) -> bool {
            match l {
                LV::Var(v) | LV::Elem(v, _) => {
                    let mut el = None;
                    if let LV::Elem(_, idx) = l {
                        if !idx.iter().all(|x| self.e(x, own)) {
                            return false;
                        }
                        el = const_elem(self.d, *v, idx);
                    }
                    match own {
                        Some(o) => o.contains(v),
                        None => {
                            self.writes.push((*v, el));
                            true
                        }
                    }
                }
                LV::Slice { base, idx, .. } => self.lv(base, own) && idx.as_ref().map_or(true, |i| self.e(i, own)),
                LV::Concat(l) => l.iter().all(|(x, _)| self.lv(x, own)),
                _ => false,
            }
        }
        fn e(&mut self, e: &Expr, own: Option<&[VarId]>) -> bool {
            match &e.k {
                EK::Const(_) | EK::Var(_) => true,
                EK::Elem(_, l) | EK::Concat(l) => l.iter().all(|x| self.e(x, own)),
                EK::Sys(n, l) => matches!(n.as_str(), "$__2state" | "$countones" | "$onehot" | "$onehot0" | "$isunknown" | "$clog2") && l.iter().all(|x| self.e(x, own)),
                EK::Slice { base, idx, .. } => self.e(base, own) && idx.as_ref().map_or(true, |i| self.e(i, own)),
                EK::Un(_, a) | EK::Ext(a) | EK::Repl(_, a) | EK::ToReal(a) | EK::FromReal(a) => self.e(a, own),
                EK::Bin(_, a, b) => self.e(a, own) && self.e(b, own),
                EK::Cond(a, b, c) => self.e(a, own) && self.e(b, own) && self.e(c, own),
                EK::Inside(a, items) => {
                    self.e(a, own)
                        && items.iter().all(|it| match it {
                            InsideItem::Val(x) => self.e(x, own),
                            InsideItem::Range(x, y) => self.e(x, own) && self.e(y, own),
                        })
                }
                EK::AssignE(l, v, old) => self.lv(l, own) && self.e(v, own) && old.as_ref().map_or(true, |o| self.e(o, own)),
                EK::Call(f, args) => {
                    if !args.iter().all(|x| self.e(x, own)) {
                        return false;
                    }
                    if !self.seen.insert(*f) {
                        return true;
                    }
                    let d = self.d;
                    let Some(func) = d.funcs.get(*f as usize) else { return false };
                    // (static function variables keep values between calls: a
                    // local read before it is assigned is state)
                    let o: Vec<VarId> = func.args.iter().map(|a| a.1).chain(func.ret).chain(func.locals.iter().copied()).collect();
                    let mut early = Vec::new();
                    rbw(&func.body, &mut HashSet::new(), &mut early, d);
                    let args: Vec<VarId> = func.args.iter().map(|a| a.1).collect();
                    if early.iter().any(|r| o.contains(&r.var) && !args.contains(&r.var)) {
                        return false;
                    }
                    self.s(&func.body, Some(&o))
                }
                _ => false,
            }
        }
        fn s(&mut self, s: &Stmt, own: Option<&[VarId]>) -> bool {
            match s {
                Stmt::Block(_, l) => l.iter().all(|x| self.s(x, own)),
                Stmt::Line(_, x) => self.s(x, own),
                Stmt::Null | Stmt::Break | Stmt::Continue | Stmt::Return(None) => true,
                Stmt::Return(Some(e)) => self.e(e, own),
                Stmt::Assign(l, e) | Stmt::Nba(l, e, None) => self.lv(l, own) && self.e(e, own),
                Stmt::If(c, a, b) => self.e(c, own) && self.s(a, own) && self.s(b, own),
                Stmt::Case(_, sel, items, def) => {
                    self.e(sel, own)
                        && items.iter().all(|(labels, b)| {
                            labels.iter().all(|it| match it {
                                InsideItem::Val(x) => self.e(x, own),
                                InsideItem::Range(x, y) => self.e(x, own) && self.e(y, own),
                            }) && self.s(b, own)
                        })
                        && self.s(def, own)
                }
                Stmt::For(a, c, b, body) => self.s(a, own) && c.as_ref().map_or(true, |c| self.e(c, own)) && self.s(b, own) && self.s(body, own),
                Stmt::While(c, b) | Stmt::DoWhile(b, c) | Stmt::Repeat(c, b) => self.e(c, own) && self.s(b, own),
                _ => false,
            }
        }
    }
    /// reads that may see a value from before `s` ran (as
    /// ir::stmt_reads_before_write, also through case statements)
    fn rbw(s: &Stmt, def: &mut HashSet<VarId>, out: &mut Vec<Sens>, d: &Design) {
        let keep = |rs: Vec<Sens>, def: &HashSet<VarId>, out: &mut Vec<Sens>| out.extend(rs.into_iter().filter(|r| !def.contains(&r.var)));
        match s {
            Stmt::Block(_, l) => l.iter().for_each(|x| rbw(x, def, out, d)),
            Stmt::Line(_, b) => rbw(b, def, out, d),
            Stmt::Assign(lv, e) => {
                let mut rs = Vec::new();
                expr_reads(e, &mut rs, d);
                lv_reads(lv, &mut rs, d);
                keep(rs, def, out);
                if let LV::Var(v) = lv {
                    def.insert(*v);
                }
            }
            Stmt::If(c, a, b) => {
                let mut rs = Vec::new();
                expr_reads(c, &mut rs, d);
                keep(rs, def, out);
                let mut da = def.clone();
                rbw(a, &mut da, out, d);
                let mut db = def.clone();
                rbw(b, &mut db, out, d);
                *def = da.intersection(&db).copied().collect();
            }
            Stmt::Case(_, sel, items, dflt) => {
                let mut rs = Vec::new();
                expr_reads(sel, &mut rs, d);
                for (labels, _) in items {
                    for it in labels {
                        match it {
                            InsideItem::Val(x) => expr_reads(x, &mut rs, d),
                            InsideItem::Range(x, y) => {
                                expr_reads(x, &mut rs, d);
                                expr_reads(y, &mut rs, d)
                            }
                        }
                    }
                }
                keep(rs, def, out);
                let mut all = def.clone();
                rbw(dflt, &mut all, out, d);
                for (_, b) in items {
                    let mut db = def.clone();
                    rbw(b, &mut db, out, d);
                    all = all.intersection(&db).copied().collect();
                }
                *def = all;
            }
            Stmt::For(a, c, b, body) => {
                rbw(a, def, out, d);
                let mut rs = Vec::new();
                if let Some(c) = c {
                    expr_reads(c, &mut rs, d);
                }
                keep(rs, def, out);
                let mut d2 = def.clone();
                rbw(body, &mut d2, out, d);
                rbw(b, &mut d2, out, d);
            }
            _ => {
                let mut rs = Vec::new();
                stmt_reads(s, &mut rs, d);
                keep(rs, def, out);
            }
        }
    }
    let Some(sens) = &p.sens else { return false };
    let mut a = A { d, seen: HashSet::new(), writes: Vec::new() };
    if !a.s(&p.body, None) {
        return false;
    }
    let mut early = Vec::new();
    rbw(&p.body, &mut HashSet::new(), &mut early, d);
    let overlap = |x: Option<u32>, y: Option<u32>| x.is_none() || y.is_none() || x == y;
    early.iter().all(|r| !a.writes.iter().any(|w| w.0 == r.var && overlap(w.1, r.elem)) && sens.iter().any(|s| s.var == r.var && (s.elem.is_none() || s.elem == r.elem)))
}

fn edge_only(d: &Design, p: &Proc) -> bool {
    match &p.sens {
        Some(sens) => !sens.is_empty() && sens.iter().all(|s| s.edge != Edge::Any && s.elem.is_none() && !d.vars[s.var as usize].is_array()),
        None => false,
    }
}

/// A statement of thread code that can be compiled (Jit::exec): assignments
/// and their control flow (no loops, system tasks, calls or delays), to static
/// variables.
fn thread_stmt_ok(d: &Design, st: &Stmt, four: bool) -> bool {
    fn shape(s: &Stmt) -> bool {
        match s {
            Stmt::Line(_, x) => shape(x),
            Stmt::Block(_, l) => l.iter().all(shape),
            Stmt::Null => true,
            Stmt::Assign(l, e) | Stmt::Nba(l, e, None) => !has_call(e) && lv_call_free(l),
            Stmt::If(c, a, b) => !has_call(c) && shape(a) && shape(b),
            Stmt::Case(_, sel, items, def) => {
                !has_call(sel)
                    && shape(def)
                    && items.iter().all(|(labels, b)| {
                        shape(b)
                            && labels.iter().all(|it| match it {
                                InsideItem::Val(x) => !has_call(x),
                                InsideItem::Range(x, y) => !has_call(x) && !has_call(y),
                            })
                    })
            }
            _ => false,
        }
    }
    if !shape(st) {
        return false;
    }
    let mut c = Check { d, calls: Vec::new(), edge: false, four };
    if c.s(st, false).is_err() {
        return false;
    }
    stmt_refs(d, st).iter().all(|&v| {
        let var = &d.vars[v as usize];
        !var.automatic && !var.fork_local
    })
}

/// an expression that may hold x/z constants (or call a function that might)
fn has_xz(e: &Expr) -> bool {
    match &e.k {
        EK::Const(c) => (0..e.w).any(|i| c.bit(i).1),
        EK::Var(_) => false,
        EK::Elem(_, l) | EK::Concat(l) | EK::Sys(_, l) => l.iter().any(has_xz),
        EK::Slice { base, idx, .. } => has_xz(base) || idx.as_ref().map_or(false, |i| has_xz(i)),
        EK::Un(_, a) | EK::Ext(a) | EK::Repl(_, a) => has_xz(a),
        EK::Bin(_, a, b) => has_xz(a) || has_xz(b),
        EK::Cond(a, b, c) => has_xz(a) || has_xz(b) || has_xz(c),
        EK::Inside(a, items) => {
            has_xz(a)
                || items.iter().any(|it| match it {
                    InsideItem::Val(x) => has_xz(x),
                    InsideItem::Range(x, y) => has_xz(x) || has_xz(y),
                })
        }
        _ => true,
    }
}

/// per variable: some assignment (anywhere) may assign it x/z constants
fn xz_assigned(d: &Design) -> Vec<bool> {
    fn walk(s: &Stmt, d: &Design, out: &mut Vec<bool>) {
        match s {
            Stmt::Assign(_, e) | Stmt::Nba(_, e, _) => {
                if has_xz(e) {
                    let mut wr = Vec::new();
                    stmt_writes(s, &mut wr, d);
                    for w in wr {
                        out[w.var as usize] = true;
                    }
                }
            }
            Stmt::Block(_, l) | Stmt::Fork(_, l) => l.iter().for_each(|x| walk(x, d, out)),
            Stmt::Line(_, x) | Stmt::While(_, x) | Stmt::DoWhile(x, _) | Stmt::Repeat(_, x) | Stmt::Forever(x) | Stmt::Timed(_, x) | Stmt::Wait(_, x) => walk(x, d, out),
            Stmt::If(_, a, b) => {
                walk(a, d, out);
                walk(b, d, out)
            }
            Stmt::Case(_, _, items, def) => {
                items.iter().for_each(|(_, b)| walk(b, d, out));
                walk(def, d, out)
            }
            Stmt::For(a, _, b, c) => {
                walk(a, d, out);
                walk(b, d, out);
                walk(c, d, out)
            }
            // (outputs of task calls, say: whatever they assign)
            Stmt::Task(..) | Stmt::VTask(..) | Stmt::Sys(..) => {
                let mut wr = Vec::new();
                stmt_writes(s, &mut wr, d);
                for w in wr {
                    out[w.var as usize] = true;
                }
            }
            _ => {}
        }
    }
    let mut out = vec![false; d.vars.len()];
    for p in &d.procs {
        walk(&p.body, d, &mut out);
    }
    for f in &d.funcs {
        walk(&f.body, d, &mut out);
    }
    out
}

/// 2-state code (which neither reads nor writes b planes) may run a thread
/// statement: no x/z constants, and no variable it refers to is ever
/// assigned x/z or is a resolved net
fn two_state_ok(d: &Design, st: &Stmt, xvars: &[bool]) -> bool {
    fn exprs_ok(s: &Stmt) -> bool {
        match s {
            Stmt::Line(_, x) => exprs_ok(x),
            Stmt::Block(_, l) => l.iter().all(exprs_ok),
            Stmt::Assign(_, e) | Stmt::Nba(_, e, None) => !has_xz(e),
            Stmt::If(c, a, b) => !has_xz(c) && exprs_ok(a) && exprs_ok(b),
            Stmt::Case(_, sel, items, def) => {
                !has_xz(sel)
                    && exprs_ok(def)
                    && items.iter().all(|(labels, b)| {
                        exprs_ok(b)
                            && labels.iter().all(|it| match it {
                                InsideItem::Val(x) => !has_xz(x),
                                InsideItem::Range(x, y) => !has_xz(x) && !has_xz(y),
                            })
                    })
            }
            Stmt::Null => true,
            _ => false,
        }
    }
    exprs_ok(st) && stmt_refs(d, st).iter().all(|&v| !xvars[v as usize] && !d.is_four_state(v))
}

fn lv_call_free(l: &LV) -> bool {
    match l {
        LV::Var(_) => true,
        LV::Elem(_, idx) => !idx.iter().any(has_call),
        LV::Slice { base, idx, .. } => lv_call_free(base) && !idx.as_ref().map_or(false, has_call),
        LV::Concat(p) => p.iter().all(|(x, _)| lv_call_free(x)),
        _ => false,
    }
}

/// Why process `p` cannot be compiled (None if it can).
/// `domain`: an edge-triggered process may be a clock domain member
fn check_proc(d: &Design, p: &Proc, four: bool, domain: bool) -> Option<String> {
    if p.sens.is_none() {
        return Some("not statically sensitive".into());
    }
    let mut c = Check { d, calls: Vec::new(), edge: domain && edge_only(d, p), four };
    c.s(&p.body, false).err()
}

// ------------------------------------------------------------------ code generation

struct Helpers {
    changed: FuncRef,
    nba: FuncRef,
    log: FuncRef,
    exec: FuncRef,
    pow: FuncRef,
    start: FuncRef,
    tagerr: FuncRef,
    leave: FuncRef,
}

/// A 4-state value in generated code: its a and b planes (see value.rs) as
/// Cranelift values of the type for the expression width, bits above the
/// width zero. `b: None` means the b plane is statically zero (the value is
/// fully known): constants, 2-state variables and everything under
/// --two-state then cost no more than in 2-state code.
#[derive(Clone, Copy)]
struct P {
    a: Value,
    b: Option<Value>,
}

impl P {
    fn known(a: Value) -> P {
        P { a, b: None }
    }
}

/// SSA variables of a promoted element: a plane, b plane (4-state variables only)
type Promo = (Variable, Option<Variable>);

struct Cg<'a, 'b> {
    b: FunctionBuilder<'b>,
    d: &'a Design,
    base: &'a [usize],
    ctx: Value,
    slab: Value,
    h: Helpers,
    /// non-blocking assignments go to the shadow/log (clock domain) instead of the kernel
    in_ff: bool,
    /// (continue, break) targets of enclosing loops
    loops: Vec<(Block, Block)>,
    /// return targets of inlined functions
    rets: Vec<Block>,
    /// scalars used by this process, kept in SSA variables while it runs
    /// key: (variable, element); scalars use element 0, array elements are
    /// promoted only when every access in the compiled unit has a constant index
    promoted: HashMap<(VarId, u32), Promo>,
    /// promoted variables the process may assign (written back at the end)
    written: Vec<(VarId, u32)>,
    /// 4-state code; false under --two-state, where b planes are never read
    /// or written (the kernel keeps them zero for variables compiled code writes)
    four: bool,
    /// shadow slot of each scalar the clock domain assigns with <=
    slots: HashMap<VarId, i64>,
    /// fast path: promoted elements whose b plane is assumed zero (checked on entry
    /// to the unit or to the body)
    known: std::collections::HashSet<(VarId, u32)>,
    /// whole-unit fast version: the b planes of known elements are zero in the slab
    unit_fast: bool,
    /// known elements the fast path assigned a possibly unknown value
    /// (and whether it was the whole-unit fast version)
    unknown: Vec<((VarId, u32), bool)>,
    /// promoted elements not loaded on entry (see write_first)
    wfirst: std::collections::HashSet<(VarId, u32)>,
    /// ctx.flags and ctx.shadow, loaded on entry (constant while compiled code runs)
    flags: Value,
    shadow: Value,
    /// the jit_flags bits that require rt_changed: the ctx.fmask every caller
    /// of this function passes (1 in units, 3 in process functions)
    fmask: i64,
    /// variables only ever assigned whole with <= (Gen::full_nba)
    full_nba: &'a [bool],
    /// Gen::guards, Gen::ginputs
    guards: &'a HashMap<*const Stmt, (i64, usize)>,
    ginputs: &'a HashMap<VarId, Vec<Option<u32>>>,
    /// promoted elements the unit assigns that are inputs of guarded bodies:
    /// an I64 flag, nonzero once an assignment changed the element (the
    /// interpreter would have woken their readers, even if a later
    /// assignment restores the value). Also the promoted elements the unit
    /// may assign more than once in a run (see path_writes), in clock domains
    /// and in functions the kernel runs: the flush at the end then reports
    /// a change that did not last (x = 5; x = 0) to readers outside the unit
    /// (Kernel::notify), which the interpreter wakes on it too.
    dirty: HashMap<(VarId, u32), Variable>,
    /// for elements in `dirty`: an I64 flag, nonzero once the element has
    /// been assigned in this run (an element not loaded on entry, see
    /// wfirst, has no old value to compare its first assignment with; the
    /// value at the end, compared with the slab, covers that change)
    fresh: HashMap<(VarId, u32), Variable>,
    /// Gen::nba_multi
    nba_multi: &'a [bool],
    /// the process body being compiled (for run-time error messages)
    body: i64,
    /// source location of the statement being compiled
    line: crate::ast::Loc,
}

/// shadow entry layout (bytes): a plane, b plane, mask of the written bits
/// (2 words each), valid flag, dirty word (SH_DIRTY)
/// entries a unit skips its whole-unit fast version after a failed check, at most
const UNIT_RETRY: i64 = 64;
const SHADOW_STRIDE: i64 = 64;
const SH_B: i32 = 16;
const SH_M: i32 = 32;
const SH_VALID: i32 = 48;
/// (see Cg::nba_dirty)
const SH_DIRTY: i32 = 56;

/// processes inlined into one aggregate function at most
const JIT_CHUNK: usize = 32;

/// the expression may call a function (whose body can have side effects)
/// `f` is a DPI import that calls C directly (not a coroutine: no exported
/// task can suspend it), so a call of it takes no time
fn dpi_direct(d: &Design, f: crate::ir::FuncId) -> bool {
    d.dpi.imports.iter().any(|i| i.func == f && i.co.is_none())
}

/// a call of DPI import function `f` in compiled code is evaluated whole by
/// the interpreter: it has output / inout arguments, or arguments or a
/// result compiled code does not hold (arrays, reals, strings, wide
/// vectors); other DPI functions are inlined (their formals are stored by
/// compiled code, the body `$__dpi` runs in the interpreter)
fn dpi_interp(d: &Design, f: crate::ir::FuncId) -> bool {
    if !dpi_direct(d, f) {
        return false;
    }
    let func = &d.funcs[f as usize];
    func.args.iter().any(|(dir, _)| *dir != "input") || func.args.iter().map(|a| a.1).chain(func.ret).any(|v| {
        let var = &d.vars[v as usize];
        var.is_array() || !var_ok(var)
    })
}

/// the statement (or a function it calls) runs C code that may write
/// variables behind compiled code's back: the output arguments of a DPI
/// call, or, with exports in the design, any DPI call
fn calls_c(d: &Design, s: &Stmt) -> bool {
    fn e(d: &Design, x: &Expr, depth: u32) -> bool {
        match &x.k {
            EK::Const(_) | EK::Var(_) => false,
            EK::Elem(_, l) | EK::Concat(l) | EK::Sys(_, l) => l.iter().any(|y| e(d, y, depth)),
            EK::Slice { base, idx, .. } => e(d, base, depth) || idx.as_ref().map_or(false, |i| e(d, i, depth)),
            EK::Un(_, a) | EK::Ext(a) | EK::Repl(_, a) => e(d, a, depth),
            EK::Bin(_, a, b) => e(d, a, depth) || e(d, b, depth),
            EK::Cond(a, b, c) => e(d, a, depth) || e(d, b, depth) || e(d, c, depth),
            EK::Inside(a, items) => {
                e(d, a, depth)
                    || items.iter().any(|it| match it {
                        InsideItem::Val(x) => e(d, x, depth),
                        InsideItem::Range(x, y) => e(d, x, depth) || e(d, y, depth),
                    })
            }
            EK::Call(f, args) => {
                if dpi_direct(d, *f) {
                    return dpi_interp(d, *f) || !d.dpi.exports.is_empty();
                }
                args.iter().any(|y| e(d, y, depth)) || (depth < 8 && st(d, &d.funcs[*f as usize].body, depth + 1))
            }
            _ => false,
        }
    }
    fn st(d: &Design, s: &Stmt, depth: u32) -> bool {
        match s {
            Stmt::Block(_, l) => l.iter().any(|x| st(d, x, depth)),
            Stmt::Line(_, x) => st(d, x, depth),
            Stmt::Assign(_, x) | Stmt::Nba(_, x, _) | Stmt::Return(Some(x)) => e(d, x, depth),
            Stmt::If(c, a, b) => e(d, c, depth) || st(d, a, depth) || st(d, b, depth),
            Stmt::Case(_, sel, items, def) => e(d, sel, depth) || items.iter().any(|(_, b)| st(d, b, depth)) || st(d, def, depth),
            Stmt::For(a, c, b, body) => st(d, a, depth) || c.as_ref().map_or(false, |c| e(d, c, depth)) || st(d, b, depth) || st(d, body, depth),
            Stmt::While(c, b) | Stmt::DoWhile(b, c) | Stmt::Repeat(c, b) => e(d, c, depth) || st(d, b, depth),
            Stmt::Task(f, ..) => dpi_direct(d, *f),
            Stmt::Sys(_, args, _, _) => args.iter().any(|a| matches!(a, SysArg::E(x) if e(d, x, depth))),
            _ => false,
        }
    }
    st(d, s, 0)
}

/// or stop with a run-time error (a tagged union member access): it is
/// evaluated only where the interpreter evaluates it
fn has_call(e: &Expr) -> bool {
    match &e.k {
        EK::Const(_) | EK::Var(_) => false,
        EK::Sys(n, _) if n == "$__tagget" || n == "$__tagchk" => true,
        EK::Elem(_, l) | EK::Concat(l) | EK::Sys(_, l) => l.iter().any(has_call),
        EK::Slice { base, idx, .. } => has_call(base) || idx.as_ref().map_or(false, |i| has_call(i)),
        EK::Un(_, a) | EK::Ext(a) | EK::Repl(_, a) => has_call(a),
        EK::Bin(_, a, b) => has_call(a) || has_call(b),
        EK::Cond(a, b, c) => has_call(a) || has_call(b) || has_call(c),
        EK::Inside(a, items) => {
            has_call(a)
                || items.iter().any(|it| match it {
                    InsideItem::Val(x) => has_call(x),
                    InsideItem::Range(x, y) => has_call(x) || has_call(y),
                })
        }
        _ => true,
    }
}

// ------------------------------------------------------------------ loop unrolling

/// iterations of a loop unrolled at most
const UNROLL_MAX: u64 = 64;
/// statements of an unrolled loop (iterations times body size) at most
const UNROLL_BUDGET: u64 = 1024;

/// The trip count of a for loop worth unrolling: the loop variable is a
/// scalar set to a constant by `init`, changed only by `step` (by a
/// constant), the condition depends only on it, and the body is small, has
/// no function calls, and does not assign the variable.
fn unroll_count(d: &Design, init: &Stmt, c: Option<&Expr>, step: &Stmt, body: &Stmt) -> Option<u64> {
    fn strip(s: &Stmt) -> &Stmt {
        match s {
            Stmt::Line(_, x) => strip(x),
            Stmt::Block(_, l) if l.len() == 1 => strip(&l[0]),
            _ => s,
        }
    }
    fn mask(w: u32) -> u128 {
        if w >= 128 {
            u128::MAX
        } else {
            (1u128 << w) - 1
        }
    }
    fn fit(v: u128, from: u32, to: u32, signed: bool) -> u128 {
        if to <= from {
            v & mask(to)
        } else if signed && from > 0 && (v >> (from - 1)) & 1 != 0 {
            v | (mask(to) & !mask(from))
        } else {
            v
        }
    }
    // the value of e (masked to its width) with the loop variable at cur
    fn ev(d: &Design, e: &Expr, var: VarId, cur: u128) -> Option<u128> {
        if e.w == 0 || e.w > 64 {
            return None;
        }
        Some(match &e.k {
            EK::Const(c) => {
                if (0..e.w).any(|i| c.bit(i).1) {
                    return None;
                }
                (c.a_word(0) as u128) & mask(e.w)
            }
            EK::Var(v) if *v == var => cur & mask(e.w),
            EK::Ext(a) => fit(ev(d, a, var, cur)?, a.w, e.w, e.s),
            // (x/z to 0 for a 2-state target: these values are known)
            EK::Sys(n, a) if n == "$__2state" && a.len() == 1 && a[0].w == e.w => ev(d, &a[0], var, cur)?,
            EK::Bin(op, a, b) => {
                let (x, y) = (ev(d, a, var, cur)?, ev(d, b, var, cur)?);
                match op {
                    BOp::Add | BOp::Sub => {
                        let (x, y) = (fit(x, a.w, e.w, e.s), fit(y, b.w, e.w, e.s));
                        (if *op == BOp::Add { x.wrapping_add(y) } else { x.wrapping_sub(y) }) & mask(e.w)
                    }
                    BOp::Lt | BOp::Le | BOp::Gt | BOp::Ge | BOp::Eq | BOp::Ne => {
                        let ow = a.w.max(b.w);
                        let os = a.s && b.s;
                        let (x, y) = (fit(x, a.w, ow, os), fit(y, b.w, ow, os));
                        let (x, y) = if os {
                            let sh = 128 - ow;
                            (((x << sh) as i128) >> sh, ((y << sh) as i128) >> sh)
                        } else {
                            (x as i128, y as i128)
                        };
                        let r = match op {
                            BOp::Lt => x < y,
                            BOp::Le => x <= y,
                            BOp::Gt => x > y,
                            BOp::Ge => x >= y,
                            BOp::Eq => x == y,
                            _ => x != y,
                        };
                        r as u128
                    }
                    _ => return None,
                }
            }
            _ => return None,
        })
    }
    // statements an unrolled body may hold (and their number)
    fn size(s: &Stmt, var: VarId, d: &Design) -> Option<u64> {
        fn lv_ok(l: &LV) -> bool {
            match l {
                LV::Var(_) => true,
                LV::Elem(_, idx) => !idx.iter().any(has_call),
                LV::Slice { base, idx, .. } => lv_ok(base) && !idx.as_ref().map_or(false, has_call),
                LV::Concat(p) => p.iter().all(|(x, _)| lv_ok(x)),
                _ => false,
            }
        }
        Some(match s {
            Stmt::Line(_, x) => size(x, var, d)?,
            Stmt::Block(_, l) => l.iter().map(|x| size(x, var, d)).sum::<Option<u64>>()?,
            Stmt::Null => 0,
            Stmt::Assign(l, e) | Stmt::Nba(l, e, None) => {
                if has_call(e) || !lv_ok(l) {
                    return None;
                }
                1
            }
            Stmt::If(c, a, b) => {
                if has_call(c) {
                    return None;
                }
                1 + size(a, var, d)? + size(b, var, d)?
            }
            Stmt::Case(_, sel, items, def) => {
                if has_call(sel) {
                    return None;
                }
                let mut n = 1 + size(def, var, d)?;
                for (labels, b) in items {
                    for it in labels {
                        match it {
                            InsideItem::Val(x) if !has_call(x) => {}
                            InsideItem::Range(x, y) if !has_call(x) && !has_call(y) => {}
                            _ => return None,
                        }
                    }
                    n += 1 + size(b, var, d)?;
                }
                n
            }
            _ => return None,
        })
    }
    let (Stmt::Assign(LV::Var(var), e0), Some(c), Stmt::Assign(LV::Var(sv), se)) = (strip(init), c, strip(step)) else {
        return None;
    };
    let vw = d.vars[*var as usize].w;
    if sv != var || d.vars[*var as usize].is_array() || vw > 64 {
        return None;
    }
    let bsize = size(body, *var, d)?;
    let mut wr = Vec::new();
    stmt_writes(body, &mut wr, d);
    if wr.iter().any(|s| s.var == *var) {
        return None;
    }
    let mut cur = fit(ev(d, e0, *var, 0)?, e0.w, vw, false);
    for n in 0..=UNROLL_MAX {
        if ev(d, c, *var, cur)? == 0 {
            return if n * bsize.max(1) <= UNROLL_BUDGET { Some(n) } else { None };
        }
        cur = fit(ev(d, se, *var, cur)?, se.w, vw, false);
    }
    None
}

/// bits of a w-bit value read from offset c of a bw-bit value that fall outside it
fn oor_mask(w: u32, bw: u32, c: i64) -> i128 {
    let lo = (-c).clamp(0, w as i64);
    let hi = (bw as i64 - c).clamp(lo, w as i64);
    mkw(w) & !(mkw(hi as u32) & !mkw(lo as u32))
}

impl<'a, 'b> Cg<'a, 'b> {
    fn fl() -> MemFlags {
        MemFlags::trusted()
    }
    /// the constant a value was built from, if it is an integer constant
    fn iconst_of(&self, v: Value) -> Option<i64> {
        use cranelift_codegen::ir::{InstructionData, ValueDef};
        match self.b.func.dfg.value_def(v) {
            ValueDef::Result(inst, _) => match self.b.func.dfg.insts[inst] {
                InstructionData::UnaryImm { imm, .. } => Some(imm.into()),
                _ => None,
            },
            _ => None,
        }
    }
    fn c(&mut self, v: i64) -> Value {
        self.b.ins().iconst(I64, v)
    }
    /// constant of the type for width w
    fn cw(&mut self, w: u32, v: i128) -> Value {
        if w <= 64 {
            self.b.ins().iconst(I64, v as i64)
        } else {
            let lo = self.b.ins().iconst(I64, v as u64 as i64);
            let hi = self.b.ins().iconst(I64, (v >> 64) as i64);
            self.b.ins().iconcat(lo, hi)
        }
    }
    fn bits(w: u32) -> u32 {
        if w > 64 {
            128
        } else {
            64
        }
    }
    fn mask(&mut self, v: Value, w: u32) -> Value {
        if w <= 64 {
            if w >= 64 {
                v
            } else if let Some(c) = self.iconst_of(v) {
                self.b.ins().iconst(I64, c & mk(w))
            } else {
                self.b.ins().band_imm_u(v, mk(w))
            }
        } else if w >= 128 {
            v
        } else {
            let m = self.cw(w, mkw(w));
            self.b.ins().band(v, m)
        }
    }
    fn shl_c(&mut self, v: Value, n: u32) -> Value {
        let a = self.c(n as i64);
        self.b.ins().ishl(v, a)
    }
    fn shr_c(&mut self, v: Value, n: u32) -> Value {
        let a = self.c(n as i64);
        self.b.ins().ushr(v, a)
    }
    /// sign-extend the low w bits within the value's type
    fn sext(&mut self, v: Value, w: u32) -> Value {
        let bits = Self::bits(w);
        if w >= bits {
            v
        } else {
            let a = self.c((bits - w) as i64);
            let t = self.b.ins().ishl(v, a);
            self.b.ins().sshr(t, a)
        }
    }
    /// convert a value of width `from` to width `to` (extending with `signed`), masked
    fn fit(&mut self, v: Value, from: u32, to: u32, signed: bool) -> Value {
        let (tf, tt) = (ty(from), ty(to));
        let mut v = v;
        if signed && from < to {
            v = self.sext(v, from);
            if tt != tf {
                v = self.b.ins().sextend(tt, v);
            }
        } else if tt != tf {
            v = if tt == I128 { self.b.ins().uextend(I128, v) } else { self.b.ins().ireduce(I64, v) };
        }
        if from == to && !signed {
            v
        } else {
            self.mask(v, to)
        }
    }
    /// change the Cranelift type of a value from that of width `from` to that of width `to` (no masking)
    fn retype(&mut self, v: Value, from: u32, to: u32) -> Value {
        match (ty(from) == I128, ty(to) == I128) {
            (true, false) => self.b.ins().ireduce(I64, v),
            (false, true) => self.b.ins().uextend(I128, v),
            _ => v,
        }
    }
    fn b2i(&mut self, c: Value) -> Value {
        self.b.ins().uextend(I64, c)
    }
    /// 1 if v (of width w) is nonzero
    fn nz(&mut self, v: Value, w: u32) -> Value {
        let t = self.nzf(v, w);
        self.b2i(t)
    }
    /// flag (i8): v (of width w) is nonzero
    fn nzf(&mut self, v: Value, w: u32) -> Value {
        if w > 64 {
            let z = self.cw(w, 0);
            self.b.ins().icmp(IntCC::NotEqual, v, z)
        } else {
            self.b.ins().icmp_imm_s(IntCC::NotEqual, v, 0)
        }
    }
    fn popc(&mut self, v: Value, w: u32) -> Value {
        let p = self.b.ins().popcnt(v);
        if w > 64 {
            self.b.ins().ireduce(I64, p)
        } else {
            p
        }
    }
    fn block(&mut self) -> Block {
        self.b.create_block()
    }
    /// continue emitting into a fresh (unreachable) block after a jump
    fn dead(&mut self) {
        let b = self.block();
        self.b.switch_to_block(b);
    }
    fn word_addr(&mut self, v: VarId, off: Option<Value>) -> Value {
        let base = self.base[v as usize] as i64;
        let stride = if self.d.vars[v as usize].w > 64 { 32 } else { 16 };
        match off {
            None => self.b.ins().iadd_imm_s(self.slab, base * 8),
            Some(o) => {
                let t = self.b.ins().imul_imm_s(o, stride);
                let t = self.b.ins().iadd_imm_s(t, base * 8);
                self.b.ins().iadd(self.slab, t)
            }
        }
    }
    /// load a value of width w at address a (+ byte offset)
    fn load_w(&mut self, w: u32, a: Value, off: i32) -> Value {
        if w > 64 {
            let lo = self.b.ins().load(I64, Self::fl(), a, off);
            let hi = self.b.ins().load(I64, Self::fl(), a, off + 8);
            self.b.ins().iconcat(lo, hi)
        } else {
            self.b.ins().load(I64, Self::fl(), a, off)
        }
    }
    fn store_w(&mut self, w: u32, v: Value, a: Value, off: i32) {
        if w > 64 {
            let (lo, hi) = self.b.ins().isplit(v);
            self.b.ins().store(Self::fl(), lo, a, off);
            self.b.ins().store(Self::fl(), hi, a, off + 8);
        } else {
            self.b.ins().store(Self::fl(), v, a, off);
        }
    }
    /// the edge of bit 0 from (oa, ob) to (na, nb) (I64): 2 for a posedge,
    /// 4 for a negedge, 0 for none. Changes that do not last report the
    /// edges of the values in between (Kernel::jit_changed), which the
    /// interpreter, assigning one by one, wakes edge-sensitive waiters on
    fn edge_bits(&mut self, oa: Value, ob: Option<Value>, na: Value, nb: Option<Value>, w: u32) -> Value {
        // (code of a bit: a | b << 1; index old * 4 + new)
        let (mut pos, mut neg) = (0i64, 0i64);
        for o in 0..4u32 {
            for n in 0..4u32 {
                let bit = |c: u32| (c & 1 != 0, c & 2 != 0);
                if crate::sim::is_posedge(bit(o), bit(n)) {
                    pos |= 1 << (o * 4 + n);
                }
                if crate::sim::is_negedge(bit(o), bit(n)) {
                    neg |= 1 << (o * 4 + n);
                }
            }
        }
        let code = |cg: &mut Self, a: Value, b: Option<Value>| {
            let c = cg.lsb(a, w);
            match b {
                Some(b) => {
                    let x = cg.lsb(b, w);
                    let x = cg.b.ins().ishl_imm_u(x, 1);
                    cg.b.ins().bor(c, x)
                }
                None => c,
            }
        };
        let o = code(self, oa, ob);
        let n = code(self, na, nb);
        let o4 = self.b.ins().ishl_imm_u(o, 2);
        let i = self.b.ins().bor(o4, n);
        let pt = self.c(pos);
        let p = self.b.ins().ushr(pt, i);
        let p = self.b.ins().band_imm_u(p, 1);
        let nt = self.c(neg);
        let q = self.b.ins().ushr(nt, i);
        let q = self.b.ins().band_imm_u(q, 1);
        let p = self.b.ins().ishl_imm_u(p, 1);
        let q = self.b.ins().ishl_imm_u(q, 2);
        self.b.ins().bor(p, q)
    }
    fn lsb(&mut self, v: Value, w: u32) -> Value {
        let v = if w > 64 { self.b.ins().ireduce(I64, v) } else { v };
        self.b.ins().band_imm_u(v, 1)
    }
    /// shift left by a signed 64-bit amount (right for negative), 0 when out of range;
    /// x has the type of width w
    fn shift(&mut self, x: Value, o: Value, w: u32) -> Value {
        let bits = Self::bits(w) as i64;
        let neg = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, o, 0);
        let no = self.b.ins().ineg(o);
        let amt = self.b.ins().select(neg, no, o);
        let l = self.b.ins().ishl(x, amt);
        let r = self.b.ins().ushr(x, amt);
        let res = self.b.ins().select(neg, r, l);
        let big = self.b.ins().icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, amt, bits);
        let z = self.cw(w, 0);
        self.b.ins().select(big, z, res)
    }

    // ---------------------------------------------------------- 4-state helpers

    /// variable v has a b plane in compiled code
    fn has_b(&self, v: VarId) -> bool {
        self.four && !self.d.vars[v as usize].two_state
    }
    /// byte offset of the b plane in a slab element of width w
    fn boff(w: u32) -> i32 {
        if w > 64 {
            16
        } else {
            8
        }
    }
    /// the b plane of p as a value
    fn bval(&mut self, p: P, w: u32) -> Value {
        match p.b {
            Some(b) => b,
            None => self.cw(w, 0),
        }
    }
    /// flag (i8): p has x/z bits; None if statically not
    fn xf(&mut self, p: P, w: u32) -> Option<Value> {
        match p.b {
            Some(b) => Some(self.nzf(b, w)),
            None => None,
        }
    }
    /// x | y where None is a static zero
    fn orf(&mut self, x: Option<Value>, y: Option<Value>) -> Option<Value> {
        match (x, y) {
            (Some(x), Some(y)) => Some(self.b.ins().bor(x, y)),
            (x, None) => x,
            (None, y) => y,
        }
    }
    fn or_o(&mut self, x: Value, y: Option<Value>) -> Value {
        match y {
            Some(y) => self.b.ins().bor(x, y),
            None => x,
        }
    }
    /// x & !y
    fn andn_o(&mut self, x: Value, y: Option<Value>) -> Value {
        match y {
            Some(y) => self.b.ins().band_not(x, y),
            None => x,
        }
    }
    /// p, or all x where the flag f (i8) is set
    fn poison(&mut self, p: P, f: Option<Value>, w: u32) -> P {
        match f {
            None => p,
            Some(f) => {
                let m = self.cw(w, mkw(w));
                let a = self.b.ins().select(f, m, p.a);
                let pb = self.bval(p, w);
                let b = self.b.ins().select(f, m, pb);
                P { a, b: Some(b) }
            }
        }
    }
    fn fitp(&mut self, p: P, from: u32, to: u32, signed: bool) -> P {
        let a = self.fit(p.a, from, to, signed);
        let b = match p.b {
            Some(b) => Some(self.fit(b, from, to, signed)),
            None => None,
        };
        P { a, b }
    }
    /// apply a plane-wise operation to both planes
    /// `$__tagget(u, k, names, line, file)` / `$__tagchk(...)`: member `k` of
    /// the tagged union value `u` (the bits below the tag) or 1, after a
    /// check of the tag in the most significant bits; a mismatch reports the
    /// run-time error (rt_tagerr), and the simulation ends after this step
    fn tag_access(&mut self, e: &Expr, args: &[Expr], w: u32) -> P {
        let n = match &args[2].k {
            EK::Const(v) => val::to_str(args[2].w, v).split(',').count(),
            _ => 1,
        };
        let tagw = if n <= 1 { 0 } else { usize::BITS - (n - 1).leading_zeros() };
        let k = match &args[1].k {
            EK::Const(v) => v.lo() as i64,
            _ => 0,
        };
        let bw = args[0].w;
        let x = self.e(&args[0]);
        if tagw > 0 && tagw <= bw {
            let t = self.planes(x, |cg, v| {
                let v = cg.shr_c(v, bw - tagw);
                let v = cg.retype(v, bw, tagw);
                cg.mask(v, tagw)
            });
            let bad = self.b.ins().icmp_imm_s(IntCC::NotEqual, t.a, k);
            let (bad, unk) = match t.b {
                Some(b) => {
                    let f = self.nzf(b, tagw);
                    (self.b.ins().bor(bad, f), Some(self.b2i(f)))
                }
                None => (bad, None),
            };
            let (err, cont) = (self.block(), self.block());
            self.b.ins().brif(bad, err, &[], cont, &[]);
            self.b.switch_to_block(err);
            let ep = self.c(e as *const Expr as i64);
            let unk = unk.unwrap_or_else(|| self.c(0));
            let body = self.c(self.body);
            self.b.ins().call(self.h.tagerr, &[self.ctx, ep, t.a, unk, body]);
            self.b.ins().jump(cont, &[]);
            self.b.switch_to_block(cont);
        }
        if matches!(&e.k, EK::Sys(n, _) if n == "$__tagchk") {
            return P::known(self.c(1));
        }
        self.planes(x, |cg, v| {
            let v = cg.retype(v, bw, w);
            cg.mask(v, w)
        })
    }

    fn planes(&mut self, p: P, f: impl Fn(&mut Self, Value) -> Value) -> P {
        let a = f(self, p.a);
        let b = match p.b {
            Some(b) => Some(f(self, b)),
            None => None,
        };
        P { a, b }
    }
    /// x/z bits become 0 (stores into 2-state variables)
    fn strip(&mut self, p: P) -> P {
        P::known(self.andn_o(p.a, p.b))
    }
    fn select_p(&mut self, c: Value, x: P, y: P, w: u32) -> P {
        let a = self.b.ins().select(c, x.a, y.a);
        let b = if x.b.is_none() && y.b.is_none() {
            None
        } else {
            let (xb, yb) = (self.bval(x, w), self.bval(y, w));
            Some(self.b.ins().select(c, xb, yb))
        };
        P { a, b }
    }
    /// 1-bit result from flags (i8): `may1` = not known 0, `unk` = x (implies may1)
    fn tri(&mut self, may1: Value, unk: Option<Value>) -> P {
        let a = self.b2i(may1);
        let b = match unk {
            Some(u) => Some(self.b2i(u)),
            None => None,
        };
        P { a, b }
    }
    /// logical value of p (width w): 1, 0 or x
    fn truth_tri(&mut self, p: P, w: u32) -> P {
        let t = self.andn_o(p.a, p.b);
        let one = self.nzf(t, w);
        match p.b {
            None => self.tri(one, None),
            Some(b) => {
                let anyb = self.nzf(b, w);
                let may1 = self.b.ins().bor(one, anyb);
                let unk = self.b.ins().band_not(anyb, one);
                self.tri(may1, Some(unk))
            }
        }
    }
    /// a value that is nonzero iff p (width w) is true (x/z is not true)
    fn truth_p(&mut self, p: P, w: u32) -> Value {
        let t = self.andn_o(p.a, p.b);
        if w > 64 {
            self.nz(t, w)
        } else {
            t
        }
    }
    fn truth(&mut self, e: &Expr) -> Value {
        let p = self.e(e);
        self.truth_p(p, e.w)
    }
    /// logical negation of a 1-bit value (x stays x)
    fn not1(&mut self, p: P) -> P {
        let t = self.b.ins().bxor_imm_u(p.a, 1);
        let a = self.or_o(t, p.b);
        P { a, b: p.b }
    }
    fn and_p(&mut self, x: P, y: P) -> P {
        if x.b.is_none() && y.b.is_none() {
            return P::known(self.b.ins().band(x.a, y.a));
        }
        // not known 0 in both; unknown unless both known 1
        let ox = self.or_o(x.a, x.b);
        let oy = self.or_o(y.a, y.b);
        let a = self.b.ins().band(ox, oy);
        let ub = self.orf(x.b, y.b).unwrap();
        let b = self.b.ins().band(a, ub);
        P { a, b: Some(b) }
    }
    fn or_p(&mut self, x: P, y: P) -> P {
        if x.b.is_none() && y.b.is_none() {
            return P::known(self.b.ins().bor(x.a, y.a));
        }
        // not known 0 in either; unknown unless one is known 1
        let nx = self.andn_o(x.a, x.b);
        let ny = self.andn_o(y.a, y.b);
        let one = self.b.ins().bor(nx, ny);
        let ox = self.or_o(x.a, x.b);
        let oy = self.or_o(y.a, y.b);
        let a = self.b.ins().bor(ox, oy);
        let b = self.b.ins().band_not(a, one);
        P { a, b: Some(b) }
    }
    fn xor_p(&mut self, x: P, y: P, w: u32, inv: bool) -> P {
        let t = self.b.ins().bxor(x.a, y.a);
        let t = if inv {
            let n = self.b.ins().bnot(t);
            self.mask(n, w)
        } else {
            t
        };
        match self.orf(x.b, y.b) {
            None => P::known(t),
            Some(u) => P { a: self.b.ins().bor(t, u), b: Some(u) },
        }
    }
    fn not_p(&mut self, x: P, w: u32) -> P {
        let n = self.b.ins().bnot(x.a);
        let n = self.or_o(n, x.b);
        let a = self.mask(n, w);
        P { a, b: x.b }
    }
    /// ?: with an unknown condition: bits known and equal in both arms are kept, others are x
    fn merge_x(&mut self, x: P, y: P) -> P {
        let d = self.b.ins().bxor(x.a, y.a);
        let db = match (x.b, y.b) {
            (Some(p), Some(q)) => Some(self.b.ins().bxor(p, q)),
            (p, None) => p,
            (None, q) => q,
        };
        let n = self.or_o(d, db);
        let n = self.or_o(n, x.b);
        let a = self.b.ins().bor(x.a, n);
        P { a, b: Some(n) }
    }
    /// ==? (y's x/z bits are wildcards): 1-bit result
    fn weq_p(&mut self, x: P, y: P, w: u32) -> P {
        let t = self.b.ins().bxor(x.a, y.a);
        let t = self.andn_o(t, x.b);
        let t = self.andn_o(t, y.b);
        let may1 = if w > 64 {
            let z = self.cw(w, 0);
            self.b.ins().icmp(IntCC::Equal, t, z)
        } else {
            self.b.ins().icmp_imm_s(IntCC::Equal, t, 0)
        };
        let unk = match x.b {
            None => None,
            Some(xb) => {
                let u = self.andn_o(xb, y.b);
                let uf = self.nzf(u, w);
                Some(self.b.ins().band(may1, uf))
            }
        };
        self.tri(may1, unk)
    }

    /// value of a promoted element
    fn use_promo(&mut self, key: (VarId, u32)) -> P {
        let pr = self.promoted[&key];
        let a = self.b.use_var(pr.0);
        let b = match pr.1 {
            Some(v) if !self.known.contains(&key) => Some(self.b.use_var(v)),
            _ => None,
        };
        P { a, b }
    }
    /// assign a promoted element (p has no b plane if the variable has none)
    fn def_promo(&mut self, key: (VarId, u32), p: P) {
        if let Some(&dv) = self.dirty.get(&key) {
            let w = self.d.vars[key.0 as usize].w;
            let cur = self.use_promo(key);
            let mut ch = self.b.ins().icmp(IntCC::NotEqual, cur.a, p.a);
            if self.promoted[&key].1.is_some() && (cur.b.is_some() || p.b.is_some()) {
                let (ob, nb) = (self.bval(cur, w), self.bval(p, w));
                let c2 = self.b.ins().icmp(IntCC::NotEqual, ob, nb);
                ch = self.b.ins().bor(ch, c2);
            }
            let mut ch = self.b.ins().uextend(I64, ch);
            let ob = if self.promoted[&key].1.is_some() { cur.b } else { None };
            let nb = if self.promoted[&key].1.is_some() { p.b } else { None };
            let e = self.edge_bits(cur.a, ob, p.a, nb, w);
            ch = self.b.ins().bor(ch, e);
            if let Some(&fv) = self.fresh.get(&key) {
                let f = self.b.use_var(fv);
                let z = self.c(0);
                ch = self.b.ins().select(f, ch, z);
                let one = self.c(1);
                self.b.def_var(fv, one);
            }
            let old = self.b.use_var(dv);
            let n = self.b.ins().bor(old, ch);
            self.b.def_var(dv, n);
        }
        self.def_promo_raw(key, p)
    }
    /// assign a promoted element without tracking changes (see Cg::dirty)
    fn def_promo_raw(&mut self, key: (VarId, u32), p: P) {
        let pr = self.promoted[&key];
        self.b.def_var(pr.0, p.a);
        if self.known.contains(&key) && p.b.is_some() {
            // the fast version assumed this element stays known
            self.unknown.push((key, self.unit_fast));
        }
        if let Some(v) = pr.1 {
            let w = self.d.vars[key.0 as usize].w;
            let b = self.bval(p, w);
            self.b.def_var(v, b);
        }
    }
    /// merge v into promoted element key under mask m
    fn merge_promo(&mut self, key: (VarId, u32), m: Value, v: P) {
        let vw = self.d.vars[key.0 as usize].w;
        let cur = self.use_promo(key);
        let m = self.mask(m, vw);
        let va = self.b.ins().band(v.a, m);
        let a = self.merge(cur.a, m, va, vw);
        let b = if cur.b.is_none() && v.b.is_none() {
            None
        } else {
            let (cb, vb) = (self.bval(cur, vw), self.bval(v, vw));
            let vb = self.b.ins().band(vb, m);
            Some(self.merge(cb, m, vb, vw))
        };
        self.def_promo(key, P { a, b });
    }
    /// load the element of v at address ad
    fn load_p(&mut self, v: VarId, ad: Value) -> P {
        let w = self.d.vars[v as usize].w;
        let a = self.load_w(w, ad, 0);
        let b = if self.has_b(v) { Some(self.load_w(w, ad, Self::boff(w))) } else { None };
        P { a, b }
    }
    /// constant value (x/z bits become 0 in 2-state code)
    fn konst(&mut self, v: &val::V, w: u32) -> P {
        let a = ((v.a_word(1) as u128) << 64 | v.a_word(0) as u128) as i128 & mkw(w);
        let b = ((v.b_word(1) as u128) << 64 | v.b_word(0) as u128) as i128 & mkw(w);
        if !self.four {
            return P::known(self.cw(w, a & !b));
        }
        let av = self.cw(w, a);
        let bv = if b != 0 { Some(self.cw(w, b)) } else { None };
        P { a: av, b: bv }
    }

    // ---------------------------------------------------------- expressions

    fn to_i64(&mut self, e: &Expr) -> (Value, Option<Value>) {
        let p = self.e(e);
        let v = if e.s { self.sext(p.a, e.w) } else { p.a };
        let f = self.xf(p, e.w);
        (v, f)
    }
    /// (in range and known, element offset) of an array index list
    fn elem_off(&mut self, v: VarId, idx: &[Expr]) -> (Value, Value) {
        let dims = self.d.vars[v as usize].udims.clone();
        let mut off = self.c(0);
        let mut ok: Option<Value> = None;
        for (k, (l, r)) in dims.iter().enumerate() {
            let size = ((l - r).unsigned_abs() + 1) as i64;
            let lo = *l.min(r);
            let (i, xf) = self.to_i64(&idx[k]);
            let rel = self.b.ins().iadd_imm_s(i, -lo);
            let mut inb = self.b.ins().icmp_imm_s(IntCC::UnsignedLessThan, rel, size);
            if let Some(f) = xf {
                inb = self.b.ins().band_not(inb, f);
            }
            ok = Some(match ok {
                None => inb,
                Some(o) => self.b.ins().band(o, inb),
            });
            let t = self.b.ins().imul_imm_s(off, size);
            off = self.b.ins().iadd(t, rel);
        }
        let ok = ok.unwrap_or_else(|| self.b.ins().icmp_imm_s(IntCC::Equal, off, 0));
        let z = self.c(0);
        let off = self.b.ins().select(ok, off, z);
        (ok, off)
    }
    /// bit offset of a slice and whether its index is unknown
    fn slice_off(&mut self, idx: Option<&Expr>, mul: i64, c: i64) -> (Value, Option<Value>) {
        match idx {
            None => (self.c(c), None),
            Some(i) => {
                let (iv, f) = self.to_i64(i);
                let t = if mul == 1 { iv } else { self.b.ins().imul_imm_s(iv, mul) };
                (self.b.ins().iadd_imm_s(t, c), f)
            }
        }
    }
    fn read_var(&mut self, v: VarId) -> P {
        if self.promoted.contains_key(&(v, 0)) {
            return self.use_promo((v, 0));
        }
        let a = self.word_addr(v, None);
        self.load_p(v, a)
    }

    fn e(&mut self, e: &Expr) -> P {
        let w = e.w;
        match &e.k {
            EK::Const(v) => self.konst(v, w),
            EK::Var(v) => self.read_var(*v),
            EK::Elem(v, idx) => {
                let vw = self.d.vars[*v as usize].w;
                if let Some(k) = const_elem(self.d, *v, idx) {
                    if self.promoted.contains_key(&(*v, k)) {
                        let x = self.use_promo((*v, k));
                        return self.fitp(x, vw, w, false);
                    }
                }
                let (ok, off) = self.elem_off(*v, idx);
                let ad = self.word_addr(*v, Some(off));
                let x = self.load_p(*v, ad);
                // out of range or unknown index: x (0 for 2-state variables)
                let x = match x.b {
                    Some(xb) => {
                        let m = self.cw(vw, mkw(vw));
                        let a = self.b.ins().select(ok, x.a, m);
                        let b = self.b.ins().select(ok, xb, m);
                        P { a, b: Some(b) }
                    }
                    None => {
                        let z = self.cw(vw, 0);
                        P::known(self.b.ins().select(ok, x.a, z))
                    }
                };
                self.fitp(x, vw, w, false)
            }
            EK::Slice { base, idx, mul, c } => {
                // shift in a type that holds both the base and the slice
                let bw0 = base.w;
                let bw = bw0.max(w);
                let bv = self.e(base);
                let bv = self.fitp(bv, bw0, bw, false);
                let bits = Self::bits(bw) as i64;
                let (t, valid, f) = match idx {
                    None => {
                        let c = *c;
                        let t = self.planes(bv, |cg, x| {
                            if c >= bits || c <= -bits {
                                cg.cw(bw, 0)
                            } else if c >= 0 {
                                cg.shr_c(x, c as u32)
                            } else {
                                cg.shl_c(x, (-c) as u32)
                            }
                        });
                        (t, None, None)
                    }
                    Some(i) => {
                        let (o, f) = self.slice_off(Some(i), *mul, *c);
                        let no = self.b.ins().ineg(o);
                        let t = self.planes(bv, |cg, x| cg.shift(x, no, bw));
                        // bits that come from inside the base
                        let valid = if self.four {
                            let m = self.cw(bw, mkw(bw0));
                            Some(self.shift(m, no, bw))
                        } else {
                            None
                        };
                        (t, valid, f)
                    }
                };
                // change type to the slice width
                let t = self.planes(t, |cg, x| {
                    let x = cg.retype(x, bw, w);
                    cg.mask(x, w)
                });
                // bits outside the base read as x
                let oor = if !self.four {
                    None
                } else if let Some(vm) = valid {
                    let vm = self.retype(vm, bw, w);
                    let m = self.cw(w, mkw(w));
                    Some(self.b.ins().band_not(m, vm))
                } else {
                    let m = oor_mask(w, bw0, *c);
                    if m != 0 {
                        Some(self.cw(w, m))
                    } else {
                        None
                    }
                };
                let t = match oor {
                    Some(o) => {
                        let a = self.b.ins().bor(t.a, o);
                        let b = self.or_o(o, t.b);
                        P { a, b: Some(b) }
                    }
                    None => t,
                };
                self.poison(t, f, w)
            }
            EK::Un(op, a) => {
                let av = self.e(a);
                let aw = a.w;
                match op {
                    UOp::Neg => {
                        let t = self.b.ins().ineg(av.a);
                        let t = self.mask(t, w);
                        let f = self.xf(av, aw);
                        self.poison(P::known(t), f, w)
                    }
                    UOp::Not => self.not_p(av, w),
                    UOp::RAnd | UOp::RNand => {
                        // 0 if a bit is known 0, else x if a bit is unknown
                        let o = self.or_o(av.a, av.b);
                        let m = self.cw(aw, mkw(aw));
                        let may1 = self.b.ins().icmp(IntCC::Equal, o, m);
                        let unk = match av.b {
                            Some(b) => {
                                let anyb = self.nzf(b, aw);
                                Some(self.b.ins().band(may1, anyb))
                            }
                            None => None,
                        };
                        let r = self.tri(may1, unk);
                        if *op == UOp::RNand {
                            self.not1(r)
                        } else {
                            r
                        }
                    }
                    UOp::ROr => self.truth_tri(av, aw),
                    UOp::RNor | UOp::LNot => {
                        let t = self.truth_tri(av, aw);
                        self.not1(t)
                    }
                    UOp::RXor | UOp::RXnor => {
                        let t = self.popc(av.a, aw);
                        let t = self.b.ins().band_imm_u(t, 1);
                        let t = if *op == UOp::RXnor { self.b.ins().bxor_imm_u(t, 1) } else { t };
                        let f = self.xf(av, aw);
                        self.poison(P::known(t), f, 1)
                    }
                }
            }
            EK::Bin(op, a, bb) => self.bin(*op, e, a, bb),
            EK::Cond(c, t, f) => {
                if has_call(t) || has_call(f) {
                    return self.cond_branch(e, c, t, f);
                }
                let cp = self.e(c);
                let tv = self.e(t);
                let tv = self.fitp(tv, t.w, w, false);
                let fv = self.e(f);
                let fv = self.fitp(fv, f.w, w, false);
                match cp.b {
                    None => {
                        let cv = self.truth_p(cp, c.w);
                        self.select_p(cv, tv, fv, w)
                    }
                    Some(_) => {
                        let ct = self.truth_tri(cp, c.w);
                        let sel = self.select_p(ct.a, tv, fv, w);
                        let m = self.merge_x(tv, fv);
                        self.select_p(ct.b.unwrap(), m, sel, w)
                    }
                }
            }
            EK::Concat(parts) => {
                let mut acc = P::known(self.cw(w, 0));
                for p in parts {
                    let pv = self.e(p);
                    let pv = self.fitp(pv, p.w, w, false);
                    acc = self.planes(acc, |cg, x| if p.w >= Self::bits(w) { cg.cw(w, 0) } else { cg.shl_c(x, p.w) });
                    let a = self.b.ins().bor(acc.a, pv.a);
                    let b = match (acc.b, pv.b) {
                        (Some(x), Some(y)) => Some(self.b.ins().bor(x, y)),
                        (x, None) => x,
                        (None, y) => y,
                    };
                    acc = P { a, b };
                }
                acc
            }
            EK::Repl(n, a) => {
                let av = self.e(a);
                let av = self.fitp(av, a.w, w, false);
                let aw = a.w;
                self.planes(av, |cg, x| {
                    let mut acc = cg.cw(w, 0);
                    for _ in 0..*n {
                        let t = if aw >= Self::bits(w) { cg.cw(w, 0) } else { cg.shl_c(acc, aw) };
                        acc = cg.b.ins().bor(t, x);
                    }
                    acc
                })
            }
            EK::Ext(a) => {
                let av = self.e(a);
                self.fitp(av, a.w, w, e.s)
            }
            EK::Inside(a, items) => {
                let av = self.e(a);
                let mut acc: Option<P> = None;
                for it in items {
                    let m = self.inside_item(av, a, it);
                    acc = Some(match acc {
                        None => m,
                        Some(x) => self.or_p(x, m),
                    });
                }
                acc.unwrap_or_else(|| P::known(self.c(0)))
            }
            EK::Sys(n, args) => match n.as_str() {
                "$__tagget" | "$__tagchk" => self.tag_access(e, args, w),
                "$time" | "$stime" => {
                    let t = self.b.ins().load(I64, Self::fl(), self.ctx, OFF_TIME);
                    let t = self.fit(t, 64, w, false);
                    P::known(self.mask(t, w))
                }
                "$__2state" => {
                    let x = self.e(&args[0]);
                    let x = self.strip(x);
                    self.fitp(x, args[0].w, w, false)
                }
                "$isunknown" => {
                    let x = self.e(&args[0]);
                    match self.xf(x, args[0].w) {
                        Some(f) => P::known(self.b2i(f)),
                        None => P::known(self.c(0)),
                    }
                }
                "$countones" => {
                    let x = self.e(&args[0]);
                    let k = self.andn_o(x.a, x.b);
                    let p = self.b.ins().popcnt(k);
                    P::known(self.fit(p, 64, w, false))
                }
                "$onehot" | "$onehot0" => {
                    // count the bits that are 1 (not x or z), as $countbits(e, '1)
                    let x = self.e(&args[0]);
                    let k = self.andn_o(x.a, x.b);
                    let p = self.b.ins().popcnt(k);
                    let cc = if n == "$onehot" { IntCC::Equal } else { IntCC::UnsignedLessThanOrEqual };
                    let t = self.b.ins().icmp_imm_s(cc, p, 1);
                    P::known(self.b2i(t))
                }
                "$clog2" => {
                    let xp = self.e(&args[0]);
                    let x = xp.a;
                    let x1 = self.b.ins().iadd_imm_s(x, -1);
                    let lz = self.b.ins().clz(x1);
                    let c64 = self.c(64);
                    let r = self.b.ins().isub(c64, lz);
                    let small = self.b.ins().icmp_imm_s(IntCC::UnsignedLessThanOrEqual, x, 1);
                    let z = self.c(0);
                    let r = self.b.ins().select(small, z, r);
                    let r = self.fit(r, 64, w, false);
                    let f = self.xf(xp, args[0].w);
                    self.poison(P::known(r), f, w)
                }
                _ => unreachable!(),
            },
            EK::Call(f, _) if dpi_interp(self.d, *f) => {
                // the interpreter evaluates the call (it stores the result
                // in the function's result variable, which stays in the slab)
                self.flush_promoted();
                let p = self.c(e as *const Expr as i64 | 1);
                self.b.ins().call(self.h.exec, &[self.ctx, p]);
                self.load_promoted();
                match self.d.funcs[*f as usize].ret {
                    Some(r) => {
                        let rw = self.d.vars[r as usize].w;
                        let x = self.read_var(r);
                        self.fitp(x, rw, w, false)
                    }
                    None => P::known(self.cw(w, 0)),
                }
            }
            EK::Call(f, args) => {
                let d = self.d;
                let func = &d.funcs[*f as usize];
                let ins: Vec<VarId> = func.args.iter().map(|a| a.1).collect();
                // all arguments first: one may call the same function
                let mut vals = Vec::with_capacity(args.len());
                for (k, x) in args.iter().enumerate() {
                    let v = self.e(x);
                    if let Some(&var) = ins.get(k) {
                        let vw = self.d.vars[var as usize].w;
                        vals.push((var, self.fitp(v, x.w, vw, x.s)));
                    }
                }
                for (var, v) in vals {
                    self.set_local(var, v);
                }
                // automatic functions start with fresh locals
                if func.automatic {
                    for &l in &func.locals {
                        let var = &d.vars[l as usize];
                        let init = self.konst(&var.init, var.w);
                        self.set_local(l, init);
                    }
                }
                let end = self.block();
                self.rets.push(end);
                let saved = std::mem::take(&mut self.loops);
                let body = &self.d.funcs[*f as usize].body;
                self.s(body);
                self.loops = saved;
                self.rets.pop();
                self.b.ins().jump(end, &[]);
                self.b.switch_to_block(end);
                match self.d.funcs[*f as usize].ret {
                    Some(r) => {
                        let rw = self.d.vars[r as usize].w;
                        let x = self.read_var(r);
                        self.fitp(x, rw, w, false)
                    }
                    None => P::known(self.cw(w, 0)),
                }
            }
            _ => unreachable!(),
        }
    }

    /// set a function argument or local (no change notification)
    fn set_local(&mut self, var: VarId, v: P) {
        let vw = self.d.vars[var as usize].w;
        let v = if self.has_b(var) { v } else { self.strip(v) };
        if self.promoted.contains_key(&(var, 0)) {
            self.def_promo((var, 0), v);
        } else {
            let a = self.word_addr(var, None);
            self.store_w(vw, v.a, a, 0);
            let b = self.bval(v, vw);
            self.store_w(vw, b, a, Self::boff(vw));
        }
    }

    /// ?: whose arms call functions: evaluate only the selected arm (both when the condition is unknown)
    fn cond_branch(&mut self, e: &Expr, c: &Expr, t: &Expr, f: &Expr) -> P {
        let w = e.w;
        let cp = self.e(c);
        let ct = self.truth_tri(cp, c.w);
        let (bt, bf, join) = (self.block(), self.block(), self.block());
        self.b.append_block_param(join, ty(w));
        self.b.append_block_param(join, ty(w));
        match ct.b {
            None => {
                self.b.ins().brif(ct.a, bt, &[], bf, &[]);
            }
            Some(u) => {
                let (bu, chk) = (self.block(), self.block());
                self.b.ins().brif(u, bu, &[], chk, &[]);
                self.b.switch_to_block(bu);
                let tv = self.e(t);
                let tv = self.fitp(tv, t.w, w, false);
                let fv = self.e(f);
                let fv = self.fitp(fv, f.w, w, false);
                let m = self.merge_x(tv, fv);
                let mb = self.bval(m, w);
                self.b.ins().jump(join, &[m.a.into(), mb.into()]);
                self.b.switch_to_block(chk);
                self.b.ins().brif(ct.a, bt, &[], bf, &[]);
            }
        }
        for (blk, x) in [(bt, t), (bf, f)] {
            self.b.switch_to_block(blk);
            let v = self.e(x);
            let v = self.fitp(v, x.w, w, false);
            let vb = self.bval(v, w);
            self.b.ins().jump(join, &[v.a.into(), vb.into()]);
        }
        self.b.switch_to_block(join);
        let ps = self.b.block_params(join).to_vec();
        P { a: ps[0], b: if self.four { Some(ps[1]) } else { None } }
    }

    /// &&, ||, -> whose right operand calls a function: short-circuit evaluation
    fn logic_sc(&mut self, op: BOp, a: &Expr, bb: &Expr) -> P {
        let ap = self.e(a);
        let x = self.truth_tri(ap, a.w);
        let (skip, cont, join) = (self.block(), self.block(), self.block());
        self.b.append_block_param(join, I64);
        self.b.append_block_param(join, I64);
        let (cond, sv) = match op {
            // known 0 / known 1 / known 0 decides the result
            BOp::LAnd => (self.b.ins().icmp_imm_s(IntCC::Equal, x.a, 0), 0),
            BOp::LOr => {
                let t = self.andn_o(x.a, x.b);
                (self.b.ins().icmp_imm_s(IntCC::NotEqual, t, 0), 1)
            }
            _ => (self.b.ins().icmp_imm_s(IntCC::Equal, x.a, 0), 1),
        };
        self.b.ins().brif(cond, skip, &[], cont, &[]);
        self.b.switch_to_block(skip);
        let (s1, s0) = (self.c(sv), self.c(0));
        self.b.ins().jump(join, &[s1.into(), s0.into()]);
        self.b.switch_to_block(cont);
        let bp = self.e(bb);
        let y = self.truth_tri(bp, bb.w);
        let r = match op {
            BOp::LAnd => self.and_p(x, y),
            BOp::LOr => self.or_p(x, y),
            _ => {
                let nx = self.not1(x);
                self.or_p(nx, y)
            }
        };
        let rb = self.bval(r, 1);
        self.b.ins().jump(join, &[r.a.into(), rb.into()]);
        self.b.switch_to_block(join);
        let ps = self.b.block_params(join).to_vec();
        P { a: ps[0], b: if self.four { Some(ps[1]) } else { None } }
    }

    fn bin(&mut self, op: BOp, e: &Expr, a: &Expr, bb: &Expr) -> P {
        let w = e.w;
        if matches!(op, BOp::LAnd | BOp::LOr | BOp::Impl) && has_call(bb) {
            return self.logic_sc(op, a, bb);
        }
        let av = self.e(a);
        let bv = self.e(bb);
        let (aw, bw) = (a.w, bb.w);
        // any x/z bit in an operand
        let fa = self.xf(av, aw);
        let fb = self.xf(bv, bw);
        match op {
            BOp::Add | BOp::Sub | BOp::Mul => {
                let x = self.fit(av.a, aw, w, false);
                let y = self.fit(bv.a, bw, w, false);
                let t = match op {
                    BOp::Add => self.b.ins().iadd(x, y),
                    BOp::Sub => self.b.ins().isub(x, y),
                    _ => self.b.ins().imul(x, y),
                };
                let t = self.mask(t, w);
                let f = self.orf(fa, fb);
                self.poison(P::known(t), f, w)
            }
            BOp::And | BOp::Or | BOp::Xor | BOp::Xnor => {
                let x = self.fitp(av, aw, w, false);
                let y = self.fitp(bv, bw, w, false);
                match op {
                    BOp::And => self.and_p(x, y),
                    BOp::Or => self.or_p(x, y),
                    BOp::Xor => self.xor_p(x, y, w, false),
                    _ => self.xor_p(x, y, w, true),
                }
            }
            BOp::Div | BOp::Mod => {
                let (av, bv) = (av.a, bv.a);
                let zero = self.b.ins().icmp_imm_s(IntCC::Equal, bv, 0);
                let one = self.c(1);
                let dv = self.b.ins().select(zero, one, bv);
                let r = if e.s {
                    let x = self.sext(av, w);
                    let y = self.sext(dv, w);
                    // avoid the MIN / -1 trap: x / -1 = -x, x % -1 = 0
                    let m1 = self.b.ins().icmp_imm_s(IntCC::Equal, y, -1);
                    let y1 = self.b.ins().select(m1, one, y);
                    let q = if op == BOp::Div { self.b.ins().sdiv(x, y1) } else { self.b.ins().srem(x, y1) };
                    let alt = if op == BOp::Div { self.b.ins().ineg(x) } else { self.c(0) };
                    self.b.ins().select(m1, alt, q)
                } else if op == BOp::Div {
                    self.b.ins().udiv(av, dv)
                } else {
                    self.b.ins().urem(av, dv)
                };
                let r = self.mask(r, w);
                let z = self.c(0);
                let r = self.b.ins().select(zero, z, r);
                // division by zero gives x
                let f = self.orf(fa, fb);
                let f = if self.four { self.orf(f, Some(zero)) } else { f };
                self.poison(P::known(r), f, w)
            }
            BOp::Pow => {
                let ww = self.c(w as i64);
                let fl = self.c((a.s as i64) | ((bb.s as i64) << 1) | ((bw as i64) << 8));
                let call = self.b.ins().call(self.h.pow, &[av.a, bv.a, ww, fl]);
                let r = self.b.inst_results(call)[0];
                let mut f = self.orf(fa, fb);
                if self.four && bb.s {
                    // 0 ** negative is x
                    let sb = self.sext(bv.a, bw);
                    let neg = self.b.ins().icmp_imm_s(IntCC::SignedLessThan, sb, 0);
                    let za = self.b.ins().icmp_imm_s(IntCC::Equal, av.a, 0);
                    let t = self.b.ins().band(neg, za);
                    f = self.orf(f, Some(t));
                }
                self.poison(P::known(r), f, w)
            }
            BOp::Shl | BOp::Ashl | BOp::Shr | BOp::Ashr => {
                let x = self.fitp(av, aw, w, false);
                // shift amount as u64, saturated
                let bv = bv.a;
                let amt = if bw > 64 {
                    let hi = self.shr_c(bv, 64);
                    let hi = self.b.ins().ireduce(I64, hi);
                    let lo = self.b.ins().ireduce(I64, bv);
                    let big = self.b.ins().icmp_imm_s(IntCC::NotEqual, hi, 0);
                    let m = self.c(-1);
                    self.b.ins().select(big, m, lo)
                } else {
                    bv
                };
                let r = if op == BOp::Ashr && e.s {
                    let bits = Self::bits(w) as i64;
                    let big = self.b.ins().icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, amt, bits - 1);
                    let cm = self.c(bits - 1);
                    let n = self.b.ins().select(big, cm, amt);
                    self.planes(x, |cg, v| {
                        let xs = cg.sext(v, w);
                        let t = cg.b.ins().sshr(xs, n);
                        cg.mask(t, w)
                    })
                } else {
                    let big = self.b.ins().icmp_imm_s(IntCC::UnsignedGreaterThanOrEqual, amt, w as i64);
                    let right = matches!(op, BOp::Shr | BOp::Ashr);
                    self.planes(x, |cg, v| {
                        let t = if right { cg.b.ins().ushr(v, amt) } else { cg.b.ins().ishl(v, amt) };
                        let t = cg.mask(t, w);
                        let z = cg.cw(w, 0);
                        cg.b.ins().select(big, z, t)
                    })
                };
                // unknown shift amount: all x
                self.poison(r, fb, w)
            }
            BOp::Eq | BOp::Ceq | BOp::Weq | BOp::Ne | BOp::Cne | BOp::Wne | BOp::Lt | BOp::Le | BOp::Gt | BOp::Ge => {
                let ow = aw.max(bw);
                let os = a.s && bb.s;
                let x = self.fitp(av, aw, ow, os);
                let y = self.fitp(bv, bw, ow, os);
                match op {
                    BOp::Eq | BOp::Ne => {
                        let r = match self.orf(x.b, y.b) {
                            None => {
                                let t = self.b.ins().icmp(IntCC::Equal, x.a, y.a);
                                self.tri(t, None)
                            }
                            Some(ub) => {
                                // a known differing bit decides 0; otherwise x/z bits make it x
                                let d = self.b.ins().bxor(x.a, y.a);
                                let d = self.b.ins().band_not(d, ub);
                                let z = self.cw(ow, 0);
                                let may1 = self.b.ins().icmp(IntCC::Equal, d, z);
                                let anyb = self.nzf(ub, ow);
                                let unk = self.b.ins().band(may1, anyb);
                                self.tri(may1, Some(unk))
                            }
                        };
                        if op == BOp::Ne {
                            self.not1(r)
                        } else {
                            r
                        }
                    }
                    BOp::Ceq | BOp::Cne => {
                        let cc = if op == BOp::Ceq { IntCC::Equal } else { IntCC::NotEqual };
                        let t = self.b.ins().icmp(cc, x.a, y.a);
                        let t = if x.b.is_some() || y.b.is_some() {
                            let (xb, yb) = (self.bval(x, ow), self.bval(y, ow));
                            let t2 = self.b.ins().icmp(cc, xb, yb);
                            if op == BOp::Ceq {
                                self.b.ins().band(t, t2)
                            } else {
                                self.b.ins().bor(t, t2)
                            }
                        } else {
                            t
                        };
                        P::known(self.b2i(t))
                    }
                    BOp::Weq | BOp::Wne => {
                        let r = self.weq_p(x, y, ow);
                        if op == BOp::Wne {
                            self.not1(r)
                        } else {
                            r
                        }
                    }
                    _ => {
                        let (mut xa, mut ya) = (x.a, y.a);
                        if os {
                            xa = self.sext(xa, ow);
                            ya = self.sext(ya, ow);
                        }
                        let (sc, uc) = match op {
                            BOp::Lt => (IntCC::SignedLessThan, IntCC::UnsignedLessThan),
                            BOp::Le => (IntCC::SignedLessThanOrEqual, IntCC::UnsignedLessThanOrEqual),
                            BOp::Gt => (IntCC::SignedGreaterThan, IntCC::UnsignedGreaterThan),
                            _ => (IntCC::SignedGreaterThanOrEqual, IntCC::UnsignedGreaterThanOrEqual),
                        };
                        let r = self.b.ins().icmp(if os { sc } else { uc }, xa, ya);
                        let r = self.b2i(r);
                        let f = self.orf(fa, fb);
                        self.poison(P::known(r), f, 1)
                    }
                }
            }
            BOp::LAnd | BOp::LOr | BOp::Impl | BOp::Equiv => {
                let x = self.truth_tri(av, aw);
                let y = self.truth_tri(bv, bw);
                match op {
                    BOp::LAnd => self.and_p(x, y),
                    BOp::LOr => self.or_p(x, y),
                    BOp::Impl => {
                        let nx = self.not1(x);
                        self.or_p(nx, y)
                    }
                    _ => self.xor_p(x, y, 1, true),
                }
            }
        }
    }

    /// does `sv` (the value of `sel`) match an `inside` item: 1-bit result
    fn inside_item(&mut self, sv: P, sel: &Expr, it: &InsideItem) -> P {
        match it {
            InsideItem::Val(x) => {
                // ==? with the item's x/z bits as wildcards (also in 2-state code)
                let y = match &x.k {
                    EK::Const(v) => {
                        let (ya, yb) = (v.a_word(0) & val::mask(x.w), v.b_word(0) & val::mask(x.w));
                        let a = self.c(ya as i64);
                        let b = if yb != 0 { Some(self.c(yb as i64)) } else { None };
                        P { a, b }
                    }
                    _ => self.e(x),
                };
                self.weq_p(sv, y, 64)
            }
            InsideItem::Range(lo, hi) => {
                let s = sel.s && lo.s && hi.s;
                let ww = sel.w.max(lo.w).max(hi.w);
                let l = self.e(lo);
                let h = self.e(hi);
                let (x, la, ha) = if s {
                    let x = self.sext(sv.a, ww);
                    let la = self.sext(l.a, ww);
                    let ha = self.sext(h.a, ww);
                    (x, la, ha)
                } else {
                    (sv.a, l.a, h.a)
                };
                let lt = if s { IntCC::SignedLessThan } else { IntCC::UnsignedLessThan };
                let below = self.b.ins().icmp(lt, x, la);
                let above = self.b.ins().icmp(lt, ha, x);
                let fx = self.xf(sv, sel.w);
                let fl = self.xf(l, lo.w);
                let fh = self.xf(h, hi.w);
                let u1 = self.orf(fx, fl);
                let u2 = self.orf(fh, fx);
                match self.orf(u1, u2) {
                    None => {
                        let out = self.b.ins().bor(below, above);
                        let may1 = self.b.ins().bxor_imm_u(out, 1);
                        self.tri(may1, None)
                    }
                    Some(u) => {
                        // a comparison with unknown operands is unknown, not false
                        let k1 = self.andn_o(below, u1);
                        let k2 = self.andn_o(above, u2);
                        let out = self.b.ins().bor(k1, k2);
                        let may1 = self.b.ins().bxor_imm_u(out, 1);
                        let unk = self.b.ins().band(may1, u);
                        self.tri(may1, Some(unk))
                    }
                }
            }
        }
    }

    /// does the case selector `sv` match item `x`: i64 0/1.
    /// kind: 0 = case (===), 1 = casez (z wild), 2 = casex (x and z wild), 3 = case inside (==?)
    fn match_val(&mut self, sv: P, x: &Expr, kind: u8) -> Value {
        let y = match &x.k {
            EK::Const(v) => {
                // constant item (x/z bits are wildcards also in 2-state code)
                let (ya, yb) = (v.a_word(0) & val::mask(x.w), v.b_word(0) & val::mask(x.w));
                match sv.b {
                    None => {
                        let dc = match kind {
                            1 => yb & !ya,
                            2 | 3 => yb,
                            _ => 0,
                        };
                        if yb & !dc != 0 {
                            return self.c(0);
                        }
                        let t = self.b.ins().band_imm_u(sv.a, !dc as i64);
                        let r = self.b.ins().icmp_imm_s(IntCC::Equal, t, (ya & !dc) as i64);
                        return self.b2i(r);
                    }
                    Some(_) => {
                        let a = self.c(ya as i64);
                        let b = if yb != 0 { Some(self.c(yb as i64)) } else { None };
                        P { a, b }
                    }
                }
            }
            _ => self.e(x),
        };
        let d = self.b.ins().bxor(sv.a, y.a);
        let t = match kind {
            0 => {
                let db = match (sv.b, y.b) {
                    (Some(p), Some(q)) => Some(self.b.ins().bxor(p, q)),
                    (p, None) => p,
                    (None, q) => q,
                };
                self.or_o(d, db)
            }
            1 => {
                let db = match (sv.b, y.b) {
                    (Some(p), Some(q)) => Some(self.b.ins().bxor(p, q)),
                    (p, None) => p,
                    (None, q) => q,
                };
                let t = self.or_o(d, db);
                let zs = match sv.b {
                    Some(b) => Some(self.b.ins().band_not(b, sv.a)),
                    None => None,
                };
                let zy = match y.b {
                    Some(b) => Some(self.b.ins().band_not(b, y.a)),
                    None => None,
                };
                let dc = self.orf(zs, zy);
                self.andn_o(t, dc)
            }
            2 => {
                let t = self.andn_o(d, sv.b);
                self.andn_o(t, y.b)
            }
            _ => {
                let t = self.or_o(d, sv.b);
                self.andn_o(t, y.b)
            }
        };
        let r = self.b.ins().icmp_imm_s(IntCC::Equal, t, 0);
        self.b2i(r)
    }

    // ---------------------------------------------------------- stores

    fn lv_width(&self, l: &LV) -> u32 {
        match l {
            LV::Var(v) | LV::Elem(v, _) => self.d.vars[*v as usize].w,
            LV::Slice { w, .. } => *w,
            LV::Concat(p) => p.iter().map(|x| x.1).sum(),
            LV::CElem(..) | LV::Prop(..) => unreachable!("container element in compiled code"),
        }
    }

    /// store value v of width vw into l
    fn store(&mut self, l: &LV, v: P, vw: u32, nba: bool) {
        let lw = self.lv_width(l);
        let v = self.fitp(v, vw, lw, false);
        match l {
            LV::Concat(parts) => {
                let mut pos = lw;
                for (pl, pw) in parts {
                    pos -= pw;
                    let t = if pos > 0 { self.planes(v, |cg, x| cg.shr_c(x, pos)) } else { v };
                    let t = self.fitp(t, lw, *pw, false);
                    self.store(pl, t, *pw, nba);
                }
            }
            _ => {
                let m = self.cw(lw, -1);
                self.store_masked(l, m, v, nba)
            }
        }
    }

    /// merge v into cur under mask m
    fn merge(&mut self, cur: Value, m: Value, v: Value, w: u32) -> Value {
        if w <= 64 && self.iconst_of(m).map_or(false, |c| (c as u64) & val::mask(w) == val::mask(w)) {
            return v;
        }
        let kept = self.b.ins().band_not(cur, m);
        self.b.ins().bor(kept, v)
    }

    /// masked store: m and v have the type of the target's width
    fn store_masked(&mut self, l: &LV, m: Value, v: P, nba: bool) {
        match l {
            LV::Var(x) => self.write(*x, None, m, v, nba),
            LV::Elem(x, idx) => {
                if !nba {
                    if let Some(k) = const_elem(self.d, *x, idx) {
                        if self.promoted.contains_key(&(*x, k)) {
                            let v = if self.has_b(*x) { v } else { self.strip(v) };
                            self.merge_promo((*x, k), m, v);
                            return;
                        }
                    }
                }
                // out-of-range or unknown index: the write is dropped
                let (ok, off) = self.elem_off(*x, idx);
                let (then, cont) = (self.block(), self.block());
                self.b.ins().brif(ok, then, &[], cont, &[]);
                self.b.switch_to_block(then);
                self.write(*x, Some(off), m, v, nba);
                self.b.ins().jump(cont, &[]);
                self.b.switch_to_block(cont);
            }
            LV::Slice { base, idx, mul, c, w, bw } => {
                let (o, f) = self.slice_off(idx.as_ref(), *mul, *c);
                // shift in a type that holds both the slice and the base
                let (w, bw) = (*w, *bw);
                let sw = w.max(bw);
                let m = self.mask(m, w);
                let m = self.fit(m, w, sw, false);
                let v = self.fitp(v, w, sw, false);
                let m = self.shift(m, o, sw);
                let m = self.fit(m, sw, bw, false);
                let m = self.mask(m, bw);
                let v = self.planes(v, |cg, x| cg.shift(x, o, sw));
                let v = self.fitp(v, sw, bw, false);
                match f {
                    None => self.store_masked(base, m, v, nba),
                    Some(f) => {
                        // unknown index: the write is dropped
                        let (then, cont) = (self.block(), self.block());
                        self.b.ins().brif(f, cont, &[], then, &[]);
                        self.b.switch_to_block(then);
                        self.store_masked(base, m, v, nba);
                        self.b.ins().jump(cont, &[]);
                        self.b.switch_to_block(cont);
                    }
                }
            }
            LV::Concat(_) => {
                let w = self.lv_width(l);
                self.store(l, v, w, nba)
            }
            LV::CElem(..) | LV::Prop(..) => unreachable!("container element in compiled code"),
        }
    }

    /// masked write of element `off` (None = scalar) of variable x
    fn write(&mut self, x: VarId, off: Option<Value>, m: Value, v: P, nba: bool) {
        let vw = self.d.vars[x as usize].w;
        let hb = self.has_b(x);
        let v = if hb { v } else { self.strip(v) };
        if !nba && off.is_none() && self.promoted.contains_key(&(x, 0)) {
            self.merge_promo((x, 0), m, v);
            return;
        }
        let full = vw <= 64 && self.iconst_of(m).map_or(false, |c| (c as u64) & val::mask(vw) == val::mask(vw));
        let m = self.mask(m, vw);
        let va = self.b.ins().band(v.a, m);
        let vb = if hb {
            let b = self.bval(v, vw);
            Some(self.b.ins().band(b, m))
        } else {
            None
        };
        let xv = self.c(x as i64);
        let offv = match off {
            Some(o) => o,
            None => self.c(0),
        };
        if nba && (!self.in_ff || off.is_some()) {
            let bv = match vb {
                Some(b) => b,
                None => self.c(0),
            };
            let h = if self.in_ff { self.h.log } else { self.h.nba };
            self.b.ins().call(h, &[self.ctx, xv, offv, m, va, bv]);
            return;
        }
        if nba {
            // scalar in a clock domain: the shadow collects the written bits
            // (value and mask); the commit merges them into the variable
            let sh = self.b.ins().iadd_imm_s(self.shadow, self.slots[&x] * SHADOW_STRIDE);
            if self.ginputs.contains_key(&x) || self.nba_multi[x as usize] {
                self.nba_dirty(x, sh, m, va, vb);
            }
            if full {
                // whole-variable write: the shadow takes the value as is
                self.store_w(vw, va, sh, 0);
                if let Some(vb) = vb {
                    self.store_w(vw, vb, sh, SH_B);
                }
                // (the commit of a variable only ever assigned whole ignores the mask)
                if !self.full_nba[x as usize] {
                    self.store_w(vw, m, sh, SH_M);
                }
            } else {
                // bits outside the mask are stale until the first write
                let valid = self.b.ins().load(I64, Self::fl(), sh, SH_VALID);
                let z = self.cw(vw, 0);
                let shm = self.load_w(vw, sh, SH_M);
                let shm = self.b.ins().select(valid, shm, z);
                let sha = self.load_w(vw, sh, 0);
                let na = self.merge(sha, m, va, vw);
                self.store_w(vw, na, sh, 0);
                if let Some(vb) = vb {
                    let shb = self.load_w(vw, sh, SH_B);
                    let nb = self.merge(shb, m, vb, vw);
                    self.store_w(vw, nb, sh, SH_B);
                }
                let nm = self.b.ins().bor(shm, m);
                self.store_w(vw, nm, sh, SH_M);
            }
            let one = self.c(1);
            self.b.ins().store(Self::fl(), one, sh, SH_VALID);
            return;
        }
        self.slab_write(x, off, offv, m, va, vb)
    }

    /// a non-blocking assignment to the shadow slot `sh` of an input of a
    /// guarded body (see Cg::dirty), or of a variable assigned with <= more
    /// than once (Gen::nba_multi): the slot's dirty word notes whether it
    /// changes the value the variable would have if the assignments so far
    /// were committed (the interpreter commits them one by one, waking
    /// readers on each change)
    fn nba_dirty(&mut self, x: VarId, sh: Value, m: Value, va: Value, vb: Option<Value>) {
        let vw = self.d.vars[x as usize].w;
        // (only while some reader has not been woken: bit 3 of the flags; or
        // for a variable assigned more than once, while it is observed)
        let f = self.b.ins().uload8(I64, Self::fl(), self.flags, x as i32);
        let t = self.b.ins().band_imm_u(f, if self.nba_multi[x as usize] { self.fmask | 8 } else { 8 });
        let (track, done) = (self.block(), self.block());
        self.b.ins().brif(t, track, &[], done, &[]);
        self.b.switch_to_block(track);
        let valid = self.b.ins().load(I64, Self::fl(), sh, SH_VALID);
        let z = self.cw(vw, 0);
        let shm = if self.full_nba[x as usize] { self.cw(vw, -1) } else { self.load_w(vw, sh, SH_M) };
        let shm = self.b.ins().select(valid, shm, z);
        let ad = self.word_addr(x, None);
        let oa = self.load_w(vw, ad, 0);
        // (shadow bits outside its mask are stale)
        let sa = self.load_w(vw, sh, 0);
        let sa = self.b.ins().band(sa, shm);
        let pa = self.merge(oa, shm, sa, vw);
        let na = self.merge(pa, m, va, vw);
        let mut ch = self.b.ins().icmp(IntCC::NotEqual, pa, na);
        let bb = if let Some(vb) = vb {
            let ob = self.load_w(vw, ad, Self::boff(vw));
            let sb = self.load_w(vw, sh, SH_B);
            let sb = self.b.ins().band(sb, shm);
            let pb = self.merge(ob, shm, sb, vw);
            let nb = self.merge(pb, m, vb, vw);
            let c2 = self.b.ins().icmp(IntCC::NotEqual, pb, nb);
            ch = self.b.ins().bor(ch, c2);
            Some((pb, nb))
        } else {
            None
        };
        let ch = self.b.ins().uextend(I64, ch);
        let e = self.edge_bits(pa, bb.map(|x| x.0), na, bb.map(|x| x.1), vw);
        let ch = self.b.ins().bor(ch, e);
        let old = self.b.ins().load(I64, Self::fl(), sh, SH_DIRTY);
        let n = self.b.ins().bor(old, ch);
        self.b.ins().store(Self::fl(), n, sh, SH_DIRTY);
        self.b.ins().jump(done, &[]);
        self.b.switch_to_block(done);
    }

    /// blocking masked write to the slab with change detection and notification;
    /// `vb` is the b plane for variables that have one (None: 2-state, the
    /// kernel keeps the b plane zero)
    fn slab_write(&mut self, x: VarId, off: Option<Value>, offv: Value, m: Value, va: Value, vb: Option<Value>) {
        self.slab_write_d(x, off, offv, m, va, vb, None)
    }

    /// slab_write; `dirty` (I64): notify even if the value is unchanged (see Cg::dirty)
    #[allow(clippy::too_many_arguments)]
    fn slab_write_d(&mut self, x: VarId, off: Option<Value>, offv: Value, m: Value, va: Value, vb: Option<Value>, dirty: Option<Value>) {
        let vw = self.d.vars[x as usize].w;
        let xv = self.c(x as i64);
        let a = self.word_addr(x, off);
        let oa = self.load_w(vw, a, 0);
        let na = self.merge(oa, m, va, vw);
        let bb = match vb {
            Some(vb) => {
                let ob = self.load_w(vw, a, Self::boff(vw));
                let nb = self.merge(ob, m, vb, vw);
                Some((ob, nb))
            }
            None => None,
        };
        let f = self.b.ins().uload8(I64, Self::fl(), self.flags, x as i32);
        // (bit 3: an input of a settled process not yet woken, see jit_started)
        let t = self.b.ins().band_imm_u(f, self.fmask | 8);
        let (watched, notify, cont) = (self.block(), self.block(), self.block());
        // unobserved variable (the common case): plain store
        // (the stores also keep the new value computed here: in a branch
        // Cranelift may compute it, and what it depends on, again in each arm)
        self.store_w(vw, na, a, 0);
        if let Some((_, nb)) = bb {
            self.store_w(vw, nb, a, Self::boff(vw));
        }
        self.b.ins().brif(t, watched, &[], cont, &[]);
        self.b.switch_to_block(watched);
        let mut ch = self.b.ins().icmp(IntCC::NotEqual, na, oa);
        if let Some((ob, nb)) = bb {
            let c2 = self.b.ins().icmp(IntCC::NotEqual, nb, ob);
            ch = self.b.ins().bor(ch, c2);
        }
        if let Some(dv) = dirty {
            let ch64 = self.b.ins().uextend(I64, ch);
            ch = self.b.ins().bor(ch64, dv);
        }
        self.b.ins().brif(ch, notify, &[], cont, &[]);
        self.b.switch_to_block(notify);
        let mut old2 = self.lsb(oa, vw);
        let mut new2 = self.lsb(na, vw);
        if let Some((ob, nb)) = bb {
            let o = self.lsb(ob, vw);
            let o = self.b.ins().ishl_imm_u(o, 1);
            old2 = self.b.ins().bor(old2, o);
            let n = self.lsb(nb, vw);
            let n = self.b.ins().ishl_imm_u(n, 1);
            new2 = self.b.ins().bor(new2, n);
        }
        if let Some(dv) = dirty {
            // (edges of the bit 0 values in between: see edge_bits)
            let e = self.b.ins().band_imm_u(dv, 6);
            let e = self.b.ins().ishl_imm_u(e, 1);
            new2 = self.b.ins().bor(new2, e);
        }
        self.b.ins().call(self.h.changed, &[self.ctx, xv, offv, old2, new2]);
        self.b.ins().jump(cont, &[]);
        self.b.switch_to_block(cont);
    }

    /// straight-line code assigning only promoted scalars with expressions
    /// that have no side effects and no control flow
    fn selectable(&self, s: &Stmt) -> bool {
        fn pure(e: &Expr) -> bool {
            match &e.k {
                EK::Const(_) | EK::Var(_) => true,
                EK::Elem(_, l) | EK::Concat(l) => l.iter().all(pure),
                EK::Slice { base, idx, .. } => pure(base) && idx.as_ref().map_or(true, |i| pure(i)),
                EK::Un(_, a) | EK::Ext(a) | EK::Repl(_, a) => pure(a),
                EK::Bin(op, a, b) => !matches!(op, BOp::Pow) && pure(a) && pure(b),
                EK::Cond(a, b, c) => pure(a) && pure(b) && pure(c),
                _ => false,
            }
        }
        fn lv_ok(cg: &Cg, l: &LV) -> bool {
            match l {
                LV::Var(v) => cg.promoted.contains_key(&(*v, 0)),
                LV::Elem(v, i) => const_elem(cg.d, *v, i).map_or(false, |k| cg.promoted.contains_key(&(*v, k))),
                // an unknown index drops the write: control flow
                LV::Slice { base, idx, .. } => lv_ok(cg, base) && idx.as_ref().map_or(true, |i| pure(i) && (!cg.four || i.is_const())),
                _ => false,
            }
        }
        match s {
            Stmt::Null => true,
            Stmt::Line(_, x) => self.selectable(x),
            Stmt::Block(_, l) => l.len() <= 8 && l.iter().all(|x| self.selectable(x)),
            Stmt::Assign(l, e) => lv_ok(self, l) && pure(e),
            _ => false,
        }
    }

    fn assigned(&self, s: &Stmt, out: &mut Vec<(VarId, u32)>) {
        let d = self.d;
        fn lv(d: &Design, l: &LV, out: &mut Vec<(VarId, u32)>) {
            match l {
                LV::Var(v) => out.push((*v, 0)),
                LV::Elem(v, i) => {
                    if let Some(k) = const_elem(d, *v, i) {
                        out.push((*v, k))
                    }
                }
                LV::Slice { base, .. } => lv(d, base, out),
                _ => {}
            }
        }
        match s {
            Stmt::Line(_, x) => self.assigned(x, out),
            Stmt::Block(_, l) => l.iter().for_each(|x| self.assigned(x, out)),
            Stmt::Assign(l, _) => lv(d, l, out),
            _ => {}
        }
    }

    fn load_promoted(&mut self) {
        let mut l: Vec<(VarId, u32)> = self.promoted.keys().copied().collect();
        l.sort_unstable();
        for (v, k) in l {
            if self.wfirst.contains(&(v, k)) {
                let w = self.d.vars[v as usize].w;
                // (never read before it is assigned: any value will do, and a
                // known one keeps the fast version valid)
                let z = self.cw(w, 0);
                let b = if self.known.contains(&(v, k)) { None } else { Some(z) };
                self.def_promo_raw((v, k), P { a: z, b });
                continue;
            }
            let off = if self.d.vars[v as usize].is_array() { Some(self.c(k as i64)) } else { None };
            let a = self.word_addr(v, off);
            let x = if self.known.contains(&(v, k)) {
                let w = self.d.vars[v as usize].w;
                P::known(self.load_w(w, a, 0))
            } else {
                self.load_p(v, a)
            };
            self.def_promo_raw((v, k), x);
        }
        let z = self.c(0);
        for dv in self.dirty.values() {
            self.b.def_var(*dv, z);
        }
        let one = self.c(1);
        let l: Vec<((VarId, u32), Variable)> = self.fresh.iter().map(|(k, v)| (*k, *v)).collect();
        for (k, fv) in l {
            self.b.def_var(fv, if self.wfirst.contains(&k) { z } else { one });
        }
    }

    fn flush_promoted(&mut self) {
        let l: Vec<(VarId, u32)> = self.written.iter().filter(|v| self.promoted.contains_key(v)).copied().collect();
        for (v, k) in l {
            let w = self.d.vars[v as usize].w;
            let mut x = self.use_promo((v, k));
            // (the b plane of an element known since entry is still zero in the slab)
            let kept = self.unit_fast && self.known.contains(&(v, k)) && !self.wfirst.contains(&(v, k));
            if x.b.is_none() && self.has_b(v) && !kept {
                x.b = Some(self.cw(w, 0));
            }
            let z = self.c(k as i64);
            let m = self.cw(w, -1);
            let off = if self.d.vars[v as usize].is_array() { Some(z) } else { None };
            let dirty = self.dirty.get(&(v, k)).map(|dv| self.b.use_var(*dv));
            self.slab_write_d(v, off, z, m, x.a, x.b, dirty);
        }
    }

    // ---------------------------------------------------------- statements

    /// the body of a process
    fn body_s(&mut self, s: &Stmt) {
        self.body = s as *const Stmt as i64;
        self.s(s);
    }

    fn s(&mut self, s: &Stmt) {
        // the body of an always @* that runs only once woken (see jit_started)
        if let Some(&(at, pi)) = self.guards.get(&(s as *const Stmt)) {
            let at = self.c(at);
            let f = self.b.ins().uload8(I64, Self::fl(), at, 0);
            let (check, start, run, end) = (self.block(), self.block(), self.block(), self.block());
            self.b.ins().brif(f, run, &[], check, &[]);
            self.b.switch_to_block(check);
            // (an input an earlier body of this unit changed is still only in
            // its promoted SSA variable, which reports the change at the end
            // of the unit: see Cg::dirty)
            let d = self.d;
            let sens = d.procs[pi].sens.as_deref().unwrap_or(&[]);
            let mut l: Vec<((VarId, u32), Variable)> = self.dirty.iter().filter(|(k, _)| sens.iter().any(|x| x.var == k.0 && x.elem.map_or(true, |e| e == k.1))).map(|(k, v)| (*k, *v)).collect();
            l.sort_unstable_by_key(|x| x.0);
            let mut ch = self.c(0);
            for (_, dv) in l {
                let x = self.b.use_var(dv);
                ch = self.b.ins().bor(ch, x);
            }
            self.b.ins().brif(ch, start, &[], end, &[]);
            self.b.switch_to_block(start);
            let p = self.c(pi as i64);
            self.b.ins().call(self.h.start, &[self.ctx, p]);
            self.b.ins().jump(run, &[]);
            self.b.switch_to_block(run);
            self.s_body(s);
            self.b.ins().jump(end, &[]);
            self.b.switch_to_block(end);
            return;
        }
        self.s_body(s)
    }

    /// At the start of a loop iteration: leave the compiled function if the
    /// simulation is to end (see interrupt.rs). Promoted variables are not
    /// written back: they keep the values they had when the function was
    /// entered or last called the interpreter.
    fn poll(&mut self) {
        let at = self.c(crate::interrupt::flag_addr() as i64);
        // (atomic: Cranelift must not reuse the value of an earlier load)
        let f = self.b.ins().atomic_load(I32, Self::fl(), at);
        let (leave, cont) = (self.block(), self.block());
        self.b.set_cold_block(leave);
        self.b.ins().brif(f, leave, &[], cont, &[]);
        self.b.switch_to_block(leave);
        let loc = self.c((self.line.file as i64) << 32 | self.line.line as i64);
        self.b.ins().call(self.h.leave, &[self.ctx, loc]);
        self.b.ins().return_(&[]);
        self.b.switch_to_block(cont);
    }

    fn s_body(&mut self, s: &Stmt) {
        match s {
            Stmt::Block(_, l) => {
                for x in l {
                    self.s(x)
                }
            }
            Stmt::Line(l, x) => {
                self.line = *l;
                self.s(x)
            }
            Stmt::Null => {}
            Stmt::Assign(l, e) => {
                let v = self.e(e);
                self.store(l, v, e.w, false)
            }
            Stmt::Nba(l, e, _) => {
                let v = self.e(e);
                self.store(l, v, e.w, true)
            }
            Stmt::If(c, a, b) if self.selectable(a) && self.selectable(b) => {
                // if-conversion: evaluate both arms, select per assigned variable
                let cv = self.truth(c);
                let mut vars = Vec::new();
                self.assigned(a, &mut vars);
                self.assigned(b, &mut vars);
                vars.sort_unstable();
                vars.dedup();
                let old: Vec<P> = vars.iter().map(|v| self.use_promo(*v)).collect();
                // (change flags: of the arm taken)
                let dvs: Vec<Variable> = vars.iter().filter_map(|v| self.dirty.get(v).copied()).chain(vars.iter().filter_map(|v| self.fresh.get(v).copied())).collect();
                let d0: Vec<Value> = dvs.iter().map(|dv| self.b.use_var(*dv)).collect();
                self.s(a);
                let tv: Vec<P> = vars.iter().map(|v| self.use_promo(*v)).collect();
                let da: Vec<Value> = dvs.iter().map(|dv| self.b.use_var(*dv)).collect();
                for (v, o) in vars.iter().zip(&old) {
                    self.def_promo_raw(*v, *o);
                }
                for (dv, x) in dvs.iter().zip(&d0) {
                    self.b.def_var(*dv, *x);
                }
                self.s(b);
                for (k, v) in vars.iter().enumerate() {
                    let fv = self.use_promo(*v);
                    let w = self.d.vars[v.0 as usize].w;
                    let x = self.select_p(cv, tv[k], fv, w);
                    self.def_promo_raw(*v, x);
                }
                for (dv, x) in dvs.iter().zip(&da) {
                    let fx = self.b.use_var(*dv);
                    let n = self.b.ins().select(cv, *x, fx);
                    self.b.def_var(*dv, n);
                }
            }
            Stmt::If(c, a, b) => {
                let cv = self.truth(c);
                let (bt, bf, bj) = (self.block(), self.block(), self.block());
                self.b.ins().brif(cv, bt, &[], bf, &[]);
                self.b.switch_to_block(bt);
                self.s(a);
                self.b.ins().jump(bj, &[]);
                self.b.switch_to_block(bf);
                self.s(b);
                self.b.ins().jump(bj, &[]);
                self.b.switch_to_block(bj);
            }
            Stmt::Case(kind, sel, items, def) => {
                let sv = self.e(sel);
                let end = self.block();
                let k = match kind {
                    CaseKind::Case => 0,
                    CaseKind::Casez => 1,
                    CaseKind::Casex => 2,
                    CaseKind::Inside => 3,
                };
                for (labels, body) in items {
                    let mut c = self.c(0);
                    for it in labels {
                        let m = match it {
                            InsideItem::Val(x) => self.match_val(sv, x, k),
                            r => {
                                let t = self.inside_item(sv, sel, r);
                                self.andn_o(t.a, t.b)
                            }
                        };
                        c = self.b.ins().bor(c, m);
                    }
                    let (hit, next) = (self.block(), self.block());
                    self.b.ins().brif(c, hit, &[], next, &[]);
                    self.b.switch_to_block(hit);
                    self.s(body);
                    self.b.ins().jump(end, &[]);
                    self.b.switch_to_block(next);
                }
                self.s(def);
                self.b.ins().jump(end, &[]);
                self.b.switch_to_block(end);
            }
            Stmt::For(init, c, step, body) => {
                if let Some(n) = unroll_count(self.d, init, c.as_ref(), step, body) {
                    // constant trip count: the body once per iteration, with
                    // the loop variable a constant in each copy
                    self.s(init);
                    let exit = self.block();
                    for _ in 0..n {
                        let cont = self.block();
                        self.loops.push((cont, exit));
                        self.s(body);
                        self.loops.pop();
                        self.b.ins().jump(cont, &[]);
                        self.b.switch_to_block(cont);
                        self.s(step);
                    }
                    self.b.ins().jump(exit, &[]);
                    self.b.switch_to_block(exit);
                    return;
                }
                self.s(init);
                let (head, bb, cont, exit) = (self.block(), self.block(), self.block(), self.block());
                self.b.ins().jump(head, &[]);
                self.b.switch_to_block(head);
                match c {
                    Some(c) => {
                        let cv = self.truth(c);
                        self.b.ins().brif(cv, bb, &[], exit, &[]);
                    }
                    None => {
                        self.b.ins().jump(bb, &[]);
                    }
                }
                self.b.switch_to_block(bb);
                self.poll();
                self.loops.push((cont, exit));
                self.s(body);
                self.loops.pop();
                self.b.ins().jump(cont, &[]);
                self.b.switch_to_block(cont);
                self.s(step);
                self.b.ins().jump(head, &[]);
                self.b.switch_to_block(exit);
            }
            Stmt::While(c, body) => {
                let (head, bb, exit) = (self.block(), self.block(), self.block());
                self.b.ins().jump(head, &[]);
                self.b.switch_to_block(head);
                let cv = self.truth(c);
                self.b.ins().brif(cv, bb, &[], exit, &[]);
                self.b.switch_to_block(bb);
                self.poll();
                self.loops.push((head, exit));
                self.s(body);
                self.loops.pop();
                self.b.ins().jump(head, &[]);
                self.b.switch_to_block(exit);
            }
            Stmt::DoWhile(body, c) => {
                let (bb, cont, exit) = (self.block(), self.block(), self.block());
                self.b.ins().jump(bb, &[]);
                self.b.switch_to_block(bb);
                self.poll();
                self.loops.push((cont, exit));
                self.s(body);
                self.loops.pop();
                self.b.ins().jump(cont, &[]);
                self.b.switch_to_block(cont);
                let cv = self.truth(c);
                self.b.ins().brif(cv, bb, &[], exit, &[]);
                self.b.switch_to_block(exit);
            }
            Stmt::Repeat(n, body) => {
                let slot = self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 8, 3));
                let (nv, f) = self.to_i64(n);
                // an unknown count runs the body zero times
                let nv = match f {
                    Some(f) => {
                        let z = self.c(0);
                        self.b.ins().select(f, z, nv)
                    }
                    None => nv,
                };
                self.b.ins().stack_store(I64, nv, slot, 0);
                let (head, bb, cont, exit) = (self.block(), self.block(), self.block(), self.block());
                self.b.ins().jump(head, &[]);
                self.b.switch_to_block(head);
                let k = self.b.ins().stack_load(I64, I64, slot, 0);
                let more = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThan, k, 0);
                self.b.ins().brif(more, bb, &[], exit, &[]);
                self.b.switch_to_block(bb);
                self.poll();
                self.loops.push((cont, exit));
                self.s(body);
                self.loops.pop();
                self.b.ins().jump(cont, &[]);
                self.b.switch_to_block(cont);
                let k = self.b.ins().stack_load(I64, I64, slot, 0);
                let k1 = self.b.ins().iadd_imm_s(k, -1);
                self.b.ins().stack_store(I64, k1, slot, 0);
                self.b.ins().jump(head, &[]);
                self.b.switch_to_block(exit);
            }
            Stmt::Break | Stmt::Continue => {
                if let Some(&(cont, exit)) = self.loops.last() {
                    let t = if matches!(s, Stmt::Break) { exit } else { cont };
                    self.b.ins().jump(t, &[]);
                    self.dead();
                }
            }
            Stmt::Return(_) => {
                if let Some(&r) = self.rets.last() {
                    self.b.ins().jump(r, &[]);
                    self.dead();
                }
            }
            Stmt::Sys(..) | Stmt::Task(..) => {
                // the interpreter sees the slab: flush promoted variables around the call
                // (a task call: of a DPI import, see Check::s)
                self.flush_promoted();
                let p = self.c(s as *const Stmt as i64);
                self.b.ins().call(self.h.exec, &[self.ctx, p]);
                self.load_promoted();
            }
            _ => unreachable!("unsupported statement in compiled process"),
        }
    }
}

// ------------------------------------------------------------------ the JIT

/// Code generation state, kept for compiling lazy entries while simulating.
struct Gen {
    d: std::rc::Rc<Design>,
    base: Vec<usize>,
    promotable: Vec<bool>,
    four: bool,
    /// rt_changed, rt_nba, rt_log, rt_exec, rt_pow, rt_lazy, rt_respec,
    /// rt_start, rt_tagerr, rt_leave
    hf: [FuncId; 10],
    fctx: FunctionBuilderContext,
    /// state of the whole-unit fast versions (see Gen::unit)
    cells: Vec<Box<[u64; 2]>>,
    /// Lazy::table
    table: *mut u64,
    /// TALOS_JIT_PERFMAP: functions defined but not yet listed in /tmp/perf-PID.map
    perfmap: Option<Vec<(FuncId, String, usize)>>,
    /// per variable: every non-blocking assignment to it (anywhere) assigns it
    /// whole, and it fits in a word: shadow slots need no mask
    full_nba: Vec<bool>,
    /// RESPEC_AFTER, or TALOS_JIT_RESPEC (testing)
    respec_after: i64,
    /// bodies of settled always @* processes that run only once woken: the
    /// address of their jit_started flag, and the process
    guards: HashMap<*const Stmt, (i64, usize)>,
    /// inputs of guarded bodies: variable, element (None: any)
    ginputs: HashMap<VarId, Vec<Option<u32>>>,
    /// Kernel::jit_flags
    flags: *const u8,
    /// per variable: a clock domain may assign it with <= more than once in
    /// one run (see path_writes): its shadow slot tracks changes (see
    /// Cg::nba_dirty), as the interpreter wakes readers on each commit
    nba_multi: Vec<bool>,
}

impl Gen {
    /// list the functions defined since the last call in /tmp/perf-PID.map (for perf)
    fn write_perfmap(&mut self, module: &JITModule) {
        use std::io::Write;
        if let Some(pm) = self.perfmap.as_mut() {
            let path = format!("/tmp/perf-{}.map", std::process::id());
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                // TALOS_JIT_PERFMAP=bin also writes each function's code to /tmp/jit-PID-NAME.bin
                let bin = std::env::var("TALOS_JIT_PERFMAP").map_or(false, |x| x == "bin");
                for (id, name, size) in pm.drain(..) {
                    let p = module.get_finalized_function(id);
                    let _ = writeln!(f, "{:x} {:x} {}", p as usize, size, name);
                    if bin {
                        let code = unsafe { std::slice::from_raw_parts(p, size) };
                        let _ = std::fs::write(format!("/tmp/jit-{}-{}.bin", std::process::id(), name), code);
                    }
                }
            }
        }
    }
}

/// A function compiled when first needed: of a process (with both versions,
/// `full`), or the general version of a unit.
struct LazyEnt {
    procs: Vec<usize>,
    /// clock domain of members (the function uses the domain's shadow slots)
    dom: Option<usize>,
    full: bool,
    /// 4-state code (in 2-state mode: see install, xproc)
    four: bool,
    /// may run with the interpreter until compiled
    interp: bool,
    /// entries without a compiled function
    count: u32,
    /// general versions of units: counter read by the generated code, and
    /// the elements of the last specialization (see Spec)
    cell: Box<[u64; 2]>,
    xprone: Option<std::collections::HashSet<(VarId, u32)>>,
    respecs: u32,
    /// samples taken (see Spec): how many times each element was unknown
    samples: HashMap<(VarId, u32), u32>,
    nsamples: u32,
}

/// Specialization of the general version of a unit (a lazy entry `li`) to
/// the elements that stay unknown. The general version runs only while some
/// promoted element of the unit has x/z bits: after reset that is usually
/// over, but some designs keep a few registers unknown for a long time (never
/// reset, or not written yet) and the whole unit would run its general code.
/// So the general version samples the promoted elements that are unknown on
/// every RESPEC_AFTER-th entry, and after SAMPLES samples it is compiled
/// again with a fast version of its own, in which only the elements unknown
/// in at least half the samples (`xprone`) carry b planes; the others are
/// checked on entry. When that check fails often (on more than one entry in
/// eight), samples taken on failures add elements the same way, up to
/// MAX_RESPEC compilations.
struct Spec {
    li: usize,
    /// counters: entries (no xprone) or failed checks, and entries (xprone)
    cell: *mut u64,
    xprone: Option<std::collections::HashSet<(VarId, u32)>>,
}

/// entries of a unit's general version before it is specialized (see Spec)
const RESPEC_AFTER: i64 = 256;
const SAMPLES: u32 = 4;
const MAX_RESPEC: u32 = 3;

/// Functions compiled when first needed. In 4-state code they are the
/// general versions of the settle pass and clock domain units (Gen::unit):
/// with all b planes zero, as usual after the first clock cycles, a
/// whole-unit fast version runs and they are never needed; and the functions
/// of the processes the kernel runs (combinational processes whose inputs
/// changed outside compiled code). The interpreter runs an entry's processes
/// the first LAZY_INTERP times (x/z lasting only while the design starts),
/// then its function is compiled. A member's non-blocking assignments then
/// wait in the domain's inbox until it commits, which is why a member that
/// assigns a variable another member also assigns with <= is never
/// interpreted.
struct Lazy {
    module: JITModule,
    gen: Gen,
    /// the kernel's mode: 4-state (not --two-state)
    four: bool,
    /// entry point of each entry, 0 until compiled (read by generated code)
    table: Box<[u64]>,
    ents: Vec<LazyEnt>,
    /// shadow slots of each clock domain
    slots: Vec<HashMap<VarId, i64>>,
    /// LAZY_INTERP, or TALOS_JIT_LAZY (testing)
    interp_limit: u32,
    time: f64,
    compiled: usize,
    timing: bool,
}

/// entries of a lazy entry the interpreter runs before its function is compiled
const LAZY_INTERP: u32 = 16;

impl Lazy {
    fn compile(&mut self, li: usize) -> Fun {
        let t = std::time::Instant::now();
        let e = &mut self.ents[li];
        // (Spec: only general versions of units)
        let spec = if e.full { None } else { Some(Spec { li, cell: e.cell.as_mut_ptr(), xprone: e.xprone.clone() }) };
        let e = &self.ents[li];
        let d = self.gen.d.clone();
        let bodies: Vec<&Stmt> = e.procs.iter().map(|&i| &d.procs[i].body).collect();
        let none = HashMap::new();
        let slots = e.dom.map_or(&none, |d| &self.slots[d]);
        self.gen.four = e.four;
        let id = self.gen.unit(&mut self.module, &if e.respecs == 0 { format!("l{}", li) } else { format!("l{}s{}", li, e.respecs) }, &bodies, &[], slots, e.dom.is_some(), &[], None, e.full, if e.full { 3 } else { 1 }, spec.as_ref()).unwrap_or_else(|e| panic!("jit: {}", e));
        self.module.finalize_definitions().unwrap_or_else(|e| panic!("jit: {}", e));
        self.gen.write_perfmap(&self.module);
        let f = self.module.get_finalized_function(id);
        self.table[li] = f as u64;
        self.time += t.elapsed().as_secs_f64();
        self.compiled += 1;
        unsafe { std::mem::transmute::<*const u8, Fun>(f) }
    }
}

impl Lazy {
    /// compile a statement of thread code (see Jit::exec)
    fn compile_stmt(&mut self, st: &Stmt, pc: usize) -> Fun {
        let t = std::time::Instant::now();
        let none = HashMap::new();
        self.gen.four = self.four;
        let id = self.gen.unit(&mut self.module, &format!("op{}", pc), &[st], &[], &none, false, &[], None, true, 3, None).unwrap_or_else(|e| panic!("jit: {}", e));
        self.module.finalize_definitions().unwrap_or_else(|e| panic!("jit: {}", e));
        self.gen.write_perfmap(&self.module);
        let f = self.module.get_finalized_function(id);
        self.time += t.elapsed().as_secs_f64();
        self.compiled += 1;
        unsafe { std::mem::transmute::<*const u8, Fun>(f) }
    }
}

impl Drop for Lazy {
    fn drop(&mut self) {
        if self.timing {
            eprintln!("jit: {} functions compiled when needed, {:.3}s", self.compiled, self.time);
        }
    }
}

struct Domain {
    /// runs all member processes
    run: Fun,
    /// commits the shadow copies of the scalars the members assign with <=
    commit: Fun,
    pending: bool,
    /// shadow copies of the scalars the members assign with <=, one slot each
    shadow: Box<[u64]>,
    /// non-blocking writes of array elements, in order
    log: Box<Vec<LogEnt>>,
    /// non-blocking assignments of members run by the interpreter (see Lazy)
    inbox: Box<Vec<Nba>>,
    /// handed back to the interpreter (a variable it writes was forced
    /// through VPI, see Jit::deopt): the kernel runs the members
    off: bool,
    /// (when off) the variables the members write
    writes: Vec<VarId>,
}

/// compiled code that writes a variable (see Jit::deopt)
#[derive(Clone, Copy, PartialEq)]
enum Unit {
    /// a process outside clock domains, run by the kernel
    Proc(usize),
    /// the settle pass
    Settle,
    /// a clock domain
    Domain(usize),
    /// a thread code statement
    Op(usize),
}

pub struct Jit {
    lazy: Box<Lazy>,
    nprocs: usize,
    first_domain: ProcId,
    /// lazy entry of each compiled process outside clock domains
    procs: Vec<Option<usize>>,
    domains: Vec<Domain>,
    /// runs the compiled acyclic combinational processes in level order
    settle: Fun,
    /// processes the kernel runs once after the first settle pass (see install)
    first_run: Vec<ProcId>,
    ctx: Box<Ctx>,
    /// thread code statements (Kernel::jit_ops), by pc: entries run by the
    /// interpreter, then the compiled function
    ops: Vec<(u32, Option<Fun>)>,
    /// the settle pass runs (not after deopt took it away)
    settle_on: bool,
    /// the processes of the settle pass
    settled: Vec<usize>,
    /// clock domains: (signal, edge) and members
    dom_key: Vec<(VarId, Edge)>,
    dom_members: Vec<Vec<usize>>,
    /// the kernel's waiters on the signals of clock domains before the JIT
    /// took the members' places (see domain_off)
    orig_waiters: HashMap<VarId, Vec<crate::sim::StaticWaiter>>,
    /// per variable, the compiled code that may write it; built at the first
    /// deopt (entries are removed once handled)
    writers: Option<HashMap<VarId, Vec<Unit>>>,
    /// per variable: written by some function or task
    fn_written: Vec<bool>,
}

impl Jit {
    fn enter(&mut self, k: &mut Kernel, fmask: u64) {
        self.ctx.slab = k.slab.as_mut_ptr();
        self.ctx.kernel = k as *mut Kernel;
        self.ctx.flags = k.jit_flags.as_ptr();
        self.ctx.fmask = fmask;
        self.ctx.time = k.time;
    }
    fn enter_domain(&mut self, k: &mut Kernel, d: usize) {
        self.enter(k, 1);
        let dom = &mut self.domains[d];
        self.ctx.shadow = dom.shadow.as_mut_ptr();
        self.ctx.log = &mut *dom.log as *mut Vec<LogEnt>;
        self.ctx.inbox = &mut *dom.inbox as *mut Vec<Nba>;
    }
}

impl Jit {
    /// after compiled code ran: a VPI force came while it ran (see
    /// Kernel::jit_force_hit)
    #[inline]
    fn after(&mut self, k: &mut Kernel) {
        crate::interrupt::compiled_left();
        if !k.jit_deopt.is_empty() || !k.jit_fix.is_empty() || !k.jit_fix_el.is_empty() {
            self.after_force(k);
        }
    }

    #[cold]
    fn after_force(&mut self, k: &mut Kernel) {
        if !k.jit_deopt.is_empty() {
            crate::sim::JitHook::deopt(self, k);
        }
        k.jit_force_fix();
    }

    /// the variables `st` may write, functions it calls included
    fn writes_of(&self, d: &Design, st: &Stmt) -> Vec<VarId> {
        let mut w = Vec::new();
        stmt_writes(st, &mut w, d);
        let mut out: Vec<VarId> = w.iter().map(|s| s.var).collect();
        // (an over-approximation: any variable it refers to that a function writes)
        out.extend(stmt_refs(d, st).into_iter().filter(|&v| self.fn_written[v as usize]));
        out.sort_unstable();
        out.dedup();
        out
    }

    /// per variable, the compiled code that may write it
    fn writers_map(&mut self, k: &Kernel) -> HashMap<VarId, Vec<Unit>> {
        let d = k.d.clone();
        self.fn_written = vec![false; d.vars.len()];
        for f in &d.funcs {
            let mut w = Vec::new();
            stmt_writes(&f.body, &mut w, &d);
            for s in w {
                self.fn_written[s.var as usize] = true;
            }
        }
        let mut m: HashMap<VarId, Vec<Unit>> = HashMap::new();
        let mut add = |vs: Vec<VarId>, u: Unit| {
            for v in vs {
                let e = m.entry(v).or_default();
                if !e.contains(&u) {
                    e.push(u);
                }
            }
        };
        for pi in 0..self.nprocs {
            if self.procs[pi].is_some() {
                add(self.writes_of(&d, &d.procs[pi].body), Unit::Proc(pi));
            }
        }
        for &pi in &self.settled {
            add(self.writes_of(&d, &d.procs[pi].body), Unit::Settle);
        }
        for (di, members) in self.dom_members.iter().enumerate() {
            for &pi in members {
                add(self.writes_of(&d, &d.procs[pi].body), Unit::Domain(di));
            }
        }
        let code = k.jit_code();
        for (pc, &on) in k.jit_ops.iter().enumerate() {
            if let (true, Op::Exec(st, _)) = (on, &code[pc]) {
                add(self.writes_of(&d, st), Unit::Op(pc));
            }
        }
        m
    }

    /// hand compiled code `u` back to the interpreter
    fn unit_off(&mut self, k: &mut Kernel, u: Unit) {
        match u {
            Unit::Proc(pi) => self.procs[pi] = None,
            Unit::Op(pc) => k.jit_ops[pc] = false,
            Unit::Domain(di) => self.domain_off(k, di),
            Unit::Settle => {
                if self.settle_on {
                    // the kernel wakes the settled processes (each
                    // compiled on its own) when their inputs change
                    self.settle_on = false;
                    for (vi, ws) in k.static_waiters.iter_mut().enumerate() {
                        for w in ws.iter_mut() {
                            if w.internal {
                                w.internal = false;
                                k.jit_flags[vi] |= 1;
                            }
                        }
                    }
                }
            }
        }
    }

    /// hand clock domain `di` back to the interpreter: its members wait on
    /// its signal again, in its place
    fn domain_off(&mut self, k: &mut Kernel, di: usize) {
        if self.domains[di].off {
            return;
        }
        let d = k.d.clone();
        let (var, edge) = self.dom_key[di];
        let members = &self.dom_members[di];
        let mine: Vec<crate::sim::StaticWaiter> = self.orig_waiters[&var].iter().filter(|w| w.edge == edge && members.contains(&(w.proc as usize))).cloned().collect();
        let me = self.first_domain + di as ProcId;
        let ws = &mut k.static_waiters[var as usize];
        if let Some(at) = ws.iter().position(|w| w.proc == me) {
            ws.splice(at..at + 1, mine);
        }
        let mut writes = Vec::new();
        for &pi in members {
            writes.extend(self.writes_of(&d, &d.procs[pi].body));
        }
        writes.sort_unstable();
        writes.dedup();
        let dom = &mut self.domains[di];
        dom.off = true;
        dom.writes = writes;
    }
}

impl crate::sim::JitHook for Jit {
    fn run(&mut self, k: &mut Kernel, p: ProcId) -> bool {
        let pi = p as usize;
        if pi < self.nprocs {
            if k.jit_started[pi] == 0 {
                k.jit_mark_started(pi);
            }
            let Some(li) = self.procs[pi] else { return false };
            let f = match self.lazy.table[li] {
                0 => {
                    let e = &mut self.lazy.ents[li];
                    e.count += 1;
                    if e.count <= self.lazy.interp_limit {
                        // the kernel interprets it
                        return false;
                    }
                    self.lazy.compile(li)
                }
                f => unsafe { std::mem::transmute::<u64, Fun>(f) },
            };
            self.enter(k, 3);
            f(&mut *self.ctx);
            self.after(k);
            true
        } else {
            let d = (p - self.first_domain) as usize;
            if self.domains[d].off {
                // (scheduled before it was handed back to the interpreter)
                for &m in &self.dom_members[d] {
                    k.jit_schedule(m as ProcId);
                }
                return true;
            }
            self.enter_domain(k, d);
            k.skip_internal = true;
            (self.domains[d].run)(&mut *self.ctx);
            k.skip_internal = false;
            if !self.domains[d].pending {
                self.domains[d].pending = true;
                k.nba.push(Nba::Jit(d as u32));
            }
            self.after(k);
            true
        }
    }

    fn deopt_all(&mut self, k: &mut Kernel) {
        if self.writers.is_none() {
            self.writers = Some(self.writers_map(k));
        }
        // (writers of nothing too: every process and clock domain)
        self.procs.iter_mut().for_each(|p| *p = None);
        k.jit_deopt = self.writers.as_ref().unwrap().keys().copied().collect();
        self.deopt(k);
        for di in 0..self.domains.len() {
            self.domain_off(k, di);
        }
    }

    fn deopt_glitch(&mut self, k: &mut Kernel, v: VarId) {
        if self.writers.is_none() {
            self.writers = Some(self.writers_map(k));
        }
        let d = k.d.clone();
        let multi = |s: &Stmt| {
            let mut n = HashMap::new();
            path_writes(s, &d, false, &mut n);
            n.iter().any(|(&(x, _), &c)| x == v && c >= 2)
        };
        let units = self.writers.as_ref().unwrap().get(&v).cloned().unwrap_or_default();
        for u in units {
            let glitchy = match u {
                Unit::Proc(pi) => multi(&d.procs[pi].body),
                Unit::Settle => self.settled.iter().any(|&pi| multi(&d.procs[pi].body)),
                Unit::Domain(di) => self.dom_members[di].iter().any(|&pi| multi(&d.procs[pi].body)),
                Unit::Op(pc) => matches!(&k.jit_code()[pc], Op::Exec(st, _) if multi(st)),
            };
            if glitchy {
                self.unit_off(k, u);
                for l in self.writers.as_mut().unwrap().values_mut() {
                    l.retain(|x| *x != u);
                }
            }
        }
    }

    /// a VPI deposit to `v`: if the settle pass writes `v`, it would write
    /// it again after the next clock edge although none of the inputs of
    /// the writer changed (the interpreter runs the writer only when an
    /// input changes), so the settled processes go back to being woken by
    /// their inputs
    fn deopt_deposit(&mut self, k: &mut Kernel, v: VarId) {
        if !self.settle_on {
            return;
        }
        if self.writers.is_none() {
            self.writers = Some(self.writers_map(k));
        }
        if self.writers.as_ref().unwrap().get(&v).is_some_and(|us| us.contains(&Unit::Settle)) {
            self.unit_off(k, Unit::Settle);
            for l in self.writers.as_mut().unwrap().values_mut() {
                l.retain(|x| *x != Unit::Settle);
            }
        }
    }

    fn deopt(&mut self, k: &mut Kernel) {
        let vars = std::mem::take(&mut k.jit_deopt);
        if self.writers.is_none() {
            self.writers = Some(self.writers_map(k));
        }
        for v in vars {
            let Some(units) = self.writers.as_mut().unwrap().remove(&v) else { continue };
            for u in units {
                self.unit_off(k, u);
            }
        }
    }

    fn commit(&mut self, k: &mut Kernel, dom: u32) {
        let d = dom as usize;
        self.domains[d].pending = false;
        if self.domains[d].off {
            // (queued before the domain was handed back to the interpreter:
            // it may write forced variables)
            k.jit_snapshot_forced(&self.domains[d].writes);
        }
        k.skip_internal = true;
        self.enter_domain(k, d);
        (self.domains[d].commit)(&mut *self.ctx);
        let log = &mut self.domains[d].log;
        if !log.is_empty() {
            for e in log.iter() {
                k.jit_write(e.var, e.off as usize, e.mask, e.a, e.b);
            }
            log.clear();
        }
        let inbox = &mut self.domains[d].inbox;
        if !inbox.is_empty() {
            k.jit_store_nba(inbox);
        }
        k.skip_internal = false;
        self.after(k);
    }

    fn settle(&mut self, k: &mut Kernel) {
        if self.settle_on {
            k.skip_internal = true;
            self.enter(k, 1);
            (self.settle)(&mut *self.ctx);
            k.skip_internal = false;
            self.after(k);
        }
        for p in std::mem::take(&mut self.first_run) {
            k.jit_schedule(p);
        }
    }

    fn exec(&mut self, k: &mut Kernel, pc: usize) -> bool {
        let f = match self.ops[pc] {
            (_, Some(f)) => f,
            (n, None) => {
                // (statements that run only a few times are not worth compiling)
                if n < self.lazy.interp_limit {
                    self.ops[pc].0 += 1;
                    return false;
                }
                let code = k.jit_code();
                let Op::Exec(st, _) = &code[pc] else { unreachable!() };
                let f = self.lazy.compile_stmt(st, pc);
                self.ops[pc].1 = Some(f);
                f
            }
        };
        self.enter(k, 3);
        f(&mut *self.ctx);
        self.after(k);
        true
    }
}

/// Compile what can be compiled and attach the JIT to the kernel.
pub fn install(k: &mut Kernel) -> Result<Vec<String>, String> {
    let d = k.d.clone();
    let mut report = Vec::new();
    let nprocs = d.procs.len();
    let (levels, cyclic) = comb_analysis(&d);
    // 4-state code unless the kernel runs in 2-state mode (--two-state)
    let four = !k.two_state;
    // statements of thread code (testbench clocks, say) compiled when run often
    // (2-state code: no variable they refer to is ever assigned x/z)
    let code = k.jit_code();
    let mut op_pcs = Vec::new();
    if std::env::var("TALOS_JIT_NOOPS").is_err() {
        let xvars = if four { Vec::new() } else { xz_assigned(&d) };
        for (pc, op) in code.iter().enumerate() {
            if let Op::Exec(st, _) = op {
                if thread_stmt_ok(&d, st, four) && (four || two_state_ok(&d, st, &xvars)) {
                    op_pcs.push(pc);
                }
            }
        }
    }
    // what compiles
    let mut ok = vec![false; nprocs];
    let mut why_not = vec![None; nprocs];
    for (i, p) in d.procs.iter().enumerate() {
        match check_proc(&d, p, four, true) {
            None => ok[i] = true,
            Some(why) => why_not[i] = Some(why),
        }
    }
    // 2-state mode: a process 2-state code cannot run (z constants, resolved
    // nets) is compiled as 4-state code, outside clock domains, with the
    // interpreter's semantics (its variables keep x/z, as when interpreted).
    // Not if it assigns a variable 2-state code also assigns (whose b plane
    // the kernel keeps zero).
    let mut xproc = vec![false; nprocs];
    if !four {
        let mut two_wr = vec![false; d.vars.len()];
        let mut mark = |st: &Stmt| {
            let mut wr = Vec::new();
            stmt_writes(st, &mut wr, &d);
            for w in wr {
                two_wr[w.var as usize] = true;
            }
        };
        for i in 0..nprocs {
            if ok[i] {
                mark(&d.procs[i].body);
            }
        }
        for &pc in &op_pcs {
            if let Op::Exec(st, _) = &code[pc] {
                mark(st);
            }
        }
        for (i, p) in d.procs.iter().enumerate() {
            if ok[i] || p.sens.is_none() || check_proc(&d, p, true, false).is_some() {
                continue;
            }
            let mut wr = Vec::new();
            stmt_writes(&p.body, &mut wr, &d);
            if wr.iter().all(|w| !two_wr[w.var as usize]) {
                ok[i] = true;
                xproc[i] = true;
                why_not[i] = None;
            }
        }
    }
    for (i, p) in d.procs.iter().enumerate() {
        if let (Some(why), Some(_)) = (&why_not[i], &p.sens) {
            report.push(format!("interpreted: {} ({})", p.name, why))
        }
    }
    // clock domains: compiled processes sensitive to edges of scalars only.
    // One domain per (signal, edge) and run of consecutive members among the
    // signal's waiters: a process the domain cannot hold (interpreted, say)
    // between two members starts a new domain, so non-blocking assignments
    // are queued in the interpreter's order.
    let mut dom_key: Vec<(VarId, Edge)> = Vec::new();
    let mut dom_members: Vec<Vec<usize>> = Vec::new();
    let mut in_domain = vec![false; nprocs];
    let mut keys: Vec<(VarId, Edge)> = Vec::new();
    for (i, p) in d.procs.iter().enumerate() {
        if ok[i] && !xproc[i] && edge_only(&d, p) {
            in_domain[i] = true;
            for s in p.sens.as_ref().unwrap() {
                if !keys.contains(&(s.var, s.edge)) {
                    keys.push((s.var, s.edge));
                }
            }
        }
    }
    for key in keys {
        let mut cur: Vec<usize> = Vec::new();
        for w in &k.static_waiters[key.0 as usize] {
            if w.edge != key.1 && w.edge != Edge::Any {
                continue;
            }
            let pi = w.proc as usize;
            if pi < nprocs && in_domain[pi] && d.procs[pi].sens.as_ref().unwrap().iter().any(|s| (s.var, s.edge) == key) {
                if !cur.contains(&pi) {
                    cur.push(pi);
                }
            } else if !cur.is_empty() {
                dom_key.push(key);
                dom_members.push(std::mem::take(&mut cur));
            }
        }
        if !cur.is_empty() {
            dom_key.push(key);
            dom_members.push(cur);
        }
    }
    // (a process sensitive to nothing but variables it writes itself runs in
    // the interpreter only when another process writes those, so settling it
    // after every clock edge would compute values the interpreter never does)
    let has_input = |p: &Proc| {
        let mut w = Vec::new();
        stmt_writes(&p.body, &mut w, &d);
        p.sens.as_ref().map_or(false, |sens| sens.iter().any(|s| !w.iter().any(|x| x.var == s.var)))
    };
    // (and one with side effects, or whose result depends on more than its
    // inputs, runs only when woken, like the interpreter: see settle_idempotent)
    let settleable: Vec<bool> = (0..nprocs).map(|i| ok[i] && levels[i].is_some() && !cyclic[i] && has_input(&d.procs[i])).collect();
    // (nor one whose outputs something else also writes: see shared_outputs)
    let shared = crate::jit_shared::shared_outputs(&d);
    let settled: Vec<bool> = (0..nprocs).map(|i| settleable[i] && !shared[i] && settle_idempotent(&d, &d.procs[i])).collect();
    // (2-state code under --two-state runs settled processes from the first
    // clock edge on, see below; one left out of the settle pass runs once
    // after the first one, as a 4-state input going from x to a value would
    // wake it; not one whose outputs have other writers, which such an
    // unrequested run would overwrite: a flop model's `always @(notifier)`)
    let first_run: Vec<ProcId> = (0..nprocs).filter(|&i| settleable[i] && !settled[i] && !shared[i] && !(four || xproc[i])).map(|i| i as ProcId).collect();
    // a settled always @* (which does not run at start) runs in the settle
    // pass only once it has been woken: until one of its inputs changes the
    // interpreter never runs it (see Kernel::jit_started). (Not 2-state code
    // under --two-state: initial values are known there, so the first clock
    // edges often change nothing, and running such a block after them is
    // closer to 4-state simulation.)
    k.jit_started = vec![1; nprocs];
    let mut guards = HashMap::new();
    for i in 0..nprocs {
        if settled[i] && !d.procs[i].run_at_start && (four || xproc[i]) {
            k.jit_started[i] = 0;
            guards.insert(&d.procs[i].body as *const Stmt, (k.jit_started.as_ptr() as i64 + i as i64, i));
            for s in d.procs[i].sens.as_ref().unwrap() {
                k.jit_flags[s.var as usize] |= 8;
            }
        }
    }

    // code generation
    let mut fb = settings::builder();
    fb.set("opt_level", "speed").unwrap();
    fb.set("enable_verifier", "false").unwrap();
    let isa = cranelift_native::builder().map_err(|e| e.to_string())?.finish(settings::Flags::new(fb)).map_err(|e| e.to_string())?;
    let mut jb = JITBuilder::with_isa(isa, cranelift_module::default_libcall_names());
    jb.symbol("rt_changed", rt_changed as *const u8);
    jb.symbol("rt_nba", rt_nba as *const u8);
    jb.symbol("rt_log", rt_log as *const u8);
    jb.symbol("rt_exec", rt_exec as *const u8);
    jb.symbol("rt_pow", rt_pow as *const u8);
    jb.symbol("rt_lazy", rt_lazy as *const u8);
    jb.symbol("rt_respec", rt_respec as *const u8);
    jb.symbol("rt_start", rt_start as *const u8);
    jb.symbol("rt_tagerr", rt_tagerr as *const u8);
    jb.symbol("rt_leave", rt_leave as *const u8);
    let mut module = JITModule::new(jb);
    let decl = |module: &mut JITModule, name: &str, nargs: usize, ret: bool| -> FuncId {
        let mut sig = module.make_signature();
        for _ in 0..nargs {
            sig.params.push(AbiParam::new(I64));
        }
        if ret {
            sig.returns.push(AbiParam::new(I64));
        }
        module.declare_function(name, Linkage::Import, &sig).unwrap()
    };
    let h_changed = decl(&mut module, "rt_changed", 5, false);
    let h_nba = decl(&mut module, "rt_nba", 6, false);
    let h_log = decl(&mut module, "rt_log", 6, false);
    let h_exec = decl(&mut module, "rt_exec", 2, false);
    let h_pow = decl(&mut module, "rt_pow", 4, true);
    let h_lazy = decl(&mut module, "rt_lazy", 2, false);
    let h_respec = decl(&mut module, "rt_respec", 2, false);
    let h_start = decl(&mut module, "rt_start", 2, false);
    let h_tagerr = decl(&mut module, "rt_tagerr", 5, false);
    let h_leave = decl(&mut module, "rt_leave", 2, false);
    let base: Vec<usize> = (0..d.vars.len()).map(|v| k.var_base(v as VarId).0).collect();
    // register promotion: no other code runs while a compiled process runs
    // (calls into the interpreter flush and reload), so every scalar it uses
    // can live in an SSA variable; assigned ones are written back at the end
    let mut promotable: Vec<bool> = d.vars.iter().map(|v| !v.is_array() && var_ok(v)).collect();
    // the formals and result of a DPI import function stay in the slab: the
    // interpreter marshals them for the C call
    for imp in &d.dpi.imports {
        let f = &d.funcs[imp.func as usize];
        for v in f.args.iter().map(|a| a.1).chain(f.ret).chain(f.locals.iter().copied()) {
            promotable[v as usize] = false;
        }
    }
    let t_start = std::time::Instant::now();
    let timing = std::env::var("TALOS_JIT_TIME").is_ok();
    let no_slots = HashMap::new();
    // shadow slots of each clock domain: the scalars its members assign with <=
    let mut dom_nba: Vec<Vec<VarId>> = Vec::new();
    let mut dom_slots: Vec<HashMap<VarId, i64>> = Vec::new();
    for members in &dom_members {
        let mut nba_vars = Vec::new();
        for &i in members {
            let mut w = Vec::new();
            nba_targets(&d.procs[i].body, &mut w);
            for v in w {
                if !d.vars[v as usize].is_array() && !nba_vars.contains(&v) {
                    nba_vars.push(v);
                }
            }
        }
        dom_slots.push(nba_vars.iter().enumerate().map(|(k, v)| (*v, k as i64)).collect());
        dom_nba.push(nba_vars);
    }
    let mut nba_multi = vec![false; d.vars.len()];
    for members in &dom_members {
        let mut n = HashMap::new();
        for &i in members {
            path_writes(&d.procs[i].body, &d, true, &mut n);
        }
        for ((v, _), c) in n {
            if c >= 2 && !d.vars[v as usize].is_array() {
                nba_multi[v as usize] = true;
            }
        }
    }
    // lazy entries (see Lazy): every compiled process outside clock domains,
    // and in 4-state code the general version of every unit (added below)
    let mut ents: Vec<LazyEnt> = Vec::new();
    let mut proc_lazy: HashMap<usize, usize> = HashMap::new();
    for i in 0..nprocs {
        if ok[i] && !in_domain[i] {
            proc_lazy.insert(i, ents.len());
            ents.push(LazyEnt { procs: vec![i], dom: None, full: true, four: four || xproc[i], interp: true, count: 0, cell: Box::new([0, 0]), xprone: None, respecs: 0, samples: HashMap::new(), nsamples: 0 });
        }
    }
    // members of a clock domain the interpreter may run
    let mut interp_ok = vec![true; nprocs];
    if four {
        for members in dom_members.iter() {
            let targets: Vec<Vec<VarId>> = members
                .iter()
                .map(|&i| {
                    let mut w = Vec::new();
                    nba_targets(&d.procs[i].body, &mut w);
                    w
                })
                .collect();
            for (mi, &i) in members.iter().enumerate() {
                // the interpreter queues its non-blocking assignments for the
                // domain's commit, after the compiled members': only for
                // variables no other member assigns with <=
                interp_ok[i] = targets.iter().enumerate().all(|(mj, t)| mj == mi || !t.iter().any(|v| targets[mi].contains(v)));
            }
        }
    }
    // (each unit holds at least one process; a process sensitive to edges
    // of several signals is a member of each of their clock domains)
    let ndom_members: usize = dom_members.iter().map(|m| m.len()).sum();
    let mut table = vec![0u64; ents.len() + nprocs + ndom_members].into_boxed_slice();
    let mut gen = Gen {
        d: d.clone(),
        base,
        promotable,
        four,
        hf: [h_changed, h_nba, h_log, h_exec, h_pow, h_lazy, h_respec, h_start, h_tagerr, h_leave],
        fctx: FunctionBuilderContext::new(),
        cells: Vec::new(),
        table: table.as_mut_ptr(),
        perfmap: std::env::var("TALOS_JIT_PERFMAP").ok().map(|_| Vec::new()),
        respec_after: std::env::var("TALOS_JIT_RESPEC").ok().and_then(|x| x.parse().ok()).unwrap_or(RESPEC_AFTER),
        full_nba: {
            let mut partial = vec![false; d.vars.len()];
            for p in &d.procs {
                partial_nba(&p.body, &mut partial);
            }
            for f in &d.funcs {
                partial_nba(&f.body, &mut partial);
            }
            d.vars.iter().enumerate().map(|(i, v)| v.w <= 64 && !partial[i]).collect()
        },
        flags: k.jit_flags.as_ptr(),
        nba_multi,
        ginputs: {
            let mut m: HashMap<VarId, Vec<Option<u32>>> = HashMap::new();
            for &(_, pi) in guards.values() {
                for s in d.procs[pi].sens.as_ref().unwrap() {
                    m.entry(s.var).or_default().push(s.elem);
                }
            }
            m
        },
        guards,
    };
    // 4-state code compiles the processes' own functions when first needed
    // (see Lazy); 2-state code has no fast versions and compiles them now
    let mut ids: HashMap<usize, FuncId> = HashMap::new();
    for i in 0..nprocs {
        if !ok[i] {
            continue;
        }
        if in_domain[i] {
            // domain members exist only inlined into their domain's run function
            report.push(format!("compiled: p{} {} line {} (clock domain)", i, d.procs[i].name, d.procs[i].loc.line));
            continue;
        }
        if !four && !xproc[i] {
            let id = gen.unit(&mut module, &format!("p{}", i), &[&d.procs[i].body], &[], &no_slots, false, &[], None, true, 3, None)?;
            ids.insert(i, id);
        }
        report.push(format!("compiled: p{} {} line {}{}", i, d.procs[i].name, d.procs[i].loc.line, if xproc[i] { " (4-state code)" } else { "" }));
    }
    // settle order
    // (2-state mode: 4-state processes after the others of their level)
    let mut order: Vec<usize> = (0..nprocs).filter(|&i| settled[i]).collect();
    order.sort_by_key(|&i| (levels[i].unwrap(), xproc[i]));

    if timing {
        eprintln!("jit: processes {:.3}s", t_start.elapsed().as_secs_f64());
    }
    // large units are split into chunks: Cranelift compile time grows faster
    // than linearly with function size
    // In 4-state code the general version of a unit is a lazy entry.
    let jit_chunk = std::env::var("TALOS_JIT_CHUNK").ok().and_then(|x| x.parse().ok()).unwrap_or(JIT_CHUNK);
    // `ufour`: 4-state code (in 2-state mode, for processes in xproc)
    let mut chunked = |gen: &mut Gen, module: &mut JITModule, name: &str, calls: &[usize], commit: &[VarId], dom: Option<usize>, ufour: bool| -> Result<FuncId, String> {
        let slots = dom.map_or(&no_slots, |d| &dom_slots[d]);
        let in_ff = dom.is_some() && !calls.is_empty();
        gen.four = ufour;
        let mut unit = |gen: &mut Gen, module: &mut JITModule, name: &str, c: &[usize], commit: &[VarId], subs: &[FuncId]| {
            let general = if ufour && !c.is_empty() {
                ents.push(LazyEnt { procs: c.to_vec(), dom, full: false, four: ufour, interp: c.iter().all(|&i| interp_ok[i]), count: 0, cell: Box::new([0, 0]), xprone: None, respecs: 0, samples: HashMap::new(), nsamples: 0 });
                Some(ents.len() - 1)
            } else {
                None
            };
            let bodies: Vec<&Stmt> = c.iter().map(|&i| &d.procs[i].body).collect();
            gen.unit(module, name, &bodies, commit, slots, in_ff, subs, general, true, 1, None)
        };
        if calls.len() <= jit_chunk {
            return unit(gen, module, name, calls, commit, &[]);
        }
        let mut subs = Vec::new();
        for (k, c) in calls.chunks(jit_chunk).enumerate() {
            subs.push(unit(gen, module, &format!("{}_{}", name, k), c, &[], &[])?);
        }
        unit(gen, module, name, &[], commit, &subs)
    };
    // the settle pass: runs of processes compiled the same way
    let settle_id = if order.iter().all(|&i| !xproc[i]) {
        chunked(&mut gen, &mut module, "settle", &order, &[], None, four)?
    } else {
        let mut subs = Vec::new();
        for (k, run) in order.chunk_by(|&a, &b| xproc[a] == xproc[b]).enumerate() {
            subs.push(chunked(&mut gen, &mut module, &format!("settle_s{}", k), run, &[], None, four || xproc[run[0]])?);
        }
        gen.four = four;
        gen.unit(&mut module, "settle", &[], &[], &no_slots, false, &subs, None, true, 1, None)?
    };
    gen.four = four;
    if timing {
        eprintln!("jit: settle {:.3}s", t_start.elapsed().as_secs_f64());
    }
    let mut dom_ids = Vec::new();
    for di in 0..dom_key.len() {
        let run = chunked(&mut gen, &mut module, &format!("d{}_run", di), &dom_members[di], &[], Some(di), four)?;
        let commit = chunked(&mut gen, &mut module, &format!("d{}_commit", di), &[], &dom_nba[di], Some(di), four)?;
        dom_ids.push((run, commit, dom_nba[di].len()));
    }
    module.finalize_definitions().map_err(|e| e.to_string())?;
    gen.write_perfmap(&module);
    if timing {
        eprintln!("jit: total {:.3}s", t_start.elapsed().as_secs_f64());
    }
    let get = |module: &JITModule, id: FuncId| -> Fun { unsafe { std::mem::transmute::<*const u8, Fun>(module.get_finalized_function(id)) } };
    for (&i, &id) in &ids {
        table[proc_lazy[&i]] = module.get_finalized_function(id) as u64;
    }
    let procs: Vec<Option<usize>> = (0..nprocs).map(|i| proc_lazy.get(&i).copied()).collect();
    let settle = get(&module, settle_id);
    let nsettled = order.len();

    // kernel wiring
    let orig_waiters: HashMap<VarId, Vec<crate::sim::StaticWaiter>> = dom_key.iter().map(|key| (key.0, k.static_waiters[key.0 as usize].clone())).collect();
    let first_domain = k.jit_add_procs(dom_key.len());
    let mut domains = Vec::new();
    for (di, key) in dom_key.iter().enumerate() {
        let shadow = vec![0u64; dom_ids[di].2 * (SHADOW_STRIDE as usize / 8)].into_boxed_slice();
        domains.push(Domain { run: get(&module, dom_ids[di].0), commit: get(&module, dom_ids[di].1), pending: false, shadow, log: Box::new(Vec::with_capacity(64)), inbox: Box::new(Vec::new()), off: false, writes: Vec::new() });
        // in place of its first member, so that its non-blocking assignments
        // are queued where the interpreter would queue that member's
        let ws = &mut k.static_waiters[key.0 as usize];
        let at = ws.iter().position(|w| w.edge == key.1 && dom_members[di].contains(&(w.proc as usize))).unwrap_or(ws.len());
        ws.insert(at, crate::sim::StaticWaiter { proc: first_domain + di as ProcId, edge: key.1, elem: None, internal: false });
    }
    for ws in k.static_waiters.iter_mut() {
        ws.retain(|w| (w.proc as usize) >= nprocs || !in_domain[w.proc as usize]);
        for w in ws.iter_mut() {
            if (w.proc as usize) < nprocs && settled[w.proc as usize] {
                w.internal = true;
            }
        }
    }
    // 2-state code keeps only the a plane of what it writes: the kernel must
    // never store x/z into those variables
    for i in 0..nprocs {
        if ok[i] && !four && !xproc[i] {
            let mut wr = Vec::new();
            stmt_writes(&d.procs[i].body, &mut wr, &d);
            for w in wr {
                k.jit_flags[w.var as usize] |= 4;
            }
        }
    }
    for (v, ws) in k.static_waiters.iter().enumerate() {
        for w in ws {
            k.jit_flags[v] |= if w.internal { 2 } else { 1 };
        }
    }
    // statements of thread code: compiled when run often
    let mut ops = Vec::new();
    let nops = op_pcs.len();
    if std::env::var("TALOS_JIT_NOOPS").is_err() {
        k.jit_ops = vec![false; code.len()];
        for &pc in &op_pcs {
            k.jit_ops[pc] = true;
            if let (false, Op::Exec(st, _)) = (four, &code[pc]) {
                let mut wr = Vec::new();
                stmt_writes(st, &mut wr, &d);
                for w in wr {
                    k.jit_flags[w.var as usize] |= 4;
                }
            }
        }
        ops = vec![(0, None); code.len()];
    }
    if nops > 0 {
        report.push(format!("compiled when run often: {} statements of threads", nops));
    }
    let ncomp = ok.iter().filter(|x| **x).count();
    report.insert(
        0,
        format!(
            "jit: {} of {} static processes compiled ({}); {} clock domain(s), {} combinational processes settled",
            ncomp,
            d.procs.iter().filter(|p| p.sens.is_some()).count(),
            if four { "4-state" } else { "2-state" },
            domains.len(),
            nsettled
        ),
    );
    assert!(ents.len() <= table.len());
    let mut lazy = Box::new(Lazy { module, gen, four, table, ents, slots: dom_slots, interp_limit: std::env::var("TALOS_JIT_LAZY").ok().and_then(|x| x.parse().ok()).unwrap_or(LAZY_INTERP), time: 0.0, compiled: 0, timing });
    let ctx = Box::new(Ctx {
        slab: std::ptr::null_mut(),
        kernel: std::ptr::null_mut(),
        flags: std::ptr::null(),
        fmask: 3,
        shadow: std::ptr::null_mut(),
        log: std::ptr::null_mut(),
        time: 0,
        inbox: std::ptr::null_mut(),
        lazy: &mut *lazy as *mut Lazy,
    });
    k.jit = Some(Box::new(Jit { lazy, nprocs, first_domain, procs, domains, settle, first_run, ctx, ops, settle_on: true, settled: order, dom_key, dom_members, orig_waiters, writers: None, fn_written: Vec::new() }));
    k.jit_on = true;
    Ok(report)
}

impl Gen {
    /// Compile a unit: the bodies of `calls` inlined in order, after committing
    /// the shadow slots of `commit` and calling `subs`.
    /// Fast paths: promoted elements are usually known (b plane zero). Code
    /// that treats a b plane as zero folds most of the 4-state work away at
    /// code generation time, so the unit holds two kinds of code:
    /// - a whole-unit fast version, taken on entry if the b planes of all
    ///   promoted elements are zero; it neither loads nor stores b planes. When
    ///   the check of a unit of several bodies fails, the next entries skip it
    ///   (some elements stay x for a long time, e.g. registers not yet
    ///   written), as many as there were failed checks in a row (up to
    ///   UNIT_RETRY);
    /// - otherwise the general version, in which each body again has a fast
    ///   version, taken if the elements it refers to are known at that point,
    ///   and a general one (a single body has only the general one). With
    ///   `general` (a lazy entry, see Lazy) it is a function of its own,
    ///   compiled when first needed.
    /// `fast: false` compiles only the general version.
    /// An element a fast version may assign an unknown value is excluded from
    /// that kind of fast version and the unit generated again.
    #[allow(clippy::too_many_arguments)]
    fn unit(&mut self, module: &mut JITModule, name: &str, bodies: &[&Stmt], commit: &[VarId], slots: &HashMap<VarId, i64>, in_ff: bool, subs: &[FuncId], general: Option<usize>, fast: bool, fmask: i64, spec: Option<&Spec>) -> Result<FuncId, String> {
        let dr = self.d.clone();
        let d: &Design = &dr;
        let Gen { base, promotable, four, hf, fctx, cells, table, perfmap, full_nba, respec_after, guards, ginputs, flags: kflags, nba_multi, .. } = self;
        // (a process once woken stays woken, and bit 3 of the flags never
        // comes back: guards of woken processes, and change tracking for
        // inputs only woken processes read, are dead code)
        let guards_now: HashMap<*const Stmt, (i64, usize)> = guards.iter().filter(|(_, g)| unsafe { *(g.0 as *const u8) } == 0).map(|(k, g)| (*k, *g)).collect();
        let ginputs_now: HashMap<VarId, Vec<Option<u32>>> = ginputs.iter().filter(|(v, _)| unsafe { *kflags.add(**v as usize) } & 8 != 0).map(|(v, l)| (*v, l.clone())).collect();
        let (guards, ginputs) = (&guards_now, &ginputs_now);
        let respec_after = *respec_after;
        let four = *four;
        let has_b = |v: VarId| four && !d.vars[v as usize].two_state;
        let (keys, written) = promo_keys(&d, &bodies, &promotable);
        // (a system task call flushes all assigned elements: they must hold their values)
        // (see Cg::dirty; their values on entry are needed)
        let dirty_keys: Vec<(VarId, u32)> = written.iter().filter(|k| keys.contains(k) && ginputs.get(&k.0).map_or(false, |l| l.iter().any(|e| e.map_or(true, |e| e == k.1)))).copied().collect();
        let no_guards = HashMap::new();
        // elements that may change only for a moment (see Cg::dirty): in
        // clock domains and functions the kernel runs (which run when the
        // interpreter would run the processes; the settle pass runs processes
        // the interpreter may not run)
        let multi: Vec<(VarId, u32)> = if in_ff || fmask == 3 {
            let mut n = HashMap::new();
            for b in bodies {
                path_writes(b, &d, false, &mut n);
            }
            written.iter().filter(|k| n.get(k).map_or(false, |c| *c >= 2)).copied().collect()
        } else {
            Vec::new()
        };
        // (the edges of a change that does not last need the value on entry:
        // x = 0; x = 1 with x = 1 on entry is a negedge and a posedge)
        let (mut wfirst, mut wfirst_fast) = if bodies.iter().all(|b| no_sys(b) && !calls_c(&d, b)) { (write_first(&d, &bodies, &keys, guards), write_first(&d, &bodies, &keys, &no_guards)) } else { Default::default() };
        wfirst.retain(|k| !dirty_keys.contains(k) && !multi.contains(k));
        wfirst_fast.retain(|k| !multi.contains(k));
        // flags of the guarded bodies of the unit (see Cg::dirty)
        let unit_guards: Vec<i64> = bodies.iter().filter_map(|b| guards.get(&(*b as *const Stmt)).map(|g| g.0)).collect();
        // fast version of each body: the promoted elements with a b plane it refers to
        let cands: Vec<Vec<(VarId, u32)>> = bodies
            .iter()
            .map(|b| {
                if !four || !harmless_sys(b) || calls_c(&d, b) {
                    return Vec::new();
                }
                let refs = stmt_refs(&d, b);
                keys.iter().filter(|k| has_b(k.0) && refs.binary_search(&k.0).is_ok()).copied().collect()
            })
            .collect();
        let body_wfirst: Vec<std::collections::HashSet<(VarId, u32)>> = bodies
            .iter()
            .map(|b| {
                let mut w = write_first(&d, &[b], &keys, guards);
                w.retain(|k| !dirty_keys.contains(k) && !multi.contains(k));
                w
            })
            .collect();
        // elements the fast versions may make unknown: per body, and for the whole unit
        let mut excluded: std::collections::HashSet<(VarId, u32)> = Default::default();
        let mut ex_unit: std::collections::HashSet<(VarId, u32)> = Default::default();
        loop {
            let mut cx = module.make_context();
            cx.func.signature.params.push(AbiParam::new(I64));
            let h = Helpers {
                changed: module.declare_func_in_func(hf[0], &mut cx.func),
                nba: module.declare_func_in_func(hf[1], &mut cx.func),
                log: module.declare_func_in_func(hf[2], &mut cx.func),
                exec: module.declare_func_in_func(hf[3], &mut cx.func),
                pow: module.declare_func_in_func(hf[4], &mut cx.func),
                start: module.declare_func_in_func(hf[7], &mut cx.func),
                tagerr: module.declare_func_in_func(hf[8], &mut cx.func),
                leave: module.declare_func_in_func(hf[9], &mut cx.func),
            };
            let lazy_ref = module.declare_func_in_func(hf[5], &mut cx.func);
            let respec_ref = module.declare_func_in_func(hf[6], &mut cx.func);
            let sig_ref = {
                let mut sig = module.make_signature();
                sig.params.push(AbiParam::new(I64));
                cx.func.import_signature(sig)
            };
            let sub_refs: Vec<FuncRef> = subs.iter().map(|f| module.declare_func_in_func(*f, &mut cx.func)).collect();
            let unknown = {
                let mut b = FunctionBuilder::new(&mut cx.func, fctx);
                let entry = b.create_block();
                b.append_block_params_for_function_params(entry);
                b.switch_to_block(entry);
                let cp = b.block_params(entry)[0];
                let slab = b.ins().load(I64, MemFlags::trusted(), cp, OFF_SLAB);
                let promoted = declare_promoted(&mut b, &d, &keys, &has_b);
                let mut decl = |l: &mut dyn Iterator<Item = &(VarId, u32)>| -> HashMap<(VarId, u32), Variable> {
                    l.map(|k| {
                        let v = b.declare_var(I64);
                        let z = b.ins().iconst(I64, 0);
                        b.def_var(v, z);
                        (*k, v)
                    })
                    .collect()
                };
                let dirty = decl(&mut dirty_keys.iter().chain(multi.iter().filter(|k| !dirty_keys.contains(k))));
                let fresh = decl(&mut multi.iter());
                let flags = b.ins().load(I64, MemFlags::trusted(), cp, OFF_FLAGS);
                let shadow = b.ins().load(I64, MemFlags::trusted(), cp, OFF_SHADOW);
                let mut cg = Cg {
                    b,
                    d: &d,
                    base: &base,
                    ctx: cp,
                    slab,
                    h,
                    in_ff,
                    loops: Vec::new(),
                    rets: Vec::new(),
                    promoted,
                    written: written.clone(),
                    four,
                    slots: slots.clone(),
                    known: Default::default(),
                    unknown: Vec::new(),
                    wfirst: wfirst.clone(),
                    unit_fast: false,
                    flags,
                    shadow,
                    fmask,
                    full_nba: &full_nba[..],
                    guards: &*guards,
                    ginputs: &*ginputs,
                    dirty,
                    fresh,
                    nba_multi: &nba_multi[..],
                    body: 0,
                    line: Default::default(),
                };
                for (slot, &v) in commit.iter().enumerate() {
                    let vw = d.vars[v as usize].w;
                    let sh = cg.b.ins().iadd_imm_s(shadow, slot as i64 * SHADOW_STRIDE);
                    let valid = cg.b.ins().load(I64, Cg::fl(), sh, SH_VALID);
                    let (yes, next) = (cg.block(), cg.block());
                    cg.b.ins().brif(valid, yes, &[], next, &[]);
                    cg.b.switch_to_block(yes);
                    let z = cg.c(0);
                    cg.b.ins().store(Cg::fl(), z, sh, SH_VALID);
                    // (a variable only ever assigned whole has no mask in its slot)
                    let m = if full_nba[v as usize] { cg.cw(vw, -1) } else { cg.load_w(vw, sh, SH_M) };
                    let x = cg.load_w(vw, sh, 0);
                    let x = cg.b.ins().band(x, m);
                    let xb = if cg.has_b(v) {
                        let xb = cg.load_w(vw, sh, SH_B);
                        Some(cg.b.ins().band(xb, m))
                    } else {
                        None
                    };
                    let dirty = if ginputs.contains_key(&v) || nba_multi[v as usize] {
                        let dv = cg.b.ins().load(I64, Cg::fl(), sh, SH_DIRTY);
                        cg.b.ins().store(Cg::fl(), z, sh, SH_DIRTY);
                        Some(dv)
                    } else {
                        None
                    };
                    cg.slab_write_d(v, None, z, m, x, xb, dirty);
                    cg.b.ins().jump(next, &[]);
                    cg.b.switch_to_block(next);
                }
                for f in &sub_refs {
                    cg.b.ins().call(*f, &[cp]);
                }
                if !bodies.is_empty() {
                    // the general version of a unit counts its entries (or its
                    // failed checks, once specialized) and asks for a
                    // specialized version (see Spec)
                    let count_respec = |cg: &mut Cg, sp: &Spec| {
                        let cell = cg.c(sp.cell as i64);
                        let n = cg.b.ins().load(I64, Cg::fl(), cell, 0);
                        let n = cg.b.ins().iadd_imm_s(n, 1);
                        cg.b.ins().store(Cg::fl(), n, cell, 0);
                        let due = cg.b.ins().icmp_imm_s(IntCC::Equal, n, respec_after);
                        let (call, next) = (cg.block(), cg.block());
                        cg.b.ins().brif(due, call, &[], next, &[]);
                        cg.b.switch_to_block(call);
                        let li = cg.c(sp.li as i64);
                        cg.b.ins().call(respec_ref, &[cp, li]);
                        cg.b.ins().jump(next, &[]);
                        cg.b.switch_to_block(next);
                    };
                    let semi = spec.and_then(|sp| sp.xprone.as_ref());
                    match (spec, semi) {
                        (Some(sp), None) => count_respec(&mut cg, sp),
                        (Some(sp), Some(_)) => {
                            let cell = cg.c(sp.cell as i64);
                            let n = cg.b.ins().load(I64, Cg::fl(), cell, 8);
                            let n = cg.b.ins().iadd_imm_s(n, 1);
                            cg.b.ins().store(Cg::fl(), n, cell, 8);
                        }
                        _ => {}
                    }
                    // whole-unit fast version: every promoted element with a b
                    // plane known (in a specialized general version, all but
                    // the elements that were found unknown)
                    let uk: Vec<(VarId, u32)> = if (fast || semi.is_some()) && four && bodies.iter().all(|b| harmless_sys(b) && !calls_c(&d, b)) {
                        keys.iter().filter(|k| has_b(k.0) && !ex_unit.contains(k) && !semi.map_or(false, |x| x.contains(k))).copied().collect()
                    } else {
                        Vec::new()
                    };
                    // a single body is checked on every entry: its general
                    // version then has no fast version of its own
                    let single = bodies.len() == 1 || semi.is_some();
                    // a specialized version tracks changes of inputs of guarded
                    // bodies and checks the guards in its fast version too: a
                    // reader may never be woken (its inputs keep their
                    // values), and the unit would never run a fast version
                    let track = semi.is_some() && (!unit_guards.is_empty() || !dirty_keys.is_empty());
                    let wf_fast = if track { &wfirst } else { &wfirst_fast };
                    if !uk.is_empty() {
                        let general = cg.block();
                        if !track && (!unit_guards.is_empty() || !dirty_keys.is_empty()) {
                            // the whole-unit fast version (not specialized) neither
                            // tracks changes of inputs of guarded bodies nor
                            // checks the guards:
                            // only once every guarded body (anywhere) that reads
                            // what the unit assigns, and every guarded body of
                            // the unit, has been woken
                            let mut acc = cg.c(0);
                            for &at in &unit_guards {
                                let a = cg.c(at);
                                let f = cg.b.ins().uload8(I64, Cg::fl(), a, 0);
                                let f = cg.b.ins().bxor_imm_u(f, 1);
                                acc = cg.b.ins().bor(acc, f);
                            }
                            let mut vs: Vec<VarId> = dirty_keys.iter().map(|k| k.0).collect();
                            vs.dedup();
                            for v in vs {
                                let f = cg.b.ins().uload8(I64, Cg::fl(), flags, v as i32);
                                let f = cg.b.ins().band_imm_u(f, 8);
                                acc = cg.b.ins().bor(acc, f);
                            }
                            let check = cg.block();
                            cg.b.ins().brif(acc, general, &[], check, &[]);
                            cg.b.switch_to_block(check);
                        }
                        if !single {
                            // a unit whose check failed skips it for the next entries
                            // (elements stay unknown for a while, e.g. registers not yet written)
                            // cell: entries left to skip, failed checks in a row
                            cells.push(Box::new([0, 0]));
                            let cell = cg.c(cells.last().unwrap().as_ptr() as i64);
                            let left = cg.b.ins().load(I64, Cg::fl(), cell, 0);
                            let (skip, check) = (cg.block(), cg.block());
                            cg.b.ins().brif(left, skip, &[], check, &[]);
                            cg.b.switch_to_block(skip);
                            let l1 = cg.b.ins().iadd_imm_s(left, -1);
                            cg.b.ins().store(Cg::fl(), l1, cell, 0);
                            cg.b.ins().jump(general, &[]);
                            cg.b.switch_to_block(check);
                        }
                        let mut acc: Option<Value> = None;
                        for &(v, kk) in uk.iter().filter(|k| !wf_fast.contains(k)) {
                            let w = d.vars[v as usize].w;
                            let off = if d.vars[v as usize].is_array() { Some(cg.c(kk as i64)) } else { None };
                            let ad = cg.word_addr(v, off);
                            let bv = cg.load_w(w, ad, Cg::boff(w));
                            let parts = if w > 64 {
                                let (lo, hi) = cg.b.ins().isplit(bv);
                                vec![lo, hi]
                            } else {
                                vec![bv]
                            };
                            for x in parts {
                                acc = Some(match acc {
                                    None => x,
                                    Some(a) => cg.b.ins().bor(a, x),
                                });
                            }
                        }
                        // (with nothing to check, the general version is never taken)
                        let acc = match acc {
                            Some(a) => a,
                            None => cg.c(0),
                        };
                        let (fast, failed) = (cg.block(), cg.block());
                        cg.b.ins().brif(acc, failed, &[], fast, &[]);
                        cg.b.switch_to_block(failed);
                        if let Some(sp) = spec {
                            count_respec(&mut cg, sp);
                        }
                        if !single {
                            let cell = cg.c(cells.last().unwrap().as_ptr() as i64);
                            let n = cg.b.ins().load(I64, Cg::fl(), cell, 8);
                            let n = cg.b.ins().iadd_imm_s(n, 1);
                            let lim = cg.c(UNIT_RETRY);
                            let n = cg.b.ins().umin(n, lim);
                            cg.b.ins().store(Cg::fl(), n, cell, 0);
                            cg.b.ins().store(Cg::fl(), n, cell, 8);
                        }
                        cg.b.ins().jump(general, &[]);
                        cg.b.switch_to_block(fast);
                        if !single {
                            let cell = cg.c(cells.last().unwrap().as_ptr() as i64);
                            let z = cg.c(0);
                            cg.b.ins().store(Cg::fl(), z, cell, 8);
                        }
                        cg.known = uk.iter().copied().collect();
                        cg.unit_fast = true;
                        cg.wfirst = wf_fast.clone();
                        let dirty = cg.dirty.clone();
                        if !track {
                            cg.dirty.retain(|k, _| multi.contains(k));
                            cg.guards = &no_guards;
                        }
                        cg.load_promoted();
                        for body in bodies {
                            cg.body_s(body);
                        }
                        cg.flush_promoted();
                        cg.known.clear();
                        cg.unit_fast = false;
                        cg.wfirst = wfirst.clone();
                        cg.dirty = dirty;
                        cg.guards = &*guards;
                        cg.b.ins().return_(&[]);
                        cg.b.switch_to_block(general);
                    }
                    if let (false, Some(li)) = (uk.is_empty(), general) {
                        // general version: a function of its own, compiled when first needed
                        let slot = cg.c(unsafe { table.add(li) } as i64);
                        let f = cg.b.ins().load(I64, Cg::fl(), slot, 0);
                        let (call, lazy, next) = (cg.block(), cg.block(), cg.block());
                        cg.b.ins().brif(f, call, &[], lazy, &[]);
                        cg.b.switch_to_block(call);
                        cg.b.ins().call_indirect(sig_ref, f, &[cp]);
                        cg.b.ins().jump(next, &[]);
                        cg.b.switch_to_block(lazy);
                        let li = cg.c(li as i64);
                        cg.b.ins().call(lazy_ref, &[cp, li]);
                        cg.b.ins().jump(next, &[]);
                        cg.b.switch_to_block(next);
                    } else {
                        // general version, with a fast version per body
                        cg.load_promoted();
                        for (bi, body) in bodies.iter().enumerate() {
                            // (a single body whose whole-unit check failed has no use for one)
                            let kb: Vec<(VarId, u32)> = if bodies.len() == 1 && (!uk.is_empty() || !fast) { Vec::new() } else { cands[bi].iter().filter(|k| !excluded.contains(k)).copied().collect() };
                            if kb.is_empty() {
                                cg.body_s(body);
                                continue;
                            }
                            // any x/z in the elements the fast version assumes known
                            // (an element the body assigns before reading it needs no check)
                            let mut acc: Option<Value> = None;
                            for k in kb.iter().filter(|k| !body_wfirst[bi].contains(k)) {
                                let bv = cg.b.use_var(cg.promoted[k].1.unwrap());
                                let parts = if d.vars[k.0 as usize].w > 64 {
                                    let (lo, hi) = cg.b.ins().isplit(bv);
                                    vec![lo, hi]
                                } else {
                                    vec![bv]
                                };
                                for x in parts {
                                    acc = Some(match acc {
                                        None => x,
                                        Some(a) => cg.b.ins().bor(a, x),
                                    });
                                }
                            }
                            let end = cg.block();
                            if let Some(acc) = acc {
                                let (fast, slow) = (cg.block(), cg.block());
                                cg.b.ins().brif(acc, slow, &[], fast, &[]);
                                cg.b.switch_to_block(slow);
                                cg.body_s(body);
                                cg.b.ins().jump(end, &[]);
                                cg.b.switch_to_block(fast);
                            }
                            cg.known = kb.iter().copied().collect();
                            cg.body_s(body);
                            cg.known.clear();
                            cg.b.ins().jump(end, &[]);
                            cg.b.switch_to_block(end);
                        }
                        cg.flush_promoted();
                    }
                }
                cg.b.ins().return_(&[]);
                cg.b.seal_all_blocks();
                let unknown = std::mem::take(&mut cg.unknown);
                cg.b.finalize(module.isa().frontend_config());
                unknown
            };
            if !unknown.is_empty() {
                for (k, unit) in unknown {
                    if unit {
                        ex_unit.insert(k);
                    } else {
                        excluded.insert(k);
                    }
                }
                module.clear_context(&mut cx);
                continue;
            }
            let dump = std::env::var("TALOS_JIT_DUMP").map_or(false, |x| x == name);
            if dump {
                eprintln!("{}", cx.func.display());
                cx.set_disasm(true);
            }
            let id = module.declare_function(name, Linkage::Local, &cx.func.signature).map_err(|e| e.to_string())?;
            module.define_function(id, &mut cx).map_err(|e| format!("cranelift ({}): {:?}", name, e))?;
            if let Some(pm) = perfmap.as_mut() {
                pm.push((id, name.to_string(), cx.compiled_code().map_or(0, |c| c.code_buffer().len())));
            }
            if dump {
                if let Some(v) = cx.compiled_code().and_then(|c| c.vcode.clone()) {
                    eprintln!("{}", v);
                }
            }
            module.clear_context(&mut cx);
            return Ok(id);
        }
    }
}

/// SSA variables for the promoted elements of a compiled unit
fn declare_promoted(b: &mut FunctionBuilder, d: &Design, keys: &[(VarId, u32)], has_b: &dyn Fn(VarId) -> bool) -> HashMap<(VarId, u32), Promo> {
    keys.iter()
        .map(|k| {
            let t = ty(d.vars[k.0 as usize].w);
            let a = b.declare_var(t);
            let bv = if has_b(k.0) { Some(b.declare_var(t)) } else { None };
            (*k, (a, bv))
        })
        .collect()
}

/// Promoted elements whose first access in the unit (bodies in order) is an
/// unconditional assignment of the whole element: their value on entry is
/// dead, so they need not be loaded (nor checked for x/z).
fn write_first(d: &Design, bodies: &[&Stmt], keys: &[(VarId, u32)], guards: &HashMap<*const Stmt, (i64, usize)>) -> std::collections::HashSet<(VarId, u32)> {
    fn flat<'s>(s: &'s Stmt, out: &mut Vec<&'s Stmt>) {
        match s {
            Stmt::Block(_, l) => l.iter().for_each(|x| flat(x, out)),
            Stmt::Line(_, x) => flat(x, out),
            _ => out.push(s),
        }
    }
    let mut by_var: HashMap<VarId, Vec<(VarId, u32)>> = HashMap::new();
    for k in keys {
        by_var.entry(k.0).or_default().push(*k);
    }
    // true: written first, false: read (or possibly read) first
    let mut first: HashMap<(VarId, u32), bool> = HashMap::new();
    let read = |first: &mut HashMap<(VarId, u32), bool>, v: VarId, elem: Option<u32>| {
        for k in by_var.get(&v).map(|l| l.as_slice()).unwrap_or(&[]) {
            if elem.map_or(true, |e| e == k.1) {
                first.entry(*k).or_insert(false);
            }
        }
    };
    for b in bodies {
        if guards.contains_key(&(*b as *const Stmt)) {
            // (a guarded body may not run: whatever it refers to may be read first)
            for v in stmt_refs(d, b) {
                read(&mut first, v, None);
            }
            continue;
        }
        let mut l = Vec::new();
        flat(b, &mut l);
        for st in l {
            let target = match st {
                Stmt::Assign(LV::Var(v), e) if !has_call(e) => Some((*v, 0)),
                Stmt::Assign(LV::Elem(v, idx), e) if !has_call(e) => const_elem(d, *v, idx).map(|k| (*v, k)),
                _ => None,
            };
            match (target, st) {
                (Some(t), Stmt::Assign(_, e)) => {
                    let mut r = Vec::new();
                    expr_reads(e, &mut r, d);
                    for s in r {
                        read(&mut first, s.var, s.elem);
                    }
                    first.entry(t).or_insert(true);
                }
                _ => {
                    for v in stmt_refs(d, st) {
                        read(&mut first, v, None);
                    }
                }
            }
        }
    }
    first.into_iter().filter(|(_, w)| *w).map(|(k, _)| k).collect()
}

/// the statement calls no system task that could change variables (the
/// fast path assumes promoted elements stay known across such calls)
fn harmless_sys(s: &Stmt) -> bool {
    match s {
        Stmt::Sys(n, args, _, _) => {
            let out = ["$display", "$write", "$strobe", "$monitor", "$fdisplay", "$fwrite"].iter().any(|p| n.starts_with(p))
                || ["$finish", "$stop", "$error", "$warning", "$info", "$fatal", "$fflush"].contains(&n.as_str());
            out && args.iter().all(|a| !matches!(a, SysArg::E(e) if has_call(e)))
        }
        Stmt::Block(_, l) => l.iter().all(harmless_sys),
        Stmt::Line(_, x) | Stmt::While(_, x) | Stmt::DoWhile(x, _) | Stmt::Repeat(_, x) => harmless_sys(x),
        Stmt::If(_, a, b) => harmless_sys(a) && harmless_sys(b),
        Stmt::Case(_, _, items, def) => items.iter().all(|(_, b)| harmless_sys(b)) && harmless_sys(def),
        Stmt::For(a, _, b, c) => harmless_sys(a) && harmless_sys(b) && harmless_sys(c),
        _ => true,
    }
}

/// the statement calls no system task
fn no_sys(s: &Stmt) -> bool {
    match s {
        Stmt::Sys(..) => false,
        Stmt::Block(_, l) => l.iter().all(no_sys),
        Stmt::Line(_, x) | Stmt::While(_, x) | Stmt::DoWhile(x, _) | Stmt::Repeat(_, x) => no_sys(x),
        Stmt::If(_, a, b) => no_sys(a) && no_sys(b),
        Stmt::Case(_, _, items, def) => items.iter().all(|(_, b)| no_sys(b)) && no_sys(def),
        Stmt::For(a, _, b, c) => no_sys(a) && no_sys(b) && no_sys(c),
        _ => true,
    }
}

/// Elements (variable, constant element: 0 for a scalar, u32::MAX for an
/// unknown one) a statement may assign more than once in one run: the most
/// assignments of each (blocking ones, or with `nba` non-blocking ones) on
/// any path through it, up to 2, added to `out` (a loop body counts twice).
/// An element assigned once on every path changes at most once, so its value
/// before and after tell whether the interpreter would wake its readers;
/// one assigned more often can change only for a moment (x = 5; x = 0).
fn path_writes(s: &Stmt, d: &Design, nba: bool, out: &mut HashMap<(VarId, u32), u8>) {
    fn add(out: &mut HashMap<(VarId, u32), u8>, m: HashMap<(VarId, u32), u8>, times: u8) {
        for (k, n) in m {
            let e = out.entry(k).or_insert(0);
            *e = (*e + n * times).min(2);
        }
    }
    fn lv(l: &LV, d: &Design, out: &mut HashMap<(VarId, u32), u8>) {
        let k = match l {
            LV::Var(v) => (*v, 0),
            LV::Elem(v, _) if !d.vars[*v as usize].is_array() => (*v, 0),
            LV::Elem(v, idx) => (*v, const_elem(d, *v, idx).unwrap_or(u32::MAX)),
            LV::Slice { base, .. } => return lv(base, d, out),
            LV::Concat(p) => return p.iter().for_each(|(x, _)| lv(x, d, out)),
            LV::CElem(..) | LV::Prop(..) => return,
        };
        let e = out.entry(k).or_insert(0);
        *e = (*e + 1).min(2);
    }
    fn alt(l: &[&Stmt], d: &Design, nba: bool, out: &mut HashMap<(VarId, u32), u8>) {
        let mut m: HashMap<(VarId, u32), u8> = HashMap::new();
        for x in l {
            let mut a = HashMap::new();
            path_writes(x, d, nba, &mut a);
            for (k, n) in a {
                let e = m.entry(k).or_insert(0);
                *e = (*e).max(n);
            }
        }
        add(out, m, 1);
    }
    let looped = |x: &Stmt, out: &mut HashMap<(VarId, u32), u8>| {
        let mut a = HashMap::new();
        path_writes(x, d, nba, &mut a);
        add(out, a, 2);
    };
    match s {
        Stmt::Assign(l, _) if !nba => lv(l, d, out),
        Stmt::Nba(l, _, _) if nba => lv(l, d, out),
        Stmt::Task(_, _, outs) | Stmt::VTask(_, _, _, outs) if !nba => outs.iter().for_each(|(l, _)| lv(l, d, out)),
        Stmt::Block(_, l) => l.iter().for_each(|x| path_writes(x, d, nba, out)),
        Stmt::Line(_, x) => path_writes(x, d, nba, out),
        Stmt::If(_, a, b) => alt(&[a, b], d, nba, out),
        Stmt::Case(_, _, items, def) => {
            let mut l: Vec<&Stmt> = items.iter().map(|(_, b)| b).collect();
            l.push(def);
            alt(&l, d, nba, out)
        }
        Stmt::For(a, _, b, c) => {
            path_writes(a, d, nba, out);
            looped(b, out);
            looped(c, out);
        }
        Stmt::While(_, x) | Stmt::DoWhile(x, _) | Stmt::Repeat(_, x) | Stmt::Forever(x) | Stmt::Timed(_, x) | Stmt::Wait(_, x) => looped(x, out),
        Stmt::Fork(_, l) => l.iter().for_each(|x| looped(x, out)),
        _ => {}
    }
}

/// targets of the blocking assignments of a statement (non-blocking
/// assignments never change promoted elements)
fn blocking_writes(s: &Stmt, out: &mut Vec<Sens>, d: &Design) {
    match s {
        Stmt::Assign(..) => stmt_writes(s, out, d),
        Stmt::Block(_, l) => l.iter().for_each(|x| blocking_writes(x, out, d)),
        Stmt::Line(_, x) | Stmt::While(_, x) | Stmt::DoWhile(x, _) | Stmt::Repeat(_, x) => blocking_writes(x, out, d),
        Stmt::If(_, a, b) => {
            blocking_writes(a, out, d);
            blocking_writes(b, out, d)
        }
        Stmt::Case(_, _, items, def) => {
            items.iter().for_each(|(_, b)| blocking_writes(b, out, d));
            blocking_writes(def, out, d)
        }
        Stmt::For(a, _, b, c) => {
            blocking_writes(a, out, d);
            blocking_writes(b, out, d);
            blocking_writes(c, out, d)
        }
        _ => {}
    }
}

/// variables assigned with <= in a statement
fn nba_targets(s: &Stmt, out: &mut Vec<VarId>) {
    fn lv(l: &LV, out: &mut Vec<VarId>) {
        match l {
            LV::Var(v) | LV::Elem(v, _) => out.push(*v),
            LV::Slice { base, .. } => lv(base, out),
            LV::Concat(p) => p.iter().for_each(|(x, _)| lv(x, out)),
            LV::CElem(b, _) => out.extend(crate::ir::root_var(b)),
            LV::Prop(..) => {}
        }
    }
    match s {
        Stmt::Nba(l, _, _) => lv(l, out),
        Stmt::Block(_, l) => l.iter().for_each(|x| nba_targets(x, out)),
        Stmt::Line(_, x) | Stmt::While(_, x) | Stmt::DoWhile(x, _) | Stmt::Repeat(_, x) => nba_targets(x, out),
        Stmt::If(_, a, b) => {
            nba_targets(a, out);
            nba_targets(b, out)
        }
        Stmt::Case(_, _, items, def) => {
            items.iter().for_each(|(_, b)| nba_targets(b, out));
            nba_targets(def, out)
        }
        Stmt::For(a, _, b, c) => {
            nba_targets(a, out);
            nba_targets(b, out);
            nba_targets(c, out)
        }
        _ => {}
    }
}

/// mark the variables a non-blocking assignment in s assigns only in part
fn partial_nba(s: &Stmt, out: &mut [bool]) {
    match s {
        Stmt::Nba(l, _, _) => {
            if !matches!(l, LV::Var(_)) {
                let mut w = Vec::new();
                nba_targets(s, &mut w);
                for v in w {
                    out[v as usize] = true;
                }
            }
        }
        Stmt::Block(_, l) | Stmt::Fork(_, l) => l.iter().for_each(|x| partial_nba(x, out)),
        Stmt::Line(_, x) | Stmt::While(_, x) | Stmt::DoWhile(x, _) | Stmt::Repeat(_, x) | Stmt::Forever(x) | Stmt::Timed(_, x) | Stmt::Wait(_, x) => partial_nba(x, out),
        Stmt::If(_, a, b) => {
            partial_nba(a, out);
            partial_nba(b, out)
        }
        Stmt::Case(_, _, items, def) => {
            items.iter().for_each(|(_, b)| partial_nba(b, out));
            partial_nba(def, out)
        }
        Stmt::For(a, _, b, c) => {
            partial_nba(a, out);
            partial_nba(b, out);
            partial_nba(c, out)
        }
        _ => {}
    }
}

/// The variables a statement references (through any expression, target or
/// called function), sorted.
fn stmt_refs(d: &Design, st: &Stmt) -> Vec<VarId> {
    fn mark(own: &mut Vec<VarId>, v: VarId, _p: usize) {
        own.push(v)
    }
    struct W<'a> {
        d: &'a Design,
        own: &'a mut Vec<VarId>,
        p: usize,
        seen: Vec<FuncId_>,
    }
    impl<'a> W<'a> {
        fn func(&mut self, f: FuncId_) {
            if self.seen.contains(&f) {
                return;
            }
            self.seen.push(f);
            let func = &self.d.funcs[f as usize];
            for v in func.args.iter().map(|a| a.1).chain(func.ret).chain(func.locals.iter().copied()) {
                mark(self.own, v, self.p);
            }
            self.s(&func.body);
        }
        fn e(&mut self, e: &Expr) {
            match &e.k {
                EK::Var(v) => mark(self.own, *v, self.p),
                EK::Elem(v, l) => {
                    mark(self.own, *v, self.p);
                    l.iter().for_each(|x| self.e(x))
                }
                EK::Slice { base, idx, .. } => {
                    self.e(base);
                    if let Some(i) = idx {
                        self.e(i)
                    }
                }
                EK::Un(_, a) | EK::Ext(a) | EK::Repl(_, a) | EK::ToReal(a) | EK::FromReal(a) => self.e(a),
                EK::Bin(_, a, b) => {
                    self.e(a);
                    self.e(b)
                }
                EK::Cond(a, b, c) => {
                    self.e(a);
                    self.e(b);
                    self.e(c)
                }
                EK::Concat(l) | EK::Sys(_, l) => l.iter().for_each(|x| self.e(x)),
                EK::Call(f, l) => {
                    l.iter().for_each(|x| self.e(x));
                    self.func(*f)
                }
                EK::Inside(a, items) => {
                    self.e(a);
                    for it in items {
                        match it {
                            InsideItem::Val(x) => self.e(x),
                            InsideItem::Range(x, y) => {
                                self.e(x);
                                self.e(y)
                            }
                        }
                    }
                }
                EK::EnumMethod(_, _, a, b) => {
                    self.e(a);
                    if let Some(b) = b {
                        self.e(b)
                    }
                }
                EK::Const(_) => {}
                _ => {
                    let mut r = Vec::new();
                    crate::ir::expr_reads(e, &mut r, self.d);
                    r.iter().for_each(|s| mark(self.own, s.var, self.p))
                }
            }
        }
        fn lv(&mut self, l: &LV) {
            match l {
                LV::Var(v) => mark(self.own, *v, self.p),
                LV::Elem(v, i) => {
                    mark(self.own, *v, self.p);
                    i.iter().for_each(|x| self.e(x))
                }
                LV::Slice { base, idx, .. } => {
                    self.lv(base);
                    if let Some(i) = idx {
                        self.e(i)
                    }
                }
                LV::Concat(p) => p.iter().for_each(|(x, _)| self.lv(x)),
                LV::CElem(b, i) => {
                    self.e(b);
                    self.e(i)
                }
                LV::Prop(b, _) => self.e(b),
            }
        }
        fn timing(&mut self, t: &Timing) {
            match t {
                Timing::Delay(e) => self.e(e),
                Timing::Drive(dr) => {
                    for e in [&dr.n, &dr.skew, &dr.fired] {
                        self.e(e);
                    }
                    for t in dr.ev.iter().chain(dr.edge.iter().flat_map(|e| e.0.iter())) {
                        self.e(&t.e);
                    }
                    if let Some((_, c)) = &dr.edge {
                        self.e(c);
                    }
                }
                Timing::Event(terms) | Timing::Repeat(_, terms) => {
                    if let Timing::Repeat(n, _) = t {
                        self.e(n)
                    }
                    for t in terms {
                        self.e(&t.e);
                        if let Some(i) = &t.iff {
                            self.e(i)
                        }
                    }
                }
            }
        }
        fn s(&mut self, s: &Stmt) {
            match s {
                Stmt::Block(_, l) | Stmt::Fork(_, l) => l.iter().for_each(|x| self.s(x)),
                Stmt::Assign(l, e) => {
                    self.lv(l);
                    self.e(e)
                }
                Stmt::Nba(l, e, t) => {
                    self.lv(l);
                    self.e(e);
                    if let Some(t) = t {
                        self.timing(t)
                    }
                }
                Stmt::If(c, a, b) => {
                    self.e(c);
                    self.s(a);
                    self.s(b)
                }
                Stmt::Case(_, sel, items, def) => {
                    self.e(sel);
                    for (labels, b) in items {
                        for it in labels {
                            match it {
                                InsideItem::Val(x) => self.e(x),
                                InsideItem::Range(x, y) => {
                                    self.e(x);
                                    self.e(y)
                                }
                            }
                        }
                        self.s(b)
                    }
                    self.s(def)
                }
                Stmt::For(a, c, b, body) => {
                    self.s(a);
                    if let Some(c) = c {
                        self.e(c)
                    }
                    self.s(b);
                    self.s(body)
                }
                Stmt::While(c, b) | Stmt::DoWhile(b, c) | Stmt::Repeat(c, b) | Stmt::Wait(c, b) => {
                    self.e(c);
                    self.s(b)
                }
                Stmt::Forever(b) | Stmt::Line(_, b) => self.s(b),
                Stmt::Timed(t, b) => {
                    self.timing(t);
                    self.s(b)
                }
                Stmt::Sys(_, args, _, _) => {
                    for a in args {
                        match a {
                            SysArg::E(e) => self.e(e),
                            SysArg::Arr(v) => mark(self.own, *v, self.p),
                            _ => {}
                        }
                    }
                }
                Stmt::Task(f, ins, outs) => {
                    ins.iter().for_each(|x| self.e(x));
                    outs.iter().for_each(|(l, _)| self.lv(l));
                    self.func(*f)
                }
                Stmt::Return(Some(e)) => self.e(e),
                Stmt::Trigger(e, _, d) => {
                    self.e(e);
                    if let Some(d) = d {
                        self.e(d)
                    }
                }
                _ => {}
            }
        }
    }
    let mut own = Vec::new();
    let mut w = W { d, own: &mut own, p: 0, seen: Vec::new() };
    w.s(st);
    own.sort_unstable();
    own.dedup();
    own
}

/// promotion candidates of a compiled unit: scalars it references, and array
/// elements when every access to that array in the unit uses a constant index;
/// returns (keys, keys possibly assigned with =, which are written back)
fn promo_keys(d: &Design, bodies: &[&Stmt], promotable: &[bool]) -> (Vec<(VarId, u32)>, Vec<(VarId, u32)>) {
    let mut keys = Vec::new();
    let mut acc = Vec::new();
    let mut wr = Vec::new();
    let mut bwr = Vec::new();
    for b in bodies {
        for v in stmt_refs(d, b) {
            if promotable[v as usize] {
                keys.push((v, 0));
            }
        }
        stmt_reads(b, &mut acc, d);
        stmt_writes(b, &mut wr, d);
        blocking_writes(b, &mut bwr, d);
    }
    let mut dynamic: std::collections::HashSet<VarId> = std::collections::HashSet::new();
    let mut elems = Vec::new();
    for s in acc.iter().chain(wr.iter()) {
        let var = &d.vars[s.var as usize];
        if !var.is_array() || !var_ok(var) {
            continue;
        }
        match s.elem {
            Some(k) => elems.push((s.var, k)),
            None => {
                dynamic.insert(s.var);
            }
        }
    }
    keys.extend(elems.into_iter().filter(|(v, _)| !dynamic.contains(v)));
    keys.sort_unstable();
    keys.dedup();
    let mut written: Vec<(VarId, u32)> = bwr
        .iter()
        .map(|s| (s.var, if d.vars[s.var as usize].is_array() { s.elem.unwrap_or(u32::MAX) } else { 0 }))
        .filter(|k| keys.binary_search(k).is_ok())
        .collect();
    written.sort_unstable();
    written.dedup();
    (keys, written)
}
