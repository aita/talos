//! Elaboration of concurrent assertions, sequences, properties and
//! sampled-value functions (IEEE 1800-2017 §16) into `sva::SvaDesign`.
//!
//! A child module of `elab`. Sequence and property instances are expanded by
//! substituting actual arguments into the declaration body (formals may be
//! expressions, sequences, properties or constants used in ranges). Empty
//! matches are eliminated here (see `concat`), so the runtime never sees a
//! sequence that can match without consuming a clock tick.

use super::elab_checker::visible;
use super::*;
use crate::ast::{ConcAssert, EventSpec, PExpr, PRange, PropDecl, RangeHi, RepKind};
use crate::sva::{AKind, AssertDef, CallDef, HistDef, MatchItem, PropE, SamplerDef, SeqE, INF, NOM};
use std::collections::{BTreeSet, HashSet};

#[derive(Default)]
pub struct SvaCtx {
    /// (scope path, name, declaration)
    pub(super) decls: Vec<(String, String, Rc<PropDecl>)>,
    /// (scope path, name, event, default)
    clockings: Vec<(String, Option<String>, Option<EventSpec>, bool)>,
    /// default disable iff, per scope path
    disables: Vec<(String, ast::Expr)>,
    /// clock of the assertion being elaborated (for $past and friends)
    cur_clock: Option<u32>,
    /// elaborating an action block: it runs after the sampled values of
    /// the current tick entered the history
    in_action: bool,
    /// elaborating an `expect` statement
    in_expect: bool,
    /// event control of the always block being elaborated
    pub proc_ev: Option<EventSpec>,
    clock_keys: Vec<String>,
    samplers: HashMap<String, usize>,
    trackers: HashMap<String, u32>,
    /// local variables of sequences and properties, one per expanded
    /// declaration (internal name, variable), in creation order
    lv: Vec<(String, VarId)>,
    lv_names: HashSet<String>,
    lv_count: u32,
    /// sampled value functions of local variables not yet attached to their
    /// assertion: expression, gating condition, history variables, the local
    /// variables the expression reads
    hist: Vec<PendHist>,
}

/// a sampled value function of local variables not yet attached to its
/// assertion
struct PendHist {
    e: Expr,
    gate: Option<Expr>,
    /// history variables
    slots: Vec<VarId>,
    /// the local variables the expression reads
    reads: Vec<VarId>,
    /// a clocking event of its own (not the clock of the assertion)
    clock: Option<u32>,
    /// an aggregate value: the shift and the initialization statements
    agg: Option<(Stmt, Stmt)>,
}

/// no unique clock flows here (after a branching operator whose operands
/// end with different clocks, or in a property with several leading
/// clocks before its first clocking event)
const AMB: u32 = u32::MAX;

/// boolean leaves of one assertion
#[derive(Default)]
struct Conv {
    leaves: Vec<Expr>,
    keys: HashMap<String, u32>,
    /// the clock (clock id) that flows to the part being converted (16.13.3)
    clock: u32,
    /// the clocks of the assertion (clock ids; indices are local clocks)
    clocks: Vec<u32>,
    /// per leaf: its local clock
    leaf_clk: Vec<u32>,
    /// local variables: internal name -> index in `locals`
    lv: HashMap<String, u32>,
    locals: Vec<VarId>,
    blocks: Vec<Vec<MatchItem>>,
    calls: Vec<CallDef>,
    merges: Vec<Vec<u32>>,
}

impl Conv {
    /// the local clock of clock id g
    fn lc(&mut self, g: u32) -> u32 {
        match self.clocks.iter().position(|&c| c == g) {
            Some(i) => i as u32,
            None => {
                self.clocks.push(g);
                self.clocks.len() as u32 - 1
            }
        }
    }
}

/// the user's name of a local variable from its internal name
fn lv_user(n: &str) -> &str {
    n.rsplit_once("$lv").map(|x| x.0).unwrap_or(n)
}

/// identifiers referenced in an expression
pub(super) fn ast_ids(e: &ast::Expr, out: &mut Vec<String>) {
    let _ = map_ast(e, &mut |x| {
        match &x.k {
            AK::Id(n) => out.push(n.clone()),
            AK::Call(_, args) => {
                // the callee is not a variable reference
                for a in args.iter().flatten() {
                    ast_ids(a, out);
                }
                return Ok(Some(x.clone()));
            }
            _ => {}
        }
        Ok(None)
    });
}

/// the variable at the root of an lvalue
pub(super) fn lv_root(e: &ast::Expr) -> Option<&str> {
    match &e.k {
        AK::Id(n) => Some(n),
        AK::Index(b, _) | AK::Range(b, ..) | AK::IdxRange(b, ..) | AK::Member(b, _) => lv_root(b),
        _ => None,
    }
}

/// the names a match item reads, and the local variable it assigns (`lvn`:
/// the local variables)
fn item_rw(st: &ast::Stmt, lvn: &HashSet<String>) -> (Vec<String>, Option<String>) {
    let mut r = Vec::new();
    let w = match &st.s {
        SK::Assign(lhs, rhs, ..) => {
            ast_ids(rhs, &mut r);
            let mut l = Vec::new();
            ast_ids(lhs, &mut l);
            let root = lv_root(lhs).map(|x| x.to_string());
            r.extend(l.into_iter().filter(|n| Some(n) != root.as_ref()));
            root
        }
        SK::IncDec(lhs, _) => {
            ast_ids(lhs, &mut r);
            lv_root(lhs).map(|x| x.to_string())
        }
        SK::OpAssign(lhs, _, rhs) => {
            ast_ids(lhs, &mut r);
            ast_ids(rhs, &mut r);
            lv_root(lhs).map(|x| x.to_string())
        }
        SK::SysTask(_, args) | SK::Call(_, args) => {
            for a in args.iter().flatten() {
                ast_ids(a, &mut r);
            }
            None
        }
        SK::MethodCall(o, _, args) => {
            ast_ids(o, &mut r);
            for a in args {
                ast_ids(a, &mut r);
            }
            // a method of a local variable (`q.push_back(x)`) modifies it
            lv_root(o).filter(|n| lvn.contains(*n)).map(|n| n.to_string())
        }
        _ => None,
    };
    (r, w)
}

fn subst_stmt(st: &ast::Stmt, m: &HashMap<String, PExpr>) -> R<ast::Stmt> {
    let o = |x: &Option<ast::Expr>| x.as_ref().map(|x| subst_e(x, m)).transpose();
    let s = match &st.s {
        SK::Assign(a, b, nb, t) => SK::Assign(subst_e(a, m)?, subst_e(b, m)?, *nb, t.clone()),
        SK::IncDec(a, op) => SK::IncDec(subst_e(a, m)?, op),
        SK::OpAssign(a, op, b) => SK::OpAssign(subst_e(a, m)?, op, subst_e(b, m)?),
        SK::SysTask(n, args) => SK::SysTask(n.clone(), args.iter().map(o).collect::<R<_>>()?),
        SK::Call(f, args) => SK::Call(f.clone(), args.iter().map(o).collect::<R<_>>()?),
        SK::MethodCall(ob, n, args) => SK::MethodCall(subst_e(ob, m)?, n.clone(), args.iter().map(|a| subst_e(a, m)).collect::<R<_>>()?),
        other => other.clone(),
    };
    Ok(ast::Stmt { s, loc: st.loc })
}

/// put initialization assignments below the leading clocking event and
/// disable iff of a body
fn wrap_init(p: PExpr, init: Vec<ast::Stmt>) -> PExpr {
    if init.is_empty() {
        return p;
    }
    match p {
        PExpr::Clocked(ev, x) => PExpr::Clocked(ev, Box::new(wrap_init(*x, init))),
        PExpr::DisableIff(e, x) => PExpr::DisableIff(e, Box::new(wrap_init(*x, init))),
        p => PExpr::Init(init, Box::new(p)),
    }
}

/// local variables assigned anywhere in a sequence
fn lv_assigned(p: &PExpr, lvn: &HashSet<String>, out: &mut BTreeSet<String>) {
    match p {
        PExpr::Match(a, items) => {
            lv_assigned(a, lvn, out);
            out.extend(items.iter().filter_map(|i| item_rw(i, lvn).1));
        }
        PExpr::Init(items, a) => {
            out.extend(items.iter().filter_map(|i| item_rw(i, lvn).1));
            lv_assigned(a, lvn, out);
        }
        PExpr::Bool(_) | PExpr::Inst(..) => {}
        PExpr::Clocked(_, x) | PExpr::DisableIff(_, x) | PExpr::Abort(_, _, x) | PExpr::Rep(x, ..) | PExpr::Un(_, x) | PExpr::Ranged(_, _, x) => lv_assigned(x, lvn, out),
        PExpr::Delay(l, _, x) => {
            if let Some(l) = l {
                lv_assigned(l, lvn, out);
            }
            lv_assigned(x, lvn, out);
        }
        PExpr::Bin(_, a, b) => {
            lv_assigned(a, lvn, out);
            lv_assigned(b, lvn, out);
        }
        PExpr::If(_, t, e) => {
            lv_assigned(t, lvn, out);
            if let Some(e) = e {
                lv_assigned(e, lvn, out);
            }
        }
    }
}

/// local variable flow state (16.10): the variables assigned (flowing) at
/// a point, and those blocked by an `and`/`intersect` that assigned them in
/// both operands
#[derive(Clone, Default)]
struct Flow2 {
    d: BTreeSet<String>,
    b: BTreeSet<String>,
}

type SR = R<(Option<SeqE>, bool)>;

/// is `inner` the same as or nested in scope `outer`
pub(super) fn in_scope(outer: &str, inner: &str) -> bool {
    outer.is_empty() || inner == outer || (inner.starts_with(outer) && inner.as_bytes().get(outer.len()) == Some(&b'.'))
}

/// decode a clocking event argument encoded by the parser (`$__clock(...)`)
pub(super) fn event_arg(e: &ast::Expr) -> Option<EventSpec> {
    let terms = match &e.k {
        AK::SysCall(n, t) if n == "$__clock" => t,
        _ => return None,
    };
    let mut out = Vec::new();
    for t in terms.iter().flatten() {
        match &t.k {
            AK::SysCall(n, a) => {
                let edge = match n.as_str() {
                    "$__posedge" => ast::Edge::Pos,
                    "$__negedge" => ast::Edge::Neg,
                    _ => ast::Edge::Any,
                };
                out.push((edge, a.first().cloned().flatten()?, a.get(1).cloned().flatten()));
            }
            _ => return None,
        }
    }
    Some(EventSpec::Events(out))
}

/// the event control at the head of an always block
pub fn proc_clock(body: &ast::Stmt) -> Option<EventSpec> {
    match &body.s {
        SK::Timed(ast::Timing::Event(ev @ EventSpec::Events(_)), _) => Some(ev.clone()),
        SK::Block(_, d, l) if d.is_empty() && l.len() == 1 => proc_clock(&l[0]),
        _ => None,
    }
}

fn num(n: i64, loc: Loc) -> ast::Expr {
    ast::mk(AK::Num(crate::parser::parse_number(loc, &n.to_string()).unwrap()), loc)
}

fn rng(lo: i64, hi: Option<i64>, loc: Loc) -> PRange {
    PRange { lo: num(lo, loc), hi: match hi {
        Some(h) => RangeHi::Val(num(h, loc)),
        None => RangeHi::Inf,
    } }
}

fn not_e(e: &ast::Expr) -> ast::Expr {
    ast::mk(AK::Unop("!", Box::new(e.clone())), e.loc)
}

/// Rewrite an expression bottom-up: `f` returns a replacement for a node
/// (whose children are already rewritten) or None to keep it.
pub(super) fn map_ast(e: &ast::Expr, f: &mut dyn FnMut(&ast::Expr) -> R<Option<ast::Expr>>) -> R<ast::Expr> {
    if let Some(r) = f(e)? {
        return Ok(r);
    }
    let mut b = |x: &ast::Expr| -> R<Box<ast::Expr>> { Ok(Box::new(map_ast(x, f)?)) };
    let k = match &e.k {
        AK::Index(a, i) => AK::Index(b(a)?, b(i)?),
        AK::Range(a, x, y) => AK::Range(b(a)?, b(x)?, b(y)?),
        AK::IdxRange(a, x, y, p) => AK::IdxRange(b(a)?, b(x)?, b(y)?, *p),
        AK::Member(a, n) => AK::Member(b(a)?, n.clone()),
        AK::Unop(o, a) => AK::Unop(o, b(a)?),
        AK::Binop(o, x, y) => AK::Binop(o, b(x)?, b(y)?),
        AK::Cond(c, x, y) => AK::Cond(b(c)?, b(x)?, b(y)?),
        AK::ValRange(x, y) => AK::ValRange(b(x)?, b(y)?),
        AK::Concat(l) => AK::Concat(l.iter().map(|x| map_ast(x, f)).collect::<R<_>>()?),
        AK::Repl(n, l) => AK::Repl(Box::new(map_ast(n, f)?), l.iter().map(|x| map_ast(x, f)).collect::<R<_>>()?),
        AK::Inside(a, l) => AK::Inside(Box::new(map_ast(a, f)?), l.iter().map(|x| map_ast(x, f)).collect::<R<_>>()?),
        AK::Call(fe, args) => AK::Call(fe.clone(), args.iter().map(|x| x.as_ref().map(|x| map_ast(x, f)).transpose()).collect::<R<_>>()?),
        AK::SysCall(n, args) => AK::SysCall(n.clone(), args.iter().map(|x| x.as_ref().map(|x| map_ast(x, f)).transpose()).collect::<R<_>>()?),
        AK::MethodCall(o, n, args) => AK::MethodCall(Box::new(map_ast(o, f)?), n.clone(), args.iter().map(|x| map_ast(x, f)).collect::<R<_>>()?),
        AK::Cast(c, x) => {
            let c = match &**c {
                ast::Cast::Width(w) => ast::Cast::Width(map_ast(w, f)?),
                other => other.clone(),
            };
            AK::Cast(Box::new(c), Box::new(map_ast(x, f)?))
        }
        AK::Pattern(items) => AK::Pattern(
            items
                .iter()
                .map(|i| {
                    Ok(match i {
                        PatItem::Pos(x) => PatItem::Pos(map_ast(x, f)?),
                        PatItem::Named(n, x) => PatItem::Named(n.clone(), map_ast(x, f)?),
                        PatItem::Keyed(k, x) => PatItem::Keyed(map_ast(k, f)?, map_ast(x, f)?),
                        PatItem::Default(x) => PatItem::Default(map_ast(x, f)?),
                    })
                })
                .collect::<R<_>>()?,
        ),
        AK::Stream(d, sz, l) => AK::Stream(*d, sz.as_ref().map(|x| b(x)).transpose()?, l.iter().map(|x| map_ast(x, f)).collect::<R<_>>()?),
        AK::With(a, x) => AK::With(b(a)?, b(x)?),
        AK::IncDec(a, o, p) => AK::IncDec(b(a)?, o, *p),
        AK::AssignX(a, x) => AK::AssignX(b(a)?, b(x)?),
        AK::NamedArg(n, x) => AK::NamedArg(n.clone(), x.as_ref().map(|x| b(x)).transpose()?),
        other => other.clone(),
    };
    Ok(ast::Expr { k, loc: e.loc })
}

