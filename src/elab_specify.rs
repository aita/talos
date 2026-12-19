//! Elaboration of specify blocks (see specify.rs): path delays redirect the
//! drivers of module outputs to hidden nets copied to the outputs by a
//! path-delay process; timing checks become processes sensitive to their
//! signals. A child module of `elab`.

use super::*;
use crate::specify::{expand, PathDesc, PathOut, TCheck, TcEv, TcKind};

/// the port / signal name of a path terminal or timing check signal
fn term_name(e: &ast::Expr) -> String {
    match &e.k {
        AK::Id(n) => n.clone(),
        AK::Index(b, _) | AK::Range(b, _, _) | AK::IdxRange(b, _, _, _) => term_name(b),
        _ => String::new(),
    }
}

/// rewrite every write of `from` into a write of `to`; true if one was found
fn redirect(s: &mut Stmt, from: VarId, to: VarId) -> bool {
    fn lv(l: &mut LV, from: VarId, to: VarId) -> bool {
        match l {
            LV::Var(v) | LV::Elem(v, _) if *v == from => {
                *v = to;
                true
            }
            LV::Slice { base, .. } => lv(base, from, to),
            LV::Concat(parts) => {
                let mut f = false;
                for (p, _) in parts {
                    f |= lv(p, from, to);
                }
                f
            }
            _ => false,
        }
    }
    match s {
        Stmt::Assign(l, _) | Stmt::Nba(l, _, _) => lv(l, from, to),
        Stmt::Block(_, l) | Stmt::Fork(_, l) => {
            let mut f = false;
            for x in l {
                f |= redirect(x, from, to);
            }
            f
        }
        Stmt::If(_, a, b) => redirect(a, from, to) | redirect(b, from, to),
        Stmt::Case(_, _, arms, d) => {
            let mut f = redirect(d, from, to);
            for (_, x) in arms {
                f |= redirect(x, from, to);
            }
            f
        }
        Stmt::For(a, _, b, c) => redirect(a, from, to) | redirect(b, from, to) | redirect(c, from, to),
        Stmt::While(_, b) | Stmt::Repeat(_, b) | Stmt::Forever(b) | Stmt::Timed(_, b) | Stmt::Wait(_, b) | Stmt::Line(_, b) | Stmt::DoWhile(b, _) => redirect(b, from, to),
        Stmt::Task(_, _, outs) | Stmt::VTask(_, _, _, outs) => {
            let mut f = false;
            for (l, _) in outs {
                f |= lv(l, from, to);
            }
            f
        }
        _ => false,
    }
}

impl Elab {
    /// a constant delay or limit in ticks (the scope's time unit, rounded)
    fn spec_ticks(&mut self, sc: &ScopeRef, e: &ast::Expr) -> R<i64> {
        let x = self.expr(sc, e)?;
        let v = self.ceval(&x, e.loc)?;
        let f = if x.real {
            f64::from_bits(v.lo())
        } else {
            match eval::to_i64(&v, x.w, x.s) {
                Some(n) => n as f64,
                None => return err(e.loc, "delay has x/z bits"),
            }
        };
        let (u, _) = sc.borrow().ts;
        Ok((f * 10f64.powi(u - self.prec)).round() as i64)
    }

    fn tc_event(&mut self, sc: &ScopeRef, a: &Option<ast::TcArg>, what: &str, l: Loc) -> R<TcEv> {
        let (edges, e, cond) = match a {
            Some(ast::TcArg::Event(t)) => (t.edges, &t.e, t.cond.as_ref()),
            Some(ast::TcArg::Expr(e)) => (ast::TC_ANY, e, None),
            None => return err(l, format!("timing check needs a {} event", what)),
        };
        let x = self_det(self.expr(sc, e)?);
        let c = match cond {
            Some(c) => Some(self_det(self.expr(sc, c)?)),
            None => None,
        };
        Ok(TcEv { edges, e: x, cond: c, port: term_name(e) })
    }

