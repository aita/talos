//! Elaboration of covergroups (IEEE 1800-2017 §19) into `cover::CoverDesign`.
//!
//! A child module of `elab`. A covergroup declaration is registered in phase
//! A of its scope (its name becomes a type; constructor and sample
//! arguments become hidden variables in a child scope) and its body is
//! elaborated in phase C, when every variable of the scope is declared.
//! Handles, `new`, the covergroup methods and option assignments are
//! rewritten into `$__cg_*` system calls executed by `cover.rs`.

use super::*;
use crate::ast::{BinsSpec, CgEvent, CgOption, Covergroup, SelectExpr};
use crate::cover::{BArr, BKind, BSpec, BinDef, CpDef, CrossDef, NewSite, Opt, OptDefs, Rng, Sel, StepDef, XBinDef, CROSS_BIT};

#[derive(Default)]
pub struct CoverCtx {
    /// handle type of each covergroup type, by type id
    markers: Vec<Rc<Ty>>,
    /// per type id: scope of the arguments, declaration, item names (coverpoints, crosses)
    types: Vec<(ScopeRef, Rc<Covergroup>, Vec<String>, Vec<String>)>,
    /// declaration -> group
    decls: Vec<(*const Covergroup, usize)>,
    /// name of the module being elaborated
    pub unit: String,
    /// per group: declared name and module
    gnames: Vec<(String, String)>,
    /// sampling events that use constructor arguments: type id, event terms
    site_events: Vec<(usize, Vec<EvTerm>, Loc)>,
}

/// `e` with the variables of `m` replaced by expressions; None if `e` uses
/// a variable of `bad` or a construct not handled here
pub(super) fn subst_vars(e: &Expr, m: &[(VarId, Expr)], bad: &[VarId]) -> Option<Expr> {
    let b = |x: &Expr| subst_vars(x, m, bad).map(Box::new);
    let k = match &e.k {
        EK::Var(v) => {
            if let Some((_, x)) = m.iter().find(|p| p.0 == *v) {
                let mut x = to_width(x.clone(), e.w);
                x.s = e.s;
                return Some(x);
            }
            if bad.contains(v) {
                return None;
            }
            EK::Var(*v)
        }
        EK::Const(_) => e.k.clone(),
        EK::Slice { base, idx, mul, c } => EK::Slice {
            base: b(base)?,
            idx: match idx {
                Some(i) => Some(b(i)?),
                None => None,
            },
            mul: *mul,
            c: *c,
        },
        EK::Un(o, a) => EK::Un(*o, b(a)?),
        EK::Bin(o, x, y) => EK::Bin(*o, b(x)?, b(y)?),
        EK::Cond(x, y, z) => EK::Cond(b(x)?, b(y)?, b(z)?),
        EK::Ext(a) => EK::Ext(b(a)?),
        EK::Concat(l) => EK::Concat(l.iter().map(|x| subst_vars(x, m, bad)).collect::<Option<Vec<_>>>()?),
        EK::Elem(v, ix) if !m.iter().any(|p| p.0 == *v) && !bad.contains(v) => EK::Elem(*v, ix.iter().map(|x| subst_vars(x, m, bad)).collect::<Option<Vec<_>>>()?),
        _ => {
            let mut r = Vec::new();
            expr_reads(e, &mut r, &Design::default());
            if r.iter().any(|s| bad.contains(&s.var) || m.iter().any(|p| p.0 == s.var)) {
                return None;
            }
            e.k.clone()
        }
    };
    Some(Expr { k, ..e.clone() })
}

/// put `tick` before every `return` of a function or task body
fn tick_on_return(s: &mut Stmt, tick: &Stmt) {
    match s {
        Stmt::Return(_) => {
            let r = std::mem::replace(s, Stmt::Null);
            *s = Stmt::Block(None, vec![tick.clone(), r]);
        }
        Stmt::Block(_, l) | Stmt::Fork(_, l) => l.iter_mut().for_each(|x| tick_on_return(x, tick)),
        Stmt::If(_, a, b) => {
            tick_on_return(a, tick);
            tick_on_return(b, tick);
        }
        Stmt::Case(_, _, arms, d) => {
            arms.iter_mut().for_each(|(_, x)| tick_on_return(x, tick));
            tick_on_return(d, tick);
        }
        Stmt::For(a, _, b, c) => {
            tick_on_return(a, tick);
            tick_on_return(b, tick);
            tick_on_return(c, tick);
        }
        Stmt::While(_, b) | Stmt::DoWhile(b, _) | Stmt::Repeat(_, b) | Stmt::Forever(b) | Stmt::Timed(_, b) | Stmt::Wait(_, b) | Stmt::Line(_, b) => tick_on_return(b, tick),
        _ => {}
    }
}

/// scopes and value tuple layout of a cross body
struct XCtx {
    xsc: ScopeRef,
    wsc: ScopeRef,
    wvars: Vec<VarId>,
    offs: Vec<u32>,
}

fn sel_has_set(s: &SelectExpr) -> bool {
    match s {
        SelectExpr::Set(..) => true,
        SelectExpr::Not(a) | SelectExpr::With(a, ..) => sel_has_set(a),
        SelectExpr::And(a, b) | SelectExpr::Or(a, b) => sel_has_set(a) || sel_has_set(b),
        SelectExpr::Binsof(..) => false,
    }
}

fn point_name(cp: &ast::Coverpoint, k: usize) -> String {
    match (&cp.name, &cp.e.k) {
        (Some(n), _) => n.clone(),
        (None, AK::Id(n)) => n.clone(),
        _ => format!("cp{}", k),
    }
}

fn cross_name(x: &ast::Cross) -> String {
    x.name.clone().unwrap_or_else(|| x.items.join("_x_"))
}

fn is_new(e: &ast::Expr) -> Option<Vec<Option<ast::Expr>>> {
    match &e.k {
        AK::Id(n) if n == "new" => Some(vec![]),
        AK::Call(f, a) if matches!(&f.k, AK::Id(n) if n == "new") => Some(a.clone()),
        AK::ClassNew(a) => Some(a.clone()),
        _ => None,
    }
}

fn int(n: i64) -> Expr {
    Expr::int32(n)
}

fn real_e(k: EK) -> Expr {
    let mut e = Expr::new(k, 64, true);
    e.real = true;
    e
}

impl Elab {
    fn cg_marker(&self, t: &Rc<Ty>) -> Option<usize> {
        self.cover.markers.iter().position(|m| Rc::ptr_eq(m, t))
    }

    /// the covergroup type named by a declaration's data type
    fn cg_type_of(&mut self, sc: &ScopeRef, dt: &ast::DataType) -> R<Option<usize>> {
        let sym = match &dt.kind {
            TypeKind::Named(None, n) => lookup_type(sc, n),
            TypeKind::Named(Some(p), n) => self.pkg_lookup(p, n, dt.loc).ok().flatten(),
            _ => None,
        };
        Ok(match sym {
            Some(Sym::Type(t)) => self.cg_marker(&t),
            _ => None,
        })
    }

