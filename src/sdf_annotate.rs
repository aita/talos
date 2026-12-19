//! `$sdf_annotate` (IEEE 1800-2017 32, IEEE 1497): apply an SDF file to
//! the paths, ports, interconnects and timing checks of the design.
//!
//! `$sdf_annotate(file [, scope [, config_file [, log_file [, mtm_spec [,
//! scale_factors [, scale_type]]]]]])`: the CELL instances are paths below
//! `scope` (default: the top of the calling scope). Values are converted
//! from the SDF TIMESCALE and rounded to the time precision of the module
//! that owns the delay (for an INTERCONNECT, the module of the load port).
//! mtm_spec (MINIMUM, TYPICAL, MAXIMUM, TOOL_CONTROL: the --delay-select
//! choice) picks the part of min:typ:max values; scale_factors
//! ("m:t:x") scale them (scale_type FROM_MINIMUM / FROM_TYPICAL /
//! FROM_MAXIMUM / FROM_MTM).
//!
//! ABSOLUTE values replace, INCREMENT values add; an empty value `()` (or
//! an absent part of a triple) leaves that delay as it is. Diagnostics
//! (`SDF ERROR` / `SDF WARNING`, with the SDF line) are printed on the
//! simulation output, as iverilog does.

use crate::eval::Ev;
use crate::ir::*;
use crate::sdf::{CondSel, DelEntry, DelVal, InstSel, Mtm, PortPath, SdfEdge, SdfFile};
use crate::sim::Kernel;
use crate::specify::{SdfInst, TcKind};
use crate::specify_path::{six, with_x, Delays12, Pulse};
use std::collections::HashMap;
use std::io::Write;

pub fn systask(k: &mut Kernel, args: &[SysArg], scope: &str) -> Result<(), String> {
    let s_arg = |k: &mut Kernel, i: usize| -> Result<Option<String>, String> {
        match args.get(i) {
            Some(SysArg::E(e)) => {
                let v = Ev::new(k).eval(e)?;
                Ok(Some(crate::value::to_str(e.w, &v)))
            }
            _ => Ok(None),
        }
    };
    let file = match s_arg(k, 0)? {
        Some(f) => f,
        None => return Err("$sdf_annotate needs a file name".into()),
    };
    let root = match args.get(1) {
        Some(SysArg::Scope(s)) => s.clone(),
        _ => scope.split('.').next().unwrap_or("").to_string(),
    };
    let mut mtm = k.d.specify.mtm;
    if let Some(m) = s_arg(k, 4)? {
        match m.trim().to_ascii_uppercase().as_str() {
            "MINIMUM" => mtm = 0,
            "TYPICAL" => mtm = 1,
            "MAXIMUM" => mtm = 2,
            "TOOL_CONTROL" | "" => {}
            x => {
                let _ = writeln!(k.out, "SDF WARNING: {}: unknown mtm_spec {}; using TOOL_CONTROL", file, x);
            }
        }
    }
    let mut scale = [1.0f64; 3];
    if let Some(sf) = s_arg(k, 5)? {
        let parts: Vec<&str> = sf.split(':').collect();
        if parts.len() == 3 {
            for (i, p) in parts.iter().enumerate() {
                if let Ok(x) = p.trim().parse() {
                    scale[i] = x;
                }
            }
        }
    }
    // FROM_MTM: each part scaled by its factor; FROM_X: part X for all
    let mut from = None;
    if let Some(st) = s_arg(k, 6)? {
        from = match st.trim().to_ascii_uppercase().as_str() {
            "FROM_MINIMUM" => Some(0),
            "FROM_TYPICAL" => Some(1),
            "FROM_MAXIMUM" => Some(2),
            _ => None,
        };
    }
    if k.specify.is_none() {
        if k.d.specify.enabled {
            let _ = writeln!(k.out, "SDF WARNING: {}: the design has no specify paths, timing checks or annotatable ports", file);
        } else {
            let _ = writeln!(k.out, "SDF WARNING: {}: specify blocks are disabled (--no-specify)", file);
        }
        return Ok(());
    }
    let text = match std::fs::read(&file) {
        Ok(t) => String::from_utf8_lossy(&t).into_owned(),
        Err(e) => {
            let _ = writeln!(k.out, "SDF ERROR: {}: {}", file, e);
            return Ok(());
        }
    };
    let f = crate::sdf::parse(&text);
    let insts_ports = k.d.specify.insts.iter().map(|i| i.ports.iter().map(|p| p.name.clone()).collect()).collect();
    let mut a = Ann { file: file.clone(), mtm, scale, from, unit: f.unit, msgs: vec![], insts_ports };
    for (l, m, e) in &f.msgs {
        a.msg(*l, m, *e);
    }
    let r = a.run(k, &f, &root);
    let out = std::mem::take(&mut a.msgs);
    for m in out {
        let _ = writeln!(k.out, "{}", m);
    }
    r?;
    crate::specify::retime_delayed(k)
}

