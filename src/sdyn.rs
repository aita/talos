//! Dynamic arrays, queues and associative arrays held by members of
//! unpacked structs (IEEE 1800-2017 7.2).
//!
//! Structs are stored as flat bit vectors, so that purely integral structs
//! cost nothing extra. A container member is a 64-bit heap handle inside
//! those bits (0 = empty). Copying a struct value copies the bits, so the
//! copies share the handle. These containers are owned by no place; the
//! heap records their types (`Heap::managed`) and the collector frees them
//! once no struct value refers to them (gc.rs).
//!
//! Value semantics: a write through a member (`s.q.push_back(x)`,
//! `s.q[i] = x`, `s.q = q2`, also through arrays, container elements and
//! class properties, `Slot::Bits` in cont.rs) changes the container in
//! place when the heap marks it as *owned* (`Heap::own`): held by that one
//! place only. Otherwise the member first gets a copy of its own, which is
//! then owned. A container stops being owned whenever its handle may have
//! been copied: every value the evaluator reads out of a place
//! (`Ev::eval`, which disowns the handles found among the bits of a value
//! of 64 bits or more, at any bit offset), the return value and output
//! arguments of subroutines, fixed-size array arguments, copies of
//! containers of such structs (`Heap::deep`, values stored by
//! `slot_store`), shallow copies of objects, the automatic variables
//! captured by forked threads and the local variables of assertions.
//! Reads that only look into a value (the base of a member select, a
//! container member being read, `==`) use `Ev::eval_nh` and leave the
//! containers owned. Compiled code never copies such structs: the JIT
//! leaves variables holding them to the interpreter (`Var::cm`). A plain
//! number that happens to equal a handle only costs a copy later.
//!
//! Equality and `%p` of such structs look into the containers: both walk the
//! struct's layout description (`elab::pfmt_str`), in which a container
//! member is `C<k>`, `k` naming its type in a registry filled during
//! elaboration.

use crate::eval::{Env, Ev, R};
use crate::heap::{Key, Obj};
use crate::ir::*;
use crate::value::{self as val, V};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

thread_local! {
    /// container types named by `C<k>` in layout descriptions
    static CTYS: RefCell<Vec<Rc<CTy>>> = const { RefCell::new(Vec::new()) };
    /// parsed layout descriptions
    static DESCS: RefCell<HashMap<String, Rc<D>>> = RefCell::new(HashMap::new());
}

/// the registry index of a container type (for a layout description)
pub fn reg(ct: &Rc<CTy>) -> usize {
    CTYS.with(|c| {
        let mut c = c.borrow_mut();
        if let Some(k) = c.iter().position(|x| Rc::ptr_eq(x, ct)) {
            return k;
        }
        c.push(ct.clone());
        c.len() - 1
    })
}

/// the container type of registry index k
pub fn cty(k: usize) -> Option<Rc<CTy>> {
    CTYS.with(|c| c.borrow().get(k).cloned())
}

/// a parsed layout description (see `elab::pfmt_str`)
#[derive(Debug)]
pub enum D {
    /// struct: members (offset, layout)
    S(Vec<(u32, D)>),
    /// tagged union of this width: compared as bits
    T(u32),
    /// fixed-size array: count, element width, element layout
    A(u32, u32, Box<D>),
    /// plain value: width, real
    L(u32, bool),
    /// string (a handle, see strs.rs): width
    Str(u32),
    /// container member
    C(Rc<CTy>),
}

fn num(p: &mut &[u8]) -> u32 {
    let n = p.iter().take_while(|c| c.is_ascii_digit()).count();
    let v = std::str::from_utf8(&p[..n]).unwrap_or("0").parse().unwrap_or(0);
    *p = &p[n..];
    v
}

fn eat(p: &mut &[u8]) {
    *p = &p[1.min(p.len())..];
}

/// skip to the end of a parenthesized group (after its `(`)
fn skip_group(p: &mut &[u8]) {
    let mut depth = 1;
    while depth > 0 && !p.is_empty() {
        match p[0] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ => {}
        }
        eat(p);
    }
}

