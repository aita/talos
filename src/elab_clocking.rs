//! Elaboration of clocking blocks (IEEE 1800-2017 §14): clockvars, input
//! sampling with skews, synchronous drives, `@(cb)` and `##n` cycle delays.
//!
//! A child module of `elab`. A clocking block `cb` becomes a scope `cb`
//! holding one variable per clockvar (the sampled value of an input), an
//! event `$ev` (the clocking block event) and `$t`, the time of its last
//! clocking event, plus one process:
//!
//! ```text
//! forever begin
//!   @(clocking event);
//!   $__observed;              // continue in the Observed region
//!   cb.a = $sampled(a);       // #1step inputs: the value before the time step
//!   cb.b = b;                 // #0 inputs: the value in the Observed region
//!   cb.c = cb.$dc;            // #d inputs: a copy of c delayed by d
//!   cb.$t = $time;
//!   -> cb.$ev;                // @(cb) (14.13: triggered in the Observed region)
//! end
//! ```
//!
//! A synchronous drive `cb.o <= ##n v` is a non-blocking assignment to the
//! signal of `o` with the timing `Timing::Drive` (see `ir::ClkDrive`).

use super::*;
use crate::ast::{ClkDir, ClockingBody, EventSpec, Skew};

/// a clocking block
pub(super) struct Cb {
    /// the clocking block event (an event variable)
    ev: VarId,
    /// time (ticks) of the last clocking event; x before the first
    t: VarId,
}

/// an output clockvar: the signal it drives and its output skew (ticks)
#[derive(Clone)]
pub(super) struct CbOut {
    cb: usize,
    sig: LV,
    ty: Rc<Ty>,
    skew: Expr,
    /// an edge skew that is not the edge of the clocking event: see `ClkDrive::edge`
    edge: Option<(Vec<EvTerm>, Expr)>,
}

#[derive(Default)]
pub(super) struct ClkCtx {
    cbs: Vec<Cb>,
    /// clocking block scopes (by address) -> clocking block
    pub(super) scopes: HashMap<usize, usize>,
    /// output and inout clockvars (their variables)
    outs: HashMap<VarId, CbOut>,
    /// input-only clockvars
    ins: std::collections::HashSet<VarId>,
    /// default clocking of a scope path
    defaults: Vec<(String, usize)>,
    /// unnamed clocking blocks (by the address of their declaration)
    unnamed: HashMap<usize, usize>,
    /// clocking blocks made: scope and declaration (addresses)
    made: std::collections::HashSet<(usize, usize)>,
}

fn path_in(scope: &str, path: &str) -> bool {
    path == scope || path.starts_with(&format!("{}.", scope))
}

impl Elab {
    /// elaborate the clocking blocks among `items` (before the processes
    /// that use them), then the `default clocking` declarations
    ///
    /// `early`: before the generate blocks, whose processes can refer to the
    /// clocking blocks, those made of the variables of this scope only (the
    /// others can refer to what is in the instances and generate blocks)
    pub(super) fn clocking_blocks(&mut self, sc: &ScopeRef, items: &[Item], early: bool) -> R<()> {
        let local = |evs: &[(ast::Edge, ast::Expr, Option<ast::Expr>)], body: &ClockingBody| {
            let own = |e: &ast::Expr| matches!(&e.k, AK::Id(n) if matches!(lookup(sc, n), Some(Sym::Var(_))));
            evs.iter().all(|(_, e, c)| own(e) && c.as_ref().is_none_or(own)) && body.vars.iter().all(|v| own(v.expr.as_ref().unwrap_or(&ast::mk(AK::Id(v.name.clone()), v.loc))))
        };
        let skey = sc.as_ptr() as usize;
        for it in items {
            if let Item::Clocking { name, ev: Some(EventSpec::Events(evs)), default, body: Some(body), loc } = it {
                let key = (skey, Rc::as_ptr(body) as usize);
                if self.clk.made.contains(&key) || (early && !local(evs, body)) {
                    continue;
                }
                self.clk.made.insert(key);
                let k = self.clocking_block(sc, name.as_deref(), evs, body, *loc)?;
                if name.is_none() {
                    self.clk.unnamed.insert(Rc::as_ptr(body) as usize, k);
                }
                if *default {
                    let p = sc.borrow().path.clone();
                    self.clk.defaults.push((p, k));
                }
            }
        }
        if early {
            return Ok(());
        }
        for it in items {
            if let Item::Clocking { name: Some(n), ev: None, default: true, body: None, loc } = it {
                let k = match lookup(sc, n) {
                    Some(Sym::Scope(s)) => self.clk.scopes.get(&(s.as_ptr() as usize)).copied(),
                    _ => None,
                };
                let Some(k) = k else {
                    return err(*loc, format!("{} is not a clocking block", n));
                };
                let p = sc.borrow().path.clone();
                self.clk.defaults.push((p, k));
            }
        }
        Ok(())
    }

