//! VPI: processes and statements (IEEE 1800-2017 37.36-37.39, 37.42) and
//! statement callbacks (cbStmt, 38.36.2).
//!
//! A statement object is a node of the elaborated statement tree (`Stmt`,
//! which lives as long as the design) and its owner (a process or a task /
//! function). A `Stmt::Line` node is the statement it wraps with its source
//! line. Thread code runs copies of timing-free statements (`Op::Exec`): a
//! statement callback watches the statement itself and its copies, and the
//! thread code positions where statements with timing start
//! (`sim::ORIGINS`). While a statement callback is registered, every
//! process runs in the interpreter.

use super::*;

pub(super) const vpiProcess: i32 = 99;
pub(super) const vpiStmt: i32 = 104;
pub(super) const vpiElseStmt: i32 = 73;
pub(super) const vpiAlwaysType: i32 = 624;
pub(super) const vpiBlocking: i32 = 41;
const vpiAlways: i32 = 1;
const vpiAssignment: i32 = 3;
const vpiBegin: i32 = 4;
const vpiCase: i32 = 5;
const vpiDelayControl: i32 = 11;
const vpiDisable: i32 = 12;
const vpiEventControl: i32 = 13;
const vpiEventStmt: i32 = 14;
const vpiFor: i32 = 15;
const vpiForever: i32 = 17;
const vpiFork: i32 = 18;
const vpiIf: i32 = 22;
const vpiIfElse: i32 = 23;
const vpiInitial: i32 = 24;
const vpiNamedBegin: i32 = 33;
const vpiNullStmt: i32 = 38;
const vpiRepeat: i32 = 51;
const vpiTaskCall: i32 = 60;
const vpiWait: i32 = 69;
const vpiWhile: i32 = 70;
const vpiReturn: i32 = 666;
const vpiDoWhile: i32 = 670;
const vpiWaitFork: i32 = 672;
const vpiDisableFork: i32 = 673;
const vpiFinal: i32 = 676;
const vpiBreak: i32 = 684;
const vpiContinue: i32 = 685;
const vpiAlwaysComb: i32 = 2;
const vpiAlwaysFF: i32 = 3;
const vpiAlwaysLatch: i32 = 4;

/// owner of a statement: a process, or (with this bit) a task / function
pub(super) const OWN_FUNC: u32 = 1 << 31;

fn node<'a>(s: u64) -> &'a Stmt {
    // (statement objects point into the design, which outlives them)
    unsafe { &*(s as *const Stmt) }
}

/// the statement a node stands for (below its line wrappers) and its line
fn strip(mut s: &Stmt) -> (&Stmt, Option<Loc>) {
    let mut loc = None;
    while let Stmt::Line(l, x) = s {
        loc = loc.or(Some(*l));
        s = x;
    }
    (s, loc)
}

/// the statements directly inside a statement (in source order)
fn kids(s: &Stmt) -> Vec<&Stmt> {
    match s {
        Stmt::Block(_, l) | Stmt::Fork(_, l) => l.iter().collect(),
        Stmt::Line(_, x) | Stmt::While(_, x) | Stmt::DoWhile(x, _) | Stmt::Repeat(_, x) | Stmt::Forever(x) | Stmt::Timed(_, x) | Stmt::Wait(_, x) => vec![x],
        Stmt::If(_, a, b) => vec![a, b],
        Stmt::Case(_, _, items, def) => items.iter().map(|(_, b)| b).chain(std::iter::once(&**def)).collect(),
        Stmt::For(a, _, b, c) => vec![a, b, c],
        _ => Vec::new(),
    }
}

/// the user processes of a scope (not the processes elaboration adds)
pub(super) fn processes(d: &Design, path: &str) -> Vec<Obj> {
    let mut out = Vec::new();
    for (i, p) in d.procs.iter().enumerate() {
        if let Some(k) = p.name.strip_prefix(path).and_then(|r| r.strip_prefix('.')) {
            if matches!(k, "initial" | "always" | "always_ff" | "always_comb" | "always_latch" | "final") && p.kind != PK::Assign {
                out.push(Obj::Proc(i as u32));
            }
        }
    }
    out
}

pub(super) fn proc_type(d: &Design, p: u32) -> i32 {
    match d.procs[p as usize].kind {
        PK::Initial => vpiInitial,
        PK::Final => vpiFinal,
        _ => vpiAlways,
    }
}

