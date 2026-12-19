//! Code coverage: statement, toggle and FSM state coverage, the coverage
//! types `SV_COV_STATEMENT`, `SV_COV_TOGGLE` and `SV_COV_FSM_STATE` of
//! `$coverage_control`, `$coverage_get_max` and `$coverage_get` (IEEE
//! 1800-2017 40.3), and the code coverage part of the `--coverage` report.
//!
//! The LRM leaves the coverage models to the tool. Talos uses:
//!
//! * *statements*: each procedural statement (not `begin`/`end` blocks) of
//!   the initial, always and final procedures and the module tasks and
//!   functions of a module, interface or program instance (a statement with
//!   a delay or event control counts once); covered once it started
//!   executing;
//! * *toggle*: each bit of each integral (not unpacked array, not real,
//!   string, class handle or event) variable and net of an instance, ports
//!   included, counts twice: covered when it changed 0 -> 1, and when it
//!   changed 1 -> 0 (changes from or to x / z do not count);
//! * *FSM states*: a state variable is a variable that is the expression of
//!   a `case` statement whose item labels are all constants, and that is
//!   assigned inside the items of such a case, or assigned from a variable
//!   that is (the "next state" of the two-process style). Its states are the
//!   members of its enum type, or else the case item labels; a state is
//!   covered once the variable held it.
//!
//! Nothing is instrumented unless code coverage is enabled (`--code-coverage`,
//! or a design that asks for one of these coverage types): simulation speed
//! is unchanged otherwise. Instrumentation works on the elaborated design.
//! Every counted statement is preceded by `hit[i] = hit[i] | en[i]` on two
//! hidden bit arrays (compiled by the JIT like any assignment; `en` is the
//! start / stop state). Toggles and FSM states are recorded by hidden
//! processes `always @(v) $__cg_cc_tog(slot, v)` / `$__cg_cc_fsm(k, v)`,
//! which always run interpreted.
//!
//! The scope arguments select instances: `$root` (or no arguments) is the
//! whole design; a hierarchical instance name selects that instance
//! (`SV_COV_MODULE`) or that instance and the instances below it
//! (`SV_COV_HIER`); a string lists module (definition) names, separated by
//! commas, and selects all their instances (and those below them with
//! `SV_COV_HIER`); a string may also hold a hierarchical instance name.

use crate::ast::Loc;
use crate::eval::Ev;
use crate::ir::*;
use crate::sim::Kernel;
use crate::value::{self as val, V};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

const OK: i64 = 1;
const NOCOV: i64 = 0;
const ERROR: i64 = -1;
const OVERFLOW: i64 = -2;
const FSM_STATE: i64 = 21;
const STATEMENT: i64 = 22;
const TOGGLE: i64 = 23;

#[derive(Debug, Clone)]
pub struct Tog {
    pub inst: u32,
    pub name: String,
    pub w: u32,
}

#[derive(Debug, Clone)]
pub struct Fsm {
    pub inst: u32,
    pub name: String,
    pub var: VarId,
    /// state name (or value) and value
    pub states: Vec<(String, u64)>,
}

/// the instrumentation of a design
#[derive(Debug, Default, Clone)]
pub struct CodeCov {
    /// the design asks for statement, toggle or FSM state coverage
    pub wanted: bool,
    /// the design is instrumented
    pub on: bool,
    /// instances: path, module name
    pub insts: Vec<(String, String)>,
    /// statements: instance, location
    pub stmts: Vec<(u32, Loc)>,
    /// hidden bit arrays: statement executed, statement coverage started
    pub hit: VarId,
    pub en: VarId,
    /// toggle coverage signals (a variable may be listed under several
    /// names: a port in the instance and the connected signal above it)
    pub togs: Vec<Tog>,
    /// monitored variables: the signals listing each
    pub tog_vars: Vec<Vec<u32>>,
    pub fsms: Vec<Fsm>,
}

#[derive(Debug, Default, Clone)]
struct TogRt {
    on: bool,
    rise: Vec<u64>,
    fall: Vec<u64>,
}

