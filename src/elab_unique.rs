//! `unique`, `unique0` and `priority` if and case statements (IEEE
//! 1800-2017 12.4.2, 12.5.3, 12.6.1).
//!
//! The statement runs as without the qualifier; the violation checks are
//! added around it:
//! - `unique if` / `unique0 if`: when a condition is true, the conditions
//!   after it are evaluated too, and a violation is reported if one of them
//!   is true as well;
//! - `unique if` / `priority if`: a violation when no condition is true and
//!   there is no final `else`;
//! - case statements: the case expression is evaluated once, the items
//!   matching it are counted, and a violation is reported when more than
//!   one matches (`unique`, `unique0`) or none matches and there is no
//!   default (`unique`, `priority`).
//!
//! A violation report is a deferred report (12.4.2.1): it is put in the
//! deferred report queue of the process and printed (as a warning) when it
//! matures in the Observed region, unless the process runs the statement
//! again first (a glitch), which flushes it, as for deferred immediate
//! assertions. The checks are assertions of type unique (32), unique0 (64)
//! or priority (128) for the assertion control tasks (20.12).

use super::*;

impl Elab {
    /// a statement with a `unique`, `unique0` or `priority` qualifier
    pub(super) fn qualified_stmt(&mut self, sc: &ScopeRef, q: &'static str, s: &ast::Stmt, l: Loc) -> R<Stmt> {
        match &s.s {
            SK::If(c, ..) if !matches!(c.k, AK::CondPred(_)) => self.unique_if(sc, q, s, l),
            SK::Case(kind, e, items) if !matches!(e.k, AK::Type(_)) => self.unique_case(sc, q, *kind, e, items, s, l),
            SK::CaseMatches(kind, e, items) => self.case_matches(sc, *kind, e, items, l, Some(q)),
            _ => self.stmt(sc, s),
        }
    }

    /// the control bits of the checks of one qualified statement: an
    /// immediate assertion of the assertion type of the qualifier
    fn unique_ctl(&mut self, sc: &ScopeRef, q: &str, what: &str, l: Loc) -> (VarId, u32) {
        let imm = self.d.sva.imm.len() as u32;
        let saved = self.auto_locals.take();
        let ctl = self.make_var(sc, &format!("$actl{}", imm), &Rc::new(Ty::bits(crate::sva::IMM_CTL_W, false, true)), vec![], false, l);
        self.auto_locals = saved;
        let on = (1u64 << crate::sva::IMM_ON) | (1 << crate::sva::IMM_PASS) | (1 << crate::sva::IMM_FAIL);
        self.d.vars[ctl as usize].init = V::from_u64(crate::sva::IMM_CTL_W, on);
        let atype = match q {
            "unique" => 32,
            "unique0" => 64,
            _ => 128,
        };
        // the directive type does not apply: any directive mask selects it
        let name = hname(sc, &format!("{}_{}@{}", q, what, l.line));
        self.d.sva.imm.push(crate::sva::ImmDef { name, atype, dtype: 7, ctl });
        (ctl, imm)
    }

    /// a violation report of a qualified statement: deferred, while the
    /// checks are on
    fn unique_report(&mut self, sc: &ScopeRef, ctl: (VarId, u32), msg: (String, &str), l: Loc) -> Stmt {
        let path: Rc<str> = Rc::from(sc.borrow().path.as_str());
        let text = |s: &str| {
            let (w, v) = val::from_str(s);
            let mut m = Expr::konst(w, false, v);
            m.st = true;
            SysArg::E(m)
        };
        let report = Stmt::Sys("$__unique_viol".into(), vec![text(&msg.0), text(msg.1)], path.clone(), l);
        let i = self.d.deferred_actions.len();
        self.d.deferred_actions.push((false, report));
        let defer = Stmt::Sys("$__deferred".into(), vec![SysArg::E(Expr::int32(i as i64)), SysArg::E(Expr::int32(ctl.1 as i64))], path, l);
        let (cv, _) = self.var_expr(ctl.0);
        let bit = |b: u32| Expr::new(EK::Slice { base: Box::new(cv.clone()), idx: None, mul: 0, c: b as i64 }, 1, false);
        let on = Expr::new(EK::Bin(BOp::LAnd, Box::new(bit(crate::sva::IMM_ON)), Box::new(bit(crate::sva::IMM_FAIL))), 1, false);
        Stmt::If(on, Box::new(defer), Box::new(Stmt::Null))
    }

    /// `unique if`, `unique0 if`, `priority if` with its `else if` chain
    fn unique_if(&mut self, sc: &ScopeRef, q: &'static str, s: &ast::Stmt, l: Loc) -> R<Stmt> {
        let mut conds = Vec::new();
        let mut bodies = Vec::new();
        let mut els = None;
        let mut cur = s;
        while let SK::If(c, t, e) = &cur.s {
            let ce = self.expr(sc, c)?;
            conds.push(if ce.real { ce } else { self_det(ce) });
            bodies.push(self.stmt(sc, t)?);
            match e {
                Some(e) if matches!(&e.s, SK::If(c2, ..) if !matches!(c2.k, AK::CondPred(_))) => cur = e,
                Some(e) => {
                    els = Some(self.stmt(sc, e)?);
                    break;
                }
                None => break,
            }
        }
        let ctl = self.unique_ctl(sc, q, "if", l);
        let mut acc = match els {
            Some(e) => e,
            None if q != "unique0" => self.unique_report(sc, ctl, (format!("{} if", q), "no condition is true and there is no else"), l),
            None => Stmt::Null,
        };
        let n = conds.len();
        for (i, body) in bodies.into_iter().enumerate().rev() {
            let mut body = body;
            if q != "priority" && i + 1 < n {
                let mut later = conds[i + 1].clone();
                for c in &conds[i + 2..] {
                    later = Expr::new(EK::Bin(BOp::LOr, Box::new(later), Box::new(c.clone())), 1, false);
                }
                let rep = self.unique_report(sc, ctl, (format!("{} if", q), "more than one condition is true"), l);
                body = Stmt::Block(None, vec![Stmt::If(later, Box::new(rep), Box::new(Stmt::Null)), body]);
            }
            acc = Stmt::If(conds[i].clone(), Box::new(body), Box::new(acc));
        }
        Ok(Stmt::Line(l, Box::new(acc)))
    }

