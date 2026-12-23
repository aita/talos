//! Expression evaluation and execution of timing-free statements.
//!
//! The evaluator is generic over an `Env` that owns variable storage, so the same
//! code serves the simulator and constant evaluation during elaboration.

use crate::fmt;
use crate::heap::Obj;
use crate::ir::*;
use crate::value::{self as val, V};

#[derive(Debug, Clone, PartialEq)]
pub enum Flow {
    Normal,
    Break,
    Continue,
    Return,
    Disable(BlockId),
    Finish,
}

/// A resolved write target: element `off` of `var`, bits [lo, lo+n) (or all bits when full).
#[derive(Debug, Clone)]
pub struct Target {
    pub var: VarId,
    pub off: usize,
    pub lo: i64,
    pub n: u32,
    pub full: bool,
    /// false when an index was x/z or out of range: the write is dropped
    pub valid: bool,
    /// an element of a container in the heap (handle, key); `var` is the
    /// variable at the root of the container
    pub cel: Option<(u64, crate::heap::Key, std::rc::Rc<CTy>)>,
}

pub trait Env {
    /// a statement is about to run (VPI statement callbacks), when
    /// `stmt_hook_on`
    fn stmt_hook_on(&self) -> bool {
        false
    }
    fn stmt_hook(&mut self, _s: &Stmt) {}
    fn var(&self, v: VarId) -> &Var;
    fn func(&self, f: FuncId) -> &Func;
    fn get(&mut self, v: VarId, off: usize) -> V;
    fn put(&mut self, v: VarId, off: usize, x: V);
    fn put_bits(&mut self, v: VarId, off: usize, lo: i64, n: u32, x: &V) {
        let w = self.var(v).w;
        let mut cur = self.get(v, off);
        val::set_bits(&mut cur, w, lo, n, x);
        self.put(v, off, cur);
    }
    fn time(&self) -> u64 {
        0
    }
    /// the hidden strength variable of a net with strength (for %v)
    fn str_var(&self, _v: VarId) -> Option<VarId> {
        None
    }
    fn random(&mut self) -> u32 {
        0
    }
    /// state of the implicit seed of $random (k = 0) / $urandom (k = 1)
    fn seed(&mut self, _k: usize) -> Option<&mut i32> {
        None
    }
    /// system task with side effects (display etc.); returns Flow::Finish to stop
    fn systask(&mut self, _name: &str, _args: &[SysArg], _scope: &str, _loc: crate::ast::Loc) -> Result<Flow, String> {
        Err("system tasks are not allowed here".into())
    }
    /// non-pure system function ($fopen, $test$plusargs ...)
    fn sysfunc(&mut self, name: &str, _args: &[Expr], _w: u32) -> Result<V, String> {
        Err(format!("unsupported system function {}", name))
    }
    fn nba(&mut self, _targets: Vec<(Target, V)>, _delay: Option<u64>) -> Result<(), String> {
        Err("non-blocking assignment not allowed here".into())
    }
    /// non-blocking assignment whose update waits for `count` occurrences of
    /// an event (`a <= repeat (count) @(e) b`)
    fn nba_ev(&mut self, _targets: Vec<(Target, V)>, _terms: &[EvTerm], _count: u64) -> Result<(), String> {
        Err("non-blocking assignment not allowed here".into())
    }
    /// `nba_ev`, the update made `skew` ticks after the last occurrence
    fn nba_ev_skew(&mut self, _targets: Vec<(Target, V)>, _terms: &[EvTerm], _count: u64, _skew: u64) -> Result<(), String> {
        Err("synchronous drive not allowed here".into())
    }
    /// a synchronous drive with an edge skew: after `count` events of
    /// `terms`, unless `cond` holds then, after the next event of `then`;
    /// the update is applied `skew` later
    fn nba_ev_then(&mut self, _targets: Vec<(Target, V)>, _terms: &[EvTerm], _count: u64, _then: &[EvTerm], _cond: &Expr, _skew: u64) -> Result<(), String> {
        Err("a synchronous drive is not supported here".into())
    }
    /// event object `h` was triggered (its state is updated): wake up its
    /// waiters
    fn ev_fired(&mut self, _h: u64) -> Result<(), String> {
        Ok(())
    }
    /// `->> [#d] e`: trigger event object `h` in the NBA region (of the time
    /// step `delay` ticks ahead)
    fn ev_nb(&mut self, _h: u64, _delay: Option<u64>) -> Result<(), String> {
        Err("nonblocking event trigger not allowed here".into())
    }
    /// state of the random generator of process object `h` (None or not a
    /// live process: the running process) for randomize(), std::randomize(),
    /// $urandom: get_randstate / set_randstate / srandom
    fn rng_get(&mut self, _h: Option<u64>) -> u64 {
        0
    }
    fn rng_set(&mut self, _h: Option<u64>, _s: u64) {}
    /// %t formatting for a call in `scope`: (scope time unit, $timeformat units,
    /// precision, suffix, minimum width); None = plain decimal
    fn time_format(&self, _scope: &str) -> Option<(i32, i32, usize, String, usize)> {
        None
    }
    fn call_depth(&mut self) -> &mut u32;
    /// the store of dynamic objects
    fn heap(&mut self) -> &mut crate::heap::Heap;
    /// the contents of the container held by `v` changed
    fn touch(&mut self, _v: VarId) {}
    /// classes of the design
    fn classes(&self) -> &[ClassRt] {
        &[]
    }
    /// the pseudo variable standing for the heap (see Design::heap_var)
    fn heap_var(&self) -> Option<VarId> {
        None
    }
    /// a warning at run time
    fn warn(&mut self, msg: &str) {
        eprintln!("Warning: {}", msg);
    }
    /// a statement boundary: garbage may be collected (handles held by the
    /// evaluator are on the GC shadow stack, see gc.rs)
    fn safe_point(&mut self) {}
    /// the frame of automatic function `f` is about to end (threads forked
    /// by it capture its automatic variables now)
    fn frame_end(&mut self, _f: FuncId) {}
    /// `disable fork`: end the child threads of the running thread
    fn disable_fork(&mut self) -> Result<(), String> {
        Err("disable fork outside a process".into())
    }
    /// pass by reference (IEEE 1800-2017 13.5.2): make formal `f` an alias
    /// of target `t` (`whole`: the actual is a whole variable), or with
    /// None give it back its own storage; returns the previous state, None
    /// when `f` cannot alias `t` (the argument is then copied in and out)
    fn ref_set(&mut self, _f: VarId, _t: Option<(&Target, bool)>) -> Option<RefState> {
        None
    }
    /// undo ref_set
    fn ref_restore(&mut self, _f: VarId, _s: RefState) {}
    /// the binding of reference formal `f`
    fn ref_state(&self, _f: VarId) -> Option<RefState> {
        None
    }
}

/// the binding of a formal passed by reference: its storage (base, words,
/// stride, elements) and the variable and element offset it aliases
pub type RefState = ([usize; 4], Option<(VarId, usize)>);

pub type R<T> = Result<T, String>;

/// a `ref static` formal that cannot be an alias of its actual
pub fn static_ref_error(func: &str) -> String {
    format!("a ref static argument of {} cannot refer to its actual (a variable with forced bits)", func)
}

/// flat element offset of an index list, None if x/z or out of bounds
/// the storage offset of the `k`-th element of an unpacked array in
/// declaration order (left bound to right bound of each dimension, the
/// order in which arrays correspond in assignments, IEEE 1800-2017 7.6)
pub fn decl_off(var: &Var, k: usize) -> usize {
    if var.udims.iter().all(|(l, r)| l <= r) {
        return k;
    }
    let mut rest = k;
    let mut parts = Vec::with_capacity(var.udims.len());
    for (l, r) in var.udims.iter().rev() {
        let size = ((l - r).unsigned_abs() + 1) as usize;
        let p = rest % size;
        rest /= size;
        parts.push(if l <= r { p } else { size - 1 - p });
    }
    let mut off = 0;
    for ((l, r), p) in var.udims.iter().zip(parts.iter().rev()) {
        let size = ((l - r).unsigned_abs() + 1) as usize;
        off = off * size + p;
    }
    off
}

pub fn elem_offset(var: &Var, idx: &[V], idx_e: &[Expr]) -> Option<usize> {
    let mut off = 0usize;
    for (k, (l, r)) in var.udims.iter().enumerate() {
        let size = ((l - r).unsigned_abs() + 1) as usize;
        let e = &idx_e[k];
        let i = to_i64(&idx[k], e.w, e.s)?;
        let lo = std::cmp::min(*l, *r);
        let hi = std::cmp::max(*l, *r);
        if i < lo || i > hi {
            return None;
        }
        off = off * size + (i - lo) as usize;
    }
    Some(off)
}

pub fn to_i64(v: &V, w: u32, s: bool) -> Option<i64> {
    if v.has_xz() {
        return None;
    }
    match v {
        V::N(a, _) => Some(if s { val::sext(*a, w) } else { *a as i64 }),
        V::W(a, _) => {
            // large values: saturate (index will be out of range)
            if s && val::get_bits(v, w, (w - 1) as i64, 1).lo() == 1 {
                if a.iter().skip(1).all(|x| *x == !0 || *x == val::mask(w % 64)) {
                    Some(a[0] as i64)
                } else {
                    Some(i64::MIN / 2)
                }
            } else if a[1..].iter().all(|x| *x == 0) && a[0] < (i64::MAX as u64) {
                Some(a[0] as i64)
            } else {
                Some(i64::MAX / 2)
            }
        }
    }
}

fn real_of(v: &V) -> f64 {
    f64::from_bits(v.lo())
}
fn real_v(f: f64) -> V {
    V::N(f.to_bits(), 0)
}

pub struct Ev<'a, E: Env> {
    pub env: &'a mut E,
}

impl<'a, E: Env> Ev<'a, E> {
    pub fn new(env: &'a mut E) -> Self {
        Ev { env }
    }

    /// evaluate an expression; a class handle is pushed on the GC shadow
    /// stack (see gc.rs) until the enclosing statement completes
    #[inline]
    pub fn eval(&mut self, e: &Expr) -> R<V> {
        let v = self.eval_nh(e)?;
        if e.w >= 64 && self.env.heap().any_owned() && !matches!(e.k, EK::Const(_) | EK::Un(..) | EK::Bin(..) | EK::Cond(..) | EK::Concat(_) | EK::Repl(..) | EK::Ext(_) | EK::ToReal(_) | EK::FromReal(_) | EK::Inside(..)) {
            // a value read from a place is a copy: the containers of struct
            // members it holds are now shared (see sdyn.rs); the operators
            // listed combine values that were read this way
            self.env.heap().disown_bits(&v, e.w);
        }
        Ok(v)
    }

    /// the value of (the first element of) a variable, as a copy (see eval)
    pub fn get_copy(&mut self, v: VarId) -> V {
        let x = self.env.get(v, 0);
        let w = self.env.var(v).w;
        self.env.heap().disown_bits(&x, w);
        x
    }

    /// eval for a value that is only looked into (the base of a member
    /// select, a container of a struct member that is read): the
    /// containers it holds are not copied
    #[inline]
    pub fn eval_nh(&mut self, e: &Expr) -> R<V> {
        let v = self.eval_x(e)?;
        if e.cls.is_some() || (e.st && e.w == crate::strs::STR_W) {
            // (a string handle is rooted the same way, see strs.rs)
            let h = v.lo();
            if h != 0 {
                self.env.heap().gc.temps.push((h, None));
            }
        }
        Ok(v)
    }

