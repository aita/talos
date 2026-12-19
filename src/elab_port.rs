//! Port connection details (a child module of `elab`): port coercion of
//! net-to-net connections through part selects (IEEE 1800-2017 23.3.3.7,
//! 1364-2005 12.3.10) and `unconnected_drive` pulls of unconnected input
//! ports (22.9).

use super::*;

/// a port connection elaborated as a continuous assignment between two
/// nets (a constant part select of the outer one): a candidate for port
/// coercion
#[derive(Clone, Copy)]
pub(super) struct PortConn {
    /// the continuous assignment that carries the value across the port
    proc: usize,
    /// the port net inside the instance
    port: VarId,
    /// the connected net outside it and the bits connected (lsb, width)
    outer: (VarId, u32, u32),
    /// an input port (the value flows inwards); else an output
    input: bool,
}

impl Elab {
    /// a plain net that a port connection may collapse with another one
    fn coercible_net(&self, v: VarId) -> bool {
        let var = &self.d.vars[v as usize];
        var.is_net && var.kind == VKind::Logic && !var.is_array() && !var.two_state && !self.uwires.contains(&v) && self.var_ty[v as usize].cont.is_none()
    }

    /// the net bits (net, lsb, width) an lvalue names: a whole net or a
    /// constant part select of one
    fn port_net_bits(&self, lv: &LV) -> Option<(VarId, u32, u32)> {
        match lv {
            LV::Var(v) => Some((*v, 0, self.d.vars[*v as usize].w)),
            LV::Slice { base, idx: None, c, w, .. } if *c >= 0 => match **base {
                LV::Var(v) => Some((v, *c as u32, *w)),
                _ => None,
            },
            _ => None,
        }
    }

    /// remember the port connection just elaborated as the last continuous
    /// assignment, between port net `pv` and the outer lvalue `outer`
    pub(super) fn note_port_conn(&mut self, pv: VarId, outer: &LV, input: bool) {
        let Some((v, lo, w)) = self.port_net_bits(outer) else { return };
        if v == pv || w != self.d.vars[pv as usize].w || !self.coercible_net(pv) || !self.coercible_net(v) {
            return;
        }
        let Some(proc) = self.d.procs.len().checked_sub(1) else { return };
        self.port_conns.push(PortConn { proc, port: pv, outer: (v, lo, w), input });
    }

    /// the outer lvalue of an input port connection, if it is a net (or a
    /// constant part select of one)
    pub(super) fn note_input_conn(&mut self, sc: &ScopeRef, e: &ast::Expr, pv: VarId) {
        if !self.coercible_net(pv) {
            return;
        }
        if let Ok((lv, _)) = self.lval(sc, e) {
            self.note_port_conn(pv, &lv, true);
        }
    }

