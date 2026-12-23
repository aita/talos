//! Elaboration of dynamic arrays, queues, associative arrays, array methods,
//! increment/decrement expressions and streaming operators.

use super::*;

/// the int type used for queue / dynamic array indices
fn int_ty() -> Rc<Ty> {
    Rc::new(Ty::bits(32, true, true))
}

fn int_expr(k: EK) -> Expr {
    Expr::new(k, 32, true)
}

/// the runtime type of a stream of bits (a queue of single bits)
pub(super) fn bit_queue_ct() -> Rc<CTy> {
    Rc::new(CTy { kind: CKind::Queue(None), ew: 1, es: false, ereal: false, est: false, einit: V::zero(1), econt: None, ecls: None, eev: false, ehh: false, eevo: Vec::new(), eenm: None, kcls: None, epf: None, edeep: false, kdesc: None, kdeep: false, khh: false })
}

/// is `e` a stream of containers
pub(super) fn is_cpack(e: &Expr) -> bool {
    matches!(&e.k, EK::Sys(n, _) if n == "$__cpack")
}

/// a part of a fixed-size unpacked array variable: the whole array, a
/// sub-array `a[i]` or a slice `a[i][j:k]` / `a[i +: w]`
pub(super) struct Region {
    pub v: VarId,
    /// the index lists of its elements (row-major, left index first)
    pub elems: Vec<Vec<Expr>>,
    /// its dimensions: the leading one with the bounds as written (0-based
    /// when they are not constant)
    pub dims: Vec<(i64, i64)>,
}

impl Region {
    pub fn shape(&self) -> Vec<i64> {
        self.dims.iter().map(|d| dim_len(*d)).collect()
    }
}

impl Elab {
    /// the region of a fixed-size unpacked array named by `x` (None if `x`
    /// does not name a whole array, sub-array or slice)
    pub(super) fn array_region(&mut self, sc: &ScopeRef, x: &ast::Expr) -> R<Option<Region>> {
        // (a name that is not a variable is left to the caller's elaboration)
        let (base, slice) = match &x.k {
            AK::Range(b, m, l) => (&**b, Some((Some((&**m, &**l)), None))),
            AK::IdxRange(b, st, w, plus) => (&**b, Some((None, Some((&**st, &**w, *plus))))),
            _ => (x, None),
        };
        let mut idx = Vec::new();
        let mut cur = base;
        loop {
            if let Ok(Some(_)) = self.whole_array(sc, cur) {
                break;
            }
            match &cur.k {
                AK::Index(bb, ii) => {
                    idx.push(&**ii);
                    cur = bb;
                }
                _ => return Ok(None),
            }
        }
        let v = self.whole_array(sc, cur)?.unwrap();
        let udims = self.d.vars[v as usize].udims.clone();
        let np = idx.len();
        if np + slice.is_some() as usize > udims.len() || (slice.is_none() && np == udims.len()) {
            return Ok(None);
        }
        idx.reverse();
        let mut prefix = Vec::new();
        for i in idx {
            let t = self_det(self.expr(sc, i)?);
            prefix.push(self.cidx(t));
        }
        let (dims, first): (Vec<(i64, i64)>, Option<(Expr, i64)>) = match slice {
            None => (udims[np..].to_vec(), None),
            Some((Some((m, l)), _)) => {
                let (m, l) = (self.const_int(sc, m)?, self.const_int(sc, l)?);
                let (dl, dr) = udims[np];
                if (dl >= dr) != (m >= l) && m != l {
                    return err(x.loc, "the slice of an unpacked array has the opposite direction of its declaration");
                }
                let mut d = vec![(m, l)];
                d.extend_from_slice(&udims[np + 1..]);
                (d, None)
            }
            Some((None, Some((st, w, plus)))) => {
                let w = self.const_int(sc, w)?;
                if w <= 0 {
                    return err(x.loc, "the width of an indexed slice must be positive");
                }
                let (dl, dr) = udims[np];
                let desc = dl >= dr;
                // the selected indices are base + adj ... base + adj + w - 1
                let adj = if plus { 0 } else { -(w - 1) };
                let ste = { let t = self_det(self.expr(sc, st)?); self.cidx(t) };
                let mut d = vec![if desc { (w - 1, 0) } else { (0, w - 1) }];
                d.extend_from_slice(&udims[np + 1..]);
                if let Some(c) = ste.is_const().then(|| eval::to_i64(&self.eval_const(&ste).unwrap_or(V::xall(32)), ste.w, ste.s)).flatten() {
                    let (lo, hi) = (c + adj, c + adj + w - 1);
                    d[0] = if desc { (hi, lo) } else { (lo, hi) };
                    (d, None)
                } else {
                    let ste = if ste.w == 32 && ste.s { ste } else { Expr::new(EK::Ext(Box::new(fin(ste.clone(), 32, ste.s))), 32, true) };
                    (d, Some((ste, adj)))
                }
            }
            _ => unreachable!(),
        };
        let mut elems = Vec::new();
        for ix in all_indices(&dims) {
            let mut l = prefix.clone();
            for (k, i) in ix.iter().enumerate() {
                if k == 0 {
                    if let Some((b, adj)) = &first {
                        // a variable base: base + adj + i
                        l.push(Expr::new(EK::Bin(BOp::Add, Box::new(b.clone()), Box::new(Expr::int32(i + adj))), 32, true));
                        continue;
                    }
                }
                l.push(Expr::int32(*i));
            }
            elems.push(l);
        }
        Ok(Some(Region { v, elems, dims }))
    }

    /// the size of a container as an int expression
    pub(super) fn cont_size(&self, base: Expr) -> Expr {
        int_expr(EK::CCall(Box::new(CCall { m: CM::Size, base, args: vec![], out: None, with: None })))
    }

    /// a whole fixed-size unpacked array variable named by `x`
    /// the elements of the fixed-size unpacked array `x` (a whole array, a
    /// sub-array or a slice) packed into one value of type `t` (the first
    /// element leftmost), as stored in a container element; None if `x` is
    /// not such an array or its shape does not fit `t`
    pub(super) fn pack_region(&mut self, sc: &ScopeRef, t: &Rc<Ty>, x: &ast::Expr) -> R<Option<Expr>> {
        let Some(rg) = self.array_region(sc, x)? else { return Ok(None) };
        let var = self.d.vars[rg.v as usize].clone();
        if var.ct.is_some() || self.var_ty[rg.v as usize].cont.is_some() || var.w * rg.elems.len() as u32 != t.w || rg.elems.is_empty() {
            return Ok(None);
        }
        let mut parts = Vec::new();
        for ix in rg.elems {
            let (mut e, _) = self.var_expr(rg.v);
            e.k = EK::Elem(rg.v, ix);
            parts.push(e);
        }
        let mut c = Expr::new(EK::Concat(parts), t.w, false);
        if c.w != t.w {
            c = to_width(c, t.w);
        }
        Ok(Some(c))
    }

    /// the container elements (packed) given by the fixed-size unpacked array
    /// `x` for a container of the array type `elem`: one element if `x` has the
    /// shape of `elem`, else one per sub-array of that shape
    pub(super) fn array_items(&mut self, sc: &ScopeRef, elem: &Rc<Ty>, x: &ast::Expr) -> R<Option<Vec<Expr>>> {
        if let Some(e) = self.pack_region(sc, elem, x)? {
            return Ok(Some(vec![e]));
        }
        let Some(rg) = self.array_region(sc, x)? else { return Ok(None) };
        let w = self.d.vars[rg.v as usize].w;
        let chunk = (elem.w / w.max(1)) as usize;
        if self.d.vars[rg.v as usize].ct.is_some() || chunk == 0 || w * chunk as u32 != elem.w || rg.elems.is_empty() || rg.elems.len() % chunk != 0 {
            return Ok(None);
        }
        let mut out = Vec::new();
        for c in rg.elems.chunks(chunk) {
            let parts: Vec<Expr> = c
                .iter()
                .map(|ix| {
                    let (mut e, _) = self.var_expr(rg.v);
                    e.k = EK::Elem(rg.v, ix.clone());
                    e
                })
                .collect();
            out.push(Expr::new(EK::Concat(parts), elem.w, false));
        }
        Ok(Some(out))
    }

    pub(super) fn whole_array(&mut self, sc: &ScopeRef, x: &ast::Expr) -> R<Option<VarId>> {
        let sym = match &x.k {
            AK::Id(n) => lookup(sc, n),
            AK::Scoped(p, n) => self.scoped_lookup(sc, p, n, x.loc)?,
            AK::TScoped(t, n) => self.tscoped_lookup(sc, t, n, x.loc)?,
            AK::Member(b, n) => match self.scope_of(sc, b)? {
                Some(s) => s.borrow().tbl.get(n).cloned(),
                None => self.static_member(sc, b, n)?,
            },
            _ => None,
        };
        Ok(match sym {
            Some(Sym::Var(v)) if self.d.vars[v as usize].is_array() => Some(v),
            _ => None,
        })
    }