fn parse(p: &mut &[u8]) -> D {
    let tag = p.first().copied().unwrap_or(b'L');
    eat(p);
    match tag {
        b'S' => {
            num(p);
            eat(p); // (
            let mut fields = Vec::new();
            loop {
                let n = p.iter().take_while(|c| **c != b':').count();
                *p = &p[n..];
                eat(p);
                let off = num(p);
                eat(p);
                fields.push((off, parse(p)));
                let c = p.first().copied();
                eat(p);
                if c != Some(b';') {
                    break;
                }
            }
            D::S(fields)
        }
        b'T' => {
            let w = num(p);
            eat(p);
            num(p);
            eat(p); // (
            skip_group(p);
            D::T(w)
        }
        b'A' => {
            let n = num(p);
            eat(p);
            let ew = num(p);
            eat(p); // (
            if n == 0 {
                skip_group(p);
                return D::A(0, ew, Box::new(D::L(ew, false)));
            }
            let e = parse(p);
            eat(p); // )
            D::A(n, ew, Box::new(e))
        }
        b'C' => {
            let k = num(p) as usize;
            match cty(k) {
                Some(ct) => D::C(ct),
                None => D::L(64, false),
            }
        }
        _ => {
            let w = num(p);
            eat(p);
            let n = p.iter().take_while(|c| c.is_ascii_lowercase()).count();
            let real = p[..n].contains(&b'r');
            let st = p[..n].contains(&b't');
            *p = &p[n..];
            if st {
                return D::Str(w);
            }
            D::L(w, real)
        }
    }
}

/// the parsed form of a layout description
pub fn desc(s: &str) -> Rc<D> {
    DESCS.with(|m| {
        if let Some(d) = m.borrow().get(s) {
            return d.clone();
        }
        let d = Rc::new(parse(&mut s.as_bytes()));
        m.borrow_mut().insert(s.to_string(), d.clone());
        d
    })
}

/// three-valued and
fn and3(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), Some(true)) => Some(true),
        _ => None,
    }
}

impl<'a, E: Env> Ev<'a, E> {
    /// `$__cbox(c)`: the handle of a new container, held by a struct
    /// member, with the value of container expression `c`
    pub fn cbox(&mut self, x: &Expr) -> R<V> {
        let ct = x.ct.clone().ok_or("not a container expression")?;
        let o = self.eval_cont(x)?;
        let heap = self.env.heap();
        let h = heap.alloc_managed(o, &ct);
        // rooted until the statement completes
        heap.gc.temps.push((h, None));
        Ok(V::N(h, 0))
    }

    /// equality of two values laid out as `d` at bit `lo` (`case`: ===);
    /// None = x
    pub fn desc_eq(&mut self, d: &D, a: &V, b: &V, w: u32, lo: u32, case: bool) -> Option<bool> {
        match d {
            D::S(fields) => {
                let mut r = Some(true);
                for (off, f) in fields {
                    r = and3(r, self.desc_eq(f, a, b, w, lo + off, case));
                    if r == Some(false) {
                        break;
                    }
                }
                r
            }
            D::A(n, ew, e) => {
                let mut r = Some(true);
                for k in 0..*n {
                    r = and3(r, self.desc_eq(e, a, b, w, lo + k * ew, case));
                    if r == Some(false) {
                        break;
                    }
                }
                r
            }
            D::T(lw) | D::L(lw, false) | D::Str(lw) => {
                let (x, y) = (val::get_bits(a, w, lo as i64, *lw), val::get_bits(b, w, lo as i64, *lw));
                if case {
                    Some(val::ceq(*lw, &x, &y))
                } else {
                    val::eq(*lw, &x, &y)
                }
            }
            D::L(_, true) => {
                let (x, y) = (val::get_bits(a, w, lo as i64, 64), val::get_bits(b, w, lo as i64, 64));
                Some(f64::from_bits(x.lo()) == f64::from_bits(y.lo()))
            }
            D::C(ct) => {
                let (x, y) = (val::get_bits(a, w, lo as i64, 64), val::get_bits(b, w, lo as i64, 64));
                Some(self.cont_eq_h(x.lo(), y.lo(), ct))
            }
        }
    }