/// code coverage runtime state
#[derive(Debug, Default)]
pub struct State {
    /// last value of each monitored variable
    prev: Vec<Option<(Vec<u64>, Vec<u64>)>>,
    togs: Vec<TogRt>,
    /// FSM: collecting, visited states
    fsms: Vec<(bool, Vec<bool>)>,
}

fn state(k: &mut Kernel) -> &mut State {
    let d = k.d.clone();
    let c = &d.code_cov;
    k.ccov.get_or_insert_with(|| {
        Box::new(State {
            prev: vec![None; c.tog_vars.len()],
            togs: c.togs.iter().map(|t| TogRt { on: true, rise: vec![0; val::nwords(t.w).max(1)], fall: vec![0; val::nwords(t.w).max(1)] }).collect(),
            fsms: c.fsms.iter().map(|f| (true, vec![false; f.states.len()])).collect(),
        })
    })
}

// ------------------------------------------------------------ instrumenting

/// the instance of a scope path: the longest instance path that is a prefix
fn inst_of(insts: &[(String, String)], path: &str) -> Option<u32> {
    let mut best: Option<(usize, u32)> = None;
    for (i, (p, _)) in insts.iter().enumerate() {
        let under = path == p || (path.starts_with(p.as_str()) && matches!(path.as_bytes().get(p.len()), Some(b'.')));
        if under && best.map_or(true, |(l, _)| p.len() > l) {
            best = Some((p.len(), i as u32));
        }
    }
    best.map(|b| b.1)
}

const PROC_KINDS: [&str; 6] = ["initial", "final", "always", "always_comb", "always_ff", "always_latch"];

/// the user code of the design: (instance, process or function, body)
enum Unit {
    Proc(usize),
    Func(FuncId),
}

fn units(d: &Design, insts: &[(String, String)]) -> Vec<(u32, Unit)> {
    let mut out = Vec::new();
    for (i, p) in d.procs.iter().enumerate() {
        if let Some((path, kind)) = p.name.rsplit_once('.') {
            if PROC_KINDS.contains(&kind) {
                if let Some(ii) = inst_of(insts, path) {
                    out.push((ii, Unit::Proc(i)));
                }
            }
        }
    }
    let mut seen = HashSet::new();
    for (path, f) in &d.func_scopes {
        if let Some(ii) = inst_of(insts, path) {
            if seen.insert(*f) {
                out.push((ii, Unit::Func(*f)));
            }
        }
    }
    out
}

fn body_mut<'a>(d: &'a mut Design, u: &Unit) -> &'a mut Stmt {
    match u {
        Unit::Proc(i) => &mut d.procs[*i].body,
        Unit::Func(f) => &mut d.funcs[*f as usize].body,
    }
}

fn body<'a>(d: &'a Design, u: &Unit) -> &'a Stmt {
    match u {
        Unit::Proc(i) => &d.procs[*i].body,
        Unit::Func(f) => &d.funcs[*f as usize].body,
    }
}

fn int(n: i64) -> Expr {
    Expr::int32(n)
}

fn hidden_bits(d: &mut Design, name: &str, n: usize, one: bool) -> VarId {
    let id = d.vars.len() as VarId;
    d.vars.push(Var {
        name: name.into(),
        w: 1,
        signed: false,
        two_state: true,
        kind: VKind::Logic,
        udims: vec![(0, n.max(1) as i64 - 1)],
        is_net: false,
        init: V::from_u64(1, one as u64),
        arr_init: None,
        enm: None,
        loc: Loc::default(),
        automatic: false,
        fork_local: false,
        ct: None,
        hh: false,
        cm: false,
        evo: vec![],
    });
    id
}

/// whether a statement inside `Line` is a `begin`-`end` block (its statements
/// carry their own lines) rather than one statement elaborated into several
fn is_block(s: &Stmt) -> bool {
    match s {
        Stmt::Line(_, x) => is_block(x),
        Stmt::Block(_, v) => v.iter().any(|x| matches!(x, Stmt::Line(..))),
        _ => false,
    }
}

struct Ins<'a> {
    inst: u32,
    hit: VarId,
    en: VarId,
    stmts: &'a mut Vec<(u32, Loc)>,
}