struct Ann {
    file: String,
    mtm: usize,
    scale: [f64; 3],
    from: Option<usize>,
    unit: (f64, i32),
    msgs: Vec<String>,
    /// port names of each instance
    insts_ports: Vec<Vec<String>>,
}

/// a component of an instance path as written in SDF (escaped dividers)
fn show_comps(c: &[String]) -> String {
    c.iter().map(|x| x.replace('.', "\\.")).collect::<Vec<_>>().join(".")
}

fn show_port(p: &PortPath) -> String {
    let mut s: String = p.inst.iter().map(|c| format!("{}.", c.replace('.', "\\."))).collect();
    s.push_str(&p.name);
    match p.sel {
        Some((a, b)) if a == b => s.push_str(&format!("[{}]", a)),
        Some((a, b)) => s.push_str(&format!("[{}:{}]", a, b)),
        None => {}
    }
    s
}

impl Ann {
    fn msg(&mut self, line: u32, m: &str, error: bool) {
        let kind = if error { "ERROR" } else { "WARNING" };
        self.msgs.push(format!("SDF {}: {}:{}: {}", kind, self.file, line, m));
    }

    /// the selected part of a value, scaled
    fn val(&self, v: &Option<Mtm>) -> Option<f64> {
        let v = (*v)?;
        match self.from {
            Some(p) => v.get(p).map(|x| x * self.scale[self.mtm]),
            None => v.get(self.mtm).map(|x| x * self.scale[self.mtm]),
        }
    }

    /// SDF units -> ticks, rounded to the precision `prec` of the owning module
    fn ticks(&self, v: f64, prec: i32, gprec: i32) -> i64 {
        let prec = prec.max(gprec);
        let u = v * self.unit.0 * 10f64.powi(self.unit.1 - prec);
        (u.round() as i64).saturating_mul(10i64.pow((prec - gprec) as u32))
    }

    fn dvals(&self, vals: &[DelVal], prec: i32, gprec: i32) -> Vec<Option<i64>> {
        vals.iter().map(|v| self.val(&v.delay).map(|x| self.ticks(x, prec, gprec))).collect()
    }

