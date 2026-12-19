//! Tagged unions and pattern matching (IEEE 1800-2017 7.3.2, 11.9, 12.6).
//!
//! A tagged union is laid out like a packed one: the tag (the index of the
//! current member in declaration order, ceil(log2(members)) bits) in the
//! most significant bits and the member's value right-justified below it
//! (7.3.2); unpacked tagged unions use the same layout. `tagged m v`
//! builds that value with zero padding between the tag and a narrower
//! member, so whole tagged unions compare by value. Member reads and
//! writes check the tag at run time (`$__tagget`, `$__tagchk`: value,
//! member index, member names, source line and file; see eval.rs and
//! jit.rs): a mismatch is a run-time error that ends the simulation.
//!
//! Pattern matching is lowered to plain statements: the value matched is
//! copied to a temporary, each pattern becomes a condition on bit fields of
//! it (tags, constants) and assignments of pattern variables, which are
//! variables of a scope enclosing the matching item only (12.6).

use super::*;
use crate::ast::{Pat, PatKind};

/// number of tag bits of a tagged union with `n` members
pub(super) fn tag_bits(n: usize) -> u32 {
    if n <= 1 {
        0
    } else {
        usize::BITS - (n - 1).leading_zeros()
    }
}

/// the member names of a tagged union, comma-separated (for run-time messages)
fn names(si: &StructInfo) -> Expr {
    let s: Vec<&str> = si.fields.iter().map(|f| f.0.as_str()).collect();
    let (w, v) = val::from_str(&s.join(","));
    let mut x = Expr::konst(w, false, v);
    x.st = true;
    x
}

/// the tagged union information of `t`, if it is one
pub(super) fn tagged_info(t: &Ty) -> Option<&Rc<StructInfo>> {
    t.strukt.as_ref().filter(|s| s.tag.is_some())
}

/// whether evaluating `e` has no side effects (and no run-time errors)
fn side_effect_free(e: &Expr) -> bool {
    match &e.k {
        EK::Const(_) | EK::Var(_) => true,
        EK::Elem(_, l) | EK::Concat(l) => l.iter().all(side_effect_free),
        EK::Slice { base, idx, .. } => side_effect_free(base) && idx.as_deref().map_or(true, side_effect_free),
        EK::Un(_, a) | EK::Ext(a) | EK::Repl(_, a) | EK::ToReal(a) | EK::FromReal(a) => side_effect_free(a),
        EK::Bin(_, a, b) => side_effect_free(a) && side_effect_free(b),
        EK::Cond(a, b, c) => side_effect_free(a) && side_effect_free(b) && side_effect_free(c),
        _ => false,
    }
}

/// `c` is known to be true (an if statement's test): 1 or 0, never x
fn known_true(c: Expr) -> Expr {
    let c = if c.real {
        Expr::new(EK::Bin(BOp::Ne, Box::new(c), Box::new(to_real(Expr::int32(0)))), 1, false)
    } else if c.w > 1 {
        Expr::new(EK::Un(UOp::ROr, Box::new(c)), 1, false)
    } else {
        c
    };
    Expr::new(EK::Bin(BOp::Ceq, Box::new(c), Box::new(bit1(true))), 1, false)
}

fn bit1(b: bool) -> Expr {
    Expr::konst(1, false, V::from_u64(1, b as u64))
}

fn and_all(conds: Vec<Expr>) -> Expr {
    conds.into_iter().reduce(|a, b| Expr::new(EK::Bin(BOp::LAnd, Box::new(a), Box::new(b)), 1, false)).unwrap_or_else(|| bit1(true))
}

/// bit field `[c +: w]` of `base` with type `t`
fn field(base: &Expr, c: i64, t: &Ty) -> Expr {
    let mut x = Expr::new(EK::Slice { base: Box::new(base.clone()), idx: None, mul: 0, c }, t.w, t.s);
    x.real = t.kind == VKind::Real;
    x.st = t.kind == VKind::Str;
    x
}

