//! Evaluation of container expressions: dynamic arrays, queues and
//! associative arrays stored in the kernel heap (see `heap`).

use crate::elab::STR_W;
use crate::eval::{elem_offset, to_i64, Env, Ev, R};
use crate::heap::{Key, Obj};
use crate::ir::*;
use crate::value::{self as val, V};
use std::cmp::Ordering;
use std::collections::VecDeque;
use std::rc::Rc;

/// a place holding a container handle
#[derive(Debug, Clone)]
pub enum Slot {
    /// element `off` of a variable
    Var(VarId, usize),
    /// element `key` of the container `h`; the first field is the variable at the root
    El(VarId, u64, Key),
    /// a temporary object outside any variable
    Tmp(u64),
    /// property `idx` of the class object `h`
    Prop(u64, u32),
    /// a container member of a struct (64 bits of a place, see sdyn.rs):
    /// changed in place only while the place is its only holder
    Bits(crate::eval::Target),
}

/// a container operand: an object in the heap or a temporary value
pub enum CRef {
    H(u64),
    O(Obj),
}

/// an argument value passed to or from a subroutine
pub enum AV {
    V(V),
    O(Obj),
}

fn ctx(e: &Expr) -> R<Rc<CTy>> {
    e.ct.clone().ok_or_else(|| "not a container expression".to_string())
}

/// key of a container element from an index / key value
pub fn key_of(ct: &CTy, v: &V, ie: &Expr) -> Option<Key> {
    match &ct.kind {
        CKind::Dyn | CKind::Queue(_) => to_i64(v, ie.w, ie.s).filter(|x| *x >= 0).map(|x| Key::Int(x as i128)),
        CKind::Assoc(AKey::Int { w, .. }) if *w > 64 => {
            // wide keys: big-endian bytes, one char each (ordered as the
            // unsigned value)
            if v.has_xz() {
                return None;
            }
            let x = val::ext(v, ie.w, *w, ie.s);
            let nb = (*w as usize).div_ceil(8);
            let bytes: String = (0..nb).rev().map(|i| char::from(val::get_bits(&x, *w, (i * 8) as i64, 8).lo() as u8)).collect();
            Some(Key::Str(bytes))
        }
        CKind::Assoc(AKey::Int { w, s }) => {
            if v.has_xz() {
                return None;
            }
            let x = v.lo() & val::mask(*w);
            Some(Key::Int(if *s { val::sext(x, *w) as i128 } else { x as i128 }))
        }
        CKind::Assoc(AKey::Wild) => {
            if v.has_xz() {
                return None;
            }
            let x = if ie.s { val::sext(v.lo(), ie.w.min(64)) as i128 } else { v.lo() as i128 };
            Some(Key::Int(x))
        }
        CKind::Assoc(AKey::Str) => Some(Key::Str(val::to_str(ie.w, v))),
    }
}

/// value and width of a key (an index of a dynamic array / queue is an int)
pub fn key_val(ct: &CTy, k: &Key) -> (V, u32) {
    match (k, &ct.kind) {
        (Key::Int(i), CKind::Assoc(AKey::Int { w, .. })) => (V::from_u64(*w, *i as u64), *w),
        (Key::Int(i), CKind::Assoc(AKey::Wild)) => (V::from_u64(64, *i as u64), 64),
        (Key::Int(i), _) => (V::from_i64(32, *i as i64), 32),
        (Key::Str(s), CKind::Assoc(AKey::Int { w, .. })) => {
            let mut x = V::zero(*w);
            let n = s.chars().count();
            for (k, c) in s.chars().enumerate() {
                let i = (n - 1 - k) * 8;
                val::set_bits(&mut x, *w, i as i64, 8.min(*w - i as u32), &V::from_u64(8, c as u64));
            }
            (x, *w)
        }
        (Key::Str(s), _) => (crate::strs::val(s.as_bytes()), STR_W),
    }
}

fn elem_at(o: &Obj, k: &Key) -> Option<V> {
    match (o, k) {
        (Obj::Seq(q), Key::Int(i)) => q.get(*i as usize).cloned(),
        (Obj::Map(m, d), _) => m.get(k).cloned().or_else(|| d.clone()),
        _ => None,
    }
}

/// convert an element between container element types
fn conv(x: V, from: &CTy, to: &CTy) -> V {
    if from.ew == to.ew || from.ereal || to.ereal {
        x
    } else {
        val::ext(&x, from.ew, to.ew, from.es)
    }
}