fn subst_e(e: &ast::Expr, m: &HashMap<String, PExpr>) -> R<ast::Expr> {
    map_ast(e, &mut |x| match &x.k {
        AK::Id(n) => match m.get(n) {
            Some(PExpr::Bool(a)) => Ok(Some(a.clone())),
            Some(_) => err(x.loc, format!("sequence/property argument '{}' used in an expression", n)),
            None => Ok(None),
        },
        // the name of a called function is not an argument reference
        AK::Call(fe, args) => Ok(Some(ast::mk(
            AK::Call(fe.clone(), args.iter().map(|a| a.as_ref().map(|a| subst_e(a, m)).transpose()).collect::<R<_>>()?),
            x.loc,
        ))),
        _ => Ok(None),
    })
}

fn subst_range(r: &PRange, m: &HashMap<String, PExpr>) -> R<PRange> {
    Ok(PRange {
        lo: subst_e(&r.lo, m)?,
        hi: match &r.hi {
            RangeHi::Val(e) => RangeHi::Val(subst_e(e, m)?),
            h => h.clone(),
        },
    })
}

fn subst_ev(ev: &EventSpec, m: &HashMap<String, PExpr>) -> R<EventSpec> {
    Ok(match ev {
        EventSpec::Star => EventSpec::Star,
        EventSpec::Events(l) => EventSpec::Events(
            l.iter()
                .map(|(edge, e, iff)| Ok((*edge, subst_e(e, m)?, iff.as_ref().map(|c| subst_e(c, m)).transpose()?)))
                .collect::<R<_>>()?,
        ),
    })
}

pub(super) fn subst_p(p: &PExpr, m: &HashMap<String, PExpr>) -> R<PExpr> {
    let bx = |x: &PExpr| -> R<Box<PExpr>> { Ok(Box::new(subst_p(x, m)?)) };
    Ok(match p {
        PExpr::Bool(e) => {
            if let AK::Id(n) = &e.k {
                if let Some(a) = m.get(n) {
                    return Ok(a.clone());
                }
            }
            PExpr::Bool(subst_e(e, m)?)
        }
        PExpr::Inst(n, args, l) => PExpr::Inst(
            n.clone(),
            args.iter().map(|(an, a)| Ok((an.clone(), a.as_ref().map(|a| subst_p(a, m)).transpose()?))).collect::<R<_>>()?,
            *l,
        ),
        PExpr::Clocked(ev, x) => PExpr::Clocked(subst_ev(ev, m)?, bx(x)?),
        PExpr::DisableIff(e, x) => PExpr::DisableIff(subst_e(e, m)?, bx(x)?),
        PExpr::Delay(l, r, x) => PExpr::Delay(l.as_ref().map(|l| bx(l)).transpose()?, subst_range(r, m)?, bx(x)?),
        PExpr::Rep(x, k, r) => PExpr::Rep(bx(x)?, *k, subst_range(r, m)?),
        PExpr::Bin(o, a, b) => PExpr::Bin(o, bx(a)?, bx(b)?),
        PExpr::Un(o, a) => PExpr::Un(o, bx(a)?),
        PExpr::Ranged(o, r, x) => PExpr::Ranged(o, r.as_ref().map(|r| subst_range(r, m)).transpose()?, bx(x)?),
        PExpr::If(c, t, e) => PExpr::If(subst_e(c, m)?, bx(t)?, e.as_ref().map(|e| bx(e)).transpose()?),
        PExpr::Abort(o, c, x) => PExpr::Abort(o, subst_e(c, m)?, bx(x)?),
        PExpr::Match(a, items) => PExpr::Match(bx(a)?, items.iter().map(|i| subst_stmt(i, m)).collect::<R<_>>()?),
        PExpr::Init(items, a) => PExpr::Init(items.iter().map(|i| subst_stmt(i, m)).collect::<R<_>>()?, bx(a)?),
    })
}

/// Alternatives of `a ##[lo:hi] b` where either side may match empty
/// (IEEE 1800-2017 §16.9.2.1): `empty ##n s` is `##(n-1) s`, `s ##n empty`
/// is `s ##(n-1) 1`, and `##0` next to an empty match never matches.
/// `c` is the (local) clock whose ticks the delay counts.
fn concat(a: (Option<SeqE>, bool), lo: u32, hi: u32, b: (Option<SeqE>, bool), c: u32) -> (Option<SeqE>, bool) {
    let (na, ea) = a;
    let (nb, eb) = b;
    let dec = |h: u32| if h == INF { INF } else { h - 1 };
    let mut alts = Vec::new();
    if let (Some(x), Some(y)) = (&na, &nb) {
        alts.push(SeqE::Then(Box::new(x.clone()), lo, hi, Box::new(y.clone()), c));
    }
    if hi >= 1 {
        if ea {
            if let Some(y) = &nb {
                alts.push(SeqE::Delay(lo.max(1) - 1, dec(hi), Box::new(y.clone()), c));
            }
        }
        if eb {
            if let Some(x) = &na {
                let (l2, h2) = (lo.max(1) - 1, dec(hi));
                alts.push(if l2 == 0 && h2 == 0 { x.clone() } else { SeqE::Then(Box::new(x.clone()), l2, h2, Box::new(SeqE::True(c)), c) });
            }
        }
    }
    if ea && eb && hi >= 2 {
        alts.push(SeqE::Rep(Box::new(SeqE::True(c)), lo.max(2) - 1, dec(hi)));
    }
    let nullable = ea && eb && lo <= 1 && hi >= 1;
    (or_of(alts), nullable)
}

/// the local variables of other assertions (in `lvn`, not in `own`) a
/// sequence reads
fn lv_params(p: &PExpr, lvn: &HashSet<String>, own: &HashSet<String>, out: &mut HashSet<String>) {
    let mut e = |x: &ast::Expr| {
        let mut ids = Vec::new();
        ast_ids(x, &mut ids);
        out.extend(ids.into_iter().filter(|n| lvn.contains(n) && !own.contains(n)));
    };
    match p {
        PExpr::Bool(x) => e(x),
        PExpr::Inst(..) => {}
        PExpr::Clocked(ev, x) => {
            if let EventSpec::Events(t) = ev {
                for (_, a, i) in t {
                    e(a);
                    if let Some(i) = i {
                        e(i);
                    }
                }
            }
            lv_params(x, lvn, own, out)
        }
        PExpr::DisableIff(c, x) | PExpr::Abort(_, c, x) => {
            e(c);
            lv_params(x, lvn, own, out)
        }
        PExpr::Rep(x, ..) | PExpr::Un(_, x) | PExpr::Ranged(_, _, x) => lv_params(x, lvn, own, out),
        PExpr::Delay(a, _, x) => {
            if let Some(a) = a {
                lv_params(a, lvn, own, out);
            }
            lv_params(x, lvn, own, out)
        }
        PExpr::Bin(_, a, b) => {
            lv_params(a, lvn, own, out);
            lv_params(b, lvn, own, out)
        }
        PExpr::If(c, t, f) => {
            e(c);
            lv_params(t, lvn, own, out);
            if let Some(f) = f {
                lv_params(f, lvn, own, out);
            }
        }
        PExpr::Match(a, items) | PExpr::Init(items, a) => {
            for it in items {
                out.extend(item_rw(it, lvn).0.into_iter().filter(|n| lvn.contains(n) && !own.contains(n)));
            }
            lv_params(a, lvn, own, out)
        }
    }
}

/// the identifiers of a property and the names of the functions it calls
pub(super) fn p_ids(p: &PExpr, ids: &mut Vec<String>, funcs: &mut Vec<String>) {
    let mut e = |x: &ast::Expr| {
        ast_ids(x, ids);
        let _ = map_ast(x, &mut |y| {
            if let AK::Call(f, _) = &y.k {
                if let AK::Id(n) = &f.k {
                    funcs.push(n.clone());
                }
            }
            Ok(None)
        });
    };
    let range = |r: &PRange, e: &mut dyn FnMut(&ast::Expr)| {
        e(&r.lo);
        if let RangeHi::Val(h) = &r.hi {
            e(h);
        }
    };
    let mut subs: Vec<&PExpr> = Vec::new();
    match p {
        PExpr::Bool(x) => e(x),
        PExpr::Inst(_, args, _) => subs.extend(args.iter().filter_map(|a| a.1.as_ref())),
        PExpr::Clocked(ev, x) => {
            if let EventSpec::Events(l) = ev {
                for (_, a, c) in l {
                    e(a);
                    c.iter().for_each(&mut e);
                }
            }
            subs.push(x);
        }
        PExpr::DisableIff(c, x) | PExpr::Abort(_, c, x) => {
            e(c);
            subs.push(x);
        }
        PExpr::Delay(a, r, x) => {
            range(r, &mut e);
            subs.extend(a.as_deref());
            subs.push(x);
        }
        PExpr::Rep(x, _, r) => {
            range(r, &mut e);
            subs.push(x);
        }
        PExpr::Ranged(_, r, x) => {
            if let Some(r) = r {
                range(r, &mut e);
            }
            subs.push(x);
        }
        PExpr::Bin(_, a, b) => subs.extend([&**a, &**b]),
        PExpr::Un(_, x) => subs.push(x),
        PExpr::If(c, t, f) => {
            e(c);
            subs.push(t);
            subs.extend(f.as_deref());
        }
        PExpr::Match(x, items) | PExpr::Init(items, x) => {
            for i in items {
                item_rw(i, &HashSet::new()).0.into_iter().for_each(|n| ids.push(n));
            }
            subs.push(x);
        }
    }
    for s in subs {
        p_ids(s, ids, funcs);
    }
}

/// rename the sequence and property instances of a property (`f`: the new
/// name of a declaration, if it is renamed)
fn rename_p(p: &PExpr, f: &dyn Fn(&str) -> Option<String>) -> PExpr {
    let re = |e: &ast::Expr| -> ast::Expr {
        map_ast(e, &mut |x| {
            Ok(match &x.k {
                AK::Id(n) => f(n).map(|m| ast::mk(AK::Id(m), x.loc)),
                AK::Call(fe, args) => match &fe.k {
                    AK::Id(n) => f(n).map(|m| ast::mk(AK::Call(Box::new(ast::mk(AK::Id(m), fe.loc)), args.iter().map(|a| a.as_ref().map(|a| rename_e(a, f))).collect()), x.loc)),
                    _ => None,
                },
                _ => None,
            })
        })
        .unwrap_or_else(|_| e.clone())
    };
    let b = |x: &PExpr| Box::new(rename_p(x, f));
    match p {
        PExpr::Bool(e) => PExpr::Bool(re(e)),
        PExpr::Inst(n, args, l) => PExpr::Inst(f(n).unwrap_or_else(|| n.clone()), args.iter().map(|(an, a)| (an.clone(), a.as_ref().map(|a| rename_p(a, f)))).collect(), *l),
        PExpr::Clocked(ev, x) => PExpr::Clocked(ev.clone(), b(x)),
        PExpr::DisableIff(e, x) => PExpr::DisableIff(e.clone(), b(x)),
        PExpr::Delay(l, r, x) => PExpr::Delay(l.as_ref().map(|l| b(l)), r.clone(), b(x)),
        PExpr::Rep(x, k, r) => PExpr::Rep(b(x), *k, r.clone()),
        PExpr::Bin(o, x, y) => PExpr::Bin(o, b(x), b(y)),
        PExpr::Un(o, x) => PExpr::Un(o, b(x)),
        PExpr::Ranged(o, r, x) => PExpr::Ranged(o, r.clone(), b(x)),
        PExpr::If(c, t, e) => PExpr::If(re(c), b(t), e.as_ref().map(|e| b(e))),
        PExpr::Abort(o, c, x) => PExpr::Abort(o, re(c), b(x)),
        PExpr::Match(x, items) => PExpr::Match(b(x), items.clone()),
        PExpr::Init(items, x) => PExpr::Init(items.clone(), b(x)),
    }
}

fn rename_e(e: &ast::Expr, f: &dyn Fn(&str) -> Option<String>) -> ast::Expr {
    match rename_p(&PExpr::Bool(e.clone()), f) {
        PExpr::Bool(x) => x,
        _ => e.clone(),
    }
}

/// a reference to a sequence or property declaration: its name (`cb.p` for
/// one declared in clocking block cb) and arguments, if `e` has that form
pub(super) fn decl_ref(e: &ast::Expr) -> Option<(String, Option<&[Option<ast::Expr>]>, Vec<ast::Expr>)> {
    let name = |x: &ast::Expr| match &x.k {
        AK::Id(n) => Some(n.clone()),
        AK::Member(b, m) => match &b.k {
            AK::Id(a) => Some(format!("{}.{}", a, m)),
            _ => None,
        },
        _ => None,
    };
    match &e.k {
        AK::Id(_) | AK::Member(..) => Some((name(e)?, None, vec![])),
        AK::Call(f, args) => Some((name(f)?, Some(args.as_slice()), vec![])),
        AK::MethodCall(o, m, args) => match &o.k {
            AK::Id(a) => Some((format!("{}.{}", a, m), None, args.clone())),
            _ => None,
        },
        _ => None,
    }
}

/// the arguments of a declaration reference (see `decl_ref`)
fn ref_args(r: &(String, Option<&[Option<ast::Expr>]>, Vec<ast::Expr>)) -> Vec<Option<ast::Expr>> {
    match r.1 {
        Some(a) => a.to_vec(),
        None => r.2.iter().cloned().map(Some).collect(),
    }
}

fn or_of(mut alts: Vec<SeqE>) -> Option<SeqE> {
    match alts.len() {
        0 => None,
        1 => alts.pop(),
        _ => Some(SeqE::Or(alts)),
    }
}

impl Elab {
    // ------------------------------------------------------------ declarations

    pub(super) fn sva_decl(&mut self, sc: &ScopeRef, d: &Rc<PropDecl>) {
        let path = sc.borrow().path.clone();
        self.sva.decls.push((path, d.name.clone(), d.clone()));
    }

    pub(super) fn sva_clocking(&mut self, sc: &ScopeRef, name: &Option<String>, ev: &Option<EventSpec>, default: bool, body: Option<&ast::ClockingBody>, l: Loc) -> R<()> {
        // sequence and property declarations of a clocking block (14.3): clocked
        // by its clocking event, named `cb.name` outside it
        if let (Some(cb), Some(ev), Some(b)) = (name, ev, body) {
            let path = sc.borrow().path.clone();
            let sib: HashSet<String> = b.decls.iter().map(|d| d.name.clone()).collect();
            let ren = |n: &str| sib.contains(n).then(|| format!("{}.{}", cb, n));
            for d in &b.decls {
                let mut d2 = (**d).clone();
                d2.body = rename_p(&d.body, &ren);
                for a in &mut d2.args {
                    a.default = a.default.as_ref().map(|x| rename_p(x, &ren));
                }
                if !matches!(d2.body, PExpr::Clocked(..)) {
                    d2.body = PExpr::Clocked(ev.clone(), Box::new(d2.body));
                }
                d2.name = format!("{}.{}", cb, d.name);
                self.sva.decls.push((path.clone(), d2.name.clone(), Rc::new(d2)));
            }
        }
        let path = sc.borrow().path.clone();
        let ev = match ev {
            Some(e) => Some(e.clone()),
            None => {
                // default clocking name;
                let n = name.as_deref().unwrap_or("");
                match self.sva.clockings.iter().rev().find(|c| c.1.as_deref() == Some(n) && in_scope(&c.0, &path)) {
                    Some(c) => c.2.clone(),
                    None => return err(l, format!("unknown clocking block {}", n)),
                }
            }
        };
        self.sva.clockings.push((path, name.clone(), ev, default));
        Ok(())
    }

