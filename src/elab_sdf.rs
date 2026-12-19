//! Elaboration support for SDF annotation (see sdf_annotate.rs), a child
//! module of `elab`.
//!
//! When the design calls `$sdf_annotate`, every instance is recorded with
//! its hierarchical name components (an escaped name such as `\a.b ` is one
//! component), its module and its ports with the net bits they connect, so
//! that SDF CELL instances and port paths resolve and INTERCONNECT entries
//! can check that the source drives the load.
//!
//! PORT and INTERCONNECT delays act at the load port: the port connection
//! goes through a delay node (specify_path.rs). The SDF files named by
//! constant `$sdf_annotate` arguments are read before elaboration to find
//! the load ports; only those get a node (and are not collapsed with the
//! connected net), so that designs without such entries are unchanged. If
//! a file cannot be read then (a computed name), every port gets one.

use super::*;
use crate::specify::{SdfInst, SdfPort};
use crate::specify_path::{DelayNode, NodeKind};

#[derive(Default)]
pub(super) struct SdfElab {
    /// the design calls $sdf_annotate: instances are recorded
    pub(super) on: bool,
    /// every port may be a PORT / INTERCONNECT load
    all: bool,
    /// the load ports of the SDF files (paths below the annotation scope)
    loads: Vec<Vec<String>>,
    /// instance scope (address) -> name components
    comps: HashMap<usize, Vec<String>>,
    /// instance scope (address) -> SpecifyDesign::insts index
    ids: HashMap<usize, usize>,
}

fn key(sc: &ScopeRef) -> usize {
    Rc::as_ptr(sc) as *const () as usize
}

/// the `$sdf_annotate` calls of the statements: their first argument
fn sdf_calls_stmt(s: &ast::Stmt, out: &mut Vec<Option<String>>) {
    use ast::StmtKind as S;
    match &s.s {
        S::SysTask(n, a) if n == "$sdf_annotate" => out.push(match a.first() {
            Some(Some(ast::Expr { k: AK::Str(f), .. })) => Some(f.clone()),
            _ => None,
        }),
        S::Block(_, _, l) | S::Fork(_, _, _, l) => l.iter().for_each(|x| sdf_calls_stmt(x, out)),
        S::If(_, a, b) => {
            sdf_calls_stmt(a, out);
            if let Some(b) = b {
                sdf_calls_stmt(b, out);
            }
        }
        S::Case(_, _, arms) => arms.iter().for_each(|(_, x)| sdf_calls_stmt(x, out)),
        S::CaseMatches(_, _, arms) => arms.iter().for_each(|(_, x)| sdf_calls_stmt(x, out)),
        S::For(a, _, b, c) => {
            a.iter().chain(b.iter()).for_each(|x| sdf_calls_stmt(x, out));
            sdf_calls_stmt(c, out);
        }
        S::Foreach(_, _, b) | S::While(_, b) | S::DoWhile(b, _) | S::Repeat(_, b) | S::Forever(b) | S::Timed(_, b) | S::Wait(_, b) | S::Qualified(_, b) => sdf_calls_stmt(b, out),
        S::Assert(_, a, b, _, _) => {
            for x in [a, b].into_iter().flatten() {
                sdf_calls_stmt(x, out);
            }
        }
        _ => {}
    }
}

fn sdf_calls_items(items: &[Item], out: &mut Vec<Option<String>>) {
    for it in items {
        match it {
            Item::Initial(s) | Item::Final(s) | Item::Always(_, s) => sdf_calls_stmt(s, out),
            Item::Func(f) => f.body.iter().for_each(|s| sdf_calls_stmt(s, out)),
            Item::Nested(m) => sdf_calls_items(&m.items, out),
            Item::GenFor(g) => sdf_calls_items(&g.items, out),
            Item::GenBlock(b) => sdf_calls_items(&b.items, out),
            Item::GenIf(_, a, b) => {
                sdf_calls_items(&a.items, out);
                if let Some(b) = b {
                    sdf_calls_items(&b.items, out);
                }
            }
            Item::GenCase(_, arms) => arms.iter().for_each(|(_, b)| sdf_calls_items(&b.items, out)),
            _ => {}
        }
    }
}