    /// elaborate the specify blocks of a module instance; `p0` is the first
    /// process created for the instance
    pub(super) fn specify_items(&mut self, sc: &ScopeRef, m: &Module, p0: usize) -> R<()> {
        let blocks: Vec<Rc<ast::Specify>> = m.items.iter().filter_map(|i| if let Item::Specify(s) = i { Some(s.clone()) } else { None }).collect();
        if blocks.is_empty() {
            return Ok(());
        }
        if !self.specify {
            return Ok(());
        }
        self.d.specify.precision = self.prec;
        let inst = sc.borrow().path.clone();
        // paths grouped by destination variable
        let mut outs: Vec<(VarId, String, Vec<PathDesc>)> = Vec::new();
        for sp in &blocks {
            for p in &sp.paths {
                let mut ds = Vec::new();
                for d in &p.delays {
                    ds.push(self.spec_ticks(sc, d)?.max(0) as u64);
                }
                let delays = expand(&ds);
                let mut srcs = Vec::new();
                for s in &p.srcs {
                    srcs.push((self_det(self.expr(sc, s)?), term_name(s)));
                }
                let cond = match &p.cond {
                    Some(c) => Some(self_det(self.expr(sc, c)?)),
                    None => None,
                };
                let edge = match p.edge {
                    ast::Edge::Any => Edge::Any,
                    ast::Edge::Pos => Edge::Pos,
                    ast::Edge::Neg => Edge::Neg,
                };
                for d in &p.dsts {
                    let name = term_name(d);
                    let v = match lookup(sc, &name) {
                        Some(Sym::Var(v)) => v,
                        _ => return err(p.loc, format!("module path destination {} is not a port of {}", name, m.name)),
                    };
                    let pd = PathDesc { srcs: srcs.clone(), edge, cond: cond.clone(), ifnone: p.ifnone, delays };
                    match outs.iter_mut().find(|o| o.0 == v) {
                        Some(o) => o.2.push(pd),
                        None => outs.push((v, name, vec![pd])),
                    }
                }
            }
        }
        for (v, name, paths) in outs {
            // the module's drivers of the output now drive a hidden net
            let t = self.var_ty[v as usize].clone();
            let is_net = self.d.vars[v as usize].is_net;
            let pre = self.make_var(sc, &format!("{}$path", name), &t, vec![], is_net, m.loc);
            self.d.vars[pre as usize].init = self.d.vars[v as usize].init.clone();
            let mut found = false;
            for p in p0..self.d.procs.len() {
                found |= redirect(&mut self.d.procs[p].body, v, pre);
            }
            if !found {
                continue;
            }
            // a delayed output is x until its first update
            let w = self.d.vars[v as usize].w;
            self.d.vars[v as usize].init = V::xall(w);
            let id = self.d.specify.outs.len() as i64;
            let mut sens = vec![Sens { var: pre, edge: Edge::Any, elem: None }];
            for p in &paths {
                for (e, _) in &p.srcs {
                    expr_reads(e, &mut sens, &self.d);
                }
                if let Some(c) = &p.cond {
                    expr_reads(c, &mut sens, &self.d);
                }
            }
            let sens = normalize_sens(sens);
            self.d.specify.outs.push(PathOut { out: v, pre, name: name.clone(), inst: inst.clone(), cell: m.name.clone(), paths });
            let id_e = Expr::int32(id);
            let upd = Expr::new(EK::Sys("$__sp_path".into(), vec![id_e.clone()]), 1, false);
            let dly = Expr::new(EK::Sys("$__sp_pathd".into(), vec![id_e]), 64, false);
            let body = Stmt::If(upd, Box::new(Stmt::Nba(LV::Var(v), Expr::new(EK::Var(pre), w, self.d.vars[v as usize].signed), Some(Timing::Delay(dly)))), Box::new(Stmt::Null));
            self.add_proc(Proc { kind: PK::Assign, body, name: format!("{}.specify", inst), loc: m.loc, sens: Some(sens), run_at_start: true });
        }
        // timing checks
        for sp in &blocks {
            for tc in &sp.checks {
                let kind = match TcKind::from_name(&tc.name) {
                    Some(k) => k,
                    None => {
                        self.d.notes.push(format!("line {}: timing check {} ignored", tc.loc.line, tc.name));
                        continue;
                    }
                };
                let l = tc.loc;
                let one = matches!(kind, TcKind::Width | TcKind::Period);
                // argument positions: events, limits, then the notifier
                let (r_at, d_at) = match kind {
                    // $setup(data, reference, ...)
                    TcKind::Setup => (1, Some(0)),
                    _ if one => (0, None),
                    _ => (0, Some(1)),
                };
                let r = self.tc_event(sc, tc.args.get(r_at).unwrap_or(&None), "reference", l)?;
                // the opposite transitions of the reference event
                let opp = crate::ast::TC_EDGES.iter().enumerate().fold(0u8, |m, (i, (a, b))| {
                    if r.edges >> i & 1 == 1 {
                        // a->b reversed: b->a
                        match crate::ast::TC_EDGES.iter().position(|t| *t == (*b, *a)) {
                            Some(j) => m | 1 << j,
                            None => m,
                        }
                    } else {
                        m
                    }
                });
                let d = match d_at {
                    Some(i) => Some(self.tc_event(sc, tc.args.get(i).unwrap_or(&None), "data", l)?),
                    // the pulse ends with the opposite transition of the reference signal
                    None if kind == TcKind::Width => Some(TcEv { edges: opp, e: r.e.clone(), cond: r.cond.clone(), port: r.port.clone() }),
                    None => None,
                };
                // $nochange: the window ends with the trailing edge
                let trail = if kind == TcKind::NoChange {
                    if r.edges != crate::ast::TC_POS && r.edges != crate::ast::TC_NEG {
                        return err(l, "$nochange needs a posedge or negedge reference event");
                    }
                    Some(TcEv { edges: opp, e: r.e.clone(), cond: r.cond.clone(), port: r.port.clone() })
                } else {
                    None
                };
                let nlim = match kind {
                    TcKind::SetupHold | TcKind::RecRem | TcKind::NoChange | TcKind::FullSkew => 2,
                    _ => 1,
                };
                let first_lim = if one { 1 } else { 2 };
                let mut limits = Vec::new();
                for i in 0..nlim {
                    match tc.args.get(first_lim + i) {
                        Some(Some(ast::TcArg::Expr(e))) => limits.push(self.spec_ticks(sc, e)?),
                        _ => return err(l, format!("{} needs a limit", tc.name)),
                    }
                }
                let mut next = first_lim + nlim;
                let mut threshold = 0;
                if kind == TcKind::Width {
                    if let Some(Some(ast::TcArg::Expr(e))) = tc.args.get(next) {
                        threshold = self.spec_ticks(sc, e)?.max(0) as u64;
                    }
                    next += 1;
                }
                let notifier = match tc.args.get(next) {
                    Some(Some(ast::TcArg::Expr(e))) => match self.expr(sc, e)?.k {
                        EK::Var(v) => Some(v),
                        _ => return err(l, "the notifier must be a variable"),
                    },
                    _ => None,
                };
                let arg_expr = |i: usize| match tc.args.get(i) {
                    Some(Some(ast::TcArg::Expr(e))) => Some(e.clone()),
                    Some(Some(ast::TcArg::Event(t))) if t.edges == crate::ast::TC_ANY && t.cond.is_none() => Some(t.e.clone()),
                    _ => None,
                };
                let (mut event_based, mut remain_active, mut timer) = (false, false, None);
                let (mut ts_cond, mut tc_cond) = (None, None);
                match kind {
                    TcKind::TimeSkew | TcKind::FullSkew => {
                        if let Some(e) = arg_expr(next + 1) {
                            event_based = self.const_int(sc, &e)? != 0;
                        }
                        if let Some(e) = arg_expr(next + 2) {
                            remain_active = self.const_int(sc, &e)? != 0;
                        }
                        if !event_based {
                            let t = Rc::new(Ty::bits(32, false, false));
                            let tv = self.make_var(sc, &format!("{}$timer{}", &tc.name[1..], self.d.specify.checks.len()), &t, vec![], false, l);
                            self.d.vars[tv as usize].init = V::zero(32);
                            timer = Some(tv);
                        }
                    }
                    TcKind::SetupHold | TcKind::RecRem => {
                        if let Some(e) = arg_expr(next + 1) {
                            ts_cond = Some(self_det(self.expr(sc, &e)?));
                        }
                        if let Some(e) = arg_expr(next + 2) {
                            tc_cond = Some(self_det(self.expr(sc, &e)?));
                        }
                        // limits before / after the reference event
                        let (bi, ai) = if kind == TcKind::SetupHold { (0, 1) } else { (1, 0) };
                        // a negative limit that leaves no window becomes zero
                        if limits[0] + limits[1] <= 0 {
                            for x in limits.iter_mut() {
                                *x = (*x).max(0);
                            }
                        }
                        // delayed reference / data: the signals delayed so that the
                        // limits for them are not negative (§31.9)
                        let delays = [(-limits[bi]).max(0), (-limits[ai]).max(0)];
                        for (j, (src, dl)) in [(&r.e, delays[0]), (&d.as_ref().unwrap().e, delays[1])].into_iter().enumerate() {
                            let Some(t) = arg_expr(next + 3 + j) else { continue };
                            self.implicit_net(sc, &t)?;
                            let (lv, ty) = self.lval(sc, &t)?;
                            let rhs = to_width(src.clone(), ty.w);
                            if dl > 0 {
                                self.delayed_init(&lv);
                            }
                            let mut lr = Vec::new();
                            expr_reads(src, &mut lr, &self.d);
                            let body = if dl == 0 { Stmt::Assign(lv, rhs) } else { Stmt::Nba(lv, rhs, Some(Timing::Delay(Expr::new(EK::Const(V::from_u64(64, dl as u64)), 64, false)))) };
                            self.add_proc(Proc { kind: PK::Always, body, name: format!("{}.{}.delayed", inst, &tc.name[1..]), loc: l, sens: Some(normalize_sens(lr)), run_at_start: true });
                        }
                    }
                    _ => {}
                }
                let mut sens = Vec::new();
                expr_reads(&r.e, &mut sens, &self.d);
                if let Some(d) = &d {
                    expr_reads(&d.e, &mut sens, &self.d);
                }
                if let Some(tv) = timer {
                    sens.push(Sens { var: tv, edge: Edge::Any, elem: None });
                }
                let sens = normalize_sens(sens);
                let id = self.d.specify.checks.len() as i64;
                self.d.specify.checks.push(TCheck { kind, name: tc.name.clone(), inst: inst.clone(), cell: m.name.clone(), loc: l, r, d, limits, threshold, notifier, trail, event_based, remain_active, timer, ts_cond, tc_cond });
                let body = Stmt::Sys("$__sp_tchk".into(), vec![SysArg::E(Expr::int32(id))], Rc::from(inst.as_str()), l);
                // runs at time 0 to record the initial values
                self.add_proc(Proc { kind: PK::Always, body, name: format!("{}.{}", inst, &tc.name[1..]), loc: l, sens: Some(sens), run_at_start: true });
            }
        }
        Ok(())
    }
}