impl Elab {
    /// the value of `tagged m [v]` as a value of type `t` (11.9)
    pub(super) fn tagged_expr(&mut self, sc: &ScopeRef, t: &Rc<Ty>, m: &str, v: Option<&ast::Expr>, l: Loc) -> R<Expr> {
        let Some(si) = tagged_info(t).cloned() else {
            return err(l, format!("`tagged {}` is used where a value of type {} is expected, which is not a tagged union", m, self.short_ty(t)));
        };
        let tagw = si.tag.unwrap_or(0);
        let Some(k) = si.fields.iter().position(|f| f.0 == m) else {
            return err(l, format!("{} is not a member of the tagged union type {}", m, self.short_ty(t)));
        };
        let ft = si.fields[k].2.clone();
        let mut parts = Vec::new();
        if tagw > 0 {
            parts.push(Expr::konst(tagw, false, V::from_u64(tagw, k as u64)));
        }
        let pad = t.w.saturating_sub(tagw + ft.w);
        if pad > 0 {
            parts.push(Expr::konst(pad, false, V::zero(pad)));
        }
        match v {
            Some(x) if ft.w == 0 => return err(x.loc, format!("tagged union member {} is void: `tagged {}` takes no value", m, m)),
            None if ft.w > 0 => return err(l, format!("`tagged {}` needs a value for member {}", m, m)),
            Some(x) => {
                let e = self.assign_rhs_ty(sc, &ft, x)?;
                if e.ct.is_some() || e.cls.is_some() && ft.cls.is_none() {
                    return err(x.loc, format!("the value of `tagged {}` does not match the type of the member", m));
                }
                let mut e = if e.real && ft.kind != VKind::Real { Expr::new(EK::FromReal(Box::new(e)), ft.w, ft.s) } else { e };
                e.real = false;
                e.st = false;
                parts.push(to_width(e, ft.w));
            }
            None => {}
        }
        if parts.is_empty() {
            return Ok(Expr::konst(t.w, false, V::zero(t.w)));
        }
        Ok(Expr::new(EK::Concat(parts), t.w, false))
    }

    /// a read of member `k` of the tagged union value `be`: checked against the tag
    pub(super) fn tagged_read(&mut self, be: Expr, si: &StructInfo, k: usize, l: Loc) -> R<Expr> {
        let (n, _, ft) = &si.fields[k];
        if ft.w == 0 {
            return err(l, format!("tagged union member {} is void and has no value", n));
        }
        if si.tag == Some(0) {
            return Ok(field(&be, 0, ft));
        }
        let mut x = Expr::new(EK::Sys("$__tagget".into(), vec![be, Expr::int32(k as i64), names(si), Expr::int32(l.line as i64), Expr::int32(l.file as i64)]), ft.w, ft.s);
        x.real = ft.kind == VKind::Real;
        x.st = ft.kind == VKind::Str;
        Ok(x)
    }

    /// a write of member `k` of the tagged union `b`: the tag check, run
    /// before the statement writing it (see `stmt`)
    pub(super) fn tagged_write(&mut self, sc: &ScopeRef, b: &ast::Expr, si: &StructInfo, k: usize, l: Loc) -> R<()> {
        let (n, _, ft) = &si.fields[k];
        if ft.w == 0 {
            return err(l, format!("tagged union member {} is void and cannot be assigned", n));
        }
        if si.tag == Some(0) {
            return Ok(());
        }
        let (be, _) = self.select(sc, b)?;
        let x = Expr::new(EK::Sys("$__tagchk".into(), vec![be, Expr::int32(k as i64), names(si), Expr::int32(l.line as i64), Expr::int32(l.file as i64)]), 1, false);
        self.tag_writes.push(x);
        Ok(())
    }

    /// a statement `s` guarded by the tag checks of the tagged union
    /// members it writes (collected since `mark`)
    pub(super) fn tag_guard(&mut self, mark: usize, s: Stmt, l: Loc) -> Stmt {
        if self.tag_writes.len() <= mark {
            return s;
        }
        let mut seen = std::collections::HashSet::new();
        let checks: Vec<Expr> = self.tag_writes.split_off(mark).into_iter().filter(|c| seen.insert(format!("{:?}", c))).collect();
        Stmt::Line(l, Box::new(Stmt::If(and_all(checks), Box::new(s), Box::new(Stmt::Null))))
    }

    /// a type in a message: the typedef name of a struct or union type
    fn short_ty(&self, t: &Ty) -> String {
        match &t.strukt {
            Some(si) if !si.name.is_empty() => si.name.clone(),
            _ => self.ty_name(t),
        }
    }

    pub(super) fn tmp_var(&mut self, sc: &ScopeRef, prefix: &str, t: &Rc<Ty>, l: Loc) -> VarId {
        self.tmp_count += 1;
        let n = format!("{}{}", prefix, self.tmp_count);
        self.make_var(sc, &n, t, vec![], false, l)
    }