    /// a covergroup handle expression: (value, type id)
    fn cg_handle(&mut self, sc: &ScopeRef, e: &ast::Expr) -> R<Option<(Expr, usize)>> {
        let mut root = e;
        let mut hier = false;
        loop {
            match &root.k {
                AK::Index(b, _) => root = b,
                AK::Member(b, _) => {
                    root = b;
                    hier = true;
                }
                _ => break,
            }
        }
        // cheap check first: a covergroup variable, or a hierarchical name
        match &root.k {
            AK::Id(n) => match lookup(sc, n) {
                Some(Sym::Var(v)) if !hier => {
                    if self.cg_marker(&self.var_ty[v as usize].clone()).is_none() {
                        return Ok(None);
                    }
                }
                Some(Sym::Scope(_)) if hier => {}
                // a covergroup embedded in a class: `cg`, `obj.cg`, `this.cg`
                Some(Sym::Prop(_, t)) if !hier => {
                    if self.cg_marker(&t).is_none() {
                        return Ok(None);
                    }
                }
                Some(Sym::Prop(_, t)) if hier && t.cls.is_some() => {}
                Some(Sym::Var(v)) if hier && self.var_ty[v as usize].cls.is_some() => {}
                _ => return Ok(None),
            },
            _ => return Ok(None),
        }
        Ok(match self.select(sc, e) {
            Ok((x, t)) => self.cg_marker(&t).map(|ty| (x, ty)),
            Err(_) => None,
        })
    }

    /// phase A: register a covergroup type
    pub(super) fn cover_declare(&mut self, sc: &ScopeRef, cg: &Rc<Covergroup>) -> R<()> {
        self.cover_declare_in(sc, cg, None).map(|_| ())
    }

    /// a covergroup embedded in class `c` (declared in the class scope `sc`):
    /// its type is anonymous and its name is a property holding the instance.
    /// The instance's object is a hidden first constructor argument, bound
    /// to `this` in the covergroup's scope whenever the instance is built or
    /// sampled. Returns the type of the property.
    pub(super) fn cover_declare_class(&mut self, sc: &ScopeRef, cg: &Rc<Covergroup>, c: u32) -> R<Rc<Ty>> {
        self.cover_declare_in(sc, cg, Some(c))
    }

    /// `covergroup extends NAME` in class `cname` (IEEE 1800-2023 19.4.1):
    /// the covergroup NAME inherited from the base class with the options,
    /// coverpoints and crosses of `cg` (which replace those of the same
    /// name), the property holding it, and its type in the base class
    pub(super) fn cover_extend(&mut self, sc: &ScopeRef, cg: &Covergroup, cname: &str) -> R<(Rc<Covergroup>, u32, usize)> {
        let base = match sc.borrow().tbl.get(&cg.name) {
            Some(Sym::Prop(i, t)) => self.cg_marker(t).map(|m| (*i, m)),
            _ => None,
        };
        let Some((idx, ty)) = base else {
            return err(cg.loc, format!("class {} inherits no covergroup {} to extend", cname, cg.name));
        };
        let mut all = (*self.cover.types[ty].1).clone();
        all.loc = cg.loc;
        all.opts.extend(cg.opts.iter().cloned());
        for (k, p) in cg.points.iter().enumerate() {
            // (an unnamed coverpoint of an expression never replaces one)
            let n = point_name(p, k);
            let named = p.name.is_some() || matches!(p.e.k, AK::Id(_));
            match (0..all.points.len()).find(|&i| named && point_name(&all.points[i], i) == n) {
                Some(i) => all.points[i] = p.clone(),
                None => all.points.push(p.clone()),
            }
        }
        for x in &cg.crosses {
            match all.crosses.iter().position(|y| cross_name(y) == cross_name(x)) {
                Some(i) => all.crosses[i] = x.clone(),
                None => all.crosses.push(x.clone()),
            }
        }
        Ok((Rc::new(all), idx, ty))
    }

    fn cover_declare_in(&mut self, sc: &ScopeRef, cg: &Rc<Covergroup>, owner: Option<u32>) -> R<Rc<Ty>> {
        let ptr = Rc::as_ptr(cg);
        let group = match self.cover.decls.iter().find(|d| d.0 == ptr) {
            Some(d) => d.1,
            None => {
                self.d.cover.groups.push(cg.name.clone());
                let g = self.d.cover.groups.len() - 1;
                // covergroup types of the same name in different modules are
                // kept apart and reported as module::name
                let unit = self.cover.unit.clone();
                if self.cover.gnames.iter().any(|(n, u)| *n == cg.name && *u != unit) {
                    for (i, (n, u)) in self.cover.gnames.iter().enumerate() {
                        if *n == cg.name {
                            self.d.cover.groups[i] = format!("{}::{}", u, n);
                        }
                    }
                    self.d.cover.groups[g] = format!("{}::{}", unit, cg.name);
                }
                self.cover.gnames.push((cg.name.clone(), unit));
                self.cover.decls.push((ptr, g));
                g
            }
        };
        let id = self.d.cover.types.len();
        let csc = new_scope(Some(sc), &hname(sc, &cg.name));
        let mut formals = Vec::new();
        if let Some(c) = owner {
            // not a handle variable: an instance does not keep its object alive
            let t = Rc::new(Ty { cls: Some(c), ..Ty::bits(64, false, true) });
            let v = self.make_var(&csc, "this", &t, vec![], false, cg.loc);
            self.declare(&csc, "this", Sym::Var(v), cg.loc)?;
            formals.push((false, v));
        }
        for a in &cg.args {
            let (t, ud) = self.decl_type(&csc, &a.dt, &a.udims, cg.loc)?;
            if !ud.is_empty() || t.cont.is_some() {
                return err(cg.loc, format!("covergroup {}: array argument {} is not supported", cg.name, a.name));
            }
            let v = self.make_var(&csc, &a.name, &t, vec![], false, cg.loc);
            self.declare(&csc, &a.name, Sym::Var(v), cg.loc)?;
            formals.push((a.dir != "input", v));
        }
        let mut sample_args = Vec::new();
        if let CgEvent::Sample(args) = &cg.event {
            for a in args {
                let (t, ud) = self.decl_type(&csc, &a.dt, &a.udims, cg.loc)?;
                if !ud.is_empty() || t.cont.is_some() {
                    return err(cg.loc, format!("covergroup {}: array sample argument {} is not supported", cg.name, a.name));
                }
                let v = self.make_var(&csc, &a.name, &t, vec![], false, cg.loc);
                self.declare(&csc, &a.name, Sym::Var(v), cg.loc)?;
                sample_args.push(v);
            }
        }
        let path = sc.borrow().path.clone();
        self.d.cover.types.push(crate::cover::CgType { name: cg.name.clone(), group, scope: path, loc: cg.loc, formals, sample_args, owner: owner.is_some(), ..Default::default() });
        let marker = Rc::new(Ty::bits(64, false, true));
        let tname = if owner.is_some() { format!("{}$cg", cg.name) } else { cg.name.clone() };
        self.declare(sc, &tname, Sym::Type(marker.clone()), cg.loc)?;
        self.cover.markers.push(marker.clone());
        let mut pnames: Vec<String> = cg.points.iter().enumerate().map(|(k, p)| point_name(p, k)).collect();
        // variables crossed without a coverpoint get an implicit one (see cover_body)
        for x in &cg.crosses {
            for it in &x.items {
                if !pnames.contains(it) {
                    pnames.push(it.clone());
                }
            }
        }
        let xnames = cg.crosses.iter().map(cross_name).collect();
        self.cover.types.push((csc, cg.clone(), pnames, xnames));
        let _ = id;
        Ok(marker)
    }