    fn clocking_block(&mut self, sc: &ScopeRef, name: Option<&str>, evs: &[(ast::Edge, ast::Expr, Option<ast::Expr>)], body: &Rc<ClockingBody>, l: Loc) -> R<usize> {
        let k = self.clk.cbs.len();
        let cname = match name {
            Some(n) => n.to_string(),
            None => format!("$clocking{}", k),
        };
        let path = hname(sc, &cname);
        let cbsc = new_scope(Some(sc), &path);
        if name.is_some() {
            self.declare(sc, &cname, Sym::Scope(cbsc.clone()), l)?;
        }
        self.clk.scopes.insert(cbsc.as_ptr() as usize, k);
        let evt = Rc::new(Ty { w: 64, s: false, two: true, kind: VKind::Event, ..Ty::bits(64, false, true) });
        let ev = self.make_var(&cbsc, "$ev", &evt, vec![], false, l);
        let t = self.make_var(&cbsc, "$t", &Rc::new(Ty::bits(64, false, false)), vec![], false, l);
        self.clk.cbs.push(Cb { ev, t });
        let terms = self.ev_terms(sc, evs)?;
        let mut samples = Vec::new();
        for cv in &body.vars {
            let sig = cv.expr.clone().unwrap_or_else(|| ast::mk(AK::Id(cv.name.clone()), cv.loc));
            let (_, st) = self.select_or_expr(sc, &sig)?;
            if st.cont.is_some() || st.cls.is_some() || st.vif.is_some() || !st.un.is_empty() || st.kind == VKind::Event {
                return err(cv.loc, format!("clockvar {} of an unsupported type", cv.name));
            }
            let v = self.make_var(&cbsc, &cv.name, &st, vec![], false, cv.loc);
            if cbsc.borrow().tbl.contains_key(&cv.name) {
                return err(cv.loc, format!("clockvar {} declared twice", cv.name));
            }
            cbsc.borrow_mut().tbl.insert(cv.name.clone(), Sym::Var(v));
            if cv.dir != ClkDir::Out {
                let zero = Skew::Delay(ast::mk(AK::Num(crate::parser::parse_number(cv.loc, "0").unwrap()), cv.loc));
                let skew = cv.in_skew.as_ref().or(body.def_in.as_ref());
                let x = match skew {
                    Some(Skew::Edge(e, inner)) => match self.edge_skew(sc, evs, *e, l)? {
                        // (an edge without a delay: the sample is taken at the edge, as with #0)
                        // the edge is that of the clocking event
                        None => self.clk_sample(sc, &cbsc, &path, cv, &sig, &st, Some(inner.as_deref().unwrap_or(&zero)))?,
                        Some((ce, level)) => {
                            // sampled at the last such edge of the clock
                            // signal: a process keeps that sample
                            let hold = self.make_var(&cbsc, &format!("$h_{}", cv.name), &st, vec![], false, cv.loc);
                            let at_edge = self.clk_sample(sc, &cbsc, &path, cv, &sig, &st, Some(inner.as_deref().unwrap_or(&zero)))?;
                            let observed = !matches!(inner.as_deref(), Some(Skew::Step));
                            let mut stmts = vec![Stmt::Timed(Timing::Event(vec![EvTerm { edge: ir_edge(*e), e: ce.clone(), iff: None }]), Box::new(Stmt::Null))];
                            if observed {
                                stmts.push(Stmt::Timed(Timing::Delay(Expr::new(EK::Sys("$__observed".into(), vec![]), 64, false)), Box::new(Stmt::Null)));
                            }
                            stmts.push(Stmt::Assign(LV::Var(hold), at_edge.clone()));
                            let name = format!("{}.{}.edge", path, cv.name);
                            self.add_proc(Proc { kind: PK::Always, body: Stmt::Block(None, stmts), name, loc: cv.loc, sens: None, run_at_start: true });
                            let (he, _) = self.var_expr(hold);
                            match level {
                                // a clocking event on any edge: when it is
                                // the requested one, the sample is taken now
                                Some(c) => {
                                    let mut x = Expr::new(EK::Cond(Box::new(c), Box::new(at_edge), Box::new(he)), st.w, st.s);
                                    x.real = st.kind == VKind::Real;
                                    x
                                }
                                None => he,
                            }
                        }
                    },
                    other => self.clk_sample(sc, &cbsc, &path, cv, &sig, &st, other)?,
                };
                let x = if x.real || st.kind != VKind::Logic { x } else { to_width(x, st.w) };
                samples.push(Stmt::Assign(LV::Var(v), x));
            }
            if cv.dir == ClkDir::In {
                self.clk.ins.insert(v);
            } else {
                let (lv, lt) = self.lval(sc, &sig)?;
                let os = cv.out_skew.as_ref().or(body.def_out.as_ref());
                let (inner, edge) = match os {
                    Some(Skew::Edge(e, inner)) => {
                        let edge = self.edge_skew(sc, evs, *e, l)?.map(|(ce, level)| {
                            let cond = level.unwrap_or_else(|| Expr::konst(1, false, V::zero(1)));
                            (vec![EvTerm { edge: ir_edge(*e), e: ce, iff: None }], cond)
                        });
                        (inner.as_deref(), edge)
                    }
                    other => (other, None),
                };
                let skew = match inner {
                    None | Some(Skew::Step) | Some(Skew::Edge(..)) => Expr::konst(64, false, V::zero(64)),
                    Some(Skew::Delay(d)) => self.delay_expr(sc, d)?,
                };
                self.clk.outs.insert(v, CbOut { cb: k, sig: lv, ty: lt, skew, edge });
            }
        }
        // the process of the clocking block
        let now = Expr::new(EK::Sys("$time".into(), vec![]), 64, false);
        let (eve, _) = self.var_expr(ev);
        let mut stmts = vec![Stmt::Timed(Timing::Event(terms), Box::new(Stmt::Null)), Stmt::Timed(Timing::Delay(Expr::new(EK::Sys("$__observed".into(), vec![]), 64, false)), Box::new(Stmt::Null))];
        stmts.extend(samples);
        stmts.push(Stmt::Assign(LV::Var(t), now));
        stmts.push(Stmt::Trigger(eve, false, None));
        let name = format!("{}.clocking", path);
        self.add_proc(Proc { kind: PK::Always, body: Stmt::Block(None, stmts), name, loc: l, sens: None, run_at_start: true });
        Ok(k)
    }

