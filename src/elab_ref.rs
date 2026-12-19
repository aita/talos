//! Sub-arrays and slices of fixed-size unpacked arrays passed by reference
//! (IEEE 1800-2017 13.5.2): the formal is an alias of the actual's
//! elements, not a copy.
//!
//! A reference formal is bound at run time by pointing its storage at the
//! actual's (Kernel::ref_set: base, words, stride, elements). That works
//! for any part of an array whose elements, taken in the order of the
//! formal's elements, are a run of consecutive storage elements in the
//! formal's own storage order: a sub-array `a[i]`, `a[i][j]`, a slice
//! `a[i:j]`, `a[i][j +: w]` declared in the same direction, and the like
//! (the leading indices may be any run-time expressions; they are taken
//! when the call starts). The call passes the actual as its first element
//! (the one at the formal's storage offset 0, an `LV::Elem`); the kernel
//! binds the formal to that many elements from there.

use super::*;

impl Elab {
    /// the variable and the index list of the first element (in storage
    /// order) of the sub-array or slice `x` when reference formal `f` (an
    /// unpacked array) can alias it, None when it must be copied
    pub(super) fn ref_region(&mut self, sc: &ScopeRef, x: &ast::Expr, f: VarId) -> R<Option<(VarId, Vec<Expr>)>> {
        let r = match self.array_region(sc, x)? {
            Some(r) => r,
            None => return Ok(None),
        };
        let (fv, av) = (&self.d.vars[f as usize], &self.d.vars[r.v as usize]);
        if av.is_net || av.ct.is_some() || fv.ct.is_some() || fv.w != av.w || fv.kind != av.kind || fv.signed != av.signed || fv.elems() != r.elems.len() {
            return Ok(None);
        }
        // the storage offset of each element relative to the region's start,
        // from the indices of the dimensions below the leading constant
        // prefix (a variable slice base is the same for every element)
        let np = av.udims.len() - r.dims.len();
        let idx = all_indices(&r.dims);
        let rel = |ix: &[i64]| -> i64 {
            let mut off = 0i64;
            for (k, (l, rr)) in av.udims[np..].iter().enumerate() {
                let size = (l - rr).abs() + 1;
                off = off * size + (ix[k] - l.min(rr));
            }
            off
        };
        let fvar = fv.clone();
        let mut d0 = None;
        let mut first = None;
        for (k, ix) in idx.iter().enumerate() {
            let o = eval::decl_off(&fvar, k) as i64;
            let d = rel(ix) - o;
            if *d0.get_or_insert(d) != d {
                return Ok(None);
            }
            if o == 0 {
                first = Some(k);
            }
        }
        Ok(first.map(|k| (r.v, r.elems[k].clone())))
    }
}