    fn cg_opts(&mut self, sc: &ScopeRef, opts: &[CgOption]) -> R<OptDefs> {
        let mut out = Vec::new();
        for o in opts {
            let k = match Opt::from_name(&o.name) {
                Some(k) => k,
                None => return err(o.loc, format!("unknown coverage option {}", o.name)),
            };
            let e = self.expr(sc, &o.val)?;
            let e = if k == Opt::RealInterval { to_real(e) } else if e.real { Expr::new(EK::FromReal(Box::new(e)), 32, true) } else { self_det(e) };
            out.push((k, o.type_opt, e));
        }
        Ok(out)
    }

    fn cg_rngs(&mut self, sc: &ScopeRef, l: &[ast::Expr]) -> R<Vec<Rng>> {
        let mut out = Vec::new();
        for x in l {
            match &x.k {
                AK::ValRange(a, b) => {
                    let bound = |el: &mut Elab, e: &ast::Expr| -> R<Option<Expr>> {
                        Ok(match e.k {
                            AK::Dollar => None,
                            _ => Some(self_det(el.expr(sc, e)?)),
                        })
                    };
                    let lo = bound(self, a)?;
                    let hi = bound(self, b)?;
                    out.push(Rng::Range(lo, hi));
                }
                _ => out.push(Rng::Val(self_det(self.expr(sc, x)?))),
            }
        }
        Ok(out)
    }

    /// `bins b = array`: the elements of a fixed-size unpacked array, a
    /// queue or a dynamic array (§19.5.1, set_covergroup_expression)
    fn cg_array_rngs(&mut self, sc: &ScopeRef, x: &ast::Expr, bname: &str) -> R<Vec<Rng>> {
        if let AK::Id(n) = &x.k {
            if let Some(Sym::Var(v)) = lookup(sc, n) {
                let var = &self.d.vars[v as usize];
                if var.ct.is_none() && var.udims.len() == 1 {
                    let (a, b) = var.udims[0];
                    let idx: Vec<i64> = if a <= b { (a..=b).collect() } else { (b..=a).rev().collect() };
                    let mut out = Vec::new();
                    for i in idx {
                        let num = ast::mk(AK::Num(crate::parser::parse_number(x.loc, &i.to_string()).unwrap()), x.loc);
                        let el = ast::mk(AK::Index(Box::new(x.clone()), Box::new(num)), x.loc);
                        out.push(Rng::Val(self_det(self.expr(sc, &el)?)));
                    }
                    return Ok(out);
                }
            }
        }
        let e = self.expr(sc, x)?;
        match &e.ct {
            Some(c) if matches!(c.kind, CKind::Queue(_) | CKind::Dyn) && c.econt.is_none() && !c.ereal => Ok(vec![Rng::Arr(e)]),
            Some(_) => err(x.loc, format!("bins {}: the array must be a fixed-size array, queue or dynamic array of integral values", bname)),
            None => Ok(vec![Rng::Val(self_det(e))]),
        }
    }