    fn eval_x(&mut self, e: &Expr) -> R<V> {
        let w = e.w;
        Ok(match &e.k {
            EK::Const(v) => v.clone(),
            EK::Var(v) => self.env.get(*v, 0),
            EK::Elem(v, idx) => {
                let mut iv = Vec::with_capacity(idx.len());
                for i in idx {
                    iv.push(self.eval(i)?);
                }
                let var = self.env.var(*v);
                match elem_offset(var, &iv, idx) {
                    Some(o) => self.env.get(*v, o),
                    None => {
                        if var.two_state {
                            V::zero(w)
                        } else {
                            V::xall(w)
                        }
                    }
                }
            }
            EK::Slice { base, idx, mul, c } => {
                // (the slice is what is copied, see eval)
                let bv = self.eval_nh(base)?;
                let off = match idx {
                    None => Some(*c),
                    Some(i) => {
                        let ix = self.eval(i)?;
                        to_i64(&ix, i.w, i.s).map(|k| mul * k + c)
                    }
                };
                match off {
                    Some(o) => val::get_bits(&bv, base.w, o, w),
                    None => V::xall(w),
                }
            }
            EK::Un(op, a) => {
                let x = self.eval(a)?;
                if a.real || e.real {
                    let f = real_of(&x);
                    return Ok(match op {
                        UOp::Neg => real_v(-f),
                        UOp::LNot => V::bool1(f == 0.0),
                        _ => return Err("invalid operator on real".into()),
                    });
                }
                match op {
                    UOp::Neg => val::neg(w, &x),
                    UOp::Not => val::not(w, &x),
                    UOp::LNot => match x.truth() {
                        Some(b) => V::bool1(!b),
                        None => V::x1(),
                    },
                    UOp::RAnd => val::opt1(val::red_and(a.w, &x)),
                    UOp::ROr => val::opt1(val::red_or(a.w, &x)),
                    UOp::RXor => val::opt1(val::red_xor(a.w, &x)),
                    UOp::RNand => val::opt1(val::red_and(a.w, &x).map(|b| !b)),
                    UOp::RNor => val::opt1(val::red_or(a.w, &x).map(|b| !b)),
                    UOp::RXnor => val::opt1(val::red_xor(a.w, &x).map(|b| !b)),
                }
            }
            EK::Bin(op, a, b) => {
                // short-circuit logical operators
                match op {
                    BOp::LAnd => {
                        let x = self.truth(a)?;
                        if x == Some(false) {
                            return Ok(V::bool1(false));
                        }
                        let y = self.truth(b)?;
                        return Ok(match (x, y) {
                            (_, Some(false)) => V::bool1(false),
                            (Some(true), Some(true)) => V::bool1(true),
                            _ => V::x1(),
                        });
                    }
                    BOp::LOr => {
                        let x = self.truth(a)?;
                        if x == Some(true) {
                            return Ok(V::bool1(true));
                        }
                        let y = self.truth(b)?;
                        return Ok(match (x, y) {
                            (_, Some(true)) => V::bool1(true),
                            (Some(false), Some(false)) => V::bool1(false),
                            _ => V::x1(),
                        });
                    }
                    BOp::Impl => {
                        let x = self.truth(a)?;
                        if x == Some(false) {
                            return Ok(V::bool1(true));
                        }
                        let y = self.truth(b)?;
                        return Ok(match (x, y) {
                            (_, Some(true)) => V::bool1(true),
                            (Some(true), Some(false)) => V::bool1(false),
                            _ => V::x1(),
                        });
                    }
                    BOp::Equiv => {
                        let x = self.truth(a)?;
                        let y = self.truth(b)?;
                        return Ok(match (x, y) {
                            (Some(p), Some(q)) => V::bool1(p == q),
                            _ => V::x1(),
                        });
                    }
                    _ => {}
                }
                let x = self.eval(a)?;
                let y = self.eval(b)?;
                if a.real || b.real {
                    return real_bin(*op, real_of(&x), real_of(&y));
                }
                let s = a.s && b.s;
                match op {
                    BOp::Add => val::add(w, &x, &y),
                    BOp::Sub => val::sub(w, &x, &y),
                    BOp::Mul => val::mul(w, &x, &y),
                    BOp::Div => val::div(w, s, &x, &y),
                    BOp::Mod => val::rem(w, s, &x, &y),
                    BOp::Pow => val::pow(w, a.s, &x, b.w, b.s, &y),
                    BOp::And => val::and(w, &x, &y),
                    BOp::Or => val::or(w, &x, &y),
                    BOp::Xor => val::xor(w, &x, &y),
                    BOp::Xnor => val::xnor(w, &x, &y),
                    BOp::Shl | BOp::Ashl => val::shl(w, &x, &y),
                    BOp::Shr => val::shr(w, &x, &y),
                    BOp::Ashr => val::ashr(w, a.s, &x, &y),
                    BOp::Eq => val::opt1(val::eq(a.w, &x, &y)),
                    BOp::Ne => val::opt1(val::eq(a.w, &x, &y).map(|b| !b)),
                    BOp::Ceq => V::bool1(val::ceq(a.w, &x, &y)),
                    BOp::Cne => V::bool1(!val::ceq(a.w, &x, &y)),
                    BOp::Weq => val::opt1(val::weq(a.w, &x, &y)),
                    BOp::Wne => val::opt1(val::weq(a.w, &x, &y).map(|b| !b)),
                    BOp::Lt => val::opt1(val::lt(a.w, s, &x, &y)),
                    BOp::Gt => val::opt1(val::lt(a.w, s, &y, &x)),
                    BOp::Le => val::opt1(val::lt(a.w, s, &y, &x).map(|b| !b)),
                    BOp::Ge => val::opt1(val::lt(a.w, s, &x, &y).map(|b| !b)),
                    BOp::LAnd | BOp::LOr | BOp::Impl | BOp::Equiv => unreachable!(),
                }
            }
            EK::Cond(c, t, f) => match self.truth(c)? {
                Some(true) => self.eval(t)?,
                Some(false) => self.eval(f)?,
                None => {
                    let x = self.eval(t)?;
                    let y = self.eval(f)?;
                    if e.real {
                        // IEEE 1364-2005 5.1.13: real operands give 0.0
                        return Ok(real_v(0.0));
                    }
                    // bitwise merge: equal known bits kept, others x
                    merge_x(w, &x, &y)
                }
            },
            EK::Concat(parts) => {
                let mut vs = Vec::with_capacity(parts.len());
                for p in parts {
                    vs.push((self.eval(p)?, p.w));
                }
                val::concat(&vs, w)
            }
            EK::Repl(n, a) => {
                let x = self.eval(a)?;
                let parts: Vec<(V, u32)> = (0..*n).map(|_| (x.clone(), a.w)).collect();
                val::concat(&parts, w)
            }
            EK::Ext(a) => {
                let x = self.eval(a)?;
                val::ext(&x, a.w, w, e.s)
            }
            EK::ToReal(a) => {
                let x = self.eval(a)?;
                real_v(val::to_f64(a.w, a.s, &x))
            }
            EK::FromReal(a) => {
                let x = self.eval(a)?;
                val::from_f64(w, real_of(&x))
            }
            EK::Call(f, args) => self.call(*f, args)?,
            EK::CIdx(b, i) => self.eval_cidx(e, b, i)?,
            EK::CCall(c) => match self.ccall(e, c)? {
                crate::cont::AV::V(x) => x,
                crate::cont::AV::O(o) => {
                    // a container result used as a value: keep it as a new object
                    V::N(self.env.heap().alloc(o), 0)
                }
            },
            EK::CSlice(..) | EK::CLit(_) | EK::CNew(..) => return Err("container expression used as a value".into()),
            EK::Prop(b, idx) => {
                let h = self.eval(b)?.lo();
                self.prop_get(h, *idx)?
            }
            EK::New(c, ctor, args) => V::from_u64(64, self.new_obj(*c, *ctor, args)?),
            EK::VCall(f, slot, args) => match self.vcall_av(*f, *slot, args, false)? {
                crate::cont::AV::V(x) => x,
                crate::cont::AV::O(o) => V::N(self.env.heap().alloc(o), 0),
            },
            EK::DynCast(lv, src, to) => self.dyncast(lv, src, to)?,
            EK::Randomize(rc) => self.randomize(rc)?,
            EK::Seq(st, x) => {
                self.exec(st)?;
                self.eval(x)?
            }
            EK::AssignE(lv, rhs, old) => {
                let o = match old {
                    Some(o) => Some(self.eval(o)?),
                    None => None,
                };
                let v = self.eval(rhs)?;
                self.assign_val(lv, v.clone(), rhs.w)?;
                match o {
                    Some(o) => o,
                    None => v,
                }
            }
            EK::Sys(name, args) => self.sysfunc(e, name, args)?,
            EK::Inside(a, items) => {
                let x = self.eval(a)?;
                let mut unk = false;
                for it in items {
                    match self.inside_match(a, &x, it)? {
                        Some(true) => return Ok(V::bool1(true)),
                        None => unk = true,
                        _ => {}
                    }
                }
                if unk {
                    V::x1()
                } else {
                    V::bool1(false)
                }
            }
            EK::EnumMethod(info, m, a, n) => {
                let x = self.eval(a)?;
                let pos = info.items.iter().position(|(_, v)| val::ceq(info.w, v, &x));
                match m.as_str() {
                    "name" => {
                        let s = pos.map(|p| info.items[p].0.as_str()).unwrap_or_default();
                        val::str_val(w, s)
                    }
                    "next" | "prev" => {
                        let k = match n {
                            Some(n) => {
                                let nv = self.eval(n)?;
                                to_i64(&nv, n.w, n.s).unwrap_or(1)
                            }
                            None => 1,
                        };
                        let len = info.items.len() as i64;
                        match pos {
                            Some(p) => {
                                let d = if m == "next" { k } else { -k };
                                let q = ((p as i64 + d) % len + len) % len;
                                info.items[q as usize].1.clone()
                            }
                            None => info.items[0].1.clone(),
                        }
                    }
                    _ => return Err(format!("unknown enum method {}", m)),
                }
            }
        })
    }

    fn inside_match(&mut self, a: &Expr, x: &V, it: &InsideItem) -> R<Option<bool>> {
        Ok(match it {
            InsideItem::Val(y) => {
                let yv = self.eval(y)?;
                // == semantics with wildcard x/z in the set member (==?)
                val::weq(a.w.max(y.w), x, &yv)
            }
            InsideItem::Range(lo, hi) => {
                let l = self.eval(lo)?;
                let h = self.eval(hi)?;
                let s = a.s && lo.s && hi.s;
                let w = a.w.max(lo.w).max(hi.w);
                match (val::lt(w, s, x, &l), val::lt(w, s, &h, x)) {
                    (Some(false), Some(false)) => Some(true),
                    (Some(true), _) | (_, Some(true)) => Some(false),
                    _ => None,
                }
            }
        })
    }

    pub fn truth(&mut self, e: &Expr) -> R<Option<bool>> {
        let v = self.eval(e)?;
        if e.real {
            return Ok(Some(real_of(&v) != 0.0));
        }
        Ok(v.truth())
    }

    pub fn call(&mut self, f: FuncId, args: &[Expr]) -> R<V> {
        match self.call_av(f, args, false)? {
            crate::cont::AV::V(x) => Ok(x),
            crate::cont::AV::O(_) => Err("container result used as a value".into()),
        }
    }