pub(super) fn always_type(d: &Design, p: u32) -> i32 {
    match d.procs[p as usize].kind {
        PK::Comb => vpiAlwaysComb,
        PK::Ff => vpiAlwaysFF,
        PK::Latch => vpiAlwaysLatch,
        PK::Always => vpiAlways,
        _ => vpiUndefined,
    }
}

/// the scope path of a process
pub(super) fn proc_scope(d: &Design, p: u32) -> &str {
    let n = &d.procs[p as usize].name;
    n.rsplit_once('.').map_or("", |x| x.0)
}

/// the top statement of a process, task or function
pub(super) fn top(d: &Design, o: u32) -> Obj {
    let body = if o & OWN_FUNC != 0 { &d.funcs[(o & !OWN_FUNC) as usize].body } else { &d.procs[o as usize].body };
    Obj::Stmt { s: body as *const Stmt as u64, o }
}

pub(super) fn stmt_type(s: u64) -> i32 {
    match strip(node(s)).0 {
        Stmt::Block(Some(_), _) => vpiNamedBegin,
        Stmt::Block(None, _) => vpiBegin,
        Stmt::Assign(..) | Stmt::Nba(..) => vpiAssignment,
        Stmt::If(_, _, b) if matches!(strip(b).0, Stmt::Null) => vpiIf,
        Stmt::If(..) => vpiIfElse,
        Stmt::Case(..) => vpiCase,
        Stmt::For(..) => vpiFor,
        Stmt::While(..) => vpiWhile,
        Stmt::DoWhile(..) => vpiDoWhile,
        Stmt::Repeat(..) => vpiRepeat,
        Stmt::Forever(..) => vpiForever,
        Stmt::Timed(Timing::Delay(_), _) => vpiDelayControl,
        Stmt::Timed(..) => vpiEventControl,
        Stmt::Wait(..) => vpiWait,
        Stmt::WaitFork => vpiWaitFork,
        Stmt::Sys(..) => vpiSysTaskCall,
        Stmt::Task(..) | Stmt::VTask(..) => vpiTaskCall,
        Stmt::Return(_) => vpiReturn,
        Stmt::Break => vpiBreak,
        Stmt::Continue => vpiContinue,
        Stmt::Disable(_) => vpiDisable,
        Stmt::DisableFork => vpiDisableFork,
        Stmt::Null => vpiNullStmt,
        Stmt::Fork(..) => vpiFork,
        Stmt::Trigger(..) => vpiEventStmt,
        Stmt::Line(..) => unreachable!(),
    }
}

/// the source line of a statement (that of its process, task or function
/// when it has none of its own)
pub(super) fn stmt_loc(d: &Design, s: u64, o: u32) -> Loc {
    match strip(node(s)).1 {
        Some(l) => l,
        None if o & OWN_FUNC != 0 => Loc::default(),
        None => d.procs[o as usize].loc,
    }
}

pub(super) fn blocking(s: u64) -> i32 {
    match strip(node(s)).0 {
        Stmt::Assign(..) => 1,
        Stmt::Nba(..) => 0,
        _ => vpiUndefined,
    }
}

/// `vpi_iterate(vpiStmt, s)`: the statements of a block (internal `$__*`
/// system tasks added by elaboration are not user statements)
pub(super) fn block_stmts(s: u64, o: u32) -> Option<Vec<Obj>> {
    match strip(node(s)).0 {
        Stmt::Block(_, l) | Stmt::Fork(_, l) => Some(l.iter().filter(|x| !matches!(strip(x).0, Stmt::Sys(n, ..) if n.starts_with("$__"))).map(|x| Obj::Stmt { s: x as *const Stmt as u64, o }).collect()),
        _ => None,
    }
}

/// `vpi_handle(vpiStmt / vpiElseStmt, s)`: the statement of a loop, an
/// event or delay control, a wait, or the branches of an if
pub(super) fn sub_stmt(s: u64, o: u32, ty: i32) -> Option<Obj> {
    let x: &Stmt = match (strip(node(s)).0, ty) {
        (Stmt::If(_, a, _), vpiStmt) => a,
        (Stmt::If(_, _, b), vpiElseStmt) if !matches!(strip(b).0, Stmt::Null) => b,
        (Stmt::While(_, b) | Stmt::DoWhile(b, _) | Stmt::Repeat(_, b) | Stmt::Forever(b) | Stmt::Timed(_, b) | Stmt::Wait(_, b), vpiStmt) => b,
        (Stmt::For(_, _, _, b), vpiStmt) => b,
        _ => return None,
    };
    Some(Obj::Stmt { s: x as *const Stmt as u64, o })
}

