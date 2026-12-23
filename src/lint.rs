//! `talos check --lint`: warnings about legal code that is likely wrong.
//!
//! The rules are few and quiet: each one names something that simulates
//! differently from what was meant or from the synthesized hardware, and a
//! rule that cannot decide stays silent. The elaborator reports what only it
//! can see (`warn`, called while `on`); `design` looks at the finished
//! design, `source` at the syntax tree.

use crate::ast::{self, Loc, Module};
use crate::ir::*;
use crate::value::V;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

/// name, what it reports
pub const RULES: &[(&str, &str)] = &[
    ("implicit-net", "a name that is not declared becomes a 1-bit net"),
    ("port-unconnected", "an input port is left out of the connections of an instance"),
    ("width", "an assignment or port connection loses upper bits"),
    ("latch", "combinational logic keeps the old value of a variable on some path"),
    ("sensitivity", "a signal read by combinational logic is missing in its event list"),
    ("blocking-race", "a blocking assignment in clocked logic to a variable that other logic of the same clock edge reads"),
    ("nonblocking-comb", "a nonblocking assignment in combinational logic"),
    ("undriven", "a signal is read but never assigned"),
    ("unused", "a signal is declared but not used"),
];

type Warning = (Loc, &'static str, String);

thread_local! {
    static WARNINGS: RefCell<Option<Vec<Warning>>> = const { RefCell::new(None) };
}

pub fn start() {
    WARNINGS.with(|w| *w.borrow_mut() = Some(Vec::new()));
}

pub fn on() -> bool {
    WARNINGS.with(|w| w.borrow().is_some())
}

pub fn warn(loc: Loc, rule: &'static str, msg: String) {
    WARNINGS.with(|w| {
        if let Some(w) = w.borrow_mut().as_mut() {
            w.push((loc, rule, msg));
        }
    })
}

/// the warnings in source order, each once however many instances its
/// module has, without those of the rules `off` and those a comment
/// `talos lint_off [RULE...]` on their line, or alone on the line above,
/// turns off
pub fn finish(files: &[String], off: &[String]) -> Vec<String> {
    let mut v = WARNINGS.with(|w| w.borrow_mut().take()).unwrap_or_default();
    v.retain(|(_, r, _)| !off.iter().any(|o| o == r));
    v.sort_by(|a, b| (a.0.file, a.0.line, a.1, &a.2).cmp(&(b.0.file, b.0.line, b.1, &b.2)));
    v.dedup_by(|a, b| (a.0.file, a.0.line, a.1, &a.2) == (b.0.file, b.0.line, b.1, &b.2));
    let mut text: HashMap<u16, Vec<String>> = HashMap::new();
    let mut out = Vec::new();
    for (l, rule, msg) in v {
        let name = files.get(l.file as usize).cloned().unwrap_or_default();
        let lines = text.entry(l.file).or_insert_with(|| {
            // (only a regular file can be read a second time)
            let f = std::path::Path::new(&name);
            let bytes = if f.is_file() { std::fs::read(f).unwrap_or_default() } else { Vec::new() };
            String::from_utf8_lossy(&bytes).lines().map(|s| s.to_string()).collect()
        });
        let is_off = |k: usize, alone: bool| {
            let Some(s) = lines.get(k) else { return false };
            let Some(at) = s.find("talos lint_off") else { return false };
            if alone && !(s.trim_start().starts_with("//") || s.trim_start().starts_with("/*")) {
                return false;
            }
            let mut rules = s[at + "talos lint_off".len()..].split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).filter(|x| !x.is_empty()).peekable();
            rules.peek().is_none() || rules.any(|x| x == rule)
        };
        let k = l.line as usize;
        if (k >= 1 && is_off(k - 1, false)) || (k >= 2 && is_off(k - 2, true)) {
            continue;
        }
        out.push(format!("{}:{}: warning: {} [{}]", name, l.line, msg, rule));
    }
    out
}

/// the last component of a hierarchical name
fn short(n: &str) -> &str {
    n.rsplit('.').next().unwrap_or(n)
}

/// the value and width of a constant, before its extension
fn konst(mut e: &Expr) -> Option<(V, u32)> {
    while let EK::Ext(a) = &e.k {
        e = a;
    }
    match &e.k {
        EK::Const(v) => Some((v.clone(), e.w)),
        _ => None,
    }
}