    /// The sample of an input clockvar with skew `skew` (none, `#1step`,
    /// `#d`), taken in the Observed region of the time step of an event
    fn clk_sample(&mut self, sc: &ScopeRef, cbsc: &ScopeRef, path: &str, cv: &ast::ClockVar, sig: &ast::Expr, st: &Rc<Ty>, skew: Option<&Skew>) -> R<Expr> {
        Ok(match skew {
            None | Some(Skew::Step) | Some(Skew::Edge(..)) => {
                // #1step: the value at the end of the previous time step
                let s = ast::mk(AK::SysCall("$sampled".into(), vec![Some(sig.clone())]), cv.loc);
                self.expr(sc, &s)?
            }
            Some(Skew::Delay(d)) => {
                let de = self.delay_expr(sc, d)?;
                let x = self.expr(sc, sig)?;
                if matches!(self.ceval(&de, cv.loc), Ok(z) if !z.is_true() && z.lo() == 0) {
                    // #0: the value in the Observed region
                    x
                } else {
                    // #d: a copy delayed by d (transport), read in the
                    // Observed region: the value at d before the event
                    let dn = format!("$d_{}", cv.name);
                    let existing = cbsc.borrow().vars.iter().copied().find(|&v| self.d.vars[v as usize].name.ends_with(&format!(".{}", dn)));
                    let dv = match existing {
                        Some(dv) => dv,
                        None => {
                            let dv = self.make_var(cbsc, &dn, st, vec![], false, cv.loc);
                            let wait = self.ev_terms(sc, &[(ast::Edge::Any, sig.clone(), None)])?;
                            let rhs = if x.real || st.kind != VKind::Logic { x } else { to_width(x, st.w) };
                            let body = Stmt::Block(None, vec![Stmt::Nba(LV::Var(dv), rhs, Some(Timing::Delay(de))), Stmt::Timed(Timing::Event(wait), Box::new(Stmt::Null))]);
                            let name = format!("{}.{}.delay", path, cv.name);
                            self.add_proc(Proc { kind: PK::Always, body, name, loc: cv.loc, sens: None, run_at_start: true });
                            dv
                        }
                    };
                    self.var_expr(dv).0
                }
            }
        })
    }