    /// `$__deq(a, b, layout, case)`: equality of two structs holding containers
    pub fn deq(&mut self, args: &[Expr]) -> R<V> {
        // (the operands are only looked into)
        let a = self.eval_nh(&args[0])?;
        let b = self.eval_nh(&args[1])?;
        let ds = val::to_str(args[2].w, &self.eval(&args[2])?);
        let case = self.eval(&args[3])?.lo() != 0;
        let d = desc(&ds);
        Ok(match self.desc_eq(&d, &a, &b, args[0].w, 0, case) {
            Some(x) => V::bool1(x),
            None => V::x1(),
        })
    }

    /// the elements of the container behind a handle (none if empty)
    fn elems_h(&mut self, h: u64) -> (Vec<(Key, V)>, bool) {
        match self.env.heap().get(h) {
            Some(Obj::Seq(q)) => (q.iter().enumerate().map(|(i, x)| (Key::Int(i as i128), x.clone())).collect(), false),
            Some(Obj::Map(m, _)) => (m.iter().map(|(k, x)| (k.clone(), x.clone())).collect(), true),
            _ => (Vec::new(), false),
        }
    }

    /// equality of the contents of two containers of type `ct`
    pub fn cont_eq_h(&mut self, ha: u64, hb: u64, ct: &CTy) -> bool {
        if ha == hb {
            return true;
        }
        let (ea, _) = self.elems_h(ha);
        let (eb, _) = self.elems_h(hb);
        if ea.len() != eb.len() {
            return false;
        }
        for ((ka, va), (kb, vb)) in ea.iter().zip(eb.iter()) {
            if ct.is_assoc() && ka != kb {
                return false;
            }
            if !self.elem_eq(va, vb, ct) {
                return false;
            }
        }
        true
    }

    /// equality of two elements of a container of type `ct`
    pub fn elem_eq(&mut self, a: &V, b: &V, ct: &CTy) -> bool {
        self.elem_eq3(a, b, ct, true) == Some(true)
    }

    /// equality of two elements of a container of type `ct` (`case`: ===);
    /// None = x
    pub fn elem_eq3(&mut self, a: &V, b: &V, ct: &CTy, case: bool) -> Option<bool> {
        if let Some(et) = &ct.econt {
            return Some(self.cont_eq_h(a.lo(), b.lo(), et));
        }
        if ct.edeep {
            if let Some(p) = ct.epf.clone() {
                let d = desc(&p);
                return self.desc_eq(&d, a, b, ct.ew, 0, case);
            }
        }
        Some(self.elem_eq_flat(a, b, ct))
    }

    fn elem_eq_flat(&mut self, a: &V, b: &V, ct: &CTy) -> bool {
        if ct.ereal {
            return f64::from_bits(a.lo()) == f64::from_bits(b.lo());
        }
        if ct.est || ct.ecls.is_some() {
            return a == b;
        }
        val::ceq(ct.ew, a, b)
    }

    /// `%p` text of the container member at bit `lo` of `x`
    pub fn fmt_member(&mut self, k: usize, x: &V, w: u32, lo: u32) -> String {
        let h = val::get_bits(x, w, lo as i64, 64).lo();
        match cty(k) {
            Some(ct) => self.fmt_obj(&crate::cont::CRef::H(h), &ct),
            None => "'{}".into(),
        }
    }
}

/// the container held by a struct member at a place (copy on write): a new
/// container with the contents of the one whose handle is `h`
pub fn cow(heap: &mut crate::heap::Heap, h: u64, ct: &Rc<CTy>) -> u64 {
    let o = heap.copy_of(h, ct);
    heap.alloc_managed(o, ct)
}