    /// the value matched by a pattern: its type and a temporary holding it
    fn match_subject(&mut self, sc: &ScopeRef, e: &ast::Expr) -> R<(Stmt, Expr, Rc<Ty>)> {
        if let AK::Tagged(m, _) = &e.k {
            return err(e.loc, format!("the type of `tagged {}` cannot be determined from its context", m));
        }
        let (x, t) = self.select_or_expr(sc, e)?;
        if t.cont.is_some() || x.ct.is_some() || t.kind == VKind::Event || matches!(x.k, EK::Var(v) if self.d.vars[v as usize].is_array()) {
            return err(e.loc, format!("{} cannot be matched against a pattern", show_name(e)));
        }
        let tv = self.tmp_var(sc, "$match", &t, e.loc);
        let (te, _) = self.var_expr(tv);
        Ok((Stmt::Line(e.loc, Box::new(Stmt::Assign(LV::Var(tv), x))), te, t))
    }

    /// the conditions (on `subj`, of type `t`) under which `p` matches and the
    /// assignments of its pattern variables (declared in `bsc`)
    #[allow(clippy::too_many_arguments)]
    fn pat_match(&mut self, sc: &ScopeRef, bsc: &ScopeRef, subj: &Expr, t: &Rc<Ty>, p: &Pat, ck: CaseKind, conds: &mut Vec<Expr>, binds: &mut Vec<Stmt>) -> R<()> {
        match &p.k {
            PatKind::Wild => Ok(()),
            PatKind::Var(n) => {
                let v = self.make_var(bsc, n, t, vec![], false, p.loc);
                self.declare(bsc, n, Sym::Var(v), p.loc)?;
                binds.push(Stmt::Assign(LV::Var(v), subj.clone()));
                Ok(())
            }
            PatKind::Const(e) => {
                if tagged_info(t).is_some() && matches!(e.k, AK::Num(_) | AK::Real(_) | AK::Str(_) | AK::Pattern(_) | AK::Concat(_)) {
                    return err(p.loc, format!("a constant pattern does not match a value of the tagged union type {}: use a tagged pattern", self.short_ty(t)));
                }
                let c = self.assign_rhs_ty(sc, t, e)?;
                if c.ct.is_some() || (c.st && t.kind != VKind::Str) {
                    return err(p.loc, format!("pattern {} does not match the type of its value ({})", show_name(e), self.short_ty(t)));
                }
                conds.push(match ck {
                    CaseKind::Casez | CaseKind::Casex => {
                        let k = if ck == CaseKind::Casez { "$__casez" } else { "$__casex" };
                        Expr::new(EK::Sys(k.into(), vec![subj.clone(), to_width(c, subj.w)]), 1, false)
                    }
                    _ if subj.real || c.real => Expr::new(EK::Bin(BOp::Eq, Box::new(subj.clone()), Box::new(to_real(c))), 1, false),
                    _ => Expr::new(EK::Bin(BOp::Ceq, Box::new(subj.clone()), Box::new(to_width(c, subj.w))), 1, false),
                });
                Ok(())
            }
            PatKind::Tagged(m, sub) => {
                let Some(si) = tagged_info(t).cloned() else {
                    return err(p.loc, format!("pattern `tagged {}` does not match the type of its value ({}), which is not a tagged union", m, self.short_ty(t)));
                };
                let Some(k) = si.fields.iter().position(|f| f.0 == *m) else {
                    return err(p.loc, format!("{} is not a member of the tagged union type {}", m, self.short_ty(t)));
                };
                let tagw = si.tag.unwrap_or(0);
                if tagw > 0 {
                    let tag = Expr::new(EK::Slice { base: Box::new(subj.clone()), idx: None, mul: 0, c: (t.w - tagw) as i64 }, tagw, false);
                    let kv = Expr::konst(tagw, false, V::from_u64(tagw, k as u64));
                    conds.push(Expr::new(EK::Bin(BOp::Ceq, Box::new(tag), Box::new(kv)), 1, false));
                }
                let ft = si.fields[k].2.clone();
                match sub {
                    None => Ok(()),
                    Some(_) if ft.w == 0 => err(p.loc, format!("tagged union member {} is void: `tagged {}` takes no pattern", m, m)),
                    Some(sp) => {
                        let x = field(subj, 0, &ft);
                        self.pat_match(sc, bsc, &x, &ft, sp, ck, conds, binds)
                    }
                }
            }
            PatKind::Struct(items) => {
                let si = match &t.strukt {
                    Some(si) if !si.union => si.clone(),
                    _ => return err(p.loc, format!("a structure pattern does not match the type of its value ({}), which is not a struct", self.short_ty(t))),
                };
                let named = items.first().is_some_and(|i| i.0.is_some());
                if !named && items.len() != si.fields.len() {
                    return err(p.loc, format!("the structure pattern has {} members, the struct {} has {}", items.len(), self.short_ty(t), si.fields.len()));
                }
                for (k, (n, sp)) in items.iter().enumerate() {
                    let f = match n {
                        Some(n) => match si.fields.iter().find(|f| f.0 == *n) {
                            Some(f) => f,
                            None => return err(sp.loc, format!("{} is not a member of the struct {}", n, self.short_ty(t))),
                        },
                        None => &si.fields[k],
                    };
                    let x = field(subj, f.1, &f.2);
                    self.pat_match(sc, bsc, &x, &f.2.clone(), sp, ck, conds, binds)?;
                }
                Ok(())
            }
        }
    }