    /// An edge skew `e` of a clocking block with clocking event `evs`
    /// (14.4): None when every clocking event is such an edge of the clock
    /// signal (the skew is relative to the event itself); otherwise the
    /// clock signal and, for a clocking event on any edge, the condition
    /// that the event was the edge `e` (the signal is at its final level)
    fn edge_skew(&mut self, sc: &ScopeRef, evs: &[(ast::Edge, ast::Expr, Option<ast::Expr>)], e: ast::Edge, l: Loc) -> R<Option<(Expr, Option<Expr>)>> {
        let [(ce, sig, _)] = evs else {
            return err(l, "an edge clocking skew needs a clocking event on a single signal");
        };
        if e == ast::Edge::Any || e == *ce {
            return Ok(None);
        }
        let x = self_det(self.expr(sc, sig)?);
        let level = (*ce == ast::Edge::Any).then(|| {
            let lv = Expr::konst(1, false, V::from_u64(1, (e == ast::Edge::Pos) as u64));
            let b0 = Expr::new(EK::Slice { base: Box::new(x.clone()), idx: None, mul: 0, c: 0 }, 1, false);
            Expr::new(EK::Bin(BOp::Ceq, Box::new(b0), Box::new(lv)), 1, false)
        });
        Ok(Some((x, level)))
    }

    /// the clocking block named by `x`, if it names one
    pub(super) fn clocking_of(&mut self, sc: &ScopeRef, x: &ast::Expr) -> Option<usize> {
        if self.clk.cbs.is_empty() || !matches!(x.k, AK::Id(_) | AK::Member(..) | AK::Index(..)) {
            return None;
        }
        match self.scope_of(sc, x) {
            Ok(Some(s)) => self.clk.scopes.get(&(s.as_ptr() as usize)).copied(),
            _ => None,
        }
    }

    /// the event term of `@(cb)`
    pub(super) fn clocking_term(&self, k: usize) -> EvTerm {
        let (e, _) = self.var_expr(self.clk.cbs[k].ev);
        EvTerm { edge: Edge::Any, e: Expr::new(EK::Sys("$__ev_state".into(), vec![e]), 64, false), iff: None }
    }