impl<'a, E: Env> Ev<'a, E> {
    /// equality of two containers of the same type whose elements are
    /// containers or structs holding containers (`case`: ===); None = x
    pub fn cont_eq_deep(&mut self, a: &Obj, b: &Obj, ct: &CTy, case: bool) -> Option<bool> {
        let pairs: Vec<(V, V)> = match (a, b) {
            (Obj::Seq(p), Obj::Seq(q)) => {
                if p.len() != q.len() {
                    return Some(false);
                }
                p.iter().cloned().zip(q.iter().cloned()).collect()
            }
            (Obj::Map(p, _), Obj::Map(q, _)) => {
                if p.len() != q.len() || p.keys().zip(q.keys()).any(|(x, y)| x != y) {
                    return Some(false);
                }
                p.values().cloned().zip(q.values().cloned()).collect()
            }
            (Obj::Map(p, _), Obj::Seq(q)) | (Obj::Seq(q), Obj::Map(p, _)) => return Some(p.is_empty() && q.is_empty()),
            _ => return Some(false),
        };
        let mut r = Some(true);
        for (x, y) in pairs {
            r = and3(r, self.elem_eq3(&x, &y, ct, case));
            if r == Some(false) {
                break;
            }
        }
        r
    }
}

// ---------------------------------------------------------------- keys

/// append the bits [lo, lo + lw) of x as big-endian bytes; false if x/z
fn ser_bits(x: &V, w: u32, lo: u32, lw: u32, out: &mut Vec<u8>) -> bool {
    let v = val::get_bits(x, w, lo as i64, lw);
    if v.has_xz() {
        return false;
    }
    for i in (0..lw.div_ceil(8)).rev() {
        out.push(val::get_bits(&v, lw, (i * 8) as i64, 8.min(lw - i * 8)).lo() as u8);
    }
    true
}

fn de_bits(inp: &mut &[u8], x: &mut V, w: u32, lo: u32, lw: u32) {
    let nb = lw.div_ceil(8);
    let mut v = V::zero(lw);
    for i in (0..nb).rev() {
        let b = inp.first().copied().unwrap_or(0);
        *inp = &inp[1.min(inp.len())..];
        val::set_bits(&mut v, lw, (i * 8) as i64, 8.min(lw - i * 8), &V::from_u64(8, b as u64));
    }
    val::set_bits(x, w, lo as i64, lw, &v);
}

/// a string by its contents (a key must not hold a handle the collector
/// does not see)
fn ser_str(h: u64, out: &mut Vec<u8>) {
    crate::strs::with(h, |b| {
        out.extend((b.len() as u32).to_be_bytes());
        out.extend(b);
    });
}

fn de_str(inp: &mut &[u8]) -> V {
    let len = (take_u32(inp) as usize).min(inp.len());
    let v = crate::strs::val(&inp[..len]);
    *inp = &inp[len..];
    v
}

fn take_u32(inp: &mut &[u8]) -> u32 {
    let mut n = 0u32;
    for _ in 0..4 {
        n = (n << 8) | inp.first().copied().unwrap_or(0) as u32;
        *inp = &inp[1.min(inp.len())..];
    }
    n
}

/// the contents of a value laid out as `d`, as bytes (the containers it
/// holds included): equal values give equal bytes. False if x/z.
fn ser(heap: &crate::heap::Heap, d: &D, x: &V, w: u32, lo: u32, out: &mut Vec<u8>) -> bool {
    match d {
        D::S(fields) => fields.iter().all(|(off, f)| ser(heap, f, x, w, lo + off, out)),
        D::A(n, ew, e) => (0..*n).all(|k| ser(heap, e, x, w, lo + k * ew, out)),
        D::T(lw) | D::L(lw, _) => ser_bits(x, w, lo, *lw, out),
        D::Str(lw) => {
            ser_str(val::get_bits(x, w, lo as i64, *lw).lo(), out);
            true
        }
        D::C(ct) => {
            let h = val::get_bits(x, w, lo as i64, 64).lo();
            ser_obj(heap, h, ct, out)
        }
    }
}