    /// phase C: elaborate the body of the covergroup declared by `cg` in `sc`
    pub(super) fn cover_body(&mut self, sc: &ScopeRef, cg: &Rc<Covergroup>) -> R<()> {
        let path = sc.borrow().path.clone();
        let id = match (0..self.cover.types.len()).rev().find(|&i| Rc::ptr_eq(&self.cover.types[i].1, cg) && self.d.cover.types[i].scope == path) {
            Some(i) => i,
            None => return Ok(()),
        };
        let csc = self.cover.types[id].0.clone();
        let l = cg.loc;
        // sampling event
        let owner = self.d.cover.types[id].owner;
        match &cg.event {
            CgEvent::Clock(ast::EventSpec::Events(evs)) if owner && self.cg_class_event(&csc, evs).is_some() => {
                // an event property of the object: sampled when it is triggered
                self.d.cover.types[id].ev_prop = self.cg_class_event(&csc, evs);
            }
            CgEvent::Clock(ast::EventSpec::Events(evs)) if owner && self.ev_uses_obj(&csc, id, evs)? => {
                // depends on the object (and maybe on constructor arguments):
                // checked per instance, with `this` and the arguments bound
                let terms = self.ev_terms(&csc, evs)?;
                let mut reads = Vec::new();
                for t in &terms {
                    crate::ir::expr_reads(&t.e, &mut reads, &self.d);
                    if let Some(c) = &t.iff {
                        crate::ir::expr_reads(c, &mut reads, &self.d);
                    }
                }
                let refs: Vec<VarId> = self.d.cover.types[id].formals.iter().filter(|f| f.0).map(|f| f.1).collect();
                let per_site = reads.iter().any(|r| refs.contains(&r.var));
                self.d.cover.types[id].obj_ev = terms.clone();
                if per_site {
                    // ref arguments: one process per `new` call, also waiting
                    // for changes of the actuals
                    self.cover.site_events.push((id, terms, l));
                    for site in 0..self.d.cover.sites.len() {
                        if self.d.cover.sites[site].ty == id {
                            self.cg_site_proc(id, site)?;
                        }
                    }
                } else {
                    self.cg_obj_procs(id, 0, id, &terms, &[], l);
                }
            }
            CgEvent::Clock(ast::EventSpec::Events(evs)) if self.ev_uses_args(&csc, id, evs)? => {
                // an event using constructor arguments: one process per `new`
                let terms = self.ev_terms(&csc, evs)?;
                self.cover.site_events.push((id, terms, l));
                for site in 0..self.d.cover.sites.len() {
                    if self.d.cover.sites[site].ty == id {
                        self.cg_site_proc(id, site)?;
                    }
                }
            }
            CgEvent::Clock(ast::EventSpec::Events(evs)) => {
                let terms = self.ev_terms(&csc, evs)?;
                let name = format!("{}.{}.__sample", path, cg.name);
                let tick = Stmt::Sys("$__cg_tick".into(), vec![SysArg::E(int(id as i64))], Rc::from(path.as_str()), l);
                if terms.iter().all(|t| matches!(t.e.k, EK::Var(v) if !self.d.vars[v as usize].is_array()) && t.iff.is_none()) {
                    let sens: Vec<Sens> = terms
                        .iter()
                        .map(|t| match t.e.k {
                            EK::Var(v) => Sens { var: v, edge: t.edge, elem: None },
                            _ => unreachable!(),
                        })
                        .collect();
                    self.add_proc(Proc { kind: PK::Always, body: tick, name, loc: l, sens: Some(normalize_sens_keep_edges(sens)), run_at_start: false });
                } else {
                    let body = Stmt::Timed(Timing::Event(terms), Box::new(tick));
                    self.add_proc(Proc { kind: PK::Always, body, name, loc: l, sens: None, run_at_start: true });
                }
            }
            CgEvent::Clock(ast::EventSpec::Star) => return err(l, "@* is not a valid covergroup sampling event"),
            CgEvent::Block(begin, fname) => {
                let fe = match lookup_func(sc, fname) {
                    Some(Sym::Func(fe)) => fe,
                    _ => return err(l, format!("covergroup {}: @@({} {}): unknown task or function", cg.name, if *begin { "begin" } else { "end" }, fname)),
                };
                let fid = self.func_ir(&fe)? as usize;
                let tick = Stmt::Sys("$__cg_tick".into(), vec![SysArg::E(int(id as i64))], Rc::from(path.as_str()), l);
                let mut body = std::mem::replace(&mut self.d.funcs[fid].body, Stmt::Null);
                if !*begin {
                    // an early `return` also ends the execution of the body
                    tick_on_return(&mut body, &tick);
                }
                self.d.funcs[fid].body = Stmt::Block(None, if *begin { vec![tick, body] } else { vec![body, tick] });
            }
            _ => {}
        }
        let opts = self.cg_opts(&csc, &cg.opts)?;
        // coverpoints
        let mut points = Vec::new();
        for (k, cp) in cg.points.iter().enumerate() {
            let name = point_name(cp, k);
            let (mut e, t) = self.select_or_expr(&csc, &cp.e)?;
            let mut enm = t.enm.clone();
            // a real coverpoint (IEEE 1800-2023 §19.5): explicit bins only
            let real = e.real && cp.dt.is_none();
            if !real && (e.real || e.ct.is_some() || t.kind != VKind::Logic) {
                return err(cp.loc, format!("coverpoint {}: only integral and real coverpoints are supported", name));
            }
            if real {
                for b in &cp.bins {
                    if b.arr.is_some() && !matches!(b.spec, BinsSpec::Values(_)) || b.with.is_some() || b.wildcard || matches!(b.spec, BinsSpec::Trans(_)) {
                        return err(b.loc, format!("coverpoint {}: bin {}: with, wildcard, transition and array default bins are not supported on a real coverpoint", name, b.name));
                    }
                }
            }
            e = self_det(e);
            if let Some(dt) = &cp.dt {
                let ct = self.resolve_type(&csc, dt)?;
                e = to_width(e, ct.w);
                e.s = ct.s;
                enm = ct.enm.clone();
            }
            if e.w > crate::cover::MAX_CP_W {
                return err(cp.loc, format!("coverpoint {}: coverpoints wider than {} bits are not supported", name, crate::cover::MAX_CP_W));
            }
            let iff = match &cp.iff {
                Some(x) => Some(self_det(self.expr(&csc, x)?)),
                None => None,
            };
            // `item` of with clauses
            let isc = new_scope(Some(&csc), &format!("{}.{}", csc.borrow().path, name));
            let item = if cp.bins.iter().any(|b| b.with.is_some()) {
                let it = Rc::new(Ty { enm: enm.clone(), ..Ty::bits(e.w, e.s, true) });
                let v = self.make_var(&isc, "item", &it, vec![], false, cp.loc);
                self.declare(&isc, "item", Sym::Var(v), cp.loc)?;
                Some(v)
            } else {
                None
            };
            let mut bins = Vec::new();
            for b in &cp.bins {
                let kind = match b.kind {
                    "bins" => BKind::Bins,
                    "ignore_bins" => BKind::Ignore,
                    _ => BKind::Illegal,
                };
                let arr = match &b.arr {
                    None => BArr::One,
                    Some(None) => BArr::Each,
                    Some(Some(n)) => BArr::Count(self_det(self.expr(&csc, n)?)),
                };
                let spec = match &b.spec {
                    BinsSpec::Values(l) => BSpec::Values(self.cg_rngs(&csc, l)?),
                    BinsSpec::Default => BSpec::Default,
                    BinsSpec::DefaultSeq => BSpec::DefaultSeq,
                    BinsSpec::Point(p) if *p == name => BSpec::Domain,
                    BinsSpec::Point(p) => return err(b.loc, format!("bins {}: {} is not this coverpoint", b.name, p)),
                    BinsSpec::Expr(x) => BSpec::Values(self.cg_array_rngs(&csc, x, &b.name)?),
                    BinsSpec::Trans(sets) => {
                        let mut out = Vec::new();
                        for set in sets {
                            let mut steps = Vec::new();
                            for st in set {
                                let vs = self.cg_rngs(&csc, &st.set)?;
                                let (rep, lo, hi) = match &st.rep {
                                    None => (ast::RepKind::Consec, int(1), int(1)),
                                    Some((k, lo, hi)) => {
                                        let lo = self_det(self.expr(&csc, lo)?);
                                        let hi = match hi {
                                            Some(h) => self_det(self.expr(&csc, h)?),
                                            None => lo.clone(),
                                        };
                                        (*k, lo, hi)
                                    }
                                };
                                steps.push(StepDef { set: vs, rep, lo, hi });
                            }
                            out.push(steps);
                        }
                        BSpec::Trans(out)
                    }
                };
                if matches!(spec, BSpec::Default | BSpec::DefaultSeq) && kind != BKind::Bins {
                    return err(b.loc, "default bins cannot be ignore_bins or illegal_bins");
                }
                if matches!(arr, BArr::Count(_)) && matches!(spec, BSpec::Trans(_)) {
                    return err(b.loc, format!("bins {}: fixed-size arrays of transition bins are not supported", b.name));
                }
                let with = match &b.with {
                    Some(w) => Some(self_det(self.expr(&isc, w)?)),
                    None => None,
                };
                let iff = match &b.iff {
                    Some(x) => Some(self_det(self.expr(&csc, x)?)),
                    None => None,
                };
                bins.push(BinDef { name: b.name.clone(), kind, wildcard: b.wildcard, arr, spec, with, iff, loc: b.loc });
            }
            let copts = self.cg_opts(&csc, &cp.opts)?;
            let (w, s) = if real { (64, false) } else { (e.w, e.s) };
            points.push(CpDef { name, loc: cp.loc, w, s, e, enm, iff, bins, opts: copts, item, real });
        }
        // crosses (variables in a cross get an implicit coverpoint)
        let mut crosses = Vec::new();
        for x in &cg.crosses {
            let name = cross_name(x);
            let mut items = Vec::new();
            for it in &x.items {
                let idx = match points.iter().position(|p| p.name == *it) {
                    Some(i) => i,
                    None => {
                        let ie = ast::mk(AK::Id(it.clone()), x.loc);
                        let (e, t) = match self.select(&csc, &ie) {
                            Ok(r) => r,
                            Err(_) => return err(x.loc, format!("cross {}: {} is neither a coverpoint nor a variable", name, it)),
                        };
                        if e.real || t.kind != VKind::Logic || e.w > crate::cover::MAX_CP_W {
                            return err(x.loc, format!("cross {}: {} is not an integral variable of at most {} bits", name, it, crate::cover::MAX_CP_W));
                        }
                        let e = self_det(e);
                        points.push(CpDef { name: it.clone(), loc: x.loc, w: e.w, s: e.s, e, enm: t.enm.clone(), iff: None, bins: vec![], opts: vec![], item: None, real: false });
                        points.len() - 1
                    }
                };
                items.push(idx);
            }
            let iff = match &x.iff {
                Some(c) => Some(self_det(self.expr(&csc, c)?)),
                None => None,
            };
            let xc = self.cross_ctx(&csc, x, &name, &items, &points)?;
            let mut bins = Vec::new();
            for b in &x.bins {
                let kind = match b.kind {
                    "bins" => BKind::Bins,
                    "ignore_bins" => BKind::Ignore,
                    _ => BKind::Illegal,
                };
                let sel = self.cg_select(&xc, &b.sel, &x.items, &name)?;
                let iff = match &b.iff {
                    Some(c) => Some(self_det(self.expr(&csc, c)?)),
                    None => None,
                };
                bins.push(XBinDef { name: b.name.clone(), arr: b.arr, kind, sel, iff, loc: b.loc });
            }
            let xopts = self.cg_opts(&csc, &x.opts)?;
            crosses.push(CrossDef { name, loc: x.loc, items, iff, bins, opts: xopts });
        }
        let t = &mut self.d.cover.types[id];
        t.opts = opts;
        t.points = points;
        t.crosses = crosses;
        Ok(())
    }

