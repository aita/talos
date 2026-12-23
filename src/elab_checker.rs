//! Checkers (a child module of `elab`, IEEE 1800-2017 §17).
//!
//! A checker instance is elaborated like the instance of a module made for
//! it: a formal argument whose actual is a value is a port of it (or the
//! variable itself), one whose actual is a constant a parameter. The others
//! are symbols and declarations put in the scope of the instance: an event
//! (`Sym::Event`, with the scope its names belong to), or a sequence or
//! property without arguments.
//!
//! In procedural code the assertions of the checker become procedural
//! concurrent assertions at the place of the instance; everything else in
//! it exists once, as for an instance outside procedural code (17.3).

use super::*;
use ast::{CheckerDecl, CheckerInst, EventSpec, PExpr, PropDecl};

/// what `instance` puts in the scope of a checker instance
pub(super) struct ChkScope {
    pub parent: ScopeRef,
    pub syms: Vec<(String, Sym)>,
}

#[derive(Default)]
pub(super) struct Checkers {
    /// for the next call of `instance`
    pub scope: Option<ChkScope>,
    /// elaborating a checker instance in procedural code: its assertions
    pub proc: Option<Vec<Stmt>>,
    /// procedural instances elaborated (a statement can be elaborated again)
    done: HashMap<String, Vec<Stmt>>,
    /// checker instances and the scope of the declaration of the checker:
    /// what a default clocking or disable and a sequence name is looked up in
    pub bounds: Vec<(String, String)>,
}

/// the scope (path) of the innermost checker instance `path` is in, and
/// that of the declaration of the checker
pub(super) fn bound_of<'a>(b: &'a [(String, String)], path: &str) -> Option<&'a (String, String)> {
    b.iter().filter(|x| elab_sva::in_scope(&x.0, path)).max_by_key(|x| x.0.len())
}

/// a declaration made in scope `at` is seen from `path`, as far as the
/// limits of checkers go
pub(super) fn visible(b: &[(String, String)], path: &str, at: &str) -> bool {
    match bound_of(b, path) {
        Some((inst, decl)) => elab_sva::in_scope(inst, at) || elab_sva::in_scope(at, decl),
        None => true,
    }
}

const CLOCK: &str = "$proc_clock";

fn id(n: &str, l: Loc) -> ast::Expr {
    ast::mk(AK::Id(n.to_string()), l)
}

fn clock_ev(l: Loc) -> EventSpec {
    EventSpec::Events(vec![(ast::Edge::Any, id(CLOCK, l), None)])
}

/// `$name` or `$name()`
fn is_sys(e: &ast::Expr, name: &str) -> bool {
    matches!(&e.k, AK::SysCall(n, a) if n == name && a.iter().all(|x| x.is_none()))
}

impl Elab {
    pub(super) fn checker_stmt(&mut self, sc: &ScopeRef, c: &CheckerInst) -> R<Stmt> {
        let path = hname(sc, &c.iname);
        if let Some(v) = self.chk.done.get(&path) {
            return Ok(Stmt::Block(None, v.clone()));
        }
        // the state of the procedure being elaborated
        let auto_locals = self.auto_locals.take();
        let static_autos = self.static_autos.take();
        let in_fork = std::mem::replace(&mut self.in_fork, 0);
        let fork_refs = std::mem::take(&mut self.fork_refs);
        let dollar = std::mem::take(&mut self.dollar);
        let outer = self.chk.proc.replace(Vec::new());
        let r = self.checker_inst(sc, c);
        let v = std::mem::replace(&mut self.chk.proc, outer).unwrap_or_default();
        self.auto_locals = auto_locals;
        self.static_autos = static_autos;
        self.in_fork = in_fork;
        self.fork_refs = fork_refs;
        self.dollar = dollar;
        r?;
        self.chk.done.insert(path, v.clone());
        Ok(Stmt::Block(None, v))
    }

