//! Specify blocks (IEEE 1800-2017 §30, §31): module path delays, timing
//! checks with notifiers, and SDF back-annotation (`$sdf_annotate`).
//!
//! Specify blocks are simulated by default (`--no-specify` ignores them,
//! as iverilog does without -gspecify).
//!
//! *Path delays* (specify_path.rs): the drivers of a module output with
//! paths are redirected to a hidden net (`out$path`); a delay node copies
//! it to the output bit by bit with the delay of the path from the most
//! recently changed source, with pulse filtering.
//!
//! *Timing checks* are processes sensitive to their signals. The timestamp
//! event of a check records a time, the timecheck event compares the
//! interval with the limit; a violation prints a message and toggles the
//! notifier (x->0, 0->1, 1->0, z stays z). `$nochange` checks the data
//! signal over the window between the reference edges (widened / narrowed
//! by the offsets); `$timeskew` / `$fullskew` are event-based (like
//! `$skew`, dormant after a violation unless remain_active_flag is set) or
//! timer-based: a hidden variable written when the limit has elapsed wakes
//! the check. `$setuphold` / `$recrem` take negative limits (the violation
//! window moves to one side of the reference event), timestamp / timecheck
//! conditions, and drive their delayed_reference / delayed_data nets with
//! the signals delayed by the negative limits (§31.9).
//!
//! *SDF* (sdf.rs, sdf_annotate.rs): `$sdf_annotate(file [, scope [, ...,
//! mtm_spec]])` sets the delays of paths, ports and interconnects and the
//! limits of timing checks.

use crate::eval::{Env, Ev, Flow};
use crate::ir::*;
use crate::sim::Kernel;
use crate::specify_path::{bit4, Delays12, Pulse};
use crate::value::V;
use std::io::Write;

/// a bit or part select of a port (declared indices)
pub type Sel = crate::sdf::Sel;

/// a source terminal of a module path: the expression, the port name and
/// its select (for SDF)
#[derive(Debug, Clone)]
pub struct PathSrc {
    pub e: Expr,
    pub name: String,
    pub sel: Sel,
}

#[derive(Debug, Clone)]
pub struct PathDesc {
    pub srcs: Vec<PathSrc>,
    pub edge: Edge,
    pub cond: Option<Expr>,
    /// canonical text of the condition, to match SDF COND entries
    pub cond_key: Option<String>,
    pub ifnone: bool,
    pub delays: Delays12,
    /// PATHPULSE$ limits
    pub pulse: Option<Pulse>,
    /// `=>`: source bit i reaches the i-th destination bit
    pub parallel: bool,
    /// the select of the destination port and its bits in the output
    pub dst_sel: Sel,
    pub dst_bits: Vec<u32>,
}

/// canonical form of a literal: its value in binary without leading zeros
fn num_key(n: &crate::ast::Num) -> String {
    let w = n.width.max(1) as u64;
    let mut s = String::new();
    for i in (0..w).rev() {
        let (a, b) = (n.a.bit(i), n.b.bit(i));
        s.push(match (a, b) {
            (false, false) => '0',
            (true, false) => '1',
            (true, true) => 'x',
            (false, true) => 'z',
        });
    }
    let t = s.trim_start_matches('0');
    format!("#{}", if t.is_empty() { "0" } else { t })
}

/// Canonical text of a module path condition (fully parenthesized, literals
/// by value, so that `F == 1'h0` and the SDF `F == 1'b0` agree); None for
/// expressions an SDF condition cannot name.
pub fn cond_key(e: &crate::ast::Expr) -> Option<String> {
    use crate::ast::ExprKind as K;
    Some(match &e.k {
        K::Id(n) => n.trim_start_matches('\\').trim_end().to_string(),
        K::Num(n) => num_key(n),
        K::Index(a, i) => format!("{}[{}]", cond_key(a)?, cond_key(i)?),
        K::Unop(op, a) => format!("({}{})", op, cond_key(a)?),
        K::Binop(op, a, b) => format!("({}{}{})", cond_key(a)?, op, cond_key(b)?),
        _ => return None,
    })
}

