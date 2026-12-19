//! Elaboration of bidirectional switches (see switch.rs). A child module of
//! `elab`.

use super::*;
use crate::switch::{Sw, SwKind, SwNet};

impl Elab {
    /// a terminal of a switch: a net, or a constant bit / part select of one
    fn switch_term(&mut self, sc: &ScopeRef, t: &ast::Expr, l: Loc) -> R<(VarId, u32, u32)> {
        self.implicit_net(sc, t)?;
        let (lv, _) = self.lval(sc, t)?;
        match lv {
            LV::Var(v) if self.d.vars[v as usize].is_net => Ok((v, 0, self.d.vars[v as usize].w)),
            LV::Slice { base, idx: None, c, w, .. } => match *base {
                LV::Var(v) if self.d.vars[v as usize].is_net && c >= 0 => Ok((v, c as u32, w)),
                _ => err(l, "switch terminals must be nets or constant selects of nets"),
            },
            _ => err(l, "switch terminals must be nets or constant selects of nets"),
        }
    }

    /// `tran`, `rtran`, `tranif0/1`, `rtranif0/1` instances (n: array size)
    pub(super) fn switch_inst(&mut self, sc: &ScopeRef, kind: &str, terms: &[ast::Expr], n: i64, r: Option<(i64, i64)>, l: Loc) -> R<()> {
        let k = SwKind::from_name(kind).unwrap();
        let need = if matches!(k, SwKind::Tran | SwKind::RTran) { 2 } else { 3 };
        if terms.len() != need {
            return err(l, format!("{} takes {} terminals", kind, need));
        }
        let a = self.switch_term(sc, &terms[0], l)?;
        let b = self.switch_term(sc, &terms[1], l)?;
        let ctl = if need == 3 { Some(self_det(self.expr(sc, &terms[2])?)) } else { None };
        if r.is_some() && n > 1 {
            // an array: instance k switches bit k of terminals that are n bits wide
            for i in 0..n as u32 {
                let ta = if a.2 as i64 == n { (a.0, a.1 + i) } else { (a.0, a.1) };
                let tb = if b.2 as i64 == n { (b.0, b.1 + i) } else { (b.0, b.1) };
                let c = match &ctl {
                    Some(c) if c.w as i64 == n => Some(mk_slice(c.clone(), Expr::int32(0), 0, i as i64, 1, false)),
                    c => c.clone(),
                };
                let w = if a.2 as i64 == n { 1 } else { a.2.min(b.2) };
                self.switches.push((k, ta, tb, w, c));
            }
            return Ok(());
        }
        if a.2 != b.2 {
            return err(l, format!("{} terminals must have the same width", kind));
        }
        self.switches.push((k, (a.0, a.1), (b.0, b.1), a.2, ctl));
        Ok(())
    }