    /// `==` / `!=` / `===` / `!==` between whole unpacked arrays (IEEE 1800
    /// 11.4.5 and clause 7): fixed-size arrays of the same shape compare
    /// element by element; dynamic arrays, queues and associative arrays
    /// (or a 1-D fixed array against one of them) compare at run time.
    /// None: neither operand is an unpacked array.
    pub(super) fn array_eq(&mut self, sc: &ScopeRef, bop: BOp, a: &ast::Expr, b: &ast::Expr, l: Loc) -> R<Option<Expr>> {
        let ra = self.array_region(sc, a)?;
        let rb = self.array_region(sc, b)?;
        let fixed_ok = |el: &Self, v: VarId| el.d.vars[v as usize].ct.is_none() && el.var_ty[v as usize].cont.is_none();
        if let (Some(ra), Some(rb)) = (&ra, &rb) {
            let (va, vb) = (ra.v, rb.v);
            if ra.shape() != rb.shape() {
                return err(l, "comparison of unpacked arrays of different shapes");
            }
            let conts = !fixed_ok(self, va) || !fixed_ok(self, vb);
            if conts && (fixed_ok(self, va) || fixed_ok(self, vb) || !elab_sdyn::same_cty(self.d.vars[va as usize].ct.as_ref().unwrap(), self.d.vars[vb as usize].ct.as_ref().unwrap())) {
                return err(l, "comparison of unpacked arrays of containers of different types");
            }
            let (ta, tb) = (self.var_ty[va as usize].clone(), self.var_ty[vb as usize].clone());
            if ra.elems.len() > 4096 {
                return err(l, "unpacked array too large for a whole-array comparison");
            }
            let comb = if matches!(bop, BOp::Eq | BOp::Ceq) { BOp::LAnd } else { BOp::LOr };
            let mut acc: Option<Expr> = None;
            for (xa, xb) in ra.elems.iter().zip(rb.elems.iter()) {
                let (mut ea, _) = self.var_expr(va);
                ea.k = EK::Elem(va, xa.clone());
                let (mut eb, _) = self.var_expr(vb);
                eb.k = EK::Elem(vb, xb.clone());
                let c = if conts {
                    // elements that are containers (IEEE 1800-2017 7.6)
                    let case = matches!(bop, BOp::Ceq | BOp::Cne);
                    let r = Expr::new(EK::Sys("$__cont_eq".into(), vec![ea, eb, Expr::int32(case as i64)]), 1, false);
                    if matches!(bop, BOp::Ne | BOp::Cne) {
                        Expr::new(EK::Un(UOp::LNot, Box::new(r)), 1, false)
                    } else {
                        r
                    }
                } else if ta.has_conts() && pfmt_str(&ta).0 == pfmt_str(&tb).0 {
                    // structs holding containers
                    elab_sdyn::deq_expr(bop, ea, eb, &ta)
                } else if ea.real || eb.real {
                    Expr::new(EK::Bin(bop, Box::new(to_real(ea)), Box::new(to_real(eb))), 1, false)
                } else {
                    let w = ea.w.max(eb.w);
                    let s = ea.s && eb.s;
                    Expr::new(EK::Bin(bop, Box::new(fin(ea, w, s)), Box::new(fin(eb, w, s))), 1, false)
                };
                acc = Some(match acc {
                    None => c,
                    Some(p) => Expr::new(EK::Bin(comb, Box::new(p), Box::new(c)), 1, false),
                });
            }
            return Ok(acc);
        }
        // a dynamic array, queue or associative array on one side at least;
        // a fixed-size array on the other one is compared as a container
        let side = |el: &mut Self, r: Option<Region>, x: &ast::Expr| -> R<Option<Expr>> {
            match r {
                Some(rg) => {
                    let v = rg.v;
                    if rg.dims != el.d.vars[v as usize].udims || el.d.vars[v as usize].udims.len() != 1 {
                        return err(x.loc, "comparison of a multi-dimensional array or sub-array with a dynamic array, queue or associative array is not supported");
                    }
                    Ok(Some(el.fixed_as_cont(v, x.loc)?.0))
                }
                None => Ok(el.cont_arg(sc, x)?.map(|c| c.0)),
            }
        };
        let (fa, fb) = (ra.is_some(), rb.is_some());
        let ca = if fa { None } else { side(self, None, a)? };
        let cb = if fb { None } else { side(self, None, b)? };
        if ca.is_none() && cb.is_none() {
            if fa != fb {
                // a fixed-size array against the array element of a container
                // (stored packed): compared as one value
                let (rg, other) = if fa { (ra.as_ref().unwrap(), b) } else { (rb.as_ref().unwrap(), a) };
                let n = rg.elems.len() as u32 * self.d.vars[rg.v as usize].w;
                let (pk, ot) = if fa { (a, self.expr(sc, other)?) } else { (b, self.expr(sc, other)?) };
                if ot.w == n && !ot.real && ot.ct.is_none() && !ot.st {
                    if let Some(pe) = self.pack_region(sc, &Rc::new(Ty::bits(n, false, false)), pk)? {
                        let (x, y) = if fa { (pe, ot) } else { (ot, pe) };
                        return Ok(Some(Expr::new(EK::Bin(bop, Box::new(x), Box::new(y)), 1, false)));
                    }
                }
            }
            if fa || fb {
                return err(l, "comparison of an unpacked array with a non-array value");
            }
            return Ok(None);
        }
        let ca = match ca {
            Some(c) => c,
            None if fa => side(self, ra, a)?.unwrap(),
            None => return err(l, "comparison of an unpacked array with a non-array value"),
        };
        let cb = match cb {
            Some(c) => c,
            None if fb => side(self, rb, b)?.unwrap(),
            None => return err(l, "comparison of an unpacked array with a non-array value"),
        };
        let (cta, ctb) = (ca.ct.clone().unwrap(), cb.ct.clone().unwrap());
        if cta.is_assoc() != ctb.is_assoc() {
            return err(l, "comparison of an associative array with a non-associative array");
        }
        if (cta.econt.is_some() || ctb.econt.is_some() || cta.edeep || ctb.edeep) && !elab_sdyn::same_cty(&cta, &ctb) {
            return err(l, "comparison of arrays of containers of different types");
        }
        let case = matches!(bop, BOp::Ceq | BOp::Cne);
        let r = Expr::new(EK::Sys("$__cont_eq".into(), vec![ca, cb, Expr::int32(case as i64)]), 1, false);
        Ok(Some(if matches!(bop, BOp::Ne | BOp::Cne) { Expr::new(EK::Un(UOp::LNot, Box::new(r)), 1, false) } else { r }))
    }


    /// a container type with the element type of a 1-D fixed array variable
    /// (for array methods and for copying fixed arrays into containers)
    pub(super) fn fixed_as_cont(&mut self, v: VarId, l: Loc) -> R<(Expr, Rc<Ty>)> {
        if self.d.vars[v as usize].udims.len() != 1 {
            return err(l, "array methods on multi-dimensional unpacked arrays are not supported");
        }
        let et = self.var_ty[v as usize].clone();
        let t = self.cont_ty(&UD::Dyn, et, l)?;
        let mut e = Expr::new(EK::CLit(vec![CItem::Arr(v)]), 64, false);
        e.ct = t.cont.as_ref().map(|c| c.ct.clone());
        Ok((e, t))
    }

    /// if `x` is a container-valued expression, its elaboration
    pub(super) fn cont_arg(&mut self, sc: &ScopeRef, x: &ast::Expr) -> R<Option<(Expr, Rc<Ty>)>> {
        match &x.k {
            AK::Id(n) => match lookup(sc, n) {
                Some(Sym::Var(v)) if self.d.vars[v as usize].ct.is_some() && !self.d.vars[v as usize].is_array() => Ok(Some(self.var_expr(v))),
                Some(Sym::Prop(_, t)) if t.cont.is_some() => Ok(Some(self.select(sc, x)?)),
                _ => Ok(None),
            },
            AK::Index(..) | AK::Member(..) | AK::Range(..) | AK::MethodCall(..) | AK::With(..) | AK::Call(..) | AK::Scoped(..) | AK::TScoped(..) => match self.select_or_expr(sc, x) {
                Ok((e, t)) if e.ct.is_some() => Ok(Some((e, t))),
                _ => Ok(None),
            },
            _ => Ok(None),
        }
    }