    /// `@(vif.cb)`: the clocking block event of the instance selected by a
    /// virtual interface
    pub(super) fn vif_clocking_term(&mut self, sc: &ScopeRef, x: &ast::Expr) -> R<Option<EvTerm>> {
        if self.clk.cbs.is_empty() {
            return Ok(None);
        }
        let AK::Member(b, f) = &x.k else {
            return Ok(None);
        };
        let Some((vif, n)) = self.vif_value(sc, b) else {
            return Ok(None);
        };
        let insts = self.vif_targets(&n, x.loc)?;
        let mut out: Option<Expr> = None;
        for (k, isc) in insts.iter().enumerate().rev() {
            let sym = isc.borrow().tbl.get(f).cloned();
            let cb = match sym {
                Some(Sym::Scope(s)) => self.clk.scopes.get(&(s.as_ptr() as usize)).copied(),
                _ => None,
            };
            let Some(cb) = cb else {
                return Ok(None);
            };
            let (e, _) = self.var_expr(self.clk.cbs[cb].ev);
            out = Some(match out {
                None => e,
                Some(rest) => {
                    let c = Expr::new(EK::Bin(BOp::Eq, Box::new(vif.clone()), Box::new(Expr::konst(32, false, V::from_u64(32, k as u64 + 1)))), 1, false);
                    Expr::new(EK::Cond(Box::new(c), Box::new(e), Box::new(rest)), 64, false)
                }
            });
        }
        Ok(out.map(|h| EvTerm { edge: Edge::Any, e: Expr::new(EK::Sys("$__ev_state".into(), vec![h]), 64, false), iff: None }))
    }

    /// `vif.cb` naming a clocking block of the interface of a virtual
    /// interface: (the virtual interface value, the interface)
    pub(super) fn vif_clocking(&mut self, sc: &ScopeRef, b: &ast::Expr, cb: &str) -> Option<(Expr, Rc<str>)> {
        if self.clk.cbs.is_empty() {
            return None;
        }
        let (ve, n) = self.vif_value(sc, b)?;
        let insts = self.vif_insts.get(&*n)?;
        let is_cb = insts.iter().all(|isc| match isc.borrow().tbl.get(cb) {
            Some(Sym::Scope(s)) => self.clk.scopes.contains_key(&(s.as_ptr() as usize)),
            _ => false,
        });
        (is_cb && !insts.is_empty()).then_some((ve, n))
    }

    /// the default clocking of scope `sc`
    fn default_clocking(&self, sc: &ScopeRef) -> Option<usize> {
        let path = sc.borrow().path.clone();
        self.clk.defaults.iter().filter(|(p, _)| path_in(p, &path)).max_by_key(|(p, _)| p.len()).map(|x| x.1)
    }

    /// the clocking event occurred in the current time step
    fn clocking_fired(&self, k: usize) -> Expr {
        let (te, _) = self.var_expr(self.clk.cbs[k].t);
        let now = Expr::new(EK::Sys("$time".into(), vec![]), 64, false);
        Expr::new(EK::Bin(BOp::Ceq, Box::new(te), Box::new(now)), 1, false)
    }

    /// `##n` with the default clocking (IEEE 1800-2017 14.11): ##0 waits for
    /// the clocking event unless it already occurred in this time step; ##n
    /// waits for n clocking events
    pub(super) fn cycle_delay(&mut self, sc: &ScopeRef, n: &ast::Expr, l: Loc) -> R<Stmt> {
        let Some(k) = self.default_clocking(sc) else {
            return err(l, "cycle delay ##n without a default clocking");
        };
        let ne = self_det(self.expr(sc, n)?);
        if ne.real {
            return err(l, "the cycle delay must be integral");
        }
        let term = self.clocking_term(k);
        let wait = || Stmt::Timed(Timing::Event(vec![term.clone()]), Box::new(Stmt::Null));
        let zero = Expr::new(EK::Bin(BOp::Eq, Box::new(ne.clone()), Box::new(Expr::konst(ne.w, false, V::zero(ne.w)))), 1, false);
        let not_fired = Expr::new(EK::Un(UOp::LNot, Box::new(self.clocking_fired(k))), 1, false);
        let c = Expr::new(EK::Bin(BOp::LAnd, Box::new(zero), Box::new(not_fired)), 1, false);
        Ok(Stmt::Block(None, vec![Stmt::If(c, Box::new(wait()), Box::new(Stmt::Null)), Stmt::Repeat(ne, Box::new(wait()))]))
    }