impl Ins<'_> {
    fn hit_stmt(&self, i: usize) -> Stmt {
        let el = |v: VarId| Expr::new(EK::Elem(v, vec![int(i as i64)]), 1, false);
        Stmt::Assign(LV::Elem(self.hit, vec![int(i as i64)]), Expr::new(EK::Bin(BOp::Or, Box::new(el(self.hit)), Box::new(el(self.en))), 1, false))
    }

    fn stmt(&mut self, s: &mut Stmt) {
        match s {
            Stmt::Line(l, x) => {
                let l = *l;
                if is_block(x) {
                    self.stmt(x);
                    return;
                }
                let mut inner = &mut **x;
                while let Stmt::Line(_, y) = inner {
                    inner = &mut **y;
                }
                match inner {
                    // `#d s;` / `@e s;` / `wait (c) s;`: one statement
                    Stmt::Timed(_, b) | Stmt::Wait(_, b) if matches!(**b, Stmt::Line(..)) && !is_block(b) => {
                        let mut y = &mut **b;
                        while let Stmt::Line(_, z) = y {
                            y = &mut **z;
                        }
                        self.stmt(y);
                    }
                    _ => self.stmt(inner),
                }
                let i = self.stmts.len();
                self.stmts.push((self.inst, l));
                let old = std::mem::replace(&mut **x, Stmt::Null);
                **x = Stmt::Block(None, vec![self.hit_stmt(i), old]);
            }
            Stmt::Block(_, v) | Stmt::Fork(_, v) => v.iter_mut().for_each(|x| self.stmt(x)),
            Stmt::If(_, a, b) => {
                self.stmt(a);
                self.stmt(b);
            }
            Stmt::Case(_, _, items, dflt) => {
                items.iter_mut().for_each(|(_, x)| self.stmt(x));
                self.stmt(dflt);
            }
            Stmt::For(_, _, _, b) | Stmt::While(_, b) | Stmt::DoWhile(b, _) | Stmt::Repeat(_, b) | Stmt::Forever(b) | Stmt::Timed(_, b) | Stmt::Wait(_, b) => self.stmt(b),
            _ => {}
        }
    }
}

/// the variable a case expression tests (through width extensions)
fn case_var(e: &Expr) -> Option<VarId> {
    match &e.k {
        EK::Var(v) => Some(*v),
        EK::Ext(x) if x.w <= e.w => case_var(x),
        _ => None,
    }
}

/// the value of a constant case label (through width conversions)
fn label(e: &Expr) -> Option<u64> {
    match &e.k {
        EK::Const(c) if !c.has_xz() && (e.w <= 64 || c.words(e.w).0[1..].iter().all(|x| *x == 0)) => Some(c.lo()),
        EK::Ext(x) => label(x).filter(|v| !x.s || x.w >= 64 || v >> (x.w - 1) == 0),
        _ => None,
    }
}

fn assigned(s: &Stmt, out: &mut Vec<(VarId, Option<VarId>)>) {
    match s {
        Stmt::Assign(LV::Var(v), e) | Stmt::Nba(LV::Var(v), e, _) => out.push((*v, case_var(e))),
        Stmt::Line(_, x) | Stmt::For(_, _, _, x) | Stmt::While(_, x) | Stmt::DoWhile(x, _) | Stmt::Repeat(_, x) | Stmt::Forever(x) | Stmt::Timed(_, x) | Stmt::Wait(_, x) => assigned(x, out),
        Stmt::Block(_, v) | Stmt::Fork(_, v) => v.iter().for_each(|x| assigned(x, out)),
        Stmt::If(_, a, b) => {
            assigned(a, out);
            assigned(b, out);
        }
        Stmt::Case(_, _, items, dflt) => {
            items.iter().for_each(|(_, x)| assigned(x, out));
            assigned(dflt, out);
        }
        _ => {}
    }
}