    /// `@(e)` / `@(this.e)` where `e` is an event property: its index
    fn cg_class_event(&mut self, csc: &ScopeRef, evs: &[(ast::Edge, ast::Expr, Option<ast::Expr>)]) -> Option<u32> {
        let x = match evs {
            [(ast::Edge::Any, x, None)] => x,
            _ => return None,
        };
        let n = match &x.k {
            AK::Id(n) => n,
            AK::Member(b, n) if matches!(&b.k, AK::Id(t) if t == "this") => n,
            _ => return None,
        };
        match lookup(csc, n) {
            Some(Sym::Prop(idx, t)) if t.kind == VKind::Event => Some(idx),
            _ => None,
        }
    }

    /// the scopes of a cross body: functions and the CrossValType /
    /// CrossQueueType types (§19.6.1.1), and the coverpoint value variables
    /// of `with` clauses
    fn cross_ctx(&mut self, csc: &ScopeRef, x: &ast::Cross, name: &str, items: &[usize], points: &[CpDef]) -> R<XCtx> {
        let path = format!("{}.{}", csc.borrow().path, name);
        let xsc = new_scope(Some(csc), &path);
        let wsc = new_scope(Some(&xsc), &path);
        let l = x.loc;
        let mut wvars = Vec::new();
        let mut offs = vec![0u32; items.len()];
        let mut off = 0;
        for (k, &i) in items.iter().enumerate().rev() {
            offs[k] = off;
            off += points[i].w;
        }
        let mut fields = Vec::new();
        for (k, &i) in items.iter().enumerate() {
            let cp = &points[i];
            let t = Rc::new(Ty { enm: cp.enm.clone(), ..Ty::bits(cp.w, cp.s, true) });
            let v = self.make_var(&wsc, &x.items[k], &t, vec![], false, l);
            self.declare(&wsc, &x.items[k], Sym::Var(v), l)?;
            wvars.push(v);
            let num = |n: i64| ast::mk(AK::Num(crate::parser::parse_number(l, &n.to_string()).unwrap()), l);
            let packed = if cp.w > 1 { vec![(num(cp.w as i64 - 1), num(0))] } else { vec![] };
            fields.push(ast::StructField { dt: ast::DataType { kind: ast::TypeKind::Base("bit"), signed: Some(cp.s), packed, loc: l }, name: x.items[k].clone(), udims: vec![], init: None });
        }
        let uses_sets = x.bins.iter().any(|b| sel_has_set(&b.sel));
        if uses_sets || !x.funcs.is_empty() {
            let vt = ast::DataType { kind: ast::TypeKind::Struct { packed: true, union: false, tagged: false, fields }, signed: None, packed: vec![], loc: l };
            let (t, _) = self.resolve_type_un(&xsc, &vt)?;
            self.declare(&xsc, "CrossValType", Sym::Type(t), l)?;
            let qt = ast::DataType { kind: ast::TypeKind::Named(None, "CrossValType".into()), signed: None, packed: vec![], loc: l };
            let (t, _) = self.resolve_type_un(&xsc, &qt)?;
            let un = self.uds(&xsc, &[ast::UDim::Queue(None)])?;
            self.declare(&xsc, "CrossQueueType", Sym::Type(Rc::new(Ty { un, ..(*t).clone() })), l)?;
            for f in &x.funcs {
                let fe = Rc::new(RefCell::new(FEntry { def: Rc::new(f.clone()), scope: xsc.clone(), id: None, cls: None, is_static: false, slot: None, pure_: false, body: None }));
                self.declare(&xsc, &f.name, Sym::Func(fe), f.loc)?;
            }
        }
        Ok(XCtx { xsc, wsc, wvars, offs })
    }

    fn cg_select(&mut self, xc: &XCtx, s: &SelectExpr, items: &[String], xname: &str) -> R<Sel> {
        let sc = &xc.xsc;
        let matches = |el: &mut Elab, m: &Option<ast::Expr>| -> R<Option<Option<Expr>>> {
            Ok(match m {
                None => None,
                Some(e) if matches!(e.k, AK::Dollar) => Some(None),
                Some(e) => Some(Some(self_det(el.expr(sc, e)?))),
            })
        };
        Ok(match s {
            SelectExpr::Binsof(p, b, is, l) => {
                let i = match items.iter().position(|x| x == p) {
                    Some(i) => i,
                    None => return err(*l, format!("cross {}: binsof({}): not an item of the cross", xname, p)),
                };
                let is = match is {
                    Some(l) => Some(self.cg_rngs(sc, l)?),
                    None => None,
                };
                Sel::Binsof(i, b.clone(), is)
            }
            SelectExpr::Not(a) => Sel::Not(Box::new(self.cg_select(xc, a, items, xname)?)),
            SelectExpr::And(a, b) => Sel::And(Box::new(self.cg_select(xc, a, items, xname)?), Box::new(self.cg_select(xc, b, items, xname)?)),
            SelectExpr::Or(a, b) => Sel::Or(Box::new(self.cg_select(xc, a, items, xname)?), Box::new(self.cg_select(xc, b, items, xname)?)),
            SelectExpr::With(a, e, m, _) => {
                let inner = self.cg_select(xc, a, items, xname)?;
                let c = self.expr(&xc.wsc, e)?;
                if c.real {
                    return err(e.loc, format!("cross {}: the with expression must be integral", xname));
                }
                let c = self_det(c);
                Sel::With(Box::new(inner), xc.wvars.clone(), c, matches(self, m)?)
            }
            SelectExpr::Set(e, m, l) => {
                if let AK::Id(n) = &e.k {
                    if n == xname && m.is_none() {
                        return Ok(Sel::All);
                    }
                }
                let x = self.expr(sc, e)?;
                match &x.ct {
                    Some(c) if matches!(c.kind, CKind::Queue(_) | CKind::Dyn) && c.econt.is_none() && !c.ereal => {}
                    _ => return err(*l, format!("cross {}: a cross set expression must be a queue of CrossValType value tuples", xname)),
                }
                let m = matches(self, m)?;
                Sel::Set(x, xc.offs.clone(), m)
            }
        })
    }

    /// does the sampling event of embedded covergroup type `ty` depend on
    /// its object (`this`, a property, or anything on the heap)?
    fn ev_uses_obj(&mut self, csc: &ScopeRef, ty: usize, evs: &[(ast::Edge, ast::Expr, Option<ast::Expr>)]) -> R<bool> {
        let this_v = self.d.cover.types[ty].formals[0].1;
        let terms = self.ev_terms(csc, evs)?;
        let mut r = Vec::new();
        for t in &terms {
            expr_reads(&t.e, &mut r, &self.d);
            if let Some(c) = &t.iff {
                expr_reads(c, &mut r, &self.d);
            }
        }
        Ok(r.iter().any(|s| s.var == this_v || Some(s.var) == self.d.heap_var))
    }