/// The bits a value needs: the width of `e` without the extension to its
/// context. The carry of an addition and the width of an unsized literal
/// or of an `int` do not count: `q <= q + 1` loses nothing the author
/// would want to know. 0: not known.
pub fn need(e: &Expr, d: &Design) -> u32 {
    if e.real || e.st || e.ct.is_some() || e.cls.is_some() {
        return 0;
    }
    match &e.k {
        EK::Const(v) => {
            if v.has_xz() {
                // (an x or z on top extends: 'bz fits everywhere)
                let msb = v.bit(e.w - 1);
                let top = (0..e.w).rev().find(|&i| v.bit(i) != msb).map_or(0, |i| i + 1);
                return top + msb.1 as u32;
            }
            let bit = |i: u32| v.bit(i).0;
            // a negative number: up to its sign bit
            let neg = e.s && e.w > 0 && bit(e.w - 1);
            let top = (0..e.w).rev().find(|&i| bit(i) != neg).map_or(0, |i| i + 1);
            (top + neg as u32).max(1)
        }
        EK::Var(v) | EK::Elem(v, _) => {
            let var = &d.vars[*v as usize];
            if var.w == 32 && var.signed { 0 } else { e.w }
        }
        EK::Slice { .. } | EK::Concat(_) | EK::Repl(..) => e.w,
        EK::Ext(a) => match need(a, d) {
            0 => 0,
            n => n.min(e.w),
        },
        EK::Un(UOp::Neg | UOp::Not, a) => need(a, d),
        EK::Un(..) => 1,
        EK::Bin(op, a, b) => {
            let both = || match (need(a, d), need(b, d)) {
                (0, _) | (_, 0) => 0,
                (x, y) => x.max(y),
            };
            match op {
                BOp::Add | BOp::Sub | BOp::Mul | BOp::Or | BOp::Xor | BOp::Xnor => both(),
                BOp::And => match (need(a, d), need(b, d)) {
                    (0, _) | (_, 0) => 0,
                    (x, y) => x.min(y),
                },
                BOp::Div | BOp::Shl | BOp::Ashl => need(a, d),
                // a shift by a variable may be what brings the wanted bits down
                BOp::Shr | BOp::Ashr => match (need(a, d), konst(b)) {
                    (n, Some((k, _))) if n != 0 && !k.has_xz() => (n as u64).saturating_sub(k.lo()).max(1) as u32,
                    _ => 0,
                },
                BOp::Mod => match (need(a, d), konst(b)) {
                    (n, Some((k, _))) if n != 0 && !e.s && !k.has_xz() && k.lo() != 0 => n.min((64 - (k.lo() - 1).leading_zeros()).max(1)),
                    _ => 0,
                },
                BOp::Pow => 0,
                _ => 1,
            }
        }
        EK::Call(..) if !(e.w == 32 && e.s) => e.w,
        EK::Cond(_, a, b) => match (need(a, d), need(b, d)) {
            (0, _) | (_, 0) => 0,
            (x, y) => x.max(y),
        },
        _ => 0,
    }
}

/// a set of variables; None: every one (the path is not taken)
type Must = Option<HashSet<VarId>>;

fn both(a: Must, b: Must) -> Must {
    match (a, b) {
        (None, x) | (x, None) => x,
        (Some(a), Some(b)) => Some(a.intersection(&b).copied().collect()),
    }
}

fn lv_vars(lv: &LV, out: &mut HashSet<VarId>) {
    match lv {
        LV::Var(v) | LV::Elem(v, _) => {
            out.insert(*v);
        }
        LV::Slice { base, .. } => lv_vars(base, out),
        LV::Concat(l) => l.iter().for_each(|(x, _)| lv_vars(x, out)),
        LV::CElem(..) | LV::Prop(..) => {}
    }
}