    pub(super) fn sva_default_disable(&mut self, sc: &ScopeRef, e: &ast::Expr) {
        let path = sc.borrow().path.clone();
        self.sva.disables.push((path, e.clone()));
    }

    pub(super) fn find_decl(&self, path: &str, name: &str) -> Option<Rc<PropDecl>> {
        let best = self.sva.decls.iter().filter(|d| d.1 == name && in_scope(&d.0, path) && visible(&self.chk.bounds, path, &d.0)).max_by_key(|d| d.0.len());
        if let Some(d) = best {
            return Some(d.2.clone());
        }
        // declared in a package or another unit
        let mut it = self.sva.decls.iter().filter(|d| d.1 == name);
        match (it.next(), it.next()) {
            (Some(d), None) => Some(d.2.clone()),
            _ => None,
        }
    }

    pub(super) fn default_clock(&self, path: &str) -> Option<EventSpec> {
        self.sva.clockings.iter().filter(|c| c.3 && in_scope(&c.0, path) && visible(&self.chk.bounds, path, &c.0)).max_by_key(|c| c.0.len()).and_then(|c| c.2.clone())
    }

    pub(super) fn default_disable(&self, path: &str) -> Option<ast::Expr> {
        self.sva.disables.iter().filter(|c| in_scope(&c.0, path) && visible(&self.chk.bounds, path, &c.0)).max_by_key(|c| c.0.len()).map(|c| c.1.clone())
    }

    /// clock id of an event (registering its tick process)
    fn sva_clock_id(&mut self, sc: &ScopeRef, ev: &EventSpec, l: Loc) -> R<u32> {
        let evs = match ev {
            EventSpec::Events(e) => e,
            EventSpec::Star => return err(l, "@* is not a valid clocking event"),
        };
        if let [(ast::Edge::Any, x, None)] = evs.as_slice() {
            // an event argument of a checker
            if let Some((ev, s)) = self.checker_event(sc, x) {
                return self.sva_clock_id(&s, &ev, l);
            }
        }
        // the event of a clocking block (`@(cb)`) is its clocking event: the
        // same ticks, seen in the same Observed region as the other clocks
        // of a multiply-clocked assertion
        if let [(ast::Edge::Any, e, None)] = evs.as_slice() {
            if let AK::Id(n) = &e.k {
                let path = sc.borrow().path.clone();
                let cb = self.sva.clockings.iter().rev().find(|c| c.1.as_deref() == Some(n.as_str()) && in_scope(&c.0, &path)).and_then(|c| c.2.clone());
                if let Some(cev) = cb {
                    if matches!(lookup(sc, n), Some(Sym::Scope(s)) if self.clk.scopes.contains_key(&(s.as_ptr() as usize))) {
                        return self.sva_clock_id(sc, &cev, l);
                    }
                }
            }
        }
        let terms = self.ev_terms(sc, evs)?;
        let key = format!("{:?}", terms);
        if let Some(i) = self.sva.clock_keys.iter().position(|k| *k == key) {
            return Ok(i as u32);
        }
        let id = self.sva.clock_keys.len() as u32;
        self.sva.clock_keys.push(key);
        let path = sc.borrow().path.clone();
        self.d.sva.clocks.push(format!("{}:{}", path, l.line));
        let tick = Stmt::Sys("$__sva_tick".into(), vec![SysArg::E(Expr::int32(id as i64))], Rc::from(path.as_str()), l);
        let name = format!("{}.__sva_clock{}", path, id);
        if terms.iter().all(|t| matches!(t.e.k, EK::Var(v) if !self.d.vars[v as usize].is_array()) && t.iff.is_none()) {
            let sens: Vec<Sens> = terms
                .iter()
                .map(|t| match t.e.k {
                    EK::Var(v) => Sens { var: v, edge: t.edge, elem: None },
                    _ => unreachable!(),
                })
                .collect();
            self.add_proc(Proc { kind: PK::Always, body: tick, name, loc: l, sens: Some(normalize_sens_keep_edges(sens)), run_at_start: false });
        } else {
            let body = Stmt::Timed(Timing::Event(terms), Box::new(tick));
            self.add_proc(Proc { kind: PK::Always, body, name, loc: l, sens: None, run_at_start: true });
        }
        Ok(id)
    }

    // ------------------------------------------------------------ instances

    /// `p` with the sequences and properties it names expanded; true: some
    /// of them have local variables
    pub(super) fn sva_actual(&mut self, sc: &ScopeRef, p: &PExpr) -> R<(PExpr, bool)> {
        let n = self.sva.lv.len();
        let p = self.sva_expand(sc, p, 0)?;
        Ok((p, self.sva.lv.len() != n))
    }

    fn sva_expand(&mut self, sc: &ScopeRef, p: &PExpr, depth: u32) -> R<PExpr> {
        if depth > 64 {
            return err(Loc::default(), "sequence/property instances nested too deeply (recursive property?)");
        }
        let path = sc.borrow().path.clone();
        let bx = |el: &mut Elab, x: &PExpr| -> R<Box<PExpr>> { Ok(Box::new(el.sva_expand(sc, x, depth)?)) };
        Ok(match p {
            PExpr::Bool(e) => match decl_ref(e) {
                Some(r) if self.find_decl(&path, &r.0).is_some() && (r.0.contains('.') || !matches!(e.k, AK::Member(..) | AK::MethodCall(..))) => {
                    let args: Vec<(Option<String>, Option<PExpr>)> = ref_args(&r).into_iter().map(|a| (None, a.map(PExpr::Bool))).collect();
                    self.sva_inst(sc, &r.0, &args, e.loc, depth)?
                }
                _ => p.clone(),
            },
            PExpr::Inst(n, args, l) => {
                if self.find_decl(&path, n).is_some() {
                    self.sva_inst(sc, n, args, *l, depth)?
                } else {
                    // an ordinary function call
                    let mut ea = Vec::new();
                    for (an, a) in args {
                        if an.is_some() {
                            return err(*l, format!("unknown sequence or property {}", n));
                        }
                        ea.push(match a {
                            None => None,
                            Some(PExpr::Bool(e)) => Some(e.clone()),
                            Some(_) => return err(*l, format!("unknown sequence or property {}", n)),
                        });
                    }
                    PExpr::Bool(ast::mk(AK::Call(Box::new(ast::mk(AK::Id(n.clone()), *l)), ea), *l))
                }
            }
            PExpr::Clocked(ev, x) => PExpr::Clocked(ev.clone(), bx(self, x)?),
            PExpr::DisableIff(e, x) => PExpr::DisableIff(e.clone(), bx(self, x)?),
            PExpr::Delay(lh, r, x) => {
                let lh = match lh {
                    Some(l) => Some(bx(self, l)?),
                    None => None,
                };
                PExpr::Delay(lh, r.clone(), bx(self, x)?)
            }
            PExpr::Rep(x, k, r) => PExpr::Rep(bx(self, x)?, *k, r.clone()),
            PExpr::Bin(o, a, b) => PExpr::Bin(o, bx(self, a)?, bx(self, b)?),
            PExpr::Un(o, a) => PExpr::Un(o, bx(self, a)?),
            PExpr::Ranged(o, r, x) => PExpr::Ranged(o, r.clone(), bx(self, x)?),
            PExpr::If(c, t, e) => {
                let e = match e {
                    Some(e) => Some(bx(self, e)?),
                    None => None,
                };
                PExpr::If(c.clone(), bx(self, t)?, e)
            }
            PExpr::Abort(o, c, a) => PExpr::Abort(o, c.clone(), bx(self, a)?),
            PExpr::Match(a, items) => PExpr::Match(bx(self, a)?, items.clone()),
            PExpr::Init(items, a) => PExpr::Init(items.clone(), bx(self, a)?),
        })
    }

    fn sva_inst(&mut self, sc: &ScopeRef, n: &str, args: &[(Option<String>, Option<PExpr>)], l: Loc, depth: u32) -> R<PExpr> {
        let path = sc.borrow().path.clone();
        let d = match self.find_decl(&path, n) {
            Some(d) => d,
            None => return err(l, format!("unknown sequence or property {}", n)),
        };
        let mut m: HashMap<String, PExpr> = HashMap::new();
        let mut pos = 0;
        for (an, a) in args {
            let k = match an {
                Some(an) => match d.args.iter().position(|f| f.name == *an) {
                    Some(k) => k,
                    None => return err(l, format!("{} has no argument {}", n, an)),
                },
                None => {
                    pos += 1;
                    pos - 1
                }
            };
            let f = match d.args.get(k) {
                Some(f) => f,
                None => return err(l, format!("too many arguments for {}", n)),
            };
            if let Some(a) = a {
                let a = self.sva_expand(sc, a, depth + 1)?;
                let a = match (&f.ty, a) {
                    // typed formal: the actual is cast to the formal's type
                    (Some(t), PExpr::Bool(e)) if f.kind == "data" && f.local.is_none() => {
                        let loc = e.loc;
                        PExpr::Bool(ast::mk(AK::Cast(Box::new(ast::Cast::Type(t.clone())), Box::new(e)), loc))
                    }
                    (_, a) => a,
                };
                m.insert(f.name.clone(), a);
            }
        }
        for f in &d.args {
            if !m.contains_key(&f.name) {
                match &f.default {
                    Some(dv) => {
                        let dv = self.sva_expand(sc, dv, depth + 1)?;
                        m.insert(f.name.clone(), dv);
                    }
                    None => return err(l, format!("missing argument {} of {}", f.name, n)),
                }
            }
        }
        // local variables (16.10): fresh variables for this instance
        let mut init = Vec::new();
        let mut outs = Vec::new();
        let id = |n: &str| ast::mk(AK::Id(n.to_string()), l);
        for f in &d.args {
            let dir = match f.local {
                Some(dir) => dir,
                None => continue,
            };
            if !d.is_seq && dir != "input" {
                return err(l, format!("local variable formal argument {} of property {} must have direction input", f.name, n));
            }
            let ty = match &f.ty {
                Some(t) => t.clone(),
                None => return err(l, format!("local variable formal argument {} needs a data type", f.name)),
            };
            let fresh = self.sva_new_local(sc, &f.name, &ty, &[], d.loc)?;
            let actual = match m.remove(&f.name) {
                Some(PExpr::Bool(e)) => e,
                _ => return err(l, format!("the actual argument for local variable formal {} of {} must be an expression", f.name, n)),
            };
            if dir != "output" {
                init.push(ast::Stmt { s: SK::Assign(id(&fresh), actual.clone(), false, None), loc: l });
            }
            if dir != "input" {
                match &actual.k {
                    AK::Id(a) if self.sva.lv_names.contains(a) => {}
                    _ => return err(l, format!("the actual argument for local {} formal {} of {} must be a local variable", dir, f.name, n)),
                }
                outs.push(ast::Stmt { s: SK::Assign(actual, id(&fresh), false, None), loc: l });
            }
            m.insert(f.name.clone(), PExpr::Bool(id(&fresh)));
        }
        for dl in &d.locals {
            if dl.kind != DKind::Var {
                return err(dl.loc, format!("unexpected declaration of {} in {}", dl.name, n));
            }
            let fresh = self.sva_new_local(sc, &dl.name, &dl.dt, &dl.udims, dl.loc)?;
            if let Some(iv) = &dl.init {
                init.push(ast::Stmt { s: SK::Assign(id(&fresh), subst_e(iv, &m)?, false, None), loc: dl.loc });
            }
            m.insert(dl.name.clone(), PExpr::Bool(id(&fresh)));
        }
        let mut body = wrap_init(subst_p(&d.body, &m)?, init);
        if !outs.is_empty() {
            body = PExpr::Match(Box::new(body), outs);
        }
        self.sva_expand(sc, &body, depth + 1)
    }

    /// a variable for a local variable of an expanded sequence or property
    fn sva_new_local(&mut self, sc: &ScopeRef, name: &str, dt: &ast::DataType, udims: &[UDim], loc: Loc) -> R<String> {
        self.sva.lv_count += 1;
        let fresh = format!("{}$lv{}", name, self.sva.lv_count);
        let decl = ast::Decl { kind: DKind::Var, dt: dt.clone(), name: fresh.clone(), udims: udims.to_vec(), init: None, loc, is_const: false, automatic: false, is_static: false, drive: Default::default() };
        let (sa, ss) = (self.auto_locals.take(), self.static_autos.take());
        let v = self.declare_local(sc, &decl);
        (self.auto_locals, self.static_autos) = (sa, ss);
        let v = v?;
        self.sva.lv.push((fresh.clone(), v));
        self.sva.lv_names.insert(fresh.clone());
        Ok(fresh)
    }

    /// the sampled value functions of local variables of the assertion
    /// being finished (`self.sva.hist[h0..]`): their history variables
    /// become local variables of the assertion, taken from the right
    /// operand of an `and` / `intersect` with a variable they read
    fn sva_take_hist(&mut self, h0: usize, cx: &mut Conv) -> Vec<HistDef> {
        let pend: Vec<_> = self.sva.hist.drain(h0..).collect();
        let mut out = Vec::new();
        for PendHist { e, gate, slots, reads, clock, agg } in pend {
            let first = cx.locals.len() as u32;
            cx.locals.extend(&slots);
            let idx: Vec<u32> = (first..first + slots.len() as u32).collect();
            let rd: Vec<u32> = reads.iter().filter_map(|v| cx.locals.iter().position(|x| x == v)).map(|i| i as u32).collect();
            for m in &mut cx.merges {
                if m.iter().any(|i| rd.contains(i)) {
                    m.extend(&idx);
                }
            }
            out.push(HistDef { e, gate, slots: idx, clock, agg });
        }
        out
    }

    /// Conversion state for an assertion whose local variables are
    /// `self.sva.lv[from..]`
    fn conv_ctx(&self, clock: u32, from: usize) -> Conv {
        let mine = &self.sva.lv[from..];
        Conv {
            clock,
            clocks: if clock == AMB { Vec::new() } else { vec![clock] },
            lv: mine.iter().enumerate().map(|(i, (n, _))| (n.clone(), i as u32)).collect(),
            locals: mine.iter().map(|x| x.1).collect(),
            ..Default::default()
        }
    }

    /// does an elaborated expression read a local variable
    fn reads_lv(&self, e: &ast::Expr) -> Option<String> {
        let mut ids = Vec::new();
        ast_ids(e, &mut ids);
        ids.into_iter().find(|n| self.sva.lv_names.contains(n))
    }