    /// a concurrent assertion of a checker in procedural code
    pub(super) fn checker_assertion(&mut self, sc: &ScopeRef, a: &ast::ConcAssert) -> R<()> {
        let clock = lookup(sc, CLOCK).map(|_| clock_ev(a.loc));
        let prev = std::mem::replace(&mut self.sva.proc_ev, clock);
        let r = self.sva_proc_assert(sc, a);
        self.sva.proc_ev = prev;
        let s = r?;
        self.chk.proc.as_mut().unwrap().push(s);
        Ok(())
    }

    pub(super) fn checker_inst(&mut self, sc: &ScopeRef, c: &CheckerInst) -> R<()> {
        let l = c.loc;
        let sym = match &c.pkg {
            Some(p) => self.scoped_lookup(sc, p, &c.name, l)?,
            None => lookup(sc, &c.name),
        };
        let Some(Sym::Checker(decl, dsc)) = sym else {
            return err(l, format!("unknown checker {}", c.name));
        };
        let dsc = dsc.upgrade().unwrap_or_else(|| sc.clone());
        let path = hname(sc, &c.iname);
        if self.chk.bounds.iter().filter(|b| elab_sva::in_scope(&b.0, &path)).count() > 32 {
            return err(l, format!("checker instances nested too deeply (does {} instantiate itself?)", c.name));
        }
        let actuals = self.checker_actuals(sc, &decl, c)?;
        let outer_ev = self.sva.proc_ev.take();
        // (in a checker in procedural code: the clock of the procedure)
        let proc_ev = outer_ev.clone().or_else(|| lookup(sc, CLOCK).map(|_| clock_ev(l)));
        let mut syms = Vec::new();
        let mut m = decl.unit.clone();
        let mut inst = ast::Inst { mname: format!("$checker:{}", path), params: vec![], iname: c.iname.clone(), range: None, conns: vec![], implicit: vec![], loc: l };
        let r = decl.ports.iter().zip(actuals).try_for_each(|(p, a)| {
            // the context of the instance (17.2, 16.14.7)
            let mut from = sc;
            let a = match a {
                Some(a) => a,
                None => match &p.arg.default {
                    Some(d) => {
                        from = &dsc;
                        d.clone()
                    }
                    None => return err(l, format!("argument {} of checker {} is not connected", p.arg.name, c.name)),
                },
            };
            let a = match &a {
                PExpr::Bool(e) if is_sys(e, "$inferred_clock") => {
                    let here = sc.borrow().path.clone();
                    let Some(ev) = proc_ev.clone().filter(|_| self.chk.proc.is_some()).or_else(|| self.default_clock(&here)) else {
                        return err(l, format!("argument {} of checker {}: no clock to infer at the instance", p.arg.name, c.name));
                    };
                    syms.push((p.arg.name.clone(), Sym::Event(Rc::new(ev), sc.clone())));
                    return Ok(());
                }
                PExpr::Bool(e) if is_sys(e, "$inferred_disable") => {
                    from = sc;
                    let here = sc.borrow().path.clone();
                    PExpr::Bool(self.default_disable(&here).unwrap_or_else(|| ast::mk(AK::Num(crate::parser::parse_number(l, "1'b0").unwrap()), l)))
                }
                _ => a,
            };
            self.checker_arg(sc, from, &path, p, &a, &mut m, &mut inst, &mut syms)
        });
        if let (Ok(()), Some(ev), true) = (&r, &proc_ev, self.chk.proc.is_some()) {
            syms.push((CLOCK.into(), Sym::Event(Rc::new(ev.clone()), sc.clone())));
        }
        let r = r.and_then(|_| {
            m.items = checker_items(&decl, &m.items)?;
            self.chk.bounds.push((path.clone(), dsc.borrow().path.clone()));
            self.modules.insert(inst.mname.clone(), Rc::new(m));
            self.chk.scope = Some(ChkScope { parent: dsc.clone(), syms });
            self.instance(sc, &inst)
        });
        self.chk.scope = None;
        self.sva.proc_ev = outer_ev;
        r
    }

