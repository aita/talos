//! VPI: class objects beyond their scalar properties (IEEE 1800-2017 37.29,
//! 37.31): properties with their declared types, array properties (fixed
//! size, dynamic arrays, queues, associative arrays) and their elements,
//! methods (vpiMethods) and constraints (vpiConstraint).
//!
//! Elements of an array property are `Obj::PropElem { h, c, idx, i }`: the
//! i-th element in index order (left to right for a fixed-size array, by
//! index for a dynamic array or queue, by key for an associative array).

use super::*;
use crate::heap::{Key, Obj as HObj};

pub(super) const vpiMethods: i32 = 730;
pub(super) const vpiConstraint: i32 = 653;
const vpiStaticArray: i32 = 1;
const vpiDynamicArray: i32 = 2;
const vpiAssocArray: i32 = 3;
const vpiQueueArray: i32 = 4;
pub(super) const vpiIsRandomized: i32 = 608;
pub(super) const vpiRandType: i32 = 610;
pub(super) const vpiVirtual: i32 = 635;
pub(super) const vpiIsConstraintEnabled: i32 = 638;
const vpiNotRand: i32 = 1;
const vpiRand: i32 = 2;
const vpiRandC: i32 = 3;

/// the VPI object type of a variable of declared type class `k`
fn decl_type(k: DeclKind) -> i32 {
    match k {
        DeclKind::Logic => vpiReg,
        DeclKind::Bit => vpiBitVar,
        DeclKind::Integer => vpiIntegerVar,
        DeclKind::Time => vpiTimeVar,
        DeclKind::Byte => vpiByteVar,
        DeclKind::ShortInt => vpiShortIntVar,
        DeclKind::Int => vpiIntVar,
        DeclKind::LongInt => vpiLongIntVar,
        DeclKind::Real => vpiRealVar,
        DeclKind::Str => vpiStringVar,
        DeclKind::Struct => vpiStructVar,
        DeclKind::Enum => vpiEnumVar,
        DeclKind::Class => vpiClassVar,
        DeclKind::Other => vpiUndefined,
    }
}

pub(super) fn field(d: &Design, c: u32, idx: u32) -> Option<&FieldRt> {
    d.classes.get(c as usize)?.fields.get(idx as usize)
}

/// an array property: fixed size (laid out in the property) or a container
pub(super) fn is_array(f: &FieldRt) -> bool {
    f.elem.is_some() || f.ct.is_some()
}

/// the object type of a property
pub(super) fn prop_type(f: &FieldRt) -> i32 {
    if is_array(f) {
        // (an array of events or covergroups: not visible)
        if decl_type(f.edecl) == vpiUndefined && f.ct.as_ref().map_or(true, |ct| ct.ecls.is_none() && ct.econt.is_none()) {
            return vpiUndefined;
        }
        return vpiRegArray; // vpiArrayVar
    }
    if f.cls.is_some() {
        return vpiClassVar;
    }
    match f.kind {
        VKind::Real => vpiRealVar,
        VKind::Str => vpiStringVar,
        VKind::Logic => decl_type(f.decl),
        _ => vpiUndefined,
    }
}

/// the object type of the elements of an array property
pub(super) fn elem_type(f: &FieldRt) -> i32 {
    match &f.ct {
        Some(ct) if ct.ecls.is_some() => vpiClassVar,
        Some(ct) if ct.econt.is_some() => vpiRegArray,
        Some(ct) if ct.ereal => vpiRealVar,
        Some(ct) if ct.est => vpiStringVar,
        _ => decl_type(f.edecl),
    }
}

/// element width, signedness, real, string
fn elem_fmt(f: &FieldRt) -> (u32, bool, bool, bool) {
    match (&f.ct, &f.elem) {
        (Some(ct), _) => (ct.ew, ct.es, ct.ereal, ct.est),
        (None, Some((ew, _, es, _))) => (*ew, *es, false, false),
        _ => (f.w, f.s, false, false),
    }
}

pub(super) fn array_type(f: &FieldRt) -> i32 {
    match f.ct.as_ref().map(|ct| &ct.kind) {
        None => vpiStaticArray,
        Some(CKind::Dyn) => vpiDynamicArray,
        Some(CKind::Queue(_)) => vpiQueueArray,
        Some(CKind::Assoc(_)) => vpiAssocArray,
    }
}

/// the value of property idx of object h (of class c)
fn prop_val(k: &mut Kernel, h: u64, c: u32, idx: u32) -> Option<V> {
    match k.heap().get(h) {
        Some(HObj::Class(cc, fl, _)) if *cc == c => fl.get(idx as usize).cloned(),
        _ => None,
    }
}