    /// Check the use of local variables (16.10): a local variable is only
    /// referenced where it has been assigned (it flows in), and the
    /// assignments that flow out of `or`, `and`, `intersect`. Returns the
    /// state after the sequence (properties have none).
    fn lv_flow(&mut self, sc: &ScopeRef, p: &PExpr, st: &Flow2, cx: &Conv, check: bool) -> R<Flow2> {
        let reads = |el: &Elab, e: &ast::Expr, st: &Flow2| -> R<()> {
            if !check {
                return Ok(());
            }
            let mut ids = Vec::new();
            ast_ids(e, &mut ids);
            for n in ids {
                if cx.lv.contains_key(&n) && !st.d.contains(&n) {
                    let _ = el;
                    let why = if st.b.contains(&n) { "after an and/intersect that assigns it in both operands" } else { "before it is assigned" };
                    return err(e.loc, format!("local variable {} is referenced {} (IEEE 1800-2017 16.10)", lv_user(&n), why));
                }
            }
            Ok(())
        };
        let items = |el: &Elab, list: &[ast::Stmt], st: &mut Flow2| -> R<()> {
            for it in list {
                let (r, w) = item_rw(it, &el.sva.lv_names);
                if check {
                    for n in &r {
                        if cx.lv.contains_key(n) && !st.d.contains(n) {
                            let why = if st.b.contains(n) { "after an and/intersect that assigns it in both operands" } else { "before it is assigned" };
                            return err(it.loc, format!("local variable {} is referenced {} (IEEE 1800-2017 16.10)", lv_user(n), why));
                        }
                    }
                }
                if let Some(w) = w {
                    if !el.sva.lv_names.contains(&w) {
                        return err(it.loc, format!("{}: a sequence match item can only assign a local variable", w));
                    }
                    st.b.remove(&w);
                    st.d.insert(w);
                }
            }
            Ok(())
        };
        Ok(match p {
            PExpr::Bool(e) => {
                reads(self, e, st)?;
                st.clone()
            }
            PExpr::Inst(..) => st.clone(),
            PExpr::Match(a, list) => {
                let mut s2 = self.lv_flow(sc, a, st, cx, check)?;
                items(self, list, &mut s2)?;
                s2
            }
            PExpr::Init(list, a) => {
                let mut s2 = st.clone();
                items(self, list, &mut s2)?;
                self.lv_flow(sc, a, &s2, cx, check)?
            }
            PExpr::Clocked(_, x) => self.lv_flow(sc, x, st, cx, check)?,
            PExpr::DisableIff(e, x) => {
                if let Some(n) = self.reads_lv(e) {
                    return err(e.loc, format!("disable iff cannot reference local variable {} (IEEE 1800-2017 16.12)", lv_user(&n)));
                }
                self.lv_flow(sc, x, st, cx, check)?
            }
            PExpr::Delay(l, _, x) => {
                let s1 = match l {
                    Some(l) => self.lv_flow(sc, l, st, cx, check)?,
                    None => st.clone(),
                };
                self.lv_flow(sc, x, &s1, cx, check)?
            }
            PExpr::Rep(x, RepKind::Consec, r) => {
                let (lo, hi) = self.range(sc, r)?;
                let s1 = self.lv_flow(sc, x, st, cx, check)?;
                let s2 = if hi > 1 { self.lv_flow(sc, x, &s1, cx, check)? } else { s1.clone() };
                // the state after any number of iterations (or none)
                let base = if lo == 0 { st } else { &s1 };
                Flow2 { d: base.d.intersection(&s1.d).filter(|n| s2.d.contains(*n)).cloned().collect(), b: &(&base.b | &s1.b) | &s2.b }
            }
            PExpr::Rep(x, _, _) => self.lv_flow(sc, x, st, cx, check)?,
            PExpr::Bin("or", a, b) => {
                let (x, y) = (self.lv_flow(sc, a, st, cx, check)?, self.lv_flow(sc, b, st, cx, check)?);
                Flow2 { d: &x.d & &y.d, b: &x.b | &y.b }
            }
            PExpr::Bin(op @ ("and" | "intersect" | "within"), a, b) => {
                let (x, y) = (self.lv_flow(sc, a, st, cx, check)?, self.lv_flow(sc, b, st, cx, check)?);
                let _ = op;
                let (mut aa, mut ab) = (BTreeSet::new(), BTreeSet::new());
                lv_assigned(a, &self.sva.lv_names, &mut aa);
                lv_assigned(b, &self.sva.lv_names, &mut ab);
                let mut blocked = &x.b | &y.b;
                for n in aa.intersection(&ab) {
                    if x.d.contains(n) && y.d.contains(n) {
                        blocked.insert(n.clone());
                    }
                }
                Flow2 { d: (&x.d | &y.d).difference(&blocked).cloned().collect(), b: blocked }
            }
            PExpr::Bin("throughout", a, b) => {
                self.lv_flow(sc, a, st, cx, check)?;
                self.lv_flow(sc, b, st, cx, check)?
            }
            PExpr::Bin("|->" | "|=>" | "#-#" | "#=#", a, b) => {
                let s1 = self.lv_flow(sc, a, st, cx, check)?;
                self.lv_flow(sc, b, &s1, cx, check)?;
                st.clone()
            }
            PExpr::Bin(_, a, b) => {
                self.lv_flow(sc, a, st, cx, check)?;
                self.lv_flow(sc, b, st, cx, check)?;
                st.clone()
            }
            PExpr::Un("first_match", a) => self.lv_flow(sc, a, st, cx, check)?,
            PExpr::Un(_, a) | PExpr::Ranged(_, _, a) => {
                self.lv_flow(sc, a, st, cx, check)?;
                st.clone()
            }
            PExpr::Abort(op, c, a) => {
                if let Some(n) = self.reads_lv(c) {
                    return err(c.loc, format!("the abort condition of {} cannot reference local variable {} (IEEE 1800-2017 16.12.14)", op, lv_user(&n)));
                }
                self.lv_flow(sc, a, st, cx, check)?;
                st.clone()
            }
            PExpr::If(c, t, e) => {
                reads(self, c, st)?;
                self.lv_flow(sc, t, st, cx, check)?;
                if let Some(e) = e {
                    self.lv_flow(sc, e, st, cx, check)?;
                }
                st.clone()
            }
        })
    }

    /// merge descriptor of `a and b` / `a intersect b`: the local variables
    /// whose value after the match comes from b (assigned in b and not
    /// flowing out of a)
    fn lv_merge(&mut self, sc: &ScopeRef, a: &PExpr, b: &PExpr, cx: &mut Conv) -> R<u32> {
        if cx.locals.is_empty() {
            return Ok(NOM);
        }
        let (mut aa, mut ab) = (BTreeSet::new(), BTreeSet::new());
        lv_assigned(a, &self.sva.lv_names, &mut aa);
        lv_assigned(b, &self.sva.lv_names, &mut ab);
        let fa = self.lv_flow(sc, a, &Flow2::default(), cx, false)?;
        let mut take: Vec<u32> = ab.iter().filter(|n| !aa.contains(*n) || !fa.d.contains(*n)).filter_map(|n| cx.lv.get(n).copied()).collect();
        take.sort_unstable();
        cx.merges.push(take);
        Ok(cx.merges.len() as u32 - 1)
    }

    /// a block of match items (or initializations)
    fn sva_block(&mut self, sc: &ScopeRef, list: &[ast::Stmt], cx: &mut Conv) -> R<u32> {
        let mut out = Vec::new();
        for it in list {
            match &it.s {
                SK::Assign(lhs, ..) | SK::IncDec(lhs, _) | SK::OpAssign(lhs, ..) => {
                    match lv_root(lhs) {
                        Some(n) if cx.lv.contains_key(n) => {}
                        Some(n) => return err(it.loc, format!("{}: a sequence match item can only assign a local variable", lv_user(n))),
                        None => return err(it.loc, "a sequence match item can only assign a local variable"),
                    }
                    let it = match &it.s {
                        SK::Assign(lhs, rhs, nb, t) => ast::Stmt { s: SK::Assign(lhs.clone(), self.sva_pre(sc, rhs)?, *nb, t.clone()), loc: it.loc },
                        _ => it.clone(),
                    };
                    let st = self.stmt(sc, &it)?;
                    out.push(MatchItem::Assign(st));
                }
                // a method of a local variable (`q.push_back(x)`): it can
                // only change the thread's own copy, at once
                SK::MethodCall(o, ..) if lv_root(o).is_some_and(|n| cx.lv.contains_key(n)) => {
                    let st = self.stmt(sc, it)?;
                    out.push(MatchItem::Assign(st));
                }
                SK::SysTask(..) | SK::Call(..) | SK::MethodCall(..) => {
                    let c = self.sva_call(sc, it)?;
                    cx.calls.push(c);
                    out.push(MatchItem::Call(cx.calls.len() as u32 - 1));
                }
                _ => return err(it.loc, "unsupported sequence match item"),
            }
        }
        cx.blocks.push(out);
        Ok(cx.blocks.len() as u32 - 1)
    }

    /// The type of an aggregate value (a whole unpacked array, a container
    /// or a class handle) that is copied into a variable of its own: the
    /// type and the unpacked dimensions; None for other values
    fn sva_agg_ty(&mut self, sc: &ScopeRef, e: &ast::Expr) -> R<Option<(Rc<Ty>, Vec<(i64, i64)>)>> {
        if let AK::Id(n) = &e.k {
            if let Some(Sym::Var(v)) = lookup(sc, n) {
                let var = &self.d.vars[v as usize];
                if var.is_array() {
                    return Ok(Some((self.var_ty[v as usize].clone(), var.udims.clone())));
                }
            }
        }
        let x = self.expr(sc, e)?;
        Ok(if x.ct.is_some() || x.cls.is_some() { Some((self.expr_ty(&x), vec![])) } else { None })
    }

    /// a hidden static variable for an assertion runtime value
    fn sva_hidden_var(&mut self, sc: &ScopeRef, base: &str, t: &Rc<Ty>, udims: Vec<(i64, i64)>, l: Loc) -> R<(VarId, String)> {
        self.sva.lv_count += 1;
        let name = format!("{}$lv{}", base, self.sva.lv_count);
        let (sa, ss) = (self.auto_locals.take(), self.static_autos.take());
        let v = self.make_var(sc, &name, t, udims, false, l);
        (self.auto_locals, self.static_autos) = (sa, ss);
        self.declare(sc, &name, Sym::Var(v), l)?;
        Ok((v, name))
    }

    /// a subroutine call attached to a sequence (16.11): each argument that
    /// is not a literal is evaluated at the match into a variable of its own
    /// (an unpacked array, container or class handle is copied whole)
    fn sva_call(&mut self, sc: &ScopeRef, it: &ast::Stmt) -> R<CallDef> {
        let mut args = Vec::new();
        let mut aggs = Vec::new();
        fn tmp(el: &mut Elab, sc: &ScopeRef, args: &mut Vec<(VarId, Expr)>, aggs: &mut Vec<(VarId, Stmt)>, e: &ast::Expr) -> R<ast::Expr> {
            if matches!(e.k, AK::Num(_) | AK::Str(_)) {
                return Ok(e.clone());
            }
            let e = &el.sva_pre(sc, e)?;
            if let Some((t, ud)) = el.sva_agg_ty(sc, e)? {
                let (v, name) = el.sva_hidden_var(sc, "arg", &t, ud, e.loc)?;
                let id = ast::mk(AK::Id(name), e.loc);
                let st = el.stmt(sc, &ast::Stmt { s: SK::Assign(id.clone(), e.clone(), false, None), loc: e.loc })?;
                aggs.push((v, st));
                return Ok(id);
            }
            let x = el.expr(sc, e)?;
            let t = if x.real {
                el.resolve_type(sc, &ast::DataType { kind: TypeKind::Real, signed: None, packed: vec![], loc: e.loc })?
            } else if super::is_str(&x) {
                el.resolve_type(sc, &ast::DataType { kind: TypeKind::String, signed: None, packed: vec![], loc: e.loc })?
            } else {
                Rc::new(Ty::bits(x.w.max(1), x.s, false))
            };
            let (v, name) = el.sva_hidden_var(sc, "arg", &t, vec![], e.loc)?;
            args.push((v, x));
            Ok(ast::mk(AK::Id(name), e.loc))
        }
        let s = match &it.s {
            SK::SysTask(n, a) => SK::SysTask(n.clone(), a.iter().map(|x| x.as_ref().map(|x| tmp(self, sc, &mut args, &mut aggs, x)).transpose()).collect::<R<_>>()?),
            SK::Call(f, a) => SK::Call(f.clone(), a.iter().map(|x| x.as_ref().map(|x| tmp(self, sc, &mut args, &mut aggs, x)).transpose()).collect::<R<_>>()?),
            SK::MethodCall(o, n, a) => SK::MethodCall(o.clone(), n.clone(), a.iter().map(|x| tmp(self, sc, &mut args, &mut aggs, x)).collect::<R<_>>()?),
            _ => unreachable!(),
        };
        let stmt = self.sva_action(sc, &ast::Stmt { s, loc: it.loc })?;
        Ok(CallDef { args, aggs, stmt })
    }

    // ------------------------------------------------------------ assertions

    /// strip the leading clocking event and disable iff
    fn split_top(p: PExpr, clk: &mut Option<EventSpec>, dis: &mut Option<ast::Expr>) -> PExpr {
        match p {
            PExpr::Clocked(ev, x) if clk.is_none() => {
                *clk = Some(ev);
                Self::split_top(*x, clk, dis)
            }
            PExpr::DisableIff(e, x) if dis.is_none() => {
                *dis = Some(e);
                Self::split_top(*x, clk, dis)
            }
            p => p,
        }
    }

    pub(super) fn sva_assert(&mut self, sc: &ScopeRef, a: &ConcAssert) -> R<()> {
        self.sva_assert_def(sc, a, false).map(|_| ())
    }

    /// A concurrent assertion in procedural code: the clock is inferred from
    /// the always block, and an attempt starts at a clock tick only if the
    /// statement was executed in that time slot (so enclosing if/case
    /// conditions act as enabling conditions, IEEE 1800-2017 §16.14.6).
    pub(super) fn sva_proc_assert(&mut self, sc: &ScopeRef, a: &ConcAssert) -> R<Stmt> {
        let id = self.sva_assert_def(sc, a, true)?;
        let path = sc.borrow().path.clone();
        Ok(Stmt::Sys("$__sva_queue".into(), vec![SysArg::E(Expr::int32(id as i64))], Rc::from(path.as_str()), a.loc))
    }