/// the net bits (lsb first) an expression reads, where it is a net bit
fn expr_bits(e: &Expr) -> Vec<Option<(VarId, u32)>> {
    let w = e.w.max(1);
    match &e.k {
        EK::Var(v) => (0..w).map(|b| Some((*v, b))).collect(),
        EK::Slice { base, idx: None, c, .. } if *c >= 0 => match base.k {
            EK::Var(v) => (0..w).map(|b| Some((v, *c as u32 + b))).collect(),
            _ => vec![None; w as usize],
        },
        EK::Concat(parts) => {
            let mut out = Vec::new();
            for p in parts.iter().rev() {
                out.extend(expr_bits(p));
            }
            out.resize(w as usize, None);
            out
        }
        EK::Ext(x) => {
            let mut out = expr_bits(x);
            out.resize(w as usize, None);
            out
        }
        _ => vec![None; w as usize],
    }
}

fn lv_bits(lv: &LV, w: u32) -> Vec<Option<(VarId, u32)>> {
    match lv {
        LV::Var(v) => (0..w).map(|b| Some((*v, b))).collect(),
        LV::Slice { base, idx: None, c, w: sw, .. } if *c >= 0 => match **base {
            LV::Var(v) => (0..*sw).map(|b| Some((v, *c as u32 + b))).collect(),
            _ => vec![None; w as usize],
        },
        LV::Concat(parts) => {
            let mut out = Vec::new();
            for (p, pw) in parts.iter().rev() {
                out.extend(lv_bits(p, *pw));
            }
            out
        }
        _ => vec![None; w as usize],
    }
}

impl Elab {
    /// read the SDF files the design annotates (before elaboration)
    pub(super) fn sdf_prescan(&mut self, mods: &[Module]) {
        if !self.specify {
            return;
        }
        let mut calls = Vec::new();
        for m in mods {
            sdf_calls_items(&m.items, &mut calls);
        }
        if calls.is_empty() {
            return;
        }
        self.sdf.on = true;
        for c in calls {
            match c.and_then(|f| std::fs::read(&f).ok()) {
                Some(t) => {
                    let f = crate::sdf::parse(&String::from_utf8_lossy(&t));
                    self.sdf.loads.extend(crate::sdf::load_ports(&f));
                }
                None => self.sdf.all = true,
            }
        }
    }

    /// the name components of a scope from the top
    fn scope_comps(&self, sc: &ScopeRef) -> Vec<String> {
        if let Some(c) = self.sdf.comps.get(&key(sc)) {
            return c.clone();
        }
        let s = sc.borrow();
        match &s.parent {
            Some(p) => {
                let mut c = self.scope_comps(p);
                let pp = p.borrow().path.clone();
                if s.path.len() > pp.len() && s.path.starts_with(&pp) {
                    let suf = &s.path[pp.len()..];
                    c.push(suf.strip_prefix('.').unwrap_or(suf).to_string());
                }
                c
            }
            None => vec![s.path.clone()],
        }
    }

    /// a module instance `csc` named `iname` was made in scope `sc`
    pub(super) fn sdf_note_inst(&mut self, sc: &ScopeRef, csc: &ScopeRef, iname: &str) {
        if self.sdf.on {
            let mut c = self.scope_comps(sc);
            c.push(iname.to_string());
            self.sdf.comps.insert(key(csc), c);
        }
    }

    /// the SDF record of the instance of scope `sc` (made on first use)
    pub(super) fn sdf_inst(&mut self, sc: &ScopeRef) -> Option<usize> {
        if !self.sdf.on {
            return None;
        }
        if let Some(&i) = self.sdf.ids.get(&key(sc)) {
            return Some(i);
        }
        let path = sc.borrow().path.clone();
        let i = self.d.specify.insts.len();
        self.d.specify.insts.push(SdfInst { comps: self.scope_comps(sc), cell: self.inst_defs.get(&path).cloned().unwrap_or_default(), prec: sc.borrow().ts.1, path, ports: vec![] });
        self.sdf.ids.insert(key(sc), i);
        Some(i)
    }