    /// a conditional predicate (12.6.2, 12.6.3): the statement evaluating it
    /// into a 1-bit flag, the flag, and the scope of its pattern variables
    pub(super) fn cond_pred(&mut self, sc: &ScopeRef, items: &[(ast::Expr, Option<Pat>)], l: Loc) -> R<(Stmt, Expr, ScopeRef)> {
        let bsc = new_scope(Some(sc), &sc.borrow().path.clone());
        let flag = self.tmp_var(&bsc, "$matched", &Rc::new(Ty::bits(1, false, true)), l);
        let mut levels = Vec::new();
        for (e, p) in items {
            match p {
                None => {
                    let c = self.expr(&bsc, e)?;
                    let c = if c.real { c } else { self_det(c) };
                    levels.push((None, c, Vec::new()));
                }
                Some(p) => {
                    let (pre, subj, t) = self.match_subject(&bsc, e)?;
                    let mut conds = Vec::new();
                    let mut binds = Vec::new();
                    self.pat_match(&bsc, &bsc, &subj, &t, p, CaseKind::Case, &mut conds, &mut binds)?;
                    levels.push((Some(pre), and_all(conds), binds));
                }
            }
        }
        // the same as an expression, when every subject is free of side
        // effects: the subjects and pattern variables are replaced by the
        // expressions they hold
        let mut map: Vec<(VarId, Expr)> = Vec::new();
        let mut pure: Option<Vec<Expr>> = Some(Vec::new());
        for (pre, c, binds) in &levels {
            let Some(pc) = pure.as_mut() else { break };
            if let Some(Stmt::Line(_, a)) = pre {
                match &**a {
                    Stmt::Assign(LV::Var(tv), x) if side_effect_free(x) => match elab_cover::subst_vars(x, &map, &[]) {
                        Some(x) => map.push((*tv, x)),
                        None => {
                            pure = None;
                            break;
                        }
                    },
                    _ => {
                        pure = None;
                        break;
                    }
                }
            }
            match elab_cover::subst_vars(c, &map, &[]).filter(side_effect_free) {
                // a level holds when its condition is known to be true
                Some(c) => pc.push(known_true(c)),
                None => {
                    pure = None;
                    break;
                }
            }
            for b in binds {
                match b {
                    Stmt::Assign(LV::Var(v), x) => match elab_cover::subst_vars(x, &map, &[]) {
                        Some(x) => map.push((*v, x)),
                        None => {
                            pure = None;
                            break;
                        }
                    },
                    _ => {
                        pure = None;
                        break;
                    }
                }
            }
        }
        if let Some(pc) = pure {
            self.pred_pure.insert(flag, (and_all(pc), map));
        }
        let mut inner = Stmt::Assign(LV::Var(flag), bit1(true));
        for (pre, c, mut binds) in levels.into_iter().rev() {
            binds.push(inner);
            let s = Stmt::If(c, Box::new(Stmt::Block(None, binds)), Box::new(Stmt::Null));
            inner = match pre {
                Some(pre) => Stmt::Block(None, vec![pre, s]),
                None => s,
            };
        }
        let st = Stmt::Line(l, Box::new(Stmt::Block(None, vec![Stmt::Assign(LV::Var(flag), bit1(false)), inner])));
        Ok((st, self.var_expr(flag).0, bsc))
    }

    /// `cond_predicate ? a : b` (12.6.3): `pre` evaluates the predicate into
    /// the flag `x` tests. When the predicate has an expression form, the
    /// pattern variables in `a` are replaced by the values they hold, so
    /// the result is a plain expression (compiled code can evaluate it);
    /// otherwise the statement runs before the expression
    pub(super) fn matches_cond(&mut self, pre: Stmt, x: Expr) -> Expr {
        if let EK::Cond(c, a, b) = &x.k {
            if let EK::Var(flag) = c.k {
                if let Some((pc, map)) = self.pred_pure.get(&flag) {
                    if let Some(a) = elab_cover::subst_vars(a, map, &[]) {
                        return Expr { k: EK::Cond(Box::new(pc.clone()), Box::new(a), b.clone()), ..x.clone() };
                    }
                }
            }
        }
        let mut y = x.clone();
        y.k = EK::Seq(Box::new(pre), Box::new(x));
        y
    }