/// case statements on a variable with constant labels: variable -> (labels,
/// variables assigned in the items)
fn cases(s: &Stmt, d: &Design, out: &mut HashMap<VarId, (Vec<u64>, HashSet<VarId>)>) {
    match s {
        Stmt::Case(CaseKind::Case, e, items, dflt) => {
            if let Some(v) = case_var(e) {
                let var = &d.vars[v as usize];
                let mut labels = Vec::new();
                let mut ok = var.w <= 64 && !var.is_array() && var.kind == VKind::Logic && !items.is_empty();
                for (ls, _) in items.iter() {
                    for it in ls {
                        match it {
                            InsideItem::Val(e) if label(e).is_some() => {
                                let x = label(e).unwrap();
                                if var.w < 64 && x >> var.w != 0 {
                                    ok = false;
                                }
                                labels.push(x);
                            }
                            _ => ok = false,
                        }
                    }
                }
                if ok {
                    let mut a = Vec::new();
                    items.iter().for_each(|(_, x)| assigned(x, &mut a));
                    assigned(dflt, &mut a);
                    let ent = out.entry(v).or_default();
                    for x in labels {
                        if !ent.0.contains(&x) {
                            ent.0.push(x);
                        }
                    }
                    ent.1.extend(a.into_iter().map(|x| x.0));
                }
            }
            items.iter().for_each(|(_, x)| cases(x, d, out));
            cases(dflt, d, out);
        }
        Stmt::Case(_, _, items, dflt) => {
            items.iter().for_each(|(_, x)| cases(x, d, out));
            cases(dflt, d, out);
        }
        Stmt::Line(_, x) | Stmt::For(_, _, _, x) | Stmt::While(_, x) | Stmt::DoWhile(x, _) | Stmt::Repeat(_, x) | Stmt::Forever(x) | Stmt::Timed(_, x) | Stmt::Wait(_, x) => cases(x, d, out),
        Stmt::Block(_, v) | Stmt::Fork(_, v) => v.iter().for_each(|x| cases(x, d, out)),
        Stmt::If(_, a, b) => {
            cases(a, d, out);
            cases(b, d, out);
        }
        _ => {}
    }
}

/// a variable eligible for toggle coverage
fn togglable(d: &Design, v: VarId) -> bool {
    let var = &d.vars[v as usize];
    let leaf = var.name.rsplit('.').next().unwrap_or("");
    let decl = d.var_decls.get(v as usize).map(|x| x.kind).unwrap_or_default();
    var.kind == VKind::Logic && !var.is_array() && var.ct.is_none() && !leaf.contains('$') && !matches!(decl, DeclKind::Real | DeclKind::Str | DeclKind::Class | DeclKind::Other)
}