    /// build the switch networks: the drivers of their nets write hidden
    /// variables, every net is computed by `$__sw_net`
    pub(super) fn switch_networks(&mut self, drivers: &[Vec<usize>], other: &[bool], handled: &mut Vec<bool>) {
        if self.switches.is_empty() {
            return;
        }
        let sws = std::mem::take(&mut self.switches);
        // islands: nets joined by switches (union-find over variables)
        let nv = self.d.vars.len();
        let mut parent: Vec<usize> = (0..nv).collect();
        fn find(p: &mut Vec<usize>, x: usize) -> usize {
            let mut r = x;
            while p[r] != r {
                r = p[r];
            }
            p[x] = r;
            r
        }
        for s in &sws {
            let (ra, rb) = (find(&mut parent, s.1 .0 as usize), find(&mut parent, s.2 .0 as usize));
            parent[ra] = rb;
        }
        let mut net_of: HashMap<VarId, u32> = HashMap::new();
        let mut islands: HashMap<usize, u32> = HashMap::new();
        for s in &sws {
            for v in [s.1 .0, s.2 .0] {
                if net_of.contains_key(&v) {
                    continue;
                }
                let r = find(&mut parent, v as usize);
                let nisl = islands.len() as u32;
                let isl = *islands.entry(r).or_insert(nisl);
                if self.d.switches.islands.len() <= isl as usize {
                    self.d.switches.islands.push((vec![], vec![]));
                }
                let id = self.d.switches.nets.len() as u32;
                net_of.insert(v, id);
                self.d.switches.islands[isl as usize].0.push(id);
                let kind = self.net_kind.get(&v).copied().unwrap_or("wire");
                let pull = match kind {
                    "tri0" => Some((-5, -5)),
                    "tri1" => Some((5, 5)),
                    "supply0" => Some((-7, -7)),
                    "supply1" => Some((7, 7)),
                    _ => None,
                };
                let w = self.d.vars[v as usize].w;
                let sv = self.str_var(v);
                self.str_done.insert(v);
                self.d.switches.nets.push(SwNet { var: v, w, pull, drivers: vec![], gates: vec![], sv, island: isl });
            }
        }
        for s in sws {
            let (a, b) = (net_of[&s.1 .0], net_of[&s.2 .0]);
            let isl = self.d.switches.nets[a as usize].island;
            let id = self.d.switches.sws.len() as u32;
            self.d.switches.islands[isl as usize].1.push(id);
            self.d.switches.sws.push(Sw { kind: s.0, a: (a, s.1 .1), b: (b, s.2 .1), n: s.3, ctl: s.4 });
        }
        // drivers of the nets
        let nets: Vec<SwNet> = self.d.switches.nets.clone();
        for (ni, net) in nets.iter().enumerate() {
            let m = net.var as usize;
            if other[m] {
                self.d.notes.push(format!("{}: a net joined by switches is also written procedurally", self.d.vars[m].name));
            }
            let name = self.d.vars[m].name.clone();
            let loc = self.d.vars[m].loc;
            let ty = self.var_ty[m].clone();
            let w = net.w;
            for (k, &p) in drivers[m].iter().enumerate() {
                if let Some(g) = self.gate_driver(p, m as VarId, w) {
                    self.d.switches.nets[ni].gates.push(g);
                    continue;
                }
                let id = self.d.vars.len() as VarId;
                self.d.vars.push(Var {
                    name: format!("{}$drv{}", name, k),
                    w,
                    signed: false,
                    two_state: false,
                    kind: VKind::Logic,
                    udims: vec![],
                    is_net: false,
                    init: V::zall(w),
                    arr_init: None,
                    enm: None,
                    loc,
                    automatic: false,
                    fork_local: false,
                    ct: None,
                    hh: false,
                    cm: false,
                    evo: vec![],
                });
                self.var_ty.push(ty.clone());
                stmt_rewrite(&mut self.d.procs[p].body, m as VarId, id);
                let (s0, s1) = self.drive_str.get(&p).copied().unwrap_or((6, 6));
                self.d.switches.nets[ni].drivers.push((id, s0, s1));
                self.d.four_state.push(id);
            }
        }
        // one process per net, sensitive to everything in its island
        for (isl, (inets, isws)) in self.d.switches.islands.clone().into_iter().enumerate() {
            let mut sens = Vec::new();
            for &ni in &inets {
                for (dv, _, _) in &self.d.switches.nets[ni as usize].drivers {
                    sens.push(Sens { var: *dv, edge: Edge::Any, elem: None });
                }
                for (gv, _) in &self.d.switches.nets[ni as usize].gates {
                    sens.push(Sens { var: *gv, edge: Edge::Any, elem: None });
                }
            }
            for &si in &isws {
                if let Some(c) = &self.d.switches.sws[si as usize].ctl {
                    expr_reads(c, &mut sens, &self.d);
                }
            }
            let sens = normalize_sens(sens);
            for &ni in &inets {
                let v = self.d.switches.nets[ni as usize].var;
                let w = self.d.vars[v as usize].w;
                handled[v as usize] = true;
                self.d.four_state.push(v);
                let sv = self.d.switches.nets[ni as usize].sv;
                let body = Stmt::Block(
                    None,
                    vec![
                        Stmt::Assign(LV::Var(sv), Expr::new(EK::Sys("$__sw_net".into(), vec![Expr::int32(ni as i64)]), 8 * w, false)),
                        Stmt::Assign(LV::Var(v), Expr::new(EK::Sys("$__sw_val".into(), vec![Expr::new(EK::Var(sv), 8 * w, false)]), w, false)),
                    ],
                );
                let name = format!("{}.switch", self.d.vars[v as usize].name);
                let loc = self.d.vars[v as usize].loc;
                self.add_proc(Proc { kind: PK::Assign, body, name, loc, sens: Some(sens.clone()), run_at_start: true });
            }
            let _ = isl;
        }
    }
}