    /// Port coercion (IEEE 1800-2017 23.3.3.7; 1364-2005 12.3.10): a port
    /// that connects two nets collapses them into one net. Talos carries
    /// the value of a net port connected through a part select (a member
    /// of a concatenation port too) by a continuous assignment in the
    /// port's direction; when the net on the receiving side also has a
    /// driver of its own (an input port driven inside the instance, an
    /// output port whose outer bits are driven elsewhere), the port is
    /// used in the other direction too, so it is coerced to inout: the two
    /// nets are joined by a tran, as an inout port is.
    pub(super) fn coerce_ports(&mut self) {
        if self.port_conns.is_empty() {
            return;
        }
        let conns = std::mem::take(&mut self.port_conns);
        let mut interest: HashMap<VarId, Vec<usize>> = HashMap::new();
        for c in &conns {
            interest.entry(c.port).or_default();
            interest.entry(c.outer.0).or_default();
        }
        // continuous drivers of the nets concerned; a net also written
        // procedurally (force) keeps its plain connection
        let mut procedural = std::collections::HashSet::new();
        for (i, p) in self.d.procs.iter().enumerate() {
            let mut w = Vec::new();
            stmt_writes(&p.body, &mut w, &self.d);
            for s in w {
                if let Some(ds) = interest.get_mut(&s.var) {
                    if p.kind != PK::Assign {
                        procedural.insert(s.var);
                    } else if !ds.contains(&i) {
                        ds.push(i);
                    }
                }
            }
        }
        // decide every connection on the original drivers first (a coerced
        // connection still drives both nets, through the tran)
        let mut coerced = Vec::new();
        for c in &conns {
            let (v, lo, w) = c.outer;
            if procedural.contains(&v) || procedural.contains(&c.port) {
                continue;
            }
            // the receiving side of the connection has another driver
            let coerce = if c.input {
                interest[&c.port].iter().any(|&p| p != c.proc)
            } else {
                let vw = self.d.vars[v as usize].w;
                interest[&v].iter().any(|&p| {
                    if p == c.proc {
                        return false;
                    }
                    let mut hit = false;
                    stmt_lvs(&self.d.procs[p].body, &mut |lv| {
                        if let Some(m) = lv_mask(lv, v, vw) {
                            hit |= m[lo as usize..(lo + w) as usize].iter().any(|b| *b);
                        }
                    });
                    hit
                })
            };
            if coerce {
                coerced.push(*c);
            }
        }
        for c in coerced {
            let p = &mut self.d.procs[c.proc];
            p.body = Stmt::Block(None, vec![]);
            p.sens = Some(vec![]);
            self.switches.push((crate::switch::SwKind::Tran, (c.port, 0), (c.outer.0, c.outer.1), c.outer.2, None));
        }
    }

    /// `unconnected_drive pull0 | pull1 (IEEE 1800-2017 22.9): the input
    /// ports of an instance of module `m` left unconnected (and without a
    /// default value) are pulled to 0 or 1 with pull strength
    pub(super) fn pull_unconnected(&mut self, m: &Module, csc: &ScopeRef, ports: &[(String, &'static str, Option<VarId>)], connected: &std::collections::HashSet<String>, l: Loc) -> R<()> {
        let Some(up) = m.pull else { return Ok(()) };
        for (name, d, pv) in ports {
            let Some(pv) = *pv else { continue };
            if *d != "input" || connected.contains(name) || m.ports.iter().any(|p| p.name == *name && p.default.is_some()) {
                continue;
            }
            let var = &self.d.vars[pv as usize];
            if !var.is_net || var.kind != VKind::Logic || var.is_array() {
                continue;
            }
            let w = var.w;
            let val = if up { V::ones(w) } else { V::zero(w) };
            let drive = ast::Drive { strength: Some(if up { (0, 5) } else { (5, 0) }), delays: vec![] };
            self.cont_assign_drive(csc, LV::Var(pv), Expr::konst(w, false, val), l, &drive)?;
        }
        Ok(())
    }
}

impl Elab {
    /// A generic interconnect net (IEEE 1800-2017 6.6.8) is typeless: it
    /// takes the data type of the first port it is connected to (the ports
    /// it joins have matching types), so values of any type (real, wider
    /// vectors) pass through it.
    pub(super) fn interconnect_type(&mut self, sc: &ScopeRef, e: &ast::Expr, pv: VarId) {
        let Some(iv) = self.whole_var(sc, e) else { return };
        if iv == pv || !self.interconnects.remove(&iv) {
            return;
        }
        let pvar = self.d.vars[pv as usize].clone();
        let t = self.var_ty[pv as usize].clone();
        if pvar.is_array() || pvar.ct.is_some() || t.cont.is_some() || t.cls.is_some() || t.vif.is_some() || t.kind == VKind::Str {
            return;
        }
        let var = &mut self.d.vars[iv as usize];
        var.w = pvar.w;
        var.signed = pvar.signed;
        var.two_state = pvar.two_state;
        var.kind = pvar.kind;
        var.enm = pvar.enm.clone();
        var.init = if t.kind == VKind::Real {
            V::N(0f64.to_bits(), 0)
        } else if t.two {
            V::zero(t.w)
        } else {
            V::zall(t.w)
        };
        self.var_ty[iv as usize] = t;
    }
}