/// one of the labels matches every value the selector can have
fn full_case(kind: CaseKind, sel: &Expr, items: &[(Vec<InsideItem>, Stmt)], d: &Design) -> bool {
    let mut e = sel;
    while let EK::Ext(a) = &e.k {
        e = a;
    }
    let vals: Vec<V> = match &e.k {
        EK::Var(v) if d.vars[*v as usize].enm.is_some() => d.vars[*v as usize].enm.as_ref().unwrap().items.iter().map(|(_, v)| v.clone()).collect(),
        _ if e.w <= 12 => (0..1u64 << e.w).map(|x| V::from_u64(e.w, x)).collect(),
        _ => return false,
    };
    // (value, bits that are compared)
    let mut labels = Vec::new();
    for l in items.iter().flat_map(|(l, _)| l) {
        match l {
            InsideItem::Val(x) => match konst(x) {
                Some(v) => labels.push((v, None)),
                // `case (1'b1)`: labels known at run time only
                None => return true,
            },
            InsideItem::Range(a, b) => match (konst(a), konst(b)) {
                (Some(a), Some(b)) => labels.push((a, Some(b.0))),
                _ => return true,
            },
        }
    }
    let wild = !matches!(kind, CaseKind::Case);
    vals.iter().all(|x| {
        labels.iter().any(|((a, w), b)| match b {
            Some(b) => a.lo() <= x.lo() && x.lo() <= b.lo(),
            // (a label and a selector of different widths are zero-extended)
            None => (0..e.w.max(*w)).all(|i| match if i < *w { a.bit(i) } else { (false, false) } {
                (_, true) => wild,
                (p, false) => p == (i < e.w && x.bit(i).0),
            }),
        })
    })
}

/// the report that no item of a `unique` / `priority` case matches: its
/// author says that one always does (see elab_unique.rs)
fn no_match_report(s: &Stmt) -> bool {
    let Stmt::If(c, r, _) = s else { return false };
    matches!(c.k, EK::Bin(BOp::Eq, ..)) && matches!(&**r, Stmt::If(_, a, _) if matches!(&**a, Stmt::Sys(n, ..) if n == "$__deferred"))
}

/// the variables assigned whichever way `s` runs (a write of a part
/// counts); `ok` becomes false when that cannot be told
fn must(s: &Stmt, d: &Design, ok: &mut bool) -> Must {
    let none = || Some(HashSet::new());
    match s {
        Stmt::Assign(lv, _) | Stmt::Nba(lv, _, _) => {
            let mut h = HashSet::new();
            lv_vars(lv, &mut h);
            Some(h)
        }
        Stmt::Block(b, l) => {
            // (`disable` of the block leaves it early)
            if b.is_some() && l.iter().any(|x| format!("{:?}", x).contains("Disable(")) {
                *ok = false;
            }
            let covered = l.iter().any(no_match_report);
            let mut one = |x: &Stmt| match x {
                Stmt::Case(_, _, items, _) if covered => items.iter().fold(None, |m, (_, x)| both(m, must(x, d, ok))),
                x => must(x, d, ok),
            };
            l.iter().fold(none(), |acc, x| match (acc, one(x)) {
                (Some(mut a), Some(b)) => {
                    a.extend(b);
                    Some(a)
                }
                _ => None,
            })
        }
        Stmt::Line(_, x) => must(x, d, ok),
        // the report of a violated `unique` / `priority`
        Stmt::If(_, a, _) if matches!(&**a, Stmt::Sys(n, ..) if n == "$__deferred") => None,
        Stmt::If(_, a, b) => both(must(a, d, ok), must(b, d, ok)),
        Stmt::Case(k, sel, items, def) => {
            let mut m: Must = None;
            for (_, x) in items {
                m = both(m, must(x, d, ok));
            }
            if matches!(&**def, Stmt::Null) && full_case(*k, sel, items, d) {
                m
            } else {
                both(m, must(def, d, ok))
            }
        }
        // loops in combinational logic run at least once
        Stmt::For(a, _, _, b) => {
            let (mut x, y) = (must(a, d, ok).unwrap_or_default(), must(b, d, ok).unwrap_or_default());
            x.extend(y);
            Some(x)
        }
        Stmt::Repeat(_, b) => must(b, d, ok),
        Stmt::Null | Stmt::Sys(..) => none(),
        Stmt::Task(f, _, outs) => {
            let mut h = HashSet::new();
            outs.iter().for_each(|(lv, _)| lv_vars(lv, &mut h));
            if let Some(func) = d.funcs.get(*f as usize) {
                let mut w = Vec::new();
                stmt_writes(&func.body, &mut w, d);
                h.extend(w.iter().map(|x| x.var));
            }
            Some(h)
        }
        _ => {
            *ok = false;
            none()
        }
    }
}