    /// `expect (property_spec) action_block` (IEEE 1800-2017 16.17): one
    /// attempt, starting at the next clock tick; the process waits until it
    /// completes.
    pub(super) fn sva_expect(&mut self, sc: &ScopeRef, a: &ConcAssert) -> R<Stmt> {
        self.tmp_count += 1;
        let tt = Rc::new(Ty::bits(2, false, false));
        let done = self.make_var(sc, &format!("$expect{}", self.tmp_count), &tt, vec![], false, a.loc);
        let mut a2 = a.clone();
        a2.kind = "assert";
        self.sva.in_expect = true;
        let id = self.sva_assert_def(sc, &a2, true);
        self.sva.in_expect = false;
        let id = id?;
        self.d.sva.asserts[id].done = Some(done);
        let path = sc.borrow().path.clone();
        let (de, _) = self.var_expr(done);
        let is = |n: u64| Expr::new(EK::Bin(BOp::Eq, Box::new(de.clone()), Box::new(Expr::konst(2, false, V::from_u64(2, n)))), 1, false);
        let mut body = vec![
            Stmt::Assign(LV::Var(done), Expr::konst(2, false, V::zero(2))),
            Stmt::Sys("$__sva_queue".into(), vec![SysArg::E(Expr::int32(id as i64))], Rc::from(path.as_str()), a.loc),
            Stmt::Wait(Expr::new(EK::Un(UOp::LNot, Box::new(is(0))), 1, false), Box::new(Stmt::Null)),
        ];
        // an action block with timing controls: run by the process once
        // the attempt completed (done: 1 pass, 2 fail, 3 neither)
        let def = &self.d.sva.asserts[id];
        let timed = def.pass.iter().chain(def.fail.iter()).any(|s| has_timing_f(s, &self.d.funcs));
        let def = &mut self.d.sva.asserts[id];
        if timed {
            def.proc_actions = true;
            let pass = def.pass.clone().unwrap_or(Stmt::Null);
            let fail = def.fail.clone().unwrap_or(Stmt::Null);
            body.push(Stmt::If(is(1), Box::new(pass), Box::new(Stmt::If(is(2), Box::new(fail), Box::new(Stmt::Null)))));
        }
        Ok(Stmt::Block(None, body))
    }

    fn sva_assert_def(&mut self, sc: &ScopeRef, a: &ConcAssert, procedural: bool) -> R<usize> {
        let path = sc.borrow().path.clone();
        let l = a.loc;
        let lv0 = self.sva.lv.len();
        let h0 = self.sva.hist.len();
        let p = self.sva_expand(sc, &a.prop, 0)?;
        let (mut clk, mut dis) = (None, None);
        let body = Self::split_top(p, &mut clk, &mut dis);
        if let Some((n, e)) = dis.as_ref().and_then(|e| self.reads_lv(e).map(|n| (n, e))) {
            return err(e.loc, format!("disable iff cannot reference local variable {} (IEEE 1800-2017 16.12)", lv_user(&n)));
        }
        let inferred = if procedural { self.sva.proc_ev.clone() } else { None };
        let inherited = inferred.or_else(|| self.default_clock(&path));
        let (clock, starts) = self.sva_lead(sc, clk, &body, inherited, l, "concurrent assertion")?;
        let disable = match dis.or_else(|| self.default_disable(&path)) {
            Some(e) => Some(self_det(self.expr(sc, &e)?)),
            None => None,
        };
        let mut cx = self.conv_ctx(clock, lv0);
        if !cx.locals.is_empty() {
            self.lv_flow(sc, &body, &Flow2::default(), &cx, true)?;
        }
        let prev = std::mem::replace(&mut self.sva.cur_clock, (clock != AMB).then_some(clock));
        let prop = self.conv_p(sc, &body, &mut cx, a.kind == "cover");
        self.sva.cur_clock = prev;
        let prop = prop?;
        let start = self.sva_starts(&mut cx, &starts, l)?;
        // sampled value functions in the action blocks use the clock of
        // the assertion (16.9.3): its (first) leading clock
        let prev = self.sva.cur_clock.replace(starts[0]);
        self.sva.in_action = true;
        let actions = (|| -> R<_> {
            let pass = match &a.pass {
                Some(s) => Some(self.sva_action(sc, s)?),
                None => None,
            };
            let fail = match &a.fail {
                Some(s) => Some(self.sva_action(sc, s)?),
                None => None,
            };
            Ok((pass, fail))
        })();
        self.sva.cur_clock = prev;
        self.sva.in_action = false;
        let (pass, fail) = actions?;
        let hist = self.sva_take_hist(h0, &mut cx);
        Self::sva_mc_hist(&cx, &hist, l)?;
        let name = match &a.label {
            Some(n) => hname(sc, n),
            None => hname(sc, &format!("{}@{}", a.kind, l.line)),
        };
        let kind = match a.kind {
            "assert" => AKind::Assert,
            "assume" => AKind::Assume,
            _ => AKind::Cover,
        };
        self.d.sva.asserts.push(AssertDef {
            kind,
            name,
            loc: l,
            scope: Rc::from(path.as_str()),
            clocks: cx.clocks,
            start,
            leaf_clk: cx.leaf_clk,
            disable,
            prop,
            leaves: cx.leaves,
            pass,
            fail,
            procedural,
            done: None,
            proc_actions: false,
            end: None,
            pcond: None,
            locals: cx.locals,
            blocks: cx.blocks,
            calls: cx.calls,
            merges: cx.merges,
            hist,
        });
        Ok(self.d.sva.asserts.len() - 1)
    }

    /// the bits of the local clocks at whose ticks attempts start
    fn sva_starts(&mut self, cx: &mut Conv, starts: &[u32], l: Loc) -> R<u64> {
        let mut m = 0u64;
        for &c in starts {
            let i = cx.lc(c);
            if i < 64 {
                m |= 1 << i;
            }
        }
        if cx.clocks.len() > 64 {
            return err(l, "a sequence or property with more than 64 clocks: not supported");
        }
        Ok(m)
    }

    /// sampled value functions of local variables move at the ticks of the
    /// thread's clock: not defined for a thread of several clocks
    fn sva_mc_hist(cx: &Conv, hist: &[HistDef], l: Loc) -> R<()> {
        if cx.clocks.len() > 1 && !hist.is_empty() {
            return err(l, "sampled value functions of local variables in a multiply-clocked sequence or property are not supported");
        }
        Ok(())
    }

    /// An action block (16.14.1): a statement, which may wait. One with
    /// timing controls runs as a process of its own, started where the
    /// action block runs (`fork ... join_none`); that of an `expect`
    /// statement runs in the process that waits for it (see `sva_expect`).
    fn sva_action(&mut self, sc: &ScopeRef, s: &ast::Stmt) -> R<Stmt> {
        let st = self.stmt(sc, s)?;
        if !self.sva.in_expect && has_timing_f(&st, &self.d.funcs) {
            let mut f = Stmt::Fork(ForkKind::None, vec![st]);
            super::spawn_forks(&mut f, &mut self.d.fn_forks);
            return Ok(f);
        }
        Ok(st)
    }

    /// An event control on a named sequence (`@seq`, `@(seq(args))`): a term
    /// on a counter that the sequence's tracker increments at each match.
    /// `x` names an instance of a declared sequence (`s` or `s(args)`, not
    /// shadowed by a local declaration)
    fn seq_inst(&self, sc: &ScopeRef, x: &ast::Expr) -> Option<PExpr> {
        let path = sc.borrow().path.clone();
        let r = decl_ref(x)?;
        // not shadowed by a local declaration (`cb.s`: cb is a clocking block)
        if !r.0.contains('.') && lookup(sc, &r.0).is_some() {
            return None;
        }
        match self.find_decl(&path, &r.0) {
            Some(d) if d.is_seq => Some(PExpr::Inst(r.0.clone(), ref_args(&r).into_iter().map(|a| (None, a.map(PExpr::Bool))).collect(), x.loc)),
            _ => None,
        }
    }

    /// the tracker of a sequence instance and its match counter (incremented
    /// at each match, in the Observed region)
    fn seq_counter(&mut self, sc: &ScopeRef, inst: PExpr, l: Loc) -> R<(usize, VarId)> {
        let id = self.sva_tracker(sc, inst, l)? as usize;
        let v = match self.d.sva.asserts[id].done {
            Some(v) => v,
            None => {
                let tt = Rc::new(Ty::bits(32, false, true));
                // a static variable, also when first used in an automatic subroutine
                let saved = self.auto_locals.take();
                let v = self.make_var(sc, &format!("$seq_ev{}", id), &tt, vec![], false, l);
                self.auto_locals = saved;
                self.d.sva.asserts[id].done = Some(v);
                v
            }
        };
        Ok((id, v))
    }

    pub(super) fn sva_seq_event(&mut self, sc: &ScopeRef, x: &ast::Expr) -> R<Option<EvTerm>> {
        let inst = match self.seq_inst(sc, x) {
            Some(i) => i,
            None => return Ok(None),
        };
        let (_, v) = self.seq_counter(sc, inst, x.loc)?;
        let (e, _) = self.var_expr(v);
        Ok(Some(EvTerm { edge: Edge::Any, e, iff: None }))
    }

    /// `s.triggered` outside a sequence expression (procedural code, LRM
    /// 16.13.6): true from the Observed region of the time step in which the
    /// sequence matched to the end of that time step. The match counter is an
    /// operand so that `wait (s.triggered)` and continuous evaluations are
    /// sensitive to new matches. `.matched` is only legal in sequences.
    pub(super) fn sva_seq_member(&mut self, sc: &ScopeRef, b: &ast::Expr, f: &str, l: Loc) -> R<Option<Expr>> {
        if !matches!(f, "triggered" | "matched" | "ended") {
            return Ok(None);
        }
        let inst = match self.seq_inst(sc, b) {
            Some(i) => i,
            None => return Ok(None),
        };
        if f != "triggered" {
            return err(l, format!("sequence method {} can only be used in a sequence expression", f));
        }
        let (id, v) = self.seq_counter(sc, inst, l)?;
        let (cnt, _) = self.var_expr(v);
        // a variable changed when the triggered state ends, at the start of
        // the next time step: a continuous evaluation (`assign`,
        // `always_comb`) reading `s.triggered` sees it go false
        let e = match self.d.sva.asserts[id].end {
            Some(e) => e,
            None => {
                let tt = Rc::new(Ty::bits(32, false, true));
                let saved = self.auto_locals.take();
                let e = self.make_var(sc, &format!("$seq_end{}", id), &tt, vec![], false, l);
                self.auto_locals = saved;
                self.d.sva.asserts[id].end = Some(e);
                e
            }
        };
        let (ende, _) = self.var_expr(e);
        Ok(Some(Expr::new(EK::Sys("$__sva_triggered".into(), vec![Expr::int32(id as i64), cnt, ende]), 1, false)))
    }

    /// a sequence instance whose `.triggered` is read: tracked by its own runtime entry
    fn sva_tracker(&mut self, sc: &ScopeRef, inst: PExpr, l: Loc) -> R<u32> {
        let path = sc.borrow().path.clone();
        let key = format!("{}|{:?}", path, inst);
        if let Some(&id) = self.sva.trackers.get(&key) {
            return Ok(id);
        }
        let lv0 = self.sva.lv.len();
        let h0 = self.sva.hist.len();
        let p = self.sva_expand(sc, &inst, 0)?;
        let (mut clk, mut dis) = (None, None);
        let body = Self::split_top(p, &mut clk, &mut dis);
        if let Some(e) = &dis {
            if let Some(n) = self.reads_lv(e) {
                return err(e.loc, format!("disable iff cannot reference local variable {} (IEEE 1800-2017 16.12)", lv_user(&n)));
            }
        }
        // local variables of the assertion that reads `.triggered` passed as
        // arguments: their values where `.triggered` is read are used
        let own: HashSet<String> = self.sva.lv[lv0..].iter().map(|x| x.0.clone()).collect();
        let mut params = HashSet::new();
        lv_params(&body, &self.sva.lv_names, &own, &mut params);
        let (body, pcond) = if params.is_empty() { (body, None) } else { self.sva_param_body(sc, &body, &params, l)? };
        let inherited = self.default_clock(&path);
        let (clock, starts) = self.sva_lead(sc, clk, &body, inherited, l, "sequence")?;
        let mut cx = self.conv_ctx(clock, lv0);
        if !cx.locals.is_empty() {
            self.lv_flow(sc, &body, &Flow2::default(), &cx, true)?;
        }
        let prev = std::mem::replace(&mut self.sva.cur_clock, (clock != AMB).then_some(clock));
        let s = self.conv_s(sc, &body, &mut cx);
        self.sva.cur_clock = prev;
        let s = match s?.0 {
            Some(s) => s,
            None => return err(l, "a sequence with only empty matches cannot be tracked"),
        };
        let start = self.sva_starts(&mut cx, &starts, l)?;
        let hist = self.sva_take_hist(h0, &mut cx);
        Self::sva_mc_hist(&cx, &hist, l)?;
        let id = self.d.sva.asserts.len() as u32;
        self.d.sva.asserts.push(AssertDef {
            kind: AKind::Track,
            name: hname(sc, "__sva_track"),
            loc: l,
            scope: Rc::from(path.as_str()),
            clocks: cx.clocks,
            start,
            leaf_clk: cx.leaf_clk,
            disable: None,
            prop: PropE::Seq(s, false),
            leaves: cx.leaves,
            pass: None,
            fail: None,
            procedural: false,
            done: None,
            proc_actions: false,
            end: None,
            pcond,
            locals: cx.locals,
            blocks: cx.blocks,
            calls: cx.calls,
            merges: cx.merges,
            hist,
        });
        self.sva.trackers.insert(key, id);
        Ok(id)
    }

    /// The body of a tracked sequence some of whose arguments read local
    /// variables of the assertion that uses its `.triggered` (`params`): a
    /// match ending now counts for a thread of that assertion if the
    /// boolean expressions that read them hold with the thread's values.
    /// Those expressions are evaluated when `.triggered` is read: at the
    /// tick where the sequence reaches one, it holds for now, and the
    /// values of its maximal subexpressions without the parameters are
    /// kept in local variables of the sequence's thread, with a flag that
    /// the expression was reached; the result is the condition the
    /// matched threads are checked against. Each such expression can be
    /// reached at most once by a thread (not in a repetition, first_match
    /// or the left operand of throughout).
    fn sva_param_body(&mut self, sc: &ScopeRef, p: &PExpr, params: &HashSet<String>, l: Loc) -> R<(PExpr, Option<Expr>)> {
        let mut conds = Vec::new();
        let body = self.param_rewrite(sc, p, params, false, &mut conds)?;
        if conds.is_empty() {
            return Ok((body, None));
        }
        let mut all: Option<ast::Expr> = None;
        for c in conds {
            all = Some(match all {
                None => c,
                Some(a) => ast::mk(AK::Binop("&&", Box::new(a), Box::new(c)), l),
            });
        }
        let c = self_det(self.expr(sc, &all.unwrap())?);
        Ok((body, Some(c)))
    }

