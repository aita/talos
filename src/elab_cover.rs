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
            TypeKind::Named(None, n) => lookup(sc, n),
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

    fn cover_declare_in(&mut self, sc: &ScopeRef, cg: &Rc<Covergroup>, owner: Option<u32>) -> R<Rc<Ty>> {
        let ptr = Rc::as_ptr(cg);
        let group = match self.cover.decls.iter().find(|d| d.0 == ptr) {
            Some(d) => d.1,
            None => {
                self.d.cover.groups.push(cg.name.clone());
                let g = self.d.cover.groups.len() - 1;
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
            let e = if e.real { Expr::new(EK::FromReal(Box::new(e)), 32, true) } else { self_det(e) };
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
            CgEvent::Clock(ast::EventSpec::Events(evs)) => {
                let terms = self.ev_terms(&csc, evs)?;
                if owner {
                    let this_v = self.d.cover.types[id].formals[0].1;
                    let mut reads = Vec::new();
                    for t in &terms {
                        crate::ir::expr_reads(&t.e, &mut reads, &self.d);
                        if let Some(c) = &t.iff {
                            crate::ir::expr_reads(c, &mut reads, &self.d);
                        }
                    }
                    if reads.iter().any(|r| r.var == this_v || Some(r.var) == self.d.heap_var) {
                        return err(l, format!("covergroup {}: a sampling event of an embedded covergroup must be an event property or not depend on the object", cg.name));
                    }
                }
                let tick = Stmt::Sys("$__cg_tick".into(), vec![SysArg::E(int(id as i64))], Rc::from(path.as_str()), l);
                let name = format!("{}.{}.__sample", path, cg.name);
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
                let body = std::mem::replace(&mut self.d.funcs[fid].body, Stmt::Null);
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
            if e.real || e.ct.is_some() || t.kind != VKind::Logic {
                return err(cp.loc, format!("coverpoint {}: only integral coverpoints are supported", name));
            }
            e = self_det(e);
            if let Some(dt) = &cp.dt {
                let ct = self.resolve_type(&csc, dt)?;
                e = to_width(e, ct.w);
                e.s = ct.s;
                enm = ct.enm.clone();
            }
            if e.w > 64 {
                return err(cp.loc, format!("coverpoint {}: coverpoints wider than 64 bits are not supported", name));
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
                    BinsSpec::Expr(_) => return err(b.loc, format!("bins {}: bins from an array expression are not supported", b.name)),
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
            points.push(CpDef { name, loc: cp.loc, w: e.w, s: e.s, e, enm, iff, bins, opts: copts, item });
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
                        if e.real || t.kind != VKind::Logic || e.w > 64 {
                            return err(x.loc, format!("cross {}: {} is not an integral variable of at most 64 bits", name, it));
                        }
                        let e = self_det(e);
                        points.push(CpDef { name: it.clone(), loc: x.loc, w: e.w, s: e.s, e, enm: t.enm.clone(), iff: None, bins: vec![], opts: vec![], item: None });
                        points.len() - 1
                    }
                };
                items.push(idx);
            }
            let iff = match &x.iff {
                Some(c) => Some(self_det(self.expr(&csc, c)?)),
                None => None,
            };
            let mut bins = Vec::new();
            for b in &x.bins {
                let kind = match b.kind {
                    "bins" => BKind::Bins,
                    "ignore_bins" => BKind::Ignore,
                    _ => BKind::Illegal,
                };
                let sel = self.cg_select(&csc, &b.sel, &x.items, &name)?;
                let iff = match &b.iff {
                    Some(c) => Some(self_det(self.expr(&csc, c)?)),
                    None => None,
                };
                bins.push(XBinDef { name: b.name.clone(), kind, sel, iff, loc: b.loc });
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

    fn cg_select(&mut self, sc: &ScopeRef, s: &SelectExpr, items: &[String], xname: &str) -> R<Sel> {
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
            SelectExpr::Not(a) => Sel::Not(Box::new(self.cg_select(sc, a, items, xname)?)),
            SelectExpr::And(a, b) => Sel::And(Box::new(self.cg_select(sc, a, items, xname)?), Box::new(self.cg_select(sc, b, items, xname)?)),
            SelectExpr::Or(a, b) => Sel::Or(Box::new(self.cg_select(sc, a, items, xname)?), Box::new(self.cg_select(sc, b, items, xname)?)),
        })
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
                    let a = vec![SysArg::E(h), SysArg::E(int(item)), SysArg::E(int(o.code())), SysArg::E(v)];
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
                if !args.is_empty() {
                    return err(l, format!("{}() with covered/total arguments is not supported", m));
                }
                real_e(EK::Sys("$__cg_cov".into(), vec![h, int((m == "get_inst_coverage") as i64), int(item)]))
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
            if let Some(Sym::Type(tt)) = lookup(sc, t) {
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
                let c = match args.first() {
                    Some(Some(x)) => self_det(self.expr(sc, x)?),
                    _ => return err(l, "$coverage_control needs a control argument"),
                };
                Expr::new(EK::Sys("$__cg_control".into(), vec![c]), 32, true)
            }
            // coverage databases are not supported: report success / no data
            "$coverage_get_max" | "$coverage_get" | "$coverage_merge" | "$coverage_save" => Expr::int32(0),
            _ => return Ok(None),
        }))
    }
}

impl Elab {
    /// coverage system tasks; None: not one
    pub(super) fn cover_systask(&mut self, sc: &ScopeRef, name: &str, args: &[Option<ast::Expr>], l: Loc) -> R<Option<Stmt>> {
        Ok(match name {
            "$set_coverage_db_name" | "$load_coverage_db" => Some(Stmt::Null),
            // a function called as a task: evaluate it for its effect
            "$coverage_control" => {
                let e = self.cover_sysfunc(sc, name, args, l)?.unwrap();
                Some(Stmt::If(e, Box::new(Stmt::Null), Box::new(Stmt::Null)))
            }
            _ => None,
        })
    }
}