    /// the actual argument of every formal (None: the default)
    fn checker_actuals(&mut self, sc: &ScopeRef, d: &CheckerDecl, c: &CheckerInst) -> R<Vec<Option<PExpr>>> {
        let mut out: Vec<Option<PExpr>> = vec![None; d.ports.len()];
        let mut given = vec![false; d.ports.len()];
        let mut pos = 0;
        for (n, a) in &c.args {
            let k = match n {
                Some(n) => d.ports.iter().position(|p| p.arg.name == *n).ok_or_else(|| ElabError { loc: c.loc, msg: format!("checker {} has no argument {}", c.name, n) })?,
                None => {
                    pos += 1;
                    pos - 1
                }
            };
            if k >= out.len() {
                return err(c.loc, format!("too many arguments for checker {}", c.name));
            }
            if std::mem::replace(&mut given[k], true) {
                return err(c.loc, format!("argument {} of checker {} is connected more than once", d.ports[k].arg.name, c.name));
            }
            out[k] = a.clone();
        }
        if c.wild {
            for (k, p) in d.ports.iter().enumerate() {
                let n = &p.arg.name;
                let here = sc.borrow().path.clone();
                if !given[k] && (lookup(sc, n).is_some_and(|s| !matches!(s, Sym::Type(_))) || self.find_decl(&here, n).is_some()) {
                    out[k] = Some(PExpr::Bool(id(n, c.loc)));
                }
            }
        }
        Ok(out)
    }