/// call `f` with the assignments of `s` (nonblocking: true) and where they are
fn assigns(s: &Stmt, l: Loc, f: &mut dyn FnMut(&LV, bool, bool, Loc)) {
    match s {
        Stmt::Assign(lv, _) => f(lv, false, false, l),
        Stmt::Nba(lv, _, t) => f(lv, true, t.is_some(), l),
        Stmt::Line(l, x) => assigns(x, *l, f),
        Stmt::Block(_, v) | Stmt::Fork(_, v) => v.iter().for_each(|x| assigns(x, l, f)),
        Stmt::If(_, a, b) => {
            assigns(a, l, f);
            assigns(b, l, f);
        }
        Stmt::Case(_, _, items, def) => {
            items.iter().for_each(|(_, x)| assigns(x, l, f));
            assigns(def, l, f);
        }
        // (the loop variable is not a result)
        Stmt::For(_, _, _, b) | Stmt::While(_, b) | Stmt::DoWhile(b, _) | Stmt::Repeat(_, b) | Stmt::Forever(b) | Stmt::Timed(_, b) | Stmt::Wait(_, b) => assigns(b, l, f),
        _ => {}
    }
}

/// a user system task or function ($display, $error ...): a monitor, not logic
fn calls_sys(s: &Stmt) -> bool {
    let t = format!("{:?}", s);
    t.match_indices("Sys(\"$").any(|(i, _)| !t[i + 6..].starts_with("__"))
}

/// the variable numbers in the debugging text of a part of the design
fn vars_in(t: &str, out: &mut HashSet<VarId>) {
    for (i, _) in t.match_indices("Var(").chain(t.match_indices("Elem(")).chain(t.match_indices("Arr(")) {
        let r = &t[i..];
        let r = &r[r.find('(').unwrap() + 1..];
        let n: String = r.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(v) = n.parse() {
            out.insert(v);
        }
    }
}

/// the text of the arguments that start at `t`, up to the closing parenthesis
fn arguments(t: &str) -> &str {
    let (mut depth, mut quoted, mut esc) = (0, false, false);
    for (i, c) in t.char_indices() {
        match c {
            _ if esc => esc = false,
            '\\' if quoted => esc = true,
            '"' => quoted = !quoted,
            '(' | '[' | '{' if !quoted => depth += 1,
            ')' | ']' | '}' if !quoted => {
                depth -= 1;
                if depth < 0 {
                    return &t[..i];
                }
            }
            _ => {}
        }
    }
    t
}

/// the variables that a call in the debugging text `t` may write through its
/// arguments: those of system tasks ($readmemh, $sscanf ...), methods, $cast
/// and randomize(), and those passed by reference (`stmt_writes` knows the
/// output arguments of the others)
fn by_argument(t: &str, d: &Design, out: &mut HashSet<VarId>) {
    const READ_ONLY: &[&str] = &["__2state", "display", "write\"", "strobe", "monitor", "fdisplay", "fwrite", "fstrobe", "fmonitor", "time", "signed", "unsigned", "clog2", "error", "warning", "info", "fatal"];
    for (i, _) in t.match_indices("Sys(\"$") {
        if !READ_ONLY.iter().any(|p| t[i + 6..].starts_with(p)) {
            vars_in(arguments(&t[i + 4..]), out);
        }
    }
    for key in ["AssignE(", "DynCast(", "CCall(", "Randomize("] {
        for (i, _) in t.match_indices(key) {
            vars_in(arguments(&t[i + key.len()..]), out);
        }
    }
    // Call, VCall, New; Task, VTask
    for (i, k) in t.match_indices("Call(").chain(t.match_indices("Task(")) {
        let a = arguments(&t[i + k.len()..]);
        let f: Option<usize> = a.split(',').next().and_then(|n| n.trim().parse().ok());
        if f.and_then(|f| d.funcs.get(f)).is_none_or(|f| !f.refs.is_empty()) {
            vars_in(a, out);
        }
    }
}

