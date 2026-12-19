//! Elaboration of specify blocks (see specify.rs): path delays redirect the
//! drivers of module outputs to hidden nets copied to the outputs by a
//! path-delay process; timing checks become processes sensitive to their
//! signals. A child module of `elab`.

use super::*;
use crate::specify::{PathDesc, PathOut, PathSrc, TCheck, TcEv, TcKind};
use crate::specify_path::expand;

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
        let sel = self.term_sel(sc, e);
        let cond_key = cond.and_then(crate::specify::cond_key);
        Ok(TcEv { edges, e: x, cond: c, port: term_name(e), sel, cond_key })
    }

    /// argument rules of a timing check (IEEE 1800-2017 31.2 - 31.4, A.7.5),
    /// checked whether or not specify blocks are simulated
    fn tc_rules(&mut self, sc: &ScopeRef, m: &Module, tc: &ast::TimingCheck) -> R<()> {
        let Some(kind) = TcKind::from_name(&tc.name) else { return Ok(()) };
        let l = tc.loc;
        let one = matches!(kind, TcKind::Width | TcKind::Period);
        let (r_at, d_at) = match kind {
            TcKind::Setup => (1, Some(0)),
            _ if one => (0, None),
            _ => (0, Some(1)),
        };
        // the terminals are ports or signals of the module, possibly
        // selected: interface_identifier.port_identifier is the only dotted
        // form (A.7.3 specify_input_terminal_descriptor)
        for (at, what) in [(Some(r_at), "reference"), (d_at, "data")] {
            let Some(at) = at else { continue };
            let e = match tc.args.get(at) {
                Some(Some(ast::TcArg::Event(t))) => &t.e,
                Some(Some(ast::TcArg::Expr(e))) => e,
                _ => continue,
            };
            let mut b = e;
            while let AK::Index(x, _) | AK::Range(x, _, _) | AK::IdxRange(x, _, _, _) = &b.k {
                b = x;
            }
            let ok = match &b.k {
                AK::Id(_) => true,
                AK::Member(h, _) => matches!(&h.k, AK::Id(n) if m.ports.iter().any(|p| p.name == *n && p.iface.is_some())),
                _ => false,
            };
            if !ok {
                return err(l, format!("the {} event of {} must be a port or signal of module {}, not a hierarchical name or an expression", what, tc.name, m.name));
            }
        }
        // $width and $period: a controlled reference event (an edge)
        if one {
            let edged = matches!(tc.args.first(), Some(Some(ast::TcArg::Event(t))) if t.edges != crate::ast::TC_ANY);
            if !edged {
                return err(l, format!("the reference event of {} must be an edge (posedge, negedge or edge [...])", tc.name));
            }
        }
        let nlim = match kind {
            TcKind::SetupHold | TcKind::RecRem | TcKind::NoChange | TcKind::FullSkew => 2,
            _ => 1,
        };
        let first_lim = if one { 1 } else { 2 };
        // limits are constant; those of $setuphold / $recrem (31.3.3,
        // 31.3.6) and the $nochange offsets (31.5) may be negative
        let signed = matches!(kind, TcKind::SetupHold | TcKind::RecRem | TcKind::NoChange);
        let mut lims: Vec<(usize, &str)> = (0..nlim).map(|i| (first_lim + i, "limit")).collect();
        let mut next = first_lim + nlim;
        if kind == TcKind::Width {
            lims.push((next, "threshold"));
            next += 1;
        }
        for (i, what) in lims {
            let Some(Some(ast::TcArg::Expr(e))) = tc.args.get(i) else { continue };
            let mut var = false;
            crate::check::visit_expr(e, &mut |x| var |= matches!(&x.k, AK::Id(n) if matches!(lookup(sc, n), Some(Sym::Var(_)))));
            if var {
                return err(l, format!("the {} of {} must be a constant expression", what, tc.name));
            }
            let x = self.expr(sc, e)?;
            let v = match self.ceval(&x, e.loc) {
                Ok(v) => v,
                Err(_) => return err(l, format!("the {} of {} must be a constant expression", what, tc.name)),
            };
            let neg = if x.real { f64::from_bits(v.lo()) < 0.0 } else { x.s && eval::to_i64(&v, x.w, x.s).is_some_and(|n| n < 0) };
            if neg && !signed {
                return err(l, format!("the {} of {} must not be negative", what, tc.name));
            }
        }
        // 31.6: notifier ::= variable_identifier
        if let Some(Some(ast::TcArg::Expr(e))) = tc.args.get(next) {
            if let AK::Id(n) = &e.k {
                if let Some(Sym::Var(v)) = lookup(sc, n) {
                    if self.d.vars[v as usize].is_net {
                        return err(l, format!("the notifier {} of {} must be a variable, not a net", n, tc.name));
                    }
                }
            }
        }
        Ok(())
    }

    /// elaborate the specify blocks of a module instance; `p0` is the first
    /// process created for the instance
    pub(super) fn specify_items(&mut self, sc: &ScopeRef, m: &Module, p0: usize) -> R<()> {
        let blocks: Vec<Rc<ast::Specify>> = m.items.iter().filter_map(|i| if let Item::Specify(s) = i { Some(s.clone()) } else { None }).collect();
        if blocks.is_empty() {
            return Ok(());
        }
        for sp in &blocks {
            for tc in &sp.checks {
                self.tc_rules(sc, m, tc)?;
            }
        }
        let inst = sc.borrow().path.clone();
        self.delayed_nets(sc, &blocks, &inst)?;
        if !self.specify {
            return Ok(());
        }
        let sinst = self.sdf_inst(sc);
        let mprec = sc.borrow().ts.1;
        // pulse limits (PATHPULSE$ or PATHPULSE$in$out) and styles
        let mut pulses: Vec<(String, String, crate::specify_path::Pulse)> = Vec::new();
        let mut styles: Vec<(String, String)> = Vec::new();
        for sp in &blocks {
            for (n, r, e) in &sp.pulses {
                let r = self.spec_ticks(sc, r)?.max(0) as u64;
                let e = match e {
                    Some(e) => self.spec_ticks(sc, e)?.max(0) as u64,
                    None => r,
                };
                let (i, o) = n.split_once('$').unwrap_or(("", ""));
                pulses.push((i.to_string(), o.to_string(), crate::specify_path::Pulse::Abs(r, e.max(r))));
            }
            for (w, outs) in &sp.styles {
                for o in outs {
                    styles.push((w.clone(), term_name(o)));
                }
            }
        }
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
                    let sel = self.term_sel(sc, s);
                    srcs.push(PathSrc { e: self_det(self.expr(sc, s)?), name: term_name(s), sel });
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
                    let (lv, _) = match lookup(sc, &name) {
                        Some(Sym::Var(_)) => self.lval(sc, d)?,
                        _ => return err(p.loc, format!("module path destination {} is not a port of {}", name, m.name)),
                    };
                    let (v, lo, w) = match &lv {
                        LV::Var(v) => (*v, 0, self.d.vars[*v as usize].w.max(1)),
                        LV::Slice { base, idx: None, c, w, .. } if *c >= 0 && matches!(**base, LV::Var(_)) => match **base {
                            LV::Var(v) => (v, *c as u32, *w),
                            _ => unreachable!(),
                        },
                        _ => return err(p.loc, format!("module path destination {} must be a port or a constant select of one", name)),
                    };
                    // a parallel path connects bit i of the source to bit i
                    // of the destination (30.4.5)
                    let parallel = !p.full && srcs.len() == 1 && srcs[0].e.w.max(1) == w && w > 1;
                    let pulse = pulses.iter().rev().find(|(i, o, _)| (i.is_empty() && o.is_empty()) || (*o == name && srcs.iter().any(|s| s.name == *i))).map(|x| x.2);
                    let cond_key = p.cond.as_ref().and_then(crate::specify::cond_key);
                    let pd = PathDesc { srcs: srcs.clone(), edge, cond: cond.clone(), cond_key, ifnone: p.ifnone, delays, pulse, parallel, dst_sel: self.term_sel(sc, d), dst_bits: (lo..lo + w).collect() };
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
            let mut sens = vec![Sens { var: pre, edge: Edge::Any, elem: None }];
            for p in &paths {
                for s in &p.srcs {
                    expr_reads(&s.e, &mut sens, &self.d);
                }
                if let Some(c) = &p.cond {
                    expr_reads(c, &mut sens, &self.d);
                }
            }
            let sens = normalize_sens(sens);
            let mut bit_paths = vec![Vec::new(); w.max(1) as usize];
            for (pi, p) in paths.iter().enumerate() {
                for &b in &p.dst_bits {
                    if let Some(l) = bit_paths.get_mut(b as usize) {
                        l.push(pi);
                    }
                }
            }
            let style = |w: &str| styles.iter().any(|(s, o)| s == w && *o == name);
            let oi = self.d.specify.outs.len();
            self.d.specify.outs.push(PathOut {
                name: name.clone(),
                sinst,
                paths,
                bit_paths,
                ondetect: style("pulsestyle_ondetect"),
                prec: mprec,
            });
            self.delay_node(pre, v, crate::specify_path::NodeKind::Path(oi), sens, &inst, m.loc);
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
                    None if kind == TcKind::Width => Some(TcEv { edges: opp, ..r.clone() }),
                    None => None,
                };
                // $nochange: the window ends with the trailing edge
                let trail = if kind == TcKind::NoChange {
                    if r.edges != crate::ast::TC_POS && r.edges != crate::ast::TC_NEG {
                        return err(l, "$nochange needs a posedge or negedge reference event");
                    }
                    Some(TcEv { edges: opp, ..r.clone() })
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
                        // a negative limit that leaves no window becomes zero
                        if limits[0] + limits[1] <= 0 {
                            for x in limits.iter_mut() {
                                *x = (*x).max(0);
                            }
                        }
                        // the delayed_reference / delayed_data nets are
                        // driven by `delayed_nets`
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
                self.d.specify.checks.push(TCheck { kind, name: tc.name.clone(), inst: inst.clone(), loc: l, r, d, limits, threshold, notifier, trail, event_based, remain_active, timer, ts_cond, tc_cond, sinst, prec: mprec });
                let body = Stmt::Sys("$__sp_tchk".into(), vec![SysArg::E(Expr::int32(id))], Rc::from(inst.as_str()), l);
                // runs at time 0 to record the initial values
                self.add_proc(Proc { kind: PK::Always, body, name: format!("{}.{}", inst, &tc.name[1..]), loc: l, sens: Some(sens), run_at_start: true });
            }
        }
        Ok(())
    }
}