    /// the processes of an object-dependent sampling event (kind 0: of all
    /// instances of type `ty`, 1: of those created by `new` call site `id`).
    /// A checker waits for changes of the variables the event reads (other
    /// than the covergroup's arguments) and of `extra` (the ref actuals of
    /// the site); it checks the event of each instance ($__cg_obj_ev) after
    /// every change, as for a waiting `@`, and never wakes. When the event
    /// occurs for an instance, it marks the instance and changes a counter
    /// variable that wakes the sampler ($__cg_tick_obj).
    fn cg_obj_procs(&mut self, ty: usize, kind: i64, id: usize, terms: &[EvTerm], extra: &[Expr], l: Loc) {
        let formals: Vec<VarId> = self.d.cover.types[ty].formals.iter().map(|f| f.1).collect();
        let mut reads = Vec::new();
        for t in terms {
            expr_reads(&t.e, &mut reads, &self.d);
            if let Some(c) = &t.iff {
                expr_reads(c, &mut reads, &self.d);
            }
        }
        for x in extra {
            expr_reads(x, &mut reads, &self.d);
        }
        let mut vs: Vec<VarId> = reads.iter().map(|r| r.var).filter(|v| !formals.contains(v)).collect();
        vs.sort_unstable();
        vs.dedup();
        let path = self.d.cover.types[ty].scope.clone();
        let name = format!("{}.{}.__sample{}", path, self.d.cover.types[ty].name, if kind == 0 { String::new() } else { id.to_string() });
        let csc = self.cover.types[ty].0.clone();
        let t = Rc::new(Ty::bits(32, false, true));
        let hits = self.make_var(&csc, &format!("$hits{}_{}", kind, id), &t, vec![], false, l);
        let mut args = vec![int(kind), int(id as i64), int(hits as i64)];
        args.extend(vs.into_iter().map(|v| self.var_expr(v).0));
        let wait = vec![EvTerm { edge: Edge::Pos, e: Expr::new(EK::Sys("$__cg_obj_ev".into(), args), 1, false), iff: None }];
        self.add_proc(Proc { kind: PK::Always, body: Stmt::Timed(Timing::Event(wait), Box::new(Stmt::Null)), name: format!("{}_check", name), loc: l, sens: None, run_at_start: true });
        let tick = Stmt::Sys("$__cg_tick_obj".into(), vec![SysArg::E(int(kind)), SysArg::E(int(id as i64))], Rc::from(path.as_str()), l);
        self.add_proc(Proc { kind: PK::Always, body: tick, name, loc: l, sens: Some(vec![Sens { var: hits, edge: Edge::Any, elem: None }]), run_at_start: false });
    }

    /// does a sampling event use constructor arguments of type `ty`?
    fn ev_uses_args(&mut self, csc: &ScopeRef, ty: usize, evs: &[(ast::Edge, ast::Expr, Option<ast::Expr>)]) -> R<bool> {
        if self.d.cover.types[ty].formals.is_empty() {
            return Ok(false);
        }
        // (the object of an embedded covergroup is not a constructor argument)
        let skip = self.d.cover.types[ty].owner as usize;
        let fs: Vec<VarId> = self.d.cover.types[ty].formals.iter().skip(skip).map(|f| f.1).collect();
        let terms = self.ev_terms(csc, evs)?;
        let mut r = Vec::new();
        for t in &terms {
            expr_reads(&t.e, &mut r, &self.d);
            if let Some(c) = &t.iff {
                expr_reads(c, &mut r, &self.d);
            }
        }
        Ok(r.iter().any(|s| fs.contains(&s.var)))
    }

    /// the sampling process of the instances created by `new` call `site`:
    /// `ref` arguments in the event are replaced by their actuals; an `iff`
    /// using arguments is checked per instance when the event occurs
    fn cg_site_proc(&mut self, ty: usize, site: usize) -> R<()> {
        let (_, terms, l) = self.cover.site_events.iter().find(|x| x.0 == ty).cloned().unwrap();
        let formals = self.d.cover.types[ty].formals.clone();
        let refs = self.d.cover.sites[site].refs.clone();
        if !self.d.cover.types[ty].obj_ev.is_empty() {
            // an object-dependent event using ref arguments
            let extra: Vec<Expr> = refs.iter().flatten().cloned().collect();
            self.cg_obj_procs(ty, 1, site, &terms, &extra, l);
            return Ok(());
        }
        let m: Vec<(VarId, Expr)> = formals.iter().zip(&refs).filter_map(|((_, v), r)| r.clone().map(|e| (*v, e))).collect();
        let bad: Vec<VarId> = formals.iter().filter(|f| !f.0).map(|f| f.1).collect();
        let all: Vec<VarId> = formals.iter().map(|f| f.1).collect();
        let mut out = Vec::new();
        let mut guard = None;
        let n = terms.len();
        for t in terms {
            let e = match subst_vars(&t.e, &m, &bad) {
                Some(e) => e,
                None => return err(l, "covergroup sampling event: an event expression may use ref arguments only"),
            };
            let iff = match t.iff {
                Some(c) => match subst_vars(&c, &[], &all) {
                    Some(c) => Some(c),
                    None if n == 1 => {
                        guard = Some(c);
                        None
                    }
                    None => return err(l, "covergroup sampling event: iff with constructor arguments in an event with several terms"),
                },
                None => None,
            };
            out.push(EvTerm { edge: t.edge, e, iff });
        }
        let path = self.d.cover.types[ty].scope.clone();
        let mut a = vec![SysArg::E(int(site as i64))];
        if let Some(g) = guard {
            a.push(SysArg::E(g));
        }
        let tick = Stmt::Sys("$__cg_tick_site".into(), a, Rc::from(path.as_str()), l);
        let name = format!("{}.{}.__sample{}", path, self.d.cover.types[ty].name, site);
        self.add_proc(Proc { kind: PK::Always, body: Stmt::Timed(Timing::Event(out), Box::new(tick)), name, loc: l, sens: None, run_at_start: true });
        Ok(())
    }

    /// `new(args)` for covergroup type `ty`, creating an instance named `name`
    fn cover_new(&mut self, sc: &ScopeRef, ty: usize, args: &[Option<ast::Expr>], name: String, idx: Vec<Expr>, l: Loc) -> R<Expr> {
        let formals = self.d.cover.types[ty].formals.clone();
        let (csc, decl, _, _) = self.cover.types[ty].clone();
        let mut ins = vec![int(0)];
        let mut refs = Vec::new();
        // embedded covergroup: the object is the first input
        let off = self.d.cover.types[ty].owner as usize;
        if off == 1 {
            let this = match lookup(sc, "this") {
                Some(Sym::Var(v)) => self.var_expr(v).0,
                _ => return err(l, format!("the embedded covergroup {} must be created in a method of its class", decl.name)),
            };
            ins.push(to_width(this, 64));
            refs.push(None);
        }
        if args.len() + off > formals.len() {
            return err(l, format!("too many arguments to new() of covergroup {}", decl.name));
        }
        for (k, (is_ref, v)) in formals.iter().enumerate().skip(off) {
            let k = k - off;
            let (a, asc) = match args.get(k).cloned().flatten() {
                Some(a) => (a, sc.clone()),
                None => match decl.args[k].default.clone() {
                    Some(d) => (d, csc.clone()),
                    None => return err(l, format!("new() of covergroup {}: missing argument {}", decl.name, decl.args[k].name)),
                },
            };
            if *is_ref {
                let e = self.expr(&asc, &a)?;
                refs.push(Some(if e.real { e } else { self_det(e) }));
            } else {
                let t = self.var_ty[*v as usize].clone();
                let e = self.assign_rhs_ty(&asc, &t, &a)?;
                ins.push(e);
                refs.push(None);
            }
        }
        let site = self.d.cover.sites.len();
        ins[0] = int(site as i64);
        let nidx = idx.len();
        ins.extend(idx);
        self.d.cover.sites.push(NewSite { ty, name, nidx, refs, loc: l });
        if self.cover.site_events.iter().any(|x| x.0 == ty) {
            self.cg_site_proc(ty, site)?;
        }
        Ok(Expr::new(EK::Sys("$__cg_new".into(), ins), 64, false))
    }