    /// a clockvar written by an assignment: `Some` for an output or inout
    /// clockvar (its signal), an error for an input clockvar
    fn clockvar_target(&mut self, sc: &ScopeRef, lhs: &ast::Expr) -> R<Option<(LV, CbOut)>> {
        if self.clk.cbs.is_empty() {
            return Ok(None);
        }
        // only (selects of) names can be clockvars
        let mut cur = lhs;
        loop {
            match &cur.k {
                AK::Index(b, _) | AK::Range(b, ..) | AK::IdxRange(b, ..) => cur = b,
                AK::Member(..) => break,
                _ => return Ok(None),
            }
        }
        let Ok((lv, _)) = self.lval(sc, lhs) else {
            return Ok(None);
        };
        fn root(lv: &LV) -> Option<VarId> {
            match lv {
                LV::Var(v) | LV::Elem(v, _) => Some(*v),
                LV::Slice { base, .. } => root(base),
                _ => None,
            }
        }
        let Some(v) = root(&lv) else {
            return Ok(None);
        };
        if self.clk.ins.contains(&v) {
            return err(lhs.loc, format!("{} is an input clockvar: it cannot be written", show_name(lhs)));
        }
        let Some(o) = self.clk.outs.get(&v).cloned() else {
            return Ok(None);
        };
        // the same selects of the signal
        fn subst(lv: &LV, v: VarId, sig: &LV) -> Option<LV> {
            match lv {
                LV::Var(x) if *x == v => Some(sig.clone()),
                LV::Slice { base, idx, mul, c, w, bw } => {
                    let b = match (base.as_ref(), sig) {
                        (LV::Var(x), _) if *x == v => match sig {
                            LV::Var(_) => sig.clone(),
                            _ => return None,
                        },
                        _ => subst(base, v, sig)?,
                    };
                    Some(LV::Slice { base: Box::new(b), idx: idx.clone(), mul: *mul, c: *c, w: *w, bw: *bw })
                }
                _ => None,
            }
        }
        match subst(&lv, v, &o.sig) {
            Some(t) => Ok(Some((t, o))),
            None => err(lhs.loc, format!("select of clockvar {} whose signal is not a variable or net", show_name(lhs))),
        }
    }

    /// `cb.out <= [##n] v`: a synchronous drive; `lhs = v` on a clockvar is an error
    pub(super) fn clocking_drive(&mut self, sc: &ScopeRef, lhs: &ast::Expr, rhs: &ast::Expr, nb: bool, delay: &Option<ast::Timing>, l: Loc) -> R<Option<Stmt>> {
        let Some((lv, o)) = self.clockvar_target(sc, lhs)? else {
            if let (true, Some(ast::Timing::Cycle(_))) = (nb, delay) {
                // (a clockvar through a virtual interface: see vif_dispatch)
                if self.vif_root(sc, lhs)?.is_none() {
                    return err(l, "a cycle delay ##n in an assignment to a variable that is not a clockvar");
                }
            }
            return Ok(None);
        };
        if !nb {
            return err(l, format!("clockvar {} can only be driven with a nonblocking assignment (synchronous drive)", show_name(lhs)));
        }
        let n = match delay {
            None => Expr::konst(32, false, V::zero(32)),
            Some(ast::Timing::Cycle(n)) => self_det(self.expr(sc, n)?),
            Some(_) => return err(l, "an intra-assignment delay is not allowed in a synchronous drive"),
        };
        let t = if lv_is_whole(&lv) { o.ty.clone() } else { Rc::new(Ty::bits(lv_width(&lv), false, false)) };
        let r = self.assign_rhs(sc, &lv, &t, rhs)?;
        let dr = ClkDrive { n, ev: vec![self.clocking_term(o.cb)], skew: o.skew.clone(), fired: self.clocking_fired(o.cb), edge: o.edge.clone() };
        Ok(Some(Stmt::Line(l, Box::new(Stmt::Nba(lv, r, Some(Timing::Drive(Box::new(dr))))))))
    }
}