    /// an index / key expression of a container
    pub(super) fn cont_key(&mut self, sc: &ScopeRef, base: &Expr, info: &CInfo, i: &ast::Expr) -> R<Expr> {
        // `$` is the last index of a queue only (IEEE 1800-2017 7.10.1)
        fn has_dollar(e: &ast::Expr) -> bool {
            match &e.k {
                AK::Dollar => true,
                AK::Binop(_, a, b) => has_dollar(a) || has_dollar(b),
                AK::Unop(_, a) => has_dollar(a),
                _ => false,
            }
        }
        if !matches!(info.ct.kind, CKind::Queue(_)) && has_dollar(i) {
            return err(i.loc, "`$` used as an index of an array that is not a queue");
        }
        self.dollar.push(base.clone());
        let r = self.expr(sc, i);
        self.dollar.pop();
        let ie = r?;
        if ie.ct.is_some() {
            return err(i.loc, "a container cannot be used as an index");
        }
        Ok(match &info.ct.kind {
            CKind::Dyn | CKind::Queue(_) => {
                if ie.real {
                    to_width(ie, 32)
                } else {
                    self_det(ie)
                }
            }
            CKind::Assoc(AKey::Int { w, s }) => {
                let mut e = to_width(ie, *w);
                e.s = *s;
                e
            }
            // (an integral key for a string-indexed array: its bytes)
            CKind::Assoc(AKey::Str) => super::to_string(ie),
            CKind::Assoc(AKey::Wild) => {
                if ie.real {
                    return err(i.loc, "real key for an associative array");
                }
                self_det(ie)
            }
        })
    }

    /// `c[i]`: element read
    pub(super) fn cont_index(&mut self, sc: &ScopeRef, be: Expr, bt: &Rc<Ty>, i: &ast::Expr) -> R<(Expr, Rc<Ty>)> {
        let info = bt.cont.clone().unwrap();
        let ie = self.cont_key(sc, &be, &info, i)?;
        let e = info.ct.elem_expr(EK::CIdx(Box::new(be), Box::new(ie)));
        Ok((e, info.elem.clone()))
    }

    /// `q[a:b]`: a queue slice
    pub(super) fn cont_slice(&mut self, sc: &ScopeRef, be: Expr, bt: &Rc<Ty>, a: &ast::Expr, b: &ast::Expr, l: Loc) -> R<(Expr, Rc<Ty>)> {
        let info = bt.cont.clone().unwrap();
        if info.ct.is_assoc() {
            return err(l, "slice of an associative array");
        }
        let lo = self.cont_key(sc, &be, &info, a)?;
        let hi = self.cont_key(sc, &be, &info, b)?;
        let t = self.cont_ty(&UD::Queue(None), info.elem.clone(), l)?;
        let mut e = Expr::new(EK::CSlice(Box::new(be), Box::new(lo), Box::new(hi)), 64, false);
        e.ct = t.cont.as_ref().map(|c| c.ct.clone());
        Ok((e, t))
    }

    /// `$` inside a queue index
    pub(super) fn dollar_expr(&mut self, l: Loc) -> R<Expr> {
        match self.dollar.last().cloned() {
            Some(b) => {
                let n = self.cont_size(b);
                Ok(int_expr(EK::Bin(BOp::Sub, Box::new(n), Box::new(Expr::int32(1)))))
            }
            None => err(l, "$ is only allowed in a queue index"),
        }
    }

    /// convert an elaborated value to an element of type `et`
    fn to_elem(&self, e: Expr, et: &Rc<Ty>, l: Loc) -> R<Expr> {
        if et.cont.is_some() {
            if e.ct.is_none() {
                return err(l, "a container element needs a container value");
            }
            return Ok(e);
        }
        if e.ct.is_some() {
            return err(l, "a container used where a value is expected");
        }
        if et.kind == VKind::Real {
            return Ok(to_real(e));
        }
        let mut r = super::elab_str::to_target(e, et.kind == VKind::Str, et.w);
        if et.kind != VKind::Str && et.two {
            let (w, s) = (r.w, r.s);
            r = Expr::new(EK::Sys("$__2state".into(), vec![r]), w, s);
        }
        Ok(r)
    }

    /// a value of element type `et` from source
    fn elem_rhs(&mut self, sc: &ScopeRef, et: &Rc<Ty>, x: &ast::Expr) -> R<Expr> {
        if et.cont.is_some() {
            return self.cont_rhs(sc, et, x);
        }
        let e = self.assign_rhs_ty(sc, et, x)?;
        self.to_elem(e, et, x.loc)
    }

    /// right-hand side of an assignment to a container of type `t`
    pub(super) fn cont_rhs(&mut self, sc: &ScopeRef, t: &Rc<Ty>, rhs: &ast::Expr) -> R<Expr> {
        let rhs = untyped_pattern(rhs);
        let info = t.cont.clone().unwrap();
        let ctp = info.ct.clone();
        let mk = |k: EK| {
            let mut e = Expr::new(k, 64, false);
            e.ct = Some(ctp.clone());
            e
        };
        let l = rhs.loc;
        if let AK::Cast(c, inner) = &rhs.k {
            if let ast::Cast::Type(dt) = &**c {
                let ct = self.resolve_type(sc, dt)?;
                if let Some(ci) = ct.cont.clone() {
                    if self.cont_arg(sc, inner)?.is_none() && self.whole_array(sc, inner)?.is_none() && !ci.ct.is_assoc() {
                        // a bit-stream cast of an integral value to a dynamic
                        // array or queue type (IEEE 1800-2017 6.24.3): its
                        // bits fill the elements from the left
                        let s = self.stream_cont(sc, false, 1, std::slice::from_ref(&**inner), l)?;
                        let e = self.stream_to(s, &ct, l)?;
                        if Rc::ptr_eq(&ci.ct, &info.ct) || (ci.ct.ew == info.ct.ew && ci.ct.econt.is_none() && info.ct.econt.is_none() && !ci.ct.ereal && !info.ct.ereal) {
                            if Rc::ptr_eq(&ci.ct, &info.ct) {
                                return Ok(e);
                            }
                            return Ok(mk(EK::CLit(vec![CItem::Splice(e)])));
                        }
                        return err(l, "a cast to a container type of a different element type");
                    }
                }
            }
        }
        match &rhs.k {
            AK::Stream(left, slice, items) => {
                // the stream as a bit queue, unpacked into the elements of the target
                let n = self.stream_slice(sc, slice)?;
                let e = self.stream_cont(sc, *left, n, items, l)?;
                self.stream_to(e, t, l)
            }
            AK::Pattern(items) => {
                let mut out = Vec::new();
                for it in items {
                    match it {
                        PatItem::Pos(x) => {
                            if info.ct.is_assoc() {
                                return err(l, "associative array pattern needs key:value items");
                            }
                            if let AK::Repl(n, inner) = &x.k {
                                let k = self.const_int(sc, n)?;
                                for _ in 0..k.max(0) {
                                    for y in inner {
                                        out.push(CItem::Elem(self.elem_rhs(sc, &info.elem, y)?));
                                    }
                                }
                                continue;
                            }
                            out.push(CItem::Elem(self.elem_rhs(sc, &info.elem, x)?));
                        }
                        PatItem::Default(x) => {
                            if !info.ct.is_assoc() {
                                return err(l, "default: in a dynamic array / queue pattern is not supported");
                            }
                            out.push(CItem::Default(self.elem_rhs(sc, &info.elem, x)?));
                        }
                        PatItem::Keyed(_, x) | PatItem::Named(_, x) if info.ct.is_assoc() => {
                            let ke = match it {
                                PatItem::Keyed(k, _) => self.cont_key(sc, &Expr::int32(0), &info, k)?,
                                PatItem::Named(n, _) => {
                                    let k = ast::mk(AK::Id(n.clone()), l);
                                    self.cont_key(sc, &Expr::int32(0), &info, &k)?
                                }
                                _ => unreachable!(),
                            };
                            out.push(CItem::Pair(ke, self.elem_rhs(sc, &info.elem, x)?));
                        }
                        _ => return err(l, "unsupported item in a container pattern"),
                    }
                }
                Ok(mk(EK::CLit(out)))
            }
            AK::Concat(parts) => {
                let mut out = Vec::new();
                let arr_elem = info.elem.kind == VKind::Logic && info.elem.cont.is_none() && super::is_arr(&info.elem);
                for p in parts {
                    if matches!(p.k, AK::Pattern(_)) && !info.ct.is_assoc() {
                        out.push(CItem::Elem(self.elem_rhs(sc, &info.elem, p)?));
                        continue;
                    }
                    if arr_elem && matches!(p.k, AK::Id(_) | AK::Member(..) | AK::Index(..) | AK::Scoped(..) | AK::Range(..) | AK::IdxRange(..)) {
                        // an unpacked array item is one element when it has
                        // the shape of the element, else its elements are
                        // spliced in (IEEE 1800-2017 10.10)
                        if let Some(xs) = self.array_items(sc, &info.elem, p)? {
                            out.extend(xs.into_iter().map(CItem::Elem));
                            continue;
                        }
                    }
                    if let Some(v) = self.whole_array(sc, p)? {
                        if self.d.vars[v as usize].udims.len() != 1 {
                            return err(p.loc, "multi-dimensional array in a queue concatenation");
                        }
                        out.push(CItem::Arr(v));
                        continue;
                    }
                    let e = if let Some((e, _)) = self.cont_arg(sc, p)? { e } else { self.expr(sc, p)? };
                    if e.ct.is_some() && info.elem.cont.is_none() {
                        out.push(CItem::Splice(e));
                    } else {
                        if info.ct.is_assoc() {
                            return err(p.loc, "concatenation assigned to an associative array");
                        }
                        out.push(CItem::Elem(self.to_elem(e, &info.elem, p.loc)?));
                    }
                }
                Ok(mk(EK::CLit(out)))
            }
            AK::New(n, src) => {
                if info.ct.is_assoc() || matches!(info.ct.kind, CKind::Queue(_)) {
                    return err(l, "new[] is only allowed for dynamic arrays");
                }
                let ne = self.expr(sc, n)?;
                let ne = if ne.real { to_width(ne, 32) } else { self_det(ne) };
                let se = match src {
                    Some(s) => {
                        let st = self.cont_rhs(sc, t, s)?;
                        Some(Box::new(st))
                    }
                    None => None,
                };
                Ok(mk(EK::CNew(Box::new(ne), se)))
            }
            AK::Id(_) | AK::Scoped(..) | AK::Member(..) | AK::Index(..) | AK::Range(..) | AK::IdxRange(..) if !info.ct.is_assoc() && info.elem.kind == VKind::Logic && info.elem.cont.is_none() && super::is_arr(&info.elem) && self.array_items(sc, &info.elem, rhs)?.is_some() => {
                let xs = self.array_items(sc, &info.elem, rhs)?.unwrap();
                Ok(mk(EK::CLit(xs.into_iter().map(CItem::Elem).collect())))
            }
            AK::Id(_) | AK::Scoped(..) | AK::Member(..) if self.whole_array(sc, rhs)?.is_some() => {
                let v = self.whole_array(sc, rhs)?.unwrap();
                if info.ct.is_assoc() {
                    return err(l, "fixed-size array assigned to an associative array");
                }
                if self.d.vars[v as usize].udims.len() != 1 {
                    return err(l, "multi-dimensional array assigned to a dynamic array / queue");
                }
                Ok(mk(EK::CLit(vec![CItem::Arr(v)])))
            }
            _ => {
                let e = self.expr(sc, rhs)?;
                let ect = match &e.ct {
                    Some(c) => c.clone(),
                    None => return err(l, "a non-container value assigned to a dynamic array, queue or associative array"),
                };
                if ect.is_assoc() != info.ct.is_assoc() {
                    return err(l, "incompatible container assignment");
                }
                if Rc::ptr_eq(&ect, &info.ct) {
                    return Ok(e);
                }
                if ect.econt.is_some() || info.ct.econt.is_some() {
                    // nested containers: keep the handles' structure
                    let mut e = e;
                    e.ct = Some(info.ct.clone());
                    return Ok(e);
                }
                Ok(mk(EK::CLit(vec![CItem::Splice(e)])))
            }
        }
    }

