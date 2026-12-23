//! Loops that can never end.
//!
//! A loop without timing controls runs within one step of its process: if its
//! condition holds and nothing in the loop can change it or leave the loop,
//! the simulation hangs (`while (!done);` waiting for another process,
//! `forever` without a delay). `mark` appends to the body of each such loop a
//! `$__endless` call, a run-time error, reached when the loop is entered and
//! its first iteration is over. Only loops proven endless are marked; any
//! construct not known to be harmless (a call, a timing control, `break`,
//! `disable`, ...) leaves the loop alone. A `continue` too: it could skip the
//! check.

use crate::ast::Loc;
use crate::ir::*;
use std::collections::HashSet;

pub const TASK: &str = "$__endless";

/// mark the endless loops of the processes and subroutines of `d`
pub fn mark(d: &mut Design) {
    let refs: HashSet<VarId> = d.funcs.iter().flat_map(|f| f.refs.iter().copied()).collect();
    let mut procs = std::mem::take(&mut d.procs);
    let mut funcs = std::mem::take(&mut d.funcs);
    // (nothing below looks at a subroutine: loops with calls are not marked)
    let m = Mark { d, refs };
    for p in &mut procs {
        m.stmt(&mut p.body, p.loc);
    }
    for f in &mut funcs {
        m.stmt(&mut f.body, Loc::default());
    }
    d.procs = procs;
    d.funcs = funcs;
}

struct Mark<'a> {
    d: &'a Design,
    /// reference formals: aliases of other variables
    refs: HashSet<VarId>,
}