/// the delayed_reference / delayed_data arguments of a `$setuphold` or
/// `$recrem` check (argument positions 7 and 8)
fn delayed_args(tc: &ast::TimingCheck) -> [Option<&ast::Expr>; 2] {
    let at = |i: usize| match tc.args.get(i) {
        Some(Some(ast::TcArg::Expr(e))) => Some(e),
        Some(Some(ast::TcArg::Event(t))) if t.edges == crate::ast::TC_ANY && t.cond.is_none() => Some(&t.e),
        _ => None,
    };
    match TcKind::from_name(&tc.name) {
        Some(TcKind::SetupHold | TcKind::RecRem) => [at(7), at(8)],
        _ => [None, None],
    }
}

/// a node of the delayed-signal constraint system (§31.9): a delayed net
/// (by its source text) or the hidden delayed copy of a check without one
#[derive(PartialEq)]
enum DNode {
    Net(String),
    Anon(usize),
}

impl Elab {
    /// implicit declarations of the delayed_reference / delayed_data nets of
    /// the timing checks of a module (§31.9): made before the module items
    /// are elaborated, so that the module may refer to them anywhere
    pub(super) fn specify_predeclare(&mut self, sc: &ScopeRef, m: &Module) -> R<()> {
        let mut declared: Vec<&str> = m.ports.iter().map(|p| p.name.as_str()).collect();
        for it in &m.items {
            match it {
                Item::Decl(d) => declared.push(&d.name),
                Item::Port(p) => declared.push(&p.name),
                _ => {}
            }
        }
        for it in &m.items {
            let Item::Specify(sp) = it else { continue };
            for tc in &sp.checks {
                for (j, a) in delayed_args(tc).into_iter().enumerate() {
                    let Some(e) = a else { continue };
                    let AK::Id(n) = &e.k else { continue };
                    if declared.contains(&n.as_str()) || lookup(sc, n).is_some() {
                        continue;
                    }
                    // as wide as the signal it is a delayed copy of
                    let src = match tc.args.get(j) {
                        Some(Some(ast::TcArg::Event(t))) => Some(&t.e),
                        Some(Some(ast::TcArg::Expr(x))) => Some(x),
                        _ => None,
                    };
                    let w = match src.map(term_name).and_then(|s| lookup(sc, &s)) {
                        Some(Sym::Var(v)) if src.is_some_and(|x| matches!(x.k, AK::Id(_))) => self.d.vars[v as usize].w.max(1),
                        _ => 1,
                    };
                    let t = Rc::new(Ty::bits(w, false, false));
                    let v = self.make_var(sc, n, &t, vec![], true, e.loc);
                    self.declare(sc, n, Sym::Var(v), e.loc)?;
                }
            }
        }
        Ok(())
    }