    /// phase A: a module-level declaration of a covergroup handle; false if `d` is not one
    pub(super) fn cover_decl(&mut self, sc: &ScopeRef, d: &ast::Decl) -> R<bool> {
        let ty = match self.cg_type_of(sc, &d.dt)? {
            Some(t) => t,
            None => return Ok(false),
        };
        let v = self.declare_local(sc, d)?;
        if let Some(e) = &d.init {
            let s = self.cover_init(sc, v, ty, e, d.loc)?;
            let name = format!("{}.init", hname(sc, &d.name));
            self.add_proc(Proc { kind: PK::Initial, body: s, name, loc: d.loc, sens: None, run_at_start: true });
        }
        Ok(true)
    }

    /// a covergroup handle declared in a procedural block: its initialization
    pub(super) fn cover_local_decl(&mut self, sc: &ScopeRef, d: &ast::Decl) -> R<Option<Stmt>> {
        let ty = match self.cg_type_of(sc, &d.dt)? {
            Some(t) => t,
            None => return Ok(None),
        };
        let v = self.declare_local(sc, d)?;
        Ok(Some(match &d.init {
            Some(e) => self.cover_init(sc, v, ty, e, d.loc)?,
            None => Stmt::Null,
        }))
    }

    fn cover_init(&mut self, sc: &ScopeRef, v: VarId, ty: usize, e: &ast::Expr, l: Loc) -> R<Stmt> {
        let r = match is_new(e) {
            Some(args) => self.cover_new(sc, ty, &args, self.d.vars[v as usize].name.clone(), vec![], l)?,
            None if matches!(e.k, AK::Null) => Expr::konst(64, false, V::zero(64)),
            None => match self.cg_handle(sc, e)? {
                Some((x, _)) => x,
                None => return err(l, "a covergroup handle needs new(), null or another handle"),
            },
        };
        Ok(Stmt::Line(l, Box::new(Stmt::Assign(LV::Var(v), r))))
    }

    /// item code of a coverpoint or cross name in type `ty`
    fn cg_item(&self, ty: usize, n: &str) -> Option<i64> {
        let (_, _, p, x) = &self.cover.types[ty];
        if let Some(i) = p.iter().position(|y| y == n) {
            return Some(i as i64);
        }
        x.iter().position(|y| y == n).map(|i| i as i64 | CROSS_BIT)
    }

    /// assignments to covergroup handles and options; None: not one
    pub(super) fn cover_assign(&mut self, sc: &ScopeRef, lhs: &ast::Expr, rhs: &ast::Expr, l: Loc) -> R<Option<Stmt>> {
        // [handle.][item.]option.name = value
        if let AK::Member(o, opt) = &lhs.k {
            if let AK::Member(base, which) = &o.k {
                if which == "option" || which == "type_option" {
                    let (h, item) = match self.cg_handle(sc, base)? {
                        Some((h, _)) => (h, -1),
                        None => match &base.k {
                            AK::Member(hb, item) => match self.cg_handle(sc, hb)? {
                                Some((h, ty)) => match self.cg_item(ty, item) {
                                    Some(i) => (h, i),
                                    None => return err(l, format!("no coverpoint or cross {}", item)),
                                },
                                None => return Ok(None),
                            },
                            _ => return Ok(None),
                        },
                    };
                    let o = match Opt::from_name(opt) {
                        Some(o) => o,
                        None => return err(l, format!("unknown coverage option {}", opt)),
                    };
                    let v = self.expr(sc, rhs)?;
                    let v = if v.real { Expr::new(EK::FromReal(Box::new(v)), 32, true) } else { self_det(v) };
                    let path = sc.borrow().path.clone();
                    let a = vec![SysArg::E(h), SysArg::E(int(item)), SysArg::E(int(o.code())), SysArg::E(v), SysArg::E(int((which == "type_option") as i64))];
                    return Ok(Some(Stmt::Sys("$__cg_opt".into(), a, Rc::from(path.as_str()), l)));
                }
            }
        }
        let ty = match self.cg_handle(sc, lhs)? {
            Some((_, t)) => t,
            None => return Ok(None),
        };
        let (lv, _) = self.lval(sc, lhs)?;
        let r = match is_new(rhs) {
            Some(args) => {
                // default instance name: the handle's hierarchical name and indices
                let mut idx = Vec::new();
                let mut root = lhs;
                while let AK::Index(b, i) = &root.k {
                    idx.push(self_det(self.expr(sc, i)?));
                    root = b;
                }
                idx.reverse();
                let name = match &root.k {
                    AK::Id(n) => match lookup(sc, n) {
                        Some(Sym::Var(v)) => self.d.vars[v as usize].name.clone(),
                        _ => show_name(root),
                    },
                    _ => show_name(root),
                };
                self.cover_new(sc, ty, &args, name, idx, l)?
            }
            None if matches!(rhs.k, AK::Null) => Expr::konst(64, false, V::zero(64)),
            None => match self.cg_handle(sc, rhs)? {
                Some((x, _)) => x,
                None => return err(l, "a covergroup handle needs new(), null or another handle"),
            },
        };
        Ok(Some(Stmt::Line(l, Box::new(Stmt::Assign(lv, r)))))
    }

    /// covergroup, coverpoint and cross methods; None: `obj` is not a covergroup
    pub(super) fn cover_method(&mut self, sc: &ScopeRef, obj: &ast::Expr, m: &str, args: &[ast::Expr], l: Loc) -> R<Option<Expr>> {
        let (h, ty, item) = match self.cg_handle(sc, obj)? {
            Some((h, ty)) => (h, ty, -1),
            None => match &obj.k {
                AK::Member(b, it) => match self.cg_handle(sc, b)? {
                    Some((h, ty)) => match self.cg_item(ty, it) {
                        Some(i) => (h, ty, i),
                        None => return err(l, format!("covergroup {} has no coverpoint or cross {}", self.d.cover.types[ty].name, it)),
                    },
                    None => return Ok(None),
                },
                _ => return Ok(None),
            },
        };
        let tyname = self.d.cover.types[ty].name.clone();
        Ok(Some(match m {
            "sample" if item < 0 => {
                let formals = self.d.cover.types[ty].sample_args.clone();
                if args.len() != formals.len() {
                    return err(l, format!("{}.sample() takes {} argument(s)", tyname, formals.len()));
                }
                let mut a = vec![h];
                for (x, v) in args.iter().zip(formals) {
                    let t = self.var_ty[v as usize].clone();
                    a.push(self.assign_rhs_ty(sc, &t, x)?);
                }
                Expr::new(EK::Sys("$__cg_sample".into(), a), 1, false)
            }
            "get_coverage" | "get_inst_coverage" => {
                let mut a = vec![h, int((m == "get_inst_coverage") as i64), int(item)];
                match args.len() {
                    0 => {}
                    // get_coverage(ref int covered_bins, ref int total_bins) (§19.8)
                    2 => {
                        for x in args {
                            let (lv, _) = self.lval(sc, x)?;
                            a.push(lv_as_expr(&lv));
                        }
                    }
                    _ => return err(l, format!("{}() takes no or two (covered, total) arguments", m)),
                }
                real_e(EK::Sys("$__cg_cov".into(), a))
            }
            "start" | "stop" => Expr::new(EK::Sys("$__cg_ctl".into(), vec![h, int(item), int((m == "stop") as i64)]), 1, false),
            "set_inst_name" if item < 0 && args.len() == 1 => {
                let s = self.expr(sc, &args[0])?;
                Expr::new(EK::Sys("$__cg_name".into(), vec![h, self_det(s)]), 1, false)
            }
            _ => return err(l, format!("unsupported covergroup method {}", m)),
        }))
    }