/// the rules on the elaborated design
pub fn design(d: &Design, mods: &[Module]) {
    // the declared variables of modules (not block locals nor helpers)
    let mut own: HashSet<VarId> = HashSet::new();
    for (_, vs) in &d.scopes {
        own.extend(vs.iter().copied().filter(|v| !d.vars[*v as usize].name.contains('$')));
    }
    let reads: Vec<HashSet<VarId>> = d
        .procs
        .iter()
        .map(|p| {
            let mut r = Vec::new();
            stmt_reads(&p.body, &mut r, d);
            r.iter().map(|x| x.var).collect()
        })
        .collect();
    let edges = |p: &Proc| -> Vec<(VarId, Edge)> { p.sens.iter().flatten().filter(|s| s.edge != Edge::Any).map(|s| (s.var, s.edge)).collect() };
    // clocked processes by clock edge
    let mut by_edge: HashMap<(VarId, bool), Vec<usize>> = HashMap::new();
    for (k, p) in d.procs.iter().enumerate() {
        for (v, e) in edges(p) {
            by_edge.entry((v, e == Edge::Pos)).or_default().push(k);
        }
    }
    for (k, p) in d.procs.iter().enumerate() {
        let logic = matches!(p.kind, PK::Comb | PK::Always | PK::Ff | PK::Latch);
        let Some(sens) = p.sens.as_ref().filter(|_| logic) else { continue };
        let name = |v: VarId| short(&d.vars[v as usize].name).to_string();
        let ed = edges(p);
        if !ed.is_empty() {
            assigns(&p.body, p.loc, &mut |lv, nb, _, l| {
                let mut vs = HashSet::new();
                lv_vars(lv, &mut vs);
                for v in vs.into_iter().filter(|v| !nb && own.contains(v)) {
                    let raced = ed.iter().flat_map(|(c, e)| &by_edge[&(*c, *e == Edge::Pos)]).any(|&q| q != k && reads[q].contains(&v));
                    if raced {
                        warn(l, "blocking-race", format!("blocking assignment to {}, which another process of the same clock edge reads: the order is undefined (use <=)", name(v)));
                    }
                }
            });
            continue;
        }
        if calls_sys(&p.body) {
            continue;
        }
        let mut writes = Vec::new();
        stmt_writes(&p.body, &mut writes, d);
        let writes: HashSet<VarId> = writes.iter().map(|x| x.var).filter(|v| own.contains(v)).collect();
        if writes.is_empty() {
            continue;
        }
        assigns(&p.body, p.loc, &mut |lv, nb, delayed, l| {
            if nb && !delayed && p.kind != PK::Latch {
                let mut vs = HashSet::new();
                lv_vars(lv, &mut vs);
                for v in vs.into_iter().filter(|v| own.contains(v)) {
                    warn(l, "nonblocking-comb", format!("nonblocking assignment to {} in combinational logic (use =)", name(v)));
                }
            }
        });
        if p.kind == PK::Always {
            for v in &reads[k] {
                let var = &d.vars[*v as usize];
                if own.contains(v) && !writes.contains(v) && !var.is_array() && !sens.iter().any(|s| s.var == *v) {
                    warn(p.loc, "sensitivity", format!("{} is read but not in the event list (use always_comb or @*)", name(*v)));
                }
            }
        }
        if p.kind != PK::Latch {
            let mut ok = true;
            if let Some(m) = must(&p.body, d, &mut ok) {
                for v in writes.iter().filter(|v| ok && !m.contains(v) && !d.vars[**v as usize].is_array()) {
                    // (assigned in a loop header only: a loop variable)
                    let mut l = None;
                    assigns(&p.body, p.loc, &mut |lv, _, _, at| {
                        let mut vs = HashSet::new();
                        lv_vars(lv, &mut vs);
                        if vs.contains(v) {
                            l.get_or_insert(at);
                        }
                    });
                    if let Some(l) = l {
                        warn(l, "latch", format!("{} is not assigned on every path of combinational logic: it keeps its old value (a latch)", name(*v)));
                    }
                }
            }
        }
    }
    undriven(d, mods, &own, &reads);
}