    fn param_rewrite(&mut self, sc: &ScopeRef, p: &PExpr, params: &HashSet<String>, looped: bool, conds: &mut Vec<ast::Expr>) -> R<PExpr> {
        fn unsup<T>(l: Loc, what: &str) -> R<T> {
            err(l, format!("local variable argument of a sequence whose triggered/matched is used, read {}: not supported", what))
        }
        let has = |e: &ast::Expr| {
            let mut ids = Vec::new();
            ast_ids(e, &mut ids);
            ids.iter().any(|n| params.contains(n))
        };
        let items_ok = |list: &[ast::Stmt]| -> R<()> {
            for it in list {
                let (r, _) = item_rw(it, &HashSet::new());
                if r.iter().any(|n| params.contains(n)) {
                    return unsup(it.loc, "in a match item");
                }
            }
            Ok(())
        };
        let bx = |el: &mut Elab, x: &PExpr, lp: bool, conds: &mut Vec<ast::Expr>| -> R<Box<PExpr>> { Ok(Box::new(el.param_rewrite(sc, x, params, lp, conds)?)) };
        Ok(match p {
            PExpr::Bool(e) if has(e) => {
                if looped {
                    return unsup(e.loc, "in an expression a thread can reach more than once (repetition, first_match, throughout)");
                }
                let mut caps: Vec<(String, ast::Expr)> = Vec::new();
                let base = self.sva.lv_count;
                let mut bad: Option<Loc> = None;
                let cond = map_ast(e, &mut |x| {
                    let mut ids = Vec::new();
                    ast_ids(x, &mut ids);
                    if ids.iter().any(|n| params.contains(n)) {
                        match &x.k {
                            AK::SysCall(n, _) if matches!(n.as_str(), "$past" | "$rose" | "$fell" | "$stable" | "$changed") => bad = Some(x.loc),
                            AK::Member(_, m) if matches!(m.as_str(), "triggered" | "matched" | "ended") => bad = Some(x.loc),
                            _ => {}
                        }
                        return Ok(None);
                    }
                    match &x.k {
                        AK::Num(_) | AK::Str(_) => Ok(Some(x.clone())),
                        // operators: their operands are captured, so that
                        // context-determined widths are kept
                        AK::Binop(..) | AK::Unop(..) | AK::Cond(..) | AK::Inside(..) | AK::ValRange(..) => Ok(None),
                        _ => {
                            let name = format!("cap$lv{}", base + caps.len() as u32 + 1);
                            caps.push((name.clone(), x.clone()));
                            Ok(Some(ast::mk(AK::Id(name), x.loc)))
                        }
                    }
                })?;
                if let Some(bl) = bad {
                    return unsup(bl, "by a sampled value function or a sequence method");
                }
                self.sva.lv_count += caps.len() as u32;
                let mut items = Vec::new();
                let id = |n: &str| ast::mk(AK::Id(n.to_string()), e.loc);
                for (name, x) in &caps {
                    let (t, ud) = match self.sva_agg_ty(sc, x)? {
                        Some(t) => t,
                        None => {
                            let (xe, t) = self.select_or_expr(sc, x)?;
                            if t.w == xe.w && t.cont.is_none() && t.un.is_empty() && t.cls.is_none() {
                                (t, vec![])
                            } else {
                                (Rc::new(Ty::bits(xe.w.max(1), xe.s, false)), vec![])
                            }
                        }
                    };
                    self.sva_local_var(sc, name, &t, ud, e.loc)?;
                    items.push(ast::Stmt { s: SK::Assign(id(name), x.clone(), false, None), loc: e.loc });
                }
                self.sva.lv_count += 1;
                let flag = format!("reached$lv{}", self.sva.lv_count);
                self.sva_local_var(sc, &flag, &Rc::new(Ty::bits(1, false, true)), vec![], e.loc)?;
                items.push(ast::Stmt { s: SK::Assign(id(&flag), num(1, e.loc), false, None), loc: e.loc });
                conds.push(ast::mk(AK::Binop("||", Box::new(ast::mk(AK::Unop("!", Box::new(id(&flag))), e.loc)), Box::new(cond)), e.loc));
                PExpr::Match(Box::new(PExpr::Bool(num(1, e.loc))), items)
            }
            PExpr::Bool(_) | PExpr::Inst(..) => p.clone(),
            PExpr::Clocked(ev, x) => {
                if let EventSpec::Events(t) = ev {
                    if let Some((_, e, _)) = t.iter().find(|(_, e, i)| has(e) || i.as_ref().is_some_and(has)) {
                        return unsup(e.loc, "in a clocking event");
                    }
                }
                PExpr::Clocked(ev.clone(), bx(self, x, looped, conds)?)
            }
            PExpr::DisableIff(e, x) => {
                if has(e) {
                    return unsup(e.loc, "in disable iff");
                }
                PExpr::DisableIff(e.clone(), bx(self, x, looped, conds)?)
            }
            PExpr::Delay(lh, r, x) => {
                let lh = match lh {
                    Some(a) => Some(bx(self, a, looped, conds)?),
                    None => None,
                };
                PExpr::Delay(lh, r.clone(), bx(self, x, looped, conds)?)
            }
            PExpr::Rep(x, k, r) => PExpr::Rep(bx(self, x, true, conds)?, *k, r.clone()),
            PExpr::Bin("throughout", a, b) => PExpr::Bin("throughout", bx(self, a, true, conds)?, bx(self, b, looped, conds)?),
            PExpr::Bin("within", a, b) => {
                // a within b: a starts at any tick of b, but once per thread
                PExpr::Bin("within", bx(self, a, looped, conds)?, bx(self, b, looped, conds)?)
            }
            PExpr::Bin(o, a, b) => PExpr::Bin(o, bx(self, a, looped, conds)?, bx(self, b, looped, conds)?),
            PExpr::Un("first_match", a) => PExpr::Un("first_match", bx(self, a, true, conds)?),
            PExpr::Un(o, a) => PExpr::Un(o, bx(self, a, looped, conds)?),
            PExpr::Ranged(o, r, a) => PExpr::Ranged(o, r.clone(), bx(self, a, looped, conds)?),
            PExpr::If(c, t, e) => {
                if has(c) {
                    return unsup(c.loc, "in an if condition");
                }
                let e = match e {
                    Some(e) => Some(bx(self, e, looped, conds)?),
                    None => None,
                };
                PExpr::If(c.clone(), bx(self, t, looped, conds)?, e)
            }
            PExpr::Abort(o, c, a) => {
                if has(c) {
                    return unsup(c.loc, "in an abort condition");
                }
                PExpr::Abort(o, c.clone(), bx(self, a, looped, conds)?)
            }
            PExpr::Match(a, items) => {
                items_ok(items)?;
                PExpr::Match(bx(self, a, looped, conds)?, items.clone())
            }
            PExpr::Init(items, a) => {
                items_ok(items)?;
                PExpr::Init(items.clone(), bx(self, a, looped, conds)?)
            }
        })
    }

    /// a local variable of a sequence with the given name and type
    fn sva_local_var(&mut self, sc: &ScopeRef, name: &str, t: &Rc<Ty>, udims: Vec<(i64, i64)>, l: Loc) -> R<VarId> {
        let (sa, ss) = (self.auto_locals.take(), self.static_autos.take());
        let v = self.make_var(sc, name, t, udims, false, l);
        (self.auto_locals, self.static_autos) = (sa, ss);
        self.declare(sc, name, Sym::Var(v), l)?;
        self.sva.lv.push((name.to_string(), v));
        self.sva.lv_names.insert(name.to_string());
        Ok(v)
    }

    /// a boolean leaf, evaluated at the ticks of the clock that flows to it
    fn leaf(&mut self, sc: &ScopeRef, e: &ast::Expr, cx: &mut Conv) -> R<u32> {
        let c = self.cur_lc(cx, e.loc, "a boolean expression")?;
        self.leaf_at(sc, e, cx, c)
    }

    /// a boolean leaf of local clock c
    fn leaf_at(&mut self, sc: &ScopeRef, e: &ast::Expr, cx: &mut Conv, c: u32) -> R<u32> {
        let path = sc.borrow().path.clone();
        let gclk = cx.clocks.get(c as usize).copied();
        // seq.triggered / seq.ended / seq(args).triggered; seq.matched
        // (16.13.5): a match since the previous tick of the clock here
        let e = map_ast(e, &mut |x| {
            if let AK::Member(b, m) = &x.k {
                if matches!(m.as_str(), "triggered" | "ended" | "matched") {
                    let inst = match decl_ref(b) {
                        Some(r) if self.find_decl(&path, &r.0).is_some() => Some(PExpr::Inst(r.0.clone(), ref_args(&r).into_iter().map(|a| (None, a.map(PExpr::Bool))).collect(), x.loc)),
                        _ => None,
                    };
                    if let Some(inst) = inst {
                        let id = self.sva_tracker(sc, inst, x.loc)?;
                        let p = self.d.sva.asserts[id as usize].pcond.is_some();
                        let mut args = vec![Some(num(id as i64, x.loc))];
                        let f = match (m.as_str(), gclk) {
                            ("matched", Some(g)) => {
                                args.push(Some(num(g as i64, x.loc)));
                                if p { "$__sva_pmatched" } else { "$__sva_matched" }
                            }
                            _ if p => "$__sva_ptrig",
                            _ => "$__sva_triggered",
                        };
                        return Ok(Some(ast::mk(AK::SysCall(f.into(), args), x.loc)));
                    }
                }
            }
            Ok(None)
        })?;
        // sampled value functions use the clock of the leaf (16.9.3)
        let prev = std::mem::replace(&mut self.sva.cur_clock, gclk);
        let x = self.sva_pre(sc, &e).and_then(|e| self.expr(sc, &e));
        self.sva.cur_clock = prev;
        let x = x?;
        let x = if x.real { x } else { self_det(x) };
        let key = format!("{}|{:?}", c, x);
        if let Some(&i) = cx.keys.get(&key) {
            return Ok(i);
        }
        let i = cx.leaves.len() as u32;
        cx.leaves.push(x);
        cx.leaf_clk.push(c);
        cx.keys.insert(key, i);
        Ok(i)
    }

    fn range(&mut self, sc: &ScopeRef, r: &PRange) -> R<(u32, u32)> {
        let lo = self.const_int(sc, &r.lo)?;
        let hi = match &r.hi {
            RangeHi::Same => lo,
            RangeHi::Val(e) => self.const_int(sc, e)?,
            RangeHi::Inf => INF as i64,
        };
        if lo < 0 || hi < lo || (hi != INF as i64 && hi >= INF as i64) {
            return err(r.lo.loc, "bad range");
        }
        Ok((lo as u32, hi as u32))
    }

    /// the local clock that flows to a construct that needs one
    fn cur_lc(&self, cx: &mut Conv, l: Loc, what: &str) -> R<u32> {
        if cx.clock == AMB {
            return err(l, format!("{} has no unique clock: give it a clocking event (IEEE 1800-2017 16.13.3)", what));
        }
        Ok(cx.lc(cx.clock))
    }

    /// The semantic leading clocks of a sequence or property (16.16.1):
    /// clock ids, None for the clock that flows into it
    fn leading(&mut self, sc: &ScopeRef, p: &PExpr, out: &mut Vec<Option<u32>>) -> R<()> {
        match p {
            PExpr::Clocked(ev, x) => {
                let c = self.sva_clock_id(sc, ev, find_loc(x))?;
                out.push(Some(c));
            }
            PExpr::DisableIff(_, x) | PExpr::Rep(x, ..) | PExpr::Match(x, _) | PExpr::Init(_, x) => self.leading(sc, x, out)?,
            PExpr::Un(_, x) => self.leading(sc, x, out)?,
            PExpr::Delay(Some(x), ..) => self.leading(sc, x, out)?,
            PExpr::Abort(op, _, x) => {
                if op.starts_with("sync_") {
                    out.push(None);
                }
                self.leading(sc, x, out)?
            }
            PExpr::Bin("|->" | "|=>" | "#-#" | "#=#", a, _) => self.leading(sc, a, out)?,
            PExpr::Bin("until" | "s_until" | "until_with" | "s_until_with", ..) => out.push(None),
            PExpr::Bin(_, a, b) => {
                self.leading(sc, a, out)?;
                self.leading(sc, b, out)?;
            }
            PExpr::Bool(_) | PExpr::Inst(..) | PExpr::Delay(None, ..) | PExpr::Ranged(..) | PExpr::If(..) => out.push(None),
        }
        Ok(())
    }

    /// The clock that flows into a property or sequence and the clocks at
    /// whose ticks its evaluation attempts start: an explicit leading
    /// clocking event; otherwise its semantic leading clocks (16.16.1), the
    /// clock that flows into it (`inherited`, from the procedural context
    /// or the default clocking) standing for unclocked parts. With several
    /// leading clocks and no unclocked part, an attempt starts at each tick
    /// of any of them (no unique clock flows in).
    fn sva_lead(&mut self, sc: &ScopeRef, explicit: Option<EventSpec>, body: &PExpr, inherited: Option<EventSpec>, l: Loc, what: &str) -> R<(u32, Vec<u32>)> {
        if let Some(ev) = explicit {
            let c = self.sva_clock_id(sc, &ev, l)?;
            return Ok((c, vec![c]));
        }
        let mut lead = Vec::new();
        self.leading(sc, body, &mut lead)?;
        if lead.is_empty() || lead.contains(&None) {
            // without a clock from the context, the first clocking event of
            // the property clocks its unclocked leading part (as in
            // `req |-> s` with a clocked sequence s; the LRM requires a
            // clock from the context, tools commonly take this one)
            let mut first = Vec::new();
            self.seq_clocks(sc, body, &mut first)?;
            if inherited.is_none() {
                if let Some(&c) = first.first() {
                    return Ok((c, vec![c]));
                }
            }
            return match inherited {
                Some(ev) => {
                    let c = self.sva_clock_id(sc, &ev, l)?;
                    Ok((c, vec![c]))
                }
                None => err(l, format!("{} without a clock (no clocking event and no default clocking)", what)),
            };
        }
        let mut uniq = Vec::new();
        for c in lead.into_iter().flatten() {
            if !uniq.contains(&c) {
                uniq.push(c);
            }
        }
        Ok((if uniq.len() == 1 { uniq[0] } else { AMB }, uniq))
    }

    /// The clock ids of the clocking events inside a sequence
    fn seq_clocks(&mut self, sc: &ScopeRef, p: &PExpr, out: &mut Vec<u32>) -> R<()> {
        match p {
            PExpr::Clocked(ev, x) => {
                let c = self.sva_clock_id(sc, ev, find_loc(x))?;
                out.push(c);
                self.seq_clocks(sc, x, out)
            }
            PExpr::Bool(_) | PExpr::Inst(..) => Ok(()),
            PExpr::DisableIff(_, x) | PExpr::Abort(_, _, x) | PExpr::Rep(x, ..) | PExpr::Un(_, x) | PExpr::Ranged(_, _, x) | PExpr::Match(x, _) | PExpr::Init(_, x) | PExpr::Delay(None, _, x) => self.seq_clocks(sc, x, out),
            PExpr::Delay(Some(a), _, b) | PExpr::Bin(_, a, b) => {
                self.seq_clocks(sc, a, out)?;
                self.seq_clocks(sc, b, out)
            }
            PExpr::If(_, t, e) => {
                self.seq_clocks(sc, t, out)?;
                match e {
                    Some(e) => self.seq_clocks(sc, e, out),
                    None => Ok(()),
                }
            }
        }
    }

    /// Differently clocked operands can only be joined by `##1` / `##0`
    /// (16.13.1): the operands of other sequence operators must all have
    /// one clock (the one that flows into them where they have no
    /// clocking event of their own)
    fn single_clocked(&mut self, sc: &ScopeRef, ops: &[&PExpr], cx: &Conv, op: &str) -> R<()> {
        let mut cs = Vec::new();
        for p in ops {
            self.seq_clocks(sc, p, &mut cs)?;
            let mut lead = Vec::new();
            self.leading(sc, p, &mut lead)?;
            if lead.contains(&None) {
                cs.push(cx.clock);
            }
        }
        if cs.iter().any(|&c| c != cs[0]) {
            return err(find_loc(ops[0]), format!("the operands of sequence operator '{}' must have the same clock (only ##1 and ##0 join differently clocked sequences, IEEE 1800-2017 16.13.1)", op));
        }
        Ok(())
    }