    /// record the ports of an elaborated instance
    pub(super) fn sdf_ports(&mut self, sc: &ScopeRef, ports: &[(String, &'static str, Option<VarId>)]) {
        let Some(i) = self.sdf_inst(sc) else { return };
        for (n, d, v) in ports {
            let Some(v) = *v else { continue };
            let w = self.d.vars[v as usize].w.max(1);
            let range = match self.var_ty[v as usize].dims.first() {
                Some(&(l, r)) if (l - r).abs() + 1 == w as i64 => (l, r),
                _ => (w as i64 - 1, 0),
            };
            // until a connection says otherwise, the port is the net itself
            let outer = (0..w).map(|b| Some((v, b))).collect();
            self.d.specify.insts[i].ports.push(SdfPort { name: n.clone(), var: v, dir: d, range, node: None, outer });
        }
    }

    /// port `pname` of instance `csc` is the load of a PORT or INTERCONNECT
    /// entry: its connection goes through a delay node
    pub(super) fn sdf_load(&self, csc: &ScopeRef, pname: &str) -> bool {
        if !self.sdf.on || !self.specify {
            return false;
        }
        if self.sdf.all {
            return true;
        }
        let mut c = match self.sdf.comps.get(&key(csc)) {
            Some(c) => c.clone(),
            None => return false,
        };
        c.push(pname.to_string());
        self.sdf.loads.iter().any(|l| !l.is_empty() && c.ends_with(l))
    }

    fn sdf_port_mut(&mut self, csc: &ScopeRef, pname: &str) -> Option<&mut SdfPort> {
        let i = *self.sdf.ids.get(&key(csc))?;
        self.d.specify.insts[i].ports.iter_mut().find(|p| p.name == pname)
    }

    /// the connection of input port `pname` (variable pv) of instance
    /// `csc` from `r`; for a load port, the variable the connection must
    /// drive instead (the source of the port's delay node)
    pub(super) fn sdf_input(&mut self, csc: &ScopeRef, pname: &str, pv: VarId, r: &Expr, load: bool, l: Loc) -> Option<VarId> {
        if !self.sdf.on {
            return None;
        }
        let bits = expr_bits(r);
        let h = if load { Some(self.port_node(csc, pname, pv, true, l)) } else { None };
        if let Some(p) = self.sdf_port_mut(csc, pname) {
            p.outer = bits;
        }
        h
    }

    /// the connection of output port `pname` (variable pv) of instance
    /// `csc` to `lv`; for a load port, the variable the connection must
    /// read instead (the destination of the port's delay node)
    pub(super) fn sdf_output(&mut self, csc: &ScopeRef, pname: &str, pv: VarId, lv: &LV, load: bool, l: Loc) -> Option<VarId> {
        if !self.sdf.on {
            return None;
        }
        let w = self.d.vars[pv as usize].w.max(1);
        let bits = lv_bits(lv, w);
        let h = if load { Some(self.port_node(csc, pname, pv, false, l)) } else { None };
        if let Some(p) = self.sdf_port_mut(csc, pname) {
            p.outer = bits;
        }
        h
    }

    fn port_node(&mut self, csc: &ScopeRef, pname: &str, pv: VarId, input: bool, l: Loc) -> VarId {
        let t = self.var_ty[pv as usize].clone();
        let h = self.make_var(csc, &format!("{}$sdf", pname), &t, vec![], true, l);
        let w = self.d.vars[pv as usize].w;
        self.d.vars[h as usize].init = V::xall(w);
        let i = *self.sdf.ids.get(&key(csc)).unwrap();
        let j = self.d.specify.insts[i].ports.iter().position(|p| p.name == pname).unwrap();
        let (src, dst) = if input { (h, pv) } else { (pv, h) };
        let path = csc.borrow().path.clone();
        let n = self.delay_node(src, dst, NodeKind::Port, vec![Sens { var: src, edge: Edge::Any, elem: None }], &path, l);
        self.d.specify.insts[i].ports[j].node = Some(n);
        h
    }

    /// a delay node from `src` to `dst` and its process
    pub(super) fn delay_node(&mut self, src: VarId, dst: VarId, kind: NodeKind, sens: Vec<Sens>, inst: &str, l: Loc) -> usize {
        let id = self.d.specify.nodes.len();
        let w = self.d.vars[dst as usize].w;
        self.d.specify.nodes.push(DelayNode { src, dst, w, kind });
        let body = Stmt::Sys("$__sp_node".into(), vec![SysArg::E(Expr::int32(id as i64))], Rc::from(inst), l);
        self.add_proc(Proc { kind: PK::Always, body, name: format!("{}.specify", inst), loc: l, sens: Some(sens), run_at_start: true });
        id
    }

    /// the declared select of a path or timing check terminal (SDF)
    pub(super) fn term_sel(&mut self, sc: &ScopeRef, e: &ast::Expr) -> crate::sdf::Sel {
        match &e.k {
            AK::Index(_, i) => {
                let i = self.const_int(sc, i).ok()?;
                Some((i, i))
            }
            AK::Range(_, a, b) => Some((self.const_int(sc, a).ok()?, self.const_int(sc, b).ok()?)),
            AK::IdxRange(_, s, w, up) => {
                let (s, w) = (self.const_int(sc, s).ok()?, self.const_int(sc, w).ok()?);
                Some(if *up { (s + w - 1, s) } else { (s, s - w + 1) })
            }
            _ => None,
        }
    }
}
