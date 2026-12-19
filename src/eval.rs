//! Expression evaluation and execution of timing-free statements.
//!
//! The evaluator is generic over an `Env` that owns variable storage, so the same
//! code serves the simulator and constant evaluation during elaboration.

use crate::fmt;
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
    fn random(&mut self) -> u32 {
        0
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
    fn trigger(&mut self, _v: VarId) {}
    fn call_depth(&mut self) -> &mut u32;
    /// the store of dynamic objects
    fn heap(&mut self) -> &mut crate::heap::Heap;
    /// the contents of the container held by `v` changed
    fn touch(&mut self, _v: VarId) {}
}

pub type R<T> = Result<T, String>;

/// flat element offset of an index list, None if x/z or out of bounds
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

    pub fn eval(&mut self, e: &Expr) -> R<V> {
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
                let bv = self.eval(base)?;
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
                        return Ok(x);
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
                if x.has_xz() {
                    real_v(0.0)
                } else {
                    real_v(val::to_f64(a.w, a.s, &x))
                }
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
                        let s = pos.map(|p| info.items[p].0.clone()).unwrap_or_default();
                        let (_, v) = val::from_str(&s);
                        val::ext(&v, (8 * s.len() as u32).max(8), w, false)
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

    /// call a function; with `cont` the container result is returned
    pub fn call_av(&mut self, f: FuncId, args: &[Expr], cont: bool) -> R<crate::cont::AV> {
        let mut vals = Vec::with_capacity(args.len());
        for a in args {
            vals.push(self.eval_arg(a)?);
        }
        let func = self.env.func(f).clone();
        {
            let d = self.env.call_depth();
            *d += 1;
            if *d > 10000 {
                return Err(format!("recursion too deep in {}", func.name));
            }
        }
        // automatic functions: save locals for re-entrancy
        let saved = if func.automatic { Some(self.save_frame(&func)) } else { None };
        for l in &func.locals {
            if func.automatic {
                let init = self.env.var(*l).init.clone();
                let n = self.env.var(*l).elems();
                for o in 0..n {
                    self.env.put(*l, o, init.clone());
                }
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
        let fl = self.exec(&func.body)?;
        let r = match func.ret {
            Some(rv) if cont => {
                let h = self.env.get(rv, 0).lo();
                let ct = self.env.var(rv).ct.clone().ok_or("function does not return a container")?;
                let o = self.env.heap().take(h).unwrap_or_else(|| crate::heap::Obj::empty(&ct));
                self.env.put(rv, 0, V::zero(64));
                crate::cont::AV::O(o)
            }
            Some(rv) => crate::cont::AV::V(self.env.get(rv, 0)),
            None => crate::cont::AV::V(V::zero(1)),
        };
        if let Some(saved) = saved {
            self.restore_frame(saved);
        }
        *self.env.call_depth() -= 1;
        if fl == Flow::Finish {
            return Err("$finish inside a function".into());
        }
        Ok(r)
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
            "$time" | "$stime" => V::from_u64(w, self.env.time()),
            "$realtime" => real_v(self.env.time() as f64),
            "$random" => V::from_u64(w, self.env.random() as u64),
            "$urandom" => V::from_u64(w, self.env.random() as u64),
            "$urandom_range" => {
                let hi = self.eval(arg(0)?)?;
                let lo = if args.len() > 1 { self.eval(&args[1])? } else { V::zero(32) };
                match (hi.to_u64(), lo.to_u64()) {
                    (Some(h), Some(l)) => {
                        let (h, l) = (h.max(l), h.min(l));
                        V::from_u64(w, l + (self.env.random() as u64) % (h - l + 1))
                    }
                    _ => V::xall(w),
                }
            }
            "$__2state" => self.eval(arg(0)?)?.two_state(),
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
                let x = self.eval(a)?;
                if x.has_xz() {
                    V::bool1(false)
                } else {
                    let c = val::popcount(a.w, &x);
                    V::bool1(if name == "$onehot" { c == 1 } else { c <= 1 })
                }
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
            "$pow" => {
                let x = real_of(&self.eval(arg(0)?)?);
                let y = real_of(&self.eval(arg(1)?)?);
                real_v(x.powf(y))
            }
            "$sformatf" | "$psprintf" => {
                let s = self.format(args, 'd', "")?;
                let (sw, sv) = val::from_str(&s);
                val::ext(&sv, sw, w, false)
            }
            "$strlen" => {
                let a = arg(0)?;
                let x = self.eval(a)?;
                V::from_u64(w, val::to_str(a.w, &x).len() as u64)
            }
            _ => return self.env.sysfunc(name, args, w),
        })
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
                        while j < bytes.len() && (bytes[j] == b'-' || bytes[j] == b'.' || bytes[j].is_ascii_digit()) {
                            j += 1;
                        }
                        let spec = &s[st..j];
                        let left = spec.starts_with('-');
                        let spec_n = spec.trim_start_matches('-');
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
                            'l' | 'L' => out.push_str("work.top"),
                            _ => {
                                if i < args.len() {
                                    let x = &args[i];
                                    i += 1;
                                    if x.ct.is_some() {
                                        out.push_str(&self.fmt_cont(x)?);
                                        continue;
                                    }
                                    let v = self.eval(x)?;
                                    if conv == 'p' || conv == 'P' {
                                        out.push_str(&crate::cont::fmt_p(&v, x.w, x.s, x.st, x.real));
                                        continue;
                                    }
                                    let mut piece = if x.real && !matches!(conv, 'f' | 'F' | 'e' | 'E' | 'g' | 'G' | 't' | 'T') {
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
                                            't' | 'T' if x.real => fmt::format_real('f', width, prec.or(Some(0)), real_of(&v)),
                                            _ => fmt::format(conv, width, &v, x.w, x.s),
                                        }
                                    };
                                    if left {
                                        let t = piece.trim_start().to_string();
                                        piece = format!("{:<width$}", t, width = width.unwrap_or(0));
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
        if let Some((h, k, ct)) = &t.cel {
            self.store_elem(*h, k, t.var, t.lo, t.n, t.full, x, ct.ew, Some(ct.einit.clone()));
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

    pub fn exec(&mut self, s: &Stmt) -> R<Flow> {
        match s {
            Stmt::Line(_, s) => self.exec(s),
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
                    Some(Timing::Event(_)) => return Err("event-controlled non-blocking assignment is not supported".into()),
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
                loop {
                    if let Some(c) = c {
                        if self.truth(c)? != Some(true) {
                            break;
                        }
                    }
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
                while self.truth(c)? == Some(true) {
                    match self.exec(body)? {
                        Flow::Normal | Flow::Continue => {}
                        Flow::Break => break,
                        f => return Ok(f),
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::DoWhile(body, c) => {
                loop {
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
                for _ in 0..n.max(0) {
                    match self.exec(body)? {
                        Flow::Normal | Flow::Continue => {}
                        Flow::Break => break,
                        f => return Ok(f),
                    }
                }
                Ok(Flow::Normal)
            }
            Stmt::Forever(body) => loop {
                match self.exec(body)? {
                    Flow::Normal | Flow::Continue => {}
                    Flow::Break => return Ok(Flow::Normal),
                    f => return Ok(f),
                }
            },
            Stmt::Sys(name, args, scope, loc) => self.env.systask(name, args, scope, *loc),
            Stmt::Task(f, ins, outs) => self.task(*f, ins, outs),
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
            Stmt::Trigger(v) => {
                self.env.trigger(*v);
                Ok(Flow::Normal)
            }
            Stmt::Timed(..) | Stmt::Wait(..) | Stmt::Fork(..) | Stmt::WaitFork | Stmt::DisableFork => {
                Err("timing control in a context that cannot suspend (function or static process)".into())
            }
        }
    }

    pub fn task(&mut self, f: FuncId, ins: &[Expr], outs: &[(LV, VarId)]) -> R<Flow> {
        let mut vals = Vec::with_capacity(ins.len());
        for a in ins {
            vals.push(self.eval_arg(a)?);
        }
        let func = self.env.func(f).clone();
        let saved = if func.automatic { Some(self.save_frame(&func)) } else { None };
        if func.automatic {
            for l in func.locals.iter().chain(func.args.iter().filter(|a| a.0 == "output").map(|a| &a.1)) {
                let init = self.env.var(*l).init.clone();
                let n = self.env.var(*l).elems();
                for o in 0..n {
                    self.env.put(*l, o, init.clone());
                }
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
        let fl = self.exec(&func.body)?;
        let mut outv = Vec::new();
        for (_, fv) in outs {
            outv.push(self.read_formal(*fv));
        }
        if let Some(saved) = saved {
            self.restore_frame(saved);
        }
        for ((lv, fv), v) in outs.iter().zip(outv) {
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

pub fn delay_ticks(e: &Expr, v: &V) -> u64 {
    if e.real {
        let f = real_of(v);
        if f <= 0.0 {
            0
        } else {
            f.round() as u64
        }
    } else {
        to_i64(v, e.w, e.s).map(|x| x.max(0) as u64).unwrap_or(0)
    }
}
