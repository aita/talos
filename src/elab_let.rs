//! `let` declarations (IEEE 1800-2017 11.12).
//!
//! A let is expanded where it is used: the actual arguments replace the
//! formal arguments in a copy of the body (typed formals are cast to their
//! type), and the result is elaborated in place of the let expression.
//! Names in the body of a let declared in a package refer to the package.

use super::*;

impl Elab {
    /// declare `let` in scope `sc`
    pub(super) fn let_declare(&mut self, sc: &ScopeRef, d: &Rc<ast::LetDecl>) -> R<()> {
        let mut seen = std::collections::HashSet::new();
        for p in &d.ports {
            if !seen.insert(p.name.as_str()) {
                return err(d.loc, format!("let {}: argument {} is declared more than once", d.name, p.name));
            }
        }
        self.declare(sc, &d.name, Sym::Let(d.clone(), Rc::downgrade(sc)), d.loc)
    }

    /// the expansion of `e` if it is a let expression (a reference to or a
    /// call of a let), None otherwise
    pub(super) fn let_expand(&mut self, sc: &ScopeRef, e: &ast::Expr) -> R<Option<ast::Expr>> {
        let (callee, args): (&ast::Expr, &[Option<ast::Expr>]) = match &e.k {
            AK::Id(_) | AK::Scoped(..) => (e, &[]),
            AK::Call(f, a) if matches!(f.k, AK::Id(_) | AK::Scoped(..)) => (f, a.as_slice()),
            _ => return Ok(None),
        };
        let sym = match &callee.k {
            AK::Id(n) => lookup(sc, n),
            AK::Scoped(p, n) => match self.packages.get(p) {
                Some(ps) => lookup_here(&ps.borrow(), n, &|_| true),
                None => None,
            },
            _ => None,
        };
        let Some(Sym::Let(d, dsc)) = sym else {
            return Ok(None);
        };
        let l = e.loc;
        if self.let_depth > 64 {
            return err(l, format!("let {} expands recursively", d.name));
        }
        // bind the actual arguments to the formals
        let mut actual: Vec<Option<ast::Expr>> = vec![None; d.ports.len()];
        let mut named = false;
        for (k, a) in args.iter().enumerate() {
            match a.as_ref().map(|a| &a.k) {
                Some(AK::NamedArg(n, v)) => {
                    named = true;
                    let Some(i) = d.ports.iter().position(|p| &p.name == n) else {
                        return err(l, format!("let {} has no argument {}", d.name, n));
                    };
                    if actual[i].is_some() {
                        return err(l, format!("argument {} of let {} is given more than once", n, d.name));
                    }
                    actual[i] = v.as_deref().cloned();
                }
                _ if named => return err(l, format!("let {}: a positional argument follows a named one", d.name)),
                other => {
                    if k >= d.ports.len() {
                        return err(l, format!("let {} takes {} argument(s), {} given", d.name, d.ports.len(), args.len()));
                    }
                    if other.is_some() {
                        actual[k] = a.clone();
                    }
                }
            }
        }
        let mut map: HashMap<String, ast::Expr> = HashMap::new();
        for (p, a) in d.ports.iter().zip(actual) {
            let a = match a.or_else(|| p.default.clone()) {
                Some(a) => a,
                None => return err(l, format!("argument {} of let {} has no value", p.name, d.name)),
            };
            let a = match &p.dt {
                // a typed formal: the actual is cast to its type
                Some(dt) => {
                    let mut dt = dt.clone();
                    if matches!(dt.kind, TypeKind::Implicit) {
                        dt.kind = TypeKind::Base("logic");
                    }
                    let al = a_loc(&a, l);
                    ast::mk(AK::Cast(Box::new(ast::Cast::Type(dt)), Box::new(a)), al)
                }
                None => a,
            };
            map.insert(p.name.clone(), a);
        }
        // names of a let declared in a package refer to the package
        let pkg = dsc.upgrade().and_then(|ds| self.packages.iter().find(|(_, s)| Rc::ptr_eq(s, &ds)).map(|(n, s)| (n.clone(), s.clone())));
        let body = elab_sva::map_ast(&d.body, &mut |x| match &x.k {
            AK::Id(n) => {
                if let Some(a) = map.get(n) {
                    return Ok(Some(a.clone()));
                }
                if let Some((pn, ps)) = &pkg {
                    if lookup_here(&ps.borrow(), n, &|_| true).is_some() {
                        return Ok(Some(ast::mk(AK::Scoped(pn.clone(), n.clone()), x.loc)));
                    }
                }
                Ok(None)
            }
            _ => Ok(None),
        })?;
        let body = match &pkg {
            // functions called in the body of a package let
            Some((pn, ps)) => elab_sva::map_ast(&body, &mut |x| match &x.k {
                AK::Call(f, a) => match &f.k {
                    AK::Id(n) if lookup_here(&ps.borrow(), n, &|_| true).is_some() => {
                        let f = ast::mk(AK::Scoped(pn.clone(), n.clone()), f.loc);
                        Ok(Some(ast::mk(AK::Call(Box::new(f), a.clone()), x.loc)))
                    }
                    _ => Ok(None),
                },
                _ => Ok(None),
            })?,
            None => body,
        };
        Ok(Some(body))
    }

    /// elaborate a let expression
    pub(super) fn let_expr(&mut self, sc: &ScopeRef, x: &ast::Expr) -> R<Expr> {
        self.let_depth += 1;
        let r = self.expr(sc, x);
        self.let_depth -= 1;
        r
    }
}

fn a_loc(a: &ast::Expr, l: Loc) -> Loc {
    if a.loc.line == 0 {
        l
    } else {
        a.loc
    }
}
