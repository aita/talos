//! Specify blocks (IEEE 1800-2017 §30, §31): module path delays, timing
//! checks with notifiers, and SDF back-annotation (`$sdf_annotate`).
//!
//! Like iverilog, specify blocks are ignored unless enabled (`-gspecify` or
//! `--specify`).
//!
//! *Path delays.* The drivers of a module output with paths are redirected
//! to a hidden net (`out$path`); a process sensitive to that net and to the
//! path sources copies it to the output with the delay of the path from the
//! most recently changed source (several at once: the smallest delay),
//! chosen by the transition (0->1, 1->0, ->z, x transitions per §30.5.2),
//! with inertial (pulse-rejecting) semantics as iverilog applies them.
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
//! *SDF*: `$sdf_annotate(file [, scope])` reads IOPATH delays (the typical
//! of min:typ:max triples, scaled by the SDF TIMESCALE) and the
//! SETUP / HOLD / SETUPHOLD / RECOVERY / REMOVAL / RECREM / WIDTH / PERIOD /
//! SKEW timing checks, and replaces the values of the matching paths and
//! checks of the named cell instances (`*`: every instance of the cell type).

use crate::eval::{Env, Ev, Flow};
use crate::ir::*;
use crate::sim::Kernel;
use crate::value::V;
use std::io::Write;

/// delays of the six transitions 0->1, 1->0, 0->z, z->1, 1->z, z->0 (ticks)
pub type Delays6 = [u64; 6];

/// expand 1, 2, 3, 6 (or 12: the first six) delay values (§30.5.1)
pub fn expand(d: &[u64]) -> Delays6 {
    match d.len() {
        0 => [0; 6],
        1 => [d[0]; 6],
        2 => [d[0], d[1], d[0], d[0], d[1], d[1]],
        3 => [d[0], d[1], d[2], d[0], d[2], d[1]],
        _ => [d[0], d[1], d[2], d[3], d[4], d[5]],
    }
}

/// delay of a transition between 4-state values (0, 1, 2 = x, 3 = z)
fn trans_delay(d: &Delays6, from: u8, to: u8) -> u64 {
    let [r, f, rz, zr, fz, zf] = *d;
    match (from, to) {
        (a, b) if a == b => 0,
        (0, 1) => r,
        (1, 0) => f,
        (0, 3) => rz,
        (3, 1) => zr,
        (1, 3) => fz,
        (3, 0) => zf,
        (0, 2) => r.min(rz),
        (1, 2) => f.min(fz),
        (3, 2) => zr.min(zf),
        (2, 0) => f.max(zf),
        (2, 1) => r.max(zr),
        _ => fz.max(rz),
    }
}

fn bit4(x: &V, i: u32) -> u8 {
    match x.bit(i) {
        (false, false) => 0,
        (true, false) => 1,
        (true, true) => 2,
        (false, true) => 3,
    }
}