    /// elaborate `obj.m(args) [with (w)]` on a container (or a fixed array)
    pub(super) fn cont_method(&mut self, sc: &ScopeRef, base: Expr, bt: &Rc<Ty>, m: &str, args: &[ast::Expr], with: Option<&ast::Expr>, l: Loc) -> R<Expr> {
        let info = bt.cont.clone().unwrap();
        let ct = info.ct.clone();
        let et = info.elem.clone();
        let is_assoc = ct.is_assoc();
        let is_queue = matches!(ct.kind, CKind::Queue(_));
        let cm = match m {
            "size" => CM::Size,
            "num" if is_assoc => CM::Size,
            "delete" => CM::Delete,
            "insert" if is_queue => CM::Insert,
            "push_back" if is_queue => CM::PushBack,
            "push_front" if is_queue => CM::PushFront,
            "pop_back" if is_queue => CM::PopBack,
            "pop_front" if is_queue => CM::PopFront,
            "exists" if is_assoc => CM::Exists,
            "first" if is_assoc => CM::First,
            "last" if is_assoc => CM::Last,
            "next" if is_assoc => CM::Next,
            "prev" if is_assoc => CM::Prev,
            "find" => CM::Find,
            "find_index" => CM::FindIndex,
            "find_first" => CM::FindFirst,
            "find_first_index" => CM::FindFirstIndex,
            "find_last" => CM::FindLast,
            "find_last_index" => CM::FindLastIndex,
            "min" => CM::Min,
            "max" => CM::Max,
            "unique" => CM::Unique,
            "unique_index" => CM::UniqueIndex,
            "reverse" if !is_assoc => CM::Reverse,
            "sort" if !is_assoc => CM::Sort,
            "rsort" if !is_assoc => CM::Rsort,
            "shuffle" if !is_assoc => CM::Shuffle,
            "sum" => CM::Sum,
            "product" => CM::Product,
            "and" => CM::And,
            "or" => CM::Or,
            "xor" => CM::Xor,
            "map" => CM::Map,
            _ => return err(l, format!("unsupported method {} for this array type", m)),
        };
        let fixed = matches!(&base.k, EK::CLit(_));
        if let (true, CM::Size, EK::CLit(items)) = (fixed, cm, &base.k) {
            if let [CItem::Arr(v)] = items.as_slice() {
                return Ok(Expr::int32(self.d.vars[*v as usize].elems() as i64));
            }
        }
        if fixed && matches!(cm, CM::Delete | CM::Size) {
            return err(l, format!("method {} on a fixed-size array", m));
        }
        // elements that are containers: no ordering among them, so the
        // methods that compare elements need a with clause (7.12)
        let cmp_with = matches!(cm, CM::Sort | CM::Rsort | CM::Find | CM::FindIndex | CM::FindFirst | CM::FindFirstIndex | CM::FindLast | CM::FindLastIndex | CM::Min | CM::Max | CM::Unique | CM::UniqueIndex | CM::Sum | CM::Product | CM::And | CM::Or | CM::Xor);
        if et.cont.is_some() && cmp_with && with.is_none() && !matches!(cm, CM::Find | CM::FindIndex | CM::FindFirst | CM::FindFirstIndex | CM::FindLast | CM::FindLastIndex) {
            return err(l, format!("method {} on an array of containers needs a with clause", m));
        }
        if et.cont.is_some() && !cmp_with && !matches!(cm, CM::Size | CM::Delete | CM::Insert | CM::PushBack | CM::PushFront | CM::PopBack | CM::PopFront | CM::Exists | CM::First | CM::Last | CM::Next | CM::Prev | CM::Reverse | CM::Shuffle) {
            return err(l, format!("method {} on an array of containers is not supported", m));
        }
        let locator = matches!(cm, CM::Find | CM::FindIndex | CM::FindFirst | CM::FindFirstIndex | CM::FindLast | CM::FindLastIndex);
        let with_ok = locator || cm == CM::Map || matches!(cm, CM::Min | CM::Max | CM::Unique | CM::UniqueIndex | CM::Sort | CM::Rsort | CM::Sum | CM::Product | CM::And | CM::Or | CM::Xor);
        if with.is_some() && !with_ok {
            return err(l, format!("method {} does not take a with clause", m));
        }
        if (locator || cm == CM::Map) && with.is_none() {
            return err(l, format!("{} needs a with clause", m));
        }
        let key_ty: Rc<Ty> = match (&ct.kind, &info.key) {
            (CKind::Assoc(_), Some(k)) => k.clone(),
            (CKind::Assoc(_), None) => Rc::new(Ty::bits(64, true, true)),
            _ => int_ty(),
        };
        // arguments
        let mut a = Vec::new();
        let mut out = None;
        let nargs = |n: usize| -> R<()> {
            if args.len() != n {
                return err(l, format!("{} takes {} argument(s)", m, n));
            }
            Ok(())
        };
        let mut iter_name = "item".to_string();
        let mut index_name = "index".to_string();
        match cm {
            CM::Delete => {
                if args.len() > 1 {
                    return err(l, "delete takes at most one argument");
                }
                if let Some(k) = args.first() {
                    a.push(self.cont_key(sc, &base, &info, k)?);
                }
            }
            CM::Insert => {
                nargs(2)?;
                a.push(self.cont_key(sc, &base, &info, &args[0])?);
                a.push(self.elem_rhs(sc, &et, &args[1])?);
            }
            CM::PushBack | CM::PushFront => {
                nargs(1)?;
                a.push(self.elem_rhs(sc, &et, &args[0])?);
            }
            CM::Exists => {
                nargs(1)?;
                a.push(self.cont_key(sc, &base, &info, &args[0])?);
            }
            CM::First | CM::Last | CM::Next | CM::Prev => {
                nargs(1)?;
                let (lv, _) = self.lval(sc, &args[0])?;
                if matches!(cm, CM::Next | CM::Prev) {
                    a.push(self.cont_key(sc, &base, &info, &args[0])?);
                }
                out = Some(lv);
            }
            CM::Size | CM::PopBack | CM::PopFront | CM::Reverse | CM::Shuffle => nargs(0)?,
            _ => {
                // optional iterator name
                match args {
                    [] => {}
                    [x] => match &x.k {
                        AK::Id(n) => iter_name = n.clone(),
                        _ => return err(l, "iterator argument must be a name"),
                    },
                    // (the name of the index method, IEEE 1800-2023 7.12.4)
                    [ast::Expr { k: AK::Id(n), .. }, ast::Expr { k: AK::Id(i), .. }] => {
                        iter_name = n.clone();
                        index_name = i.clone();
                    }
                    [_, _] => return err(l, "iterator arguments must be names"),
                    _ => return err(l, format!("too many arguments to {}", m)),
                }
            }
        }
        let wc = match with {
            Some(w) => {
                let wsc = new_scope(Some(sc), &sc.borrow().path.clone());
                let iv = self.make_var(&wsc, &format!("{}$it{}", iter_name, self.tmp_count), &et, vec![], false, l);
                self.tmp_count += 1;
                wsc.borrow_mut().tbl.insert(iter_name.clone(), Sym::Var(iv));
                let xv = self.make_var(&wsc, &format!("{}$ix{}", iter_name, self.tmp_count), &key_ty, vec![], false, l);
                wsc.borrow_mut().tbl.insert(format!("{}.{}", iter_name, index_name), Sym::Var(xv));
                let we = self.expr(&wsc, w)?;
                if we.ct.is_some() {
                    return err(w.loc, "with expression cannot be a container");
                }
                let we = if we.real { we } else { self_det(we) };
                Some((iv, xv, we))
            }
            None => None,
        };
        // result type
        let elem_val = |k: EK| -> Expr { ct.elem_expr(k) };
        let k_mk = |c: CCall| EK::CCall(Box::new(c));
        let call = CCall { m: cm, base, args: a, out, with: wc };
        Ok(match cm {
            CM::Size | CM::Exists | CM::First | CM::Last | CM::Next | CM::Prev => int_expr(k_mk(call)),
            CM::Delete | CM::Insert | CM::PushBack | CM::PushFront | CM::Reverse | CM::Sort | CM::Rsort | CM::Shuffle => Expr::new(k_mk(call), 1, false),
            CM::PopBack | CM::PopFront => elem_val(k_mk(call)),
            CM::Find | CM::FindFirst | CM::FindLast | CM::Min | CM::Max | CM::Unique => {
                let t = self.cont_ty(&UD::Queue(None), et.clone(), l)?;
                let mut e = Expr::new(k_mk(call), 64, false);
                e.ct = t.cont.as_ref().map(|c| c.ct.clone());
                e
            }
            CM::FindIndex | CM::FindFirstIndex | CM::FindLastIndex | CM::UniqueIndex => {
                let t = self.cont_ty(&UD::Queue(None), key_ty.clone(), l)?;
                let mut e = Expr::new(k_mk(call), 64, false);
                e.ct = t.cont.as_ref().map(|c| c.ct.clone());
                e
            }
            CM::Map => {
                // an array of the values of the with expression, with the
                // indices of the operand
                let vt = self.expr_ty(&call.with.as_ref().unwrap().2);
                let ud = if is_assoc { UD::Assoc(info.key.clone()) } else { UD::Queue(None) };
                let t = self.cont_ty(&ud, vt, l)?;
                let mut e = Expr::new(k_mk(call), 64, false);
                e.ct = t.cont.as_ref().map(|c| c.ct.clone());
                e
            }
            CM::Sum | CM::Product | CM::And | CM::Or | CM::Xor => {
                let (w, s, real) = match &call.with {
                    Some((_, _, we)) => (we.w, we.s, we.real),
                    None => (ct.ew, ct.es, ct.ereal),
                };
                if et.kind == VKind::Str && call.with.is_none() {
                    return err(l, format!("{} of a string array", m));
                }
                let mut e = Expr::new(k_mk(call), w, s);
                e.real = real;
                e
            }
        })
    }