impl Mark<'_> {
    /// `at`: the innermost source location around `s`
    fn stmt(&self, s: &mut Stmt, at: Loc) {
        let endless = match s {
            Stmt::Forever(b) => self.endless(None, &[b]),
            Stmt::While(c, b) => self.endless(Some(c), &[b]),
            Stmt::For(_, c, step, b) => self.endless(c.as_ref(), &[b, step]),
            // (the first test of the condition comes after the body)
            Stmt::DoWhile(b, c) => matches!(&c.k, EK::Const(v) if v.to_u64().map_or(false, |x| x != 0)) && self.endless(None, &[b]),
            _ => false,
        };
        match s {
            Stmt::Line(l, b) => self.stmt(b, *l),
            Stmt::Block(_, l) | Stmt::Fork(_, l) => l.iter_mut().for_each(|x| self.stmt(x, at)),
            Stmt::If(_, a, b) => {
                self.stmt(a, at);
                self.stmt(b, at)
            }
            Stmt::Case(_, _, items, def) => {
                items.iter_mut().for_each(|(_, b)| self.stmt(b, at));
                self.stmt(def, at)
            }
            Stmt::Forever(b) | Stmt::While(_, b) | Stmt::DoWhile(b, _) | Stmt::For(_, _, _, b) | Stmt::Repeat(_, b) | Stmt::Timed(_, b) | Stmt::Wait(_, b) => {
                self.stmt(b, at);
                if endless {
                    let body = std::mem::replace(&mut **b, Stmt::Null);
                    let call = Stmt::Sys(TASK.into(), Vec::new(), "".into(), at);
                    **b = Stmt::Block(None, vec![body, Stmt::Line(at, Box::new(call))]);
                }
            }
            _ => {}
        }
    }

    /// a loop with this condition (None: always true) never ends once its
    /// first iteration has started
    fn endless(&self, c: Option<&Expr>, body: &[&Stmt]) -> bool {
        let mut reads = Vec::new();
        if let Some(c) = c {
            if !self.plain(c) {
                return false;
            }
            expr_reads(c, &mut reads, self.d);
        }
        if !body.iter().all(|b| self.stays(b, false)) {
            return false;
        }
        let mut writes = Vec::new();
        for b in body {
            stmt_writes(b, &mut writes, self.d);
        }
        // a reference formal may be an alias of a variable of the condition
        if !reads.is_empty() && reads.iter().chain(writes.iter()).any(|x| self.refs.contains(&x.var)) {
            return false;
        }
        !reads.iter().any(|r| writes.iter().any(|w| w.var == r.var))
    }

    /// `s` runs to its end and has no effect but its assignments (`inner`:
    /// inside a loop of its own, which it may break)
    fn stays(&self, s: &Stmt, inner: bool) -> bool {
        match s {
            Stmt::Null => true,
            Stmt::Break | Stmt::Continue => inner,
            Stmt::Line(_, b) => self.stays(b, inner),
            Stmt::Block(_, l) => l.iter().all(|x| self.stays(x, inner)),
            Stmt::Assign(l, e) => self.lv(l) && self.plain(e),
            Stmt::Nba(l, e, None) => self.lv(l) && self.plain(e),
            Stmt::If(c, a, b) => self.plain(c) && self.stays(a, inner) && self.stays(b, inner),
            Stmt::Case(_, x, items, def) => self.plain(x) && items.iter().all(|(l, b)| l.iter().all(|i| self.item(i)) && self.stays(b, inner)) && self.stays(def, inner),
            Stmt::For(a, c, step, b) => self.stays(a, inner) && c.as_ref().map_or(true, |c| self.plain(c)) && self.stays(step, true) && self.stays(b, true),
            Stmt::While(c, b) | Stmt::DoWhile(b, c) | Stmt::Repeat(c, b) => self.plain(c) && self.stays(b, true),
            Stmt::Forever(b) => self.stays(b, true),
            Stmt::Trigger(e, _, None) => self.plain(e),
            Stmt::Sys(n, args, _, _) => {
                matches!(n.as_str(), "$display" | "$displayb" | "$displayh" | "$displayo" | "$write" | "$writeb" | "$writeh" | "$writeo" | "$info" | "$warning" | "$error" | "$__init_local" | TASK)
                    && args.iter().all(|a| !matches!(a, SysArg::E(e) if !self.plain(e)))
            }
            _ => false,
        }
    }

    fn lv(&self, l: &LV) -> bool {
        match l {
            LV::Var(_) => true,
            LV::Elem(_, i) => i.iter().all(|e| self.plain(e)),
            LV::Slice { base, idx, .. } => self.lv(base) && idx.as_ref().map_or(true, |e| self.plain(e)),
            LV::Concat(l) => l.iter().all(|(x, _)| self.lv(x)),
            _ => false,
        }
    }

    fn item(&self, i: &InsideItem) -> bool {
        match i {
            InsideItem::Val(x) => self.plain(x),
            InsideItem::Range(a, b) => self.plain(a) && self.plain(b),
        }
    }

    /// an expression without side effects whose value depends only on the
    /// variables it names
    fn plain(&self, e: &Expr) -> bool {
        if e.ct.is_some() {
            return false;
        }
        match &e.k {
            EK::Const(_) | EK::Var(_) => true,
            EK::Elem(_, l) | EK::Concat(l) => l.iter().all(|x| self.plain(x)),
            EK::Slice { base, idx, .. } => self.plain(base) && idx.as_ref().map_or(true, |x| self.plain(x)),
            EK::Un(_, a) | EK::Repl(_, a) | EK::Ext(a) | EK::ToReal(a) | EK::FromReal(a) => self.plain(a),
            EK::Bin(_, a, b) => self.plain(a) && self.plain(b),
            EK::Cond(a, b, c) => self.plain(a) && self.plain(b) && self.plain(c),
            EK::Inside(a, l) => self.plain(a) && l.iter().all(|i| self.item(i)),
            // (the time does not advance in the loop)
            EK::Sys(n, l) => {
                matches!(n.as_str(), "$__2state" | "$__ceq" | "$signed" | "$unsigned" | "$clog2" | "$countones" | "$onehot" | "$onehot0" | "$isunknown" | "$time" | "$stime" | "$realtime")
                    && l.iter().all(|x| self.plain(x))
            }
            _ => false,
        }
    }
}