/// number of elements of an array property
pub(super) fn len(k: &mut Kernel, h: u64, c: u32, idx: u32) -> Option<u32> {
    let d = k.d.clone();
    let f = field(&d, c, idx)?;
    if let Some((_, n, _, _)) = &f.elem {
        let n = *n;
        return Some(n);
    }
    let ch = prop_val(k, h, c, idx)?.lo();
    Some(match k.heap().get(ch) {
        Some(HObj::Seq(q)) => q.len() as u32,
        Some(HObj::Map(m, _)) => m.len() as u32,
        _ => 0,
    })
}

/// the declared index of element i of a fixed-size array property
fn fixed_index(f: &FieldRt, i: u32) -> i64 {
    match f.udim {
        Some((l, r)) if l > r => l - i as i64,
        Some((l, _)) => l + i as i64,
        None => i as i64,
    }
}

/// the index (or key) of element i, as written in its name
pub(super) fn label(k: &mut Kernel, h: u64, c: u32, idx: u32, i: u32) -> Option<String> {
    let d = k.d.clone();
    let f = field(&d, c, idx)?;
    if f.elem.is_some() {
        return Some(fixed_index(f, i).to_string());
    }
    let ch = prop_val(k, h, c, idx)?.lo();
    match k.heap().get(ch) {
        Some(HObj::Map(m, _)) => m.keys().nth(i as usize).map(|key| match key {
            Key::Int(x) => x.to_string(),
            Key::Str(s) => format!("\"{}\"", s),
        }),
        _ => Some(i.to_string()),
    }
}

/// element i of an array property: value, width, signed, real, string
pub(super) fn read(k: &mut Kernel, h: u64, c: u32, idx: u32, i: u32) -> Option<(V, u32, bool, bool, bool)> {
    let d = k.d.clone();
    let f = field(&d, c, idx)?;
    let (ew, es, real, st) = elem_fmt(f);
    let pv = prop_val(k, h, c, idx)?;
    if let Some((_, n, _, _)) = &f.elem {
        let n = *n;
        if i >= n {
            return None;
        }
        // (laid out as a packed array: the right index at the bottom)
        let off = (fixed_index(f, i) - f.udim.map_or(0, |(_, r)| r)).unsigned_abs() as u32 * ew;
        return Some((val::get_bits(&pv, f.w, off as i64, ew), ew, es, false, false));
    }
    let x = match k.heap().get(pv.lo()) {
        Some(HObj::Seq(q)) => q.get(i as usize).cloned(),
        Some(HObj::Map(m, _)) => m.values().nth(i as usize).cloned(),
        _ => None,
    }?;
    Some((x, ew.max(1), es, real, st))
}

/// write element i of an array property (false: it does not exist)
pub(super) fn write(k: &mut Kernel, h: u64, c: u32, idx: u32, i: u32, x: V) -> bool {
    let d = k.d.clone();
    let Some(f) = field(&d, c, idx) else { return false };
    let Some(pv) = prop_val(k, h, c, idx) else { return false };
    if let Some((ew, n, _, _)) = &f.elem {
        let (ew, n) = (*ew, *n);
        if i >= n {
            return false;
        }
        let off = (fixed_index(f, i) - f.udim.map_or(0, |(_, r)| r)).unsigned_abs() as i64 * ew as i64;
        let mut cur = pv;
        val::set_bits(&mut cur, f.w, off, ew, &x);
        let mut ev = Ev::new(k);
        ev.prop_set(h, idx, cur);
        ev.heap_touch();
        return true;
    }
    let ok = match k.heap().get_mut(pv.lo()) {
        Some(HObj::Seq(q)) => match q.get_mut(i as usize) {
            Some(y) => {
                *y = x;
                true
            }
            None => false,
        },
        Some(HObj::Map(m, _)) => match m.values_mut().nth(i as usize) {
            Some(y) => {
                *y = x;
                true
            }
            None => false,
        },
        _ => false,
    };
    if ok {
        Ev::new(k).heap_touch();
    }
    ok
}

pub(super) fn write_fmt(d: &Design, c: u32, idx: u32) -> Option<(u32, bool, bool, bool)> {
    field(d, c, idx).map(elem_fmt)
}

/// position of the element with declared index (or integer key) `x`
pub(super) fn by_index(k: &mut Kernel, h: u64, c: u32, idx: u32, x: i64) -> Option<u32> {
    let d = k.d.clone();
    let f = field(&d, c, idx)?;
    if let Some((_, n, _, _)) = &f.elem {
        let n = *n;
        let (l, r) = f.udim.unwrap_or((0, n as i64 - 1));
        if x < l.min(r) || x > l.max(r) {
            return None;
        }
        return Some((x - l).unsigned_abs() as u32);
    }
    let ch = prop_val(k, h, c, idx)?.lo();
    match k.heap().get(ch) {
        Some(HObj::Seq(q)) => (x >= 0 && (x as usize) < q.len()).then_some(x as u32),
        Some(HObj::Map(m, _)) => m.keys().position(|key| *key == Key::Int(x as i128)).map(|p| p as u32),
        _ => None,
    }
}