    /// `x++`, `--x`, ... as an expression
    pub(super) fn incdec_expr(&mut self, sc: &ScopeRef, a: &ast::Expr, op: &str, prefix: bool, l: Loc) -> R<Expr> {
        let (lv, t) = self.lval(sc, a)?;
        if t.cont.is_some() {
            return err(l, format!("{} on a container", op));
        }
        let cur = self.expr(sc, a)?;
        let bop = if op == "++" { BOp::Add } else { BOp::Sub };
        let (new, old) = if t.kind == VKind::Real {
            let one = {
                let mut x = Expr::konst(64, true, V::N(1f64.to_bits(), 0));
                x.real = true;
                x
            };
            let mut n = Expr::new(EK::Bin(bop, Box::new(cur.clone()), Box::new(one)), 64, true);
            n.real = true;
            (n, cur)
        } else {
            let cur = self_det(cur);
            let w = cur.w;
            let s = cur.s;
            let n = Expr::new(EK::Bin(bop, Box::new(cur.clone()), Box::new(Expr::konst(w, s, V::from_u64(w, 1)))), w, s);
            let n = to_width(n, t.w);
            let n = if self.lv_two_state(&lv) {
                let (w, s) = (n.w, n.s);
                Expr::new(EK::Sys("$__2state".into(), vec![n]), w, s)
            } else {
                n
            };
            (n, cur)
        };
        let (w, s, real) = (t.w, t.s, t.kind == VKind::Real);
        let mut e = Expr::new(EK::AssignE(Box::new(lv), Box::new(new), if prefix { None } else { Some(Box::new(old)) }), w, s);
        e.real = real;
        Ok(e)
    }

    /// slice size of a streaming operator
    fn stream_slice(&mut self, sc: &ScopeRef, s: &Option<Box<ast::Expr>>) -> R<u32> {
        Ok(match s {
            None => 1,
            Some(x) => {
                let tw = match &x.k {
                    AK::Type(dt) => Some(self.resolve_type(sc, dt)?.w),
                    AK::Id(n) => match lookup(sc, n) {
                        Some(Sym::Type(t)) => Some(t.w),
                        _ => None,
                    },
                    _ => None,
                };
                match tw {
                    Some(w) => w,
                    None => {
                        let n = self.const_int(sc, x)?;
                        if n <= 0 {
                            return err(x.loc, "streaming slice size must be positive");
                        }
                        n as u32
                    }
                }
            }
        })
    }