    /// bind formal `p` to actual `a`, whose names belong to scope `from`
    /// (`sc`: the scope of the instance)
    #[allow(clippy::too_many_arguments)]
    fn checker_arg(&mut self, sc: &ScopeRef, from: &ScopeRef, path: &str, p: &ast::CheckerPort, a: &PExpr, m: &mut Module, inst: &mut ast::Inst, syms: &mut Vec<(String, Sym)>) -> R<()> {
        let (name, l) = (&p.arg.name, inst.loc);
        let here = from.borrow().path.clone();
        let is_decl = |el: &Elab, e: &ast::Expr| elab_sva::decl_ref(e).is_some_and(|r| el.find_decl(&here, &r.0).is_some()) && lookup(from, &elab_sva::decl_ref(e).unwrap().0).is_none();
        if let PExpr::Bool(e) = a {
            if let Some(ev) = elab_sva::event_arg(e) {
                if !matches!(p.arg.kind, "event" | "untyped") || p.output {
                    return err(l, format!("the actual of argument {} is an event expression", name));
                }
                syms.push((name.clone(), Sym::Event(Rc::new(ev), from.clone())));
                return Ok(());
            }
            if p.arg.kind == "event" {
                // (an event argument of the enclosing checker is one here too)
                let ev = match &e.k {
                    AK::Id(n) => match lookup(from, n) {
                        Some(s @ Sym::Event(..)) => Some(s),
                        _ => None,
                    },
                    _ => None,
                };
                syms.push((name.clone(), ev.unwrap_or_else(|| Sym::Event(Rc::new(EventSpec::Events(vec![(ast::Edge::Any, e.clone(), None)])), from.clone()))));
                return Ok(());
            }
        }
        let e = match a {
            PExpr::Bool(e) if !matches!(p.arg.kind, "sequence" | "property") && !is_decl(self, e) => e,
            _ if p.output => return err(l, format!("the actual of output argument {} must be a variable", name)),
            _ if p.arg.kind == "data" => return err(l, format!("the actual of argument {} must be an expression", name)),
            _ if p.arg.kind == "event" => return err(l, format!("the actual of argument {} must be an event", name)),
            _ => {
                let body = self.checker_prop(from, a, syms, l)?;
                let d = PropDecl { name: name.clone(), is_seq: p.arg.kind != "property", args: vec![], locals: vec![], body, loc: l };
                self.sva.decls.push((path.to_string(), name.clone(), Rc::new(d)));
                return Ok(());
            }
        };
        let port = |dt: Option<ast::DataType>, dir: &'static str| ast::Port { dir: Some(dir), kind: DKind::Var, dt, name: name.clone(), udims: p.udims.clone(), loc: p.loc, iface: None, default: None, ext: None, members: vec![] };
        if !p.output {
            if let (AK::Id(n), None) = (&e.k, &p.arg.ty) {
                match lookup(from, n) {
                    Some(Sym::Var(v)) if self.d.vars[v as usize].automatic => {}
                    Some(s @ (Sym::Var(_) | Sym::Const(..) | Sym::Scope(_) | Sym::Event(..))) => {
                        syms.push((name.clone(), s));
                        return Ok(());
                    }
                    _ => {}
                }
            }
            let param = |val: Option<ast::Expr>| ast::Param { name: name.clone(), dt: p.arg.ty.clone(), udims: vec![], val, local: false, is_type: false, type_val: None, type_restrict: None, spec: false, loc: p.loc };
            if matches!(e.k, AK::Dollar) {
                m.params.push(param(Some(e.clone())));
                return Ok(());
            }
            // an actual made of names of an array or a structure is typed by
            // the port
            let x = match self.expr(from, e) {
                Ok(x) => Some(x),
                Err(x) if p.arg.ty.is_none() => return Err(x),
                Err(_) => None,
            };
            if let Some(x) = &x {
                let mut reads = Vec::new();
                expr_reads(x, &mut reads, &self.d);
                if let Some(v) = reads.iter().find(|s| self.d.vars[s.var as usize].automatic) {
                    return err(l, format!("the automatic variable {} as an argument of a checker is not supported", self.d.vars[v.var as usize].name));
                }
                if p.udims.is_empty() && pure(x) && x.ct.is_none() && self.eval_const(x).is_ok() {
                    m.params.push(param(None));
                    let (x, t) = if x.st && !x.real {
                        (elab_str::to_target(x.clone(), true, STR_W), Rc::new(Ty { kind: VKind::Str, two: true, ..Ty::bits(STR_W, false, true) }))
                    } else if x.real {
                        (x.clone(), self.expr_ty(x))
                    } else {
                        (self_det(x.clone()), self.expr_ty(x))
                    };
                    let v = self.ceval(&x, l)?;
                    syms.push((format!("{}$value", name), Sym::Const(v, t)));
                    m.params.last_mut().unwrap().val = Some(id(&format!("{}$value", name), p.loc));
                    return Ok(());
                }
                if p.arg.ty.is_none() {
                    let t = self.expr_ty(x);
                    let tn = format!("{}$type", name);
                    syms.push((tn.clone(), Sym::Type(t)));
                    m.ports.push(port(Some(ast::DataType { kind: TypeKind::Named(None, tn), signed: None, packed: vec![], loc: p.loc }), "input"));
                }
            }
            if !Rc::ptr_eq(sc, from) {
                return err(l, format!("the default value of argument {} of a checker must be a constant or a variable", name));
            }
            if p.arg.ty.is_some() {
                m.ports.push(port(p.arg.ty.clone(), "input"));
            }
        } else {
            let dt = match &p.arg.ty {
                Some(t) => t.clone(),
                None => {
                    let t = self.lval(from, e)?.1;
                    let tn = format!("{}$type", name);
                    syms.push((tn.clone(), Sym::Type(t)));
                    ast::DataType { kind: TypeKind::Named(None, tn), signed: None, packed: vec![], loc: p.loc }
                }
            };
            m.ports.push(port(Some(dt), "output"));
        }
        inst.conns.push(ast::Conn::Named(name.clone(), Some(e.clone())));
        Ok(())
    }