    fn conv_s(&mut self, sc: &ScopeRef, p: &PExpr, cx: &mut Conv) -> SR {
        let one = |l: Loc| PExpr::Bool(num(1, l));
        Ok(match p {
            PExpr::Bool(e) => {
                if let AK::Num(n) = &e.k {
                    if n.b == num_bigint::BigUint::from(0u32) && n.a != num_bigint::BigUint::from(0u32) {
                        return Ok((Some(SeqE::True(self.cur_lc(cx, e.loc, "a boolean expression")?)), false));
                    }
                }
                (Some(SeqE::Bool(self.leaf(sc, e, cx)?)), false)
            }
            PExpr::Inst(n, _, l) => return err(*l, format!("unknown sequence {}", n)),
            PExpr::Clocked(ev, x) => {
                // the clock flows on to the right, also out of parentheses
                // (16.13.3)
                cx.clock = self.sva_clock_id(sc, ev, find_loc(x))?;
                self.conv_s(sc, x, cx)?
            }
            PExpr::DisableIff(e, _) => return err(e.loc, "disable iff is only allowed at the top of a property"),
            PExpr::Delay(lhs, r, rhs) => {
                let (lo, hi) = self.range(sc, r)?;
                let a = match lhs {
                    Some(x) => self.conv_s(sc, x, cx)?,
                    None => (Some(SeqE::True(self.cur_lc(cx, r.lo.loc, "a cycle delay")?)), false),
                };
                // the clock of the delay: the one that flows to it
                let c_op = cx.clock;
                let mut lead = Vec::new();
                self.leading(sc, rhs, &mut lead)?;
                if lead.iter().any(|c| matches!(c, Some(c) if *c != c_op)) && !(lo == hi && lo <= 1) {
                    return err(r.lo.loc, "differently clocked sequences can only be joined by ##1 or ##0 (IEEE 1800-2017 16.13.1)");
                }
                let b = self.conv_s(sc, rhs, cx)?;
                let c = if c_op != AMB {
                    cx.lc(c_op)
                } else if hi > 1 || a.1 || b.1 {
                    return err(r.lo.loc, "a cycle delay has no unique clock: give it a clocking event (IEEE 1800-2017 16.13.3)");
                } else {
                    0
                };
                concat(a, lo, hi, b, c)
            }
            PExpr::Rep(x, RepKind::Consec, r) => {
                self.single_clocked(sc, &[x], cx, "[*]")?;
                let (lo, hi) = self.range(sc, r)?;
                let (n, e) = self.conv_s(sc, x, cx)?;
                match n {
                    Some(n) if hi > 0 => (Some(SeqE::Rep(Box::new(n), lo.max(1), hi)), lo == 0 || e),
                    _ => (None, true),
                }
            }
            PExpr::Rep(x, RepKind::Goto, r) => {
                // b[->r] = (!b[*0:$] ##1 b)[*r]
                let b = match &**x {
                    PExpr::Bool(b) => b.clone(),
                    _ => return err(r.lo.loc, "goto repetition needs a boolean operand"),
                };
                let l = b.loc;
                let inner = PExpr::Delay(Some(Box::new(PExpr::Rep(Box::new(PExpr::Bool(not_e(&b))), RepKind::Consec, rng(0, None, l)))), rng(1, Some(1), l), x.clone());
                self.conv_s(sc, &PExpr::Rep(Box::new(inner), RepKind::Consec, r.clone()), cx)?
            }
            PExpr::Rep(x, RepKind::NonConsec, r) => {
                // b[=r] = b[->r] ##1 !b[*0:$]
                let b = match &**x {
                    PExpr::Bool(b) => b.clone(),
                    _ => return err(r.lo.loc, "non-consecutive repetition needs a boolean operand"),
                };
                let l = b.loc;
                let goto = PExpr::Rep(x.clone(), RepKind::Goto, r.clone());
                let tail = PExpr::Rep(Box::new(PExpr::Bool(not_e(&b))), RepKind::Consec, rng(0, None, l));
                self.conv_s(sc, &PExpr::Delay(Some(Box::new(goto)), rng(1, Some(1), l), Box::new(tail)), cx)?
            }
            PExpr::Bin("and", a, b) => {
                self.single_clocked(sc, &[a, b], cx, "and")?;
                let mid = self.lv_merge(sc, a, b, cx)?;
                let (na, ea) = self.conv_s(sc, a, cx)?;
                let (nb, eb) = self.conv_s(sc, b, cx)?;
                let mut alts = Vec::new();
                if let (Some(x), Some(y)) = (&na, &nb) {
                    alts.push(SeqE::And(Box::new(x.clone()), Box::new(y.clone()), mid));
                }
                if ea {
                    alts.extend(nb.clone());
                }
                if eb {
                    alts.extend(na.clone());
                }
                (or_of(alts), ea && eb)
            }
            PExpr::Bin("or", a, b) => {
                self.single_clocked(sc, &[a, b], cx, "or")?;
                let (na, ea) = self.conv_s(sc, a, cx)?;
                let (nb, eb) = self.conv_s(sc, b, cx)?;
                (or_of(na.into_iter().chain(nb).collect()), ea || eb)
            }
            PExpr::Bin("intersect", a, b) => {
                self.single_clocked(sc, &[a, b], cx, "intersect")?;
                let mid = self.lv_merge(sc, a, b, cx)?;
                let (na, ea) = self.conv_s(sc, a, cx)?;
                let (nb, eb) = self.conv_s(sc, b, cx)?;
                let n = match (na, nb) {
                    (Some(x), Some(y)) => Some(SeqE::Inter(Box::new(x), Box::new(y), mid)),
                    _ => None,
                };
                (n, ea && eb)
            }
            PExpr::Bin("within", a, b) => {
                self.single_clocked(sc, &[a, b], cx, "within")?;
                // a within b = (1[*0:$] ##1 a ##1 1[*0:$]) intersect b
                let l = find_loc(a);
                let any = || Box::new(PExpr::Rep(Box::new(one(l)), RepKind::Consec, rng(0, None, l)));
                let left = PExpr::Delay(Some(any()), rng(1, Some(1), l), a.clone());
                let full = PExpr::Delay(Some(Box::new(left)), rng(1, Some(1), l), any());
                self.conv_s(sc, &PExpr::Bin("intersect", Box::new(full), b.clone()), cx)?
            }
            PExpr::Bin("throughout", a, b) => {
                let e = match &**a {
                    PExpr::Bool(e) => e,
                    _ => return err(find_loc(a), "the left operand of throughout must be a boolean expression"),
                };
                self.single_clocked(sc, &[b], cx, "throughout")?;
                let leaf = self.leaf(sc, e, cx)?;
                let (n, nb) = self.conv_s(sc, b, cx)?;
                (n.map(|n| SeqE::Thru(leaf, Box::new(n))), nb)
            }
            PExpr::Un("first_match", a) => {
                self.single_clocked(sc, &[a], cx, "first_match")?;
                let (n, e) = self.conv_s(sc, a, cx)?;
                if e {
                    (None, true)
                } else {
                    (n.map(|n| SeqE::First(Box::new(n))), false)
                }
            }
            PExpr::Match(a, items) => {
                // `(R, items)` is `R ##0 (1, items)` (Annex F.3.3): the items
                // run at the last tick of each nonempty match; an empty match
                // of R has no last tick, and `empty ##0 s` does not match
                // (16.9.2.1), so it is dropped
                let (n, _) = self.conv_s(sc, a, cx)?;
                let blk = self.sva_block(sc, items, cx)?;
                (n.map(|n| SeqE::Match(Box::new(n), blk)), false)
            }
            PExpr::Init(items, a) => {
                let blk = self.sva_block(sc, items, cx)?;
                let (n, e) = self.conv_s(sc, a, cx)?;
                (n.map(|n| SeqE::Init(blk, Box::new(n))), e)
            }
            PExpr::Bin(op, a, _) | PExpr::Un(op, a) | PExpr::Ranged(op, _, a) => return err(find_loc(a), format!("property operator '{}' used in a sequence", op)),
            PExpr::If(c, ..) => return err(c.loc, "property if/else used in a sequence"),
            PExpr::Abort(op, c, _) => return err(c.loc, format!("property operator '{}' used in a sequence", op)),
        })
    }

    fn conv_seq_prop(&mut self, sc: &ScopeRef, p: &PExpr, cx: &mut Conv, strong: bool) -> R<SeqE> {
        let _ = strong;
        match self.conv_s(sc, p, cx)? {
            (Some(s), _) => Ok(s),
            // no match at all (match items on an empty match only)
            (None, false) => Ok(SeqE::Bool(self.leaf(sc, &num(0, find_loc(p)), cx)?)),
            (None, true) => err(find_loc(p), "a sequence that only matches empty cannot be used here"),
        }
    }

    /// the operands of a branching operator: the clock that flows in goes
    /// to each of them (16.13.3)
    fn conv_branch(&mut self, sc: &ScopeRef, a: &PExpr, b: &PExpr, cx: &mut Conv, cover: bool) -> R<(Box<PropE>, Box<PropE>)> {
        let cin = cx.clock;
        let x = Box::new(self.conv_p(sc, a, cx, cover)?);
        let ca = std::mem::replace(&mut cx.clock, cin);
        let y = Box::new(self.conv_p(sc, b, cx, cover)?);
        if cx.clock != ca {
            cx.clock = AMB;
        }
        Ok((x, y))
    }

    fn conv_p(&mut self, sc: &ScopeRef, p: &PExpr, cx: &mut Conv, cover: bool) -> R<PropE> {
        Ok(match p {
            PExpr::Clocked(ev, x) => {
                cx.clock = self.sva_clock_id(sc, ev, find_loc(x))?;
                self.conv_p(sc, x, cx, cover)?
            }
            PExpr::DisableIff(e, _) => return err(e.loc, "disable iff is only allowed at the top of a property"),
            PExpr::Un("not", a) => PropE::Not(Box::new(self.conv_p(sc, a, cx, cover)?)),
            PExpr::Un(op @ ("strong" | "weak"), a) => PropE::Seq(self.conv_seq_prop(sc, a, cx, true)?, *op == "strong"),
            PExpr::Bin(op @ ("and" | "or"), a, b) => {
                let (x, y) = self.conv_branch(sc, a, b, cx, cover)?;
                if *op == "and" {
                    PropE::And(x, y)
                } else {
                    PropE::Or(x, y)
                }
            }
            PExpr::Bin(op @ ("|->" | "|=>" | "#-#" | "#=#"), a, b) => {
                let s = self.conv_seq_prop(sc, a, cx, false)?;
                let ov = *op == "|->" || *op == "#-#";
                if op.starts_with('#') {
                    // followed-by: s #-# p = not (s |-> not p)
                    let c = Box::new(self.conv_p(sc, b, cx, cover)?);
                    PropE::Not(Box::new(PropE::Imp(s, Box::new(PropE::Not(c)), ov)))
                } else {
                    PropE::Imp(s, Box::new(self.conv_p(sc, b, cx, cover)?), ov)
                }
            }
            PExpr::Bin(op @ ("until" | "s_until" | "until_with" | "s_until_with"), a, b) => {
                let c = self.cur_lc(cx, find_loc(a), op)?;
                let (x, y) = self.conv_branch(sc, a, b, cx, cover)?;
                PropE::Until(x, y, op.starts_with("s_"), op.ends_with("_with"), c)
            }
            PExpr::Bin("implies", a, b) => {
                let (x, y) = self.conv_branch(sc, a, b, cx, cover)?;
                PropE::Or(Box::new(PropE::Not(x)), y)
            }
            PExpr::Bin("iff", a, b) => {
                let (x, y) = self.conv_branch(sc, a, b, cx, cover)?;
                PropE::Or(Box::new(PropE::And(x.clone(), y.clone())), Box::new(PropE::And(Box::new(PropE::Not(x)), Box::new(PropE::Not(y)))))
            }
            PExpr::Ranged(op @ ("nexttime" | "s_nexttime"), r, a) => {
                let n = match r {
                    Some(r) => self.range(sc, r)?.0,
                    None => 1,
                };
                let c = self.cur_lc(cx, find_loc(a), op)?;
                PropE::Next(n, Box::new(self.conv_p(sc, a, cx, cover)?), *op == "s_nexttime", c)
            }
            PExpr::Ranged(op @ ("always" | "s_always"), r, a) => {
                let (lo, hi) = match r {
                    Some(r) => self.range(sc, r)?,
                    None => (0, INF),
                };
                if *op == "s_always" && (r.is_none() || hi == INF) {
                    return err(find_loc(a), "s_always needs a bounded range");
                }
                let c = self.cur_lc(cx, find_loc(a), op)?;
                PropE::Always(lo, hi, Box::new(self.conv_p(sc, a, cx, cover)?), *op == "s_always", c)
            }
            PExpr::Ranged(op @ ("eventually" | "s_eventually"), r, a) => {
                let (lo, hi) = match r {
                    Some(r) => self.range(sc, r)?,
                    None if *op == "s_eventually" => (0, INF),
                    None => return err(find_loc(a), "eventually needs a range (use s_eventually)"),
                };
                if *op == "eventually" && hi == INF {
                    return err(find_loc(a), "eventually needs a bounded range (use s_eventually)");
                }
                let c = self.cur_lc(cx, find_loc(a), op)?;
                PropE::Eventually(lo, hi, Box::new(self.conv_p(sc, a, cx, cover)?), *op == "s_eventually", c)
            }
            PExpr::Init(items, a) => {
                let blk = self.sva_block(sc, items, cx)?;
                PropE::Init(blk, Box::new(self.conv_p(sc, a, cx, cover)?))
            }
            PExpr::If(c, t, e) => {
                let leaf = self.leaf(sc, c, cx)?;
                let cin = cx.clock;
                let t = Box::new(self.conv_p(sc, t, cx, cover)?);
                let e = match e {
                    Some(e) => {
                        let ct = std::mem::replace(&mut cx.clock, cin);
                        let x = Box::new(self.conv_p(sc, e, cx, cover)?);
                        if cx.clock != ct {
                            cx.clock = AMB;
                        }
                        Some(x)
                    }
                    None => None,
                };
                PropE::If(leaf, t, e)
            }
            PExpr::Abort(op, c, a) => {
                // an asynchronous abort condition is checked at every time
                // step, whatever the clock
                let leaf = if op.starts_with("sync_") || cx.clock != AMB { self.leaf(sc, c, cx)? } else { self.leaf_at(sc, c, cx, 0)? };
                let a = Box::new(self.conv_p(sc, a, cx, cover)?);
                PropE::Abort(leaf, a, op.ends_with("accept_on"), op.starts_with("sync_"))
            }
            // sequences: weak in assert/assume, strong in cover
            _ => PropE::Seq(self.conv_seq_prop(sc, p, cx, cover)?, cover),
        })
    }

    // ------------------------------------------------------------ sampled value functions

    fn sva_proc_clock(&mut self, sc: &ScopeRef, name: &str, l: Loc) -> R<u32> {
        if let Some(c) = self.sva.cur_clock {
            return Ok(c);
        }
        let path = sc.borrow().path.clone();
        let ev = match self.sva.proc_ev.clone().or_else(|| self.default_clock(&path)) {
            Some(e) => e,
            None => return err(l, format!("{}: no clock (use it in a clocked always block or declare a default clocking)", name)),
        };
        self.sva_clock_id(sc, &ev, l)
    }