    /// does a streaming concatenation contain unpacked arrays, queues or
    /// dynamic arrays (a stream of a size known only at run time)
    fn stream_has_cont(&mut self, sc: &ScopeRef, items: &[ast::Expr]) -> R<bool> {
        for x in items {
            if let AK::Stream(_, _, inner) = &x.k {
                if self.stream_has_cont(sc, inner)? {
                    return Ok(true);
                }
                continue;
            }
            if let AK::Cast(c, _) = &x.k {
                if let ast::Cast::Type(dt) = &**c {
                    if self.resolve_type(sc, dt)?.cont.is_some() {
                        return Ok(true);
                    }
                }
                continue;
            }
            if self.cont_arg(sc, x)?.is_some() || self.whole_array(sc, x)?.is_some() || self.holds_conts(sc, x)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// a stream of containers: `$__cpack(left, slice, items...)`, a queue of bits
    fn stream_cont(&mut self, sc: &ScopeRef, left: bool, n: u32, items: &[ast::Expr], l: Loc) -> R<Expr> {
        let items = &self.stream_expand(sc, items)?[..];
        let items = &self.stream_pack_items(sc, items)?[..];
        let mut its = vec![Expr::int32(left as i64), Expr::int32(n as i64)];
        for x in items {
            if let Some((ce, _)) = self.cont_arg(sc, x)? {
                if ce.ct.as_ref().map_or(false, |c| c.econt.is_some() || c.ecls.is_some() || c.ereal || c.edeep) {
                    return err(x.loc, "streaming of containers of containers, class handles, reals or structs holding containers is not supported");
                }
                its.push(ce);
            } else if let Some(v) = self.whole_array(sc, x)? {
                its.push(self.fixed_stream_item(v, x.loc)?);
            } else {
                let e = self.expr(sc, x)?;
                if e.real {
                    return err(x.loc, "streaming of a real value");
                }
                its.push(if e.st || e.ct.is_some() { e } else { self_det(e) });
            }
        }
        let mut e = Expr::new(EK::Sys("$__cpack".into(), its), 64, false);
        e.ct = Some(bit_queue_ct());
        let _ = l;
        Ok(e)
    }

    /// convert a stream of containers to a value of type `t`
    pub(super) fn stream_to(&mut self, e: Expr, t: &Rc<Ty>, l: Loc) -> R<Expr> {
        if t.has_conts() {
            return err(l, "streaming into a struct holding a dynamic array, queue or associative array is not supported");
        }
        if let Some(info) = &t.cont {
            if info.ct.econt.is_some() || info.ct.ecls.is_some() || info.ct.ereal || info.ct.is_assoc() || info.ct.edeep {
                return err(l, "streaming into this kind of container is not supported");
            }
            let mut x = Expr::new(EK::Sys("$__cunpack".into(), vec![e]), 64, false);
            x.ct = Some(info.ct.clone());
            return Ok(x);
        }
        if t.cls.is_some() || t.kind == VKind::Real {
            return err(l, "a stream assigned to a class handle or real");
        }
        let mut x = Expr::new(EK::Sys(if t.kind == VKind::Str { "$__cpack_str" } else { "$__cpack_val" }.into(), vec![e]), t.w, false);
        x.st = t.kind == VKind::Str;
        Ok(x)
    }

    /// assign the elements of the one-dimensional fixed-size array `v`
    /// from the bits of `s` (a packed value or a stream of bits), the
    /// left element from the leftmost bits; a narrower stream is padded
    /// on the right
    pub(super) fn fixed_from_bits(&mut self, sc: &ScopeRef, v: VarId, s: Expr, nb: bool, l: Loc) -> R<Stmt> {
        let var = self.d.vars[v as usize].clone();
        let et = self.var_ty[v as usize].clone();
        if et.kind == VKind::Real || et.kind == VKind::Str || et.cls.is_some() || et.cont.is_some() {
            return err(l, "streaming into an array of this element type is not supported");
        }
        let n = var.elems() as u32;
        let tw = n * var.w;
        let s = if s.ct.is_some() {
            self.stream_to(s, &Rc::new(Ty::bits(tw, false, false)), l)?
        } else if s.w > tw {
            return err(l, format!("stream of {} bits is wider than the {}-bit target", s.w, tw));
        } else {
            left_justify(s, tw)
        };
        // evaluate the stream once into a temporary
        self.tmp_count += 1;
        let tmp = self.make_var(sc, &format!("$tmp{}", self.tmp_count), &Rc::new(Ty::bits(tw, false, false)), vec![], false, l);
        let mut stmts = vec![Stmt::Assign(LV::Var(tmp), s)];
        // the elements in row-major order, the left index of each dimension first
        for (k, ix) in all_indices(&var.udims).into_iter().enumerate() {
            let k = k as u32;
            let src = Expr::new(EK::Slice { base: Box::new(Expr::new(EK::Var(tmp), tw, false)), idx: None, mul: 0, c: (tw - (k + 1) * var.w) as i64 }, var.w, false);
            let lv = LV::Elem(v, ix.iter().map(|i| Expr::int32(*i)).collect());
            stmts.push(if nb { Stmt::Nba(lv, src, None) } else { Stmt::Assign(lv, src) });
        }
        Ok(Stmt::Block(None, stmts))
    }

    /// a whole fixed-size array streamed: a container of its elements (one
    /// dimension), or the concatenation of its integral elements in
    /// row-major order (several dimensions)
    pub(super) fn fixed_stream_item(&mut self, v: VarId, l: Loc) -> R<Expr> {
        let var = self.d.vars[v as usize].clone();
        if var.udims.len() == 1 {
            return Ok(self.fixed_as_cont(v, l)?.0);
        }
        let et = self.var_ty[v as usize].clone();
        if et.kind != VKind::Logic || et.cls.is_some() || et.cont.is_some() {
            return err(l, "streaming of a multi-dimensional array of this element type is not supported");
        }
        let parts: Vec<Expr> = all_indices(&var.udims)
            .into_iter()
            .map(|ix| {
                let (mut e, _) = self.var_expr(v);
                e.k = EK::Elem(v, ix.iter().map(|i| Expr::int32(*i)).collect());
                e.s = false;
                e
            })
            .collect();
        let w = var.w * parts.len() as u32;
        Ok(Expr::new(EK::Concat(parts), w, false))
    }

    /// the right-hand side of an assignment to a stream: a whole
    /// fixed-size array is streamed as its elements
    fn stream_rhs(&mut self, sc: &ScopeRef, rhs: &ast::Expr) -> R<Expr> {
        if let Some(v) = self.whole_array(sc, rhs)? {
            return self.fixed_stream_item(v, rhs.loc);
        }
        self.expr(sc, rhs)
    }

    /// the items of a stream that is packed: `x with [range]` is the slice
    /// of `x` given by the range (11.4.14.4)
    fn stream_pack_items(&mut self, sc: &ScopeRef, items: &[ast::Expr]) -> R<Vec<ast::Expr>> {
        let mut out = Vec::new();
        for x in items {
            out.push(match &x.k {
                AK::With(b, r) if matches!(r.k, AK::Range(..) | AK::IdxRange(..)) => self.with_slice(sc, b, r)?,
                _ => x.clone(),
            });
        }
        Ok(out)
    }

    /// the slice `b[range]` of a `b with [range]` stream item: an indexed
    /// part-select of a container is written as a range
    fn with_slice(&mut self, sc: &ScopeRef, b: &ast::Expr, r: &ast::Expr) -> R<ast::Expr> {
        if let AK::IdxRange(_, a, w, up) = &r.k {
            if self.cont_arg(sc, b)?.is_some() {
                let one = ast::mk(AK::Num(crate::parser::parse_number(r.loc, "1").unwrap()), r.loc);
                let span = ast::mk(AK::Binop("-", w.clone(), Box::new(one)), r.loc);
                let (lo, hi) = if *up {
                    ((**a).clone(), ast::mk(AK::Binop("+", a.clone(), Box::new(span)), r.loc))
                } else {
                    (ast::mk(AK::Binop("-", a.clone(), Box::new(span)), r.loc), (**a).clone())
                };
                return Ok(ast::mk(AK::Range(Box::new(b.clone()), Box::new(lo), Box::new(hi)), r.loc));
            }
        }
        Ok(r.clone())
    }

    /// `{<< N {a, b}}` / `{>> {a, b}}` as a value
    pub(super) fn stream_expr(&mut self, sc: &ScopeRef, left: bool, slice: &Option<Box<ast::Expr>>, items: &[ast::Expr], l: Loc) -> R<Expr> {
        let items = &self.stream_expand(sc, items)?[..];
        let items = &self.stream_pack_items(sc, items)?[..];
        let n = self.stream_slice(sc, slice)?;
        if self.stream_has_cont(sc, items)? {
            return self.stream_cont(sc, left, n, items, l);
        }
        let mut ps = Vec::new();
        for x in items {
            let e = self.expr(sc, x)?;
            if e.real {
                return err(x.loc, "streaming of a real value");
            }
            ps.push(self_det(e));
        }
        let w: u32 = ps.iter().map(|p| p.w).sum();
        if w == 0 {
            return err(l, "empty streaming concatenation");
        }
        let cat = Expr::new(EK::Concat(ps), w, false);
        if !left || n >= w {
            return Ok(cat);
        }
        Ok(Expr::new(EK::Sys("$__stream".into(), vec![cat, Expr::int32(n as i64)]), w, false))
    }

    /// `{<< N {a, b}} = rhs` / `{>> {a, b}} = rhs`
    pub(super) fn stream_assign(&mut self, sc: &ScopeRef, left: bool, slice: &Option<Box<ast::Expr>>, items: &[ast::Expr], rhs: &ast::Expr, nb: bool, l: Loc) -> R<Stmt> {
        let items = &self.stream_expand(sc, items)?[..];
        let rhs = &self.stream_expand_rhs(sc, rhs)?;
        let n = self.stream_slice(sc, slice)?;
        if items.iter().any(|x| matches!(x.k, AK::With(..))) || (items.len() > 1 && self.stream_has_cont(sc, items)?) {
            if nb {
                return err(l, "nonblocking assignment to a stream of several targets including an unpacked array");
            }
            return self.stream_unpack_seq(sc, left, n, items, rhs, l);
        }
        if self.stream_has_cont(sc, items)? {
            // a single container target takes the whole stream
            if let [x] = items {
                if let Some(v) = self.whole_array(sc, x)? {
                    // `{<< N {fixed_array}} = rhs`: the leftmost bits of
                    // the rhs, reordered by the stream
                    let tw = self.d.vars[v as usize].elems() as u32 * self.d.vars[v as usize].w;
                    let r = self.stream_rhs(sc, rhs)?;
                    if r.real {
                        return err(rhs.loc, "streaming of a real value");
                    }
                    let r = if r.ct.is_some() {
                        let mut pk = Expr::new(EK::Sys("$__cpack".into(), vec![Expr::int32(left as i64), Expr::int32(n as i64), r]), 64, false);
                        pk.ct = Some(bit_queue_ct());
                        pk
                    } else {
                        if r.w < tw {
                            return err(rhs.loc, format!("a {}-bit value streamed into a {}-bit target", r.w, tw));
                        }
                        let r = left_justify(self_det(r), tw);
                        if left && n < tw {
                            Expr::new(EK::Sys("$__stream".into(), vec![r, Expr::int32(n as i64)]), tw, false)
                        } else {
                            r
                        }
                    };
                    return self.fixed_from_bits(sc, v, r, nb, l);
                }
            }
            let (lv, t) = match items {
                [x] => self.lval(sc, x)?,
                _ => return err(l, "streaming into several targets including a dynamic array or queue is not supported"),
            };
            if t.cont.is_none() || nb {
                return err(l, "unsupported streaming target");
            }
            let r = self.stream_rhs(sc, rhs)?;
            if r.real {
                return err(rhs.loc, "streaming of a real value");
            }
            let r = if r.st || r.ct.is_some() { r } else { self_det(r) };
            let mut pk = Expr::new(EK::Sys("$__cpack".into(), vec![Expr::int32(left as i64), Expr::int32(n as i64), r]), 64, false);
            pk.ct = Some(bit_queue_ct());
            let x = self.stream_to(pk, &t, l)?;
            return Ok(Stmt::Assign(lv, x));
        }
        let cat = ast::mk(AK::Concat(items.to_vec()), l);
        self.stream_lv = true;
        let r = self.lval(sc, &cat);
        self.stream_lv = false;
        let (lv, t) = r?;
        let tw = t.w;
        let r = self.stream_rhs(sc, rhs)?;
        if r.ct.is_some() && !nb {
            // the bits of the container, reordered by the stream, fill the targets from the left
            let mut pk = Expr::new(EK::Sys("$__cpack".into(), vec![Expr::int32(left as i64), Expr::int32(n as i64), r]), 64, false);
            pk.ct = Some(bit_queue_ct());
            let x = self.stream_to(pk, &Rc::new(Ty::bits(tw, false, false)), l)?;
            return Ok(Stmt::Assign(lv, x));
        }
        if r.ct.is_some() || r.real {
            return err(rhs.loc, "streaming from a container or real value is not supported");
        }
        let r = self_det(r);
        let r = left_justify(r, tw);
        let r = if left && n < tw { Expr::new(EK::Sys("$__unstream".into(), vec![r, Expr::int32(n as i64)]), tw, false) } else { r };
        Ok(if nb { Stmt::Nba(lv, r, None) } else { Stmt::Assign(lv, r) })
    }

    /// `{<< N {a, b, ...}} = rhs` where the targets include unpacked arrays
    /// (dynamic arrays, queues, fixed-size arrays) or `with [range]` items
    /// (11.4.14.4): the bits of the rhs, reordered by the stream, are put in
    /// a queue of bits and the targets take them from the left one after
    /// the other. A dynamic array or queue without a range takes all the
    /// bits left except those of the fixed-size targets after it (the
    /// first one only; the others are left empty). A range is evaluated
    /// just before its target is unpacked, so it can use the values of the
    /// targets before it.
    fn stream_unpack_seq(&mut self, sc: &ScopeRef, left: bool, n: u32, items: &[ast::Expr], rhs: &ast::Expr, l: Loc) -> R<Stmt> {
        let r = self.stream_rhs(sc, rhs)?;
        if r.real {
            return err(rhs.loc, "streaming of a real value");
        }
        let r = if r.st || r.ct.is_some() { r } else { self_det(r) };
        let mut pk = Expr::new(EK::Sys("$__cpack".into(), vec![Expr::int32(left as i64), Expr::int32(n as i64), r]), 64, false);
        pk.ct = Some(bit_queue_ct());
        let bsc = new_scope(Some(sc), &sc.borrow().path.clone());
        let qt = self.cont_ty(&UD::Queue(None), Rc::new(Ty::bits(1, false, false)), l)?;
        let qv = self.tmp_var(&bsc, "$sq", &qt, l);
        let qn = format!("$sq{}", self.tmp_count);
        bsc.borrow_mut().tbl.insert(qn.clone(), Sym::Var(qv));
        let pv = self.tmp_var(&bsc, "$sp", &int_ty(), l);
        let pn = format!("$sp{}", self.tmp_count);
        bsc.borrow_mut().tbl.insert(pn.clone(), Sym::Var(pv));
        let mut out = vec![Stmt::Assign(LV::Var(qv), pk), Stmt::Assign(LV::Var(pv), Expr::int32(0))];
        // the targets: (item, element width if an unpacked array, fixed
        // width in bits if known at elaboration)
        enum Tg {
            Packed(u32),
            Fixed(u32, u32),
            Cont(u32),
        }
        let mut tgs = Vec::new();
        for x in items {
            let base = match &x.k {
                AK::With(b, _) => &**b,
                _ => x,
            };
            let k = if let Some((_, t)) = self.cont_arg(sc, base)? {
                let ct = t.cont.as_ref().unwrap().ct.clone();
                if ct.is_assoc() || ct.econt.is_some() || ct.ecls.is_some() || ct.ereal || ct.edeep {
                    return err(x.loc, "streaming into this kind of container is not supported");
                }
                Tg::Cont(if ct.est { 8 } else { ct.ew.max(1) })
            } else if let Some(v) = self.whole_array(sc, base)? {
                let var = &self.d.vars[v as usize];
                // the elements of the first dimension (sub-arrays of a
                // multi-dimensional array)
                let n0 = dim_len(var.udims[0]) as u32;
                Tg::Fixed(var.w * (var.elems() as u32 / n0.max(1)), n0)
            } else {
                if matches!(x.k, AK::With(..)) {
                    return err(x.loc, "`with [range]` needs an unpacked array");
                }
                let (_, t) = self.lval(sc, x)?;
                if t.kind == VKind::Real || t.cls.is_some() || t.cont.is_some() {
                    return err(x.loc, "unsupported streaming target");
                }
                Tg::Packed(t.w)
            };
            tgs.push(k);
        }
        let num = |i: i64| ast::mk(AK::Num(crate::parser::parse_number(l, &i.to_string()).unwrap()), l);
        let id = |n: &str| ast::mk(AK::Id(n.to_string()), l);
        let bin = |op: &'static str, a: ast::Expr, b: ast::Expr| ast::mk(AK::Binop(op, Box::new(a), Box::new(b)), l);
        let st = |s: SK| ast::Stmt { s, loc: l };
        // `{>> {target}} = q[p : p + bits - 1]; p += bits;`
        let take = |target: ast::Expr, bits: ast::Expr| -> Vec<ast::Stmt> {
            let hi = bin("-", bin("+", id(&pn), bits.clone()), num(1));
            let src = ast::mk(AK::Range(Box::new(id(&qn)), Box::new(id(&pn)), Box::new(hi)), l);
            let lhs = ast::mk(AK::Stream(false, None, vec![target]), l);
            vec![st(SK::Assign(lhs, src, false, None)), st(SK::OpAssign(id(&pn), "+", bits))]
        };
        let mut greedy_done = false;
        for (i, (x, k)) in items.iter().zip(&tgs).enumerate() {
            // the bits of the fixed-size targets after this one
            let after: u32 = tgs[i + 1..]
                .iter()
                .zip(&items[i + 1..])
                .map(|(t, y)| match (t, &y.k) {
                    (Tg::Packed(w), _) => *w,
                    (Tg::Fixed(w, n), k2) if !matches!(k2, AK::With(..)) => w * n,
                    _ => 0,
                })
                .sum();
            let stmts: Vec<ast::Stmt> = match (k, &x.k) {
                (Tg::Packed(w), _) => take(x.clone(), num(*w as i64)),
                (Tg::Fixed(w, _) | Tg::Cont(w), AK::With(b, r)) => {
                    // the range: low index and number of elements
                    let (lo, cnt) = match &r.k {
                        AK::Range(_, a, z) => ((**a).clone(), bin("+", bin("-", (**z).clone(), (**a).clone()), num(1))),
                        AK::IdxRange(_, a, wd, true) => ((**a).clone(), (**wd).clone()),
                        AK::IdxRange(_, a, wd, false) => (bin("+", bin("-", (**a).clone(), (**wd).clone()), num(1)), (**wd).clone()),
                        _ => return err(r.loc, "bad range of a `with` stream item"),
                    };
                    match k {
                        Tg::Cont(_) if matches!(&lo.k, AK::Num(nn) if nn.a.bits() == 0 && nn.b.bits() == 0) => {
                            // the container takes exactly the elements of the range
                            take((**b).clone(), bin("*", cnt, num(*w as i64)))
                        }
                        Tg::Cont(_) => {
                            // the container is resized to end with the range
                            // (elements before it are kept), then its
                            // elements in the range are unpacked one by one
                            let (_, ct) = self.cont_arg(sc, b)?.unwrap();
                            let info = ct.cont.clone().unwrap();
                            let tmp = |me: &mut Self, pre: &str, t: &Rc<Ty>| {
                                me.tmp_count += 1;
                                let n = format!("{}{}", pre, me.tmp_count);
                                let v = me.make_var(&bsc, &n, t, vec![], false, l);
                                bsc.borrow_mut().tbl.insert(n.clone(), Sym::Var(v));
                                n
                            };
                            let (lon, cn, kn) = (tmp(self, "$slo", &int_ty()), tmp(self, "$scnt", &int_ty()), tmp(self, "$sk", &int_ty()));
                            let size = || ast::mk(AK::MethodCall(b.clone(), "size".into(), vec![]), l);
                            let end = bin("+", id(&lon), id(&cn));
                            let mut v = vec![st(SK::Assign(id(&lon), lo, false, None)), st(SK::Assign(id(&cn), cnt, false, None))];
                            if matches!(info.ct.kind, CKind::Dyn) {
                                let nw = ast::mk(AK::New(Box::new(end.clone()), Some(b.clone())), l);
                                v.push(st(SK::Assign((**b).clone(), nw, false, None)));
                            } else {
                                let en = tmp(self, "$sel", &info.elem);
                                v.push(st(SK::While(bin(">", size(), end.clone()), Box::new(st(SK::MethodCall((**b).clone(), "pop_back".into(), vec![]))))));
                                v.push(st(SK::While(bin("<", size(), end.clone()), Box::new(st(SK::MethodCall((**b).clone(), "push_back".into(), vec![id(&en)]))))));
                            }
                            let el = ast::mk(AK::Index(b.clone(), Box::new(bin("+", id(&lon), id(&kn)))), l);
                            let body = st(SK::Block(None, vec![], take(el, num(*w as i64))));
                            let init = st(SK::Assign(id(&kn), num(0), false, None));
                            let step = st(SK::IncDec(id(&kn), "++"));
                            v.push(st(SK::For(vec![init], Some(bin("<", id(&kn), id(&cn))), vec![step], Box::new(body))));
                            v
                        }
                        _ => {
                            // element by element: b[lo + k] for k < cnt
                            self.tmp_count += 1;
                            let kn = format!("$sk{}", self.tmp_count);
                            let kv = self.make_var(&bsc, &kn, &int_ty(), vec![], false, l);
                            bsc.borrow_mut().tbl.insert(kn.clone(), Sym::Var(kv));
                            let mut el = ast::mk(AK::Index(b.clone(), Box::new(bin("+", lo, id(&kn)))), l);
                            // a sub-array of a multi-dimensional array: its
                            // elements from the left index of each dimension
                            let (inner, ew) = match self.whole_array(sc, b)? {
                                Some(v) => (self.d.vars[v as usize].udims[1..].to_vec(), self.d.vars[v as usize].w),
                                None => (vec![], *w),
                            };
                            let mut loops = Vec::new();
                            for (a, z) in inner {
                                self.tmp_count += 1;
                                let jn = format!("$sj{}", self.tmp_count);
                                let jv = self.make_var(&bsc, &jn, &int_ty(), vec![], false, l);
                                bsc.borrow_mut().tbl.insert(jn.clone(), Sym::Var(jv));
                                el = ast::mk(AK::Index(Box::new(el), Box::new(id(&jn))), l);
                                loops.push((jn, a, z));
                            }
                            let mut body = st(SK::Block(None, vec![], take(el, num(ew as i64))));
                            for (jn, a, z) in loops.into_iter().rev() {
                                let init = st(SK::Assign(id(&jn), num(a), false, None));
                                let (cmp, inc) = if a <= z { ("<=", "++") } else { (">=", "--") };
                                let step = st(SK::IncDec(id(&jn), inc));
                                body = st(SK::For(vec![init], Some(bin(cmp, id(&jn), num(z))), vec![step], Box::new(body)));
                            }
                            let init = st(SK::Assign(id(&kn), num(0), false, None));
                            let step = st(SK::IncDec(id(&kn), "++"));
                            vec![st(SK::For(vec![init], Some(bin("<", id(&kn), cnt)), vec![step], Box::new(body)))]
                        }
                    }
                }
                (Tg::Fixed(w, n), _) => take(x.clone(), num((*w * *n) as i64)),
                (Tg::Cont(w), _) => {
                    // all the bits left but those of the fixed-size targets
                    // after it, in whole elements; later ones get none
                    let bits = if greedy_done {
                        num(0)
                    } else {
                        greedy_done = true;
                        let size = ast::mk(AK::MethodCall(Box::new(id(&qn)), "size".into(), vec![]), l);
                        let avail = bin("-", bin("-", size, id(&pn)), num(after as i64));
                        let avail = ast::mk(AK::Cond(Box::new(bin("<", avail.clone(), num(0))), Box::new(num(0)), Box::new(avail)), l);
                        bin("*", bin("/", avail, num(*w as i64)), num(*w as i64))
                    };
                    take(x.clone(), bits)
                }
            };
            for s in stmts {
                out.push(self.stmt(&bsc, &s)?);
            }
        }
        Ok(Stmt::Line(l, Box::new(Stmt::Block(None, out))))
    }

    /// foreach over a container (one loop variable)
    pub(super) fn cont_foreach(&mut self, sc: &ScopeRef, be: Expr, bt: &Rc<Ty>, vars: &[Option<String>], body: &ast::Stmt, l: Loc) -> R<Stmt> {
        let info = bt.cont.clone().unwrap();
        if vars.len() > 1 && vars[1..].iter().any(|v| v.is_some()) {
            return err(l, "foreach with more than one loop variable over a dynamic array/queue/associative array is not supported");
        }
        let bsc = new_scope(Some(sc), &sc.borrow().path.clone());
        let key_ty: Rc<Ty> = match (&info.ct.kind, &info.key) {
            (CKind::Assoc(_), Some(k)) => k.clone(),
            (CKind::Assoc(_), None) => Rc::new(Ty::bits(64, true, true)),
            _ => int_ty(),
        };
        self.tmp_count += 1;
        let name = match vars.first().cloned().flatten() {
            Some(n) => n,
            None => format!("$fe{}", self.tmp_count),
        };
        let kv = self.make_var(&bsc, &name, &key_ty, vec![], false, l);
        self.declare(&bsc, &name, Sym::Var(kv), l)?;
        let s = self.stmt(&bsc, body)?;
        let (ke, _) = self.var_expr(kv);
        let st = if info.ct.is_assoc() {
            let first = int_expr(EK::CCall(Box::new(CCall { m: CM::First, base: be.clone(), args: vec![], out: Some(LV::Var(kv)), with: None })));
            let next = int_expr(EK::CCall(Box::new(CCall { m: CM::Next, base: be, args: vec![ke], out: Some(LV::Var(kv)), with: None })));
            Stmt::If(first, Box::new(Stmt::DoWhile(Box::new(s), next)), Box::new(Stmt::Null))
        } else {
            let n = self.cont_size(be);
            let cond = Expr::new(EK::Bin(BOp::Lt, Box::new(ke.clone()), Box::new(n)), 1, false);
            let inc = int_expr(EK::Bin(BOp::Add, Box::new(ke), Box::new(Expr::int32(1))));
            Stmt::For(Box::new(Stmt::Assign(LV::Var(kv), Expr::int32(0))), Some(cond), Box::new(Stmt::Assign(LV::Var(kv), inc)), Box::new(s))
        };
        Ok(Stmt::Line(l, Box::new(st)))
    }

    /// $size / $high / ... of a container
    pub(super) fn cont_query(&mut self, name: &str, e: Expr, l: Loc) -> R<Expr> {
        let n = self.cont_size(e);
        Ok(match name {
            "$size" => n,
            "$high" | "$right" => int_expr(EK::Bin(BOp::Sub, Box::new(n), Box::new(Expr::int32(1)))),
            "$low" | "$left" => Expr::int32(0),
            "$increment" => Expr::int32(-1),
            "$dimensions" | "$unpacked_dimensions" => Expr::int32(1),
            _ => return err(l, format!("{} of a dynamic array/queue", name)),
        })
    }
}

/// an elaboration type for a container expression known only by its runtime type
pub(super) fn ty_from_ct(ct: &Rc<CTy>) -> Rc<Ty> {
    let str_ty = || Ty { w: STR_W, s: false, two: true, kind: VKind::Str, dims: vec![], elem: None, strukt: None, enm: None, cont: None, un: vec![], cls: None, vif: None, tn: None };
    let elem = match &ct.econt {
        Some(c) => ty_from_ct(c),
        None if ct.ecls.is_some() => Rc::new(elab_class::handle_ty(ct.ecls.unwrap())),
        None if ct.est => Rc::new(str_ty()),
        None if ct.ereal => Rc::new(Ty { w: 64, s: true, two: true, kind: VKind::Real, dims: vec![], elem: None, strukt: None, enm: None, cont: None, un: vec![], cls: None, vif: None, tn: None }),
        None => {
            let mut t = Ty::bits(ct.ew, ct.es, !ct.einit.has_xz());
            t.enm = ct.eenm.clone();
            Rc::new(t)
        }
    };
    let key = match &ct.kind {
        CKind::Assoc(AKey::Int { w, s }) => Some(Rc::new(Ty::bits(*w, *s, true))),
        CKind::Assoc(AKey::Str) => Some(Rc::new(str_ty())),
        _ => None,
    };
    let info = CInfo { ct: ct.clone(), elem, key };
    Rc::new(Ty { w: 64, s: false, two: true, kind: VKind::Handle, dims: vec![], elem: None, strukt: None, enm: None, cont: Some(Rc::new(info)), un: vec![], cls: None, vif: None, tn: None })
}

/// the leftmost `w` bits of `e` (padded with zeros on the right if narrower)
pub(super) fn left_justify(e: Expr, w: u32) -> Expr {
    if e.w == w {
        e
    } else if e.w > w {
        let off = (e.w - w) as i64;
        Expr::new(EK::Slice { base: Box::new(e), idx: None, mul: 0, c: off }, w, false)
    } else {
        let pad = w - e.w;
        Expr::new(EK::Concat(vec![e, Expr::konst(pad, false, V::zero(pad))]), w, false)
    }
}