    /// a sequence or property actual, with its names (of scope `from`)
    /// replaced by ones that stand for the same things in the checker
    fn checker_prop(&mut self, from: &ScopeRef, a: &PExpr, syms: &mut Vec<(String, Sym)>, l: Loc) -> R<PExpr> {
        let (p, locals) = self.sva_actual(from, a)?;
        if locals {
            return err(l, "a sequence or property with local variables as an argument of a checker is not supported");
        }
        let (mut ids, mut funcs) = (Vec::new(), Vec::new());
        elab_sva::p_ids(&p, &mut ids, &mut funcs);
        let mut map = HashMap::new();
        for n in ids {
            if let Some(s) = lookup(from, &n).filter(|_| !map.contains_key(&n)) {
                let as_n = format!("{}$arg{}", n, syms.len());
                syms.push((as_n.clone(), s));
                map.insert(n, PExpr::Bool(id(&as_n, l)));
            }
        }
        for n in funcs {
            if let Some(s) = lookup_func(from, &n) {
                syms.push((n, s));
            }
        }
        elab_sva::subst_p(&p, &map)
    }

    /// the event an identifier used as an event stands for, if it is an
    /// argument of a checker, and the scope of its names
    pub(super) fn checker_event(&self, sc: &ScopeRef, x: &ast::Expr) -> Option<(Rc<EventSpec>, ScopeRef)> {
        match &x.k {
            AK::Id(n) => match lookup(sc, n) {
                Some(Sym::Event(ev, s)) => Some((ev, s)),
                _ => None,
            },
            _ => None,
        }
    }
}

/// the items of a checker as those of a module: the variables an always_ff
/// procedure reads are sampled (17.5), and the free variables get random
/// values (17.7.2)
fn checker_items(d: &CheckerDecl, items: &[Item]) -> R<Vec<Item>> {
    let mut out = items.iter().map(|it| checker_item(d, it)).collect::<R<Vec<_>>>()?;
    if d.free.is_empty() {
        return Ok(out);
    }
    let l = d.unit.loc;
    let randomize = |names: Vec<&String>| {
        let f = ast::mk(AK::Scoped("std".into(), "randomize".into()), l);
        let e = ast::mk(AK::Call(Box::new(f), names.into_iter().map(|n| Some(id(n, l))).collect()), l);
        let null = || Box::new(ast::Stmt { s: SK::Null, loc: l });
        ast::Stmt { s: SK::If(e, null(), Some(null())), loc: l }
    };
    out.push(Item::Initial(randomize(d.free.iter().map(|f| &f.0).collect())));
    let vary: Vec<&String> = d.free.iter().filter(|f| !f.1).map(|f| &f.0).collect();
    if vary.is_empty() {
        return Ok(out);
    }
    let mut clocks: Vec<EventSpec> = Vec::new();
    for it in items {
        let ev = match it {
            Item::Always("always_ff", b) => elab_sva::proc_clock(b),
            Item::Clocking { ev, default: true, .. } => ev.clone(),
            Item::Assertion(a) => match &a.prop {
                PExpr::Clocked(ev, _) => Some(ev.clone()),
                _ => None,
            },
            _ => None,
        };
        if let Some(ev) = ev {
            let key = strip_locs(&ev);
            if !clocks.iter().any(|c| strip_locs(c) == key) {
                clocks.push(ev);
            }
        }
    }
    for ev in clocks {
        out.push(Item::Always("always", ast::Stmt { s: SK::Timed(ast::Timing::Event(ev), Box::new(randomize(vary.clone()))), loc: l }));
    }
    Ok(out)
}

fn strip_locs(ev: &EventSpec) -> String {
    crate::check::strip_locs(&format!("{:?}", ev))
}

/// an input argument cannot be assigned in the checker (17.2)
fn check_inputs(d: &CheckerDecl, it: &Item) -> R<()> {
    let mut v = Vec::new();
    match it {
        Item::Always(_, s) | Item::Initial(s) | Item::Final(s) => v = crate::check::assigned_roots(s),
        Item::ContAssign(a, ..) => crate::check::lv_roots(a, &mut |n| v.push((n.to_string(), a.loc))),
        _ => {}
    }
    match v.iter().find(|x| d.ports.iter().any(|p| !p.output && p.arg.name == x.0)) {
        Some((n, l)) => err(*l, format!("checker {}: the input argument {} cannot be assigned", d.unit.name, n)),
        None => Ok(()),
    }
}