/// the elements of an array property
pub(super) fn elems(k: &mut Kernel, h: u64, c: u32, idx: u32) -> Vec<Obj> {
    let n = len(k, h, c, idx).unwrap_or(0);
    (0..n).map(|i| Obj::PropElem { h, c, idx, i }).collect()
}

/// the class object an element that is a class handle refers to
pub(super) fn elem_obj(k: &mut Kernel, h: u64, c: u32, idx: u32, i: u32) -> Option<Obj> {
    let d = k.d.clone();
    field(&d, c, idx)?.ct.as_ref()?.ecls?;
    let x = read(k, h, c, idx, i)?.0.lo();
    match k.heap().get(x) {
        Some(HObj::Class(c2, ..)) => Some(Obj::ClassObj { h: x, c: *c2 }),
        _ => None,
    }
}

/// the methods declared in class c (those the design elaborated: a method
/// that is never called and not virtual has no code)
pub(super) fn methods(d: &Design, c: u32) -> Vec<Obj> {
    let Some(cl) = d.classes.get(c as usize) else { return Vec::new() };
    let pre = format!("{}::", cl.name);
    d.funcs
        .iter()
        .enumerate()
        .filter(|(_, f)| f.name.strip_prefix(&pre).is_some_and(|m| !m.contains("::")))
        .map(|(i, _)| Obj::Method { c, f: i as u32 })
        .collect()
}

/// the constraint blocks of class c: of an object `h` (all, inherited ones
/// included) or of the class definition (h = 0: those it declares)
pub(super) fn constraints(d: &Design, c: u32, h: u64) -> Vec<Obj> {
    let Some(cl) = d.classes.get(c as usize) else { return Vec::new() };
    let mut out = Vec::new();
    for (i, cs) in cl.cons.iter().enumerate() {
        if h != 0 || cs.owner == c {
            out.push(Obj::Cons { h, c, i: i as u32 });
        }
    }
    for (i, (n, _)) in cl.static_cons.iter().enumerate() {
        if !cl.cons.iter().any(|x| &x.name == n) {
            out.push(Obj::Cons { h, c, i: (cl.cons.len() + i) as u32 });
        }
    }
    out
}

pub(super) fn cons_name(d: &Design, c: u32, i: u32) -> Option<String> {
    let cl = d.classes.get(c as usize)?;
    match cl.cons.get(i as usize) {
        Some(x) => Some(x.name.clone()),
        None => cl.static_cons.get(i as usize - cl.cons.len()).map(|x| x.0.clone()),
    }
}

/// vpiIsConstraintEnabled of constraint block i of object h
pub(super) fn cons_enabled(k: &mut Kernel, h: u64, c: u32, i: u32) -> i32 {
    let d = k.d.clone();
    let Some(n) = cons_name(&d, c, i) else { return vpiUndefined };
    let cl = &d.classes[c as usize];
    if let Some((_, v)) = cl.static_cons.iter().find(|x| x.0 == n) {
        return (k.get(*v, 0).lo() != 0) as i32;
    }
    match k.heap().get(h) {
        Some(HObj::Class(_, _, Some(m))) => !m.cons_off.contains(&n) as i32,
        Some(HObj::Class(..)) => 1,
        _ => 1,
    }
}

/// vpiRandType of a property
pub(super) fn rand_type(f: &FieldRt) -> i32 {
    match f.rand {
        1 => vpiRand,
        2 => vpiRandC,
        _ => vpiNotRand,
    }
}

/// vpiIsRandomized: the property is random and its rand_mode is on
pub(super) fn is_randomized(k: &mut Kernel, h: u64, c: u32, idx: u32) -> i32 {
    let d = k.d.clone();
    let Some(f) = field(&d, c, idx) else { return 0 };
    if f.rand == 0 {
        return 0;
    }
    match k.heap().get(h) {
        Some(HObj::Class(_, _, Some(m))) => !m.rand_off.contains(&idx) as i32,
        _ => 1,
    }
}

/// a method is virtual: it is in the class's vtable
pub(super) fn is_virtual(d: &Design, c: u32, f: u32) -> bool {
    d.classes.get(c as usize).is_some_and(|cl| cl.vtable.contains(&f))
}
