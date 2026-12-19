//! The type operator `type(...)` (IEEE 1800-2017 6.23): type references
//! in declarations and casts, and comparisons of type references.

use super::*;

impl Elab {
    /// the type referred to by `type(e)`: the type of an expression (not
    /// evaluated), or a data type given as `ExprKind::Type`
    pub(super) fn type_of_ref(&mut self, sc: &ScopeRef, e: &ast::Expr) -> R<Rc<Ty>> {
        if let AK::Type(dt) = &e.k {
            return self.resolve_type(sc, dt);
        }
        // the expression is elaborated for its type only: temporaries it
        // creates are never used
        let (x, t) = self.select_or_expr(sc, e)?;
        if x.ct.is_some() || x.cls.is_some() {
            return Ok(self.expr_ty(&x));
        }
        if matches!(e.k, AK::Id(_) | AK::Scoped(..) | AK::Member(..) | AK::Index(..)) {
            return Ok(t);
        }
        if x.real {
            return Ok(Rc::new(Ty { w: 64, s: true, two: true, kind: VKind::Real, dims: vec![], elem: None, strukt: None, enm: None, cont: None, un: vec![], cls: None, vif: None, tn: None }));
        }
        if x.st {
            return Ok(Rc::new(Ty { w: STR_W, s: false, two: true, kind: VKind::Str, dims: vec![], elem: None, strukt: None, enm: None, cont: None, un: vec![], cls: None, vif: None, tn: None }));
        }
        // an operator expression: a vector of the expression's
        // self-determined width and signedness
        let t = self.expr_ty(&x);
        Ok(t)
    }

    /// the value (1 bit, constant) of a comparison of two type references
    /// `type(a) == type(b)` (also !=, ===, !==): types are equal when they
    /// are matching types (6.22.1)
    pub(super) fn type_compare(&mut self, sc: &ScopeRef, op: &str, a: &ast::Expr, b: &ast::Expr, l: Loc) -> R<Option<Expr>> {
        let (AK::Type(da), AK::Type(db)) = (&a.k, &b.k) else {
            if matches!(a.k, AK::Type(_)) || matches!(b.k, AK::Type(_)) {
                return err(l, format!("a type reference can only be compared ({}) with another type reference", op));
            }
            return Ok(None);
        };
        let eq = match op {
            "==" | "===" => true,
            "!=" | "!==" => false,
            _ => return err(l, format!("operator {} on type references", op)),
        };
        let ta = self.resolve_type(sc, da)?;
        let tb = self.resolve_type(sc, db)?;
        let m = types_match(&ta, &tb);
        Ok(Some(Expr::konst(1, false, V::from_u64(1, (m == eq) as u64))))
    }

    /// `case (type(T))` with type references as items: the statement of the
    /// first item whose type matches, else the default (decided at
    /// elaboration)
    pub(super) fn type_case(&mut self, sc: &ScopeRef, sel: &ast::DataType, items: &[(Option<Vec<ast::Expr>>, ast::Stmt)], l: Loc) -> R<Stmt> {
        let ts = self.resolve_type(sc, sel)?;
        let mut default = None;
        for (labels, body) in items {
            match labels {
                None => default = Some(body),
                Some(ls) => {
                    for x in ls {
                        let AK::Type(dt) = &x.k else {
                            return err(x.loc, "the items of a case statement on a type reference must be type references");
                        };
                        let t = self.resolve_type(sc, dt)?;
                        if types_match(&ts, &t) {
                            return self.stmt(sc, body);
                        }
                    }
                }
            }
        }
        match default {
            Some(b) => self.stmt(sc, b),
            None => Ok(Stmt::Line(l, Box::new(Stmt::Null))),
        }
    }
}

/// matching types (6.22.1): the same built-in or user-defined type, or
/// packed arrays with the same element type, signing and bounds
pub(super) fn types_match(a: &Ty, b: &Ty) -> bool {
    let rc_eq = |x: &Option<Rc<StructInfo>>, y: &Option<Rc<StructInfo>>| match (x, y) {
        (Some(x), Some(y)) => Rc::ptr_eq(x, y),
        (None, None) => true,
        _ => false,
    };
    let en_eq = match (&a.enm, &b.enm) {
        (Some(x), Some(y)) => Rc::ptr_eq(x, y),
        (None, None) => true,
        _ => false,
    };
    let el_eq = match (&a.elem, &b.elem) {
        (Some(x), Some(y)) => types_match(x, y),
        (None, None) => true,
        _ => false,
    };
    let cont_eq = match (&a.cont, &b.cont) {
        (Some(x), Some(y)) => {
            types_match(&x.elem, &y.elem)
                && format!("{:?}", x.ct) == format!("{:?}", y.ct)
                && match (&x.key, &y.key) {
                    (Some(p), Some(q)) => types_match(p, q),
                    (None, None) => true,
                    _ => false,
                }
        }
        (None, None) => true,
        _ => false,
    };
    a.kind == b.kind
        && a.w == b.w
        && a.s == b.s
        && a.two == b.two
        && a.dims == b.dims
        && a.cls == b.cls
        && a.vif == b.vif
        && a.tn == b.tn
        && format!("{:?}", a.un) == format!("{:?}", b.un)
        && rc_eq(&a.strukt, &b.strukt)
        && en_eq
        && el_eq
        && cont_eq
}