fn ir_edge(e: ast::Edge) -> Edge {
    match e {
        ast::Edge::Pos => Edge::Pos,
        ast::Edge::Neg => Edge::Neg,
        ast::Edge::Any => Edge::Any,
    }
}

fn lv_is_whole(lv: &LV) -> bool {
    !matches!(lv, LV::Slice { .. })
}

fn lv_width(lv: &LV) -> u32 {
    match lv {
        LV::Slice { w, .. } => *w,
        _ => 1,
    }
}

impl Elab {
    /// an event expression on a member of the interface instance selected by
    /// a virtual interface (`@(posedge vif.clk)`): `$__vifsel(vif, e1, ...,
    /// en)`, the kernel waits on the member of the instance the handle refers
    /// to when the wait starts
    pub(super) fn vif_event_term(&mut self, sc: &ScopeRef, x: &ast::Expr) -> R<Option<Expr>> {
        if self.vif_of_path.is_empty() {
            return Ok(None);
        }
        let Some((vif, node, n)) = self.vif_root(sc, x)? else {
            return Ok(None);
        };
        let f = match &node.k {
            AK::Member(_, f) => f.clone(),
            _ => return Ok(None),
        };
        let insts = self.vif_targets(&n, x.loc)?;
        let name = ast::mk(AK::Id("$vifm".into()), node.loc);
        let x2 = replace_node(x, node, &name);
        let mut args = vec![vif];
        let mut w = 1;
        for isc in &insts {
            let Some(sym) = isc.borrow().tbl.get(&f).cloned() else {
                return err(x.loc, format!("{} is not a member of interface {}", f, n));
            };
            let bsc = new_scope(Some(sc), &sc.borrow().path.clone());
            bsc.borrow_mut().tbl.insert("$vifm".into(), sym);
            let e = match self.event_expr(&bsc, &x2) {
                Some(h) => Expr::new(EK::Sys("$__ev_state".into(), vec![h]), 64, false),
                None => self_det(self.expr(&bsc, &x2)?),
            };
            w = w.max(e.w);
            args.push(e);
        }
        let real = args[1..].iter().any(|e| e.real);
        let mut e = Expr::new(EK::Sys("$__vifsel".into(), args), w, false);
        e.real = real;
        Ok(Some(e))
    }
}

// ------------------------------------------------------------------ user-defined nettypes

impl Elab {
    /// `nettype T name [with f];` (IEEE 1800-2017 6.6.7)
    pub(super) fn nettype_decl(&mut self, sc: &ScopeRef, n: &str, dt: &ast::DataType, with: Option<&ast::Expr>, l: Loc) -> R<()> {
        let t = self.resolve_type(sc, dt)?;
        // `nettype other_nettype name;`: the same resolution
        let inherited = match &dt.kind {
            TypeKind::Named(None, tn) => match lookup(sc, tn) {
                Some(Sym::Type(x)) => self.nettypes.get(&(Rc::as_ptr(&x) as usize)).cloned(),
                _ => None,
            },
            _ => None,
        };
        if t.cont.is_some() || t.cls.is_some() || t.vif.is_some() || matches!(t.kind, VKind::Str | VKind::Event | VKind::Handle) {
            return err(l, format!("nettype {}: the data type must be integral, real or an aggregate of them", n));
        }
        let f = match with {
            Some(f) => {
                let ok = match &f.k {
                    AK::Id(fname) => matches!(lookup(sc, fname), Some(Sym::Func(_))),
                    _ => true,
                };
                if !ok {
                    return err(l, format!("nettype {}: {} is not a function", n, show_name(f)));
                }
                Some((sc.clone(), f.clone()))
            }
            None => inherited.flatten(),
        };
        let nt = Rc::new((*t).clone());
        self.nettypes.insert(Rc::as_ptr(&nt) as usize, f);
        self.declare(sc, n, Sym::Type(nt), l)
    }

