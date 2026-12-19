//! Elaborated, width-annotated intermediate representation.
//!
//! The interpreter (`eval`/`sim`) and the JIT (`jit`) both consume this IR.

use crate::ast::Loc;
use crate::value::V;
use std::rc::Rc;

pub type VarId = u32;
pub type FuncId = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VKind {
    Logic,
    Real,
    Str,
    Event,
    /// a 64-bit handle of a kernel heap object (container; 0 = empty)
    Handle,
}

/// key type of an associative array
#[derive(Debug, Clone, PartialEq)]
pub enum AKey {
    /// integral key of this width and signedness
    Int { w: u32, s: bool },
    Str,
    /// `[*]`: any integral key
    Wild,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CKind {
    /// dynamic array `T a[]`
    Dyn,
    /// queue `T q[$]`, optionally bounded `T q[$:N]` (N = highest index)
    Queue(Option<u32>),
    /// associative array `T a[K]`
    Assoc(AKey),
}

/// Type of a container (dynamic array, queue, associative array). Elements
/// have a statically known width; an element that is itself a container is
/// stored as a handle.
#[derive(Debug)]
pub struct CTy {
    pub kind: CKind,
    pub ew: u32,
    pub es: bool,
    pub ereal: bool,
    pub est: bool,
    /// value of a new element / of a read out of range
    pub einit: V,
    pub econt: Option<Rc<CTy>>,
}

impl CTy {
    pub fn is_assoc(&self) -> bool {
        matches!(self.kind, CKind::Assoc(_))
    }
    /// an expression of the element type
    pub fn elem_expr(&self, k: EK) -> Expr {
        let mut e = Expr::new(k, self.ew, self.es);
        e.real = self.ereal;
        e.st = self.est;
        e.ct = self.econt.clone();
        e
    }
}

/// array manipulation and container methods
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CM {
    Size,
    Delete,
    Insert,
    PopFront,
    PopBack,
    PushFront,
    PushBack,
    Exists,
    First,
    Last,
    Next,
    Prev,
    Find,
    FindIndex,
    FindFirst,
    FindFirstIndex,
    FindLast,
    FindLastIndex,
    Min,
    Max,
    Unique,
    UniqueIndex,
    Reverse,
    Sort,
    Rsort,
    Shuffle,
    Sum,
    Product,
    And,
    Or,
    Xor,
}

#[derive(Debug, Clone)]
pub struct CCall {
    pub m: CM,
    /// the container (a variable, element or any container expression)
    pub base: Expr,
    pub args: Vec<Expr>,
    /// `ref` key argument of first/last/next/prev
    pub out: Option<LV>,
    /// `with (...)` clause: item variable, index variable, expression
    pub with: Option<(VarId, VarId, Expr)>,
}

/// item of a container literal (pattern, concatenation)
#[derive(Debug, Clone)]
pub enum CItem {
    Elem(Expr),
    /// all elements of a container expression
    Splice(Expr),
    /// all elements of a fixed-size unpacked array
    Arr(VarId),
    /// associative array entry
    Pair(Expr, Expr),
    /// associative array default value
    Default(Expr),
}

#[derive(Debug, Clone)]
pub struct EnumInfo {
    pub name: String,
    pub w: u32,
    pub items: Vec<(String, V)>,
}

#[derive(Debug, Clone)]
pub struct Var {
    pub name: String,
    pub w: u32,
    pub signed: bool,
    pub two_state: bool,
    pub kind: VKind,
    /// unpacked dimensions [left:right], outermost first; empty = scalar
    pub udims: Vec<(i64, i64)>,
    pub is_net: bool,
    /// initial value of every element
    pub init: V,
    /// per-element initial values of an unpacked array (constant initializer)
    pub arr_init: Option<Vec<V>>,
    pub enm: Option<std::rc::Rc<EnumInfo>>,
    pub loc: Loc,
    /// automatic function/task local: saved and restored around recursive calls
    pub automatic: bool,
    /// declared in the declaration part of a fork block: every activation of
    /// the fork gets its own instance
    pub fork_local: bool,
    /// container type: the variable (each element) holds a heap handle
    pub ct: Option<Rc<CTy>>,
}

impl Var {
    pub fn elems(&self) -> usize {
        self.udims.iter().map(|(l, r)| ((l - r).unsigned_abs() + 1) as usize).product::<usize>().max(1)
    }
    pub fn is_array(&self) -> bool {
        !self.udims.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UOp {
    Neg,
    Not,
    LNot,
    RAnd,
    ROr,
    RXor,
    RNand,
    RNor,
    RXnor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    And,
    Or,
    Xor,
    Xnor,
    Shl,
    Shr,
    Ashl,
    Ashr,
    Eq,
    Ne,
    Ceq,
    Cne,
    Weq,
    Wne,
    Lt,
    Le,
    Gt,
    Ge,
    LAnd,
    LOr,
    Impl,
    Equiv,
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub k: EK,
    pub w: u32,
    pub s: bool,
    /// value is an IEEE double stored in 64 bits
    pub real: bool,
    /// string-typed (string literal or `string` variable): printed with %s by default
    pub st: bool,
    /// container-typed: evaluated with `Ev::eval_cont`, never as a plain value
    pub ct: Option<Rc<CTy>>,
}

#[derive(Debug, Clone)]
pub enum InsideItem {
    Val(Expr),
    Range(Expr, Expr),
}

#[derive(Debug, Clone)]
pub enum EK {
    Const(V),
    Var(VarId),
    /// array element: per-dimension index expressions
    Elem(VarId, Vec<Expr>),
    /// bit field of `base`: offset = mul * idx + c (bits); width = expr width
    Slice { base: Box<Expr>, idx: Option<Box<Expr>>, mul: i64, c: i64 },
    Un(UOp, Box<Expr>),
    Bin(BOp, Box<Expr>, Box<Expr>),
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
    Concat(Vec<Expr>),
    Repl(u32, Box<Expr>),
    /// resize the child to this width; widening extends with this node's signedness
    Ext(Box<Expr>),
    Call(FuncId, Vec<Expr>),
    Sys(String, Vec<Expr>),
    Inside(Box<Expr>, Vec<InsideItem>),
    /// integer -> real
    ToReal(Box<Expr>),
    /// real -> integer (rounded) of this width
    FromReal(Box<Expr>),
    /// enum method on a value: name/next/prev
    EnumMethod(std::rc::Rc<EnumInfo>, String, Box<Expr>, Option<Box<Expr>>),
    /// element of a container: base, index or key
    CIdx(Box<Expr>, Box<Expr>),
    /// queue slice q[lo:hi]
    CSlice(Box<Expr>, Box<Expr>, Box<Expr>),
    /// container literal
    CLit(Vec<CItem>),
    /// new[size](init)
    CNew(Box<Expr>, Option<Box<Expr>>),
    /// container method call
    CCall(Box<CCall>),
    /// assignment inside an expression (++/--): target, new value, and the
    /// old value read before the assignment (post-increment) if it is the result
    AssignE(Box<LV>, Box<Expr>, Option<Box<Expr>>),
}

impl Expr {
    pub fn new(k: EK, w: u32, s: bool) -> Expr {
        Expr { k, w, s, real: false, st: false, ct: None }
    }
    pub fn konst(w: u32, s: bool, v: V) -> Expr {
        Expr::new(EK::Const(v), w, s)
    }
    pub fn int32(n: i64) -> Expr {
        Expr::konst(32, true, V::from_i64(32, n))
    }
    pub fn is_const(&self) -> bool {
        matches!(self.k, EK::Const(_))
    }
}

#[derive(Debug, Clone)]
pub enum LV {
    Var(VarId),
    Elem(VarId, Vec<Expr>),
    /// bit field of base: offset = mul * idx + c; width w; base width bw
    Slice { base: Box<LV>, idx: Option<Expr>, mul: i64, c: i64, w: u32, bw: u32 },
    /// parts with widths, most significant first
    Concat(Vec<(LV, u32)>),
    /// element of a container: the container (a storage expression), index or key
    CElem(Box<Expr>, Box<Expr>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Any,
    Pos,
    Neg,
}

#[derive(Debug, Clone)]
pub struct EvTerm {
    pub edge: Edge,
    pub e: Expr,
    pub iff: Option<Expr>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseKind {
    Case,
    Casez,
    Casex,
    Inside,
}

#[derive(Debug, Clone)]
pub enum Timing {
    Delay(Expr),
    Event(Vec<EvTerm>),
}

#[derive(Debug, Clone)]
pub enum SysArg {
    Empty,
    E(Expr),
    /// whole unpacked array ($readmemh, $dumpvars)
    Arr(VarId),
    /// a scope name ($dumpvars(0, top))
    Scope(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForkKind {
    All,
    Any,
    None,
}

pub type BlockId = u32;

#[derive(Debug, Clone)]
pub enum Stmt {
    Block(Option<BlockId>, Vec<Stmt>),
    Assign(LV, Expr),
    Nba(LV, Expr, Option<Timing>),
    If(Expr, Box<Stmt>, Box<Stmt>),
    Case(CaseKind, Expr, Vec<(Vec<InsideItem>, Stmt)>, Box<Stmt>),
    /// init, cond, step, body
    For(Box<Stmt>, Option<Expr>, Box<Stmt>, Box<Stmt>),
    While(Expr, Box<Stmt>),
    DoWhile(Box<Stmt>, Expr),
    Repeat(Expr, Box<Stmt>),
    Forever(Box<Stmt>),
    Timed(Timing, Box<Stmt>),
    Wait(Expr, Box<Stmt>),
    WaitFork,
    Sys(String, Vec<SysArg>, std::rc::Rc<str>, Loc),
    /// task call: callee, input values, (output lvalue, formal var)
    Task(FuncId, Vec<Expr>, Vec<(LV, VarId)>),
    Return(Option<Expr>),
    Break,
    Continue,
    Disable(BlockId),
    DisableFork,
    Null,
    Fork(ForkKind, Vec<Stmt>),
    Trigger(VarId),
    Line(Loc, Box<Stmt>),
}

#[derive(Debug, Clone)]
pub struct Func {
    pub name: String,
    pub ret: Option<VarId>,
    pub args: Vec<(&'static str, VarId)>,
    pub locals: Vec<VarId>,
    pub body: Stmt,
    pub is_task: bool,
    pub automatic: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PK {
    Initial,
    Always,
    Comb,
    Latch,
    Ff,
    Assign,
    Final,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sens {
    pub var: VarId,
    pub edge: Edge,
    /// a single array element (element-precise sensitivity), None = any part
    pub elem: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct Proc {
    pub kind: PK,
    pub body: Stmt,
    pub name: String,
    pub loc: Loc,
    /// static sensitivity: the body runs to completion on each trigger
    pub sens: Option<Vec<Sens>>,
    pub run_at_start: bool,
}

#[derive(Debug, Default)]
pub struct Design {
    pub vars: Vec<Var>,
    pub procs: Vec<Proc>,
    pub funcs: Vec<Func>,
    pub top: String,
    pub files: Vec<String>,
    /// hierarchical scopes (for $dumpvars / the debugger): scope path -> var ids
    pub scopes: Vec<(String, Vec<VarId>)>,
    /// extra hierarchical names of variables (ports bound to the connected variable)
    pub aliases: Vec<(String, VarId)>,
    pub notes: Vec<String>,
    /// concurrent assertions and sampled-value functions
    pub sva: crate::sva::SvaDesign,
    /// global time precision (power of ten of a second): one simulation tick
    pub precision: i32,
    /// time unit and precision of each module instance scope
    pub time_units: Vec<(String, (i32, i32))>,
    /// force / release / procedural assign / deassign statements, referenced
    /// by index from Sys("$__force")
    pub forces: Vec<ForceStmt>,
    /// variables that may be forced or procedurally assigned (sorted): their
    /// writes go through the kernel, which keeps the forced bits
    pub force_vars: Vec<VarId>,
    /// variables that stay 4-state in 2-state (JIT) mode (sorted): resolved
    /// nets and their per-driver variables
    pub four_state: Vec<VarId>,
    /// covergroups
    pub cover: crate::cover::CoverDesign,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForceKind {
    Force,
    Release,
    Assign,
    Deassign,
}

#[derive(Debug, Clone)]
pub struct ForceStmt {
    pub kind: ForceKind,
    pub target: LV,
    /// variable holding the (continuously re-evaluated) value
    pub val: Option<VarId>,
}

impl Design {
    pub fn is_forceable(&self, v: VarId) -> bool {
        self.force_vars.binary_search(&v).is_ok()
    }
    pub fn is_four_state(&self, v: VarId) -> bool {
        self.four_state.binary_search(&v).is_ok()
    }
}

// ------------------------------------------------------------------ analysis helpers

pub fn has_timing(s: &Stmt) -> bool {
    match s {
        Stmt::Timed(..) | Stmt::Wait(..) | Stmt::Fork(..) | Stmt::WaitFork => true,
        Stmt::Nba(_, _, Some(_)) => false,
        Stmt::Block(_, l) => l.iter().any(has_timing),
        Stmt::If(_, a, b) => has_timing(a) || has_timing(b),
        Stmt::Case(_, _, items, d) => items.iter().any(|(_, s)| has_timing(s)) || has_timing(d),
        Stmt::For(a, _, b, c) => has_timing(a) || has_timing(b) || has_timing(c),
        Stmt::While(_, b) | Stmt::Repeat(_, b) | Stmt::Forever(b) | Stmt::DoWhile(b, _) => has_timing(b),
        Stmt::Line(_, s) => has_timing(s),
        // task calls may contain timing; resolved by the caller using task_timing
        Stmt::Task(..) => true,
        _ => false,
    }
}

/// like has_timing, but task calls count only if the task body has timing
pub fn has_timing_f(s: &Stmt, funcs: &[Func]) -> bool {
    fn go(s: &Stmt, funcs: &[Func], depth: u32) -> bool {
        match s {
            Stmt::Task(f, ..) => {
                depth < 32 && funcs.get(*f as usize).map(|f| go(&f.body, funcs, depth + 1)).unwrap_or(true)
            }
            Stmt::Timed(..) | Stmt::Wait(..) | Stmt::Fork(..) | Stmt::WaitFork => true,
            Stmt::Block(_, l) => l.iter().any(|s| go(s, funcs, depth)),
            Stmt::If(_, a, b) => go(a, funcs, depth) || go(b, funcs, depth),
            Stmt::Case(_, _, items, d) => items.iter().any(|(_, s)| go(s, funcs, depth)) || go(d, funcs, depth),
            Stmt::For(a, _, b, c) => go(a, funcs, depth) || go(b, funcs, depth) || go(c, funcs, depth),
            Stmt::While(_, b) | Stmt::Repeat(_, b) | Stmt::Forever(b) | Stmt::DoWhile(b, _) => go(b, funcs, depth),
            Stmt::Line(_, s) => go(s, funcs, depth),
            _ => false,
        }
    }
    go(s, funcs, 0)
}

/// Variables read by an expression, with element precision for constant array indices.
/// Element offset of an array access with constant indices (None if any
/// index is not a constant or is out of range).
pub fn const_elem(des: &Design, v: VarId, idx: &[Expr]) -> Option<u32> {
    let var = des.vars.get(v as usize)?;
    if idx.len() != var.udims.len() || idx.is_empty() {
        return None;
    }
    let mut vals = Vec::with_capacity(idx.len());
    for i in idx {
        match &i.k {
            EK::Const(c) => vals.push(c.clone()),
            _ => return None,
        }
    }
    crate::eval::elem_offset(var, &vals, idx).map(|o| o as u32)
}

pub fn expr_reads(e: &Expr, out: &mut Vec<Sens>, des: &Design) {
    match &e.k {
        EK::Const(_) => {}
        EK::Var(v) => out.push(Sens { var: *v, edge: Edge::Any, elem: None }),
        EK::Elem(v, idx) => {
            for i in idx {
                expr_reads(i, out, des);
            }
            out.push(Sens { var: *v, edge: Edge::Any, elem: const_elem(des, *v, idx) });
        }
        EK::Slice { base, idx, .. } => {
            expr_reads(base, out, des);
            if let Some(i) = idx {
                expr_reads(i, out, des);
            }
        }
        EK::Un(_, a) | EK::Ext(a) | EK::Repl(_, a) | EK::ToReal(a) | EK::FromReal(a) => expr_reads(a, out, des),
        EK::Bin(_, a, b) => {
            expr_reads(a, out, des);
            expr_reads(b, out, des);
        }
        EK::Cond(a, b, c) => {
            expr_reads(a, out, des);
            expr_reads(b, out, des);
            expr_reads(c, out, des);
        }
        EK::Concat(l) | EK::Sys(_, l) => {
            for x in l {
                expr_reads(x, out, des);
            }
        }
        EK::Call(f, args) => {
            for x in args {
                expr_reads(x, out, des);
            }
            // a function reads globals referenced in its body
            if let Some(func) = des.funcs.get(*f as usize) {
                let mut inner = Vec::new();
                stmt_reads_depth(&func.body, &mut inner, des, 1);
                let own: Vec<VarId> = func.args.iter().map(|a| a.1).chain(func.locals.iter().copied()).chain(func.ret).collect();
                out.extend(inner.into_iter().filter(|s| !own.contains(&s.var)));
            }
        }
        EK::Inside(a, items) => {
            expr_reads(a, out, des);
            for it in items {
                match it {
                    InsideItem::Val(x) => expr_reads(x, out, des),
                    InsideItem::Range(x, y) => {
                        expr_reads(x, out, des);
                        expr_reads(y, out, des);
                    }
                }
            }
        }
        EK::EnumMethod(_, _, a, b) => {
            expr_reads(a, out, des);
            if let Some(b) = b {
                expr_reads(b, out, des);
            }
        }
        EK::CIdx(a, b) => {
            expr_reads(a, out, des);
            expr_reads(b, out, des);
        }
        EK::CSlice(a, b, c) => {
            expr_reads(a, out, des);
            expr_reads(b, out, des);
            expr_reads(c, out, des);
        }
        EK::CLit(items) => {
            for it in items {
                match it {
                    CItem::Elem(x) | CItem::Splice(x) | CItem::Default(x) => expr_reads(x, out, des),
                    CItem::Pair(x, y) => {
                        expr_reads(x, out, des);
                        expr_reads(y, out, des);
                    }
                    CItem::Arr(v) => out.push(Sens { var: *v, edge: Edge::Any, elem: None }),
                }
            }
        }
        EK::CNew(a, b) => {
            expr_reads(a, out, des);
            if let Some(b) = b {
                expr_reads(b, out, des);
            }
        }
        EK::CCall(c) => {
            expr_reads(&c.base, out, des);
            for a in &c.args {
                expr_reads(a, out, des);
            }
            if let Some(l) = &c.out {
                lv_reads(l, out, des);
            }
            if let Some((iv, xv, w)) = &c.with {
                let mut inner = Vec::new();
                expr_reads(w, &mut inner, des);
                out.extend(inner.into_iter().filter(|s| s.var != *iv && s.var != *xv));
            }
        }
        EK::AssignE(l, a, b) => {
            lv_reads(l, out, des);
            expr_reads(a, out, des);
            if let Some(b) = b {
                expr_reads(b, out, des);
            }
        }
    }
}

fn lv_reads(lv: &LV, out: &mut Vec<Sens>, des: &Design) {
    match lv {
        LV::Var(_) => {}
        LV::Elem(_, idx) => {
            for i in idx {
                expr_reads(i, out, des)
            }
        }
        LV::Slice { base, idx, .. } => {
            lv_reads(base, out, des);
            if let Some(i) = idx {
                expr_reads(i, out, des);
            }
        }
        LV::Concat(l) => {
            for (x, _) in l {
                lv_reads(x, out, des)
            }
        }
        LV::CElem(b, i) => {
            expr_reads(b, out, des);
            expr_reads(i, out, des);
        }
    }
}

pub fn stmt_reads(s: &Stmt, out: &mut Vec<Sens>, des: &Design) {
    stmt_reads_depth(s, out, des, 0)
}

fn stmt_reads_depth(s: &Stmt, out: &mut Vec<Sens>, des: &Design, depth: u32) {
    if depth > 16 {
        return;
    }
    let mut r = |e: &Expr, out: &mut Vec<Sens>| expr_reads(e, out, des);
    match s {
        Stmt::Block(_, l) => {
            for x in l {
                stmt_reads_depth(x, out, des, depth)
            }
        }
        Stmt::Assign(lv, e) | Stmt::Nba(lv, e, _) => {
            r(e, out);
            lv_reads(lv, out, des);
        }
        Stmt::If(c, a, b) => {
            r(c, out);
            stmt_reads_depth(a, out, des, depth);
            stmt_reads_depth(b, out, des, depth);
        }
        Stmt::Case(_, sel, items, d) => {
            r(sel, out);
            for (labels, body) in items {
                for l in labels {
                    match l {
                        InsideItem::Val(x) => r(x, out),
                        InsideItem::Range(x, y) => {
                            r(x, out);
                            r(y, out);
                        }
                    }
                }
                stmt_reads_depth(body, out, des, depth);
            }
            stmt_reads_depth(d, out, des, depth);
        }
        Stmt::For(a, c, b, body) => {
            stmt_reads_depth(a, out, des, depth);
            if let Some(c) = c {
                r(c, out);
            }
            stmt_reads_depth(b, out, des, depth);
            stmt_reads_depth(body, out, des, depth);
        }
        Stmt::While(c, b) | Stmt::DoWhile(b, c) | Stmt::Repeat(c, b) | Stmt::Wait(c, b) => {
            r(c, out);
            stmt_reads_depth(b, out, des, depth);
        }
        Stmt::Forever(b) | Stmt::Line(_, b) | Stmt::Timed(_, b) => stmt_reads_depth(b, out, des, depth),
        Stmt::Sys(_, args, _, _) => {
            for a in args {
                if let SysArg::E(e) = a {
                    r(e, out)
                }
            }
        }
        Stmt::Task(f, ins, outs) => {
            for e in ins {
                r(e, out);
            }
            for (lv, _) in outs {
                lv_reads(lv, out, des);
            }
            if let Some(func) = des.funcs.get(*f as usize) {
                let mut inner = Vec::new();
                stmt_reads_depth(&func.body, &mut inner, des, depth + 1);
                let own: Vec<VarId> = func.args.iter().map(|a| a.1).chain(func.locals.iter().copied()).collect();
                out.extend(inner.into_iter().filter(|s| !own.contains(&s.var)));
            }
        }
        Stmt::Return(Some(e)) => r(e, out),
        Stmt::Fork(_, l) => {
            for x in l {
                stmt_reads_depth(x, out, des, depth)
            }
        }
        _ => {}
    }
}

/// Variables (and constant elements) written by a statement.
pub fn stmt_writes(s: &Stmt, out: &mut Vec<Sens>, des: &Design) {
    fn lv_w(lv: &LV, out: &mut Vec<Sens>, des: &Design) {
        match lv {
            LV::Var(v) => out.push(Sens { var: *v, edge: Edge::Any, elem: None }),
            LV::Elem(v, idx) => out.push(Sens { var: *v, edge: Edge::Any, elem: const_elem(des, *v, idx) }),
            LV::Slice { base, .. } => lv_w(base, out, des),
            LV::Concat(l) => {
                for (x, _) in l {
                    lv_w(x, out, des)
                }
            }
            LV::CElem(b, _) => {
                if let Some(v) = root_var(b) {
                    out.push(Sens { var: v, edge: Edge::Any, elem: None })
                }
            }
        }
    }
    fn go(s: &Stmt, out: &mut Vec<Sens>, des: &Design, depth: u32) {
        match s {
            Stmt::Block(_, l) | Stmt::Fork(_, l) => {
                for x in l {
                    go(x, out, des, depth)
                }
            }
            Stmt::Assign(lv, _) | Stmt::Nba(lv, _, _) => lv_w(lv, out, des),
            Stmt::If(_, a, b) => {
                go(a, out, des, depth);
                go(b, out, des, depth)
            }
            Stmt::Case(_, _, items, d) => {
                for (_, b) in items {
                    go(b, out, des, depth)
                }
                go(d, out, des, depth)
            }
            Stmt::For(a, _, b, c) => {
                go(a, out, des, depth);
                go(b, out, des, depth);
                go(c, out, des, depth)
            }
            Stmt::While(_, b) | Stmt::DoWhile(b, _) | Stmt::Repeat(_, b) | Stmt::Forever(b) | Stmt::Line(_, b) | Stmt::Timed(_, b) | Stmt::Wait(_, b) => {
                go(b, out, des, depth)
            }
            Stmt::Task(f, _, outs) => {
                for (lv, _) in outs {
                    lv_w(lv, out, des)
                }
                if depth < 16 {
                    if let Some(func) = des.funcs.get(*f as usize) {
                        go(&func.body, out, des, depth + 1)
                    }
                }
            }
            Stmt::Trigger(v) => out.push(Sens { var: *v, edge: Edge::Any, elem: None }),
            _ => {}
        }
    }
    go(s, out, des, 0)
}

/// the variable holding the container a storage expression designates
pub fn root_var(e: &Expr) -> Option<VarId> {
    match &e.k {
        EK::Var(v) | EK::Elem(v, _) => Some(*v),
        EK::CIdx(b, _) => root_var(b),
        _ => None,
    }
}

pub fn normalize_sens(mut l: Vec<Sens>) -> Vec<Sens> {
    let mut out: Vec<Sens> = Vec::new();
    l.sort_by_key(|s| (s.var, s.elem.map(|e| e as i64).unwrap_or(-1)));
    for s in l {
        // whole-var any-edge subsumes element and other entries of the same var
        if let Some(prev) = out.last() {
            if prev.var == s.var && prev.edge == Edge::Any && prev.elem.is_none() {
                continue;
            }
        }
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// Is `p` a combinational process: statically sensitive to value changes only
/// (no edges), with a body that runs to completion.
pub fn is_comb(p: &Proc) -> bool {
    match &p.sens {
        Some(s) => !s.is_empty() && s.iter().all(|x| x.edge == Edge::Any) && !matches!(p.kind, PK::Initial | PK::Final),
        None => false,
    }
}

/// Topological levels of the combinational processes (None for others).
/// A process writing a variable read by another gets a smaller level; processes
/// in a dependency cycle share a level. Running pending processes lowest level
/// first evaluates an acyclic network with each process run once per delta.
pub fn comb_levels(d: &Design) -> Vec<Option<u32>> {
    comb_analysis(d).0
}

/// Levels (as `comb_levels`) and, per process, whether it is part of a
/// combinational dependency cycle.
pub fn comb_analysis(d: &Design) -> (Vec<Option<u32>>, Vec<bool>) {
    let n = d.procs.len();
    let comb: Vec<bool> = d.procs.iter().map(is_comb).collect();
    // readers[var] = comb processes sensitive to var (and the element, if precise)
    let mut readers: Vec<Vec<(usize, Option<u32>)>> = vec![Vec::new(); d.vars.len()];
    for (i, p) in d.procs.iter().enumerate() {
        if comb[i] {
            for s in p.sens.as_ref().unwrap() {
                readers[s.var as usize].push((i, s.elem));
            }
        }
    }
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, p) in d.procs.iter().enumerate() {
        if !comb[i] {
            continue;
        }
        let mut w = Vec::new();
        stmt_writes(&p.body, &mut w, d);
        let mut out: Vec<usize> = w
            .iter()
            .flat_map(|s| readers[s.var as usize].iter().filter(move |(_, e)| e.is_none() || s.elem.is_none() || *e == s.elem).map(|(j, _)| *j))
            .filter(|&j| j != i)
            .collect();
        out.sort_unstable();
        out.dedup();
        succ[i] = out;
    }
    // Tarjan's SCC (iterative)
    let mut index = vec![usize::MAX; n];
    let mut low = vec![0usize; n];
    let mut on_stack = vec![false; n];
    let mut stack = Vec::new();
    let mut comp = vec![usize::MAX; n];
    let mut ncomp = 0;
    let mut next = 0;
    for root in 0..n {
        if !comb[root] || index[root] != usize::MAX {
            continue;
        }
        let mut work: Vec<(usize, usize)> = vec![(root, 0)];
        index[root] = next;
        low[root] = next;
        next += 1;
        stack.push(root);
        on_stack[root] = true;
        while let Some(&mut (v, ref mut k)) = work.last_mut() {
            if *k < succ[v].len() {
                let w = succ[v][*k];
                *k += 1;
                if index[w] == usize::MAX {
                    index[w] = next;
                    low[w] = next;
                    next += 1;
                    stack.push(w);
                    on_stack[w] = true;
                    work.push((w, 0));
                } else if on_stack[w] {
                    low[v] = low[v].min(index[w]);
                }
            } else {
                work.pop();
                if let Some(&(u, _)) = work.last() {
                    low[u] = low[u].min(low[v]);
                }
                if low[v] == index[v] {
                    loop {
                        let w = stack.pop().unwrap();
                        on_stack[w] = false;
                        comp[w] = ncomp;
                        if w == v {
                            break;
                        }
                    }
                    ncomp += 1;
                }
            }
        }
    }
    // Tarjan emits components in reverse topological order
    let mut clevel = vec![0u32; ncomp];
    let mut members: Vec<Vec<usize>> = vec![Vec::new(); ncomp];
    for i in 0..n {
        if comb[i] {
            members[comp[i]].push(i);
        }
    }
    for c in (0..ncomp).rev() {
        for &i in &members[c] {
            for &j in &succ[i] {
                let cj = comp[j];
                if cj != c {
                    clevel[cj] = clevel[cj].max(clevel[c] + 1);
                }
            }
        }
    }
    let levels = (0..n).map(|i| if comb[i] { Some(clevel[comp[i]]) } else { None }).collect();
    let cyclic = (0..n).map(|i| comb[i] && members[comp[i]].len() > 1).collect();
    (levels, cyclic)
}