fn ser_obj(heap: &crate::heap::Heap, h: u64, ct: &CTy, out: &mut Vec<u8>) -> bool {
    let (items, _) = match heap.get(h) {
        Some(Obj::Seq(q)) => (q.iter().enumerate().map(|(i, x)| (Key::Int(i as i128), x.clone())).collect::<Vec<_>>(), false),
        Some(Obj::Map(m, _)) => (m.iter().map(|(k, x)| (k.clone(), x.clone())).collect(), true),
        _ => (Vec::new(), false),
    };
    out.extend((items.len() as u32).to_be_bytes());
    let ed = if ct.edeep { ct.epf.as_deref().map(desc) } else { None };
    for (k, x) in items {
        if ct.is_assoc() {
            match k {
                Key::Int(i) => {
                    out.push(0);
                    out.extend(i.to_be_bytes());
                }
                Key::Str(s) => {
                    out.push(1);
                    out.extend((s.len() as u32).to_be_bytes());
                    out.extend(s.as_bytes());
                }
            }
        }
        let ok = match (&ct.econt, &ed) {
            (Some(et), _) => ser_obj(heap, x.lo(), et, out),
            (None, Some(d)) => ser(heap, d, &x, ct.ew, 0, out),
            _ if ct.est => {
                ser_str(x.lo(), out);
                true
            }
            _ => ser_bits(&x, ct.ew, 0, ct.ew, out),
        };
        if !ok {
            return false;
        }
    }
    true
}

/// the value encoded by `ser` (new containers for the ones it holds)
fn de(heap: &mut crate::heap::Heap, d: &D, inp: &mut &[u8], x: &mut V, w: u32, lo: u32) {
    match d {
        D::S(fields) => fields.iter().for_each(|(off, f)| de(heap, f, inp, x, w, lo + off)),
        D::A(n, ew, e) => (0..*n).for_each(|k| de(heap, e, inp, x, w, lo + k * ew)),
        D::T(lw) | D::L(lw, _) => de_bits(inp, x, w, lo, *lw),
        D::Str(lw) => {
            let v = de_str(inp);
            val::set_bits(x, w, lo as i64, *lw, &v);
        }
        D::C(ct) => {
            let o = de_obj(heap, ct, inp);
            let h = heap.alloc_managed(o, ct);
            val::set_bits(x, w, lo as i64, 64, &V::N(h, 0));
        }
    }
}

fn de_obj(heap: &mut crate::heap::Heap, ct: &CTy, inp: &mut &[u8]) -> Obj {
    let n = take_u32(inp);
    let mut o = Obj::empty(ct);
    let ed = if ct.edeep { ct.epf.as_deref().map(desc) } else { None };
    for i in 0..n {
        let k = if ct.is_assoc() {
            let tag = inp.first().copied().unwrap_or(0);
            *inp = &inp[1.min(inp.len())..];
            if tag == 0 {
                let mut b = [0u8; 16];
                for x in b.iter_mut() {
                    *x = inp.first().copied().unwrap_or(0);
                    *inp = &inp[1.min(inp.len())..];
                }
                Key::Int(i128::from_be_bytes(b))
            } else {
                let len = take_u32(inp) as usize;
                let len = len.min(inp.len());
                let s = String::from_utf8_lossy(&inp[..len]).into_owned();
                *inp = &inp[len..];
                Key::Str(s)
            }
        } else {
            Key::Int(i as i128)
        };
        let mut x = V::zero(ct.ew);
        match (&ct.econt, &ed) {
            (Some(et), _) => {
                let inner = de_obj(heap, et, inp);
                x = V::N(heap.alloc(inner), 0);
            }
            (None, Some(d)) => de(heap, d, inp, &mut x, ct.ew, 0),
            _ if ct.est => x = de_str(inp),
            _ => de_bits(inp, &mut x, ct.ew, 0, ct.ew),
        }
        match &mut o {
            Obj::Seq(q) => q.push_back(x),
            Obj::Map(m, _) => {
                m.insert(k, x);
            }
            _ => {}
        }
    }
    o
}

