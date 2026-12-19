//! Cranelift JIT for statically scheduled processes (`talos run --jit`).
//!
//! Compiled code works in 2-state on the a-plane of the kernel's value slab
//! (variables of at most 64 bits, one word per element) and writes b = 0.
//!
//! * Combinational processes are compiled one function each. When the kernel
//!   schedules one (an input changed), it runs natively and reports changed
//!   outputs through `rt_changed`, which wakes readers as the interpreter would.
//! * Edge-triggered processes are grouped into clock domains, one per
//!   (signal, edge). A domain runs all its processes in the Active region;
//!   their non-blocking assignments go to a shadow copy (scalars) or a log
//!   (array elements). In the NBA region the domain commits the shadow state
//!   and then *settles*: every compiled, acyclic combinational process runs
//!   once in level order. Changes are reported to the kernel only for
//!   variables observed by something outside the settle pass, so a synchronous
//!   design runs a clock cycle with no kernel scheduling at all.
//! * Everything else (testbench threads, processes with unsupported
//!   constructs) stays with the interpreter. System tasks inside compiled
//!   processes call back into the interpreter.

use crate::ir::*;
use crate::sim::{Kernel, Nba, ProcId};
use crate::value as val;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{types::I128, types::I64, AbiParam, Type, Block, FuncRef, InstBuilder, MemFlagsData as MemFlags, StackSlotData, StackSlotKind, Value};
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
    shadow: *mut u64,      // 32: 2 words per variable: value, valid
    log: *mut Vec<LogEnt>, // 40
    time: u64,             // 48
}
const OFF_SLAB: i32 = 0;
const OFF_FLAGS: i32 = 16;
const OFF_FMASK: i32 = 24;
const OFF_SHADOW: i32 = 32;
const OFF_TIME: i32 = 48;