    fn run(&mut self, k: &mut Kernel, f: &SdfFile, root: &str) -> Result<(), String> {
        let d = k.d.clone();
        let sp = &d.specify;
        let gprec = sp.precision;
        let by_comps: HashMap<&[String], usize> = sp.insts.iter().enumerate().map(|(i, x)| (x.comps.as_slice(), i)).collect();
        let root_i = sp.insts.iter().position(|x| x.path == root);
        let root_c: Vec<String> = match root_i {
            Some(i) => sp.insts[i].comps.clone(),
            None => {
                let _ = writeln!(k.out, "SDF ERROR: {}: cannot find the annotation scope {}", self.file, root);
                return Ok(());
            }
        };
        // paths, checks and nodes of each instance
        let mut outs: HashMap<usize, Vec<usize>> = HashMap::new();
        for (i, o) in sp.outs.iter().enumerate() {
            if let Some(s) = o.sinst {
                outs.entry(s).or_default().push(i);
            }
        }
        let mut checks: HashMap<usize, Vec<usize>> = HashMap::new();
        for (i, c) in sp.checks.iter().enumerate() {
            if let Some(s) = c.sinst {
                checks.entry(s).or_default().push(i);
            }
        }
        for cell in &f.cells {
            // the instances the cell entry applies to
            let mut targets = Vec::new();
            match &cell.inst {
                InstSel::All => {
                    for (i, x) in sp.insts.iter().enumerate() {
                        if x.cell == cell.celltype && x.comps.starts_with(&root_c) {
                            targets.push(i);
                        }
                    }
                    if targets.is_empty() {
                        self.msg(cell.line, &format!("No instance of {} in {}.", cell.celltype, root), false);
                    }
                }
                InstSel::Path(p) => {
                    let mut want = root_c.clone();
                    want.extend(p.iter().cloned());
                    if p.iter().any(|c| c == "*") {
                        for (i, x) in sp.insts.iter().enumerate() {
                            if x.comps.len() == want.len() && x.comps.iter().zip(&want).all(|(a, b)| b == "*" || a == b) && (cell.celltype.is_empty() || x.cell == cell.celltype) {
                                targets.push(i);
                            }
                        }
                    } else {
                        match by_comps.get(want.as_slice()) {
                            Some(&i) => {
                                let x = &sp.insts[i];
                                if !cell.celltype.is_empty() && x.cell != cell.celltype {
                                    self.msg(cell.line, &format!("Module {} in {} is not a {}; it is a {}.", show_comps(p), root, cell.celltype, x.cell), true);
                                } else {
                                    targets.push(i);
                                }
                            }
                            None => self.msg(cell.line, &format!("Unable to find {} in scope {}.", show_comps(p), root), true),
                        }
                    }
                }
            }
            for &ti in &targets {
                self.cell(k, cell, ti, &by_comps, outs.get(&ti).map_or(&[][..], |v| v), checks.get(&ti).map_or(&[][..], |v| v), gprec)?;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn cell(&mut self, k: &mut Kernel, cell: &crate::sdf::Cell, ti: usize, by_comps: &HashMap<&[String], usize>, outs: &[usize], checks: &[usize], gprec: i32) -> Result<(), String> {
        let d = k.d.clone();
        let sp = &d.specify;
        let inst = &sp.insts[ti];
        for del in &cell.dels {
            match &del.e {
                DelEntry::IoPath { .. } | DelEntry::Device { .. } => self.iopath(k, del, inst, outs, gprec),
                DelEntry::PathPulse { ports, reject, error, percent } => {
                    let (r, e) = (self.val(reject), self.val(error));
                    let Some(r) = r else { continue };
                    let e = e.unwrap_or(r);
                    let rt = k.specify.as_mut().unwrap();
                    for &oi in outs {
                        let o = &sp.outs[oi];
                        for (pi, p) in o.paths.iter().enumerate() {
                            if let Some((i, out)) = ports {
                                if out.name != o.name || !p.srcs.iter().any(|s| s.name == i.name) {
                                    continue;
                                }
                            }
                            rt.outs[oi].pulse[pi] = Some(if *percent {
                                Pulse::Pct(r, e)
                            } else {
                                Pulse::Abs(self.ticks(r, o.prec, gprec).max(0) as u64, self.ticks(e, o.prec, gprec).max(0) as u64)
                            });
                        }
                    }
                }
                DelEntry::Interconnect { src, dst, vals } => self.interconnect(k, del.line, del.incr, inst, ti, src, dst, vals, by_comps, gprec),
                DelEntry::Port { port, vals } => {
                    let Some((pi, pt)) = self.find_port(inst, port, by_comps) else {
                        self.msg(del.line, &format!("Cannot find port {} in {}.", show_port(port), inst.path), true);
                        continue;
                    };
                    let pinst = &sp.insts[pi];
                    let p = &pinst.ports[pt];
                    let Some(n) = p.node else {
                        self.msg(del.line, &format!("Cannot annotate PORT {} in {}.", show_port(port), inst.path), true);
                        continue;
                    };
                    let bits = self.port_bits(p, port.sel);
                    let v = self.dvals(vals, pinst.prec, gprec);
                    let rt = k.specify.as_mut().unwrap();
                    for b in bits {
                        set_delays(&mut rt.nodes[n].delays[b as usize], &v, del.incr);
                    }
                }
            }
        }
        for tc in &cell.checks {
            self.check(k, tc, inst, checks, gprec);
        }
        Ok(())
    }

    fn port_bits(&self, p: &crate::specify::SdfPort, sel: crate::sdf::Sel) -> Vec<u32> {
        let w = p.outer.len().max(1) as u32;
        match sel {
            None => (0..w).collect(),
            Some((a, b)) => {
                let (lo, hi) = (a.min(b), a.max(b));
                (lo..=hi).filter_map(|i| p.bit_of(i)).collect()
            }
        }
    }

    /// the instance and port a port path names below instance `inst`
    fn find_port(&self, inst: &SdfInst, p: &PortPath, by_comps: &HashMap<&[String], usize>) -> Option<(usize, usize)> {
        let mut c = inst.comps.clone();
        c.extend(p.inst.iter().cloned());
        let i = *by_comps.get(c.as_slice())?;
        Some((i, self.port_index(i, &p.name)?))
    }

    fn port_index(&self, i: usize, name: &str) -> Option<usize> {
        self.insts_ports.get(i)?.iter().position(|n| n == name)
    }

    fn iopath(&mut self, k: &mut Kernel, del: &crate::sdf::Del, inst: &SdfInst, outs: &[usize], gprec: i32) {
        let d = k.d.clone();
        let sp = &d.specify;
        let (sel, src, dst, vals) = match &del.e {
            DelEntry::IoPath { sel, src, dst, vals } => (sel.clone(), Some(src), Some(dst), vals),
            DelEntry::Device { port, vals } => (CondSel::Any, None, port.as_ref(), vals),
            _ => return,
        };
        let key = match &sel {
            CondSel::Cond(t) => crate::specify::sdf_cond_key(t),
            _ => None,
        };
        let sel_ok = |p: &crate::specify::PathDesc| match &sel {
            CondSel::Any => true,
            CondSel::Cond(_) => key.is_some() && p.cond_key == key,
            CondSel::Else => p.ifnone,
        };
        let mut found = false;
        for &oi in outs {
            let o = &sp.outs[oi];
            if let Some(dp) = dst {
                if !dp.inst.is_empty() || dp.name != o.name {
                    continue;
                }
            }
            let v = self.dvals(vals, o.prec, gprec);
            for (pi, p) in o.paths.iter().enumerate() {
                if let Some(dp) = dst {
                    if dp.sel.is_some() && p.dst_sel.is_some() && dp.sel != p.dst_sel {
                        continue;
                    }
                }
                if let Some(s) = src {
                    let edge_ok = match s.edge {
                        None => true,
                        Some(SdfEdge::Pos) => p.edge == Edge::Pos,
                        Some(SdfEdge::Neg) => p.edge == Edge::Neg,
                        Some(SdfEdge::Mask(m)) => (m & crate::ast::TC_POS != 0 && p.edge == Edge::Pos) || (m & crate::ast::TC_NEG != 0 && p.edge == Edge::Neg),
                    };
                    let src_ok = p.srcs.iter().any(|x| x.name == s.port.name && s.port.inst.is_empty() && (s.port.sel.is_none() || x.sel.is_none() || x.sel == s.port.sel));
                    if !edge_ok || !src_ok {
                        continue;
                    }
                }
                if !sel_ok(p) {
                    continue;
                }
                found = true;
                let rt = k.specify.as_mut().unwrap();
                set_delays(&mut rt.outs[oi].delays[pi], &v, del.incr);
            }
        }
        if !found {
            let what = match &del.e {
                DelEntry::Device { .. } => "DEVICE".to_string(),
                _ => format!("{}ModPath", if matches!(sel, CondSel::Else) { "CONDELSE " } else { "" }),
            };
            let s = src.map(|s| {
                let e = match s.edge {
                    Some(SdfEdge::Pos) => "posedge ",
                    Some(SdfEdge::Neg) => "negedge ",
                    _ => "",
                };
                format!("{}{}", e, show_port(&s.port))
            });
            let t = match (s, dst) {
                (Some(s), Some(t)) => format!(" {} -> {}", s, show_port(t)),
                (None, Some(t)) => format!(" {}", show_port(t)),
                _ => String::new(),
            };
            self.msg(del.line, &format!("Unable to match {}{} in {}", what, t, inst.path), true);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn interconnect(&mut self, k: &mut Kernel, line: u32, incr: bool, cell: &SdfInst, ci: usize, src: &PortPath, dst: &PortPath, vals: &[DelVal], by_comps: &HashMap<&[String], usize>, gprec: i32) {
        let d = k.d.clone();
        let sp = &d.specify;
        // the instance of each port, reporting a missing submodule
        // (intermediate components may be generate scopes, which are not cells)
        let inst_of = |a: &mut Self, p: &PortPath| -> Option<usize> {
            let mut c = cell.comps.clone();
            c.extend(p.inst.iter().cloned());
            let r = by_comps.get(c.as_slice()).copied();
            if r.is_none() {
                a.msg(line, &format!("Submodule {} in port path not found!", show_comps(&p.inst)), true);
            }
            r
        };
        let si = inst_of(self, src);
        let di = inst_of(self, dst);
        let port = |i: Option<usize>, p: &PortPath| -> Option<(usize, usize)> {
            let i = i?;
            let j = sp.insts[i].ports.iter().position(|x| x.name == p.name)?;
            Some((i, j))
        };
        let (Some((si, sj)), Some((di, dj))) = (port(si, src), port(di, dst)) else {
            self.msg(line, "Could not find handles for both ports!", true);
            return;
        };
        let sport = &sp.insts[si].ports[sj];
        let dport = &sp.insts[di].ports[dj];
        let sbits = self.port_bits(sport, src.sel);
        let dbits = self.port_bits(dport, dst.sel);
        let bad_sel = |p: &crate::specify::SdfPort, s: crate::sdf::Sel| match s {
            Some((a, b)) => p.bit_of(a).is_none() || p.bit_of(b).is_none(),
            None => false,
        };
        if bad_sel(sport, src.sel) || bad_sel(dport, dst.sel) {
            let (p, s) = if bad_sel(sport, src.sel) { (src, src.sel) } else { (dst, dst.sel) };
            self.msg(line, &format!("INTERCONNECT port {} has no bit [{}].", p.name, s.map_or(0, |x| x.0)), true);
            return;
        }
        // the net bit a port bit is on: inside the instance for a port of
        // the cell itself, outside it for a port of an instance below
        let net = |i: usize, p: &crate::specify::SdfPort, b: u32| -> Option<(VarId, u32)> {
            if i == ci {
                Some((p.var, b))
            } else {
                p.outer.get(b as usize).copied().flatten()
            }
        };
        let node = match dport.node {
            Some(n) if dport.dir != "inout" => n,
            _ => {
                self.msg(line, "Could not find intermodpath!", true);
                return;
            }
        };
        // the source must drive the load
        let pair: Vec<(u32, u32)> = if sbits.len() == dbits.len() {
            sbits.iter().copied().zip(dbits.iter().copied()).collect()
        } else if sbits.len() == 1 {
            dbits.iter().map(|&b| (sbits[0], b)).collect()
        } else {
            self.msg(line, "Could not find intermodpath!", true);
            return;
        };
        for &(sb, db) in &pair {
            if let (Some(a), Some(b)) = (net(si, sport, sb), net(di, dport, db)) {
                if a != b {
                    self.msg(line, "Could not find intermodpath!", true);
                    return;
                }
            }
        }
        let prec = sp.insts[di].prec;
        let v = self.dvals(vals, prec, gprec);
        let rt = k.specify.as_mut().unwrap();
        for &(_, db) in &pair {
            set_delays(&mut rt.nodes[node].delays[db as usize], &v, incr);
        }
    }

    fn check(&mut self, k: &mut Kernel, tc: &crate::sdf::Tc, inst: &SdfInst, checks: &[usize], gprec: i32) {
        let d = k.d.clone();
        let sp = &d.specify;
        // (data, reference) for SETUP / HOLD / SETUPHOLD, else (reference, data)
        let (rp, dp) = match tc.kind.as_str() {
            "SETUP" | "HOLD" | "SETUPHOLD" => (&tc.ports[1], Some(&tc.ports[0])),
            "WIDTH" | "PERIOD" => (&tc.ports[0], None),
            _ => (&tc.ports[0], Some(&tc.ports[1])),
        };
        let port_ok = |p: &crate::sdf::TcPort, e: &crate::specify::TcEv| -> bool {
            let s = &p.spec;
            if !s.port.inst.is_empty() || s.port.name != e.port {
                return false;
            }
            if s.port.sel.is_some() && s.port.sel != e.sel {
                return false;
            }
            let edge_ok = match s.edge {
                None => true,
                Some(SdfEdge::Pos) => e.edges == crate::ast::TC_POS,
                Some(SdfEdge::Neg) => e.edges == crate::ast::TC_NEG,
                Some(SdfEdge::Mask(m)) => e.edges == m,
            };
            let cond_ok = match &p.cond {
                None => true,
                Some(t) => crate::specify::sdf_cond_key(t).is_some_and(|k| e.cond_key.as_ref() == Some(&k)),
            };
            edge_ok && cond_ok
        };
        let vals: Vec<Option<f64>> = tc.vals.iter().map(|v| self.val(v)).collect();
        let mut found = false;
        for &ci in checks {
            let c = &sp.checks[ci];
            // the limits an entry sets: (index in the check, value index)
            let slots: &[(usize, usize)] = match (tc.kind.as_str(), c.kind) {
                ("SETUP", TcKind::Setup | TcKind::SetupHold) => &[(0, 0)],
                ("HOLD", TcKind::Hold) => &[(0, 0)],
                ("HOLD", TcKind::SetupHold) => &[(1, 0)],
                ("SETUPHOLD", TcKind::SetupHold) => &[(0, 0), (1, 1)],
                ("SETUPHOLD", TcKind::Setup) => &[(0, 0)],
                ("SETUPHOLD", TcKind::Hold) => &[(0, 1)],
                ("RECOVERY", TcKind::Recovery | TcKind::RecRem) => &[(0, 0)],
                ("REMOVAL", TcKind::Removal) => &[(0, 0)],
                ("REMOVAL", TcKind::RecRem) => &[(1, 0)],
                ("RECREM", TcKind::RecRem) => &[(0, 0), (1, 1)],
                ("RECREM", TcKind::Recovery) => &[(0, 0)],
                ("RECREM", TcKind::Removal) => &[(0, 1)],
                ("WIDTH", TcKind::Width) | ("PERIOD", TcKind::Period) | ("SKEW", TcKind::Skew) => &[(0, 0)],
                ("NOCHANGE", TcKind::NoChange) => &[(0, 0), (1, 1)],
                _ => continue,
            };
            if !port_ok(rp, &c.r) {
                continue;
            }
            match (dp, &c.d) {
                (Some(p), Some(e)) if c.kind != TcKind::Width => {
                    if !port_ok(p, e) {
                        continue;
                    }
                }
                (None, _) => {}
                _ => continue,
            }
            found = true;
            let signed = matches!(c.kind, TcKind::SetupHold | TcKind::RecRem | TcKind::NoChange);
            let rt = k.specify.as_mut().unwrap();
            for &(li, vi) in slots {
                if let Some(Some(v)) = vals.get(vi) {
                    let t = self.ticks(*v, c.prec, gprec);
                    if li < rt.checks[ci].limits.len() {
                        rt.checks[ci].limits[li] = if signed { t } else { t.max(0) };
                    }
                }
            }
        }
        if !found {
            let ports: Vec<String> = tc.ports.iter().map(|p| show_port(&p.spec.port)).collect();
            self.msg(tc.line, &format!("Unable to match {} {} in {}", tc.kind, ports.join(" -> "), inst.path), true);
        }
    }
}

/// apply annotated values (ticks; None: unchanged) to the delays of a
/// path or port bit
fn set_delays(cur: &mut Delays12, v: &[Option<i64>], incr: bool) {
    let upd = |c: u64, x: Option<i64>| -> u64 {
        match x {
            None => c,
            Some(x) if incr => (c as i64 + x).max(0) as u64,
            Some(x) => x.max(0) as u64,
        }
    };
    if v.len() >= 12 {
        for i in 0..12 {
            cur[i] = upd(cur[i], v[i]);
        }
        return;
    }
    if v.iter().all(|x| x.is_none()) {
        return;
    }
    let s: [Option<i64>; 6] = six(v);
    let mut n = [0u64; 6];
    for i in 0..6 {
        n[i] = upd(cur[i], s[i]);
    }
    *cur = with_x(n);
}