    /// `cg::get_coverage()`
    pub(super) fn cover_static_call(&mut self, sc: &ScopeRef, f: &ast::Expr, l: Loc) -> R<Option<Expr>> {
        if let AK::Scoped(t, m) = &f.k {
            if let Some(Sym::Type(tt)) = lookup_type(sc, t) {
                if let Some(ty) = self.cg_marker(&tt) {
                    if m == "get_coverage" || m == "get_inst_coverage" {
                        return Ok(Some(real_e(EK::Sys("$__cg_tcov".into(), vec![int(ty as i64)]))));
                    }
                    return err(l, format!("unsupported static covergroup method {}::{}", t, m));
                }
            }
        }
        Ok(None)
    }

    /// `$get_coverage`, `$coverage_control` and friends
    pub(super) fn cover_sysfunc(&mut self, sc: &ScopeRef, name: &str, args: &[Option<ast::Expr>], l: Loc) -> R<Option<Expr>> {
        Ok(Some(match name {
            "$get_coverage" => real_e(EK::Sys("$__cg_total".into(), vec![])),
            "$coverage_control" => {
                // (control_constant, coverage_type, scope_def, modules_or_instance):
                // the scope arguments select instances for code coverage (the
                // control of functional coverage applies to every covergroup
                // instance)
                let c = match args.first() {
                    Some(Some(x)) => self_det(self.expr(sc, x)?),
                    _ => return err(l, "$coverage_control needs a control argument"),
                };
                let t = match args.get(1) {
                    Some(Some(x)) => self_det(self.expr(sc, x)?),
                    _ => return err(l, "$coverage_control needs a coverage type argument"),
                };
                let mut a = vec![c, t];
                self.cover_scope_args(sc, &args[2.min(args.len())..], l, &mut a)?;
                Expr::new(EK::Sys("$__cg_control".into(), a), 32, true)
            }
            // coverage databases (see cover_db.rs)
            "$coverage_get_max" | "$coverage_get" | "$coverage_merge" | "$coverage_save" | "$set_coverage_db_name" | "$load_coverage_db" => {
                let op = match name {
                    "$set_coverage_db_name" => 0,
                    "$load_coverage_db" => 1,
                    "$coverage_save" => 2,
                    "$coverage_merge" => 3,
                    "$coverage_get_max" => 4,
                    _ => 5,
                };
                let mut a = vec![int(op)];
                // $coverage_get(_max) take (type, scope_def, modules_or_instance)
                let need = if op == 2 || op == 3 { 2 } else { 1 };
                for x in args.iter().take(need) {
                    match x {
                        Some(x) => a.push(self_det(self.expr(sc, x)?)),
                        None => return err(l, format!("{}: missing argument", name)),
                    }
                }
                if a.len() != need + 1 {
                    return err(l, format!("{}: missing argument", name));
                }
                if op >= 4 {
                    self.cover_scope_args(sc, &args[1..], l, &mut a)?;
                }
                Expr::new(EK::Sys("$__cg_db".into(), a), 32, true)
            }
            _ => return Ok(None),
        }))
    }
}

impl Elab {
    /// the scope arguments `scope_def, modules_or_instance` of the coverage
    /// system functions, appended to `a` (whose second element is the
    /// coverage type) as `scope_def, kind, name, calling scope`: kind 0 the
    /// whole design (`$root` or no argument), 1 the hierarchical instance
    /// name `name`, 2 the string `name` (module names or an instance name);
    /// a code coverage type (or one known at run time only) enables code
    /// coverage (see codecov.rs)
    fn cover_scope_args(&mut self, sc: &ScopeRef, rest: &[Option<ast::Expr>], l: Loc, a: &mut Vec<Expr>) -> R<()> {
        let code = match &a[1].k {
            EK::Const(v) => crate::eval::to_i64(v, a[1].w, a[1].s).map_or(true, crate::codecov::is_code_type),
            _ => true,
        };
        if code {
            self.d.code_cov.wanted = true;
        }
        let s = |el: &mut Elab, t: &str| el.expr(sc, &ast::mk(AK::Str(t.to_string()), l));
        let def = match rest.first() {
            Some(Some(x)) => self_det(self.expr(sc, x)?),
            _ => int(11),
        };
        let (kind, name) = match rest.get(1) {
            Some(Some(x)) => match self.cover_scope_name(sc, x)? {
                Some(n) if n == "$root" => (0, s(self, "")?),
                Some(n) => (1, s(self, &n)?),
                None => (2, self.expr(sc, x)?),
            },
            _ => (0, s(self, "")?),
        };
        let caller = sc.borrow().path.clone();
        a.extend([def, int(kind), name, s(self, &caller)?]);
        Ok(())
    }

    /// a hierarchical instance name argument (`$root`, `u1`, `top.u1.g[0]`);
    /// None: an expression (a string)
    fn cover_scope_name(&mut self, sc: &ScopeRef, x: &ast::Expr) -> R<Option<String>> {
        Ok(match &x.k {
            AK::Id(n) if n == "$root" => Some(n.clone()),
            AK::SysCall(n, v) if n == "$root" && v.is_empty() => Some(n.clone()),
            AK::Id(n) => match lookup(sc, n) {
                Some(Sym::Var(_) | Sym::Const(..) | Sym::Prop(..)) => None,
                _ => Some(n.clone()),
            },
            AK::Member(b, m) => self.cover_scope_name(sc, b)?.map(|p| format!("{}.{}", p, m)),
            AK::Index(b, i) => match self.cover_scope_name(sc, b)? {
                Some(p) => Some(format!("{}[{}]", p, self.const_int(sc, i)?)),
                None => None,
            },
            _ => None,
        })
    }

    /// coverage system tasks; None: not one
    pub(super) fn cover_systask(&mut self, sc: &ScopeRef, name: &str, args: &[Option<ast::Expr>], l: Loc) -> R<Option<Stmt>> {
        Ok(match name {
            // a function called as a task: evaluate it for its effect
            "$coverage_control" | "$set_coverage_db_name" | "$load_coverage_db" | "$coverage_save" | "$coverage_merge" => {
                let e = self.cover_sysfunc(sc, name, args, l)?.unwrap();
                Some(Stmt::If(e, Box::new(Stmt::Null), Box::new(Stmt::Null)))
            }
            _ => None,
        })
    }
}