/// Canonical text (as `cond_key`) of an SDF condition expression.
pub fn sdf_cond_key(text: &str) -> Option<String> {
    // tokens: identifiers (with escapes), literals, operators, parentheses
    let b: Vec<char> = text.chars().collect();
    let mut toks: Vec<String> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '(' || c == ')' || c == '[' || c == ']' {
            toks.push(c.to_string());
            i += 1;
        } else if c.is_ascii_alphanumeric() || c == '_' || c == '\\' || c == '\'' || c == '$' {
            let mut t = String::new();
            while i < b.len() {
                let c = b[i];
                if c == '\\' && i + 1 < b.len() {
                    t.push(b[i + 1]);
                    i += 2;
                } else if c.is_ascii_alphanumeric() || c == '_' || c == '\'' || c == '$' {
                    t.push(c);
                    i += 1;
                } else {
                    break;
                }
            }
            toks.push(t);
        } else {
            let three: String = b[i..(i + 3).min(b.len())].iter().collect();
            let two: String = b[i..(i + 2).min(b.len())].iter().collect();
            let op = if three == "===" || three == "!==" {
                three
            } else if ["==", "!=", "&&", "||", "~&", "~|", "~^", "^~"].contains(&two.as_str()) {
                two
            } else {
                c.to_string()
            };
            i += op.chars().count();
            toks.push(op);
        }
    }
    struct P {
        t: Vec<String>,
        i: usize,
    }
    fn prec(op: &str) -> Option<u8> {
        Some(match op {
            "||" => 1,
            "&&" => 2,
            "|" | "~|" => 3,
            "^" | "~^" | "^~" => 4,
            "&" | "~&" => 5,
            "==" | "!=" | "===" | "!==" => 6,
            _ => return None,
        })
    }
    impl P {
        fn primary(&mut self) -> Option<String> {
            let t = self.t.get(self.i)?.clone();
            self.i += 1;
            match t.as_str() {
                "(" => {
                    let e = self.bin(0)?;
                    if self.t.get(self.i).map(|s| s.as_str()) != Some(")") {
                        return None;
                    }
                    self.i += 1;
                    Some(e)
                }
                "!" | "~" | "&" | "|" | "^" | "~&" | "~|" | "~^" => Some(format!("({}{})", t, self.primary()?)),
                _ => {
                    let c = t.chars().next()?;
                    let mut k = if c.is_ascii_digit() || c == '\'' {
                        num_key(&crate::parser::parse_number(crate::ast::Loc::default(), &t).ok()?)
                    } else {
                        t
                    };
                    if self.t.get(self.i).map(|s| s.as_str()) == Some("[") {
                        self.i += 1;
                        let ix = self.bin(0)?;
                        if self.t.get(self.i).map(|s| s.as_str()) != Some("]") {
                            return None;
                        }
                        self.i += 1;
                        k = format!("{}[{}]", k, ix);
                    }
                    Some(k)
                }
            }
        }
        fn bin(&mut self, min: u8) -> Option<String> {
            let mut lhs = self.primary()?;
            while let Some(op) = self.t.get(self.i).cloned() {
                let p = match prec(&op) {
                    Some(p) if p > min => p,
                    _ => break,
                };
                self.i += 1;
                let rhs = self.bin(p)?;
                lhs = format!("({}{}{})", lhs, op, rhs);
            }
            Some(lhs)
        }
    }
    let mut p = P { t: toks, i: 0 };
    let k = p.bin(0)?;
    if p.i != p.t.len() {
        return None;
    }
    Some(k)
}

/// the delayed nets of the timing checks of one instance (§31.9) whose
/// delays are variables, computed again after SDF annotation
#[derive(Debug, Clone)]
pub struct DGroup {
    pub inst: String,
    /// per $setuphold / $recrem: reference node, data node, the check
    pub checks: Vec<(usize, usize, crate::ast::Loc)>,
    /// per node: the variable holding its delay in ticks
    pub vars: Vec<Option<VarId>>,
}