/// signals read but never assigned (in any instance of their module)
fn undriven(d: &Design, mods: &[Module], own: &HashSet<VarId>, reads: &[HashSet<VarId>]) {
    let mut w = Vec::new();
    let mut written: HashSet<VarId> = HashSet::new();
    for s in d.procs.iter().map(|p| &p.body).chain(d.funcs.iter().map(|f| &f.body)).chain(d.fn_forks.iter().flatten()).chain(d.deferred_actions.iter().map(|x| &x.1)) {
        stmt_writes(s, &mut w, d);
        by_argument(&format!("{:?}", s), d, &mut written);
    }
    written.extend(w.iter().map(|x| x.var));
    vars_in(&format!("{:?} {:?} {:?} {:?}", d.forces, d.switches, d.specify, d.sva), &mut written);
    // specify paths, notifiers and switches name their variables by number:
    // any number there may be one
    let t = format!("{:?} {:?}", d.specify, d.switches);
    written.extend(t.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse::<VarId>().ok()));
    written.extend(d.str_of.keys().chain(d.drv_src.keys()).chain(&d.four_state));
    // ports: `port-unconnected` reports those
    let mut ports: HashSet<(u16, u32, &str)> = HashSet::new();
    for m in mods {
        let body = m.items.iter().filter_map(|i| if let ast::Item::Port(p) = i { Some(p) } else { None });
        ports.extend(m.ports.iter().chain(body).filter(|p| p.dir != Some("output")).map(|p| (p.loc.file, p.loc.line, p.name.as_str())));
        // (`input a; wire a;`)
        for p in m.ports.iter().chain(m.items.iter().filter_map(|i| if let ast::Item::Port(p) = i { Some(p) } else { None })) {
            if p.dir != Some("output") {
                ports.extend(m.items.iter().filter_map(|i| if let ast::Item::Decl(x) = i { Some(x) } else { None }).filter(|x| x.name == p.name).map(|x| (x.loc.file, x.loc.line, x.name.as_str())));
            }
        }
    }
    let read: HashSet<VarId> = reads.iter().flatten().copied().collect();
    let mut state: HashMap<(u16, u32, &str), (bool, bool)> = HashMap::new();
    for v in own {
        let var = &d.vars[*v as usize];
        let key = (var.loc.file, var.loc.line, short(&var.name));
        // with an initial value (or a two-state type, whose default cannot
        // be told from one) it is a constant
        let init = var.two_state || var.kind != VKind::Logic || var.ct.is_some() || var.arr_init.is_some() || (0..var.w).any(|i| !var.init.bit(i).1);
        let e = state.entry(key).or_insert((false, false));
        e.0 |= read.contains(v);
        e.1 |= init || written.contains(v) || ports.contains(&key);
    }
    for ((file, line, n), (read, set)) in state {
        if read && !set {
            warn(Loc { file, line, ..Default::default() }, "undriven", format!("{} is read but never assigned", n));
        }
    }
}

/// signals of a module that nothing refers to
pub fn source(mods: &[Module]) {
    let texts: Vec<String> = mods.iter().map(|m| format!("{:?}", m)).collect();
    // names referred to as a member of something: a hierarchical name may
    // lead into any module
    let mut members: HashSet<&str> = HashSet::new();
    for t in &texts {
        for (i, _) in t.match_indices("}, \"") {
            members.extend(t[i + 4..].split('"').next());
        }
    }
    fn decls<'a>(items: &'a [ast::Item], out: &mut Vec<&'a ast::Decl>) {
        for it in items {
            match it {
                ast::Item::Decl(d) => out.push(d),
                ast::Item::GenFor(g) => decls(&g.items, out),
                ast::Item::GenIf(_, a, b) => {
                    decls(&a.items, out);
                    if let Some(b) = b {
                        decls(&b.items, out);
                    }
                }
                ast::Item::GenCase(_, l) => l.iter().for_each(|(_, b)| decls(&b.items, out)),
                ast::Item::GenBlock(b) => decls(&b.items, out),
                _ => {}
            }
        }
    }
    for (m, t) in mods.iter().zip(&texts) {
        if !matches!(m.kind, ast::UnitKind::Module | ast::UnitKind::Program) || t.contains("Wild") {
            continue;
        }
        let mut count: HashMap<&str, u32> = HashMap::new();
        for w in t.split('"') {
            *count.entry(w).or_default() += 1;
        }
        let mut l = Vec::new();
        decls(&m.items, &mut l);
        for d in l {
            if count.get(d.name.as_str()) == Some(&1) && !members.contains(d.name.as_str()) && d.init.is_none() {
                warn(d.loc, "unused", format!("{} is declared but not used", d.name));
            }
        }
    }
}