/// instruments the design for statement, toggle and FSM state coverage
pub fn instrument(d: &mut Design) {
    if d.code_cov.on {
        return;
    }
    let insts: Vec<(String, String)> = d.insts.iter().map(|i| (i.path.clone(), i.def.clone())).collect();
    let us = units(d, &insts);
    // FSM state variables (found before the bodies change)
    let mut fsms = Vec::new();
    {
        let mut found: HashMap<VarId, (u32, Vec<u64>, HashSet<VarId>)> = HashMap::new();
        let mut moves: HashSet<(VarId, VarId)> = HashSet::new();
        for (ii, u) in &us {
            let b = body(d, u);
            let mut cs = HashMap::new();
            cases(b, d, &mut cs);
            for (v, (ls, a)) in cs {
                let e = found.entry(v).or_insert_with(|| (*ii, Vec::new(), HashSet::new()));
                for x in ls {
                    if !e.1.contains(&x) {
                        e.1.push(x);
                    }
                }
                e.2.extend(a);
            }
            let mut a = Vec::new();
            assigned(b, &mut a);
            moves.extend(a.into_iter().filter_map(|(t, s)| s.map(|s| (t, s))));
        }
        let mut vs: Vec<VarId> = found.keys().copied().collect();
        vs.sort();
        for v in vs {
            let (ii, labels, inside) = &found[&v];
            let is_fsm = inside.contains(&v) || inside.iter().any(|n| moves.contains(&(v, *n)));
            if !is_fsm || labels.len() < 2 {
                continue;
            }
            let var = &d.vars[v as usize];
            let states: Vec<(String, u64)> = match &var.enm {
                Some(en) => en.items.iter().filter(|(_, x)| !x.has_xz()).map(|(n, x)| (n.clone(), x.lo())).collect(),
                None => labels.iter().map(|x| (format!("{}'h{:x}", var.w, x), *x)).collect(),
            };
            fsms.push(Fsm { inst: *ii, name: var.name.clone(), var: v, states });
        }
    }
    // statements
    let hit = d.vars.len() as VarId;
    let en = hit + 1;
    let mut stmts = Vec::new();
    for (ii, u) in &us {
        let mut ins = Ins { inst: *ii, hit, en, stmts: &mut stmts };
        ins.stmt(body_mut(d, u));
    }
    hidden_bits(d, "$cov$hit", stmts.len(), false);
    hidden_bits(d, "$cov$en", stmts.len(), true);
    // toggle signals: the variables of the instance scopes, and the port
    // names bound to connected variables
    let mut togs = Vec::new();
    let mut tog_vars: Vec<Vec<u32>> = Vec::new();
    let mut slot_of: HashMap<VarId, usize> = HashMap::new();
    let mut seen: HashSet<(u32, String)> = HashSet::new();
    let mut listed: Vec<(String, VarId)> = Vec::new();
    for (path, vs) in &d.scopes {
        for &v in vs {
            let n = d.vars[v as usize].name.clone();
            if n.starts_with(path.as_str()) {
                listed.push((n, v));
            }
        }
    }
    listed.extend(d.aliases.iter().cloned());
    for (name, v) in listed {
        if !togglable(d, v) {
            continue;
        }
        let path = name.rsplit_once('.').map_or("", |p| p.0);
        let Some(ii) = inst_of(&insts, path) else { continue };
        if !seen.insert((ii, name.clone())) {
            continue;
        }
        let slot = *slot_of.entry(v).or_insert_with(|| {
            tog_vars.push(Vec::new());
            tog_vars.len() - 1
        });
        tog_vars[slot].push(togs.len() as u32);
        togs.push(Tog { inst: ii, name, w: d.vars[v as usize].w });
    }
    let mon = |d: &mut Design, f: &str, k: usize, v: VarId| {
        let var = &d.vars[v as usize];
        let ve = Expr::new(EK::Var(v), var.w, var.signed);
        let call = Expr::new(EK::Sys(f.into(), vec![int(k as i64), ve]), 1, false);
        let name = format!("{}.{}", var.name, if f.ends_with("fsm") { "$fsm" } else { "$toggle" });
        let loc = var.loc;
        d.procs.push(Proc { kind: PK::Always, body: Stmt::If(call, Box::new(Stmt::Null), Box::new(Stmt::Null)), name, loc, sens: Some(vec![Sens { var: v, edge: Edge::Any, elem: None }]), run_at_start: true });
    };
    let mut by_slot: Vec<(usize, VarId)> = slot_of.iter().map(|(v, s)| (*s, *v)).collect();
    by_slot.sort();
    for (s, v) in by_slot {
        mon(d, "$__cg_cc_tog", s, v);
    }
    for (k, f) in fsms.iter().enumerate() {
        mon(d, "$__cg_cc_fsm", k, f.var);
    }
    let wanted = d.code_cov.wanted;
    d.code_cov = CodeCov { wanted, on: true, insts, stmts, hit, en, togs, tog_vars, fsms };
}

// ----------------------------------------------------------------- runtime

fn ev(k: &mut Kernel, e: &Expr) -> Result<V, String> {
    Ev::new(k).eval(e)
}

fn ev_i64(k: &mut Kernel, e: &Expr) -> Result<i64, String> {
    let v = ev(k, e)?;
    crate::eval::to_i64(&v, e.w, e.s).ok_or_else(|| "x/z value in a coverage argument".to_string())
}

