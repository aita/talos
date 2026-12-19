//! Elaboration of unpacked structs holding dynamic arrays, queues and
//! associative arrays (IEEE 1800-2017 7.2; run time in sdyn.rs), and of
//! equality operators whose operands are unpacked aggregates (an
//! assignment pattern takes the type of the other operand, 11.4.5, 10.9).

use super::*;

/// the default initial value of a value of type `t` (7.2.2: with the
/// default member values of structs; container handles 0 = empty)
pub(super) fn init_bits(t: &Ty) -> V {
    if t.cont.is_some() || t.cls.is_some() {
        return V::zero(t.w);
    }
    if let Some(d) = t.strukt.as_ref().and_then(|s| s.defaults.clone()) {
        return d;
    }
    if let (Some(e), [d]) = (&t.elem, t.dims.as_slice()) {
        let n = dim_len(*d) as u32;
        if e.w * n == t.w && (e.strukt.is_some() || e.elem.is_some()) && e.has_handles() {
            let ev = init_bits(e);
            let mut v = V::zero(t.w);
            for k in 0..n {
                val::set_bits(&mut v, t.w, (k * e.w) as i64, e.w, &ev);
            }
            return v;
        }
    }
    if t.two || t.kind != VKind::Logic {
        V::zero(t.w)
    } else {
        V::xall(t.w)
    }
}

/// the handle of a new container (held by a struct member) with the value
/// of container expression `x`
pub(super) fn cbox(x: Expr) -> Expr {
    Expr::new(EK::Sys("$__cbox".into(), vec![x]), 64, false)
}

/// do two container types have the same element layout
pub(super) fn same_cty(a: &CTy, b: &CTy) -> bool {
    if a.ew != b.ew || a.ereal != b.ereal || a.est != b.est || a.edeep != b.edeep || a.epf != b.epf {
        return false;
    }
    match (&a.econt, &b.econt) {
        (None, None) => true,
        (Some(x), Some(y)) => x.is_assoc() == y.is_assoc() && same_cty(x, y),
        _ => false,
    }
}

/// an unpacked aggregate (struct or fixed-size array) holding reals or
/// containers: compared member by member rather than as bits
fn needs_deq(t: &Ty) -> bool {
    fn real_in(t: &Ty) -> bool {
        t.kind == VKind::Real || t.strukt.as_ref().is_some_and(|s| s.tag.is_none() && s.fields.iter().any(|f| real_in(&f.2))) || t.elem.as_ref().is_some_and(|e| real_in(e))
    }
    t.cont.is_none() && t.cls.is_none() && (t.strukt.is_some() || t.elem.is_some()) && (t.has_conts() || (t.kind != VKind::Real && real_in(t)))
}

/// `a == b` (bop: Eq, Ne, Ceq, Cne) of two values of the unpacked type `t`
/// compared through its layout (see sdyn.rs)
pub(super) fn deq_expr(bop: BOp, a: Expr, b: Expr, t: &Ty) -> Expr {
    let (d, _) = pfmt_str(t);
    let (dw, dv) = val::from_str(&d);
    let mut de = Expr::konst(dw, false, dv);
    de.st = true;
    let case = matches!(bop, BOp::Ceq | BOp::Cne);
    let (a, b) = (to_width(a, t.w), to_width(b, t.w));
    let r = Expr::new(EK::Sys("$__deq".into(), vec![a, b, de, Expr::int32(case as i64)]), 1, false);
    if matches!(bop, BOp::Ne | BOp::Cne) {
        Expr::new(EK::Un(UOp::LNot, Box::new(r)), 1, false)
    } else {
        r
    }
}

/// `a bop b` of two values (elements of unpacked arrays) of type `t`
pub(super) fn elem_cmp(bop: BOp, a: Expr, b: Expr, t: &Ty) -> Expr {
    let neg = |r: Expr| if matches!(bop, BOp::Ne | BOp::Cne) { Expr::new(EK::Un(UOp::LNot, Box::new(r)), 1, false) } else { r };
    if let Some(c) = &t.cont {
        let case = matches!(bop, BOp::Ceq | BOp::Cne);
        let (mut a, mut b) = (a, b);
        a.ct = Some(c.ct.clone());
        b.ct = Some(c.ct.clone());
        return neg(Expr::new(EK::Sys("$__cont_eq".into(), vec![a, b, Expr::int32(case as i64)]), 1, false));
    }
    if needs_deq(t) {
        return deq_expr(bop, a, b, t);
    }
    if t.kind == VKind::Real || a.real || b.real {
        return Expr::new(EK::Bin(bop, Box::new(to_real(a)), Box::new(to_real(b))), 1, false);
    }
    let w = a.w.max(b.w);
    let s = a.s && b.s;
    Expr::new(EK::Bin(bop, Box::new(fin(a, w, s)), Box::new(fin(b, w, s))), 1, false)
}