/// the smallest non-negative delays x with, per constraint (r, d, lo, hi),
/// lo <= x[r] - x[d] <= hi; None if there are none
fn solve_delays(n: usize, cons: &[(usize, usize, i64, i64)]) -> Option<Vec<i64>> {
    let mut x = vec![0i64; n];
    for _ in 0..=n + 1 {
        let mut changed = false;
        for &(r, d, lo, hi) in cons {
            if x[r] < x[d] + lo {
                x[r] = x[d] + lo;
                changed = true;
            }
            if x[d] < x[r] - hi {
                x[d] = x[r] - hi;
                changed = true;
            }
        }
        if !changed {
            return Some(x);
        }
    }
    None
}

/// the delays of the delayed nets of `n` nodes for checks (reference
/// node, data node) with limits (before, after) the reference event; true
/// if a negative limit had to be set to zero (§31.9)
pub fn delayed_delays(n: usize, pairs: &[(usize, usize)], mut lims: Vec<(i64, i64)>) -> (Vec<i64>, bool) {
    let cons = |lims: &[(i64, i64)], strict: bool| -> Vec<(usize, usize, i64, i64)> {
        pairs
            .iter()
            .zip(lims)
            .map(|(c, &(s, h))| {
                let adj = |neg: bool| if strict && neg { 1 } else { 0 };
                (c.0, c.1, -s + adj(s < 0), h - adj(h < 0))
            })
            .collect()
    };
    let mut relaxed = false;
    loop {
        if let Some(x) = solve_delays(n, &cons(&lims, true)) {
            return (x, relaxed);
        }
        if let Some(x) = solve_delays(n, &cons(&lims, false)) {
            return (x, relaxed);
        }
        // the negative limit closest to zero becomes zero
        let mut best: Option<(usize, usize)> = None;
        for (i, (s, h)) in lims.iter().enumerate() {
            for (j, x) in [*s, *h].into_iter().enumerate() {
                if x < 0 && best.map_or(true, |(bi, bj)| x > [lims[bi].0, lims[bi].1][bj]) {
                    best = Some((i, j));
                }
            }
        }
        match best {
            Some((i, 0)) => lims[i].0 = 0,
            Some((i, _)) => lims[i].1 = 0,
            None => return (vec![0; n], relaxed),
        }
        relaxed = true;
    }
}

/// the limits (before, after the reference event) of a $setuphold /
/// $recrem check as the delayed nets use them
pub fn check_window(kind: TcKind, l: &[i64]) -> (i64, i64) {
    let mut lim = [l.first().copied().unwrap_or(0), l.get(1).copied().unwrap_or(0)];
    if lim[0] + lim[1] <= 0 {
        lim = [lim[0].max(0), lim[1].max(0)];
    }
    if kind == TcKind::SetupHold {
        (lim[0], lim[1])
    } else {
        (lim[1], lim[0])
    }
}

/// after SDF annotation: the delays of the delayed nets from the
/// annotated limits
pub fn retime_delayed(k: &mut Kernel) -> Result<(), String> {
    let d = k.d.clone();
    let sp = &d.specify;
    for g in &sp.dgroups {
        let mut pairs = Vec::new();
        let mut lims = Vec::new();
        for &(r, dn, loc) in &g.checks {
            let Some(ci) = sp.checks.iter().position(|c| c.inst == g.inst && c.loc == loc) else { continue };
            let l = match &k.specify {
                Some(rt) => rt.checks[ci].limits.clone(),
                None => sp.checks[ci].limits.clone(),
            };
            pairs.push((r, dn));
            lims.push(check_window(sp.checks[ci].kind, &l));
        }
        let (dl, relaxed) = delayed_delays(g.vars.len(), &pairs, lims);
        if relaxed {
            let _ = writeln!(k.out, "SDF WARNING: {}: negative timing check limits are inconsistent: one was set to zero", g.inst);
        }
        for (v, x) in g.vars.iter().zip(dl) {
            if let Some(v) = *v {
                let mut ev = Ev::new(k);
                ev.assign_val(&LV::Var(v), V::from_u64(64, x as u64), 64)?;
            }
        }
    }
    Ok(())
}