/// the statement directly containing `s` (None: `s` is the top statement)
pub(super) fn parent(d: &Design, s: u64, o: u32) -> Option<Obj> {
    let Obj::Stmt { s: t, .. } = top(d, o) else { return None };
    let mut found = None;
    walk_parents(node(t), t, s, &mut found);
    found.map(|p| Obj::Stmt { s: p, o })
}

/// set `out` to the statement object (outermost node) that holds `s`
fn walk_parents(cur: &Stmt, outer: u64, s: u64, out: &mut Option<u64>) -> bool {
    let (inner, _) = strip(cur);
    for k in kids(inner) {
        if k as *const Stmt as u64 == s {
            *out = Some(outer);
            return true;
        }
        if walk_parents(k, k as *const Stmt as u64, s, out) {
            return true;
        }
    }
    false
}

/// is `s` (a node) inside the tree `root` (or `root` itself)
fn contains(root: &Stmt, s: *const Stmt) -> bool {
    std::ptr::eq(root, s) || kids(root).into_iter().any(|k| contains(k, s))
}

/// the node of `copy` (a copy of `orig`) that corresponds to `s` in `orig`
fn counterpart(orig: &Stmt, copy: &Stmt, s: *const Stmt) -> Option<*const Stmt> {
    if std::ptr::eq(orig, s) {
        return Some(copy as *const Stmt);
    }
    let (a, b) = (kids(orig), kids(copy));
    if a.len() != b.len() {
        return None;
    }
    a.into_iter().zip(b).find_map(|(x, y)| counterpart(x, y, s))
}

/// where statement `s` runs: the nodes the interpreter executes for it
/// (the statement and its copies in thread code) and the thread code
/// positions where it starts as statement with timing
pub(super) fn sites(k: &Kernel, s: u64) -> (Vec<usize>, Vec<usize>) {
    let sp = s as *const Stmt;
    let mut nodes = vec![s as usize];
    let mut pcs = Vec::new();
    // (lowering also records statements it makes up and drops: only nodes
    // of the design are looked at)
    let mut valid = std::collections::HashSet::new();
    fn all(s: &Stmt, out: &mut std::collections::HashSet<usize>) {
        out.insert(s as *const Stmt as usize);
        kids(s).into_iter().for_each(|k| all(k, out));
    }
    let d = &k.d;
    d.procs.iter().map(|p| &p.body).chain(d.funcs.iter().map(|f| &f.body)).chain(d.fn_forks.iter().flatten()).for_each(|b| all(b, &mut valid));
    crate::sim::ORIGINS.with(|o| {
        let o = o.borrow();
        for (i, &(pc, orig)) in o.iter().enumerate() {
            let last = o.get(i + 1).map_or(true, |n| n.0 != pc);
            if !valid.contains(&(orig as usize)) {
                continue;
            }
            match k.exec_root(pc) {
                // the copy run at pc is of the last statement starting there
                Some(copy) if last => {
                    let orig = unsafe { &*orig };
                    if contains(orig, sp) {
                        if let Some(c) = counterpart(orig, unsafe { &*copy }, sp) {
                            nodes.push(c as usize);
                        }
                    }
                }
                _ => {
                    if std::ptr::eq(orig, sp) {
                        pcs.push(pc);
                    }
                }
            }
        }
    });
    nodes.sort_unstable();
    nodes.dedup();
    pcs.sort_unstable();
    pcs.dedup();
    (nodes, pcs)
}

/// the callbacks of a statement node / thread code position about to run
fn fire_all(k: &mut Kernel, hs: Vec<u64>) {
    let _g = KGuard::new(k);
    for h in hs {
        fire(k, h, false);
    }
}

/// `Env::stmt_hook`: the interpreter starts statement node `s`
pub fn exec_stmt(k: &mut Kernel, s: &Stmt) {
    let hs = with(|st| st.stmt_cbs.get(&(s as *const Stmt as usize)).cloned());
    if let Some(hs) = hs {
        fire_all(k, hs);
    }
}

/// thread code at `pc` is about to run
pub fn op_stmt(k: &mut Kernel, pc: usize) {
    let hs = with(|st| st.op_cbs.get(&pc).cloned());
    if let Some(hs) = hs {
        fire_all(k, hs);
    }
}