    /// a declaration with a user-defined nettype declares a net
    pub(super) fn note_nettype_net(&mut self, sc: &ScopeRef, v: VarId, dt: &ast::DataType) {
        if self.nettypes.is_empty() {
            return;
        }
        let x = match &dt.kind {
            TypeKind::Named(None, n) => lookup(sc, n),
            TypeKind::Named(Some(p), n) => self.packages.get(p).and_then(|ps| lookup(ps, n)),
            _ => None,
        };
        if let Some(Sym::Type(t)) = x {
            if let Some(f) = self.nettypes.get(&(Rc::as_ptr(&t) as usize)).cloned() {
                self.d.vars[v as usize].is_net = true;
                self.nettype_nets.push((v, f));
            }
        }
    }

    /// nets of user-defined nettypes: several drivers need a resolution
    /// function, which is called with the values of all drivers whenever
    /// one of them changes
    pub(super) fn resolve_nettype_nets(&mut self, drivers: &mut [Vec<usize>]) -> R<()> {
        for (v, f) in std::mem::take(&mut self.nettype_nets) {
            let ds = drivers[v as usize].clone();
            let var = self.d.vars[v as usize].clone();
            let Some((fsc, fx)) = f else {
                if ds.len() >= 2 {
                    return err(var.loc, format!("net {} of a nettype without a resolution function has more than one driver", var.name));
                }
                continue;
            };
            if ds.is_empty() {
                continue;
            }
            let fe = match &fx.k {
                AK::Id(n) => lookup(&fsc, n),
                AK::Scoped(p, n) => self.scoped_lookup(&fsc, p, n, fx.loc)?,
                _ => None,
            };
            let Some(Sym::Func(fe)) = fe else {
                return err(fx.loc, format!("{} is not a function", show_name(&fx)));
            };
            let fid = self.func_ir(&fe)?;
            let func = &self.d.funcs[fid as usize];
            let formal = match (func.args.as_slice(), func.ret) {
                ([(_, a)], Some(_)) => *a,
                _ => return err(fx.loc, format!("resolution function {} must have one argument, a dynamic array of the net type", show_name(&fx))),
            };
            let Some(ct) = self.d.vars[formal as usize].ct.clone() else {
                return err(fx.loc, format!("resolution function {} must have one argument, a dynamic array of the net type", show_name(&fx)));
            };
            let ty = self.var_ty[v as usize].clone();
            let mut items = Vec::new();
            let mut sens = Vec::new();
            for (k, &p) in ds.iter().enumerate() {
                let id = self.d.vars.len() as VarId;
                let mut dv = var.clone();
                dv.name = format!("{}$drv{}", var.name, k);
                dv.is_net = false;
                self.d.vars.push(dv);
                self.var_ty.push(ty.clone());
                stmt_rewrite(&mut self.d.procs[p].body, v, id);
                let (e, _) = self.var_expr(id);
                items.push(CItem::Elem(e));
                sens.push(Sens { var: id, edge: Edge::Any, elem: None });
            }
            drivers[v as usize].clear();
            let mut lit = Expr::new(EK::CLit(items), 64, false);
            lit.ct = Some(ct);
            let (ve, _) = self.var_expr(v);
            let mut call = Expr::new(EK::Call(fid, vec![lit]), ve.w, ve.s);
            call.real = ve.real;
            let body = Stmt::Assign(LV::Var(v), call);
            self.add_proc(Proc { kind: PK::Assign, body, name: format!("{}.resolve", var.name), loc: var.loc, sens: Some(sens), run_at_start: true });
        }
        Ok(())
    }
}