fn checker_item(d: &CheckerDecl, it: &Item) -> R<Item> {
    check_inputs(d, it)?;
    let n = &d.unit.name;
    let bad = |l: Loc, what: &str| err(l, format!("checker {}: {} not allowed in a checker", n, what));
    let block = |b: &ast::GBlock| -> R<ast::GBlock> { Ok(ast::GBlock { items: b.items.iter().map(|x| checker_item(d, x)).collect::<R<_>>()?, ..b.clone() }) };
    Ok(match it {
        Item::Inst(i) => return bad(i.loc, "an instance of a module is"),
        Item::Gate(_, _, _, l) => return bad(*l, "a gate is"),
        Item::Nested(m) => return bad(m.loc, "a module declaration is"),
        Item::Class(c) => return bad(c.loc, "a class declaration is"),
        Item::Decl(x) if d.ports.iter().any(|p| p.arg.name == x.name) => return err(x.loc, format!("redeclaration of {}", x.name)),
        Item::Decl(x) if x.kind == DKind::Net => return bad(x.loc, "a net declaration is"),
        Item::Always("always", b) => return bad(b.loc, "a plain always procedure is"),
        Item::Always("always_ff", b) => Item::Always("always_ff", sample(b, &HashSet::new())?),
        Item::Assertion(a) if a.kind == "assume" && !d.free.is_empty() => {
            let (mut ids, mut f) = (Vec::new(), Vec::new());
            elab_sva::p_ids(&a.prop, &mut ids, &mut f);
            if let Some(v) = ids.iter().find(|i| d.free.iter().any(|x| x.0 == **i)) {
                return err(a.loc, format!("checker {}: assumptions about the free variable {} are not supported", n, v));
            }
            it.clone()
        }
        Item::GenFor(g) => Item::GenFor(ast::GenFor { items: g.items.iter().map(|x| checker_item(d, x)).collect::<R<_>>()?, ..g.clone() }),
        Item::GenIf(c, a, b) => Item::GenIf(c.clone(), block(a)?, b.as_ref().map(block).transpose()?),
        Item::GenCase(e, l) => Item::GenCase(e.clone(), l.iter().map(|(x, b)| Ok((x.clone(), block(b)?))).collect::<R<_>>()?),
        Item::GenBlock(b) => Item::GenBlock(block(b)?),
        _ => it.clone(),
    })
}

use std::collections::HashSet;

/// `$sampled` around the variables an expression reads (`own`: the ones
/// declared in the procedure, which are not sampled)
fn sample_e(e: &ast::Expr, own: &HashSet<String>) -> R<ast::Expr> {
    // a variable with its selects, whose indices do not name a variable of
    // the procedure
    fn chain<'a>(e: &'a ast::Expr, ix: &mut Vec<&'a ast::Expr>) -> Option<&'a str> {
        match &e.k {
            AK::Id(n) => Some(n),
            AK::Member(b, _) => chain(b, ix),
            AK::Index(b, i) => {
                ix.push(i);
                chain(b, ix)
            }
            AK::Range(b, i, j) | AK::IdxRange(b, i, j, _) => {
                ix.extend([&**i, &**j]);
                chain(b, ix)
            }
            _ => None,
        }
    }
    elab_sva::map_ast(e, &mut |x| {
        let mut ix = Vec::new();
        let Some(root) = chain(x, &mut ix) else {
            return Ok(match &x.k {
                // (sampled already, or not values)
                AK::SysCall(n, _) if matches!(n.as_str(), "$sampled" | "$past" | "$rose" | "$fell" | "$stable" | "$changed" | "$bits") => Some(x.clone()),
                _ => None,
            });
        };
        if own.contains(root) {
            return Ok(None);
        }
        let mut ids = Vec::new();
        ix.iter().for_each(|i| elab_sva::ast_ids(i, &mut ids));
        // (the indices read variables of the procedure as they are)
        ids.retain(|i| own.contains(i));
        ids.dedup();
        let args = std::iter::once(x.clone()).chain(ids.iter().map(|i| id(i, x.loc))).map(Some).collect();
        Ok(Some(ast::mk(AK::SysCall("$sampled".into(), args), x.loc)))
    })
}