impl Elab {
    /// equality operators whose operands are unpacked structs holding
    /// containers or reals, or where one operand is an assignment pattern
    /// (its type is the other operand's, IEEE 1800-2017 11.4.5)
    pub(super) fn typed_eq(&mut self, sc: &ScopeRef, bop: BOp, a: &ast::Expr, b: &ast::Expr, l: Loc) -> R<Option<Expr>> {
        if !matches!(bop, BOp::Eq | BOp::Ne | BOp::Ceq | BOp::Cne) {
            return Ok(None);
        }
        let (pa, pb) = (matches!(a.k, AK::Pattern(_)), matches!(b.k, AK::Pattern(_)));
        if pa && pb {
            return err(l, "the operands of an equality operator cannot both be assignment patterns: the pattern has no type");
        }
        if pa || pb {
            let (other, pat) = if pa { (b, a) } else { (a, b) };
            // a fixed-size unpacked array (or a sub-array or slice of one):
            // element by element against the items of the pattern
            if let Some(rg) = self.array_region(sc, other)? {
                let v = rg.v;
                let et = self.var_ty[v as usize].clone();
                let mut pe = Vec::new();
                self.uarray_elems(sc, &rg.dims, &et, pat, &mut pe)?;
                let comb = if matches!(bop, BOp::Eq | BOp::Ceq) { BOp::LAnd } else { BOp::LOr };
                let mut acc: Option<Expr> = None;
                for (ix, y) in rg.elems.iter().zip(pe) {
                    let (mut x, _) = self.var_expr(v);
                    x.k = EK::Elem(v, ix.clone());
                    let c = elem_cmp(bop, x, y, &et);
                    acc = Some(match acc {
                        None => c,
                        Some(p) => Expr::new(EK::Bin(comb, Box::new(p), Box::new(c)), 1, false),
                    });
                }
                return Ok(acc);
            }
            let (xo, to) = self.select_or_expr(sc, other)?;
            if to.cont.is_some() {
                // a dynamic array, queue or associative array
                let xp = self.assign_rhs_ty(sc, &to, pat)?;
                let (x, y) = if pa { (xp, xo) } else { (xo, xp) };
                let case = matches!(bop, BOp::Ceq | BOp::Cne);
                let r = Expr::new(EK::Sys("$__cont_eq".into(), vec![x, y, Expr::int32(case as i64)]), 1, false);
                return Ok(Some(if matches!(bop, BOp::Ne | BOp::Cne) { Expr::new(EK::Un(UOp::LNot, Box::new(r)), 1, false) } else { r }));
            }
            if to.strukt.is_none() && to.elem.is_none() && to.dims.len() < 2 {
                return err(pat.loc, "an assignment pattern is compared with a value that is not of an aggregate type");
            }
            let xp = self.assign_rhs_ty(sc, &to, pat)?;
            let (x, y) = if pa { (xp, xo) } else { (xo, xp) };
            if needs_deq(&to) {
                return Ok(Some(deq_expr(bop, x, y, &to)));
            }
            let w = to.w;
            return Ok(Some(Expr::new(EK::Bin(bop, Box::new(to_width(x, w)), Box::new(to_width(y, w))), 1, false)));
        }
        // operands that may be structs holding containers or reals
        let sel = |x: &ast::Expr| matches!(x.k, AK::Id(_) | AK::Index(..) | AK::Member(..) | AK::Call(..) | AK::MethodCall(..) | AK::Scoped(..));
        if !sel(a) || !sel(b) || self.array_region(sc, a)?.is_some() || self.array_region(sc, b)?.is_some() {
            return Ok(None);
        }
        let ta = match self.select_or_expr(sc, a) {
            Ok((x, t)) if x.ct.is_none() && needs_deq(&t) => (x, t),
            _ => return Ok(None),
        };
        let (xb, tb) = self.select_or_expr(sc, b)?;
        let (xa, ta) = ta;
        if ta.w != tb.w || tb.cont.is_some() || pfmt_str(&ta).0 != pfmt_str(&tb).0 {
            return err(l, "comparison of unpacked structs or arrays of different types");
        }
        Ok(Some(deq_expr(bop, xa, xb, &ta)))
    }
}