fn cmp_vals(a: &V, b: &V, w: u32, s: bool, st: bool, real: bool) -> Ordering {
    if real {
        let (x, y) = (f64::from_bits(a.lo()), f64::from_bits(b.lo()));
        return x.partial_cmp(&y).unwrap_or(Ordering::Equal);
    }
    if st {
        return val::to_str(w, a).cmp(&val::to_str(w, b));
    }
    if val::lt(w, s, a, b) == Some(true) {
        Ordering::Less
    } else if val::lt(w, s, b, a) == Some(true) {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

impl<'a, E: Env> Ev<'a, E> {
    // ------------------------------------------------------------ places

    /// the handle held by a storage expression (0 if empty or absent), without creating anything
    pub fn handle_of(&mut self, e: &Expr) -> R<u64> {
        Ok(match &e.k {
            EK::Var(v) => self.env.get(*v, 0).lo(),
            EK::Elem(v, idx) => {
                let mut iv = Vec::with_capacity(idx.len());
                for i in idx {
                    iv.push(self.eval(i)?);
                }
                match elem_offset(self.env.var(*v), &iv, idx) {
                    Some(o) => self.env.get(*v, o).lo(),
                    None => 0,
                }
            }
            EK::Prop(b, idx) => {
                let h = self.eval(b)?.lo();
                self.prop_get(h, *idx)?.lo()
            }
            // a container member of a struct value (looked into, not copied)
            EK::Slice { .. } => self.eval_nh(e)?.lo(),
            EK::CIdx(b, i) => {
                let bct = ctx(b)?;
                let h = self.handle_of(b)?;
                let kv = self.eval(i)?;
                match self.ckey(&bct, &kv, i) {
                    Some(k) => self.env.heap().get(h).and_then(|o| elem_at(o, &k)).map(|x| x.lo()).unwrap_or(0),
                    None => 0,
                }
            }
            _ => return Err("not a container variable".into()),
        })
    }

    /// the place a storage expression designates (None if an index is invalid)
    pub fn slot(&mut self, e: &Expr) -> R<Option<Slot>> {
        Ok(match &e.k {
            EK::Var(v) => Some(Slot::Var(*v, 0)),
            EK::Elem(v, idx) => {
                let mut iv = Vec::with_capacity(idx.len());
                for i in idx {
                    iv.push(self.eval(i)?);
                }
                elem_offset(self.env.var(*v), &iv, idx).map(|o| Slot::Var(*v, o))
            }
            EK::Prop(b, idx) => {
                let h = self.eval(b)?.lo();
                self.prop_get(h, *idx)?;
                Some(Slot::Prop(h, *idx))
            }
            EK::CIdx(b, i) => {
                let bct = ctx(b)?;
                let bs = match self.slot(b)? {
                    Some(s) => s,
                    None => return Ok(None),
                };
                let h = self.slot_ensure(&bs, &bct);
                let kv = self.eval(i)?;
                match self.ckey(&bct, &kv, i) {
                    Some(k) if h != 0 => Some(Slot::El(self.root_of(&bs), h, k)),
                    _ => None,
                }
            }
            EK::Slice { .. } => match expr_lv(e) {
                Some(lv) => self.lv_slot(&lv)?,
                None => None,
            },
            _ => None,
        })
    }

    fn slot_get(&mut self, s: &Slot) -> u64 {
        match s {
            Slot::Var(v, o) => self.env.get(*v, *o).lo(),
            Slot::El(_, h, k) => self.env.heap().get(*h).and_then(|o| elem_at(o, k)).map(|x| x.lo()).unwrap_or(0),
            Slot::Tmp(h) => *h,
            Slot::Prop(h, i) => match self.env.heap().get(*h) {
                Some(Obj::Class(_, f, _)) => f.get(*i as usize).map(|x| x.lo()).unwrap_or(0),
                _ => 0,
            },
            Slot::Bits(t) => {
                let x = match &t.cel {
                    Some((h, k, _)) => match self.env.heap().get(*h) {
                        Some(Obj::Class(_, f, _)) => match k {
                            Key::Int(i) => f.get(*i as usize).cloned(),
                            _ => None,
                        },
                        Some(o) => elem_at(o, k),
                        None => None,
                    },
                    None => Some(self.env.get(t.var, t.off)),
                };
                match x {
                    // the width of the whole place does not matter: bits above
                    // it read as zero
                    Some(x) => val::get_bits(&x, t.lo as u32 + 64, t.lo, 64).lo(),
                    None => 0,
                }
            }
        }
    }

    /// the variable to notify when the contents of a place change
    pub fn root_of(&self, s: &Slot) -> VarId {
        match slot_root(s) {
            Some(v) => v,
            None => self.env.heap_var().unwrap_or(0),
        }
    }

    fn slot_set(&mut self, s: &Slot, x: V) {
        match s {
            Slot::Var(v, o) => self.env.put(*v, *o, x),
            Slot::El(_, h, k) => {
                if let Some(o) = self.env.heap().get_mut(*h) {
                    match (o, k) {
                        (Obj::Seq(q), Key::Int(i)) => {
                            if let Some(y) = q.get_mut(*i as usize) {
                                *y = x;
                            }
                        }
                        (Obj::Map(m, _), _) => {
                            m.insert(k.clone(), x);
                        }
                        _ => {}
                    }
                }
            }
            Slot::Tmp(_) => {}
            Slot::Bits(t) => self.store(t, x),
            Slot::Prop(h, i) => {
                if let Some(Obj::Class(_, f, _)) = self.env.heap().get_mut(*h) {
                    if let Some(y) = f.get_mut(*i as usize) {
                        *y = x;
                    }
                }
            }
        }
    }

    /// the handle of the container at a place, created empty if needed (0 if it cannot be)
    fn slot_ensure(&mut self, s: &Slot, ct: &Rc<CTy>) -> u64 {
        let h = self.slot_get(s);
        if let Slot::Bits(_) = s {
            // the container of a struct member is changed in place when the
            // member is its only holder; else it may be shared by copies of
            // the struct, and the member gets a copy to change (see sdyn.rs)
            if self.env.heap().is_owned(h) {
                return h;
            }
            let nh = crate::sdyn::cow(self.env.heap(), h, ct);
            self.slot_set(s, V::N(nh, 0));
            if self.slot_get(s) != nh {
                return 0;
            }
            self.env.heap().own(nh);
            return nh;
        }
        if h != 0 {
            return h;
        }
        let nh = self.env.heap().alloc(Obj::empty(ct));
        self.slot_set(s, V::N(nh, 0));
        if self.slot_get(s) != nh {
            self.env.heap().free(nh, ct);
            return 0;
        }
        nh
    }

    /// store a container value at a place
    fn slot_store(&mut self, s: &Slot, mut o: Obj, ct: &Rc<CTy>) {
        if let (CKind::Queue(Some(n)), Obj::Seq(q)) = (&ct.kind, &mut o) {
            let extra: VecDeque<V> = if q.len() > *n as usize + 1 { q.split_off(*n as usize + 1) } else { VecDeque::new() };
            if !extra.is_empty() {
                self.env.heap().release(Obj::Seq(extra), ct);
            }
        }
        // (elements copied from elsewhere that hold containers of struct
        // members: those are now shared, see sdyn.rs)
        self.env.heap().disown_obj(&o, ct);
        let h = self.slot_get(s);
        if let Slot::Bits(_) = s {
            if self.env.heap().is_owned(h) {
                self.env.heap().replace(h, o, ct);
            } else {
                let nh = self.env.heap().alloc_managed(o, ct);
                self.env.heap().own(nh);
                self.slot_set(s, V::N(nh, 0));
                if self.slot_get(s) != nh {
                    self.env.heap().disown(nh);
                }
            }
        } else if h == 0 {
            let nh = self.env.heap().alloc(o);
            self.slot_set(s, V::N(nh, 0));
            if self.slot_get(s) != nh {
                self.env.heap().free(nh, ct);
            }
        } else {
            self.env.heap().replace(h, o, ct);
        }
        let v = self.root_of(s);
        self.env.touch(v);
    }

    /// the place of a container lvalue
    fn lv_slot(&mut self, lv: &LV) -> R<Option<Slot>> {
        Ok(match lv {
            LV::Var(v) => Some(Slot::Var(*v, 0)),
            LV::Elem(v, idx) => {
                let mut iv = Vec::with_capacity(idx.len());
                for i in idx {
                    iv.push(self.eval(i)?);
                }
                elem_offset(self.env.var(*v), &iv, idx).map(|o| Slot::Var(*v, o))
            }
            LV::CElem(b, i) => self.slot(&Expr { k: EK::CIdx(b.clone(), i.clone()), ..(**b).clone() })?,
            LV::Prop(b, idx) => {
                let h = self.eval(b)?.lo();
                self.prop_get(h, *idx)?;
                Some(Slot::Prop(h, *idx))
            }
            LV::Slice { .. } => {
                // a container member of a struct
                let mut ts = Vec::with_capacity(1);
                self.resolve(lv, &mut ts)?;
                match ts.pop() {
                    Some(t) if t.valid => Some(Slot::Bits(t)),
                    _ => None,
                }
            }
            _ => return Err("invalid container assignment target".into()),
        })
    }

    /// assign a container value to an lvalue
    pub fn store_cont(&mut self, lv: &LV, o: Obj, ct: &Rc<CTy>) -> R<()> {
        // a fixed-size unpacked array (an output argument bound to one, or
        // the target of a dynamic array / queue): element-wise, and only
        // of the same number of elements (IEEE 1800-2017 7.6: a run-time
        // error otherwise)
        if let LV::Var(v) = lv {
            let var = self.env.var(*v);
            if var.is_array() && var.ct.is_none() && !ct.is_assoc() && ct.econt.is_none() {
                let (n, w, ew) = (var.elems(), var.w, ct.ew);
                let name = var.name.clone();
                let len = match &o {
                    Obj::Seq(q) => q.len(),
                    _ => 0,
                };
                if len != n {
                    self.env.heap().release(o, ct);
                    return Err(format!("assignment of {} element{} to the fixed-size unpacked array {} of {} element{}", len, if len == 1 { "" } else { "s" }, name, n, if n == 1 { "" } else { "s" }));
                }
                if let Obj::Seq(q) = &o {
                    let var = self.env.var(*v).clone();
                    for (k, x) in q.iter().enumerate() {
                        let x = if w == ew || ct.ereal { x.clone() } else { val::ext(x, ew, w, ct.es) };
                        self.env.put(*v, crate::eval::decl_off(&var, k), x);
                    }
                }
                self.env.heap().release(o, ct);
                return Ok(());
            }
        }
        match self.lv_slot(lv)? {
            Some(s) => self.slot_store(&s, o, ct),
            None => self.env.heap().release(o, ct),
        }
        Ok(())
    }

    /// target of a write to a container element
    pub fn cont_target(&mut self, b: &Expr, i: &Expr) -> R<crate::eval::Target> {
        let bct = ctx(b)?;
        let s = self.slot(b)?;
        let mut t = crate::eval::Target { var: 0, off: 0, lo: 0, n: bct.ew, full: true, valid: false, cel: None };
        if let Some(s) = s {
            t.var = self.root_of(&s);
            let h = self.slot_ensure(&s, &bct);
            let kv = self.eval(i)?;
            if let (Some(k), true) = (self.ckey(&bct, &kv, i), h != 0) {
                let exists = match self.env.heap().get(h) {
                    // writing q[$+1] appends to a queue (within its bound)
                    Some(Obj::Seq(q)) => match (&k, &bct.kind) {
                        (Key::Int(x), CKind::Queue(bound)) => (*x as usize) < q.len() || (*x as usize == q.len() && bound.map(|n| q.len() <= n as usize).unwrap_or(true)),
                        (Key::Int(x), _) => (*x as usize) < q.len(),
                        _ => false,
                    },
                    Some(Obj::Map(..)) => true,
                    _ => false,
                };
                if exists {
                    t.valid = true;
                    t.cel = Some((h, k, bct.clone()));
                }
            }
        }
        Ok(t)
    }

    /// write an element (or some of its bits) of a container
    pub fn store_elem(&mut self, h: u64, k: &Key, root: VarId, lo: i64, n: u32, full: bool, x: V, ew: u32, einit: Option<V>) {
        let mut done = false;
        if let Some(o) = self.env.heap().get_mut(h) {
            let cur: Option<&mut V> = match (o, k) {
                (Obj::Seq(q), Key::Int(i)) => {
                    if *i as usize == q.len() {
                        q.push_back(einit.clone().unwrap_or_else(|| V::zero(ew)));
                    }
                    q.get_mut(*i as usize)
                }
                (Obj::Map(m, d), _) => {
                    let init = d.clone().or(einit).unwrap_or_else(|| V::zero(ew));
                    Some(m.entry(k.clone()).or_insert(init))
                }
                (Obj::Class(_, f, _), Key::Int(i)) => f.get_mut(*i as usize),
                _ => None,
            };
            if let Some(c) = cur {
                if full {
                    *c = x;
                } else {
                    val::set_bits(c, ew, lo, n, &x);
                }
                done = true;
            }
        }
        if done {
            self.env.touch(root);
        }
    }

    // ------------------------------------------------------------ values

    pub fn cref(&mut self, e: &Expr) -> R<CRef> {
        match &e.k {
            EK::Var(_) | EK::Elem(..) | EK::CIdx(..) | EK::Prop(..) | EK::Slice { .. } => Ok(CRef::H(self.handle_of(e)?)),
            _ => Ok(CRef::O(self.eval_cont(e)?)),
        }
    }

    fn with_obj<T>(&mut self, r: &CRef, f: impl FnOnce(Option<&Obj>) -> T) -> T {
        match r {
            CRef::H(h) => {
                let h = *h;
                f(self.env.heap().get(h))
            }
            CRef::O(o) => f(Some(o)),
        }
    }

    /// the elements of a container operand: (key, value)
    fn elems(&mut self, r: &CRef) -> Vec<(Key, V)> {
        self.with_obj(r, |o| match o {
            Some(Obj::Seq(q)) => q.iter().enumerate().map(|(i, x)| (Key::Int(i as i128), x.clone())).collect(),
            Some(Obj::Map(m, _)) => m.iter().map(|(k, x)| (k.clone(), x.clone())).collect(),
            _ => Vec::new(),
        })
    }

    /// value of a container expression (an owned copy)
    pub fn eval_cont(&mut self, e: &Expr) -> R<Obj> {
        let ct = ctx(e)?;
        Ok(match &e.k {
            EK::Var(_) | EK::Elem(..) | EK::CIdx(..) | EK::Prop(..) | EK::Slice { .. } => {
                let h = self.handle_of(e)?;
                self.env.heap().copy_of(h, &ct)
            }
            EK::VCall(f, slot, args) => match self.vcall_av(*f, *slot, args, true)? {
                AV::O(o) => o,
                AV::V(_) => Obj::empty(&ct),
            },
            EK::CLit(items) => self.clit(&ct, items)?,
            EK::Seq(st, x) => {
                self.exec(st)?;
                self.eval_cont(x)?
            }
            EK::CNew(n, src) => {
                let nv = self.eval(n)?;
                let k = to_i64(&nv, n.w, n.s).ok_or("new[] size has x/z bits")?;
                if k < 0 {
                    return Err(format!("new[] size {} is negative", k));
                }
                let mut q: VecDeque<V> = VecDeque::with_capacity(k as usize);
                if let Some(src) = src {
                    let sct = ctx(src)?;
                    if let Obj::Seq(sq) = self.eval_cont(src)? {
                        for x in sq.into_iter().take(k as usize) {
                            q.push_back(conv(x, &sct, &ct));
                        }
                    }
                }
                while q.len() < k as usize {
                    // new elements of an array of events are new events
                    let x = self.fresh_celem(&ct);
                    q.push_back(x);
                }
                Obj::Seq(q)
            }
            EK::CSlice(b, lo, hi) => {
                let r = self.cref(b)?;
                let lv = self.eval(lo)?;
                let hv = self.eval(hi)?;
                let (l, h) = match (to_i64(&lv, lo.w, lo.s), to_i64(&hv, hi.w, hi.s)) {
                    (Some(l), Some(h)) => (l, h),
                    _ => return Ok(Obj::empty(&ct)),
                };
                let part: VecDeque<V> = self.with_obj(&r, |o| match o {
                    Some(Obj::Seq(q)) if !q.is_empty() => {
                        let l = l.max(0);
                        let h = h.min(q.len() as i64 - 1);
                        if l > h {
                            VecDeque::new()
                        } else {
                            q.range(l as usize..=h as usize).cloned().collect()
                        }
                    }
                    _ => VecDeque::new(),
                });
                let o = Obj::Seq(part);
                match r {
                    CRef::H(_) => self.env.heap().deep(&o, &ct),
                    CRef::O(_) => o,
                }
            }
            EK::CCall(c) => match self.ccall(e, c)? {
                AV::O(o) => o,
                AV::V(_) => return Err("method does not return a container".into()),
            },
            EK::Call(f, args) => match self.call_av(*f, args, true)? {
                AV::O(o) => o,
                AV::V(_) => Obj::empty(&ct),
            },
            EK::Cond(c, a, b) => {
                if self.truth(c)? == Some(true) {
                    self.eval_cont(a)?
                } else {
                    self.eval_cont(b)?
                }
            }
            EK::Sys(n, _) if n.starts_with("$__h_mb_") => {
                // a container message of a mailbox (see sdyn.rs)
                let h = self.eval(e)?.lo();
                self.env.heap().copy_of(h, &ct)
            }
            EK::Sys(n, _) if n == "$__cpack" => {
                let bits = self.stream_bits(e)?;
                Obj::Seq(bits.into_iter().map(|(a, b)| V::from_words(1, &[a as u64], &[b as u64])).collect())
            }
            EK::Sys(n, a) if n == "$__cunpack" => {
                // fill elements from the stream, most significant bit first;
                // the last element is padded with zeros on the right
                let bits = self.stream_bits(&a[0])?;
                let ew = if ct.est { 8 } else { ct.ew.max(1) } as usize;
                let mut q = VecDeque::new();
                for chunk in bits.chunks(ew) {
                    let mut x = bits_value(chunk, ew as u32);
                    if ct.est {
                        let c = x.lo() as u8;
                        x = crate::strs::val(if c == 0 { &[] } else { std::slice::from_ref(&c) });
                    }
                    q.push_back(x);
                }
                if let CKind::Queue(Some(max)) = ct.kind {
                    q.truncate(max as usize + 1);
                }
                Obj::Seq(q)
            }
            _ => return Err("unsupported container expression".into()),
        })
    }

    /// the bits of a `$__cpack` stream (4-state: value bit, x/z bit), first
    /// bit = most significant
    pub fn stream_bits(&mut self, e: &Expr) -> R<Vec<(bool, bool)>> {
        let args = match &e.k {
            EK::Sys(n, a) if n == "$__cpack" => a,
            _ => {
                // a container of bits
                let ct = ctx(e)?;
                let mut out = Vec::new();
                let o = self.eval_cont(e)?;
                push_obj_bits(&o, &ct, &mut out);
                return Ok(out);
            }
        };
        let left = self.eval(&args[0])?.lo() != 0;
        let n = (self.eval(&args[1])?.lo() as usize).max(1);
        let mut bits = Vec::new();
        for it in &args[2..] {
            if let Some(ct) = it.ct.clone() {
                if matches!(&it.k, EK::Sys(n, _) if n == "$__cpack") {
                    bits.extend(self.stream_bits(it)?);
                } else {
                    let o = self.eval_cont(it)?;
                    push_obj_bits(&o, &ct, &mut bits);
                }
            } else if it.st {
                let v = self.eval(it)?;
                push_str_bits(&val::to_str(it.w, &v), &mut bits);
            } else {
                let v = self.eval(it)?;
                push_val_bits(&v, it.w, &mut bits);
            }
        }
        if left {
            // reverse the order of the n-bit slices (the last one may be shorter)
            let chunks: Vec<Vec<(bool, bool)>> = bits.chunks(n).map(|c| c.to_vec()).collect();
            bits = chunks.into_iter().rev().flatten().collect();
        }
        Ok(bits)
    }

    /// equality of two containers: same keys / sizes and equal elements
    pub fn cont_equal(&mut self, a: &Expr, b: &Expr) -> R<bool> {
        let (cta, ctb) = (ctx(a)?, ctx(b)?);
        let ra = self.cref(a)?;
        let rb = self.cref(b)?;
        let ea = self.elems(&ra);
        let eb = self.elems(&rb);
        if ea.len() != eb.len() {
            return Ok(false);
        }
        let w = cta.ew.max(ctb.ew);
        for ((ka, va), (kb, vb)) in ea.iter().zip(eb.iter()) {
            if cta.is_assoc() && ka != kb {
                return Ok(false);
            }
            let same = if cta.econt.is_some() || cta.edeep {
                // nested containers and structs holding containers: by contents
                self.elem_eq(va, vb, &cta)
            } else if cta.est || cta.ereal || cta.ecls.is_some() {
                va == vb
            } else {
                val::ceq(w, &val::ext(va, cta.ew, w, cta.es), &val::ext(vb, ctb.ew, w, ctb.es))
            };
            if !same {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn clit(&mut self, ct: &Rc<CTy>, items: &[CItem]) -> R<Obj> {
        let mut o = Obj::empty(ct);
        for it in items {
            match (it, &mut o) {
                (CItem::Elem(x), Obj::Seq(q)) => {
                    let v = if x.ct.is_some() { V::N(self.alloc_from(x)?, 0) } else { self.eval(x)? };
                    q.push_back(v)
                }
                (CItem::Splice(x), _) => {
                    let sct = ctx(x)?;
                    let so = self.eval_cont(x)?;
                    match (so, &mut o) {
                        (Obj::Seq(sq), Obj::Seq(q)) => q.extend(sq.into_iter().map(|v| conv(v, &sct, ct))),
                        (Obj::Map(sm, sd), Obj::Map(m, d)) => {
                            m.extend(sm.into_iter().map(|(k, v)| (k, conv(v, &sct, ct))));
                            if sd.is_some() {
                                *d = sd;
                            }
                        }
                        _ => return Err("incompatible container assignment".into()),
                    }
                }
                (CItem::Arr(v), Obj::Seq(q)) => {
                    let var = self.env.var(*v).clone();
                    for k in 0..var.elems() {
                        let x = self.env.get(*v, crate::eval::decl_off(&var, k));
                        if let (Some(et), Some(_)) = (&ct.econt, &var.ct) {
                            // a fixed-size array of containers: copies
                            let o = self.env.heap().copy_of(x.lo(), et);
                            q.push_back(V::N(self.env.heap().alloc(o), 0));
                            continue;
                        }
                        self.env.heap().disown_bits(&x, var.w);
                        q.push_back(if var.w == ct.ew || ct.ereal { x } else { val::ext(&x, var.w, ct.ew, var.signed) });
                    }
                }
                (CItem::Pair(k, x), Obj::Map(m, _)) => {
                    let kv = self.eval(k)?;
                    let v = if x.ct.is_some() { V::N(self.alloc_from(x)?, 0) } else { self.eval(x)? };
                    if let Some(key) = self.ckey(ct, &kv, k) {
                        m.insert(key, v);
                    }
                }
                (CItem::Default(x), Obj::Map(_, d)) => *d = Some(self.eval(x)?),
                _ => return Err("invalid item in a container literal".into()),
            }
        }
        if let (CKind::Queue(Some(n)), Obj::Seq(q)) = (&ct.kind, &mut o) {
            q.truncate(*n as usize + 1);
        }
        Ok(o)
    }

    /// a new heap object holding the value of a container expression
    fn alloc_from(&mut self, x: &Expr) -> R<u64> {
        let o = self.eval_cont(x)?;
        Ok(self.env.heap().alloc(o))
    }

    /// read an element of a container
    pub fn eval_cidx(&mut self, e: &Expr, b: &Expr, i: &Expr) -> R<V> {
        let bct = ctx(b)?;
        let r = self.cref(b)?;
        let kv = self.eval(i)?;
        let k = self.ckey(&bct, &kv, i);
        let x = match k {
            Some(k) => self.with_obj(&r, |o| o.and_then(|o| elem_at(o, &k))),
            None => None,
        };
        if let CRef::O(o) = r {
            self.env.heap().release(o, &bct);
        }
        Ok(match x {
            Some(x) => x,
            None if e.ct.is_some() => V::zero(64),
            None => bct.einit.clone(),
        })
    }

    // ------------------------------------------------------------ subroutine arguments

    pub fn eval_arg(&mut self, e: &Expr) -> R<AV> {
        Ok(match &e.ct {
            Some(ct) => {
                let o = self.eval_cont(e)?;
                // the handles held by a container value are roots until the
                // statement completes (a later argument may call a function)
                if ct.econt.is_some() || ct.ecls.is_some() || ct.kcls.is_some() {
                    let et = ct.econt.clone();
                    let mut hs: Vec<u64> = crate::heap::handles(&o);
                    if ct.kcls.is_some() {
                        if let crate::heap::Obj::Map(m, _) = &o {
                            hs.extend(m.keys().filter_map(|k| if let crate::heap::Key::Int(k) = k { Some(*k as u64) } else { None }));
                        }
                    }
                    let gc = &mut self.env.heap().gc;
                    for h in hs {
                        gc.temps.push((h, if ct.kcls.is_some() { None } else { et.clone() }));
                    }
                }
                AV::O(o)
            }
            None => AV::V(self.eval(e)?),
        })
    }

    pub fn put_arg(&mut self, v: VarId, a: AV) -> R<()> {
        match a {
            AV::O(Obj::Seq(q)) if self.env.var(v).is_array() => {
                // a fixed-size array formal: copy the elements in
                let (n, init) = (self.env.var(v).elems(), self.env.var(v).init.clone());
                let var = self.env.var(v).clone();
                let mut it = q.into_iter();
                for k in 0..n {
                    let x = it.next().unwrap_or_else(|| init.clone());
                    let off = crate::eval::decl_off(&var, k);
                    if let Some(ct) = &var.ct {
                        // an array of containers: the formal owns the copies
                        let old = self.env.get(v, off).lo();
                        if old != 0 && old != x.lo() {
                            self.env.heap().free(old, ct);
                        }
                    } else {
                        // (an array of structs holding containers, see sdyn.rs)
                        self.env.heap().disown_bits(&x, var.w);
                    }
                    self.env.put(v, off, x);
                }
            }
            AV::V(x) => self.env.put(v, 0, x),
            AV::O(o) => {
                let ct = self.env.var(v).ct.clone().ok_or("container passed to a non-container argument")?;
                self.slot_store(&Slot::Var(v, 0), o, &ct);
            }
        }
        Ok(())
    }

    /// the value of an output formal (a copy for containers)
    pub fn read_formal(&mut self, v: VarId) -> AV {
        if self.env.var(v).is_array() {
            let var = self.env.var(v).clone();
            let mut q: std::collections::VecDeque<V> = (0..var.elems()).map(|k| self.env.get(v, crate::eval::decl_off(&var, k))).collect();
            if let Some(ct) = &var.ct {
                // an array of containers: copies
                for x in q.iter_mut() {
                    let o = self.env.heap().copy_of(x.lo(), ct);
                    *x = V::N(self.env.heap().alloc(o), 0);
                }
            } else {
                // (structs holding containers, see sdyn.rs)
                for x in q.iter() {
                    self.env.heap().disown_bits(x, var.w);
                }
            }
            return AV::O(Obj::Seq(q));
        }
        let x = self.env.get(v, 0);
        match self.env.var(v).ct.clone() {
            Some(ct) => AV::O(self.env.heap().copy_of(x.lo(), &ct)),
            None => {
                let w = self.env.var(v).w;
                self.env.heap().disown_bits(&x, w);
                AV::V(x)
            }
        }
    }

    pub fn assign_formal(&mut self, lv: &LV, fv: VarId, a: AV) -> R<()> {
        if let (AV::O(Obj::Seq(q)), LV::Elem(av, idx)) = (&a, lv) {
            if self.env.var(fv).is_array() {
                // a sub-array or slice passed by reference that the formal
                // could not alias: copied back from its first element on, in
                // storage order (see elab_ref.rs)
                let mut iv = Vec::with_capacity(idx.len());
                for i in idx {
                    iv.push(self.eval(i)?);
                }
                let (fvar, avar) = (self.env.var(fv).clone(), self.env.var(*av).clone());
                if let Some(off) = elem_offset(&avar, &iv, idx) {
                    for (k, x) in q.iter().enumerate() {
                        let o = off + crate::eval::decl_off(&fvar, k);
                        if o < avar.elems() {
                            self.env.put(*av, o, x.clone());
                        }
                    }
                }
                return Ok(());
            }
        }
        if let (AV::O(Obj::Seq(q)), LV::Var(av)) = (&a, lv) {
            if self.env.var(fv).is_array() {
                // a fixed-size array formal copied out to the actual array
                let (fw, fs) = (self.env.var(fv).w, self.env.var(fv).signed);
                let (aw, an) = (self.env.var(*av).w, self.env.var(*av).elems());
                let avar = self.env.var(*av).clone();
                for (k, x) in q.iter().enumerate().take(an) {
                    let x = if fw == aw { x.clone() } else { val::ext(x, fw, aw, fs) };
                    let off = crate::eval::decl_off(&avar, k);
                    if let Some(ct) = &avar.ct {
                        // an array of containers: the actual owns the copies
                        let old = self.env.get(*av, off).lo();
                        if old != 0 && old != x.lo() {
                            self.env.heap().free(old, ct);
                        }
                    }
                    self.env.put(*av, off, x);
                }
                return Ok(());
            }
        }
        match a {
            AV::V(x) => {
                let (w, signed, kind) = {
                    let f = self.env.var(fv);
                    (f.w, f.signed, f.kind)
                };
                // the copy-out is an assignment (IEEE 1800-2017 13.5): a
                // signed formal is sign-extended to a wider actual, and a
                // real value is converted to or from an integral actual
                let mut ts = Vec::with_capacity(2);
                self.resolve(lv, &mut ts)?;
                let tw: u32 = ts.iter().map(|t| t.n).sum();
                let treal = ts.len() == 1
                    && match &ts[0].cel {
                        Some((_, _, ct)) => ct.ereal,
                        None => self.env.var(ts[0].var).kind == VKind::Real,
                    };
                let freal = kind == VKind::Real;
                let (x, w) = if freal && !treal {
                    (val::from_f64(tw, f64::from_bits(x.lo())), tw)
                } else if !freal && treal && kind == VKind::Logic {
                    (V::from_u64(64, val::to_f64(w, signed, &x).to_bits()), 64)
                } else if signed && kind == VKind::Logic && tw > w {
                    (val::ext(&x, w, tw, true), tw)
                } else {
                    (x, w)
                };
                for (t, x) in Self::split(ts, x, w) {
                    self.store(&t, x);
                }
                Ok(())
            }
            AV::O(o) => {
                let mut ct = self.env.var(fv).ct.clone().unwrap();
                // a bounded queue as the actual keeps its own bound (IEEE
                // 1800-2017 7.10.5): the copy-out uses its type
                if let LV::Var(v) | LV::Elem(v, _) = lv {
                    if let Some(act) = self.env.var(*v).ct.clone() {
                        if matches!(act.kind, CKind::Queue(Some(_))) && matches!(ct.kind, CKind::Queue(_)) {
                            ct = act;
                        }
                    }
                }
                self.store_cont(lv, o, &ct)
            }
        }
    }

    /// free the containers held by a variable and empty it
    pub fn clear_handles(&mut self, v: VarId) {
        if let Some(ct) = self.env.var(v).ct.clone() {
            for o in 0..self.env.var(v).elems() {
                let h = self.env.get(v, o).lo();
                if h != 0 {
                    self.env.heap().free(h, &ct);
                    self.env.put(v, o, V::zero(64));
                }
            }
        }
    }

    // ------------------------------------------------------------ methods

    /// evaluate a container method; returns a value or a container
    pub fn ccall(&mut self, e: &Expr, c: &CCall) -> R<AV> {
        let bct = ctx(&c.base)?;
        let fixed = match &c.base.k {
            EK::CLit(items) => match items.as_slice() {
                [CItem::Arr(v)] => Some(*v),
                _ => None,
            },
            _ => None,
        };
        match c.m {
            CM::Size => {
                let r = self.cref(&c.base)?;
                let n = self.with_obj(&r, |o| o.map(|o| o.len()).unwrap_or(0));
                Ok(AV::V(V::from_u64(e.w, n as u64)))
            }
            CM::Exists => {
                let r = self.cref(&c.base)?;
                let kv = self.eval(&c.args[0])?;
                let k = self.ckey(&bct, &kv, &c.args[0]);
                let found = match k {
                    Some(k) => self.with_obj(&r, |o| match o {
                        Some(Obj::Map(m, _)) => m.contains_key(&k),
                        Some(Obj::Seq(q)) => matches!(k, Key::Int(i) if (i as usize) < q.len()),
                        _ => false,
                    }),
                    None => false,
                };
                Ok(AV::V(V::from_u64(e.w, found as u64)))
            }
            CM::First | CM::Last | CM::Next | CM::Prev => {
                let r = self.cref(&c.base)?;
                let cur = match c.m {
                    CM::Next | CM::Prev => {
                        let kv = self.eval(&c.args[0])?;
                        self.ckey(&bct, &kv, &c.args[0])
                    }
                    _ => None,
                };
                let m = c.m;
                let found: Option<Key> = self.with_obj(&r, |o| match o {
                    Some(Obj::Map(mp, _)) => match m {
                        CM::First => mp.keys().next().cloned(),
                        CM::Last => mp.keys().next_back().cloned(),
                        CM::Next => cur.and_then(|k| mp.range((std::ops::Bound::Excluded(k), std::ops::Bound::Unbounded)).next().map(|x| x.0.clone())),
                        _ => cur.and_then(|k| mp.range(..k).next_back().map(|x| x.0.clone())),
                    },
                    _ => None,
                });
                match found {
                    Some(k) => {
                        let mut ret = V::from_u64(e.w, 1);
                        if let Some(lv) = &c.out {
                            let (kv, kw) = self.ckey_val(&bct, &k);
                            match (&k, &bct.kind) {
                                (Key::Int(_), CKind::Assoc(AKey::Int { s, .. })) => {
                                    // IEEE 1800-2017 7.9.8: a wider index variable gets
                                    // the key extended (as an assignment), a narrower
                                    // one its low bits, and the method returns -1
                                    let mut ts = Vec::with_capacity(1);
                                    self.resolve(lv, &mut ts)?;
                                    let tw: u32 = ts.iter().map(|t| t.n).sum();
                                    let (x, w) = if tw > kw { (val::ext(&kv, kw, tw, *s), tw) } else { (kv, kw) };
                                    if tw < kw {
                                        ret = V::from_i64(e.w, -1);
                                    }
                                    for (t, x) in Self::split(ts, x, w) {
                                        self.store(&t, x);
                                    }
                                }
                                _ => self.assign_val(lv, kv, kw)?,
                            }
                        }
                        Ok(AV::V(ret))
                    }
                    None => Ok(AV::V(V::zero(e.w))),
                }
            }
            CM::Delete | CM::Insert | CM::PopFront | CM::PopBack | CM::PushFront | CM::PushBack | CM::Reverse | CM::Sort | CM::Rsort | CM::Shuffle => {
                if let Some(v) = fixed {
                    return self.fixed_method(e, c, v, &bct);
                }
                self.mutate(e, c, &bct, None)
            }
            _ => self.query(e, c, &bct),
        }
    }

    /// methods that modify the container in place
    fn mutate(&mut self, e: &Expr, c: &CCall, bct: &Rc<CTy>, place: Option<Slot>) -> R<AV> {
        // arguments first: they may read the container itself
        let mut args = Vec::with_capacity(c.args.len());
        for a in &c.args {
            args.push(self.eval_arg(a)?);
        }
        let s = match place {
            Some(p) => p,
            None => match self.slot(&c.base)? {
                Some(s) => s,
                None => return Ok(AV::V(bct.einit.clone())),
            },
        };
        // the key of delete(k) / the index of insert(i, x)
        let key = match (c.m, c.args.first(), args.first()) {
            (CM::Delete | CM::Insert, Some(ie), Some(AV::V(kv))) => self.ckey(bct, kv, ie),
            _ => None,
        };
        let h = self.slot_ensure(&s, bct);
        let mut sort_keys: Option<Vec<V>> = None;
        if matches!(c.m, CM::Sort | CM::Rsort) {
            if let Some((iv, xv, we)) = &c.with {
                let r = CRef::H(h);
                let items = self.elems(&r);
                let mut keys = Vec::with_capacity(items.len());
                for (k, x) in items {
                    keys.push(self.with_item(*iv, *xv, bct, &k, x, we)?);
                }
                sort_keys = Some(keys);
            }
        }
        let rnd: Vec<u32> = if c.m == CM::Shuffle {
            let n = self.env.heap().get(h).map(|o| o.len()).unwrap_or(0);
            (0..n).map(|_| self.env.random()).collect()
        } else {
            Vec::new()
        };
        let bound = match bct.kind {
            CKind::Queue(Some(n)) => Some(n as usize + 1),
            _ => None,
        };
        let mut result = V::zero(e.w.max(1));
        let mut freed: Vec<V> = Vec::new();
        let arg_v = |a: Option<&AV>, heap: &mut crate::heap::Heap| -> V {
            match a {
                Some(AV::V(x)) => x.clone(),
                Some(AV::O(o)) => V::N(heap.alloc(o.clone()), 0),
                None => V::zero(1),
            }
        };
        let mut new_items: Vec<V> = Vec::new();
        for a in args.iter().skip(if c.m == CM::Insert { 1 } else { 0 }) {
            let x = arg_v(Some(a), self.env.heap());
            new_items.push(x);
        }
        let (ew, es, st, real) = (bct.ew, bct.es, bct.est, bct.ereal);
        if let Some(o) = self.env.heap().get_mut(h) {
            match (o, c.m) {
                (Obj::Seq(q), CM::Delete) => match (&c.args.is_empty(), &key) {
                    (true, _) => freed.extend(q.drain(..)),
                    (false, Some(Key::Int(i))) => {
                        if (*i as usize) < q.len() {
                            freed.extend(q.remove(*i as usize));
                        }
                    }
                    _ => {}
                },
                (Obj::Map(m, _), CM::Delete) => match (&c.args.is_empty(), &key) {
                    (true, _) => freed.extend(std::mem::take(m).into_values()),
                    (false, Some(k)) => freed.extend(m.remove(k)),
                    _ => {}
                },
                (Obj::Seq(q), CM::Insert) => {
                    if let (Some(Key::Int(i)), Some(x)) = (&key, new_items.pop()) {
                        if (*i as usize) <= q.len() {
                            q.insert(*i as usize, x);
                            // a bounded queue keeps its first `bound` elements
                            if let Some(b) = bound {
                                while q.len() > b {
                                    freed.extend(q.pop_back());
                                }
                            }
                        } else {
                            freed.push(x);
                        }
                    }
                }
                (Obj::Seq(q), CM::PushBack) => {
                    for x in new_items.drain(..) {
                        if bound.map_or(true, |b| q.len() < b) {
                            q.push_back(x);
                        } else {
                            freed.push(x);
                        }
                    }
                }
                (Obj::Seq(q), CM::PushFront) => {
                    for x in new_items.drain(..) {
                        q.push_front(x);
                        if let Some(b) = bound {
                            if q.len() > b {
                                freed.extend(q.pop_back());
                            }
                        }
                    }
                }
                (Obj::Seq(q), CM::PopFront) => result = q.pop_front().unwrap_or_else(|| bct.einit.clone()),
                (Obj::Seq(q), CM::PopBack) => result = q.pop_back().unwrap_or_else(|| bct.einit.clone()),
                (Obj::Seq(q), CM::Reverse) => q.make_contiguous().reverse(),
                (Obj::Seq(q), CM::Sort | CM::Rsort) => {
                    let mut idx: Vec<usize> = (0..q.len()).collect();
                    let desc = c.m == CM::Rsort;
                    match &sort_keys {
                        Some(keys) => {
                            let (w, s, kst, kreal) = c.with.as_ref().map(|(_, _, we)| (we.w, we.s, we.st, we.real)).unwrap();
                            idx.sort_by(|a, b| {
                                let o = cmp_vals(&keys[*a], &keys[*b], w, s, kst, kreal);
                                if desc {
                                    o.reverse()
                                } else {
                                    o
                                }
                            });
                        }
                        None => {
                            idx.sort_by(|a, b| {
                                let o = cmp_vals(&q[*a], &q[*b], ew, es, st, real);
                                if desc {
                                    o.reverse()
                                } else {
                                    o
                                }
                            });
                        }
                    }
                    let old: Vec<V> = q.drain(..).collect();
                    q.extend(idx.into_iter().map(|i| old[i].clone()));
                }
                (Obj::Seq(q), CM::Shuffle) => {
                    let n = q.len();
                    for i in (1..n).rev() {
                        let j = rnd[i] as usize % (i + 1);
                        q.swap(i, j);
                    }
                }
                _ => return Err("method not supported on this container".into()),
            }
        }
        if let Some(et) = &bct.econt {
            for x in freed {
                // popped containers are returned by value; deleted ones are freed
                if x.lo() != 0 {
                    self.env.heap().free(x.lo(), et);
                }
            }
        }
        let v = self.root_of(&s);
        self.env.touch(v);
        if e.ct.is_some() {
            // pop of a nested container: the popped object becomes the value
            let o = self.env.heap().take(result.lo()).unwrap_or_else(|| Obj::empty(e.ct.as_ref().unwrap()));
            return Ok(AV::O(o));
        }
        Ok(AV::V(result))
    }

    /// ordering methods on a fixed-size unpacked array: work on a copy, write it back
    fn fixed_method(&mut self, e: &Expr, c: &CCall, v: VarId, bct: &Rc<CTy>) -> R<AV> {
        let o = self.eval_cont(&c.base)?;
        let tmp = self.env.heap().alloc(o);
        // a temporary storage expression for the copy: evaluate the method on its handle
        let n = self.env.var(v).elems();
        let r = self.mutate(e, c, bct, Some(Slot::Tmp(tmp)));
        if let Some(Obj::Seq(q)) = self.env.heap().take(tmp) {
            let var = self.env.var(v).clone();
            for (k, x) in q.into_iter().take(n).enumerate() {
                let y = if var.w == bct.ew { x } else { val::ext(&x, bct.ew, var.w, bct.es) };
                let off = crate::eval::decl_off(&var, k);
                if let Some(ct) = &var.ct {
                    // an array of containers: the copies replace the elements
                    let old = self.env.get(v, off).lo();
                    if old != 0 && old != y.lo() {
                        self.env.heap().free(old, ct);
                    }
                }
                self.env.put(v, off, y);
            }
        }
        r
    }

    /// evaluate a `with` expression for one element
    fn with_item(&mut self, iv: VarId, xv: VarId, bct: &CTy, k: &Key, x: V, we: &Expr) -> R<V> {
        if let Some(et) = &bct.econt {
            // a container element: the iterator refers to it while the with
            // expression is evaluated, and owns nothing
            let old = self.env.get(iv, 0).lo();
            if old != 0 && old != x.lo() {
                self.env.heap().free(old, et);
            }
            self.env.put(iv, 0, x);
            let (kv, _) = self.ckey_val(bct, k);
            let xw = self.env.var(xv).w;
            let kv = val::ext(&kv, kv_width(bct), xw, false);
            self.env.put(xv, 0, kv);
            let r = self.eval(we);
            self.env.put(iv, 0, V::zero(64));
            return r;
        }
        self.env.put(iv, 0, x);
        let (kv, _) = self.ckey_val(bct, k);
        let xw = self.env.var(xv).w;
        let kv = val::ext(&kv, kv_width(bct), xw, false);
        self.env.put(xv, 0, kv);
        self.eval(we)
    }

    /// locator, reduction and other non-modifying methods
    fn query(&mut self, e: &Expr, c: &CCall, bct: &Rc<CTy>) -> R<AV> {
        let r = self.cref(&c.base)?;
        let mut items = self.elems(&r);
        // a fixed-size array: positions are indices from the left bound
        if let EK::CLit(ci) = &c.base.k {
            if let [CItem::Arr(v)] = ci.as_slice() {
                if let [(l, r)] = self.env.var(*v).udims.as_slice() {
                    let (l, step) = (*l as i128, if l <= r { 1i128 } else { -1 });
                    if (l, step) != (0, 1) {
                        for (k, _) in items.iter_mut() {
                            if let Key::Int(i) = k {
                                *i = l + step * *i;
                            }
                        }
                    }
                }
            }
        }
        // a temporary operand (a fixed-size array copied to a container)
        // holding containers is released once the result is copied
        let mut tmp = None;
        if let CRef::O(o) = r {
            if bct.econt.is_some() {
                tmp = Some(o);
            } else if !matches!(c.m, CM::Find | CM::FindFirst | CM::FindLast | CM::Min | CM::Max | CM::Unique) {
                self.env.heap().release(o, bct);
            }
        }
        // the with-expression value of every element
        let mut wv: Vec<V> = Vec::new();
        if let Some((iv, xv, we)) = &c.with {
            for (k, x) in &items {
                wv.push(self.with_item(*iv, *xv, bct, k, x.clone(), we)?);
            }
        }
        let has_with = c.with.is_some();
        let pick = |i: usize| -> bool { wv.get(i).map(|x| x.is_true()).unwrap_or(false) };
        // keys holding containers are decoded beforehand (see sdyn.rs)
        let dk: Vec<(Key, V)> = if bct.kdeep { items.iter().map(|(k, _)| (k.clone(), self.ckey_val(bct, k).0)).collect() } else { Vec::new() };
        let key_v = |k: &Key| dk.iter().find(|x| x.0 == *k).map(|x| x.1.clone()).unwrap_or_else(|| key_val(bct, k).0);
        let rct = e.ct.clone();
        let seq = |v: Vec<V>| AV::O(Obj::Seq(v.into_iter().collect()));
        let (ew, es, st, real) = (bct.ew, bct.es, bct.est, bct.ereal);
        let res = match c.m {
            CM::Find => seq(items.iter().enumerate().filter(|(i, _)| pick(*i)).map(|(_, (_, x))| x.clone()).collect()),
            CM::FindIndex => seq(items.iter().enumerate().filter(|(i, _)| pick(*i)).map(|(_, (k, _))| key_v(k)).collect()),
            CM::FindFirst => seq(items.iter().enumerate().find(|(i, _)| pick(*i)).map(|(_, (_, x))| x.clone()).into_iter().collect()),
            CM::FindFirstIndex => seq(items.iter().enumerate().find(|(i, _)| pick(*i)).map(|(_, (k, _))| key_v(k)).into_iter().collect()),
            CM::FindLast => seq(items.iter().enumerate().rev().find(|(i, _)| pick(*i)).map(|(_, (_, x))| x.clone()).into_iter().collect()),
            CM::FindLastIndex => seq(items.iter().enumerate().rev().find(|(i, _)| pick(*i)).map(|(_, (k, _))| key_v(k)).into_iter().collect()),
            CM::Min | CM::Max => {
                let (w, s, kst, kreal) = match &c.with {
                    Some((_, _, we)) => (we.w, we.s, we.st, we.real),
                    None => (ew, es, st, real),
                };
                let val_of = |i: usize| if has_with { &wv[i] } else { &items[i].1 };
                let mut best: Option<usize> = None;
                for i in 0..items.len() {
                    best = match best {
                        None => Some(i),
                        Some(b) => {
                            let o = cmp_vals(val_of(i), val_of(b), w, s, kst, kreal);
                            if (c.m == CM::Min && o == Ordering::Less) || (c.m == CM::Max && o == Ordering::Greater) {
                                Some(i)
                            } else {
                                Some(b)
                            }
                        }
                    };
                }
                seq(best.map(|b| items[b].1.clone()).into_iter().collect())
            }
            CM::Unique | CM::UniqueIndex => {
                let (w, s, kst, kreal) = match &c.with {
                    Some((_, _, we)) => (we.w, we.s, we.st, we.real),
                    None => (ew, es, st, real),
                };
                let val_of = |i: usize| if has_with { &wv[i] } else { &items[i].1 };
                let mut seen: Vec<usize> = Vec::new();
                for i in 0..items.len() {
                    // integral keys group by identity (`===`): x and z are distinct values
                    let same = |a: &V, b: &V| if kreal || kst { cmp_vals(a, b, w, s, kst, kreal) == Ordering::Equal } else { val::ceq(w, a, b) };
                    if !seen.iter().any(|j| same(val_of(i), val_of(*j))) {
                        seen.push(i);
                    }
                }
                if c.m == CM::Unique {
                    seq(seen.into_iter().map(|i| items[i].1.clone()).collect())
                } else {
                    seq(seen.into_iter().map(|i| key_v(&items[i].0)).collect())
                }
            }
            CM::Map if bct.is_assoc() => AV::O(Obj::Map(items.iter().map(|(k, _)| k.clone()).zip(wv).collect(), None)),
            CM::Map => seq(wv),
            CM::Sum | CM::Product | CM::And | CM::Or | CM::Xor => {
                let w = e.w;
                let vals: Vec<V> = if has_with {
                    let (ww, ws) = c.with.as_ref().map(|(_, _, we)| (we.w, we.s)).unwrap();
                    wv.iter().map(|x| val::ext(x, ww, w, ws)).collect()
                } else {
                    items.iter().map(|(_, x)| val::ext(x, ew, w, es)).collect()
                };
                if e.real {
                    let f = vals.iter().map(|x| f64::from_bits(x.lo()));
                    let r = if c.m == CM::Product { f.product::<f64>() } else { f.sum::<f64>() };
                    return Ok(AV::V(V::N(r.to_bits(), 0)));
                }
                let mut acc = match c.m {
                    CM::Product => V::from_u64(w, 1),
                    CM::And => V::ones(w),
                    _ => V::zero(w),
                };
                for x in &vals {
                    acc = match c.m {
                        CM::Sum => val::add(w, &acc, x),
                        CM::Product => val::mul(w, &acc, x),
                        CM::And => val::and(w, &acc, x),
                        CM::Or => val::or(w, &acc, x),
                        _ => val::xor(w, &acc, x),
                    };
                }
                AV::V(acc)
            }
            _ => {
                let _ = rct;
                return Err("unsupported container method".into());
            }
        };
        if let Some(et) = &bct.econt {
            // elements that are containers: the result holds copies
            let res = match res {
                AV::O(Obj::Seq(q)) if matches!(c.m, CM::Find | CM::FindFirst | CM::FindLast | CM::Min | CM::Max | CM::Unique) => {
                    let h = self.env.heap();
                    AV::O(Obj::Seq(q.into_iter().map(|x| {
                        let o = h.copy_of(x.lo(), et);
                        V::N(h.alloc(o), 0)
                    }).collect()))
                }
                r => r,
            };
            if let Some(o) = tmp {
                self.env.heap().release(o, bct);
            }
            return Ok(res);
        }
        Ok(res)
    }

    // ------------------------------------------------------------ display

    /// `%p`-style text of a container expression
    pub fn fmt_cont(&mut self, e: &Expr) -> R<String> {
        let ct = ctx(e)?;
        let r = self.cref(e)?;
        let s = self.fmt_obj(&r, &ct);
        if let CRef::O(o) = r {
            self.env.heap().release(o, &ct);
        }
        Ok(s)
    }

    pub fn fmt_obj(&mut self, r: &CRef, ct: &CTy) -> String {
        let items = self.elems(r);
        let is_map = matches!(self.with_obj(r, |o| o.map(|o| matches!(o, Obj::Map(..)))), Some(true)) || ct.is_assoc();
        let mut parts = Vec::with_capacity(items.len());
        for (k, x) in items {
            let v = match &ct.econt {
                Some(et) => self.fmt_obj(&CRef::H(x.lo()), et),
                None if ct.ecls.is_some() => self.fmt_class(x.lo(), 1),
                None if ct.epf.is_some() => self.fmt_desc(ct.epf.as_deref().unwrap(), &x, ct.ew),
                None => fmt_p(&x, ct.ew, ct.es, ct.est, ct.ereal),
            };
            if is_map {
                let ks = self.fmt_key(ct, &k);
                parts.push(format!("{}:{}", ks, v));
            } else {
                parts.push(v);
            }
        }
        format!("'{{{}}}", parts.join(", "))
    }
}

impl<'a, E: Env> Ev<'a, E> {
    /// `%p` text of an unpacked array variable or of a slice of it:
    /// `args` = (variable, element layout, leading indices...)
    pub fn fmt_uarr(&mut self, args: &[Expr]) -> R<String> {
        let vid = self.eval(&args[0])?.lo() as VarId;
        let layout = val::to_str(args[1].w, &self.eval(&args[1])?);
        let var = self.env.var(vid).clone();
        let n = var.udims.len();
        let sizes: Vec<usize> = var.udims.iter().map(|(l, r)| ((l - r).unsigned_abs() + 1) as usize).collect();
        // position of the leading indices in declaration order
        let mut base = 0usize;
        for (k, ie) in args[2..].iter().enumerate() {
            let iv = self.eval(ie)?;
            let (l, r) = var.udims[k];
            let pos = match crate::eval::to_i64(&iv, ie.w, ie.s) {
                Some(i) if (l <= r && i >= l && i <= r) || (l > r && i <= l && i >= r) => (if l <= r { i - l } else { l - i }) as usize,
                _ => return Ok(crate::cont::fmt_p(&V::zero(var.w), var.w, var.signed, false, false)),
            };
            base = base * sizes[k] + pos;
        }
        let depth = args.len() - 2;
        for k in depth..n {
            base *= sizes[k];
        }
        Ok(self.fmt_uarr_dims(&var, vid, &layout, &sizes[depth..], base))
    }

    fn fmt_uarr_dims(&mut self, var: &Var, vid: VarId, layout: &str, dims: &[usize], base: usize) -> String {
        match dims.split_first() {
            None => {
                let x = self.env.get(vid, crate::eval::decl_off(var, base));
                match (&var.ct, layout) {
                    (Some(ct), "C") => self.fmt_obj(&CRef::H(x.lo()), &ct.clone()),
                    _ => self.fmt_desc(layout, &x, var.w),
                }
            }
            Some((&n, rest)) => {
                let stride: usize = rest.iter().product();
                let parts: Vec<String> = (0..n).map(|k| self.fmt_uarr_dims(var, vid, layout, rest, base + k * stride)).collect();
                format!("'{{{}}}", parts.join(", "))
            }
        }
    }

    /// `%p` text of a value `x` (of width `w`) laid out as described by
    /// `desc` (see `elab::pfmt_desc`)
    pub fn fmt_desc(&mut self, desc: &str, x: &V, w: u32) -> String {
        let mut p = desc.as_bytes();
        self.fmt_desc_at(&mut p, x, w, 0)
    }

    fn fmt_desc_at(&mut self, p: &mut &[u8], x: &V, w: u32, lo: u32) -> String {
        fn num(p: &mut &[u8]) -> u32 {
            let n = p.iter().take_while(|c| c.is_ascii_digit()).count();
            let v = std::str::from_utf8(&p[..n]).unwrap_or("0").parse().unwrap_or(0);
            *p = &p[n..];
            v
        }
        fn eat(p: &mut &[u8]) {
            *p = &p[1.min(p.len())..];
        }
        let tag = p.first().copied().unwrap_or(b'L');
        eat(p);
        match tag {
            b'S' => {
                let _sw = num(p);
                eat(p); // (
                let mut parts = Vec::new();
                loop {
                    let n = p.iter().take_while(|c| **c != b':').count();
                    let name = String::from_utf8_lossy(&p[..n]).into_owned();
                    *p = &p[n..];
                    eat(p);
                    let off = num(p);
                    eat(p);
                    let v = self.fmt_desc_at(p, x, w, lo + off);
                    parts.push(format!("{}:{}", name, v));
                    let c = p.first().copied();
                    eat(p);
                    if c != Some(b';') {
                        break;
                    }
                }
                format!("'{{{}}}", parts.join(", "))
            }
            b'T' => {
                // a tagged union: `tagged member value` of the current member
                let tw = num(p);
                eat(p); // ,
                let tagw = num(p);
                eat(p); // (
                let tag = if tagw == 0 { Some(0) } else { Some(val::get_bits(x, w, (lo + tw - tagw) as i64, tagw)).filter(|t| !t.has_xz()).map(|t| t.lo()) };
                let mut cur = None;
                let mut k = 0u64;
                loop {
                    let n = p.iter().take_while(|c| **c != b':').count();
                    let name = String::from_utf8_lossy(&p[..n]).into_owned();
                    *p = &p[n..];
                    eat(p);
                    let v = if p.first() == Some(&b'V') {
                        eat(p);
                        None
                    } else {
                        Some(self.fmt_desc_at(p, x, w, lo))
                    };
                    if tag == Some(k) {
                        cur = Some(match v {
                            Some(v) => format!("tagged {} {}", name, v),
                            None => format!("tagged {}", name),
                        });
                    }
                    k += 1;
                    let c = p.first().copied();
                    eat(p);
                    if c != Some(b';') {
                        break;
                    }
                }
                cur.unwrap_or_else(|| fmt_p(&val::get_bits(x, w, lo as i64, tw), tw, false, false, false))
            }
            b'C' => {
                // a container member (see sdyn.rs)
                let k = num(p) as usize;
                self.fmt_member(k, x, w, lo)
            }
            b'A' => {
                let n = num(p);
                eat(p); // ,
                let ew = num(p);
                eat(p); // (
                let start = *p;
                let mut parts = Vec::new();
                for k in (0..n).rev() {
                    *p = start;
                    parts.push(self.fmt_desc_at(p, x, w, lo + k * ew));
                }
                if n == 0 {
                    // skip the element description
                    let mut depth = 1;
                    while depth > 0 && !p.is_empty() {
                        match p[0] {
                            b'(' => depth += 1,
                            b')' => depth -= 1,
                            _ => {}
                        }
                        eat(p);
                    }
                    return "'{}".into();
                }
                eat(p); // )
                format!("'{{{}}}", parts.join(", "))
            }
            _ => {
                let lw = num(p);
                eat(p); // ,
                let n = p.iter().take_while(|c| c.is_ascii_lowercase()).count();
                let f = String::from_utf8_lossy(&p[..n]).into_owned();
                *p = &p[n..];
                let v = val::get_bits(x, w, lo as i64, lw);
                if f.contains('c') {
                    self.fmt_class(v.lo(), 1)
                } else {
                    fmt_p(&v, lw, f.contains('s'), f.contains('t'), f.contains('r'))
                }
            }
        }
    }
}

/// `%p` text of a plain value
pub fn fmt_p(x: &V, w: u32, s: bool, st: bool, real: bool) -> String {
    if real {
        return crate::fmt::format_real('g', None, None, f64::from_bits(x.lo()));
    }
    if st {
        return format!("\"{}\"", val::to_str(w, x));
    }
    crate::fmt::fmt_dec(x, w.max(1), s)
}

fn kv_width(ct: &CTy) -> u32 {
    match &ct.kind {
        CKind::Assoc(AKey::Int { w, .. }) => *w,
        CKind::Assoc(AKey::Wild) => 64,
        CKind::Assoc(AKey::Str) => STR_W,
        _ => 32,
    }
}

pub fn slot_root(s: &Slot) -> Option<VarId> {
    match s {
        Slot::Var(v, _) | Slot::El(v, _, _) => Some(*v),
        Slot::Bits(t) if t.cel.is_none() => Some(t.var),
        Slot::Tmp(_) | Slot::Prop(..) | Slot::Bits(_) => None,
    }
}

/// the target designated by a storage expression (the base of a container
/// member of a struct)
pub fn expr_lv(e: &Expr) -> Option<LV> {
    Some(match &e.k {
        EK::Var(v) => LV::Var(*v),
        EK::Elem(v, idx) => LV::Elem(*v, idx.clone()),
        EK::Slice { base, idx, mul, c } => LV::Slice { base: Box::new(expr_lv(base)?), idx: idx.as_deref().cloned(), mul: *mul, c: *c, w: e.w, bw: base.w },
        EK::CIdx(b, i) => LV::CElem(b.clone(), i.clone()),
        EK::Prop(b, i) => LV::Prop(b.clone(), *i),
        _ => return None,
    })
}

fn push_val_bits(v: &V, w: u32, out: &mut Vec<(bool, bool)>) {
    for i in (0..w).rev() {
        out.push(v.bit(i));
    }
}

fn push_str_bits(s: &str, out: &mut Vec<(bool, bool)>) {
    for c in s.bytes() {
        for i in (0..8).rev() {
            out.push(((c >> i) & 1 != 0, false));
        }
    }
}

fn push_obj_bits(o: &Obj, ct: &CTy, out: &mut Vec<(bool, bool)>) {
    let vals: Vec<&V> = match o {
        Obj::Seq(q) => q.iter().collect(),
        Obj::Map(m, _) => m.values().collect(),
        _ => Vec::new(),
    };
    for v in vals {
        if ct.est {
            push_str_bits(&val::to_str(STR_W, v), out);
        } else {
            push_val_bits(v, ct.ew, out);
        }
    }
}

/// a value of width w from stream bits (most significant first), padded
/// with zeros on the right
pub fn bits_value(bits: &[(bool, bool)], w: u32) -> V {
    let n = val::nwords(w).max(1);
    let mut a = vec![0u64; n];
    let mut b = vec![0u64; n];
    for (k, (x, z)) in bits.iter().take(w as usize).enumerate() {
        let i = w as usize - 1 - k;
        if *x {
            a[i / 64] |= 1 << (i % 64);
        }
        if *z {
            b[i / 64] |= 1 << (i % 64);
        }
    }
    V::from_words(w, &a, &b)
}