    /// `unique case`, `unique0 case`, `priority case` (also casez, casex,
    /// case inside)
    #[allow(clippy::too_many_arguments)]
    fn unique_case(&mut self, sc: &ScopeRef, q: &'static str, kind: ast::CaseKind, e: &ast::Expr, items: &[(Option<Vec<ast::Expr>>, ast::Stmt)], s: &ast::Stmt, l: Loc) -> R<Stmt> {
        let plain = self.stmt(sc, s)?;
        let mut inner = &plain;
        while let Stmt::Line(_, x) = inner {
            inner = x;
        }
        let Stmt::Case(k, sel, its, default) = inner else {
            return Ok(plain);
        };
        if sel.real || sel.st || sel.ct.is_some() {
            return Ok(plain);
        }
        let _ = (kind, e);
        let has_default = items.iter().any(|(x, _)| x.is_none());
        // the case expression is evaluated once
        let tv = self.tmp_var(sc, "$usel", &Rc::new(Ty::bits(sel.w, sel.s, false)), l);
        let (te, _) = self.var_expr(tv);
        let cv = self.tmp_var(sc, "$ucnt", &Rc::new(Ty::bits(32, false, true)), l);
        let (ce, _) = self.var_expr(cv);
        let mut out = vec![Stmt::Assign(LV::Var(tv), sel.clone()), Stmt::Assign(LV::Var(cv), Expr::int32(0))];
        let inc = Stmt::Assign(LV::Var(cv), Expr::new(EK::Bin(BOp::Add, Box::new(ce.clone()), Box::new(Expr::int32(1))), 32, false));
        for (labels, _) in its.iter() {
            out.push(Stmt::Case(*k, te.clone(), vec![(labels.clone(), inc.clone())], Box::new(Stmt::Null)));
        }
        let ctl = self.unique_ctl(sc, q, "case", l);
        out.extend(self.unique_count_checks(sc, q, ctl, ce, has_default, l));
        out.push(Stmt::Case(*k, te, its.clone(), default.clone()));
        Ok(Stmt::Line(l, Box::new(Stmt::Block(None, out))))
    }

    /// the checks on the number of matching items `cnt` of a qualified case
    pub(super) fn unique_count_checks(&mut self, sc: &ScopeRef, q: &str, ctl: (VarId, u32), cnt: Expr, has_default: bool, l: Loc) -> Vec<Stmt> {
        let mut out = Vec::new();
        if q != "priority" {
            let many = Expr::new(EK::Bin(BOp::Gt, Box::new(cnt.clone()), Box::new(Expr::int32(1))), 1, false);
            let rep = self.unique_report(sc, ctl, (format!("{} case", q), "more than one case item matches"), l);
            out.push(Stmt::If(many, Box::new(rep), Box::new(Stmt::Null)));
        }
        if q != "unique0" && !has_default {
            let none = Expr::new(EK::Bin(BOp::Eq, Box::new(cnt), Box::new(Expr::int32(0))), 1, false);
            let rep = self.unique_report(sc, ctl, (format!("{} case", q), "no case item matches and there is no default"), l);
            out.push(Stmt::If(none, Box::new(rep), Box::new(Stmt::Null)));
        }
        out
    }

    /// the counting part of a qualified `case ... matches`: the number of
    /// items whose pattern matches and whose guard holds
    pub(super) fn unique_match_checks(&mut self, sc: &ScopeRef, q: &str, chain: &[(Expr, Vec<Stmt>, Option<Expr>, Stmt)], has_default: bool, l: Loc) -> Vec<Stmt> {
        let cv = self.tmp_var(sc, "$ucnt", &Rc::new(Ty::bits(32, false, true)), l);
        let (ce, _) = self.var_expr(cv);
        let inc = Stmt::Assign(LV::Var(cv), Expr::new(EK::Bin(BOp::Add, Box::new(ce.clone()), Box::new(Expr::int32(1))), 32, false));
        let mut out = vec![Stmt::Assign(LV::Var(cv), Expr::int32(0))];
        for (c, binds, g, _) in chain {
            let step = match g {
                Some(g) => Stmt::If(g.clone(), Box::new(inc.clone()), Box::new(Stmt::Null)),
                None => inc.clone(),
            };
            let mut b = binds.clone();
            b.push(step);
            out.push(Stmt::If(c.clone(), Box::new(Stmt::Block(None, b)), Box::new(Stmt::Null)));
        }
        let ctl = self.unique_ctl(sc, q, "case", l);
        out.extend(self.unique_count_checks(sc, q, ctl, ce, has_default, l));
        out
    }
}