/// a non-blocking write to an array element inside a clock domain
#[derive(Clone, Copy)]
struct LogEnt {
    var: VarId,
    off: u32,
    mask: u64,
    val: u64,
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

extern "C" fn rt_nba(ctx: *mut Ctx, var: i64, off: i64, mask: i64, x: i64) {
    unsafe { (*(*ctx).kernel).jit_nba(var as VarId, off as usize, mask as u64, x as u64) }
}

extern "C" fn rt_log(ctx: *mut Ctx, var: i64, off: i64, mask: i64, x: i64) {
    unsafe { (*(*ctx).log).push(LogEnt { var: var as VarId, off: off as u32, mask: mask as u64, val: x as u64 }) }
}

extern "C" fn rt_exec(ctx: *mut Ctx, st: i64) {
    unsafe { (*(*ctx).kernel).jit_exec(&*(st as *const Stmt)) }
}

/// a ** b in w bits; flags bit0: a signed, bit1: b signed
extern "C" fn rt_pow(a: i64, b: i64, w: i64, flags: i64) -> i64 {
    let w = w as u32;
    let m = mk(w) as u64;
    let sa = if flags & 1 != 0 { val::sext(a as u64, w) } else { a };
    let sb = if flags & 2 != 0 { val::sext(b as u64, w) } else { b };
    if flags & 2 != 0 && sb < 0 {
        let r: i64 = match sa {
            1 => 1,
            -1 => {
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

// ------------------------------------------------------------------ what can be compiled

struct Check<'a> {
    d: &'a Design,
    calls: Vec<FuncId_>,
    /// the process is edge-triggered (its NBAs go to a clock domain's shadow)
    edge: bool,
}
type FuncId_ = crate::ir::FuncId;

fn var_ok(v: &Var) -> bool {
    v.kind == VKind::Logic && v.w <= 128 && v.w > 0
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
            EK::Const(c) if (0..e.w).any(|i| c.bit(i) == (false, true)) => Err("high-impedance constant".into()),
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
                _ => Err(format!("system function {}", n)),
            },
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
                    if var.is_array() || !var_ok(var) {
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
                if var.is_array() || !var_ok(var) || self.d.is_forceable(*v) || self.d.is_four_state(*v) {
                    return Err(format!("target {}", var.name));
                }
                if nba && var.w > 64 && !self.edge {
                    return Err(format!("non-blocking assignment to {}-bit {}", var.w, var.name));
                }
                Ok(())
            }
            LV::Elem(v, idx) => {
                let var = &self.d.vars[*v as usize];
                if !var_ok(var) || idx.len() != var.udims.len() || self.d.is_forceable(*v) || self.d.is_four_state(*v) {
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
            LV::CElem(..) => Err("container element target".into()),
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
            _ => Err("statement kind".into()),
        }
    }
}

fn edge_only(d: &Design, p: &Proc) -> bool {
    match &p.sens {
        Some(sens) => !sens.is_empty() && sens.iter().all(|s| s.edge != Edge::Any && s.elem.is_none() && !d.vars[s.var as usize].is_array()),
        None => false,
    }
}

/// Why process `p` cannot be compiled (None if it can).
fn check_proc(d: &Design, p: &Proc) -> Option<String> {
    if p.sens.is_none() {
        return Some("not statically sensitive".into());
    }
    let mut c = Check { d, calls: Vec::new(), edge: edge_only(d, p) };
    c.s(&p.body, false).err()
}

// ------------------------------------------------------------------ code generation

struct Helpers {
    changed: FuncRef,
    nba: FuncRef,
    log: FuncRef,
    exec: FuncRef,
    pow: FuncRef,
}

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
    promoted: HashMap<(VarId, u32), Variable>,
    /// promoted variables the process may assign (written back at the end)
    written: Vec<(VarId, u32)>,
}

/// bytes per shadow entry: value (2 words), valid flag, padding
const SHADOW_STRIDE: i64 = 32;

/// processes inlined into one aggregate function at most
const JIT_CHUNK: usize = 32;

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
            } else {
                self.b.ins().band_imm(v, mk(w))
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
    fn b2i(&mut self, c: Value) -> Value {
        self.b.ins().uextend(I64, c)
    }
    /// 1 if v (of width w) is nonzero
    fn nz(&mut self, v: Value, w: u32) -> Value {
        let t = if w > 64 {
            let z = self.cw(w, 0);
            self.b.ins().icmp(IntCC::NotEqual, v, z)
        } else {
            self.b.ins().icmp_imm(IntCC::NotEqual, v, 0)
        };
        self.b2i(t)
    }
    /// a 64-bit value that is nonzero iff e is
    fn truth(&mut self, e: &Expr) -> Value {
        let v = self.e(e);
        if e.w > 64 {
            self.nz(v, e.w)
        } else {
            v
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
            None => self.b.ins().iadd_imm(self.slab, base * 8),
            Some(o) => {
                let t = self.b.ins().imul_imm(o, stride);
                let t = self.b.ins().iadd_imm(t, base * 8);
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
    fn lsb(&mut self, v: Value, w: u32) -> Value {
        let v = if w > 64 { self.b.ins().ireduce(I64, v) } else { v };
        self.b.ins().band_imm(v, 1)
    }
    /// shift left by a signed 64-bit amount (right for negative), 0 when out of range;
    /// x has the type of width w
    fn shift(&mut self, x: Value, o: Value, w: u32) -> Value {
        let bits = Self::bits(w) as i64;
        let neg = self.b.ins().icmp_imm(IntCC::SignedLessThan, o, 0);
        let no = self.b.ins().ineg(o);
        let amt = self.b.ins().select(neg, no, o);
        let l = self.b.ins().ishl(x, amt);
        let r = self.b.ins().ushr(x, amt);
        let res = self.b.ins().select(neg, r, l);
        let big = self.b.ins().icmp_imm(IntCC::UnsignedGreaterThanOrEqual, amt, bits);
        let z = self.cw(w, 0);
        self.b.ins().select(big, z, res)
    }
    fn to_i64(&mut self, e: &Expr) -> Value {
        let v = self.e(e);
        if e.s {
            self.sext(v, e.w)
        } else {
            v
        }
    }
    /// (in range, element offset) of an array index list
    fn elem_off(&mut self, v: VarId, idx: &[Expr]) -> (Value, Value) {
        let dims = self.d.vars[v as usize].udims.clone();
        let mut off = self.c(0);
        let mut ok: Option<Value> = None;
        for (k, (l, r)) in dims.iter().enumerate() {
            let size = ((l - r).unsigned_abs() + 1) as i64;
            let lo = *l.min(r);
            let i = self.to_i64(&idx[k]);
            let rel = self.b.ins().iadd_imm(i, -lo);
            let inb = self.b.ins().icmp_imm(IntCC::UnsignedLessThan, rel, size);
            ok = Some(match ok {
                None => inb,
                Some(o) => self.b.ins().band(o, inb),
            });
            let t = self.b.ins().imul_imm(off, size);
            off = self.b.ins().iadd(t, rel);
        }
        let ok = ok.unwrap_or_else(|| self.b.ins().icmp_imm(IntCC::Equal, off, 0));
        let z = self.c(0);
        let off = self.b.ins().select(ok, off, z);
        (ok, off)
    }
    fn slice_off(&mut self, idx: Option<&Expr>, mul: i64, c: i64) -> Value {
        match idx {
            None => self.c(c),
            Some(i) => {
                let iv = self.to_i64(i);
                let t = if mul == 1 { iv } else { self.b.ins().imul_imm(iv, mul) };
                self.b.ins().iadd_imm(t, c)
            }
        }
    }
    fn read_var(&mut self, v: VarId) -> Value {
        if let Some(&pv) = self.promoted.get(&(v, 0)) {
            return self.b.use_var(pv);
        }
        let w = self.d.vars[v as usize].w;
        let a = self.word_addr(v, None);
        self.load_w(w, a, 0)
    }

    fn e(&mut self, e: &Expr) -> Value {
        let w = e.w;
        match &e.k {
            EK::Const(v) => {
                let lo = v.a_word(0) & !v.b_word(0);
                let hi = if w > 64 { v.a_word(1) & !v.b_word(1) } else { 0 };
                let x = ((hi as u128) << 64 | lo as u128) as i128 & mkw(w);
                self.cw(w, x)
            }
            EK::Var(v) => self.read_var(*v),
            EK::Elem(v, idx) => {
                let vw = self.d.vars[*v as usize].w;
                if let Some(k) = const_elem(self.d, *v, idx) {
                    if let Some(&pv) = self.promoted.get(&(*v, k)) {
                        let x = self.b.use_var(pv);
                        return self.fit(x, vw, w, false);
                    }
                }
                let (ok, off) = self.elem_off(*v, idx);
                let a = self.word_addr(*v, Some(off));
                let x = self.load_w(vw, a, 0);
                let z = self.cw(vw, 0);
                let x = self.b.ins().select(ok, x, z);
                self.fit(x, vw, w, false)
            }
            EK::Slice { base, idx, mul, c } => {
                let bw = base.w;
                let bv = self.e(base);
                let bits = Self::bits(bw) as i64;
                let t = match idx {
                    None => {
                        if *c >= bits || *c <= -bits {
                            self.cw(bw, 0)
                        } else if *c >= 0 {
                            self.shr_c(bv, *c as u32)
                        } else {
                            self.shl_c(bv, (-*c) as u32)
                        }
                    }
                    Some(i) => {
                        let o = self.slice_off(Some(i), *mul, *c);
                        let no = self.b.ins().ineg(o);
                        self.shift(bv, no, bw)
                    }
                };
                // change type to the slice width
                let t = match (ty(bw) == I128, ty(w) == I128) {
                    (true, false) => self.b.ins().ireduce(I64, t),
                    (false, true) => self.b.ins().uextend(I128, t),
                    _ => t,
                };
                self.mask(t, w)
            }
            EK::Un(op, a) => {
                let av = self.e(a);
                let aw = a.w;
                match op {
                    UOp::Neg => {
                        let t = self.b.ins().ineg(av);
                        self.mask(t, w)
                    }
                    UOp::Not => {
                        let t = self.b.ins().bnot(av);
                        self.mask(t, w)
                    }
                    UOp::RAnd | UOp::RNand => {
                        let cc = if *op == UOp::RAnd { IntCC::Equal } else { IntCC::NotEqual };
                        let m = self.cw(aw, mkw(aw));
                        let t = self.b.ins().icmp(cc, av, m);
                        self.b2i(t)
                    }
                    UOp::ROr => self.nz(av, aw),
                    UOp::RNor | UOp::LNot => {
                        let t = self.nz(av, aw);
                        self.b.ins().bxor_imm(t, 1)
                    }
                    UOp::RXor => {
                        let t = self.popc(av, aw);
                        self.b.ins().band_imm(t, 1)
                    }
                    UOp::RXnor => {
                        let t = self.popc(av, aw);
                        let t = self.b.ins().bnot(t);
                        self.b.ins().band_imm(t, 1)
                    }
                }
            }
            EK::Bin(op, a, bb) => self.bin(*op, e, a, bb),
            EK::Cond(c, t, f) => {
                let cv = self.truth(c);
                let tv = self.e(t);
                let tv = self.fit(tv, t.w, w, false);
                let fv = self.e(f);
                let fv = self.fit(fv, f.w, w, false);
                self.b.ins().select(cv, tv, fv)
            }
            EK::Concat(parts) => {
                let mut acc = self.cw(w, 0);
                for p in parts {
                    let pv = self.e(p);
                    let pv = self.fit(pv, p.w, w, false);
                    let t = if p.w >= Self::bits(w) { self.cw(w, 0) } else { self.shl_c(acc, p.w) };
                    acc = self.b.ins().bor(t, pv);
                }
                acc
            }
            EK::Repl(n, a) => {
                let av = self.e(a);
                let av = self.fit(av, a.w, w, false);
                let mut acc = self.cw(w, 0);
                for _ in 0..*n {
                    let t = if a.w >= Self::bits(w) { self.cw(w, 0) } else { self.shl_c(acc, a.w) };
                    acc = self.b.ins().bor(t, av);
                }
                acc
            }
            EK::Ext(a) => {
                let av = self.e(a);
                self.fit(av, a.w, w, e.s)
            }
            EK::Inside(a, items) => {
                let av = self.e(a);
                let mut acc = self.c(0);
                for it in items {
                    let m = self.inside_item(av, a, it, true);
                    acc = self.b.ins().bor(acc, m);
                }
                acc
            }
            EK::Sys(n, args) => match n.as_str() {
                "$time" | "$stime" => {
                    let t = self.b.ins().load(I64, Self::fl(), self.ctx, OFF_TIME);
                    let t = self.fit(t, 64, w, false);
                    self.mask(t, w)
                }
                "$__2state" => {
                    let x = self.e(&args[0]);
                    self.fit(x, args[0].w, w, false)
                }
                "$isunknown" => self.c(0),
                "$countones" => {
                    let x = self.e(&args[0]);
                    let p = self.b.ins().popcnt(x);
                    self.fit(p, 64, w, false)
                }
                "$onehot" | "$onehot0" => {
                    let x = self.e(&args[0]);
                    let p = self.b.ins().popcnt(x);
                    let cc = if n == "$onehot" { IntCC::Equal } else { IntCC::UnsignedLessThanOrEqual };
                    let t = self.b.ins().icmp_imm(cc, p, 1);
                    self.b2i(t)
                }
                "$clog2" => {
                    let x = self.e(&args[0]);
                    let x1 = self.b.ins().iadd_imm(x, -1);
                    let lz = self.b.ins().clz(x1);
                    let c64 = self.c(64);
                    let r = self.b.ins().isub(c64, lz);
                    let small = self.b.ins().icmp_imm(IntCC::UnsignedLessThanOrEqual, x, 1);
                    let z = self.c(0);
                    let r = self.b.ins().select(small, z, r);
                    self.fit(r, 64, w, false)
                }
                _ => unreachable!(),
            },
            EK::Call(f, args) => {
                let func = &self.d.funcs[*f as usize];
                let ins: Vec<VarId> = func.args.iter().map(|a| a.1).collect();
                for (k, x) in args.iter().enumerate() {
                    let v = self.e(x);
                    if let Some(&var) = ins.get(k) {
                        let vw = self.d.vars[var as usize].w;
                        let v = self.fit(v, x.w, vw, x.s);
                        if let Some(&pv) = self.promoted.get(&(var, 0)) {
                            self.b.def_var(pv, v);
                        } else {
                            let a = self.word_addr(var, None);
                            self.store_w(vw, v, a, 0);
                            let z = self.cw(vw, 0);
                            self.store_w(vw, z, a, if vw > 64 { 16 } else { 8 });
                        }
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
                        self.fit(x, rw, w, false)
                    }
                    None => self.cw(w, 0),
                }
            }
            _ => unreachable!(),
        }
    }

    fn bin(&mut self, op: BOp, e: &Expr, a: &Expr, bb: &Expr) -> Value {
        let w = e.w;
        let av = self.e(a);
        let bv = self.e(bb);
        let (aw, bw) = (a.w, bb.w);
        match op {
            BOp::Add | BOp::Sub | BOp::Mul | BOp::And | BOp::Or | BOp::Xor | BOp::Xnor => {
                let x = self.fit(av, aw, w, false);
                let y = self.fit(bv, bw, w, false);
                let t = match op {
                    BOp::Add => self.b.ins().iadd(x, y),
                    BOp::Sub => self.b.ins().isub(x, y),
                    BOp::Mul => self.b.ins().imul(x, y),
                    BOp::And => self.b.ins().band(x, y),
                    BOp::Or => self.b.ins().bor(x, y),
                    BOp::Xor => self.b.ins().bxor(x, y),
                    _ => {
                        let t = self.b.ins().bxor(x, y);
                        self.b.ins().bnot(t)
                    }
                };
                self.mask(t, w)
            }
            BOp::Div | BOp::Mod => {
                let zero = self.b.ins().icmp_imm(IntCC::Equal, bv, 0);
                let one = self.c(1);
                let dv = self.b.ins().select(zero, one, bv);
                let r = if e.s {
                    let x = self.sext(av, w);
                    let y = self.sext(dv, w);
                    // avoid the MIN / -1 trap: x / -1 = -x, x % -1 = 0
                    let m1 = self.b.ins().icmp_imm(IntCC::Equal, y, -1);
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
                self.b.ins().select(zero, z, r)
            }
            BOp::Pow => {
                let ww = self.c(w as i64);
                let fl = self.c((a.s as i64) | ((bb.s as i64) << 1));
                let call = self.b.ins().call(self.h.pow, &[av, bv, ww, fl]);
                self.b.inst_results(call)[0]
            }
            BOp::Shl | BOp::Ashl | BOp::Shr | BOp::Ashr => {
                let x = self.fit(av, aw, w, false);
                // shift amount as u64, saturated
                let amt = if bw > 64 {
                    let hi = self.shr_c(bv, 64);
                    let hi = self.b.ins().ireduce(I64, hi);
                    let lo = self.b.ins().ireduce(I64, bv);
                    let big = self.b.ins().icmp_imm(IntCC::NotEqual, hi, 0);
                    let m = self.c(-1);
                    self.b.ins().select(big, m, lo)
                } else {
                    bv
                };
                if op == BOp::Ashr && e.s {
                    let bits = Self::bits(w) as i64;
                    let xs = self.sext(x, w);
                    let big = self.b.ins().icmp_imm(IntCC::UnsignedGreaterThanOrEqual, amt, bits - 1);
                    let cm = self.c(bits - 1);
                    let n = self.b.ins().select(big, cm, amt);
                    let t = self.b.ins().sshr(xs, n);
                    self.mask(t, w)
                } else {
                    let big = self.b.ins().icmp_imm(IntCC::UnsignedGreaterThanOrEqual, amt, w as i64);
                    let t = if matches!(op, BOp::Shr | BOp::Ashr) { self.b.ins().ushr(x, amt) } else { self.b.ins().ishl(x, amt) };
                    let t = self.mask(t, w);
                    let z = self.cw(w, 0);
                    self.b.ins().select(big, z, t)
                }
            }
            BOp::Eq | BOp::Ceq | BOp::Weq | BOp::Ne | BOp::Cne | BOp::Wne | BOp::Lt | BOp::Le | BOp::Gt | BOp::Ge => {
                let ow = aw.max(bw);
                let os = a.s && bb.s;
                let mut x = self.fit(av, aw, ow, os);
                let mut y = self.fit(bv, bw, ow, os);
                if os {
                    x = self.sext(x, ow);
                    y = self.sext(y, ow);
                }
                let (sc, uc) = match op {
                    BOp::Eq | BOp::Ceq | BOp::Weq => (IntCC::Equal, IntCC::Equal),
                    BOp::Ne | BOp::Cne | BOp::Wne => (IntCC::NotEqual, IntCC::NotEqual),
                    BOp::Lt => (IntCC::SignedLessThan, IntCC::UnsignedLessThan),
                    BOp::Le => (IntCC::SignedLessThanOrEqual, IntCC::UnsignedLessThanOrEqual),
                    BOp::Gt => (IntCC::SignedGreaterThan, IntCC::UnsignedGreaterThan),
                    _ => (IntCC::SignedGreaterThanOrEqual, IntCC::UnsignedGreaterThanOrEqual),
                };
                let r = self.b.ins().icmp(if os { sc } else { uc }, x, y);
                self.b2i(r)
            }
            BOp::LAnd | BOp::LOr | BOp::Impl | BOp::Equiv => {
                let x = self.nz(av, aw);
                let y = self.nz(bv, bw);
                match op {
                    BOp::LAnd => self.b.ins().band(x, y),
                    BOp::LOr => self.b.ins().bor(x, y),
                    BOp::Impl => {
                        let nx = self.b.ins().bxor_imm(x, 1);
                        self.b.ins().bor(nx, y)
                    }
                    _ => {
                        let t = self.b.ins().icmp(IntCC::Equal, x, y);
                        self.b2i(t)
                    }
                }
            }
        }
    }

    /// does `sv` (the value of `sel`) match a case/inside item; `wild`: x/z bits
    /// of constant items are wildcards
    fn inside_item(&mut self, sv: Value, sel: &Expr, it: &InsideItem, wild: bool) -> Value {
        match it {
            InsideItem::Val(x) => self.match_val(sv, sel.w, x, if wild { 2 } else { 0 }),
            InsideItem::Range(lo, hi) => {
                let s = sel.s && lo.s && hi.s;
                let l = self.e(lo);
                let h = self.e(hi);
                let (x, l, h) = if s {
                    let x = self.sext(sv, sel.w);
                    let l = self.sext(l, lo.w);
                    let h = self.sext(h, hi.w);
                    (x, l, h)
                } else {
                    (sv, l, h)
                };
                let (ge, le) = if s { (IntCC::SignedGreaterThanOrEqual, IntCC::SignedLessThanOrEqual) } else { (IntCC::UnsignedGreaterThanOrEqual, IntCC::UnsignedLessThanOrEqual) };
                let a = self.b.ins().icmp(ge, x, l);
                let b = self.b.ins().icmp(le, x, h);
                let t = self.b.ins().band(a, b);
                self.b2i(t)
            }
        }
    }

    /// kind: 0 = case (x/z never match), 1 = casez (z wild), 2 = casex/inside (x and z wild)
    fn match_val(&mut self, sv: Value, w: u32, x: &Expr, kind: u8) -> Value {
        if let EK::Const(v) = &x.k {
            let (a, b) = (v.a_word(0), v.b_word(0));
            let dc = match kind {
                1 => b & !a,
                2 => b,
                _ => 0,
            };
            let care = (mk(w) as u64) & !dc;
            if b & care != 0 {
                return self.c(0);
            }
            let t = self.b.ins().band_imm(sv, care as i64);
            let r = self.b.ins().icmp_imm(IntCC::Equal, t, (a & care) as i64);
            return self.b2i(r);
        }
        let xv = self.e(x);
        let r = self.b.ins().icmp(IntCC::Equal, sv, xv);
        self.b2i(r)
    }

    // ---------------------------------------------------------- stores

    fn lv_width(&self, l: &LV) -> u32 {
        match l {
            LV::Var(v) | LV::Elem(v, _) => self.d.vars[*v as usize].w,
            LV::Slice { w, .. } => *w,
            LV::Concat(p) => p.iter().map(|x| x.1).sum(),
            LV::CElem(..) => unreachable!("container element in compiled code"),
        }
    }

    /// store value v of width vw into l
    fn store(&mut self, l: &LV, v: Value, vw: u32, nba: bool) {
        let lw = self.lv_width(l);
        let v = self.fit(v, vw, lw, false);
        match l {
            LV::Concat(parts) => {
                let mut pos = lw;
                for (pl, pw) in parts {
                    pos -= pw;
                    let t = if pos > 0 { self.shr_c(v, pos) } else { v };
                    let t = self.fit(t, lw, *pw, false);
                    self.store(pl, t, *pw, nba);
                }
            }
            _ => {
                let m = self.cw(lw, -1);
                self.store_masked(l, m, v, nba)
            }
        }
    }

    /// masked store: m and v have the type of the target's width
    fn store_masked(&mut self, l: &LV, m: Value, v: Value, nba: bool) {
        match l {
            LV::Var(x) => self.write(*x, None, m, v, nba),
            LV::Elem(x, idx) => {
                if !nba {
                    if let Some(k) = const_elem(self.d, *x, idx) {
                        if let Some(&pv) = self.promoted.get(&(*x, k)) {
                            let vw = self.d.vars[*x as usize].w;
                            let m = self.mask(m, vw);
                            let v = self.b.ins().band(v, m);
                            let cur = self.b.use_var(pv);
                            let nm = self.b.ins().bnot(m);
                            let kept = self.b.ins().band(cur, nm);
                            let nv = self.b.ins().bor(kept, v);
                            self.b.def_var(pv, nv);
                            return;
                        }
                    }
                }
                let (ok, off) = self.elem_off(*x, idx);
                let (then, cont) = (self.block(), self.block());
                self.b.ins().brif(ok, then, &[], cont, &[]);
                self.b.switch_to_block(then);
                self.write(*x, Some(off), m, v, nba);
                self.b.ins().jump(cont, &[]);
                self.b.switch_to_block(cont);
            }
            LV::Slice { base, idx, mul, c, w, bw } => {
                let o = self.slice_off(idx.as_ref(), *mul, *c);
                let m = self.mask(m, *w);
                let m = self.fit(m, *w, *bw, false);
                let v = self.fit(v, *w, *bw, false);
                let m = self.shift(m, o, *bw);
                let m = self.mask(m, *bw);
                let v = self.shift(v, o, *bw);
                self.store_masked(base, m, v, nba)
            }
            LV::Concat(_) => {
                let w = self.lv_width(l);
                self.store(l, v, w, nba)
            }
            LV::CElem(..) => unreachable!("container element in compiled code"),
        }
    }

    /// masked write of element `off` (None = scalar) of variable x
    fn write(&mut self, x: VarId, off: Option<Value>, m: Value, v: Value, nba: bool) {
        let vw = self.d.vars[x as usize].w;
        let full = vw <= 64 && self.iconst_of(m).map_or(false, |c| (c as u64) & val::mask(vw) == val::mask(vw));
        let m = self.mask(m, vw);
        let v = self.b.ins().band(v, m);
        if !nba && off.is_none() {
            if let Some(&pv) = self.promoted.get(&(x, 0)) {
                let cur = self.b.use_var(pv);
                let nm = self.b.ins().bnot(m);
                let kept = self.b.ins().band(cur, nm);
                let nv = self.b.ins().bor(kept, v);
                self.b.def_var(pv, nv);
                return;
            }
        }
        let xv = self.c(x as i64);
        let offv = match off {
            Some(o) => o,
            None => self.c(0),
        };
        if nba && !self.in_ff {
            self.b.ins().call(self.h.nba, &[self.ctx, xv, offv, m, v]);
            return;
        }
        if nba && off.is_some() {
            self.b.ins().call(self.h.log, &[self.ctx, xv, offv, m, v]);
            return;
        }
        if nba && full {
            // whole-variable write in a clock domain: the shadow takes the value as is
            let sh = self.b.ins().load(I64, Self::fl(), self.ctx, OFF_SHADOW);
            let sh = self.b.ins().iadd_imm(sh, x as i64 * SHADOW_STRIDE);
            self.store_w(vw, v, sh, 0);
            let one = self.c(1);
            self.b.ins().store(Self::fl(), one, sh, 16);
            return;
        }
        if nba {
            // scalar in a clock domain: shadow copy, valid flag
            let sh = self.b.ins().load(I64, Self::fl(), self.ctx, OFF_SHADOW);
            let sh = self.b.ins().iadd_imm(sh, x as i64 * SHADOW_STRIDE);
            let valid = self.b.ins().load(I64, Self::fl(), sh, 16);
            let shv = self.load_w(vw, sh, 0);
            let a = self.word_addr(x, None);
            let cur = self.load_w(vw, a, 0);
            let cur = self.b.ins().select(valid, shv, cur);
            let nm = self.b.ins().bnot(m);
            let kept = self.b.ins().band(cur, nm);
            let nv = self.b.ins().bor(kept, v);
            self.store_w(vw, nv, sh, 0);
            let one = self.c(1);
            self.b.ins().store(Self::fl(), one, sh, 16);
            return;
        }
        self.slab_write(x, off, offv, m, v)
    }

    /// blocking masked write to the slab with change detection and notification.
    /// The JIT runs only in 2-state mode, where the kernel guarantees that the
    /// b plane of every variable is zero, so only the a plane is touched.
    fn slab_write(&mut self, x: VarId, off: Option<Value>, offv: Value, m: Value, v: Value) {
        let vw = self.d.vars[x as usize].w;
        let xv = self.c(x as i64);
        let a = self.word_addr(x, off);
        let oa = self.load_w(vw, a, 0);
        let nm = self.b.ins().bnot(m);
        let kept = self.b.ins().band(oa, nm);
        let na = self.b.ins().bor(kept, v);
        let flags = self.b.ins().load(I64, Self::fl(), self.ctx, OFF_FLAGS);
        let f = self.b.ins().uload8(I64, Self::fl(), flags, x as i32);
        let fm = self.b.ins().load(I64, Self::fl(), self.ctx, OFF_FMASK);
        let t = self.b.ins().band(f, fm);
        let (watched, notify, cont) = (self.block(), self.block(), self.block());
        // unobserved variable (the common case): plain store
        self.store_w(vw, na, a, 0);
        self.b.ins().brif(t, watched, &[], cont, &[]);
        self.b.switch_to_block(watched);
        let ch = self.b.ins().icmp(IntCC::NotEqual, na, oa);
        self.b.ins().brif(ch, notify, &[], cont, &[]);
        self.b.switch_to_block(notify);
        let old2 = self.lsb(oa, vw);
        let new2 = self.lsb(na, vw);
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
                LV::Slice { base, idx, .. } => lv_ok(cg, base) && idx.as_ref().map_or(true, pure),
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
        let mut l: Vec<((VarId, u32), Variable)> = self.promoted.iter().map(|(a, b)| (*a, *b)).collect();
        l.sort_by_key(|x| x.0);
        for ((v, k), pv) in l {
            let w = self.d.vars[v as usize].w;
            let off = if self.d.vars[v as usize].is_array() { Some(self.c(k as i64)) } else { None };
            let a = self.word_addr(v, off);
            let x = self.load_w(w, a, 0);
            self.b.def_var(pv, x);
        }
    }

    fn flush_promoted(&mut self) {
        let l: Vec<((VarId, u32), Variable)> = self.written.iter().filter_map(|v| self.promoted.get(v).map(|p| (*v, *p))).collect();
        for ((v, k), pv) in l {
            let w = self.d.vars[v as usize].w;
            let x = self.b.use_var(pv);
            let z = self.c(k as i64);
            let m = self.cw(w, -1);
            let off = if self.d.vars[v as usize].is_array() { Some(z) } else { None };
            self.slab_write(v, off, z, m, x);
        }
    }

    // ---------------------------------------------------------- statements

    fn s(&mut self, s: &Stmt) {
        match s {
            Stmt::Block(_, l) => {
                for x in l {
                    self.s(x)
                }
            }
            Stmt::Line(_, x) => self.s(x),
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
                let pvs: Vec<Variable> = vars.iter().map(|v| self.promoted[v]).collect();
                let old: Vec<Value> = pvs.iter().map(|p| self.b.use_var(*p)).collect();
                self.s(a);
                let tv: Vec<Value> = pvs.iter().map(|p| self.b.use_var(*p)).collect();
                for (p, o) in pvs.iter().zip(&old) {
                    self.b.def_var(*p, *o);
                }
                self.s(b);
                for (k, p) in pvs.iter().enumerate() {
                    let fv = self.b.use_var(*p);
                    let x = self.b.ins().select(cv, tv[k], fv);
                    self.b.def_var(*p, x);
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
                    CaseKind::Casex | CaseKind::Inside => 2,
                };
                for (labels, body) in items {
                    let mut c = self.c(0);
                    for it in labels {
                        let m = match it {
                            InsideItem::Val(x) => self.match_val(sv, sel.w, x, k),
                            r => self.inside_item(sv, sel, r, true),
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
                let nv = self.to_i64(n);
                self.b.ins().stack_store(I64, nv, slot, 0);
                let (head, bb, cont, exit) = (self.block(), self.block(), self.block(), self.block());
                self.b.ins().jump(head, &[]);
                self.b.switch_to_block(head);
                let k = self.b.ins().stack_load(I64, I64, slot, 0);
                let more = self.b.ins().icmp_imm(IntCC::SignedGreaterThan, k, 0);
                self.b.ins().brif(more, bb, &[], exit, &[]);
                self.b.switch_to_block(bb);
                self.loops.push((cont, exit));
                self.s(body);
                self.loops.pop();
                self.b.ins().jump(cont, &[]);
                self.b.switch_to_block(cont);
                let k = self.b.ins().stack_load(I64, I64, slot, 0);
                let k1 = self.b.ins().iadd_imm(k, -1);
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
            Stmt::Sys(..) => {
                // the interpreter sees the slab: flush promoted variables around the call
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

struct Domain {
    /// runs all member processes
    run: Fun,
    /// commits the shadow copies of the scalars the members assign with <=
    commit: Fun,
    pending: bool,
}

pub struct Jit {
    _module: JITModule,
    nprocs: usize,
    first_domain: ProcId,
    procs: Vec<Option<Fun>>,
    domains: Vec<Domain>,
    /// runs the compiled acyclic combinational processes in level order
    settle: Fun,
    ctx: Box<Ctx>,
    _shadow: Box<[u64]>,
    log: Box<Vec<LogEnt>>,
    pub report: Vec<String>,
}

impl Jit {
    fn enter(&mut self, k: &mut Kernel, fmask: u64) {
        self.ctx.slab = k.slab.as_mut_ptr();
        self.ctx.kernel = k as *mut Kernel;
        self.ctx.flags = k.jit_flags.as_ptr();
        self.ctx.fmask = fmask;
        self.ctx.time = k.time;
    }
}

impl crate::sim::JitHook for Jit {
    fn run(&mut self, k: &mut Kernel, p: ProcId) -> bool {
        let pi = p as usize;
        if pi < self.nprocs {
            match self.procs[pi] {
                Some(f) => {
                    self.enter(k, 3);
                    f(&mut *self.ctx);
                    true
                }
                None => false,
            }
        } else {
            let d = (p - self.first_domain) as usize;
            self.enter(k, 1);
            k.skip_internal = true;
            (self.domains[d].run)(&mut *self.ctx);
            k.skip_internal = false;
            if !self.domains[d].pending {
                self.domains[d].pending = true;
                k.nba.push(Nba::Jit(d as u32));
            }
            true
        }
    }

    fn commit(&mut self, k: &mut Kernel, dom: u32) {
        let d = dom as usize;
        self.domains[d].pending = false;
        k.skip_internal = true;
        self.enter(k, 1);
        (self.domains[d].commit)(&mut *self.ctx);
        if !self.log.is_empty() {
            for i in 0..self.log.len() {
                let e = self.log[i];
                k.jit_write(e.var, e.off as usize, e.mask, e.val);
            }
            self.log.clear();
        }
        k.skip_internal = false;
    }

    fn settle(&mut self, k: &mut Kernel) {
        k.skip_internal = true;
        self.enter(k, 1);
        (self.settle)(&mut *self.ctx);
        k.skip_internal = false;
    }
}

/// Compile what can be compiled and attach the JIT to the kernel.
pub fn install(k: &mut Kernel) -> Result<Vec<String>, String> {
    let d = k.d.clone();
    let mut report = Vec::new();
    let nprocs = d.procs.len();
    let (levels, cyclic) = comb_analysis(&d);
    // what compiles
    let mut ok = vec![false; nprocs];
    for (i, p) in d.procs.iter().enumerate() {
        match check_proc(&d, p) {
            None => ok[i] = true,
            Some(why) => {
                if p.sens.is_some() {
                    report.push(format!("interpreted: {} ({})", p.name, why))
                }
            }
        }
    }
    // clock domains: compiled processes sensitive to edges of scalars only
    let mut dom_key: Vec<(VarId, Edge)> = Vec::new();
    let mut dom_members: Vec<Vec<usize>> = Vec::new();
    let mut in_domain = vec![false; nprocs];
    for (i, p) in d.procs.iter().enumerate() {
        if !ok[i] {
            continue;
        }
        let sens = p.sens.as_ref().unwrap();
        if !edge_only(&d, p) {
            continue;
        }
        in_domain[i] = true;
        for s in sens {
            let key = (s.var, s.edge);
            let di = match dom_key.iter().position(|x| *x == key) {
                Some(x) => x,
                None => {
                    dom_key.push(key);
                    dom_members.push(Vec::new());
                    dom_key.len() - 1
                }
            };
            dom_members[di].push(i);
        }
    }
    let settled: Vec<bool> = (0..nprocs).map(|i| ok[i] && levels[i].is_some() && !cyclic[i]).collect();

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
    let mut module = JITModule::new(jb);
    let mut decl = |module: &mut JITModule, name: &str, nargs: usize, ret: bool| -> FuncId {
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
    let h_nba = decl(&mut module, "rt_nba", 5, false);
    let h_log = decl(&mut module, "rt_log", 5, false);
    let h_exec = decl(&mut module, "rt_exec", 2, false);
    let h_pow = decl(&mut module, "rt_pow", 4, true);
    let base: Vec<usize> = (0..d.vars.len()).map(|v| k.var_base(v as VarId).0).collect();
    // register promotion: no other code runs while a compiled process runs
    // (calls into the interpreter flush and reload), so every scalar it uses
    // can live in an SSA variable; assigned ones are written back at the end
    let promotable: Vec<bool> = d.vars.iter().map(|v| !v.is_array() && var_ok(v)).collect();
    let mut fctx = FunctionBuilderContext::new();
    let t_start = std::time::Instant::now();
    let timing = std::env::var("TALOS_JIT_TIME").is_ok();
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
        let mut cx = module.make_context();
        cx.func.signature.params.push(AbiParam::new(I64));
        let h = Helpers {
            changed: module.declare_func_in_func(h_changed, &mut cx.func),
            nba: module.declare_func_in_func(h_nba, &mut cx.func),
            log: module.declare_func_in_func(h_log, &mut cx.func),
            exec: module.declare_func_in_func(h_exec, &mut cx.func),
            pow: module.declare_func_in_func(h_pow, &mut cx.func),
        };
        {
            let mut b = FunctionBuilder::new(&mut cx.func, &mut fctx);
            let entry = b.create_block();
            b.append_block_params_for_function_params(entry);
            b.switch_to_block(entry);
            let cp = b.block_params(entry)[0];
            let slab = b.ins().load(I64, MemFlags::trusted(), cp, OFF_SLAB);
            let (keys, written) = promo_keys(&d, &[&d.procs[i].body], &promotable);
            let promoted: HashMap<(VarId, u32), Variable> = keys.iter().map(|k| (*k, b.declare_var(ty(d.vars[k.0 as usize].w)))).collect();
            let mut cg = Cg { b, d: &d, base: &base, ctx: cp, slab, h, in_ff: in_domain[i], loops: Vec::new(), rets: Vec::new(), promoted, written };
            cg.load_promoted();
            cg.s(&d.procs[i].body);
            cg.flush_promoted();
            cg.b.ins().return_(&[]);
            cg.b.seal_all_blocks();
            cg.b.finalize(module.isa().frontend_config());
        }
        if std::env::var("TALOS_JIT_DUMP").map_or(false, |x| x == format!("p{}", i)) {
            eprintln!("{}", cx.func.display());
        }
        let id = module.declare_function(&format!("p{}", i), Linkage::Local, &cx.func.signature).map_err(|e| e.to_string())?;
        module.define_function(id, &mut cx).map_err(|e| format!("cranelift ({}): {:?}", d.procs[i].name, e))?;
        module.clear_context(&mut cx);
        ids.insert(i, id);
        report.push(format!("compiled: p{} {} line {}{}", i, d.procs[i].name, d.procs[i].loc.line, if in_domain[i] { " (clock domain)" } else { "" }));
    }
    // settle order
    let mut order: Vec<usize> = (0..nprocs).filter(|&i| settled[i]).collect();
    order.sort_by_key(|&i| levels[i].unwrap());

    // aggregate functions: domain run (all members), domain commit (shadow ->
    // slab), settle (all settled processes in level order)
    // process bodies are inlined so values flow between processes in registers
    let mut agg = |module: &mut JITModule, name: &str, calls: &[usize], commit: &[VarId], in_ff: bool, subs: &[FuncId]| -> Result<FuncId, String> {
        let mut cx = module.make_context();
        cx.func.signature.params.push(AbiParam::new(I64));
        let h = Helpers {
            changed: module.declare_func_in_func(h_changed, &mut cx.func),
            nba: module.declare_func_in_func(h_nba, &mut cx.func),
            log: module.declare_func_in_func(h_log, &mut cx.func),
            exec: module.declare_func_in_func(h_exec, &mut cx.func),
            pow: module.declare_func_in_func(h_pow, &mut cx.func),
        };
        let sub_refs: Vec<FuncRef> = subs.iter().map(|f| module.declare_func_in_func(*f, &mut cx.func)).collect();
        {
            let mut b = FunctionBuilder::new(&mut cx.func, &mut fctx);
            let entry = b.create_block();
            b.append_block_params_for_function_params(entry);
            b.switch_to_block(entry);
            let cp = b.block_params(entry)[0];
            let slab = b.ins().load(I64, MemFlags::trusted(), cp, OFF_SLAB);
            let bodies: Vec<&Stmt> = calls.iter().map(|&i| &d.procs[i].body).collect();
            let (keys, written) = promo_keys(&d, &bodies, &promotable);
            let promoted: HashMap<(VarId, u32), Variable> = keys.iter().map(|k| (*k, b.declare_var(ty(d.vars[k.0 as usize].w)))).collect();
            let mut cg = Cg { b, d: &d, base: &base, ctx: cp, slab, h, in_ff, loops: Vec::new(), rets: Vec::new(), promoted, written };
            for &v in commit {
                let vw = d.vars[v as usize].w;
                let sh = cg.b.ins().load(I64, Cg::fl(), cp, OFF_SHADOW);
                let sh = cg.b.ins().iadd_imm(sh, v as i64 * SHADOW_STRIDE);
                let valid = cg.b.ins().load(I64, Cg::fl(), sh, 16);
                let (yes, next) = (cg.block(), cg.block());
                cg.b.ins().brif(valid, yes, &[], next, &[]);
                cg.b.switch_to_block(yes);
                let z = cg.c(0);
                cg.b.ins().store(Cg::fl(), z, sh, 16);
                let x = cg.load_w(vw, sh, 0);
                let m = cg.cw(vw, -1);
                cg.slab_write(v, None, z, m, x);
                cg.b.ins().jump(next, &[]);
                cg.b.switch_to_block(next);
            }
            for f in &sub_refs {
                cg.b.ins().call(*f, &[cp]);
            }
            if !bodies.is_empty() {
                cg.load_promoted();
                for body in &bodies {
                    cg.s(body);
                }
                cg.flush_promoted();
            }
            cg.b.ins().return_(&[]);
            cg.b.seal_all_blocks();
            cg.b.finalize(module.isa().frontend_config());
        }
        if std::env::var("TALOS_JIT_DUMP").map_or(false, |x| x == name) {
            eprintln!("{}", cx.func.display());
        }
        let id = module.declare_function(name, Linkage::Local, &cx.func.signature).map_err(|e| e.to_string())?;
        module.define_function(id, &mut cx).map_err(|e| format!("cranelift ({}): {:?}", name, e))?;
        module.clear_context(&mut cx);
        Ok(id)
    };
    if timing {
        eprintln!("jit: processes {:.3}s", t_start.elapsed().as_secs_f64());
    }
    // large units are split into chunks: Cranelift compile time grows faster
    // than linearly with function size
    let mut chunked = |module: &mut JITModule, name: &str, calls: &[usize], commit: &[VarId], in_ff: bool| -> Result<FuncId, String> {
        let jit_chunk = std::env::var("TALOS_JIT_CHUNK").ok().and_then(|x| x.parse().ok()).unwrap_or(JIT_CHUNK);
        if calls.len() <= jit_chunk {
            return agg(module, name, calls, commit, in_ff, &[]);
        }
        let mut subs = Vec::new();
        for (k, c) in calls.chunks(jit_chunk).enumerate() {
            subs.push(agg(module, &format!("{}_{}", name, k), c, &[], in_ff, &[])?);
        }
        agg(module, name, &[], commit, in_ff, &subs)
    };
    let settle_id = chunked(&mut module, "settle", &order, &[], false)?;
    if timing {
        eprintln!("jit: settle {:.3}s", t_start.elapsed().as_secs_f64());
    }
    let mut dom_ids = Vec::new();
    for di in 0..dom_key.len() {
        let mut nba_vars = Vec::new();
        for &i in &dom_members[di] {
            let mut w = Vec::new();
            nba_targets(&d.procs[i].body, &mut w);
            for v in w {
                if !d.vars[v as usize].is_array() && !nba_vars.contains(&v) {
                    nba_vars.push(v);
                }
            }
        }
        let run = chunked(&mut module, &format!("d{}_run", di), &dom_members[di], &[], true)?;
        let commit = chunked(&mut module, &format!("d{}_commit", di), &[], &nba_vars, false)?;
        dom_ids.push((run, commit));
    }
    module.finalize_definitions().map_err(|e| e.to_string())?;
    if timing {
        eprintln!("jit: total {:.3}s", t_start.elapsed().as_secs_f64());
    }
    let get = |module: &JITModule, id: FuncId| -> Fun { unsafe { std::mem::transmute::<*const u8, Fun>(module.get_finalized_function(id)) } };
    let procs: Vec<Option<Fun>> = (0..nprocs).map(|i| if ok[i] && !in_domain[i] { Some(get(&module, ids[&i])) } else { None }).collect();
    let settle = get(&module, settle_id);
    let nsettled = order.len();

    // kernel wiring
    let first_domain = k.jit_add_procs(dom_key.len());
    let mut domains = Vec::new();
    for (di, key) in dom_key.iter().enumerate() {
        domains.push(Domain { run: get(&module, dom_ids[di].0), commit: get(&module, dom_ids[di].1), pending: false });
        k.static_waiters[key.0 as usize].push(crate::sim::StaticWaiter { proc: first_domain + di as ProcId, edge: key.1, elem: None, internal: false });
    }
    for ws in k.static_waiters.iter_mut() {
        ws.retain(|w| (w.proc as usize) >= nprocs || !in_domain[w.proc as usize]);
        for w in ws.iter_mut() {
            if (w.proc as usize) < nprocs && settled[w.proc as usize] {
                w.internal = true;
            }
        }
    }
    // compiled code keeps only the a plane of what it writes: the kernel must
    // never store x/z into those variables
    for i in 0..nprocs {
        if ok[i] {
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
    let ncomp = ok.iter().filter(|x| **x).count();
    report.insert(
        0,
        format!(
            "jit: {} of {} static processes compiled; {} clock domain(s), {} combinational processes settled",
            ncomp,
            d.procs.iter().filter(|p| p.sens.is_some()).count(),
            domains.len(),
            nsettled
        ),
    );
    let mut shadow = vec![0u64; d.vars.len() * (SHADOW_STRIDE as usize / 8)].into_boxed_slice();
    let mut log = Box::new(Vec::with_capacity(64));
    let ctx = Box::new(Ctx {
        slab: std::ptr::null_mut(),
        kernel: std::ptr::null_mut(),
        flags: std::ptr::null(),
        fmask: 3,
        shadow: shadow.as_mut_ptr(),
        log: &mut *log as *mut Vec<LogEnt>,
        time: 0,
    });
    k.jit = Some(Box::new(Jit { _module: module, nprocs, first_domain, procs, domains, settle, ctx, _shadow: shadow, log, report: Vec::new() }));
    Ok(report)
}

/// variables assigned with <= in a statement
fn nba_targets(s: &Stmt, out: &mut Vec<VarId>) {
    fn lv(l: &LV, out: &mut Vec<VarId>) {
        match l {
            LV::Var(v) | LV::Elem(v, _) => out.push(*v),
            LV::Slice { base, .. } => lv(base, out),
            LV::Concat(p) => p.iter().for_each(|(x, _)| lv(x, out)),
            LV::CElem(b, _) => out.extend(crate::ir::root_var(b)),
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
            }
        }
        fn timing(&mut self, t: &Timing) {
            match t {
                Timing::Delay(e) => self.e(e),
                Timing::Event(terms) => {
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
                Stmt::Trigger(v) => mark(self.own, *v, self.p),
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
/// returns (keys, keys possibly written)
fn promo_keys(d: &Design, bodies: &[&Stmt], promotable: &[bool]) -> (Vec<(VarId, u32)>, Vec<(VarId, u32)>) {
    let mut keys = Vec::new();
    let mut acc = Vec::new();
    let mut wr = Vec::new();
    for b in bodies {
        for v in stmt_refs(d, b) {
            if promotable[v as usize] {
                keys.push((v, 0));
            }
        }
        stmt_reads(b, &mut acc, d);
        stmt_writes(b, &mut wr, d);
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
    let mut written: Vec<(VarId, u32)> = wr
        .iter()
        .map(|s| (s.var, if d.vars[s.var as usize].is_array() { s.elem.unwrap_or(u32::MAX) } else { 0 }))
        .filter(|k| keys.binary_search(k).is_ok())
        .collect();
    written.sort_unstable();
    written.dedup();
    (keys, written)
}