impl<'a, E: Env> Ev<'a, E> {
    /// the key of an associative array element from a key value (a key
    /// holding containers is compared by contents)
    pub fn ckey(&mut self, ct: &CTy, v: &V, ie: &Expr) -> Option<Key> {
        if !ct.kdeep {
            return crate::cont::key_of(ct, v, ie);
        }
        let d = desc(ct.kdesc.as_deref()?);
        let mut out = Vec::new();
        if !ser(self.env.heap(), &d, v, ie.w, 0, &mut out) {
            return None;
        }
        Some(Key::Str(out.into_iter().map(char::from).collect()))
    }

    /// the value and width of a key (see `ckey`)
    pub fn ckey_val(&mut self, ct: &CTy, k: &Key) -> (V, u32) {
        if let (true, Some(kd), Key::Str(s), CKind::Assoc(AKey::Int { w, .. })) = (ct.kdeep, ct.kdesc.as_deref(), k, &ct.kind) {
            let bytes: Vec<u8> = s.chars().map(|c| c as u32 as u8).collect();
            let d = desc(kd);
            let mut x = V::zero(*w);
            de(self.env.heap(), &d, &mut bytes.as_slice(), &mut x, *w, 0);
            return (x, *w);
        }
        crate::cont::key_val(ct, k)
    }

    /// `%p` text of a key of an associative array
    pub fn fmt_key(&mut self, ct: &CTy, k: &Key) -> String {
        match (k, &ct.kind) {
            (Key::Int(i), _) => format!("{}", i),
            (Key::Str(_), CKind::Assoc(AKey::Int { s, .. })) => {
                let (v, w) = self.ckey_val(ct, k);
                match ct.kdesc.clone() {
                    Some(d) => self.fmt_desc(&d, &v, w),
                    None => crate::cont::fmt_p(&v, w, *s, false, false),
                }
            }
            (Key::Str(s), _) => format!("{:?}", s),
        }
    }
}

impl<'a, E: Env> Ev<'a, E> {
    /// before handle `x` is written to place `t`: if `t` holds a container
    /// (a variable, array element or container element of container type)
    /// and `x` is a container made by `$__cbox` (the value of a nonblocking
    /// assignment), the place takes it over and the container it held is
    /// freed
    pub fn adopt_cont(&mut self, t: &crate::eval::Target, x: &V) {
        let h = x.lo();
        if !self.env.heap().managed.contains_key(&h) {
            return;
        }
        let (old, ct) = match &t.cel {
            Some((ch, k, ct)) => match &ct.econt {
                Some(et) => {
                    let old = match self.env.heap().get(*ch) {
                        Some(Obj::Seq(q)) => match k {
                            Key::Int(i) => q.get(*i as usize).map(|v| v.lo()).unwrap_or(0),
                            _ => 0,
                        },
                        Some(Obj::Map(m, _)) => m.get(k).map(|v| v.lo()).unwrap_or(0),
                        // a class property
                        Some(Obj::Class(_, f, _)) => match k {
                            Key::Int(i) => f.get(*i as usize).map(|v| v.lo()).unwrap_or(0),
                            _ => 0,
                        },
                        _ => 0,
                    };
                    (old, et.clone())
                }
                None => return,
            },
            None => {
                let var = self.env.var(t.var);
                match (&var.ct, var.kind) {
                    (Some(ct), VKind::Handle) => {
                        let ct = ct.clone();
                        (self.env.get(t.var, t.off).lo(), ct)
                    }
                    _ => return,
                }
            }
        };
        let heap = self.env.heap();
        heap.managed.remove(&h);
        if old != 0 && old != h {
            heap.free(old, &ct);
        }
    }
}