fn sample(s: &ast::Stmt, own: &HashSet<String>) -> R<ast::Stmt> {
    let e = |x: &ast::Expr| sample_e(x, own);
    let b = |x: &ast::Stmt| -> R<Box<ast::Stmt>> { Ok(Box::new(sample(x, own)?)) };
    let oe = |x: &Option<ast::Expr>| x.as_ref().map(e).transpose();
    let root = |x: &ast::Expr| elab_sva::lv_root(x).map(|n| n.to_string());
    let k = match &s.s {
        SK::Block(n, decls, l) => {
            let mut own = own.clone();
            own.extend(decls.iter().map(|d| d.name.clone()));
            SK::Block(n.clone(), decls.clone(), l.iter().map(|x| sample(x, &own)).collect::<R<_>>()?)
        }
        SK::Assign(..) | SK::OpAssign(..) | SK::IncDec(..) => {
            let (SK::Assign(lhs, ..) | SK::OpAssign(lhs, ..) | SK::IncDec(lhs, _)) = &s.s else { unreachable!() };
            let local = root(lhs).is_some_and(|n| own.contains(&n));
            match &s.s {
                SK::Assign(a, x, nb, t) if *nb || local => SK::Assign(a.clone(), e(x)?, *nb, t.clone()),
                SK::OpAssign(a, o, x) if local => SK::OpAssign(a.clone(), o, e(x)?),
                SK::IncDec(..) if local => s.s.clone(),
                _ => return err(s.loc, "a blocking assignment to a checker variable is not allowed in always_ff"),
            }
        }
        SK::If(c, t, f) => SK::If(e(c)?, b(t)?, f.as_ref().map(|f| b(f)).transpose()?),
        SK::Case(k, x, items) => SK::Case(*k, e(x)?, items.iter().map(|(ls, st)| Ok((ls.as_ref().map(|l| l.iter().map(e).collect::<R<_>>()).transpose()?, sample(st, own)?))).collect::<R<_>>()?),
        SK::For(init, c, step, body) => {
            let mut own = own.clone();
            for i in init {
                if let SK::Block(_, d, _) = &i.s {
                    own.extend(d.iter().map(|d| d.name.clone()));
                }
                if let SK::Assign(a, ..) = &i.s {
                    own.extend(root(a));
                }
            }
            SK::For(init.clone(), c.as_ref().map(|c| sample_e(c, &own)).transpose()?, step.clone(), Box::new(sample(body, &own)?))
        }
        SK::Foreach(a, vars, body) => {
            let mut own = own.clone();
            own.extend(vars.iter().flatten().cloned());
            SK::Foreach(a.clone(), vars.clone(), Box::new(sample(body, &own)?))
        }
        SK::While(c, x) => SK::While(e(c)?, b(x)?),
        SK::DoWhile(x, c) => SK::DoWhile(b(x)?, e(c)?),
        SK::Repeat(c, x) => SK::Repeat(e(c)?, b(x)?),
        SK::Timed(t, x) => SK::Timed(t.clone(), b(x)?),
        SK::Qualified(q, x) => SK::Qualified(q, b(x)?),
        SK::SysTask(n, a) => SK::SysTask(n.clone(), a.iter().map(oe).collect::<R<_>>()?),
        SK::Assert(c, p, f, k, n) => SK::Assert(e(c)?, p.as_ref().map(|p| b(p)).transpose()?, f.as_ref().map(|f| b(f)).transpose()?, k, n.clone()),
        _ => s.s.clone(),
    };
    Ok(ast::Stmt { s: k, loc: s.loc })
}