    pub(super) fn sva_sysfunc(&mut self, sc: &ScopeRef, l: Loc, name: &str, args: &[Option<ast::Expr>]) -> R<Expr> {
        if matches!(name, "$__sva_triggered" | "$__sva_ptrig" | "$__sva_matched" | "$__sva_pmatched") {
            let mut ids = Vec::new();
            for a in args.iter().flatten() {
                ids.push(Expr::int32(self.const_int(sc, a)?));
            }
            return Ok(Expr::new(EK::Sys(name.into(), ids), 1, false));
        }
        let arg0 = match args.first() {
            Some(Some(e)) => e,
            _ => return err(l, format!("{} needs an argument", name)),
        };
        if args.iter().flatten().any(|a| self.reads_lv(a).is_some()) {
            return self.sva_lv_sampler(sc, l, name, args);
        }
        let x = self.expr(sc, arg0)?;
        let x = if x.real { x } else { self_det(x) };
        if name == "$sampled" {
            // automatic variables have no sampled values: they are read as
            // they are (16.5.1), and so are the variables a checker declares
            // in its procedures, the further arguments here
            let mut reads = Vec::new();
            expr_reads(&x, &mut reads, &self.d);
            for a in args[1..].iter().flatten() {
                if let AK::Id(n) = &a.k {
                    if let Some(Sym::Var(v)) = lookup(sc, n) {
                        self.d.sva.current.push(v);
                    }
                }
            }
            for v in reads.iter().map(|s| s.var) {
                if self.d.vars[v as usize].automatic && !self.d.sva.current.contains(&v) {
                    self.d.sva.current.push(v);
                }
            }
            self.d.sva.extra_sampled.push(x.clone());
            let (w, s, real) = (x.w, x.s, x.real);
            let mut r = Expr::new(EK::Sys("$__sva_sampled".into(), vec![x]), w, s);
            r.real = real;
            return Ok(r);
        }
        // explicit clocking event: last argument (4th of $past, 2nd of the others)
        let mut args = args.to_vec();
        let explicit = match args.last() {
            Some(Some(e)) if args.len() > 1 => event_arg(e),
            _ => None,
        };
        if explicit.is_some() {
            args.pop();
        }
        let (depth, gate) = if name == "$past" {
            let n = match args.get(1) {
                Some(Some(e)) => self.const_int(sc, e)?,
                _ => 1,
            };
            if n < 1 {
                return err(l, "$past: the number of ticks must be at least 1");
            }
            let gate = match args.get(2) {
                Some(Some(g)) => Some(self_det(self.expr(sc, g)?)),
                _ => None,
            };
            if args.len() > 3 {
                return err(l, "$past: too many arguments");
            }
            (n as u32, gate)
        } else {
            if args.len() > 1 {
                return err(l, format!("{}: too many arguments", name));
            }
            (1, None)
        };
        // in an action block one more sample is in the history
        let shifted = self.sva.in_action && explicit.is_none();
        let depth = match (shifted, name) {
            (false, _) => depth,
            (true, "$past") => depth + 1,
            (true, _) => 2,
        };
        let clock = match explicit {
            Some(ev) => self.sva_clock_id(sc, &ev, l)?,
            None => self.sva_proc_clock(sc, name, l)?,
        };
        let key = format!("{}|{:?}|{:?}", clock, x, gate);
        let id = match self.sva.samplers.get(&key) {
            Some(&i) => {
                let s = &mut self.d.sva.samplers[i];
                s.depth = s.depth.max(depth);
                i
            }
            None => {
                let i = self.d.sva.samplers.len();
                self.d.sva.samplers.push(SamplerDef { clock, e: x.clone(), depth, gate });
                self.sva.samplers.insert(key, i);
                i
            }
        };
        Ok(match name {
            "$past" => {
                let mut r = Expr::new(EK::Sys("$__sva_past".into(), vec![Expr::int32(id as i64), Expr::int32(depth as i64)]), x.w, x.s);
                r.real = x.real;
                r
            }
            _ => Expr::new(EK::Sys(format!("$__sva_{}", &name[1..]), vec![Expr::int32(id as i64), Expr::int32(shifted as i64)]), 1, false),
        })
    }

    /// A sampled value function whose arguments read local variables
    /// (16.10): the history of the expression is kept by each thread in
    /// hidden local variables (see `sva::HistDef`), at the ticks of the
    /// clock of the assertion or of the function's own clocking event.
    fn sva_lv_sampler(&mut self, sc: &ScopeRef, l: Loc, name: &str, args: &[Option<ast::Expr>]) -> R<Expr> {
        if name == "$sampled" {
            // the sampled value of a local variable is its current value (16.5.1)
            let x = self.expr(sc, args[0].as_ref().unwrap())?;
            return Ok(if x.real { x } else { self_det(x) });
        }
        match self.sva_lv_hist(sc, l, name, args)? {
            Ok(x) => Ok(x),
            Err(slot) => {
                // $past of a whole unpacked array: only as an operand that
                // takes arrays (rewritten before elaboration, see `sva_pre`)
                let (x, _) = self.var_expr(slot);
                Ok(x)
            }
        }
    }

    /// the user's name of the first local variable an argument list reads
    fn lv_arg_name(&self, args: &[Option<ast::Expr>]) -> String {
        let mut ids = Vec::new();
        for a in args.iter().flatten() {
            ast_ids(a, &mut ids);
        }
        ids.into_iter().find(|n| self.sva.lv_names.contains(n)).map(|n| lv_user(&n).to_string()).unwrap_or_default()
    }

    /// The history of a sampled value function of local variables: the
    /// function's value, or for `$past` of a whole unpacked array, the
    /// history variable holding it
    fn sva_lv_hist(&mut self, sc: &ScopeRef, l: Loc, name: &str, args: &[Option<ast::Expr>]) -> R<Result<Expr, VarId>> {
        let lvs = |el: &Elab, e: &ast::Expr| -> Vec<String> {
            let mut ids = Vec::new();
            ast_ids(e, &mut ids);
            ids.retain(|n| el.sva.lv_names.contains(n));
            ids
        };
        let n = self.lv_arg_name(args);
        let mut args = args.to_vec();
        // explicit clocking event: the history moves at its ticks
        let mut own = None;
        if args.len() > 1 {
            if let Some(ev) = args.last().cloned().flatten().as_ref().and_then(event_arg) {
                args.pop();
                let c = self.sva_clock_id(sc, &ev, l)?;
                if Some(c) != self.sva.cur_clock {
                    own = Some(c);
                }
            }
        }
        if self.sva.cur_clock.is_none() || self.sva.in_action {
            return err(l, format!("{} of local variable {} outside a sequence or property", name, n));
        }
        let arg0 = args[0].clone().unwrap();
        let (depth, gate) = if name == "$past" {
            let k = match args.get(1) {
                Some(Some(e)) => self.const_int(sc, e)?,
                _ => 1,
            };
            if k < 1 {
                return err(l, "$past: the number of ticks must be at least 1");
            }
            let gate = match args.get(2) {
                Some(Some(g)) => Some(self_det(self.expr(sc, g)?)),
                _ => None,
            };
            if args.len() > 3 {
                return err(l, "$past: too many arguments");
            }
            (k as u32, gate)
        } else {
            if args.len() > 1 {
                return err(l, format!("{}: too many arguments", name));
            }
            (1, None)
        };
        let mut reads: Vec<VarId> = Vec::new();
        for a in args.iter().flatten() {
            for nm in lvs(self, a) {
                if let Some((_, v)) = self.sva.lv.iter().find(|x| x.0 == nm) {
                    reads.push(*v);
                }
            }
        }
        // a whole unpacked array, a container or a class handle: compared
        // and copied by value (16.9.3)
        if let Some((t, ud)) = self.sva_agg_ty(sc, &arg0)? {
            if matches!(name, "$rose" | "$fell") {
                return err(l, format!("{}: the argument must be integral", name));
            }
            let mut slots = Vec::new();
            let mut names = Vec::new();
            for _ in 0..depth {
                let (v, nm) = self.sva_hidden_var(sc, &format!("{}$past", n), &t, ud.clone(), l)?;
                slots.push(v);
                names.push(nm);
            }
            let id = |nm: &str| ast::mk(AK::Id(nm.to_string()), l);
            let asg = |el: &mut Elab, lhs: &str, rhs: ast::Expr| el.stmt(sc, &ast::Stmt { s: SK::Assign(id(lhs), rhs, false, None), loc: l });
            let mut shift = Vec::new();
            for k in (1..names.len()).rev() {
                shift.push(asg(self, &names[k], id(&names[k - 1]))?);
            }
            shift.push(asg(self, &names[0], arg0.clone())?);
            let mut init = Vec::new();
            for nm in &names {
                init.push(asg(self, nm, arg0.clone())?);
            }
            let last = names.last().unwrap().clone();
            self.sva.hist.push(PendHist { e: Expr::int32(0), gate, slots: slots.clone(), reads, clock: own, agg: Some((Stmt::Block(None, shift), Stmt::Block(None, init))) });
            return Ok(match name {
                "$past" if !ud.is_empty() => Err(*slots.last().unwrap()),
                "$past" => Ok(self.var_expr(*slots.last().unwrap()).0),
                _ => {
                    let op = if name == "$stable" { "===" } else { "!==" };
                    Ok(self_det(self.expr(sc, &ast::mk(AK::Binop(op, Box::new(arg0), Box::new(id(&last))), l))?))
                }
            });
        }
        let x = self.expr(sc, &arg0)?;
        let x = if x.real { x } else { self_det(x) };
        let t = if x.real {
            self.resolve_type(sc, &ast::DataType { kind: TypeKind::Real, signed: None, packed: vec![], loc: l })?
        } else if super::is_str(&x) {
            self.resolve_type(sc, &ast::DataType { kind: TypeKind::String, signed: None, packed: vec![], loc: l })?
        } else {
            Rc::new(Ty::bits(x.w.max(1), x.s, false))
        };
        let mut slots = Vec::new();
        for _ in 0..depth {
            self.sva.lv_count += 1;
            let hn = format!("{}$past$lv{}", n, self.sva.lv_count);
            let (sa, ss) = (self.auto_locals.take(), self.static_autos.take());
            let v = self.make_var(sc, &hn, &t, vec![], false, l);
            (self.auto_locals, self.static_autos) = (sa, ss);
            slots.push(v);
        }
        let (prev, _) = self.var_expr(slots[depth as usize - 1]);
        self.sva.hist.push(PendHist { e: x.clone(), gate, slots, reads, clock: own, agg: None });
        Ok(Ok(match name {
            "$past" => {
                let mut r = prev;
                r.w = x.w;
                r.s = x.s;
                r
            }
            _ => Expr::new(EK::Sys(format!("$__sva_l{}", &name[1..]), vec![x, prev]), 1, false),
        }))
    }

    /// Rewrite `$past(a)` of a whole unpacked array `a` that is (or reads)
    /// a local variable into the name of its history variable, so that it
    /// can be the operand of an array comparison or assignment
    fn sva_pre(&mut self, sc: &ScopeRef, e: &ast::Expr) -> R<ast::Expr> {
        if self.sva.lv_names.is_empty() {
            return Ok(e.clone());
        }
        map_ast(e, &mut |x| {
            if let AK::SysCall(n, args) = &x.k {
                if n == "$past" && args.iter().flatten().any(|a| self.reads_lv(a).is_some()) {
                    let is_arr = match args.first() {
                        Some(Some(a)) => match &a.k {
                            AK::Id(nm) => matches!(lookup(sc, nm), Some(Sym::Var(v)) if self.d.vars[v as usize].is_array()),
                            _ => false,
                        },
                        _ => false,
                    };
                    if is_arr {
                        if let Err(v) = self.sva_lv_hist(sc, x.loc, n, args)? {
                            let nm = self.d.vars[v as usize].name.rsplit('.').next().unwrap_or_default().to_string();
                            return Ok(Some(ast::mk(AK::Id(nm), x.loc)));
                        }
                    }
                }
            }
            Ok(None)
        })
    }

    /// The assertion control tasks (IEEE 1800-2017 20.12), as
    /// `$assertcontrol(control_type, assertion_type, directive_type, levels,
    /// list)`; $asserton(levels, list) is $assertcontrol(3, 15, 7, levels,
    /// list) and so on.
    pub(super) fn sva_control_task(&mut self, sc: &ScopeRef, name: &str, args: &[Option<ast::Expr>], l: Loc) -> R<Stmt> {
        let fixed = match name {
            "$asserton" => Some((3, 15)),
            "$assertoff" => Some((4, 15)),
            "$assertkill" => Some((5, 15)),
            "$assertpasson" => Some((6, 31)),
            "$assertpassoff" => Some((7, 31)),
            "$assertfailon" => Some((8, 31)),
            "$assertfailoff" => Some((9, 31)),
            "$assertnonvacuouson" => Some((10, 31)),
            "$assertvacuousoff" => Some((11, 31)),
            _ => None,
        };
        let mut a = Vec::new();
        if let Some((op, at)) = fixed {
            a = vec![SysArg::E(Expr::int32(op)), SysArg::E(Expr::int32(at)), SysArg::E(Expr::int32(7))];
        } else if !matches!(args.first(), Some(Some(_))) {
            return err(l, "$assertcontrol needs a control_type");
        }
        let nlead = 4 - a.len();
        for (k, x) in args.iter().enumerate() {
            match x {
                None => a.push(SysArg::Empty),
                Some(x) if k < nlead => {
                    // control_type, assertion_type, directive_type, levels:
                    // integer expressions, evaluated when the task runs
                    let e = self_det(self.expr(sc, x)?);
                    if e.real {
                        return err(x.loc, format!("{}: expected an integer argument", name));
                    }
                    a.push(SysArg::E(e));
                }
                Some(x) => {
                    fn dotted(e: &ast::Expr) -> Option<String> {
                        match &e.k {
                            AK::Id(n) => Some(n.clone()),
                            AK::Member(b, n) => Some(format!("{}.{}", dotted(b)?, n)),
                            _ => None,
                        }
                    }
                    match dotted(x) {
                        Some(n) => a.push(SysArg::Scope(n)),
                        None => return err(l, format!("{}: expected an assertion or scope name", name)),
                    }
                }
            }
        }
        let path = sc.borrow().path.clone();
        Ok(Stmt::Sys("$assertcontrol".into(), a, Rc::from(path.as_str()), l))
    }
}

fn find_loc(p: &PExpr) -> Loc {
    match p {
        PExpr::Bool(e) | PExpr::DisableIff(e, _) | PExpr::If(e, ..) | PExpr::Abort(_, e, _) => e.loc,
        PExpr::Inst(_, _, l) => *l,
        PExpr::Clocked(_, x) | PExpr::Rep(x, ..) | PExpr::Un(_, x) | PExpr::Ranged(_, _, x) | PExpr::Bin(_, x, _) | PExpr::Match(x, _) | PExpr::Init(_, x) => find_loc(x),
        PExpr::Delay(l, r, x) => l.as_deref().map(find_loc).unwrap_or(if r.lo.loc.line > 0 { r.lo.loc } else { find_loc(x) }),
    }
}