/// a module output with path delays
#[derive(Debug, Clone)]
pub struct PathOut {
    pub name: String,
    /// the instance (SpecifyDesign::insts) if SDF annotation is possible
    pub sinst: Option<usize>,
    pub paths: Vec<PathDesc>,
    /// per output bit: the paths that reach it
    pub bit_paths: Vec<Vec<usize>>,
    /// pulsestyle_ondetect
    pub ondetect: bool,
    /// the time precision of the module (SDF rounding)
    pub prec: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TcKind {
    Setup,
    Hold,
    SetupHold,
    Recovery,
    Removal,
    RecRem,
    Width,
    Period,
    Skew,
    NoChange,
    TimeSkew,
    FullSkew,
}

impl TcKind {
    pub fn from_name(n: &str) -> Option<TcKind> {
        Some(match n {
            "$setup" => TcKind::Setup,
            "$hold" => TcKind::Hold,
            "$setuphold" => TcKind::SetupHold,
            "$recovery" => TcKind::Recovery,
            "$removal" => TcKind::Removal,
            "$recrem" => TcKind::RecRem,
            "$width" => TcKind::Width,
            "$period" => TcKind::Period,
            "$skew" => TcKind::Skew,
            "$nochange" => TcKind::NoChange,
            "$timeskew" => TcKind::TimeSkew,
            "$fullskew" => TcKind::FullSkew,
            _ => return None,
        })
    }
}

/// an event of a timing check: transitions (ast::TC_* mask), signal, condition
#[derive(Debug, Clone)]
pub struct TcEv {
    pub edges: u8,
    pub e: Expr,
    pub cond: Option<Expr>,
    pub port: String,
    /// the select of the port (declared indices) and the canonical text of
    /// the condition (SDF)
    pub sel: Sel,
    pub cond_key: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TCheck {
    pub kind: TcKind,
    pub name: String,
    pub inst: String,
    pub loc: crate::ast::Loc,
    /// reference event; data event (none for $width / $period)
    pub r: TcEv,
    pub d: Option<TcEv>,
    /// limits in ticks (two for $setuphold / $recrem), $width threshold
    pub limits: Vec<i64>,
    pub threshold: u64,
    pub notifier: Option<VarId>,
    /// $nochange: the trailing edge of the reference signal
    pub trail: Option<TcEv>,
    /// $timeskew / $fullskew: event_based_flag, remain_active_flag
    pub event_based: bool,
    pub remain_active: bool,
    /// $timeskew / $fullskew (timer-based): a hidden variable written when
    /// a timer expires, which wakes the check
    pub timer: Option<VarId>,
    /// $setuphold / $recrem: timestamp and timecheck conditions
    pub ts_cond: Option<Expr>,
    pub tc_cond: Option<Expr>,
    /// the instance (SpecifyDesign::insts) if SDF annotation is possible;
    /// the time precision of the module
    pub sinst: Option<usize>,
    pub prec: i32,
}

/// a port of an instance, for SDF PORT / INTERCONNECT entries
#[derive(Debug, Clone)]
pub struct SdfPort {
    pub name: String,
    pub var: VarId,
    /// "input", "output", "inout", ...
    pub dir: &'static str,
    /// declared range (left, right) of the port
    pub range: (i64, i64),
    /// the delay node of the port (into the instance for an input, out of
    /// it for an output)
    pub node: Option<usize>,
    /// per bit (lsb first): the net bit outside the instance the port is
    /// connected to (None: not a plain net bit)
    pub outer: Vec<Option<(VarId, u32)>>,
}

/// an instance, for SDF annotation
#[derive(Debug, Clone)]
pub struct SdfInst {
    /// the instance names from the top (escaped names are one component)
    pub comps: Vec<String>,
    pub path: String,
    /// module name (SDF CELLTYPE)
    pub cell: String,
    /// time precision of the module
    pub prec: i32,
    pub ports: Vec<SdfPort>,
}

#[derive(Debug, Default)]
pub struct SpecifyDesign {
    pub outs: Vec<PathOut>,
    pub checks: Vec<TCheck>,
    pub nodes: Vec<crate::specify_path::DelayNode>,
    /// instances (recorded when the design calls $sdf_annotate)
    pub insts: Vec<SdfInst>,
    /// global time precision of the design (for SDF scaling)
    pub precision: i32,
    /// specify blocks were elaborated (not --no-specify)
    pub enabled: bool,
    /// the default min:typ:max selection of SDF values (0, 1, 2)
    pub mtm: usize,
    pub dgroups: Vec<DGroup>,
}

impl SdfPort {
    /// the bit offset (lsb = 0) of a declared index
    pub fn bit_of(&self, i: i64) -> Option<u32> {
        let (l, r) = self.range;
        let off = if l >= r { i - r } else { r - i };
        let w = (l - r).abs() + 1;
        (0..w).contains(&off).then_some(off as u32)
    }
}

// ------------------------------------------------------------------ runtime

#[derive(Default)]
pub(crate) struct CheckRt {
    last_r: Option<V>,
    last_d: Option<V>,
    /// times of the last reference / data events
    t_r: Option<u64>,
    t_d: Option<u64>,
    pub(crate) limits: Vec<i64>,
    last_t: Option<V>,
    /// $timeskew / $fullskew: a timestamp event of the reference (data)
    /// waits for its timecheck event; timer expiry times
    act_r: bool,
    act_d: bool,
    due_r: Option<u64>,
    due_d: Option<u64>,
    tmr_seq: u64,
    tmr_seen: u64,
    /// $nochange: inside the window (between the leading and trailing
    /// edges), last edges, first data event in the window to decide at the
    /// trailing edge (negative end offset)
    in_win: bool,
    t_lead: Option<u64>,
    t_trail: Option<u64>,
    pending: Option<u64>,
}

pub struct SpecRt {
    pub(crate) outs: Vec<crate::specify_path::OutRt>,
    pub(crate) checks: Vec<CheckRt>,
    pub(crate) nodes: Vec<crate::specify_path::NodeRt>,
}

impl SpecRt {
    pub fn new(d: &Design) -> Option<Box<SpecRt>> {
        let s = &d.specify;
        if s.outs.is_empty() && s.checks.is_empty() && s.nodes.is_empty() && s.insts.is_empty() {
            return None;
        }
        Some(Box::new(SpecRt {
            outs: s.outs.iter().map(crate::specify_path::OutRt::new).collect(),
            checks: s.checks.iter().map(|c| CheckRt { limits: c.limits.clone(), ..Default::default() }).collect(),
            nodes: s.nodes.iter().map(|n| crate::specify_path::NodeRt::new(n.w, matches!(n.kind, crate::specify_path::NodeKind::Port))).collect(),
        }))
    }
}

fn ev(k: &mut Kernel, e: &Expr) -> Result<V, String> {
    let mut ev = Ev::new(k);
    ev.eval(e)
}

fn ev_i64(k: &mut Kernel, e: &Expr) -> Result<i64, String> {
    let v = ev(k, e)?;
    Ok(crate::eval::to_i64(&v, e.w, e.s).unwrap_or(0))
}

/// a condition of a path or timing check: x/z counts as true
fn cond_true(k: &mut Kernel, c: &Option<Expr>) -> Result<bool, String> {
    Ok(match c {
        None => true,
        Some(c) => ev(k, c)?.truth() != Some(false),
    })
}

fn fmt_time(k: &Kernel, t: u64) -> String {
    let p = k.d.precision;
    let base = (p.div_euclid(3) * 3).clamp(-15, 0);
    let mag = 10u64.pow((p - base).max(0) as u32);
    let u = match base {
        0 => "s",
        -3 => "ms",
        -6 => "us",
        -9 => "ns",
        -12 => "ps",
        _ => "fs",
    };
    format!("{}{}", t * mag, u)
}

/// an event of a timing check happened now
fn tc_event(k: &mut Kernel, e: &TcEv, last: &mut Option<V>) -> Result<bool, String> {
    let x = ev(k, &e.e)?;
    let hit = match last {
        None => false,
        Some(o) => {
            let (a, b) = (bit4(o, 0).min(2), bit4(&x, 0).min(2));
            a != b && crate::ast::TC_EDGES.iter().enumerate().any(|(i, t)| e.edges >> i & 1 == 1 && *t == (a, b))
        }
    };
    *last = Some(x);
    Ok(hit && cond_true(k, &e.cond)?)
}

fn violation(k: &mut Kernel, c: &TCheck, what: &str, t_stamp: u64, limit: i64) {
    let op = match c.kind {
        TcKind::Skew | TcKind::TimeSkew | TcKind::FullSkew => ">",
        _ => "<",
    };
    let tail = format!("interval {} {} limit {}", fmt_time(k, k.time - t_stamp), op, fmt_time(k, limit.max(0) as u64));
    violation_msg(k, c, what, &tail);
}

fn violation_msg(k: &mut Kernel, c: &TCheck, what: &str, tail: &str) {
    let file = k.d.files.get(c.loc.file as usize).cloned().unwrap_or_default();
    let now = k.time;
    let msg = format!("{}:{}: Timing violation in {}: {}{} at {}: {}", file, c.loc.line, c.inst, c.name, what, fmt_time(k, now), tail);
    let _ = writeln!(k.out, "{}", msg);
    if let Some(n) = c.notifier {
        let x = k.get(n, 0);
        let w = k.d.vars[n as usize].w;
        let nv = match bit4(&x, 0) {
            2 => V::zero(w),
            0 => V::from_u64(w, 1),
            1 => V::zero(w),
            _ => x,
        };
        let mut ev = Ev::new(k);
        let _ = ev.assign_val(&LV::Var(n), nv, w);
    }
}

/// `$__sp_tchk(k)`: a signal of timing check k changed
fn check(k: &mut Kernel, id: usize) -> Result<(), String> {
    let d = k.d.clone();
    let c = &d.specify.checks[id];
    let mut rt = k.specify.take().ok_or("no specify state")?;
    let now = k.time;
    let mut cr = std::mem::take(&mut rt.checks[id]);
    k.specify = Some(rt);
    let res = (|| -> Result<(), String> {
        let r_hit = tc_event(k, &c.r, &mut cr.last_r)?;
        let d_hit = match &c.d {
            Some(de) => tc_event(k, de, &mut cr.last_d)?,
            None => false,
        };
        let t_hit = match &c.trail {
            Some(te) => tc_event(k, te, &mut cr.last_t)?,
            None => false,
        };
        let lim = |i: usize| cr.limits.get(i).copied().unwrap_or(0);
        // timestamp events first: simultaneous events give a zero interval
        match c.kind {
            TcKind::Setup | TcKind::Removal => {
                // timestamp: data, timecheck: reference
                if d_hit {
                    cr.t_d = Some(now);
                }
                if r_hit {
                    if let Some(t) = cr.t_d {
                        if ((now - t) as i64) < lim(0) {
                            violation(k, c, "", t, lim(0));
                        }
                    }
                }
            }
            TcKind::Hold | TcKind::Recovery => {
                if r_hit {
                    cr.t_r = Some(now);
                }
                if d_hit {
                    if let Some(t) = cr.t_r {
                        if ((now - t) as i64) < lim(0) {
                            violation(k, c, "", t, lim(0));
                        }
                    }
                }
            }
            TcKind::SetupHold | TcKind::RecRem => {
                let (a, b) = if c.kind == TcKind::SetupHold { (" (setup)", " (hold)") } else { (" (recovery)", " (removal)") };
                // timestamp / timecheck conditions
                let ts = cond_true(k, &c.ts_cond)?;
                let tc = cond_true(k, &c.tc_cond)?;
                if c.kind == TcKind::SetupHold {
                    // setup: data then reference; hold: reference then data.
                    // A negative limit moves the violation window
                    // (reference - setup, reference + hold) to one side.
                    let (su, ho) = (lim(0), lim(1));
                    if d_hit && ts {
                        cr.t_d = Some(now);
                    }
                    if r_hit {
                        if ts {
                            cr.t_r = Some(now);
                        }
                        if let (Some(t), true) = (cr.t_d, tc) {
                            let iv = (now - t) as i64;
                            if iv < su && (ho >= 0 || iv > -ho) {
                                violation(k, c, a, t, su);
                            }
                        }
                    }
                    if d_hit && tc {
                        if let Some(t) = cr.t_r {
                            let iv = (now - t) as i64;
                            if iv < ho && (su >= 0 || iv > -su) && !(r_hit && su > 0) {
                                violation(k, c, b, t, ho);
                            }
                        }
                    }
                } else {
                    // recovery: reference then data; removal: data then reference
                    let (rec, rem) = (lim(0), lim(1));
                    if r_hit && ts {
                        cr.t_r = Some(now);
                    }
                    if d_hit {
                        if ts {
                            cr.t_d = Some(now);
                        }
                        if let (Some(t), true) = (cr.t_r, tc) {
                            let iv = (now - t) as i64;
                            if iv < rec && (rem >= 0 || iv > -rem) {
                                violation(k, c, a, t, rec);
                            }
                        }
                    }
                    if r_hit && tc {
                        if let Some(t) = cr.t_d {
                            let iv = (now - t) as i64;
                            if iv < rem && (rec >= 0 || iv > -rec) && !(d_hit && rec > 0) {
                                violation(k, c, b, t, rem);
                            }
                        }
                    }
                }
            }
            TcKind::NoChange => {
                // violation: a data event inside (leading edge - start,
                // trailing edge + end); edges first, so that a data event at
                // an edge counts as just after it
                let (st, en) = (lim(0), lim(1));
                if r_hit {
                    cr.in_win = true;
                    cr.t_lead = Some(now);
                    cr.t_trail = None;
                    cr.pending = None;
                    if let Some(td) = cr.t_d {
                        if st > 0 && ((now - td) as i64) < st {
                            violation_msg(k, c, "", &format!("data event at {} in the window", fmt_time(k, td)));
                        }
                    }
                }
                if t_hit && cr.in_win {
                    cr.in_win = false;
                    cr.t_trail = Some(now);
                    if let Some(td) = cr.pending.take() {
                        if (td as i64) < now as i64 + en {
                            violation_msg(k, c, "", &format!("data event at {} in the window", fmt_time(k, td)));
                        }
                    }
                }
                if d_hit {
                    cr.t_d = Some(now);
                    let after_lead = cr.t_lead.map_or(false, |tl| (now - tl) as i64 > -st);
                    if cr.in_win && after_lead {
                        if en >= 0 {
                            violation_msg(k, c, "", &format!("data event at {} in the window", fmt_time(k, now)));
                        } else if cr.pending.is_none() {
                            cr.pending = Some(now);
                        }
                    } else if let (false, Some(tt), true) = (cr.in_win, cr.t_trail, after_lead) {
                        if (now as i64) < tt as i64 + en {
                            violation_msg(k, c, "", &format!("data event at {} in the window", fmt_time(k, now)));
                        }
                    }
                }
            }
            TcKind::TimeSkew | TcKind::FullSkew => {
                let full = c.kind == TcKind::FullSkew;
                let (l1, l2) = (lim(0), if full { lim(1) } else { 0 });
                let woke = match c.timer {
                    Some(tv) => {
                        let x = k.get(tv, 0).lo();
                        let w = x != cr.tmr_seen;
                        cr.tmr_seen = x;
                        w
                    }
                    None => false,
                };
                let eb = c.event_based;
                let mut arm: Vec<u64> = Vec::new();
                let (mut r_used, mut d_used) = (false, false);
                if !full && r_hit {
                    // a reference event starts a new skew interval
                    cr.t_r = Some(now);
                    cr.act_r = true;
                    if !eb {
                        cr.due_r = Some(now + l1.max(0) as u64);
                        arm.push(now + l1.max(0) as u64);
                    }
                    r_used = true;
                }
                // timecheck events of pending timestamps
                if full && r_hit && cr.act_d {
                    r_used = true;
                    let t = cr.t_d.unwrap_or(now);
                    if eb && (now - t) as i64 > l2 {
                        violation(k, c, "", t, l2);
                        cr.act_d = c.remain_active;
                    } else {
                        cr.act_d = false;
                    }
                    cr.due_d = None;
                }
                if d_hit && cr.act_r {
                    d_used = true;
                    let t = cr.t_r.unwrap_or(now);
                    if eb {
                        if (now - t) as i64 > l1 {
                            violation(k, c, "", t, l1);
                            cr.act_r = c.remain_active;
                        } else if full {
                            cr.act_r = false;
                        }
                    } else {
                        cr.act_r = false;
                        cr.due_r = None;
                    }
                }
                // $fullskew: either event starts an interval (both at once: none)
                if full && r_hit && d_hit && !r_used && !d_used {
                    r_used = true;
                    d_used = true;
                }
                if full && r_hit && !r_used {
                    cr.t_r = Some(now);
                    cr.act_r = true;
                    if !eb {
                        cr.due_r = Some(now + l1.max(0) as u64);
                        arm.push(now + l1.max(0) as u64);
                    }
                }
                if full && d_hit && !d_used {
                    cr.t_d = Some(now);
                    cr.act_d = true;
                    if !eb {
                        cr.due_d = Some(now + l2.max(0) as u64);
                        arm.push(now + l2.max(0) as u64);
                    }
                }
                // expired timers: no timecheck event within the limit
                for (due, t, l, which) in [(cr.due_r, cr.t_r, l1, 0), (cr.due_d, cr.t_d, l2, 1)] {
                    if let (Some(du), Some(t)) = (due, t) {
                        if du < now || (du == now && woke) {
                            let tail = format!("interval {} >= limit {}", fmt_time(k, now - t), fmt_time(k, l.max(0) as u64));
                            violation_msg(k, c, "", &tail);
                            if which == 0 {
                                cr.due_r = None;
                                cr.act_r = false;
                            } else {
                                cr.due_d = None;
                                cr.act_d = false;
                            }
                        }
                    }
                }
                if let Some(tv) = c.timer {
                    for at in arm {
                        cr.tmr_seq += 1;
                        let w = k.d.vars[tv as usize].w;
                        let t = crate::eval::Target { var: tv, off: 0, lo: 0, n: w, full: true, valid: true, cel: None };
                        k.nba_schedule(at, t, V::from_u64(w, cr.tmr_seq));
                    }
                }
            }
            TcKind::Skew => {
                if r_hit {
                    cr.t_r = Some(now);
                }
                if d_hit {
                    if let Some(t) = cr.t_r {
                        if (now - t) as i64 > lim(0) {
                            violation(k, c, "", t, lim(0));
                        }
                    }
                }
            }
            TcKind::Period => {
                if r_hit {
                    if let Some(t) = cr.t_r {
                        if ((now - t) as i64) < lim(0) {
                            violation(k, c, "", t, lim(0));
                        }
                    }
                    cr.t_r = Some(now);
                }
            }
            TcKind::Width => {
                // the reference edge starts a pulse, the opposite edge (data event) ends it
                if d_hit {
                    if let Some(t) = cr.t_r.take() {
                        let wdt = now - t;
                        if (wdt as i64) < lim(0) && wdt >= c.threshold {
                            violation(k, c, "", t, lim(0));
                        }
                    }
                }
                if r_hit {
                    cr.t_r = Some(now);
                }
            }
        }
        Ok(())
    })();
    if let Some(rt) = k.specify.as_mut() {
        rt.checks[id] = cr;
    }
    res
}

pub fn systask(k: &mut Kernel, name: &str, args: &[SysArg], scope: &str) -> Result<Flow, String> {
    let id = |k: &mut Kernel| -> Result<usize, String> {
        match args.first() {
            Some(SysArg::E(e)) => Ok(ev_i64(k, e)? as usize),
            _ => Err(format!("{} needs an argument", name)),
        }
    };
    match name {
        "$__sp_tchk" => {
            let i = id(k)?;
            check(k, i)?;
        }
        "$__sp_node" => {
            let i = id(k)?;
            crate::specify_path::update(k, i)?;
        }
        "$sdf_annotate" => crate::sdf_annotate::systask(k, args, scope)?,
        _ => return Err(format!("unsupported system task {}", name)),
    }
    Ok(Flow::Normal)
}
