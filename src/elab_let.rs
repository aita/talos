//! `let` declarations (IEEE 1800-2017 11.12).
//!
//! A let is expanded where it is used: the actual arguments replace the
//! formal arguments in a copy of the body (typed formals are cast to their
//! type), and the result is elaborated in place of the let expression.
//! Names in the body that are not formal arguments are resolved in the
//! scope of the declaration (11.12): those of a let declared in a package
//! refer to the package; a name that a scope between the use and the
//! declaration redeclares is bound, under a private alias, to the symbol
//! it denotes where the let is declared.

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
    /// call of a let) and the scope to elaborate it in, None otherwise
    pub(super) fn let_expand(&mut self, sc: &ScopeRef, e: &ast::Expr) -> R<Option<(ast::Expr, ScopeRef)>> {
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
        let ds = dsc.upgrade();
        let pkg = ds.clone().and_then(|ds| self.packages.iter().find(|(_, s)| Rc::ptr_eq(s, &ds)).map(|(n, s)| (n.clone(), s.clone())));
        // other names of a let declared in a module or block that a scope
        // between the use and the declaration hides: aliases in a scope
        // of their own
        let mut aliases: Vec<(String, Sym)> = Vec::new();
        let mut alias = |n: &str, func: bool| -> Option<String> {
            let ds = ds.as_ref()?;
            if pkg.is_some() {
                return None;
            }
            let want = |x: &Sym| !func || matches!(x, Sym::Func(_));
            let mut s = sc.clone();
            let hidden = loop {
                if Rc::ptr_eq(&s, ds) {
                    break false;
                }
                if lookup_here(&s.borrow(), n, &want).is_some() {
                    break true;
                }
                let p = s.borrow().parent.clone();
                match p {
                    Some(p) => s = p,
                    None => break true,
                }
            };
            if !hidden {
                return None;
            }
            let sym = if func { lookup_func(ds, n) } else { lookup(ds, n) }?;
            let an = format!("{}$let{}", n, aliases.len());
            aliases.push((an.clone(), sym));
            Some(an)
        };
        let body = map_callees(&d.body, &mut |n| alias(n, true))?;
        let body = elab_sva::map_ast(&body, &mut |x| match &x.k {
            AK::Id(n) => {
                if let Some(a) = map.get(n) {
                    return Ok(Some(a.clone()));
                }
                if let Some((pn, ps)) = &pkg {
                    if lookup_here(&ps.borrow(), n, &|_| true).is_some() {
                        return Ok(Some(ast::mk(AK::Scoped(pn.clone(), n.clone()), x.loc)));
                    }
                }
                Ok(alias(n, false).map(|an| ast::mk(AK::Id(an), x.loc)))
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
        if aliases.is_empty() {
            return Ok(Some((body, sc.clone())));
        }
        let asc = new_scope(Some(sc), &sc.borrow().path.clone());
        for (an, sym) in aliases {
            asc.borrow_mut().tbl.insert(an, sym);
        }
        Ok(Some((body, asc)))
    }

    /// elaborate a let expression
    pub(super) fn let_expr(&mut self, sc: &ScopeRef, x: &ast::Expr) -> R<Expr> {
        self.let_depth += 1;
        let r = self.expr(sc, x);
        self.let_depth -= 1;
        r
    }
}

/// `e` with the names of the functions it calls renamed by `f`
fn map_callees(e: &ast::Expr, f: &mut dyn FnMut(&str) -> Option<String>) -> R<ast::Expr> {
    elab_sva::map_ast(e, &mut |x| match &x.k {
        AK::Call(fe, args) => {
            let fe = match &fe.k {
                AK::Id(n) => match f(n) {
                    Some(an) => Box::new(ast::mk(AK::Id(an), fe.loc)),
                    None => fe.clone(),
                },
                _ => fe.clone(),
            };
            let args = args.iter().map(|a| a.as_ref().map(|a| map_callees(a, &mut *f)).transpose()).collect::<R<_>>()?;
            Ok(Some(ast::mk(AK::Call(fe, args), x.loc)))
        }
        _ => Ok(None),
    })
}

fn a_loc(a: &ast::Expr, l: Loc) -> Loc {
    if a.loc.line == 0 {
        l
    } else {
        a.loc
    }
}