impl Elab {
    /// the items of a stream with each struct holding containers replaced
    /// by its members, and each fixed-size array of such structs by its
    /// elements (left index first), recursively: 11.4.14 streams an
    /// unpacked struct member by member, and a dynamic array, queue or
    /// associative array member element by element (6.24.3)
    pub(super) fn stream_expand(&mut self, sc: &ScopeRef, items: &[ast::Expr]) -> R<Vec<ast::Expr>> {
        let mut out = Vec::with_capacity(items.len());
        for x in items {
            if let AK::Stream(left, slice, inner) = &x.k {
                let inner = self.stream_expand(sc, inner)?;
                out.push(ast::mk(AK::Stream(*left, slice.clone(), inner), x.loc));
                continue;
            }
            let idx = |b: &ast::Expr, i: i64| {
                let n = ast::mk(AK::Num(crate::parser::parse_number(x.loc, &i.to_string()).unwrap()), x.loc);
                let n = if i < 0 { ast::mk(AK::Unop("-", Box::new(ast::mk(AK::Num(crate::parser::parse_number(x.loc, &(-i).to_string()).unwrap()), x.loc))), x.loc) } else { n };
                ast::mk(AK::Index(Box::new(b.clone()), Box::new(n)), x.loc)
            };
            if let Some(v) = self.whole_array(sc, x)? {
                if self.var_ty[v as usize].has_conts() {
                    // a fixed-size array of structs holding containers
                    let dims = self.d.vars[v as usize].udims.clone();
                    let mut elems = Vec::new();
                    for ix in all_indices(&dims) {
                        elems.push(ix.iter().fold(x.clone(), |b, &i| idx(&b, i)));
                    }
                    out.extend(self.stream_expand(sc, &elems)?);
                    continue;
                }
                out.push(x.clone());
                continue;
            }
            if !matches!(x.k, AK::Id(_) | AK::Member(..) | AK::Index(..) | AK::Range(..) | AK::IdxRange(..) | AK::Scoped(..)) {
                out.push(x.clone());
                continue;
            }
            let t = match self.select(sc, x) {
                Ok((_, t)) if t.has_conts() => t,
                _ => {
                    out.push(x.clone());
                    continue;
                }
            };
            let parts: Vec<ast::Expr> = if let Some(si) = t.strukt.as_ref().filter(|s| s.tag.is_none() && !s.union) {
                si.fields.iter().map(|f| ast::mk(AK::Member(Box::new(x.clone()), f.0.clone()), x.loc)).collect()
            } else if let (true, [(l, r)]) = (is_arr(&t), t.dims.as_slice()) {
                all_indices(&[(*l, *r)]).into_iter().map(|ix| idx(x, ix[0])).collect()
            } else {
                return err(x.loc, "streaming of a container whose elements hold dynamic arrays, queues or associative arrays is not supported");
            };
            out.extend(self.stream_expand(sc, &parts)?);
        }
        Ok(out)
    }

    /// the source of an assignment to a stream: a struct holding
    /// containers (or a fixed-size array of them) is streamed as its
    /// members (see stream_expand)
    pub(super) fn stream_expand_rhs(&mut self, sc: &ScopeRef, rhs: &ast::Expr) -> R<ast::Expr> {
        let x = self.stream_expand(sc, std::slice::from_ref(rhs))?;
        Ok(match x.as_slice() {
            [y] => y.clone(),
            _ => ast::mk(AK::Stream(false, None, x), rhs.loc),
        })
    }

    /// is `x` a struct holding containers or a fixed-size array of them
    pub(super) fn holds_conts(&mut self, sc: &ScopeRef, x: &ast::Expr) -> R<bool> {
        if let Some(v) = self.whole_array(sc, x)? {
            return Ok(self.var_ty[v as usize].has_conts());
        }
        if !matches!(x.k, AK::Id(_) | AK::Member(..) | AK::Index(..) | AK::Scoped(..)) {
            return Ok(false);
        }
        Ok(matches!(self.select(sc, x), Ok((_, t)) if t.has_conts()))
    }

    /// a bit-stream cast (6.24.3) to a struct type holding containers: the
    /// operand streamed into a temporary of that type
    pub(super) fn cast_to_conts(&mut self, sc: &ScopeRef, t: &Rc<Ty>, a: &ast::Expr, l: Loc) -> R<Expr> {
        let bsc = new_scope(Some(sc), &sc.borrow().path.clone());
        let v = self.tmp_var(&bsc, "$bc", t, l);
        let n = format!("$bc{}", self.tmp_count);
        bsc.borrow_mut().tbl.insert(n.clone(), Sym::Var(v));
        let src = ast::mk(AK::Stream(false, None, vec![a.clone()]), l);
        let st = self.stream_assign(&bsc, false, &None, &[ast::mk(AK::Id(n), l)], &src, false, l)?;
        let (e, _) = self.var_expr(v);
        let mut x = e.clone();
        x.k = EK::Seq(Box::new(st), Box::new(e));
        Ok(x)
    }
}