    /// drive the delayed_reference / delayed_data nets of the `$setuphold` /
    /// `$recrem` checks of a module instance (§31.9). The delays of all
    /// delayed nets are computed together: for every check, the delayed
    /// reference event must fall strictly inside the violation window of
    /// the delayed data, one tick after its start / before its end when a
    /// limit is negative (so that the value latched is the one of the
    /// window); a check of nets shared with others constrains them all.
    /// Without a solution the constraints are relaxed to the window
    /// boundaries, then negative limits are set to zero one at a time.
    /// Without --specify the nets are undelayed copies.
    fn delayed_nets(&mut self, sc: &ScopeRef, blocks: &[Rc<ast::Specify>], inst: &str) -> R<()> {
        let mut nodes: Vec<DNode> = Vec::new();
        // per node: the source signal and the net's lvalue expression
        let mut srcs: Vec<Option<(Expr, ast::Expr, Loc, String)>> = Vec::new();
        // per check: ref node, data node, limit before, limit after
        let mut checks: Vec<(usize, usize, i64, i64)> = Vec::new();
        let mut locs: Vec<Loc> = Vec::new();
        for sp in blocks {
            for tc in &sp.checks {
                let da = delayed_args(tc);
                if da.iter().all(|a| a.is_none()) {
                    continue;
                }
                let kind = TcKind::from_name(&tc.name).unwrap();
                let l = tc.loc;
                let r = self.tc_event(sc, tc.args.first().unwrap_or(&None), "reference", l)?;
                let d = self.tc_event(sc, tc.args.get(1).unwrap_or(&None), "data", l)?;
                let mut lim = [0i64; 2];
                if self.specify {
                    for (i, x) in lim.iter_mut().enumerate() {
                        match tc.args.get(2 + i) {
                            Some(Some(ast::TcArg::Expr(e))) => *x = self.spec_ticks(sc, e)?,
                            _ => return err(l, format!("{} needs a limit", tc.name)),
                        }
                    }
                }
                // limits before / after the reference event
                let (before, after) = crate::specify::check_window(kind, &lim);
                let mut ids = [0usize; 2];
                for (j, (a, src)) in da.into_iter().zip([r.e, d.e]).enumerate() {
                    let node = match a {
                        Some(e) => DNode::Net(format!("{:?}", e.k)),
                        None => DNode::Anon(nodes.len()),
                    };
                    ids[j] = match nodes.iter().position(|x| *x == node) {
                        Some(i) => i,
                        None => {
                            nodes.push(node);
                            srcs.push(a.map(|e| (src, e.clone(), l, tc.name.clone())));
                            nodes.len() - 1
                        }
                    };
                }
                checks.push((ids[0], ids[1], before, after));
                locs.push(l);
            }
        }
        if nodes.is_empty() {
            return Ok(());
        }
        let lims: Vec<(i64, i64)> = checks.iter().map(|c| (c.2, c.3)).collect();
        let pairs: Vec<(usize, usize)> = checks.iter().map(|c| (c.0, c.1)).collect();
        let (delays, relaxed) = crate::specify::delayed_delays(nodes.len(), &pairs, lims);
        if relaxed {
            self.d.notes.push(format!("{}: negative timing check limits are inconsistent: one was set to zero", inst));
        }
        // with SDF annotation the delays are variables, computed again
        // from the annotated limits
        let mut group = crate::specify::DGroup { inst: inst.to_string(), checks: pairs.into_iter().zip(locs).map(|((r, d), l)| (r, d, l)).collect(), vars: vec![None; nodes.len()] };
        for (i, s) in srcs.into_iter().enumerate() {
            let Some((src, t, l, name)) = s else { continue };
            let dl = delays[i];
            self.implicit_net(sc, &t)?;
            let (lv, ty) = self.lval(sc, &t)?;
            let rhs = to_width(src.clone(), ty.w);
            if dl > 0 {
                self.delayed_init(&lv);
            }
            let mut lr = Vec::new();
            expr_reads(&src, &mut lr, &self.d);
            let body = if self.sdf.on && self.specify {
                // delay held in a variable: blocking copy while it is zero
                let t64 = Rc::new(Ty::bits(64, false, false));
                let dv = self.make_var(sc, &format!("{}$delay", term_name(&t)), &t64, vec![], false, l);
                self.d.vars[dv as usize].init = V::from_u64(64, dl as u64);
                group.vars[i] = Some(dv);
                let dx = Expr::new(EK::Var(dv), 64, false);
                Stmt::If(dx.clone(), Box::new(Stmt::Nba(lv.clone(), rhs.clone(), Some(Timing::Delay(dx)))), Box::new(Stmt::Assign(lv, rhs)))
            } else if dl == 0 {
                Stmt::Assign(lv, rhs)
            } else {
                Stmt::Nba(lv, rhs, Some(Timing::Delay(Expr::new(EK::Const(V::from_u64(64, dl as u64)), 64, false))))
            };
            self.add_proc(Proc { kind: PK::Always, body, name: format!("{}.{}.delayed", inst, &name[1..]), loc: l, sens: Some(normalize_sens(lr)), run_at_start: true });
        }
        if group.vars.iter().any(|v| v.is_some()) {
            self.d.specify.dgroups.push(group);
        }
        Ok(())
    }
}