/// `$__cg_cc_tog(slot, v)` / `$__cg_cc_fsm(k, v)`: a monitored variable changed
pub fn sysfunc(k: &mut Kernel, name: &str, args: &[Expr]) -> Result<V, String> {
    let i = ev_i64(k, &args[0])? as usize;
    let v = ev(k, &args[1])?;
    let w = args[1].w;
    let d = k.d.clone();
    let st = state(k);
    if name == "$__cg_cc_tog" {
        let (a, b) = v.words(w);
        if let Some((pa, pb)) = &st.prev[i] {
            for &t in &d.code_cov.tog_vars[i] {
                let r = &mut st.togs[t as usize];
                if !r.on {
                    continue;
                }
                for j in 0..a.len() {
                    let known = !(b[j] | pb[j]);
                    r.rise[j] |= known & !pa[j] & a[j];
                    r.fall[j] |= known & pa[j] & !a[j];
                }
            }
        }
        st.prev[i] = Some((a, b));
    } else if !v.has_xz() {
        let x = v.lo();
        let (on, seen) = &mut st.fsms[i];
        if *on {
            if let Some(p) = d.code_cov.fsms[i].states.iter().position(|s| s.1 == x) {
                seen[p] = true;
            }
        }
    }
    Ok(V::zero(1))
}

/// the instances selected by the scope arguments `scope_def, kind, name,
/// caller` (see elab_cover.rs); None: bad arguments
fn select(k: &mut Kernel, args: &[Expr]) -> Result<Option<Vec<bool>>, String> {
    let insts = k.d.code_cov.insts.clone();
    let n = insts.len();
    if args.len() < 4 {
        return Ok(Some(vec![true; n]));
    }
    let def = ev_i64(k, &args[0])?;
    let kind = ev_i64(k, &args[1])?;
    let name = val::to_str(args[2].w, &ev(k, &args[2])?);
    let caller = val::to_str(args[3].w, &ev(k, &args[3])?);
    let hier = match def {
        10 => false,
        11 => true,
        _ => return Ok(None),
    };
    let mut sel = vec![false; n];
    let pick = |sel: &mut Vec<bool>, root: usize| {
        let p = &insts[root].0;
        for (j, (q, _)) in insts.iter().enumerate() {
            if j == root || (hier && q.starts_with(p.as_str()) && q.as_bytes().get(p.len()) == Some(&b'.')) {
                sel[j] = true;
            }
        }
    };
    let find_inst = |name: &str| -> Option<usize> {
        if let Some(abs) = name.strip_prefix("$root.") {
            return insts.iter().position(|i| i.0 == abs);
        }
        // relative to the calling scope, then its parents, then absolute
        let mut c = caller.as_str();
        loop {
            let full = if c.is_empty() { name.to_string() } else { format!("{}.{}", c, name) };
            if let Some(p) = insts.iter().position(|i| i.0 == full) {
                return Some(p);
            }
            if c.is_empty() {
                return None;
            }
            c = c.rsplit_once('.').map_or("", |x| x.0);
        }
    };
    match kind {
        0 => return Ok(Some(vec![true; n])),
        1 => match find_inst(&name) {
            Some(r) => pick(&mut sel, r),
            None => return Ok(None),
        },
        _ => {
            for m in name.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()) {
                if m == "$root" {
                    sel.iter_mut().for_each(|x| *x = true);
                    continue;
                }
                let defs: Vec<usize> = (0..n).filter(|&j| insts[j].1 == m).collect();
                if !defs.is_empty() {
                    defs.into_iter().for_each(|r| pick(&mut sel, r));
                } else if let Some(r) = find_inst(m) {
                    pick(&mut sel, r);
                } else {
                    return Ok(None);
                }
            }
        }
    }
    Ok(Some(sel))
}

/// coverable items and covered items of type `ty` in the selected instances
fn counts(k: &mut Kernel, ty: i64, sel: &[bool]) -> Result<(u64, u64), String> {
    let d = k.d.clone();
    let c = &d.code_cov;
    let mut tot = 0;
    let mut cov = 0;
    match ty {
        STATEMENT => {
            for (i, (ii, _)) in c.stmts.iter().enumerate() {
                if sel[*ii as usize] {
                    tot += 1;
                    if ev(k, &Expr::new(EK::Elem(c.hit, vec![int(i as i64)]), 1, false))?.lo() != 0 {
                        cov += 1;
                    }
                }
            }
        }
        TOGGLE => {
            let st = state(k);
            for (t, r) in c.togs.iter().zip(&st.togs) {
                if sel[t.inst as usize] {
                    tot += 2 * t.w as u64;
                    cov += r.rise.iter().chain(&r.fall).map(|x| x.count_ones() as u64).sum::<u64>();
                }
            }
        }
        _ => {
            let st = state(k);
            for (f, (_, seen)) in c.fsms.iter().zip(&st.fsms) {
                if sel[f.inst as usize] {
                    tot += f.states.len() as u64;
                    cov += seen.iter().filter(|x| **x).count() as u64;
                }
            }
        }
    }
    Ok((tot, cov))
}