#[derive(Debug, Clone)]
pub struct PathDesc {
    /// source signals with their port names (SDF) and the edge of an
    /// edge-sensitive path
    pub srcs: Vec<(Expr, String)>,
    pub edge: Edge,
    pub cond: Option<Expr>,
    /// canonical text of the condition, to match SDF COND entries
    pub cond_key: Option<String>,
    pub ifnone: bool,
    pub delays: Delays6,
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

/// a module output with path delays
#[derive(Debug, Clone)]
pub struct PathOut {
    pub out: VarId,
    /// the hidden net driven by the module's logic
    pub pre: VarId,
    pub name: String,
    /// instance path and module name (for SDF)
    pub inst: String,
    pub cell: String,
    pub paths: Vec<PathDesc>,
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
}

#[derive(Debug, Clone)]
pub struct TCheck {
    pub kind: TcKind,
    pub name: String,
    pub inst: String,
    pub cell: String,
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
}

#[derive(Debug, Default)]
pub struct SpecifyDesign {
    pub outs: Vec<PathOut>,
    pub checks: Vec<TCheck>,
    /// global time precision of the design (for SDF scaling)
    pub precision: i32,
    /// specify blocks were elaborated (-gspecify)
    pub enabled: bool,
}

// ------------------------------------------------------------------ runtime

#[derive(Default)]
struct OutRt {
    /// last values and change times of the sources, per path
    src_last: Vec<Vec<(Option<V>, Option<u64>)>>,
    pre_last: Option<V>,
    delays: Vec<Delays6>,
    /// delay of the pending update
    next: u64,
}

#[derive(Default)]
struct CheckRt {
    last_r: Option<V>,
    last_d: Option<V>,
    /// times of the last reference / data events
    t_r: Option<u64>,
    t_d: Option<u64>,
    limits: Vec<i64>,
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
    outs: Vec<OutRt>,
    checks: Vec<CheckRt>,
}

impl SpecRt {
    pub fn new(d: &Design) -> Option<Box<SpecRt>> {
        let s = &d.specify;
        if s.outs.is_empty() && s.checks.is_empty() {
            return None;
        }
        Some(Box::new(SpecRt {
            outs: s.outs.iter().map(|o| OutRt { src_last: o.paths.iter().map(|p| vec![(None, None); p.srcs.len()]).collect(), delays: o.paths.iter().map(|p| p.delays).collect(), ..Default::default() }).collect(),
            checks: s.checks.iter().map(|c| CheckRt { limits: c.limits.clone(), ..Default::default() }).collect(),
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

fn edge_hit(edge: Edge, old: &V, new: &V) -> bool {
    let (o, n) = (bit4(old, 0), bit4(new, 0));
    let (o, n) = (o.min(2), n.min(2));
    match edge {
        Edge::Any => true,
        Edge::Pos => (o == 0 && n != 0) || (o == 2 && n == 1),
        Edge::Neg => (o == 1 && n != 1) || (o == 2 && n == 0),
    }
}

/// `$__sp_path(k)`: the hidden net of output k (or a source) changed;
/// true if the output must be updated, with the delay for `$__sp_pathd(k)`
fn path_update(k: &mut Kernel, id: usize) -> Result<bool, String> {
    let d = k.d.clone();
    let po = &d.specify.outs[id];
    let mut rt = k.specify.take().ok_or("no specify state")?;
    let r = (|| -> Result<bool, String> {
        let now = k.time;
        // source changes
        for (pi, p) in po.paths.iter().enumerate() {
            for (si, (e, _)) in p.srcs.iter().enumerate() {
                let x = ev(k, e)?;
                let slot = &mut rt.outs[id].src_last[pi][si];
                // the first evaluation (time 0) counts as a change
                let changed = match &slot.0 {
                    None => true,
                    Some(o) => !crate::value::ceq(e.w.max(1), o, &x) && edge_hit(p.edge, o, &x),
                };
                if changed {
                    slot.1 = Some(now);
                }
                slot.0 = Some(x);
            }
        }
        let pre = ev(k, &Expr::new(EK::Var(po.pre), d.vars[po.pre as usize].w, false))?;
        let w = d.vars[po.out as usize].w.max(1);
        if rt.outs[id].pre_last.as_ref().map_or(false, |o| crate::value::ceq(w, o, &pre)) {
            return Ok(false);
        }
        rt.outs[id].pre_last = Some(pre.clone());
        // active paths: conditions true; an ifnone path when no conditional
        // path between the same source and destination is active
        let mut active = Vec::new();
        let mut cond_srcs: Vec<usize> = Vec::new();
        for (pi, p) in po.paths.iter().enumerate() {
            if p.ifnone {
                continue;
            }
            if cond_true(k, &p.cond)? {
                if p.cond.is_some() {
                    cond_srcs.push(pi);
                }
                active.push(pi);
            }
        }
        for (pi, p) in po.paths.iter().enumerate() {
            if p.ifnone && !cond_srcs.iter().any(|&ci| po.paths[ci].srcs.iter().map(|s| &s.1).eq(p.srcs.iter().map(|s| &s.1))) {
                active.push(pi);
            }
        }
        // the most recently changed sources
        let latest = active.iter().filter_map(|&pi| rt.outs[id].src_last[pi].iter().filter_map(|s| s.1).max()).max();
        let chosen: Vec<usize> = match latest {
            Some(t) => active.iter().copied().filter(|&pi| rt.outs[id].src_last[pi].iter().any(|s| s.1 == Some(t))).collect(),
            None => active.clone(),
        };
        let cur = ev(k, &Expr::new(EK::Var(po.out), w, false))?;
        let mut delay: Option<u64> = None;
        for pi in chosen {
            let dl = &rt.outs[id].delays[pi];
            // a vector: the largest delay over the changing bits
            let mut dd = 0;
            for b in 0..w {
                dd = dd.max(trans_delay(dl, bit4(&cur, b), bit4(&pre, b)));
            }
            // measured from the source change, as iverilog does: a change
            // caused by an input without a path is not delayed past that
            let dd = match latest {
                Some(t) => (t + dd).saturating_sub(now),
                None => dd,
            };
            delay = Some(delay.map_or(dd, |x: u64| x.min(dd)));
        }
        rt.outs[id].next = delay.unwrap_or(0);
        Ok(true)
    })();
    k.specify = Some(rt);
    r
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
                        k.vpi_schedule(at, t, V::from_u64(w, cr.tmr_seq));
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

pub fn sysfunc(k: &mut Kernel, name: &str, args: &[Expr], w: u32) -> Result<V, String> {
    let id = ev_i64(k, &args[0])? as usize;
    match name {
        "$__sp_path" => Ok(V::bool1(path_update(k, id)?)),
        "$__sp_pathd" => Ok(V::from_u64(w.max(64), k.specify.as_ref().map_or(0, |s| s.outs[id].next))),
        _ => Err(format!("unsupported system function {}", name)),
    }
}

pub fn systask(k: &mut Kernel, name: &str, args: &[SysArg], scope: &str) -> Result<Flow, String> {
    match name {
        "$__sp_tchk" => {
            if let Some(SysArg::E(e)) = args.first() {
                let id = ev_i64(k, e)? as usize;
                check(k, id)?;
            }
        }
        "$sdf_annotate" => {
            let file = match args.first() {
                Some(SysArg::E(e)) => {
                    let v = ev(k, e)?;
                    crate::value::to_str(e.w, &v)
                }
                _ => return Err("$sdf_annotate needs a file name".into()),
            };
            let root = match args.get(1) {
                Some(SysArg::Scope(s)) => s.clone(),
                _ => scope.split('.').next().unwrap_or("").to_string(),
            };
            if k.specify.is_none() {
                if k.d.specify.enabled {
                    let _ = writeln!(k.out, "SDF WARNING: {}: the design has no specify paths or timing checks to annotate", file);
                } else {
                    let _ = writeln!(k.out, "SDF WARNING: {}: no specify blocks (enable them with -gspecify)", file);
                }
                return Ok(Flow::Normal);
            }
            match std::fs::read_to_string(&file) {
                Ok(text) => sdf::annotate(k, &text, &root).map_err(|e| format!("{}: {}", file, e))?,
                Err(e) => {
                    let _ = writeln!(k.out, "SDF ERROR: {}: {}", file, e);
                }
            }
        }
        _ => return Err(format!("unsupported system task {}", name)),
    }
    Ok(Flow::Normal)
}

// ------------------------------------------------------------------ SDF

mod sdf {
    use super::*;

    #[derive(Debug)]
    enum S {
        Atom(String),
        List(Vec<S>),
    }

    fn tokens(t: &str) -> Vec<String> {
        let mut out = Vec::new();
        let b = t.as_bytes();
        let mut i = 0;
        while i < b.len() {
            let c = b[i];
            if c.is_ascii_whitespace() {
                i += 1;
            } else if c == b'/' && b.get(i + 1) == Some(&b'/') {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
            } else if c == b'(' || c == b')' {
                out.push((c as char).to_string());
                i += 1;
            } else if c == b'"' {
                let s = i + 1;
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += 1;
                }
                out.push(format!("\"{}", &t[s..i.min(b.len())]));
                i += 1;
            } else {
                let s = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'(' && b[i] != b')' {
                    i += 1;
                }
                out.push(t[s..i].to_string());
            }
        }
        out
    }

    fn parse(toks: &[String], i: &mut usize) -> Result<S, String> {
        if toks.get(*i).map(|s| s.as_str()) == Some("(") {
            *i += 1;
            let mut l = Vec::new();
            while toks.get(*i).map(|s| s.as_str()) != Some(")") {
                if *i >= toks.len() {
                    return Err("unbalanced parentheses".into());
                }
                l.push(parse(toks, i)?);
            }
            *i += 1;
            Ok(S::List(l))
        } else {
            let a = toks.get(*i).cloned().ok_or("unexpected end of file")?;
            *i += 1;
            Ok(S::Atom(a))
        }
    }

    fn head(s: &S) -> Option<String> {
        match s {
            S::List(l) => match l.first() {
                Some(S::Atom(a)) => Some(a.to_ascii_uppercase()),
                _ => None,
            },
            _ => None,
        }
    }

    fn items(s: &S) -> &[S] {
        match s {
            S::List(l) if !l.is_empty() => &l[1..],
            _ => &[],
        }
    }

    fn atom(s: &S) -> Option<String> {
        match s {
            S::Atom(a) => Some(a.trim_start_matches('"').to_string()),
            _ => None,
        }
    }

    /// which paths an IOPATH entry annotates
    enum PathSel {
        Any,
        /// COND: the paths with this condition (canonical text)
        Cond(String),
        /// CONDELSE: the ifnone paths
        Else,
    }

    /// the text of an S-expression (an SDF condition)
    fn text_of(s: &S) -> String {
        match s {
            S::Atom(a) => a.clone(),
            S::List(l) => format!("({})", l.iter().map(text_of).collect::<Vec<_>>().join(" ")),
        }
    }

    /// `expand` with absent values
    fn expand_opt(d: &[Option<u64>]) -> [Option<u64>; 6] {
        match d.len() {
            0 => [None; 6],
            1 => [d[0]; 6],
            2 => [d[0], d[1], d[0], d[0], d[1], d[1]],
            3 => [d[0], d[1], d[2], d[0], d[2], d[1]],
            _ => [d[0], d[1], d[2], d[3], d[4], d[5]],
        }
    }

    /// an rvalue `(v)`, `(min:typ:max)` or `()`: the typical value
    fn rvalue(s: &S) -> Option<f64> {
        let l = match s {
            S::List(l) => l,
            S::Atom(a) => return a.parse().ok(),
        };
        let a = match l.first() {
            Some(S::Atom(a)) => a,
            _ => return None,
        };
        let parts: Vec<&str> = a.split(':').collect();
        let t = if parts.len() == 3 { parts[1] } else { parts[0] };
        t.parse().ok()
    }

    /// a port specification: name, or `(posedge name)`, or a bit select
    fn port(s: &S) -> Option<(String, Option<u8>)> {
        match s {
            S::Atom(a) => Some((a.split('[').next().unwrap().to_string(), None)),
            S::List(l) => {
                let e = match l.first() {
                    Some(S::Atom(a)) => a.to_ascii_lowercase(),
                    _ => return None,
                };
                let n = l.get(1).and_then(atom)?;
                let m = match e.as_str() {
                    "posedge" => crate::ast::TC_POS,
                    "negedge" => crate::ast::TC_NEG,
                    _ => crate::ast::TC_ANY,
                };
                Some((n.split('[').next().unwrap().to_string(), Some(m)))
            }
        }
    }

    pub fn annotate(k: &mut Kernel, text: &str, root: &str) -> Result<(), String> {
        let toks = tokens(text);
        let mut i = 0;
        let top = parse(&toks, &mut i)?;
        if head(&top).as_deref() != Some("DELAYFILE") {
            return Err("not an SDF file (no DELAYFILE)".into());
        }
        // SDF time unit as a power of ten of a second (default 1ns)
        let mut unit = (1.0f64, -9i32);
        let mut divider = '.';
        for it in items(&top) {
            match head(it).as_deref() {
                Some("TIMESCALE") => {
                    let txt: String = items(it).iter().filter_map(atom).collect::<Vec<_>>().join("");
                    let n: String = txt.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                    let u = &txt[n.len()..];
                    let e = match u.trim() {
                        "s" => 0,
                        "ms" => -3,
                        "us" => -6,
                        "ns" => -9,
                        "ps" => -12,
                        "fs" => -15,
                        _ => -9,
                    };
                    unit = (n.parse().unwrap_or(1.0), e);
                }
                Some("DIVIDER") => {
                    if let Some(d) = items(it).first().and_then(atom) {
                        divider = d.chars().next().unwrap_or('.');
                    }
                }
                _ => {}
            }
        }
        let prec = k.d.precision;
        let ticks = |v: f64| -> u64 {
            let f = v * unit.0 * 10f64.powi(unit.1 - prec);
            if f <= 0.0 {
                0
            } else {
                f.round() as u64
            }
        };
        let d = k.d.clone();
        for cell in items(&top).iter().filter(|c| head(c).as_deref() == Some("CELL")) {
            let mut ctype = String::new();
            let mut inst: Option<String> = None;
            for it in items(cell) {
                match head(it).as_deref() {
                    Some("CELLTYPE") => ctype = items(it).first().and_then(atom).unwrap_or_default(),
                    Some("INSTANCE") => inst = Some(items(it).first().and_then(atom).unwrap_or_default().replace(divider, ".")),
                    _ => {}
                }
            }
            // instances this cell entry applies to
            let matches = |path: &str, cell_name: &str| -> bool {
                if !ctype.is_empty() && ctype != cell_name {
                    return false;
                }
                match inst.as_deref() {
                    Some("*") => true,
                    Some("") | None => path == root,
                    Some(p) => path == format!("{}.{}", root, p) || (root.is_empty() && path == p),
                }
            };
            for spec in items(cell) {
                match head(spec).as_deref() {
                    Some("DELAY") => {
                        for ab in items(spec) {
                            // ABSOLUTE replaces, INCREMENT adds
                            let incr = head(ab).as_deref() == Some("INCREMENT");
                            // IOPATH, COND [label] expr IOPATH, CONDELSE IOPATH
                            for ent in items(ab) {
                                let (io, sel) = match head(ent).as_deref() {
                                    Some("IOPATH") => (ent, PathSel::Any),
                                    Some("COND") => {
                                        let a = items(ent);
                                        let io = match a.last() {
                                            Some(x) if head(x).as_deref() == Some("IOPATH") => x,
                                            _ => continue,
                                        };
                                        let mut parts = &a[..a.len() - 1];
                                        if let Some(S::Atom(q)) = parts.first() {
                                            if q.starts_with('"') {
                                                parts = &parts[1..];
                                            }
                                        }
                                        let text: Vec<String> = parts.iter().map(text_of).collect();
                                        match sdf_cond_key(&text.join(" ")) {
                                            Some(key) => (io, PathSel::Cond(key)),
                                            None => continue,
                                        }
                                    }
                                    Some("CONDELSE") => match items(ent).last() {
                                        Some(x) if head(x).as_deref() == Some("IOPATH") => (x, PathSel::Else),
                                        _ => continue,
                                    },
                                    _ => continue,
                                };
                                let a = items(io);
                                if a.len() < 3 {
                                    continue;
                                }
                                let (src, edge) = match port(&a[0]) {
                                    Some(p) => p,
                                    None => continue,
                                };
                                let dst = match atom(&a[1]) {
                                    Some(x) => x.split('[').next().unwrap().to_string(),
                                    None => continue,
                                };
                                // an empty value `()` leaves that transition's delay as it is
                                let vals: Vec<Option<u64>> = a[2..].iter().map(|v| rvalue(v).map(ticks)).collect();
                                let nd = expand_opt(&vals);
                                for (oi, po) in d.specify.outs.iter().enumerate() {
                                    if po.name != dst || !matches(&po.inst, &po.cell) {
                                        continue;
                                    }
                                    for (pi, p) in po.paths.iter().enumerate() {
                                        let edge_ok = match edge {
                                            None => true,
                                            Some(m) => (m == crate::ast::TC_POS && p.edge == Edge::Pos) || (m == crate::ast::TC_NEG && p.edge == Edge::Neg) || m == crate::ast::TC_ANY,
                                        };
                                        let sel_ok = match &sel {
                                            PathSel::Any => true,
                                            PathSel::Cond(key) => p.cond_key.as_ref() == Some(key),
                                            PathSel::Else => p.ifnone,
                                        };
                                        if sel_ok && edge_ok && p.srcs.iter().any(|s| s.1 == src) {
                                            let rt = k.specify.as_mut().unwrap();
                                            let cur = &mut rt.outs[oi].delays[pi];
                                            for t in 0..6 {
                                                if let Some(v) = nd[t] {
                                                    cur[t] = if incr { cur[t] + v } else { v };
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Some("TIMINGCHECK") => {
                        for tc in items(spec) {
                            let kind = match head(tc).as_deref() {
                                Some("SETUP") => TcKind::Setup,
                                Some("HOLD") => TcKind::Hold,
                                Some("SETUPHOLD") => TcKind::SetupHold,
                                Some("RECOVERY") => TcKind::Recovery,
                                Some("REMOVAL") => TcKind::Removal,
                                Some("RECREM") => TcKind::RecRem,
                                Some("WIDTH") => TcKind::Width,
                                Some("PERIOD") => TcKind::Period,
                                Some("SKEW") => TcKind::Skew,
                                _ => continue,
                            };
                            let a = items(tc);
                            let one = matches!(kind, TcKind::Width | TcKind::Period);
                            let np = if one { 1 } else { 2 };
                            if a.len() <= np {
                                continue;
                            }
                            let ports: Vec<(String, Option<u8>)> = a[..np].iter().filter_map(port).collect();
                            if ports.len() != np {
                                continue;
                            }
                            let lims: Vec<i64> = a[np..].iter().filter_map(rvalue).map(|v| ticks(v) as i64).collect();
                            for (ci, c) in d.specify.checks.iter().enumerate() {
                                if c.kind != kind || !matches(&c.inst, &c.cell) {
                                    continue;
                                }
                                // SDF lists (data, reference) for SETUP, like the Verilog task
                                let (rp, dp) = match kind {
                                    TcKind::Setup => (&ports[1], Some(&ports[0])),
                                    _ if one => (&ports[0], None),
                                    _ => (&ports[0], Some(&ports[1])),
                                };
                                let ok_r = c.r.port == rp.0 && rp.1.map_or(true, |m| m == c.r.edges);
                                let ok_d = match (dp, &c.d) {
                                    (Some(p), Some(e)) => e.port == p.0 && p.1.map_or(true, |m| m == e.edges),
                                    (None, None) => true,
                                    _ => false,
                                };
                                if ok_r && ok_d {
                                    let rt = k.specify.as_mut().unwrap();
                                    for (j, l) in lims.iter().enumerate() {
                                        if j < rt.checks[ci].limits.len() {
                                            rt.checks[ci].limits[j] = *l;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
}