    /// `if (cond_predicate) t else e` with pattern matches
    pub(super) fn if_matches(&mut self, sc: &ScopeRef, items: &[(ast::Expr, Option<Pat>)], t: &ast::Stmt, e: Option<&ast::Stmt>, l: Loc) -> R<Stmt> {
        let (pre, m, bsc) = self.cond_pred(sc, items, l)?;
        let t = self.stmt(&bsc, t)?;
        let e = match e {
            Some(e) => self.stmt(sc, e)?,
            None => Stmt::Null,
        };
        Ok(Stmt::Block(None, vec![pre, Stmt::If(m, Box::new(t), Box::new(e))]))
    }

    /// `case (e) matches` (12.6.1)
    /// (`q`: a unique / unique0 / priority qualifier, 12.6.1)
    pub(super) fn case_matches(&mut self, sc: &ScopeRef, kind: ast::CaseKind, e: &ast::Expr, items: &[(Option<(Pat, Option<ast::Expr>)>, ast::Stmt)], l: Loc, q: Option<&'static str>) -> R<Stmt> {
        let ck = match kind {
            ast::CaseKind::Casez => CaseKind::Casez,
            ast::CaseKind::Casex => CaseKind::Casex,
            _ => CaseKind::Case,
        };
        let (pre, subj, t) = self.match_subject(sc, e)?;
        let guarded = items.iter().any(|(i, _)| matches!(i, Some((_, Some(_)))));
        let mut chain = Vec::new();
        let mut default = None;
        for (it, body) in items {
            match it {
                None => {
                    if default.is_some() {
                        return err(body.loc, "more than one default item in a case statement");
                    }
                    default = Some(self.stmt(sc, body)?);
                }
                Some((p, g)) => {
                    let bsc = new_scope(Some(sc), &sc.borrow().path.clone());
                    let mut conds = Vec::new();
                    let mut binds = Vec::new();
                    self.pat_match(sc, &bsc, &subj, &t, p, ck, &mut conds, &mut binds)?;
                    let g = match g {
                        Some(g) => {
                            let x = self.expr(&bsc, g)?;
                            Some(if x.real { x } else { self_det(x) })
                        }
                        None => None,
                    };
                    let b = self.stmt(&bsc, body)?;
                    chain.push((and_all(conds), binds, g, b));
                }
            }
        }
        let has_default = default.is_some();
        let default = default.unwrap_or(Stmt::Null);
        let mut out = vec![pre];
        if let Some(q) = q {
            out.extend(self.unique_match_checks(sc, q, &chain, has_default, l));
        }
        if !guarded {
            let mut s = default;
            for (c, mut binds, _, b) in chain.into_iter().rev() {
                binds.push(b);
                s = Stmt::If(c, Box::new(Stmt::Block(None, binds)), Box::new(s));
            }
            out.push(s);
        } else {
            // the first item whose pattern matches and whose guard holds
            let f = self.tmp_var(sc, "$matched", &Rc::new(Ty::bits(1, false, true)), l);
            let (fe, _) = self.var_expr(f);
            let set = || Stmt::Assign(LV::Var(f), bit1(true));
            out.push(Stmt::Assign(LV::Var(f), bit1(false)));
            for (c, mut binds, g, b) in chain {
                match g {
                    Some(g) => binds.push(Stmt::If(g, Box::new(Stmt::Block(None, vec![set(), b])), Box::new(Stmt::Null))),
                    None => {
                        binds.push(set());
                        binds.push(b);
                    }
                }
                let nf = Expr::new(EK::Un(UOp::LNot, Box::new(fe.clone())), 1, false);
                let c = Expr::new(EK::Bin(BOp::LAnd, Box::new(nf), Box::new(c)), 1, false);
                out.push(Stmt::If(c, Box::new(Stmt::Block(None, binds)), Box::new(Stmt::Null)));
            }
            let nf = Expr::new(EK::Un(UOp::LNot, Box::new(fe)), 1, false);
            out.push(Stmt::If(nf, Box::new(default), Box::new(Stmt::Null)));
        }
        Ok(Stmt::Line(l, Box::new(Stmt::Block(None, out))))
    }
}