/// whether `ty` is a code coverage type
pub fn is_code_type(ty: i64) -> bool {
    matches!(ty, FSM_STATE | STATEMENT | TOGGLE)
}

fn result(n: u64) -> i64 {
    if n > i32::MAX as u64 {
        OVERFLOW
    } else {
        n as i64
    }
}

/// `$coverage_get_max` (max) / `$coverage_get` of a code coverage type;
/// args: the scope arguments
pub fn get(k: &mut Kernel, ty: i64, max: bool, args: &[Expr]) -> Result<i64, String> {
    if !k.d.code_cov.on {
        return Ok(NOCOV);
    }
    let Some(sel) = select(k, args)? else { return Ok(ERROR) };
    let (tot, cov) = counts(k, ty, &sel)?;
    Ok(if tot == 0 {
        NOCOV
    } else if max {
        result(tot)
    } else {
        result(cov)
    })
}

/// `$coverage_control(ctl, ty, ...)` of a code coverage type
pub fn control(k: &mut Kernel, ctl: i64, ty: i64, args: &[Expr]) -> Result<i64, String> {
    if !k.d.code_cov.on {
        return Ok(NOCOV);
    }
    let Some(sel) = select(k, args)? else { return Ok(ERROR) };
    let d = k.d.clone();
    let c = &d.code_cov;
    let mut has = vec![false; sel.len()];
    match ty {
        STATEMENT => c.stmts.iter().for_each(|s| has[s.0 as usize] = true),
        TOGGLE => c.togs.iter().for_each(|t| has[t.inst as usize] = true),
        _ => c.fsms.iter().for_each(|f| has[f.inst as usize] = true),
    }
    // every instance is instrumented: OK (never SV_COV_PARTIAL) once the
    // selection has something to cover
    if !sel.iter().zip(&has).any(|(s, h)| *s && *h) {
        return Ok(NOCOV);
    }
    match (ctl, ty) {
        (0 | 1, STATEMENT) => {
            for (i, (ii, _)) in c.stmts.iter().enumerate() {
                if sel[*ii as usize] {
                    Ev::new(k).assign_val(&LV::Elem(c.en, vec![int(i as i64)]), V::from_u64(1, (ctl == 0) as u64), 1)?;
                }
            }
        }
        (2, STATEMENT) => {
            for (i, (ii, _)) in c.stmts.iter().enumerate() {
                if sel[*ii as usize] {
                    Ev::new(k).assign_val(&LV::Elem(c.hit, vec![int(i as i64)]), V::zero(1), 1)?;
                }
            }
        }
        (0..=2, TOGGLE) => {
            let st = state(k);
            for (t, r) in c.togs.iter().zip(st.togs.iter_mut()) {
                if sel[t.inst as usize] {
                    match ctl {
                        0 => r.on = true,
                        1 => r.on = false,
                        _ => {
                            r.rise.iter_mut().chain(r.fall.iter_mut()).for_each(|x| *x = 0);
                        }
                    }
                }
            }
        }
        (0..=2, _) => {
            let st = state(k);
            for (f, (on, seen)) in c.fsms.iter().zip(st.fsms.iter_mut()) {
                if sel[f.inst as usize] {
                    match ctl {
                        0 => *on = true,
                        1 => *on = false,
                        _ => seen.iter_mut().for_each(|x| *x = false),
                    }
                }
            }
        }
        _ => {}
    }
    Ok(OK)
}

// ------------------------------------------------------------------ report