    /// call a function; with `cont` the container result is returned.
    /// Arguments past the inputs describe output / inout arguments: each is
    /// `AssignE(target, Var(formal), None)`; the targets are assigned the
    /// formals' final values after the call.
    pub fn call_av(&mut self, f: FuncId, args: &[Expr], cont: bool) -> R<crate::cont::AV> {
        let n_in = self.env.func(f).args.iter().filter(|a| a.0 != "output").count();
        let (ins, outs) = args.split_at(args.len().min(n_in));
        let mut vals = Vec::with_capacity(ins.len());
        for a in ins {
            vals.push(self.eval_arg(a)?);
        }
        let crefs = self.const_refs(f, ins);
        if outs.is_empty() && crefs.is_empty() {
            return self.call_vals(f, vals, cont);
        }
        let outs: Vec<(LV, VarId)> = outs
            .iter()
            .filter_map(|o| match &o.k {
                EK::AssignE(lv, fv, None) => match fv.k {
                    EK::Var(v) => Some(((**lv).clone(), v)),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        self.call_vals_refs(f, vals, cont, &outs, &crefs)
    }

    /// the actuals of the `const ref` formals of `f` that are variables or
    /// elements of arrays (from the input arguments `ins`)
    pub fn const_refs(&mut self, f: FuncId, ins: &[Expr]) -> Vec<(LV, VarId)> {
        let func = self.env.func(f);
        if func.refs.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for ((dir, v), e) in func.args.iter().filter(|a| a.0 != "output").zip(ins) {
            if *dir == "input" && func.refs.contains(v) {
                match &e.k {
                    EK::Var(x) => out.push((LV::Var(*x), *v)),
                    EK::Elem(x, i) => out.push((LV::Elem(*x, i.clone()), *v)),
                    _ => {}
                }
            }
        }
        out
    }

    /// call a function with evaluated arguments
    pub fn call_vals(&mut self, f: FuncId, vals: Vec<crate::cont::AV>, cont: bool) -> R<crate::cont::AV> {
        self.call_vals_outs(f, vals, cont, &[])
    }

    /// call a function or task with evaluated inputs and no timing (a DPI
    /// export): the result and the final values of the output / inout
    /// formals, in formal order
    pub fn call_formals(&mut self, f: FuncId, vals: Vec<crate::cont::AV>) -> R<(Flow, Option<V>, Vec<crate::cont::AV>)> {
        let func = self.env.func(f).clone();
        {
            let d = self.env.call_depth();
            *d += 1;
            if *d > 10000 {
                return Err(format!("recursion too deep in {}", func.name));
            }
        }
        let saved = if func.automatic { Some(self.save_frame(&func)) } else { None };
        let pins = self.pin_frame(saved.as_ref());
        let mark = self.temps_mark();
        if func.automatic {
            for l in func.locals.iter().chain(func.args.iter().filter(|a| a.0 == "output").map(|a| &a.1)).chain(func.ret.iter()) {
                self.init_local(*l);
            }
        }
        let mut vals = vals.into_iter();
        for (dir, v) in &func.args {
            if *dir != "output" {
                if let Some(x) = vals.next() {
                    self.put_arg(*v, x)?;
                }
            }
        }
        let fl = self.exec(&func.body);
        self.env.heap().gc.temps.truncate(mark);
        self.env.heap().gc.pins.truncate(pins);
        let fl = fl?;
        let r = func.ret.map(|rv| self.get_copy(rv));
        let mut outv = Vec::new();
        for (dir, v) in &func.args {
            if *dir != "input" {
                outv.push(self.read_formal(*v));
            }
        }
        if let Some(saved) = saved {
            self.restore_frame(saved);
        }
        *self.env.call_depth() -= 1;
        Ok((fl, r, outv))
    }

    /// call a function with evaluated arguments; `outs`: output / inout
    /// targets and their formals
    pub fn call_vals_outs(&mut self, f: FuncId, vals: Vec<crate::cont::AV>, cont: bool, outs: &[(LV, VarId)]) -> R<crate::cont::AV> {
        self.call_vals_refs(f, vals, cont, outs, &[])
    }

    /// call_vals_outs; `crefs`: actuals of `const ref` formals
    fn call_vals_refs(&mut self, f: FuncId, vals: Vec<crate::cont::AV>, cont: bool, outs: &[(LV, VarId)], crefs: &[(LV, VarId)]) -> R<crate::cont::AV> {
        let func = self.env.func(f).clone();
        if trace_calls() {
            eprintln!("call {} depth {}", func.name, *self.env.call_depth());
        }
        {
            let d = self.env.call_depth();
            *d += 1;
            if *d > 10000 {
                return Err(format!("recursion too deep in {}", func.name));
            }
        }
        // automatic functions: save locals for re-entrancy
        let states = self.ref_states(&func, outs, crefs)?;
        let prev = self.ref_own(&func);
        let saved = if func.automatic { Some(self.save_frame(&func)) } else { None };
        let pins = self.pin_frame(saved.as_ref());
        let mark = self.temps_mark();
        for l in &func.locals {
            if func.automatic {
                self.init_local(*l);
            }
        }
        let bound = self.ref_bind(states);
        let mut vals = vals.into_iter();
        for (dir, v) in &func.args {
            if *dir != "output" {
                if let Some(x) = vals.next() {
                    if !bound.contains(v) {
                        self.put_arg(*v, x)?;
                    }
                }
            }
        }
        let fl = self.exec(&func.body);
        // the temporaries of the body are dead (the caller pushes the result)
        self.env.heap().gc.temps.truncate(mark);
        self.env.heap().gc.pins.truncate(pins);
        if let Err(e) = fl {
            self.ref_leave(&func, prev);
            return Err(e);
        }
        let fl = fl?;
        let r = match func.ret {
            Some(rv) if cont => {
                let h = self.env.get(rv, 0).lo();
                let ct = self.env.var(rv).ct.clone().ok_or("function does not return a container")?;
                let o = self.env.heap().take(h).unwrap_or_else(|| crate::heap::Obj::empty(&ct));
                self.env.put(rv, 0, V::zero(64));
                crate::cont::AV::O(o)
            }
            Some(rv) => crate::cont::AV::V(self.get_copy(rv)),
            None => crate::cont::AV::V(V::zero(1)),
        };
        let mut outv = Vec::with_capacity(outs.len());
        for (_, fv) in outs {
            if !bound.contains(fv) {
                outv.push(self.read_formal(*fv));
            }
        }
        self.ref_unbind(&func);
        if let Some(saved) = saved {
            self.env.frame_end(f);
            self.restore_frame(saved);
        }
        self.ref_leave(&func, prev);
        *self.env.call_depth() -= 1;
        if fl == Flow::Finish {
            return Err("$finish inside a function".into());
        }
        for ((lv, fv), v) in outs.iter().filter(|o| !bound.contains(&o.1)).zip(outv) {
            self.assign_formal(lv, *fv, v)?;
        }
        Ok(r)
    }

    /// on entry to `func`: its reference formals use their own storage (for
    /// the frame saved by a recursive call); returns their previous bindings
    fn ref_own(&mut self, func: &Func) -> Vec<(VarId, RefState)> {
        let mut prev = Vec::new();
        for &f in &func.refs {
            if let Some(s) = self.env.ref_set(f, None) {
                prev.push((f, s));
            }
        }
        prev
    }

    /// the bindings of the reference formals of `func` to those of their
    /// actuals they can alias (resolved with the caller's bindings)
    fn ref_states(&mut self, func: &Func, outs: &[(LV, VarId)], crefs: &[(LV, VarId)]) -> R<Vec<(VarId, RefState)>> {
        let mut out = Vec::new();
        if func.refs.is_empty() {
            return Ok(out);
        }
        for (lv, fv) in outs.iter().chain(crefs) {
            if !func.refs.contains(fv) || !matches!(lv, LV::Var(_) | LV::Elem(..)) {
                continue;
            }
            let mut ts = Vec::new();
            self.resolve(lv, &mut ts)?;
            let n = out.len();
            if ts.len() == 1 {
                if let Some(prev) = self.env.ref_set(*fv, Some((&ts[0], matches!(lv, LV::Var(_))))) {
                    if let Some(new) = self.env.ref_state(*fv) {
                        // (a variable of the callee's own frame, of a recursive
                        // call: a new instance replaces it, so it is copied)
                        if !new.1.is_some_and(|(a, _)| func.owns(a)) {
                            out.push((*fv, new));
                        }
                    }
                    self.env.ref_restore(*fv, prev);
                }
            }
            if out.len() == n && func.static_refs.contains(fv) {
                return Err(static_ref_error(&func.name));
            }
        }
        Ok(out)
    }

    /// apply bindings from ref_states; returns the formals bound
    fn ref_bind(&mut self, states: Vec<(VarId, RefState)>) -> Vec<VarId> {
        let mut bound = Vec::with_capacity(states.len());
        for (f, s) in states {
            self.env.ref_restore(f, s);
            bound.push(f);
        }
        bound
    }

    /// on return from `func`: the reference formals get back their own
    /// storage (for the caller's frame restored next)
    fn ref_unbind(&mut self, func: &Func) {
        for &f in &func.refs {
            self.env.ref_set(f, None);
        }
    }

    /// after the frame of `func` is restored: the bindings of the caller
    fn ref_leave(&mut self, func: &Func, prev: Vec<(VarId, RefState)>) {
        self.ref_unbind(func);
        for (f, s) in prev.into_iter().rev() {
            self.env.ref_restore(f, s);
        }
    }

    /// the caller's frame saved by a recursive call is a root while the
    /// callee runs; returns the pin stack's previous length
    fn pin_frame(&mut self, saved: Option<&Vec<(VarId, Vec<V>)>>) -> usize {
        let pins = self.env.heap().gc.pins.len();
        if let Some(saved) = saved {
            for (v, vals) in saved {
                let var = self.env.var(*v);
                if var.kind == VKind::Handle {
                    let ct = var.ct.clone();
                    for x in vals {
                        if x.lo() != 0 {
                            self.env.heap().gc.pins.push((x.lo(), ct.clone()));
                        }
                    }
                } else if var.kind == VKind::Event && var.ct.is_none() {
                    let w = var.w;
                    for x in vals {
                        crate::gc::ev_words(x, w, |h| self.env.heap().gc.pins.push((h, None)));
                    }
                } else if var.hh {
                    // structs holding handles at any bit offset
                    let w = var.w;
                    for x in vals {
                        crate::gc::any_handles(x, w, |h| self.env.heap().gc.pins.push((h, None)));
                    }
                }
            }
        }
        pins
    }

    fn save_frame(&mut self, func: &Func) -> Vec<(VarId, Vec<V>)> {
        let mut out = Vec::new();
        let ids: Vec<VarId> = func.args.iter().map(|a| a.1).chain(func.locals.iter().copied()).chain(func.ret).collect();
        for v in ids {
            let n = self.env.var(v).elems();
            out.push((v, (0..n).map(|o| self.env.get(v, o)).collect()));
            // containers: the saved handles stay with the caller's frame
            if self.env.var(v).ct.is_some() {
                for o in 0..n {
                    self.env.put(v, o, V::zero(64));
                }
            }
        }
        out
    }
    fn restore_frame(&mut self, saved: Vec<(VarId, Vec<V>)>) {
        for (v, vals) in saved {
            self.clear_handles(v);
            for (o, x) in vals.into_iter().enumerate() {
                self.env.put(v, o, x);
            }
        }
    }

    fn sysfunc(&mut self, e: &Expr, name: &str, args: &[Expr]) -> R<V> {
        let w = e.w;
        let arg = |i: usize| args.get(i).ok_or_else(|| format!("{} needs more arguments", name));
        Ok(match name {
            n if n.starts_with("$__fill") => match n.as_bytes().get(7) {
                Some(b'0') => V::zero(w),
                Some(b'1') => V::ones(w),
                Some(b'x') => V::xall(w),
                _ => V::zall(w),
            },
            "$time" | "$stime" => V::from_u64(w, self.env.time()),
            "$__weak_id" => self.eval(&args[0])?,
            "$__weak_get" => {
                let h = self.eval(&args[0])?.lo();
                V::from_u64(64, if self.env.heap().get(h).is_some() { h } else { 0 })
            }
            "$realtime" => real_v(self.env.time() as f64),
            "$__tagget" | "$__tagchk" => {
                // member read / write of a tagged union (IEEE 1800-2017 11.9):
                // (value, member index, member names); the tag is in the
                // most significant bits, the member's value in the least
                let b = arg(0)?;
                let x = self.eval(b)?;
                let k = to_i64(&self.eval(arg(1)?)?, 32, true).unwrap_or(0) as usize;
                let ne = arg(2)?;
                let names = val::to_str(ne.w, &self.eval(ne)?);
                let names: Vec<&str> = names.split(',').collect();
                let n = names.len();
                let tagw = if n <= 1 { 0 } else { usize::BITS - (n - 1).leading_zeros() };
                if tagw > 0 && tagw <= b.w {
                    let t = val::get_bits(&x, b.w, (b.w - tagw) as i64, tagw);
                    let cur = if t.has_xz() { None } else { Some(t.lo() as usize) };
                    if cur != Some(k) {
                        return Err(tag_mismatch(&names, k, cur, name == "$__tagget"));
                    }
                }
                if name == "$__tagchk" {
                    V::bool1(true)
                } else {
                    val::get_bits(&x, b.w, 0, w)
                }
            }
            "$__time" | "$__stime" | "$__realtime" => {
                // time in a unit 10^k ticks: integers are rounded
                let k = to_i64(&self.eval(arg(0)?)?, 32, true).unwrap_or(0) as i32;
                let t = self.env.time();
                if name == "$__realtime" {
                    real_v(t as f64 / 10f64.powi(k))
                } else if k <= 0 {
                    V::from_u64(w, t.saturating_mul(10u64.pow((-k) as u32)))
                } else {
                    let d = 10u64.pow(k as u32);
                    V::from_u64(w, t / d + ((t % d) * 2 >= d) as u64)
                }
            }
            "$__resolve" => {
                let code = to_i64(&self.eval(arg(0)?)?, 32, true).unwrap_or(0);
                let prev = self.eval(arg(1)?)?;
                let mut drv = Vec::with_capacity(args.len() / 2);
                let mut k = 2;
                while k + 1 < args.len() {
                    let st = to_i64(&self.eval(&args[k])?, 32, true).unwrap_or(0x66);
                    let x = self.eval(&args[k + 1])?;
                    drv.push(((st & 15) as u8, ((st >> 4) & 15) as u8, x));
                    k += 2;
                }
                resolve(w, code, &prev, &drv)
            }
            "$__gdelay" | "$__gdelay_hz0" | "$__gdelay_hz1" => {
                // rise / fall / turn-off delay chosen by the new value
                let mut x = self.eval(arg(0)?)?;
                let xw = args[0].w.max(1);
                if name != "$__gdelay" {
                    // bits driven with highz strength are z
                    let hz = name == "$__gdelay_hz1";
                    for i in 0..xw {
                        let (a, b) = x.bit(i);
                        if !b && a == hz {
                            val::set_bits(&mut x, xw, i as i64, 1, &V::N(0, 1));
                        }
                    }
                }
                let mut ds = Vec::new();
                for a in &args[1..] {
                    let v = self.eval(a)?;
                    ds.push(to_i64(&v, a.w, a.s).unwrap_or(0).max(0) as u64);
                }
                let rise = ds[0];
                let fall = ds.get(1).copied().unwrap_or(rise);
                let off = ds.get(2).copied().unwrap_or(rise.min(fall));
                let all_z = (0..xw).all(|i| x.bit(i) == (false, true));
                // IEEE 1364-2005 6.1.3 / 1800-2017 10.3.3: a transition to 0
                // takes the fall delay, to z the turn-off delay, and all other
                // cases the rise delay. A scalar change to x takes the
                // smallest delay, as for gates (1364-2005 7.14).
                let d = if all_z {
                    off
                } else if x.has_xz() && xw > 1 {
                    rise
                } else if x.has_xz() {
                    ds.iter().copied().min().unwrap_or(0)
                } else if (0..xw).all(|i| !x.bit(i).0) {
                    fall
                } else {
                    rise
                };
                V::from_u64(64, d)
            }
            "$__udp" => {
                let t = arg(0)?;
                let tv = self.eval(t)?;
                let table = val::to_str(t.w, &tv);
                let seq = self.eval(arg(1)?)?.lo() == 1;
                let q = level(self.eval(arg(2)?)?.bit(0));
                let pa = arg(3)?;
                let pv = self.eval(pa)?;
                let mut cur = Vec::new();
                for a in &args[4..] {
                    cur.push(level(self.eval(a)?.bit(0)));
                }
                let prev: Vec<char> = (0..cur.len()).map(|i| level(pv.bit(i as u32))).collect();
                let o = udp_eval(&table, seq, q, &prev, &cur);
                match o {
                    '0' => V::zero(1),
                    '1' => V::ones(1),
                    _ => V::xall(1),
                }
            }
            "$__delay" => {
                // delay in a time unit -> ticks: round to the precision (10^k1 per unit), then scale (10^k2)
                let d = arg(0)?;
                let x = self.eval(d)?;
                let k1 = to_i64(&self.eval(arg(1)?)?, 32, true).unwrap_or(0) as i32;
                let k2 = to_i64(&self.eval(arg(2)?)?, 32, true).unwrap_or(0) as i32;
                let p = if d.real {
                    let f = real_of(&x) * 10f64.powi(k1);
                    if f <= 0.0 {
                        0
                    } else {
                        f.round() as u64
                    }
                } else {
                    int_delay(&x, d.w, d.s).saturating_mul(10u64.pow(k1.max(0) as u32))
                };
                V::from_u64(64, p.saturating_mul(10u64.pow(k2.max(0) as u32)))
            }
            "$random" | "$urandom" | "$urandom_range" | "$dist_uniform" | "$dist_normal" | "$dist_exponential" | "$dist_poisson" | "$dist_chi_square" | "$dist_t" | "$dist_erlang" => {
                return self.random_fn(name, args, w);
            }
            "$__2state" => self.eval(arg(0)?)?.two_state(),
            // a struct value to be printed with %p (the layout is used by `format`)
            "$__pfmt" => self.eval(arg(0)?)?,
            "$__pfarr" => V::zero(64),
            "$__stream" | "$__unstream" => {
                // streaming with slice size n: reverse the order of n-bit slices
                // taken from the right ($__stream) or from the left ($__unstream)
                let x = self.eval(arg(0)?)?;
                let n = self.eval(arg(1)?)?.lo().max(1) as u32;
                let mut out = V::zero(w);
                let mut k = 0u32;
                while k * n < w {
                    let len = n.min(w - k * n);
                    let top = (w - k * n - len) as i64;
                    let low = (k * n) as i64;
                    if name == "$__stream" {
                        let c = val::get_bits(&x, w, low, len);
                        val::set_bits(&mut out, w, top, len, &c);
                    } else {
                        let c = val::get_bits(&x, w, top, len);
                        val::set_bits(&mut out, w, low, len, &c);
                    }
                    k += 1;
                }
                out
            }
            "$countones" => {
                let a = arg(0)?;
                let x = self.eval(a)?;
                V::from_u64(w, val::popcount(a.w, &x))
            }
            "$onehot" | "$onehot0" => {
                let a = arg(0)?;
                // $countbits(e, '1) == 1 / <= 1 (IEEE 1800-2017 20.9): x and z
                // bits are not ones
                let c = val::popcount(a.w, &self.eval(a)?);
                V::bool1(if name == "$onehot" { c == 1 } else { c <= 1 })
            }
            "$isunknown" => V::bool1(self.eval(arg(0)?)?.has_xz()),
            "$clog2" => {
                let a = arg(0)?;
                let x = self.eval(a)?;
                if x.has_xz() {
                    V::xall(w)
                } else {
                    let big = x.a_big();
                    if big <= num_bigint::BigUint::from(1u32) {
                        V::zero(w)
                    } else {
                        V::from_u64(w, (big - 1u32).bits())
                    }
                }
            }
            "$itor" => {
                let a = arg(0)?;
                let x = self.eval(a)?;
                real_v(val::to_f64(a.w, a.s, &x))
            }
            "$rtoi" => {
                let x = self.eval(arg(0)?)?;
                V::from_i64(w, real_of(&x).trunc() as i64)
            }
            "$realtobits" | "$bitstoreal" => self.eval(arg(0)?)?,
            "$sqrt" | "$ln" | "$log10" | "$exp" | "$floor" | "$ceil" | "$sin" | "$cos" | "$tan" | "$abs" => {
                let x = real_of(&self.eval(arg(0)?)?);
                real_v(match name {
                    "$sqrt" => x.sqrt(),
                    "$ln" => x.ln(),
                    "$log10" => x.log10(),
                    "$exp" => x.exp(),
                    "$floor" => x.floor(),
                    "$ceil" => x.ceil(),
                    "$sin" => x.sin(),
                    "$cos" => x.cos(),
                    "$tan" => x.tan(),
                    _ => x.abs(),
                })
            }
            "$asin" | "$acos" | "$atan" | "$sinh" | "$cosh" | "$tanh" | "$asinh" | "$acosh" | "$atanh" => {
                let x = real_of(&self.eval(arg(0)?)?);
                real_v(match name {
                    "$asin" => x.asin(),
                    "$acos" => x.acos(),
                    "$atan" => x.atan(),
                    "$sinh" => x.sinh(),
                    "$cosh" => x.cosh(),
                    "$tanh" => x.tanh(),
                    "$asinh" => x.asinh(),
                    "$acosh" => x.acosh(),
                    _ => x.atanh(),
                })
            }
            "$atan2" | "$hypot" => {
                let y = real_of(&self.eval(arg(0)?)?);
                let x = real_of(&self.eval(arg(1)?)?);
                real_v(if name == "$atan2" { y.atan2(x) } else { y.hypot(x) })
            }
            "$bitstoshortreal" => {
                let x = self.eval(arg(0)?)?;
                real_v(f32::from_bits(x.lo() as u32) as f64)
            }
            "$shortrealtobits" => {
                let x = real_of(&self.eval(arg(0)?)?);
                V::from_u64(w, (x as f32).to_bits() as u64)
            }
            "$countbits" => {
                // bits of the first argument equal to any of the control bits
                let a = arg(0)?;
                let x = self.eval(a)?;
                let mut want = [false; 4];
                for c in &args[1..] {
                    let cv = self.eval(c)?;
                    want[(cv.a_word(0) & 1 | (cv.b_word(0) & 1) << 1) as usize] = true;
                }
                let mut n = 0u64;
                for k in 0..a.w as usize {
                    let (aw, bw) = (x.a_word(k / 64) >> (k % 64) & 1, x.b_word(k / 64) >> (k % 64) & 1);
                    if want[(aw | bw << 1) as usize] {
                        n += 1;
                    }
                }
                V::from_u64(w, n)
            }
            "$pow" => {
                let x = real_of(&self.eval(arg(0)?)?);
                let y = real_of(&self.eval(arg(1)?)?);
                real_v(x.powf(y))
            }
            "$sformatf" | "$psprintf" => {
                let scope = val::to_str(args[0].w, &self.eval(&args[0])?);
                let s = self.format(&args[1..], 'd', &scope)?;
                val::str_val(w, &s)
            }
            "$__new_events" => self.new_events(w),
            "$__vifsel" => {
                // (k, e1, ..., en): ek (a member of the interface instance
                // selected by a virtual interface; x for null)
                let k = self.eval(&args[0])?.to_u64().unwrap_or(0) as usize;
                match args.get(k) {
                    Some(x) if k > 0 => {
                        let v = self.eval(x)?;
                        if x.real {
                            v
                        } else {
                            val::ext(&v, x.w, w, x.s)
                        }
                    }
                    _ => V::xall(w),
                }
            }
            "$__ev_state" => {
                // the trigger count of an event object (0 for null)
                let h = self.eval(&args[0])?.lo();
                let n = match self.env.heap().get(h) {
                    Some(Obj::Event(n, _)) => *n,
                    _ => 0,
                };
                V::from_u64(w, n)
            }
            "$__ev_trig" => {
                // `e.triggered`: the event object was triggered in this time step
                let h = self.eval(&args[0])?.lo();
                let t = self.env.time().wrapping_add(1);
                let hit = matches!(self.env.heap().get(h), Some(Obj::Event(_, lt)) if *lt == t);
                V::bool1(hit)
            }
            "$__cont_eq" => {
                // whole-array equality of two containers: same size (same
                // keys) and equal elements; x if no element differs but some
                // compare unknown (case equality: never x)
                let case = to_i64(&self.eval(&args[2])?, 32, true).unwrap_or(0) != 0;
                let mut objs = Vec::with_capacity(2);
                for x in &args[..2] {
                    objs.push(match &x.k {
                        EK::Var(_) | EK::Elem(..) | EK::Prop(..) | EK::CIdx(..) => {
                            let h = self.handle_of(x)?;
                            self.env.heap().get(h).cloned()
                        }
                        _ => Some(self.eval_cont(x)?),
                    });
                }
                let (cta, ctb) = (args[0].ct.clone().ok_or("==: not a container")?, args[1].ct.clone().ok_or("==: not a container")?);
                let real = cta.ereal || ctb.ereal;
                let cw = cta.ew.max(ctb.ew);
                let sg = cta.es && ctb.es;
                let el_eq = |x: &V, y: &V| -> Option<bool> {
                    if real {
                        let fx = if cta.ereal { f64::from_bits(x.lo()) } else { val::to_f64(cta.ew, cta.es, x) };
                        let fy = if ctb.ereal { f64::from_bits(y.lo()) } else { val::to_f64(ctb.ew, ctb.es, y) };
                        return Some(fx == fy);
                    }
                    let (xv, yv) = (val::ext(x, cta.ew, cw, sg && cta.es), val::ext(y, ctb.ew, cw, sg && ctb.es));
                    if case {
                        Some(val::ceq(cw, &xv, &yv))
                    } else {
                        val::eq(cw, &xv, &yv)
                    }
                };
                let empty_seq = crate::heap::Obj::Seq(Default::default());
                let (oa, ob) = (objs[0].as_ref().unwrap_or(&empty_seq), objs[1].as_ref().unwrap_or(&empty_seq));
                if cta.econt.is_some() || cta.edeep {
                    // elements holding containers: compared by contents (see sdyn.rs)
                    return Ok(val::opt1(self.cont_eq_deep(oa, ob, &cta, case)));
                }
                let mut unknown = false;
                let mut differ = false;
                match (oa, ob) {
                    (Obj::Seq(p), Obj::Seq(q)) => {
                        if p.len() != q.len() {
                            differ = true;
                        } else {
                            for (x, y) in p.iter().zip(q.iter()) {
                                match el_eq(x, y) {
                                    Some(true) => {}
                                    Some(false) => {
                                        differ = true;
                                        break;
                                    }
                                    None => unknown = true,
                                }
                            }
                        }
                    }
                    (Obj::Map(p, _), Obj::Map(q, _)) => {
                        if p.len() != q.len() {
                            differ = true;
                        } else {
                            for ((kx, x), (ky, y)) in p.iter().zip(q.iter()) {
                                if kx != ky {
                                    differ = true;
                                    break;
                                }
                                match el_eq(x, y) {
                                    Some(true) => {}
                                    Some(false) => {
                                        differ = true;
                                        break;
                                    }
                                    None => unknown = true,
                                }
                            }
                        }
                    }
                    // a null (never allocated) container is empty
                    (Obj::Map(p, _), Obj::Seq(q)) | (Obj::Seq(q), Obj::Map(p, _)) => differ = !(p.is_empty() && q.is_empty()),
                    _ => return Err("==: not a container".into()),
                }
                if differ {
                    V::bool1(false)
                } else if unknown {
                    val::opt1(None)
                } else {
                    V::bool1(true)
                }
            }
            "$__in_cont" => {
                // is a value among the elements of a container
                let x = self.eval(&args[0])?;
                let (xw, xs) = (args[0].w, args[0].s);
                let ct = args[1].ct.clone().ok_or("inside: not a container")?;
                let obj = match &args[1].k {
                    EK::Var(_) | EK::Elem(..) | EK::Prop(..) | EK::CIdx(..) => {
                        let h = self.handle_of(&args[1])?;
                        self.env.heap().get(h).cloned()
                    }
                    _ => Some(self.eval_cont(&args[1])?),
                };
                let cw = xw.max(ct.ew);
                let sg = xs && ct.es;
                let xv = val::ext(&x, xw, cw, xs);
                let mut found = false;
                let mut unknown = false;
                let vals: Vec<V> = match &obj {
                    Some(crate::heap::Obj::Seq(q)) => q.iter().cloned().collect(),
                    Some(crate::heap::Obj::Map(m, _)) => m.values().cloned().collect(),
                    _ => vec![],
                };
                for e in vals {
                    let ev = val::ext(&e, ct.ew, cw, ct.es);
                    match val::eq(cw, &xv, &ev) {
                        Some(true) => {
                            found = true;
                            break;
                        }
                        None => unknown = true,
                        _ => {}
                    }
                }
                let _ = sg;
                if found {
                    V::from_u64(1, 1)
                } else if unknown {
                    V::x1()
                } else {
                    V::from_u64(1, 0)
                }
            }
            "$__strcat" => {
                // concatenation of string values (byte-wise, without NULs)
                let mut out = Vec::new();
                for a in args {
                    let x = self.eval(a)?;
                    if a.st && a.w == crate::strs::STR_W {
                        crate::strs::with(x.lo(), |b| out.extend_from_slice(b));
                    } else {
                        out.extend(crate::strs::bits_bytes(a.w, &x));
                    }
                }
                val::bytes_val(w, &out)
            }
            "$__ceq" => V::bool1(self.cont_equal(arg(0)?, arg(1)?)?),
            // structs holding containers (see sdyn.rs)
            "$__cbox" => self.cbox(arg(0)?)?,
            "$__deq" => self.deq(args)?,
            "$__cpack_val" => {
                let bits = self.stream_bits(arg(0)?)?;
                crate::cont::bits_value(&bits, w)
            }
            "$__cpack_str" => {
                let bits = self.stream_bits(arg(0)?)?;
                let bytes: Vec<u8> = bits.chunks(8).map(|c| crate::cont::bits_value(c, 8).lo() as u8).filter(|c| *c != 0).collect();
                val::bytes_val(w, &bytes)
            }
            "$__strrepl" => {
                let n = to_i64(&self.eval(arg(0)?)?, args[0].w, args[0].s).unwrap_or(0).max(0) as usize;
                let x = self.eval(arg(1)?)?;
                let out = val::to_bytes(args[1].w, &x).repeat(n);
                val::bytes_val(w, &out)
            }
            "$strlen" => {
                let a = arg(0)?;
                let x = self.eval(a)?;
                let n = if a.st && a.w == crate::strs::STR_W { crate::strs::len(x.lo()) } else { val::to_bytes(a.w, &x).len() };
                V::from_u64(w, n as u64)
            }
            "$__bits2str" => {
                let a = arg(0)?;
                let x = self.eval(a)?;
                crate::strs::from_bits(a.w, &x)
            }
            "$__str2bits" => crate::strs::to_bits(self.eval(arg(0)?)?.lo(), w),
            "$__strcmp" => {
                let (a, b) = (self.eval(arg(0)?)?.lo(), self.eval(arg(1)?)?.lo());
                let (a, b) = (crate::strs::get(a), crate::strs::get(b));
                V::from_i64(w, a.cmp(&b) as i64)
            }
            n if n.starts_with("$__h_") && !n.starts_with("$__h_proc") => return self.builtin_sys(e, n, args),
            _ => return self.env.sysfunc(name, args, w),
        })
    }

    /// $random / $urandom / $dist_*: an explicit seed variable is read and updated
    fn random_fn(&mut self, name: &str, args: &[Expr], w: u32) -> R<V> {
        let seeded = !matches!(name, "$urandom_range") && !args.is_empty() && !(name == "$urandom" && args.is_empty());
        let mut vals = Vec::new();
        let first = if seeded { 1 } else { 0 };
        for a in args.iter().skip(first) {
            let x = self.eval(a)?;
            vals.push(to_i64(&x, a.w, a.s).unwrap_or(0));
        }
        let mut seed: i32 = if seeded {
            let x = self.eval(&args[0])?;
            to_i64(&x, args[0].w, args[0].s).unwrap_or(0) as i32
        } else {
            let k = if name == "$random" { 0 } else { 1 };
            match self.env.seed(k) {
                Some(s) => *s,
                None => self.env.random() as i32,
            }
        };
        let p = |i: usize| vals.get(i).copied().unwrap_or(0);
        let r: i64 = match name {
            "$random" => crate::dist::random(&mut seed) as i64,
            "$urandom" => crate::dist::urandom(&mut seed) as i64,
            "$urandom_range" => {
                let (h, l) = (p(0) as u32 as i64, if vals.len() > 1 { p(1) as u32 as i64 } else { 0 });
                let (h, l) = (h.max(l), h.min(l));
                crate::dist::urandom_range(&mut seed, l, h) as i64
            }
            "$dist_uniform" => crate::dist::dist_uniform(&mut seed, p(0), p(1)),
            "$dist_normal" => crate::dist::dist_normal(&mut seed, p(0), p(1)),
            "$dist_exponential" => crate::dist::dist_exponential(&mut seed, p(0)),
            "$dist_poisson" => crate::dist::dist_poisson(&mut seed, p(0)),
            "$dist_chi_square" => crate::dist::dist_chi_square(&mut seed, p(0)),
            "$dist_t" => crate::dist::dist_t(&mut seed, p(0)),
            _ => crate::dist::dist_erlang(&mut seed, p(0), p(1)),
        };
        if seeded {
            let lv = match &args[0].k {
                EK::Var(v) => Some(LV::Var(*v)),
                EK::Elem(v, i) => Some(LV::Elem(*v, i.clone())),
                _ => None,
            };
            if let Some(lv) = lv {
                self.assign_val(&lv, V::from_i64(32, seed as i64), 32)?;
            }
        } else {
            let k = if name == "$random" { 0 } else { 1 };
            if let Some(s) = self.env.seed(k) {
                *s = seed;
            }
        }
        Ok(V::from_i64(w, r))
    }

    /// %v: the strength of each bit of a net (or a constant bit / part
    /// select of one); other values are strong
    fn fmt_strength(&mut self, x: &Expr, v: &V) -> String {
        let n = x.w.max(1);
        let src = match &x.k {
            EK::Var(u) => Some((*u, 0)),
            EK::Slice { base, idx: None, c, .. } if *c >= 0 => match base.k {
                EK::Var(u) => Some((u, *c as u32)),
                _ => None,
            },
            _ => None,
        };
        if let EK::Elem(u, idx) = &x.k {
            // an element of an array of nets with resolved strengths
            if let Some(sv) = self.env.str_var(*u) {
                let mut vals = Vec::with_capacity(idx.len());
                for i in idx {
                    match &i.k {
                        EK::Const(c) => vals.push(c.clone()),
                        _ => return crate::switch::fmt_v_value(v, n),
                    }
                }
                if let Some(k) = elem_offset(self.env.var(*u), &vals, idx) {
                    let sw = self.env.var(sv).w;
                    let sx = self.env.get(sv, k);
                    return crate::switch::fmt_v_bits(&sx, sw, 0, n);
                }
            }
        }
        if let Some((u, off)) = src {
            if let Some(sv) = self.env.str_var(u) {
                let sw = self.env.var(sv).w;
                if off + n <= sw / 8 {
                    let sx = self.env.get(sv, 0);
                    return crate::switch::fmt_v_bits(&sx, sw, off, n);
                }
            }
        }
        crate::switch::fmt_v_value(v, n)
    }

    /// $display-style formatting of an argument list
    pub fn format(&mut self, args: &[Expr], default_conv: char, scope: &str) -> R<String> {
        let mut out = String::new();
        let mut i = 0;
        while i < args.len() {
            let a = &args[i];
            i += 1;
            if let (EK::Const(v), true) = (&a.k, is_string_lit(a)) {
                let s = val::to_str(a.w, v);
                let bytes = s.as_bytes();
                let mut j = 0;
                while j < bytes.len() {
                    let c = bytes[j];
                    if c == b'%' && j + 1 < bytes.len() {
                        j += 1;
                        let st = j;
                        // flags: `-` (left-justify) and `+` (always print a sign)
                        let mut plus = false;
                        while j < bytes.len() && (bytes[j] == b'-' || bytes[j] == b'+') {
                            plus |= bytes[j] == b'+';
                            j += 1;
                        }
                        let fl = &s[st..j];
                        let st = j;
                        while j < bytes.len() && (bytes[j] == b'.' || bytes[j].is_ascii_digit()) {
                            j += 1;
                        }
                        let spec = &s[st..j];
                        let left = fl.contains('-');
                        let spec_n = spec;
                        let (wpart, prec) = match spec_n.find('.') {
                            Some(p) => (&spec_n[..p], spec_n[p + 1..].parse::<usize>().ok()),
                            None => (spec_n, None),
                        };
                        let width = if wpart.is_empty() { None } else { wpart.parse::<usize>().ok() };
                        let conv = if j < bytes.len() { bytes[j] as char } else { '%' };
                        j += 1;
                        match conv {
                            '%' => out.push('%'),
                            'm' | 'M' => out.push_str(scope),
                            'l' | 'L' => out.push_str(&binding(scope)),
                            _ => {
                                if i < args.len() {
                                    let x = &args[i];
                                    i += 1;
                                    if x.ct.is_some() {
                                        out.push_str(&self.fmt_cont(x)?);
                                        continue;
                                    }
                                    if let (EK::Sys(n, pa), 'p' | 'P') = (&x.k, conv) {
                                        if n == "$__pfarr" {
                                            out.push_str(&self.fmt_uarr(pa)?);
                                            continue;
                                        }
                                    }
                                    let v = self.eval(x)?;
                                    if let (EK::Sys(n, pa), 'p' | 'P') = (&x.k, conv) {
                                        if n == "$__pfmt" {
                                            let d = val::to_str(pa[1].w, &self.eval(&pa[1])?);
                                            out.push_str(&self.fmt_desc(&d, &v, x.w));
                                            continue;
                                        }
                                    }
                                    if (conv == 'p' || conv == 'P') && x.cls.is_some() {
                                        out.push_str(&self.fmt_class(v.lo(), 0));
                                        continue;
                                    }
                                    if conv == 'p' || conv == 'P' {
                                        // a fixed-size array property: its elements
                                        if let EK::Prop(b, idx) = &x.k {
                                            let h = self.eval(b)?.lo();
                                            let el = self.class_of(h).and_then(|c| self.env.classes()[c as usize].fields.get(*idx as usize)).and_then(|f| f.elem.clone());
                                            if let Some((ew, n, es, _)) = el {
                                                let el: Vec<String> = (0..n).rev().map(|k| crate::cont::fmt_p(&val::get_bits(&v, x.w, (k * ew) as i64, ew), ew, es, false, false)).collect();
                                                out.push_str(&format!("'{{{}}}", el.join(", ")));
                                                continue;
                                            }
                                        }
                                        out.push_str(&crate::cont::fmt_p(&v, x.w, x.s, x.st, x.real));
                                        continue;
                                    }
                                    let mut piece = if matches!(conv, 'v' | 'V') {
                                        let s = self.fmt_strength(x, &v);
                                        match width {
                                            Some(n) if s.len() < n => format!("{:>n$}", s, n = n),
                                            _ => s,
                                        }
                                    } else if x.real && !matches!(conv, 'f' | 'F' | 'e' | 'E' | 'g' | 'G' | 't' | 'T') {
                                        let f = real_of(&v);
                                        match conv {
                                            'd' | 'D' => format!("{}", f.round() as i64),
                                            _ => fmt::format(conv, width, &val::from_f64(64, f), 64, true),
                                        }
                                    } else {
                                        match conv {
                                            'f' | 'F' | 'e' | 'E' | 'g' | 'G' => {
                                                let f = if x.real { real_of(&v) } else { val::to_f64(x.w, x.s, &v) };
                                                fmt::format_real(conv, width, prec, f)
                                            }
                                            't' | 'T' if self.env.time_format(scope).is_some() => {
                                                let (u, tu, tp, suffix, tw) = self.env.time_format(scope).unwrap();
                                                let s = if !x.real && v.has_xz() {
                                                    fmt::fmt_dec(&v, x.w.max(1), false)
                                                } else {
                                                    let tp = prec.unwrap_or(tp);
                                                    if x.real {
                                                        format!("{:.*}{}", tp, real_of(&v) * 10f64.powi(u - tu), suffix)
                                                    } else {
                                                        format!("{}{}", fmt::fmt_time_int(&v, x.w, x.s, u - tu, tp), suffix)
                                                    }
                                                };
                                                let n = width.unwrap_or(tw);
                                                format!("{:>n$}", s, n = n)
                                            }
                                            // raw data of a string: its characters (as iverilog does for constants)
                                            'u' | 'U' | 'z' | 'Z' if x.st => val::to_str(x.w, &v),
                                            't' | 'T' if x.real => fmt::format_real('f', width, prec.or(Some(0)), real_of(&v)),
                                            _ => fmt_value(conv, width, &v, x),
                                        }
                                    };
                                    if plus && matches!(conv, 'd' | 'D' | 'f' | 'F' | 'e' | 'E' | 'g' | 'G') && piece.trim_start().starts_with(|c: char| c.is_ascii_digit()) {
                                        // the sign takes the place of the last padding character
                                        let t = piece.trim_start();
                                        let pad = piece.len() - t.len();
                                        piece = if pad > 0 { format!("{}+{}", &piece[..pad - 1], t) } else { format!("+{}", t) };
                                    }
                                    if left {
                                        let t = piece.trim_start().to_string();
                                        piece = format!("{:<width$}", t, width = width.unwrap_or(0));
                                    } else if wpart.len() > 1 && wpart.starts_with('0') && matches!(conv, 'd' | 'D' | 'f' | 'F' | 'e' | 'E' | 'g' | 'G' | 't' | 'T') {
                                        // %05d: padded with zeros after the sign
                                        let t = piece.trim_start();
                                        if !t.contains(['x', 'X', 'z', 'Z']) {
                                            let (sign, digits) = match (t.strip_prefix('-'), t.strip_prefix('+')) {
                                                (Some(r), _) => ("-", r),
                                                (_, Some(r)) => ("+", r),
                                                _ => ("", t),
                                            };
                                            let n = width.unwrap_or(0).saturating_sub(sign.len());
                                            piece = format!("{}{:0>n$}", sign, digits, n = n);
                                        }
                                    }
                                    out.push_str(&piece);
                                }
                            }
                        }
                    } else {
                        out.push(c as char);
                        j += 1;
                    }
                }
            } else if a.ct.is_some() {
                out.push_str(&self.fmt_cont(a)?);
            } else {
                let v = self.eval(a)?;
                if a.real {
                    out.push_str(&fmt::format_real('g', None, None, real_of(&v)));
                } else if is_string_lit(a) {
                    out.push_str(&val::to_str(a.w, &v));
                } else {
                    out.push_str(&fmt::format(default_conv, None, &v, a.w, a.s));
                }
            }
        }
        Ok(out)
    }

    // ------------------------------------------------------------ lvalues

    pub fn resolve(&mut self, lv: &LV, out: &mut Vec<Target>) -> R<()> {
        match lv {
            LV::Var(v) => out.push(Target { var: *v, off: 0, lo: 0, n: self.env.var(*v).w, full: true, valid: true, cel: None }),
            LV::Elem(v, idx) => {
                let mut iv = Vec::with_capacity(idx.len());
                for i in idx {
                    iv.push(self.eval(i)?);
                }
                let var = self.env.var(*v);
                let w = var.w;
                match elem_offset(var, &iv, idx) {
                    Some(o) => out.push(Target { var: *v, off: o, lo: 0, n: w, full: true, valid: true, cel: None }),
                    None => out.push(Target { var: *v, off: 0, lo: 0, n: w, full: true, valid: false, cel: None }),
                }
            }
            LV::Slice { base, idx, mul, c, w, .. } => {
                let mut inner = Vec::new();
                self.resolve(base, &mut inner)?;
                let mut t = inner.pop().ok_or("bad slice target")?;
                let off = match idx {
                    None => Some(*c),
                    Some(i) => {
                        let ix = self.eval(i)?;
                        to_i64(&ix, i.w, i.s).map(|k| mul * k + c)
                    }
                };
                match off {
                    // wholly outside the base (an inner packed dimension or a
                    // struct member): the write is dropped (IEEE 1800-2017 11.5.1)
                    Some(o) if o >= t.n as i64 || o + *w as i64 <= 0 => {
                        t.valid = false;
                        t.n = *w;
                        t.full = false;
                    }
                    Some(o) => {
                        t.lo += o;
                        t.n = *w;
                        t.full = false;
                    }
                    None => {
                        t.valid = false;
                        t.n = *w;
                        t.full = false;
                    }
                }
                out.push(t);
            }
            LV::Concat(parts) => {
                for (p, _) in parts {
                    self.resolve(p, out)?;
                }
            }
            LV::CElem(b, i) => {
                let t = self.cont_target(b, i)?;
                out.push(t);
            }
            LV::Prop(b, idx) => {
                let t = self.prop_target(b, *idx)?;
                out.push(t);
            }
        }
        Ok(())
    }

    /// split a value over resolved targets (most significant first)
    pub fn split(targets: Vec<Target>, v: V, w: u32) -> Vec<(Target, V)> {
        if targets.len() == 1 {
            let t = targets.into_iter().next().unwrap();
            let x = if t.n == w { v } else { val::ext(&v, w, t.n, false) };
            return vec![(t, x)];
        }
        let mut pos = w as i64;
        let mut out = Vec::with_capacity(targets.len());
        for t in targets {
            pos -= t.n as i64;
            let x = val::get_bits(&v, w, pos, t.n);
            out.push((t, x));
        }
        out
    }

    pub fn store(&mut self, t: &Target, x: V) {
        if !t.valid {
            return;
        }
        if t.full && !self.env.heap().managed.is_empty() {
            // the update of a nonblocking assignment of a whole container
            self.adopt_cont(t, &x);
        }
        if let Some((h, k, ct)) = &t.cel {
            // a partial write may create the element: one of a struct type
            // holding events gets new event objects
            let einit = if !t.full && !ct.eevo.is_empty() && !self.elem_exists(*h, k) { self.fresh_celem(ct) } else { ct.einit.clone() };
            // an element of a two-state type keeps no x/z bits
            let x = if !ct.ereal && x.has_xz() && ct.einit == V::zero(ct.ew) { x.two_state() } else { x };
            self.store_elem(*h, k, t.var, t.lo, t.n, t.full, x, ct.ew, Some(einit));
            return;
        }
        if t.full {
            self.env.put(t.var, t.off, x);
        } else {
            self.env.put_bits(t.var, t.off, t.lo, t.n, &x);
        }
    }

    pub fn assign(&mut self, lv: &LV, e: &Expr) -> R<()> {
        if let Some(ct) = &e.ct {
            let o = self.eval_cont(e)?;
            return self.store_cont(lv, o, ct);
        }
        let v = self.eval(e)?;
        self.assign_val(lv, v, e.w)
    }

    pub fn assign_val(&mut self, lv: &LV, v: V, w: u32) -> R<()> {
        // fast path: whole variable
        if let LV::Var(id) = lv {
            let vw = self.env.var(*id).w;
            let x = if vw == w { v } else { val::ext(&v, w, vw, false) };
            self.env.put(*id, 0, x);
            return Ok(());
        }
        let mut ts = Vec::with_capacity(2);
        self.resolve(lv, &mut ts)?;
        for (t, x) in Self::split(ts, v, w) {
            self.store(&t, x);
        }
        Ok(())
    }

    // ------------------------------------------------------------ statements (no timing)

    /// a loop iteration starts: the temporaries pushed on the GC shadow stack
    /// by the previous one (above `mark`, the depth when the loop started) are dead
    #[inline]
    fn next_iter(&mut self, mark: usize) -> R<()> {
        self.env.heap().gc.temps.truncate(mark);
        self.env.safe_point();
        if crate::interrupt::raised() {
            return Err(crate::interrupt::ERR.into());
        }
        Ok(())
    }

    #[inline]
    fn temps_mark(&mut self) -> usize {
        self.env.heap().gc.temps.len()
    }

    pub fn exec(&mut self, s: &Stmt) -> R<Flow> {
        if self.env.stmt_hook_on() {
            self.env.stmt_hook(s);
        }
        match s {
            Stmt::Line(l, s) => self.exec(s).map_err(|e| {
                // the innermost source location of a run-time error
                if e.contains(" [at file ") {
                    e
                } else {
                    format!("{} [at file {} line {}]", e, l.file, l.line)
                }
            }),
            Stmt::Block(id, l) => {
                for x in l {
                    match self.exec(x)? {
                        Flow::Normal => {}
                        Flow::Disable(b) if Some(b) == *id => return Ok(Flow::Normal),
                        f => return Ok(f),
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::Assign(lv, e) => {
                self.assign(lv, e)?;
                Ok(Flow::Normal)
            }
            Stmt::Nba(lv, e, d) => {
                let v = self.eval(e)?;
                let mut ts = Vec::with_capacity(1);
                self.resolve(lv, &mut ts)?;
                let delay = match d {
                    None => None,
                    Some(Timing::Delay(de)) => {
                        let dv = self.eval(de)?;
                        Some(delay_ticks(de, &dv))
                    }
                    Some(Timing::Event(terms)) => {
                        // the value and the target are taken now; the update
                        // waits for the event (IEEE 1800-2017 9.4.5)
                        let parts = Self::split(ts, v, e.w);
                        self.env.nba_ev(parts, terms, 1)?;
                        return Ok(Flow::Normal);
                    }
                    Some(Timing::Repeat(ne, terms)) => {
                        let nv = self.eval(ne)?;
                        let n = repeat_count(ne, &nv);
                        let parts = Self::split(ts, v, e.w);
                        self.env.nba_ev(parts, terms, n)?;
                        return Ok(Flow::Normal);
                    }
                    Some(Timing::Drive(dr)) => {
                        // synchronous drive (IEEE 1800-2017 14.16)
                        let nv = self.eval(&dr.n)?;
                        let n = repeat_count(&dr.n, &nv);
                        let sv = self.eval(&dr.skew)?;
                        let skew = delay_ticks(&dr.skew, &sv);
                        let fired = self.truth(&dr.fired)? == Some(true);
                        let parts = Self::split(ts, v, e.w);
                        if let Some((then, cond)) = &dr.edge {
                            let count = if n == 0 && fired { 0 } else { n.max(1) };
                            self.env.nba_ev_then(parts, &dr.ev, count, then, cond, skew)?;
                        } else if n == 0 && fired {
                            self.env.nba(parts, if skew > 0 { Some(skew) } else { None })?;
                        } else {
                            self.env.nba_ev_skew(parts, &dr.ev, n.max(1), skew)?;
                        }
                        return Ok(Flow::Normal);
                    }
                };
                let parts = Self::split(ts, v, e.w);
                self.env.nba(parts, delay)?;
                Ok(Flow::Normal)
            }
            Stmt::If(c, a, b) => {
                if self.truth(c)? == Some(true) {
                    self.exec(a)
                } else {
                    self.exec(b)
                }
            }
            Stmt::Case(kind, sel, items, default) => {
                let x = self.eval(sel)?;
                for (labels, body) in items {
                    for l in labels {
                        if self.case_match(*kind, sel, &x, l)? {
                            return self.exec(body);
                        }
                    }
                }
                self.exec(default)
            }
            Stmt::For(init, c, step, body) => {
                self.exec(init)?;
                let mark = self.temps_mark();
                loop {
                    if let Some(c) = c {
                        if self.truth(c)? != Some(true) {
                            break;
                        }
                    }
                    self.next_iter(mark)?;
                    match self.exec(body)? {
                        Flow::Normal | Flow::Continue => {}
                        Flow::Break => break,
                        f => return Ok(f),
                    }
                    self.exec(step)?;
                }
                Ok(Flow::Normal)
            }
            Stmt::While(c, body) => {
                let mark = self.temps_mark();
                while self.truth(c)? == Some(true) {
                    self.next_iter(mark)?;
                    match self.exec(body)? {
                        Flow::Normal | Flow::Continue => {}
                        Flow::Break => break,
                        f => return Ok(f),
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::DoWhile(body, c) => {
                let mark = self.temps_mark();
                loop {
                    self.next_iter(mark)?;
                    match self.exec(body)? {
                        Flow::Normal | Flow::Continue => {}
                        Flow::Break => break,
                        f => return Ok(f),
                    }
                    if self.truth(c)? != Some(true) {
                        break;
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::Repeat(c, body) => {
                let n = self.eval(c)?;
                let n = to_i64(&n, c.w, c.s).unwrap_or(0);
                let mark = self.temps_mark();
                for _ in 0..n.max(0) {
                    self.next_iter(mark)?;
                    match self.exec(body)? {
                        Flow::Normal | Flow::Continue => {}
                        Flow::Break => break,
                        f => return Ok(f),
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::Forever(body) => {
                let mark = self.temps_mark();
                loop {
                    self.next_iter(mark)?;
                    match self.exec(body)? {
                        Flow::Normal | Flow::Continue => {}
                        Flow::Break => return Ok(Flow::Normal),
                        f => return Ok(f),
                    }
                }
            }
            Stmt::Sys(name, args, _, _) if &**name == "$__init_local" => {
                // a fresh instance of an automatic variable declared in a
                // fork block: its events refer to new event objects
                if let Some(SysArg::E(e)) = args.first() {
                    if let EK::Const(v) = &e.k {
                        self.init_local(v.lo() as VarId);
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::Sys(name, args, scope, loc) => self.env.systask(name, args, scope, *loc),
            Stmt::Task(f, ins, outs) => self.task(*f, ins, outs),
            Stmt::VTask(f, slot, ins, outs) => self.vtask(*f, *slot, ins, outs),
            Stmt::Return(e) => {
                if let Some(e) = e {
                    // the elaborator rewrites `return e` into an assignment to the return var
                    let _ = e;
                }
                Ok(Flow::Return)
            }
            Stmt::Break => Ok(Flow::Break),
            Stmt::Continue => Ok(Flow::Continue),
            Stmt::Disable(b) => Ok(Flow::Disable(*b)),
            Stmt::Null => Ok(Flow::Normal),
            Stmt::Trigger(e, nb, d) => {
                let h = self.eval(e)?.lo();
                if *nb {
                    let delay = match d {
                        Some(de) => {
                            let dv = self.eval(de)?;
                            Some(delay_ticks(de, &dv))
                        }
                        None => None,
                    };
                    self.env.ev_nb(h, delay)?;
                } else {
                    self.ev_fire(h)?;
                }
                Ok(Flow::Normal)
            }
            Stmt::DisableFork => {
                self.env.disable_fork()?;
                Ok(Flow::Normal)
            }
            Stmt::Timed(..) | Stmt::Wait(..) | Stmt::Fork(..) | Stmt::WaitFork => {
                Err("timing control in a context that cannot suspend (function or static process)".into())
            }
        }
    }

    pub fn task(&mut self, f: FuncId, ins: &[Expr], outs: &[(LV, VarId)]) -> R<Flow> {
        let mut vals = Vec::with_capacity(ins.len());
        for a in ins {
            vals.push(self.eval_arg(a)?);
        }
        let crefs = self.const_refs(f, ins);
        self.task_vals_refs(f, vals, outs, &crefs)
    }

    /// call a task with evaluated inputs
    pub fn task_vals(&mut self, f: FuncId, vals: Vec<crate::cont::AV>, outs: &[(LV, VarId)]) -> R<Flow> {
        self.task_vals_refs(f, vals, outs, &[])
    }

    /// task_vals; `crefs`: actuals of `const ref` formals
    fn task_vals_refs(&mut self, f: FuncId, vals: Vec<crate::cont::AV>, outs: &[(LV, VarId)], crefs: &[(LV, VarId)]) -> R<Flow> {
        let func = self.env.func(f).clone();
        if trace_calls() {
            eprintln!("call {} (void) at {}", func.name, self.env.time());
        }
        let states = self.ref_states(&func, outs, crefs)?;
        let prev = self.ref_own(&func);
        let saved = if func.automatic { Some(self.save_frame(&func)) } else { None };
        if func.automatic {
            for l in func.locals.iter().chain(func.args.iter().filter(|a| a.0 == "output").map(|a| &a.1)) {
                self.init_local(*l);
            }
        }
        let bound = self.ref_bind(states);
        let mut vals = vals.into_iter();
        for (dir, v) in &func.args {
            if *dir != "output" {
                if let Some(x) = vals.next() {
                    if !bound.contains(v) {
                        self.put_arg(*v, x)?;
                    }
                }
            }
        }
        // the caller's frame saved by a recursive call is a root while the body runs
        let pins = self.pin_frame(saved.as_ref());
        let mark = self.temps_mark();
        let fl = self.exec(&func.body);
        self.env.heap().gc.temps.truncate(mark);
        self.env.heap().gc.pins.truncate(pins);
        let fl = fl;
        let mut outv = Vec::new();
        for (_, fv) in outs {
            if !bound.contains(fv) {
                outv.push(self.read_formal(*fv));
            }
        }
        if let Err(e) = fl {
            self.ref_leave(&func, prev);
            return Err(e);
        }
        let fl = fl?;
        self.ref_unbind(&func);
        if let Some(saved) = saved {
            self.env.frame_end(f);
            self.restore_frame(saved);
        }
        self.ref_leave(&func, prev);
        for ((lv, fv), v) in outs.iter().filter(|o| !bound.contains(&o.1)).zip(outv) {
            self.assign_formal(lv, *fv, v)?;
        }
        Ok(if fl == Flow::Finish { Flow::Finish } else { Flow::Normal })
    }

    pub fn case_match(&mut self, kind: CaseKind, sel: &Expr, x: &V, l: &InsideItem) -> R<bool> {
        match l {
            InsideItem::Range(..) => Ok(self.inside_match(sel, x, l)? == Some(true)),
            InsideItem::Val(le) => {
                let y = self.eval(le)?;
                let w = sel.w.max(le.w);
                Ok(match kind {
                    CaseKind::Case => val::ceq(w, x, &y),
                    CaseKind::Inside => val::weq(w, x, &y) == Some(true),
                    CaseKind::Casez | CaseKind::Casex => {
                        let n = val::nwords(w).max(1);
                        (0..n).all(|i| {
                            let (a1, b1, a2, b2) = (x.a_word(i), x.b_word(i), y.a_word(i), y.b_word(i));
                            // don't-care: z (a=0,b=1) bits for casez; x or z for casex
                            let dc = if kind == CaseKind::Casez { (b1 & !a1) | (b2 & !a2) } else { b1 | b2 };
                            ((a1 ^ a2) | (b1 ^ b2)) & !dc == 0
                        })
                    }
                })
            }
        }
    }
}

/// debugging aid: TALOS_TRACE_CALLS=1 prints every function call
pub fn trace_calls() -> bool {
    thread_local!(static ON: bool = std::env::var_os("TALOS_TRACE_CALLS").is_some());
    ON.with(|x| *x)
}

thread_local! {
    /// the library and cell of every instance, for `%l`
    static BINDINGS: std::cell::RefCell<std::collections::HashMap<String, String>> = Default::default();
}

pub fn set_bindings(insts: &[crate::ir::InstInfo]) {
    BINDINGS.with(|b| *b.borrow_mut() = insts.iter().map(|i| (i.path.clone(), format!("{}.{}", i.lib, i.def))).collect());
}

/// `%l`: the library binding of the instance `scope` is in (IEEE 1800-2017
/// 21.2.1.1, 33.7)
fn binding(scope: &str) -> String {
    BINDINGS.with(|b| {
        let b = b.borrow();
        let mut p = scope;
        loop {
            if let Some(x) = b.get(p) {
                return x.clone();
            }
            match p.rfind('.') {
                Some(k) => p = &p[..k],
                None => return "work.$unit".into(),
            }
        }
    })
}

/// a value formatted with a conversion: a string with `%s` gives its
/// characters, with a numeric conversion the integral value of its
/// characters; a vector as wide as a string handle is taken for one with
/// `%s` only if it names a string
fn fmt_value(conv: char, width: Option<usize>, v: &V, x: &Expr) -> String {
    use crate::strs::{self, STR_W};
    if x.w == STR_W && !matches!(conv, 's' | 'S') {
        if x.st {
            let h = v.lo();
            let n = (8 * strs::len(h) as u32).max(8);
            return fmt::format(conv, width, &strs::to_bits(h, n), n, false);
        }
    } else if x.w == STR_W && !x.st && !strs::is_live(v.lo()) {
        let s = String::from_utf8_lossy(&strs::bits_bytes(x.w, v)).into_owned();
        return match width {
            Some(n) if n > s.len() => format!("{:>n$}", s, n = n),
            _ => s,
        };
    }
    fmt::format(conv, width, v, x.w, x.s)
}

pub fn is_string_lit(e: &Expr) -> bool {
    e.st
}

fn merge_x(w: u32, x: &V, y: &V) -> V {
    let n = val::nwords(w).max(1);
    let mut a = vec![0u64; n];
    let mut b = vec![0u64; n];
    for i in 0..n {
        let (a1, b1, a2, b2) = (x.a_word(i), x.b_word(i), y.a_word(i), y.b_word(i));
        let same = !(a1 ^ a2) & !(b1 ^ b2) & !b1;
        a[i] = (a1 & same) | !same;
        b[i] = !same;
    }
    V::from_words(w, &a, &b)
}

fn real_bin(op: BOp, x: f64, y: f64) -> R<V> {
    Ok(match op {
        BOp::Add => real_v(x + y),
        BOp::Sub => real_v(x - y),
        BOp::Mul => real_v(x * y),
        BOp::Div => real_v(x / y),
        BOp::Pow => real_v(x.powf(y)),
        BOp::Eq | BOp::Ceq => V::bool1(x == y),
        BOp::Ne | BOp::Cne => V::bool1(x != y),
        BOp::Lt => V::bool1(x < y),
        BOp::Le => V::bool1(x <= y),
        BOp::Gt => V::bool1(x > y),
        BOp::Ge => V::bool1(x >= y),
        _ => return Err("invalid operator on real operands".into()),
    })
}

/// strength resolution of the drivers of a net (IEEE 1800 28.12): per bit,
/// the strongest 0 and the strongest 1 compete; equal strengths give x
fn resolve(w: u32, code: i64, prev: &V, drv: &[(u8, u8, V)]) -> V {
    let mut out = prev.clone();
    if !matches!(out, V::N(..)) || w > 64 {
        out = V::xall(w);
    }
    let mut res = V::zall(w);
    for b in 0..w {
        let (mut m0, mut m1) = (0u8, 0u8);
        let (mut any0, mut any1, mut anyx, mut anyd) = (false, false, false, false);
        for (s0, s1, x) in drv {
            match x.bit(b) {
                (false, false) if *s0 > 0 => {
                    m0 = m0.max(*s0);
                    any0 = true;
                    anyd = true;
                }
                (true, false) if *s1 > 0 => {
                    m1 = m1.max(*s1);
                    any1 = true;
                    anyd = true;
                }
                (true, true) => {
                    // an unknown value is ambiguous at its strongest strength
                    let s = (*s0).max(*s1);
                    m0 = m0.max(s);
                    m1 = m1.max(s);
                    anyx = true;
                    anyd = true;
                }
                _ => {}
            }
        }
        let v: (bool, bool) = match code {
            1 if anyd => {
                // wired and
                if any0 {
                    (false, false)
                } else if anyx {
                    (true, true)
                } else {
                    (true, false)
                }
            }
            2 if anyd => {
                if any1 {
                    (true, false)
                } else if anyx {
                    (true, true)
                } else {
                    (false, false)
                }
            }
            _ => {
                // implicit drivers of tri0 / tri1 (pull) and supply nets
                match code {
                    3 => m0 = m0.max(5),
                    4 => m1 = m1.max(5),
                    5 => m0 = 7,
                    6 => m1 = 7,
                    _ => {}
                }
                if m0 == 0 && m1 == 0 {
                    if code == 7 {
                        prev.bit(b)
                    } else {
                        (false, true)
                    }
                } else if m0 > m1 {
                    (false, false)
                } else if m1 > m0 {
                    (true, false)
                } else {
                    (true, true)
                }
            }
        };
        val::set_bits(&mut res, w, b as i64, 1, &V::N(v.0 as u64, v.1 as u64));
    }
    let _ = out;
    res
}

fn level(b: (bool, bool)) -> char {
    match b {
        (false, false) => '0',
        (true, false) => '1',
        _ => 'x',
    }
}

fn udp_level_match(sym: &str, v: char) -> bool {
    match sym {
        "?" => true,
        "b" => v != 'x',
        "0" | "1" | "x" => sym.starts_with(v),
        _ => false,
    }
}

fn udp_edge_match(sym: &str, from: char, to: char) -> bool {
    let lv = |c: char, v: char| match c {
        '?' => true,
        'b' => v != 'x',
        c => c == v,
    };
    match sym {
        "r" => from == '0' && to == '1',
        "f" => from == '1' && to == '0',
        "p" => matches!((from, to), ('0', '1') | ('0', 'x') | ('x', '1')),
        "n" => matches!((from, to), ('1', '0') | ('1', 'x') | ('x', '0')),
        "*" => from != to,
        s if s.starts_with('(') && s.len() >= 4 => {
            let c: Vec<char> = s.chars().collect();
            lv(c[1], from) && lv(c[2], to) && from != to
        }
        _ => false,
    }
}

fn is_edge_sym(s: &str) -> bool {
    matches!(s, "r" | "f" | "p" | "n" | "*") || s.starts_with('(')
}

/// evaluate a UDP table ("in in:q:o;..."); sequential tables process each
/// changed input as one edge
fn udp_eval(table: &str, seq: bool, q: char, prev: &[char], cur: &[char]) -> char {
    let rows: Vec<(Vec<&str>, char, char)> = table
        .split(';')
        .filter(|r| !r.is_empty())
        .filter_map(|r| {
            let p: Vec<&str> = r.split(':').collect();
            if p.len() != 3 {
                return None;
            }
            Some((p[0].split(' ').collect(), p[1].chars().next().unwrap_or('_'), p[2].chars().next().unwrap_or('x')))
        })
        .collect();
    let out_of = |o: char, q: char| if o == '-' { q } else { o };
    if !seq {
        for (syms, _, o) in &rows {
            if syms.iter().zip(cur).all(|(s, v)| udp_level_match(s, *v)) {
                return out_of(*o, q);
            }
        }
        return 'x';
    }
    let mut q = q;
    let mut state: Vec<char> = prev.to_vec();
    let changed: Vec<usize> = (0..cur.len()).filter(|&i| prev[i] != cur[i]).collect();
    for i in changed {
        let from = state[i];
        state[i] = cur[i];
        let st = |s: char, q: char| s == '_' || udp_level_match(&s.to_string(), q);
        // level-sensitive rows take precedence
        let lvl = rows.iter().find(|(syms, s, _)| !syms.iter().any(|x| is_edge_sym(x)) && st(*s, q) && syms.iter().zip(&state).all(|(x, v)| udp_level_match(x, *v)));
        let hit = match lvl {
            Some(r) => Some(r),
            None => rows.iter().find(|(syms, s, _)| {
                st(*s, q)
                    && syms.iter().enumerate().all(|(k, x)| {
                        if k == i {
                            is_edge_sym(x) && udp_edge_match(x, from, state[k])
                        } else {
                            !is_edge_sym(x) && udp_level_match(x, state[k])
                        }
                    })
            }),
        };
        q = match hit {
            Some((_, _, o)) => out_of(*o, q),
            None => 'x',
        };
    }
    q
}

/// The count of a `repeat` event control: a negative, x or z count is 0 (the
/// assignment happens as if there were no event control).
pub fn repeat_count(e: &Expr, v: &V) -> u64 {
    if e.real {
        let f = real_of(v);
        return if f <= 0.0 || f.is_nan() { 0 } else { f.round() as u64 };
    }
    if v.has_xz() || e.w == 0 {
        return 0;
    }
    if e.s && val::get_bits(v, e.w, (e.w - 1) as i64, 1).lo() == 1 {
        return 0;
    }
    match v {
        V::N(a, _) => *a,
        V::W(a, _) => {
            if a.iter().skip(1).any(|x| *x != 0) {
                u64::MAX
            } else {
                a[0]
            }
        }
    }
}

pub fn delay_ticks(e: &Expr, v: &V) -> u64 {
    if e.real {
        let f = real_of(v);
        if f <= 0.0 {
            0
        } else {
            f.round() as u64
        }
    } else {
        int_delay(v, e.w, e.s)
    }
}

/// an integral delay value as a 64-bit tick count (IEEE 1800-2017 9.4.1: x/z is
/// zero, a negative value is a 64-bit two's complement unsigned number, a
/// value wider than 64 bits saturates)
pub fn int_delay(v: &V, w: u32, s: bool) -> u64 {
    if v.has_xz() {
        return 0;
    }
    match v {
        V::N(a, _) => {
            if s {
                val::sext(*a, w) as u64
            } else {
                *a
            }
        }
        V::W(a, _) => {
            let neg = s && val::get_bits(v, w, (w - 1) as i64, 1).lo() == 1;
            let ext = if neg { !0 } else { 0 };
            let fits = a.iter().enumerate().skip(1).all(|(i, x)| if i + 1 == a.len() && w % 64 != 0 { *x == ext & val::mask(w % 64) } else { *x == ext });
            if fits && (neg == (a[0] >> 63 == 1)) {
                a[0]
            } else if neg {
                0
            } else {
                !0
            }
        }
    }
}

/// the leading characters of `s` (after white space) accepted by `f`, without `_`
fn leading(s: &str, f: impl Fn(char) -> bool) -> String {
    s.trim_start().chars().take_while(|c| f(*c)).filter(|c| *c != '_').collect()
}


impl<'a, E: Env> Ev<'a, E> {
    /// the string methods `$__str_NAME(s, args...)`
    pub fn string_method(&mut self, m: &str, args: &[Expr], w: u32) -> Result<V, String> {
        let ev = self;
        let sv = ev.eval(&args[0])?;
        let b = val::to_bytes(args[0].w, &sv);
        let mut rest = Vec::new();
        for a in &args[1..] {
            let x = ev.eval(a)?;
            rest.push((x, a.clone()));
        }
        let num = |i: usize| -> i64 { rest.get(i).and_then(|(x, e)| to_i64(x, e.w, e.s)).unwrap_or(0) };
        let text = || String::from_utf8_lossy(&b).into_owned();
        Ok(match m {
            // (ASCII letters only, byte by byte)
            "toupper" => val::bytes_val(w, &b.to_ascii_uppercase()),
            "tolower" => val::bytes_val(w, &b.to_ascii_lowercase()),
            "substr" => {
                // 6.16.8: an out-of-range i or j gives ""
                let (i, j) = (num(0), num(1));
                if i < 0 || j < i || j >= b.len() as i64 {
                    val::bytes_val(w, b"")
                } else {
                    val::bytes_val(w, &b[i as usize..=j as usize])
                }
            }
            "getc" => {
                // an x/z or out-of-range index reads 0
                let i = rest.first().and_then(|(x, e)| to_i64(x, e.w, e.s)).unwrap_or(-1);
                V::from_u64(w, if i < 0 { 0 } else { b.get(i as usize).copied().unwrap_or(0) as u64 })
            }
            // the digits are accumulated modulo 2^64: a value too large for the
            // result keeps its low bits (IEEE 1800-2017 6.16.9)
            "atoi" => {
                let s = text();
                let t = s.trim_start();
                let neg = t.starts_with('-');
                let d = leading(t.trim_start_matches(['-', '+']), |c| c.is_ascii_digit() || c == '_');
                let v = d.bytes().fold(0u64, |a, c| a.wrapping_mul(10).wrapping_add((c - b'0') as u64));
                V::from_i64(w, if neg { v.wrapping_neg() } else { v } as i64)
            }
            "atohex" => V::from_u64(w, radix_value(&leading(&text(), |c| c.is_ascii_hexdigit() || c == '_'), 16)),
            "atobin" => V::from_u64(w, radix_value(&leading(&text(), |c| matches!(c, '0' | '1' | '_')), 2)),
            "atooct" => V::from_u64(w, radix_value(&leading(&text(), |c| matches!(c, '0'..='7' | '_')), 8)),
            "atoreal" => {
                let t = text().trim().replace('_', "");
                let n = t.char_indices().take_while(|(i, c)| c.is_ascii_digit() || *c == '.' || (*i == 0 && (*c == '-' || *c == '+')) || *c == 'e' || *c == 'E').count();
                V::from_u64(64, t[..n].parse::<f64>().unwrap_or(0.0).to_bits())
            }
            "putc" => {
                let mut b = b.clone();
                // an x/z index writes nothing
                let i = rest.first().and_then(|(x, e)| to_i64(x, e.w, e.s)).unwrap_or(-1);
                let c = num(1);
                if i >= 0 && (i as usize) < b.len() && c as u8 != 0 {
                    b[i as usize] = c as u8;
                }
                val::bytes_val(w, &b)
            }
            "compare" | "icompare" => {
                let o = rest.first().map(|(x, e)| val::to_bytes(e.w, x)).unwrap_or_default();
                let (a, c) = if m == "icompare" { (b.to_ascii_lowercase(), o.to_ascii_lowercase()) } else { (b.clone(), o) };
                V::from_i64(w, match a.cmp(&c) {
                    std::cmp::Ordering::Less => -1,
                    std::cmp::Ordering::Equal => 0,
                    std::cmp::Ordering::Greater => 1,
                })
            }
            _ => return Err(format!("unsupported string method {}", m)),
        })
    }
}

/// digits of `radix` accumulated modulo 2^64
fn radix_value(d: &str, radix: u32) -> u64 {
    d.chars().fold(0u64, |a, c| a.wrapping_mul(radix as u64).wrapping_add(c.to_digit(16).unwrap_or(0) as u64))
}

/// the run-time error of a read (`read`) or write of member `k` of a tagged
/// union whose current tag is `cur` (None: unknown)
pub fn tag_mismatch(names: &[&str], k: usize, cur: Option<usize>, read: bool) -> String {
    let what = if read { "read" } else { "written" };
    let now = match cur.and_then(|c| names.get(c)) {
        Some(c) => format!("the tag is {}", c),
        None => "the tag is unknown".to_string(),
    };
    format!("tagged union member {} {} while {}", names.get(k).unwrap_or(&"?"), what, now)
}
