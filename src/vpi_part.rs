//! VPI: names that `vpi_handle_by_name` accepts beyond plain hierarchical
//! names of variables, nets, parameters and array elements:
//!
//! - part selects of a vector (or of a vector element of an array):
//!   `top.r[7:4]`, `top.r[2+:4]`, `top.r[5-:2]` (IEEE 1800-2017 11.5.1),
//!   objects of type `vpiPartSelect` (37.21) with `vpiLeftRange` /
//!   `vpiRightRange`, `vpiSize`, `vpiParent`, values and value changes;
//! - `$root.` before a full name and `pkg::name` for the members of a
//!   package (23.3.1, 26.3).
//!
//! A part select is `Obj::Part { nv, pre, l, r }`: the bits `l` to `r` (as
//! declared, so `l >= r` for a descending range) of element `pre` of the
//! named variable `nv`. Its value is `r`..`l` with bit 0 at the right bound.

use super::*;

pub(super) const vpiPartSelect: i32 = 42;

/// split a trailing part select off a name: `(base, left, right)` (the
/// bounds of an indexed part select are made absolute; `+:` counts up from
/// the base, `-:` down, whatever the declared direction, as in 11.5.1, and
/// `desc` tells whether the declared range descends)
fn split(name: &str, desc: impl Fn(&str) -> Option<bool>) -> Option<(&str, i64, i64)> {
    let body = name.strip_suffix(']')?;
    let open = body.rfind('[')?;
    let (base, sel) = (&body[..open], &body[open + 1..]);
    let num = |x: &str| -> Option<i64> { x.trim().parse().ok() };
    if let Some((b, w)) = sel.split_once("+:") {
        let (b, w) = (num(b)?, num(w)?);
        if w < 1 {
            return None;
        }
        let (hi, lo) = (b + w - 1, b);
        return Some(if desc(base)? { (base, hi, lo) } else { (base, lo, hi) });
    }
    if let Some((b, w)) = sel.split_once("-:") {
        let (b, w) = (num(b)?, num(w)?);
        if w < 1 {
            return None;
        }
        let (hi, lo) = (b, b - w + 1);
        return Some(if desc(base)? { (base, hi, lo) } else { (base, lo, hi) });
    }
    let (l, r) = sel.split_once(':')?;
    Some((base, num(l)?, num(r)?))
}

/// the element of a named variable that a name without its part select
/// denotes: (nv, pre) of a vector element
fn vec_elem(s: &State, d: &Design, o: Obj) -> Option<(u32, u32)> {
    match o {
        Obj::Var { nv, depth, pre } => {
            let v = s.nvars[nv as usize].var;
            (depth as usize >= d.vars[v as usize].udims.len() && is_vector(d, v)).then_some((nv, pre))
        }
        _ => None,
    }
}

/// bit positions (lsb, width) of the part `l`..`r` of variable v; the
/// bounds must lie in the declared range and run in its direction
fn span(d: &Design, v: VarId, l: i64, r: i64) -> Option<(i64, u32)> {
    let (pl, pr) = (bit_pos(d, v, l)?, bit_pos(d, v, r)?);
    (pl >= pr).then_some((pr, (pl - pr + 1) as u32))
}

/// look a name up as a part select
pub(super) fn lookup(s: &State, d: &Design, name: &str) -> Option<Obj> {
    let desc = |base: &str| -> Option<bool> {
        let (nv, _) = vec_elem(s, d, lookup_name(s, d, base)?)?;
        let (l, r) = packed_range(d, s.nvars[nv as usize].var);
        Some(l >= r)
    };
    let (base, l, r) = split(name, desc)?;
    let (nv, pre) = vec_elem(s, d, lookup_name(s, d, base)?)?;
    span(d, s.nvars[nv as usize].var, l, r)?;
    Some(Obj::Part { nv, pre, l, r })
}

/// the other spellings of a full name: `$root.a.b` is `a.b`, `p::x` is the
/// member x of package p (whose scope is named `p`)
pub(super) fn alias(name: &str) -> Option<String> {
    if let Some(r) = name.strip_prefix("$root.") {
        return Some(r.to_string());
    }
    let (p, r) = name.split_once("::")?;
    (!p.is_empty() && !p.contains(['.', '[']) && !r.is_empty()).then(|| format!("{}.{}", p, r))
}

/// (variable, element, lsb position, width) of a part select
pub(super) fn bits(s: &State, d: &Design, o: Obj) -> Option<(VarId, usize, i64, u32)> {
    match o {
        Obj::Part { nv, pre, l, r } => {
            let v = s.nvars[nv as usize].var;
            let (lo, n) = span(d, v, l, r)?;
            Some((v, pre as usize, lo, n))
        }
        _ => None,
    }
}

/// the object type of a part select
pub(super) fn obj_type() -> i32 {
    vpiPartSelect
}

/// name / full name of a part select: the vector's followed by `[l:r]`
pub(super) fn name(s: &State, d: &Design, nv: u32, pre: u32, l: i64, r: i64, full: bool) -> Option<String> {
    let nd = d.vars[s.nvars[nv as usize].var as usize].udims.len();
    let mut x = obj_name(s, d, Obj::Var { nv, depth: nd as u8, pre }, full)?;
    x.push_str(&format!("[{}:{}]", l, r));
    Some(x)
}

/// the vector a part select is a part of
pub(super) fn parent(s: &State, d: &Design, nv: u32, pre: u32) -> Obj {
    let v = s.nvars[nv as usize].var;
    Obj::Var { nv, depth: d.vars[v as usize].udims.len() as u8, pre }
}

/// the value of a part select: (value, width, signed, real, string)
pub(super) fn read(k: &mut Kernel, o: Obj) -> Option<(V, u32, bool, bool, bool)> {
    let (v, off, lo, n) = with(|s| bits(s, &k.d, o))?;
    let x = k.get(v, off);
    Some((val::get_bits(&x, k.d.vars[v as usize].w, lo, n), n, false, false, false))
}