fn pct(c: u64, t: u64) -> String {
    format!("{:.2}%", if t == 0 { 100.0 } else { 100.0 * c as f64 / t as f64 })
}

/// the code coverage report (empty without code coverage)
pub fn report(k: &mut Kernel) -> String {
    let d = k.d.clone();
    let c = &d.code_cov;
    let mut out = String::new();
    if !c.on {
        return out;
    }
    let _ = writeln!(out, "=== code coverage report ===");
    let hits: Vec<bool> = (0..c.stmts.len()).map(|i| ev(k, &Expr::new(EK::Elem(c.hit, vec![int(i as i64)]), 1, false)).map_or(false, |v| v.lo() != 0)).collect();
    let st = state(k);
    let file = |l: &Loc| d.files.get(l.file as usize).cloned().unwrap_or_default();
    let mut all = [(0u64, 0u64); 3];
    for (ii, (path, def)) in c.insts.iter().enumerate() {
        let ii = ii as u32;
        let ss: Vec<usize> = (0..c.stmts.len()).filter(|&i| c.stmts[i].0 == ii).collect();
        let ts: Vec<usize> = (0..c.togs.len()).filter(|&i| c.togs[i].inst == ii).collect();
        let fs: Vec<usize> = (0..c.fsms.len()).filter(|&i| c.fsms[i].inst == ii).collect();
        if ss.is_empty() && ts.is_empty() && fs.is_empty() {
            continue;
        }
        let _ = writeln!(out, "instance {} ({})", path, def);
        if !ss.is_empty() {
            let cov = ss.iter().filter(|&&i| hits[i]).count() as u64;
            all[0].0 += cov;
            all[0].1 += ss.len() as u64;
            let _ = writeln!(out, "  statements: {} ({}/{})", pct(cov, ss.len() as u64), cov, ss.len());
            let mut lines: Vec<(String, u32)> = ss.iter().filter(|&&i| !hits[i]).map(|&i| (file(&c.stmts[i].1), c.stmts[i].1.line)).collect();
            lines.dedup();
            for (f, l) in lines {
                let _ = writeln!(out, "    not executed: {}:{}", f, l);
            }
        }
        if !ts.is_empty() {
            let mut cov = 0;
            let mut tot = 0;
            let mut short = Vec::new();
            for &t in &ts {
                let (g, r) = (&c.togs[t], &st.togs[t]);
                let up: u64 = r.rise.iter().map(|x| x.count_ones() as u64).sum();
                let down: u64 = r.fall.iter().map(|x| x.count_ones() as u64).sum();
                cov += up + down;
                tot += 2 * g.w as u64;
                if up + down < 2 * g.w as u64 {
                    short.push(format!("    not toggled: {} (0->1 {}/{}, 1->0 {}/{})", g.name, up, g.w, down, g.w));
                }
            }
            all[1].0 += cov;
            all[1].1 += tot;
            let _ = writeln!(out, "  toggle: {} ({}/{})", pct(cov, tot), cov, tot);
            for s in short {
                let _ = writeln!(out, "{}", s);
            }
        }
        for &f in &fs {
            let (g, (_, seen)) = (&c.fsms[f], &st.fsms[f]);
            let cov = seen.iter().filter(|x| **x).count() as u64;
            all[2].0 += cov;
            all[2].1 += g.states.len() as u64;
            let _ = writeln!(out, "  fsm {}: {} ({}/{} states)", g.name, pct(cov, g.states.len() as u64), cov, g.states.len());
            let miss: Vec<&str> = g.states.iter().zip(seen).filter(|(_, s)| !**s).map(|(x, _)| x.0.as_str()).collect();
            if !miss.is_empty() {
                let _ = writeln!(out, "    not visited: {}", miss.join(" "));
            }
        }
    }
    let _ = writeln!(out, "total: statements {} ({}/{}), toggle {} ({}/{}), fsm states {} ({}/{})", pct(all[0].0, all[0].1), all[0].0, all[0].1, pct(all[1].0, all[1].1), all[1].0, all[1].1, pct(all[2].0, all[2].1), all[2].0, all[2].1);
    out
}
