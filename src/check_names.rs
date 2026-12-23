//! Name-resolution checks on the syntax tree of a module (part of the
//! semantic checks of check.rs):
//!
//! - data objects (nets, variables, events, parameters, specparams) and
//!   types are declared lexically before they are used (IEEE 1800-2017
//!   6.18 for types; the same order rule for nets, variables and
//!   parameters, which 1364-2005 / 1800-2017 compilers apply: a simple
//!   name refers to a declaration that precedes it);
//! - a subroutine call `f(...)` / `f;` resolves `f` in the whole local
//!   scope, as subroutines may be called before their declaration (23.8):
//!   a local item of another kind with that name hides an outer subroutine
//!   and the call is an error;
//! - instance names are in the name space of their scope (3.13 b, 23.9):
//!   a gate, switch or UDP instance hides an outer name, and cannot be used
//!   as a value or a scope; no instance name can be used as a type;
//! - an implicit `.name` port connection names a net or variable of the
//!   instantiating scope and does not create an implicit net (23.3.2.3).
//!
//! Only simple (non-hierarchical) names of module, interface and program
//! scopes and of their generate blocks are checked; classes, covergroups,
//! assertions and specify blocks are skipped. Names declared in procedural
//! code (block items, loop variables, subroutine arguments) shadow the
//! module's names for the whole item they appear in, which can only hide
//! an error.

use crate::ast::*;
use std::collections::{HashMap, HashSet};

use crate::check::{children, err, keep, stmt_decl_names, R};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum NK {
    /// net, variable, event, parameter, specparam, genvar, enum constant
    Data,
    Type,
    Sub,
    /// gate, switch instance
    Gate,
    /// module, interface, program or UDP instance
    Inst,
    /// generate block, clocking block, property, ...
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    Value,
    Type,
    Call,
    /// the first name of a dotted name `a.b`
    Head,
}

struct NScope {
    /// name -> kind and index of the first declaring item
    names: HashMap<String, (NK, usize)>,
    /// the item being checked
    pos: usize,
}

pub(super) struct Names<'a> {
    scopes: Vec<NScope>,
    /// names declared in procedural code of the current item
    locals: HashSet<String>,
    /// names of the compilation unit
    unit: &'a HashSet<String>,
    /// the module has a package import
    wild: bool,
    /// the user-defined primitives
    udps: &'a HashSet<String>,
    /// data objects may be used before their declaration
    relaxed: bool,
}

fn add(m: &mut HashMap<String, (NK, usize)>, n: &str, k: NK, i: usize) {
    m.entry(n.to_string()).or_insert((k, i));
}

fn enum_labels(dt: &DataType, m: &mut HashMap<String, (NK, usize)>, i: usize) {
    match &dt.kind {
        TypeKind::Enum(_, labels) => {
            for (n, _) in labels {
                add(m, n, NK::Data, i);
            }
        }
        TypeKind::Struct { fields, .. } => {
            for f in fields {
                enum_labels(&f.dt, m, i);
            }
        }
        _ => {}
    }
}

/// the names declared by the items of a scope (ANSI ports and header
/// parameters at index 0)
fn declared(items: &[Item], m: &mut HashMap<String, (NK, usize)>, udps: &HashSet<String>) {
    for (i, it) in items.iter().enumerate() {
        declared_item(it, i, m, udps);
    }
}

fn declared_item(it: &Item, i: usize, m: &mut HashMap<String, (NK, usize)>, udps: &HashSet<String>) {
    {
        match it {
            Item::Decl(d) => match d.kind {
                DKind::Typedef => add(m, &d.name, NK::Type, i),
                DKind::Import => {}
                _ => {
                    add(m, &d.name, NK::Data, i);
                    enum_labels(&d.dt, m, i);
                }
            },
            Item::Param(p) => add(m, &p.name, if p.is_type { NK::Type } else { NK::Data }, i),
            Item::Port(p) => add(m, &p.name, NK::Data, i),
            Item::Typedef(n, dt, _) => {
                add(m, n, NK::Type, i);
                enum_labels(dt, m, i);
            }
            Item::Func(f) if f.cls.is_none() => add(m, &f.name, NK::Sub, i),
            Item::DpiImport(d) => add(m, &d.func.name, NK::Sub, i),
            Item::Gate(_, _, insts, _) => {
                for (n, _, _) in insts {
                    if let Some(n) = n {
                        add(m, n, NK::Gate, i);
                    }
                }
            }
            Item::Inst(x) => add(m, &x.iname, if udps.contains(&x.mname) { NK::Gate } else { NK::Inst }, i),
            Item::CheckerInst(x) => add(m, &x.iname, NK::Inst, i),
            // several instances in one statement
            Item::GenBlock(GBlock { name: Some(n), items, .. }) if n.is_empty() => {
                for x in items {
                    declared_item(x, i, m, udps);
                }
            }
            Item::Genvar(vs) => {
                for v in vs {
                    add(m, v, NK::Data, i);
                }
            }
            Item::Class(c) => add(m, &c.name, NK::Type, i),
            Item::Covergroup(c) => add(m, &c.name, NK::Type, i),
            // a sequence / property instance looks like a call
            Item::PropDecl(p) => add(m, &p.name, NK::Sub, i),
            Item::Clocking { name: Some(n), .. } => add(m, n, NK::Other, i),
            Item::GenBlock(GBlock { name: Some(n), .. }) => add(m, n, NK::Other, i),
            Item::GenFor(g) => {
                if let Some(n) = &g.name {
                    add(m, n, NK::Other, i);
                }
            }
            Item::GenIf(_, a, b) => {
                for b in std::iter::once(a).chain(b.iter()) {
                    if let Some(n) = &b.name {
                        add(m, n, NK::Other, i);
                    }
                }
            }
            Item::GenCase(_, arms) => {
                for (_, b) in arms {
                    if let Some(n) = &b.name {
                        add(m, n, NK::Other, i);
                    }
                }
            }
            _ => {}
        }
    }
}

impl<'a> Names<'a> {
    pub(crate) fn module(m: &Module, unit: &'a HashSet<String>, udps: &'a HashSet<String>, relaxed: bool) -> R {
        let mut names = HashMap::new();
        for p in &m.params {
            add(&mut names, &p.name, if p.is_type { NK::Type } else { NK::Data }, 0);
        }
        for p in &m.ports {
            if p.dir.is_some() || p.iface.is_some() {
                add(&mut names, &p.name, NK::Data, 0);
            }
        }
        // `*` in `unit`: the compilation unit imports a package
        let wild = has_wild_import(&m.items) || unit.contains("*");
        let mut ck = Names { scopes: Vec::new(), locals: HashSet::new(), unit, wild, udps, relaxed };
        ck.scope(&m.items, names)
    }

    fn scope(&mut self, items: &[Item], mut names: HashMap<String, (NK, usize)>) -> R {
        declared(items, &mut names, self.udps);
        self.scopes.push(NScope { names, pos: 0 });
        let r = (|| {
            for (i, it) in items.iter().enumerate() {
                self.scopes.last_mut().unwrap().pos = i;
                keep(self.item(it))?;
            }
            Ok(())
        })();
        self.scopes.pop();
        r
    }

    fn gblock(&mut self, b: &GBlock) -> R {
        self.scope(&b.items, HashMap::new())
    }

    fn item(&mut self, it: &Item) -> R {
        self.locals.clear();
        match it {
            Item::Decl(d) => self.decl(d),
            Item::Param(p) => {
                if let Some(dt) = &p.dt {
                    self.dtype(dt)?;
                }
                if let Some(dt) = &p.type_val {
                    self.dtype(dt)?;
                }
                if let Some(e) = &p.val {
                    self.expr(e)?;
                }
                Ok(())
            }
            Item::Port(p) => {
                if let Some(dt) = &p.dt {
                    self.dtype(dt)?;
                }
                Ok(())
            }
            Item::Typedef(_, dt, ud) => {
                self.dtype(dt)?;
                self.udims(ud)
            }
            Item::ContAssign(a, b, _, _) => {
                self.expr(a)?;
                self.expr(b)
            }
            Item::Gate(_, _, insts, _) => {
                for (_, r, terms) in insts {
                    if let Some((a, b)) = r {
                        self.expr(a)?;
                        self.expr(b)?;
                    }
                    for t in terms {
                        self.expr(t)?;
                    }
                }
                Ok(())
            }
            Item::Inst(i) => {
                for (_, e) in &i.params {
                    self.expr(e)?;
                }
                if let Some((a, b)) = &i.range {
                    self.expr(a)?;
                    self.expr(b)?;
                }
                for c in &i.conns {
                    match c {
                        Conn::Named(n, Some(_)) if i.implicit.contains(n) => self.implicit_conn(n, i.loc)?,
                        Conn::Named(_, Some(e)) | Conn::Positional(e) => self.expr(e)?,
                        _ => {}
                    }
                }
                Ok(())
            }
            Item::Always(_, s) | Item::Initial(s) | Item::Final(s) => {
                stmt_locals(s, &mut self.locals);
                self.stmt(s)
            }
            Item::Func(f) if f.cls.is_none() => {
                self.locals.insert(f.name.clone());
                for a in &f.args {
                    self.locals.insert(a.name.clone());
                }
                for d in &f.decls {
                    self.locals.insert(d.name.clone());
                }
                for s in &f.body {
                    stmt_locals(s, &mut self.locals);
                }
                if let Some(dt) = &f.rtype {
                    self.dtype(dt)?;
                }
                for a in &f.args {
                    self.dtype(&a.dt)?;
                    if let Some(e) = &a.default {
                        self.expr(e)?;
                    }
                }
                for d in &f.decls {
                    self.decl(d)?;
                }
                for s in &f.body {
                    self.stmt(s)?;
                }
                Ok(())
            }
            Item::GenFor(g) => {
                let mut names = HashMap::new();
                add(&mut names, &g.var, NK::Data, 0);
                self.scope(&g.items, names)
            }
            Item::GenIf(c, a, b) => {
                self.expr(c)?;
                self.gblock(a)?;
                if let Some(b) = b {
                    self.gblock(b)?;
                }
                Ok(())
            }
            Item::GenCase(e, arms) => {
                self.expr(e)?;
                for (vs, b) in arms {
                    for v in vs.iter().flatten() {
                        self.expr(v)?;
                    }
                    self.gblock(b)?;
                }
                Ok(())
            }
            Item::GenBlock(GBlock { name: Some(n), items, .. }) if n.is_empty() => items.iter().try_for_each(|x| self.item(x)),
            Item::GenBlock(b) => self.gblock(b),
            _ => Ok(()),
        }
    }

    fn decl(&mut self, d: &Decl) -> R {
        if d.kind == DKind::Import {
            return Ok(());
        }
        self.dtype(&d.dt)?;
        self.udims(&d.udims)?;
        if let Some(e) = &d.init {
            self.expr(e)?;
        }
        Ok(())
    }

    fn udims(&mut self, ud: &[UDim]) -> R {
        for u in ud {
            match u {
                UDim::Range(a, b) => {
                    self.expr(a)?;
                    self.expr(b)?;
                }
                UDim::Size(a) | UDim::Queue(Some(a)) => self.expr(a)?,
                UDim::Assoc(Some(dt)) => self.dtype(dt)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn dtype(&mut self, dt: &DataType) -> R {
        match &dt.kind {
            TypeKind::Named(None, n) => self.name(n, Use::Type, dt.loc)?,
            TypeKind::Enum(base, labels) => {
                if let Some(b) = base {
                    self.dtype(b)?;
                }
                for (_, v) in labels {
                    if let Some(v) = v {
                        self.expr(v)?;
                    }
                }
            }
            TypeKind::Struct { fields, .. } => {
                for f in fields {
                    self.dtype(&f.dt)?;
                    self.udims(&f.udims)?;
                }
            }
            _ => {}
        }
        for (a, b) in &dt.packed {
            self.expr(a)?;
            self.expr(b)?;
        }
        Ok(())
    }

    fn expr(&mut self, e: &Expr) -> R {
        match &e.k {
            ExprKind::Id(n) => self.name(n, Use::Value, e.loc),
            ExprKind::Call(f, args) => {
                match &f.k {
                    ExprKind::Id(n) => self.name(n, Use::Call, f.loc)?,
                    ExprKind::Member(b, _) => self.head(b)?,
                    _ => {}
                }
                for a in args.iter().flatten() {
                    self.expr(a)?;
                }
                Ok(())
            }
            ExprKind::Member(b, _) => self.head(b),
            ExprKind::Cast(c, x) => {
                match &**c {
                    Cast::Type(dt) => self.dtype(dt)?,
                    Cast::Width(w) => self.expr(w)?,
                    _ => {}
                }
                self.expr(x)
            }
            ExprKind::Type(dt) => self.dtype(dt),
            // the iterator / constraint names of `with` clauses are not
            // names of the scope
            ExprKind::With(a, _) | ExprKind::RandWith(a, _, _) => self.expr(a),
            ExprKind::MethodCall(b, _, args) => {
                self.head(b)?;
                for a in args {
                    self.expr(a)?;
                }
                Ok(())
            }
            _ => {
                for c in children(e) {
                    self.expr(c)?;
                }
                Ok(())
            }
        }
    }

    /// the base of a member selection or method call
    fn head(&mut self, b: &Expr) -> R {
        match &b.k {
            ExprKind::Id(n) => self.name(n, Use::Head, b.loc),
            _ => self.expr(b),
        }
    }

    fn event_spec(&mut self, ev: &EventSpec) -> R {
        if let EventSpec::Events(v) = ev {
            for (_, e, c) in v {
                self.expr(e)?;
                if let Some(c) = c {
                    self.expr(c)?;
                }
            }
        }
        Ok(())
    }

    fn timing(&mut self, t: &Timing) -> R {
        match t {
            Timing::Delay(e) => self.expr(e),
            Timing::Event(ev) => self.event_spec(ev),
            Timing::Repeat(n, ev) => {
                self.expr(n)?;
                self.event_spec(ev)
            }
            Timing::Cycle(n) => self.expr(n),
        }
    }

    fn stmt(&mut self, s: &Stmt) -> R {
        match &s.s {
            StmtKind::Block(_, ds, ss) | StmtKind::Fork(_, _, ds, ss) => {
                for d in ds {
                    keep(self.decl(d))?;
                }
                for x in ss {
                    keep(self.stmt(x))?;
                }
                Ok(())
            }
            StmtKind::Assign(a, b, _, t) => {
                self.expr(a)?;
                self.expr(b)?;
                if let Some(t) = t {
                    self.timing(t)?;
                }
                Ok(())
            }
            StmtKind::IncDec(e, _) | StmtKind::ExprStmt(e) => self.expr(e),
            StmtKind::OpAssign(a, _, b) => {
                self.expr(a)?;
                self.expr(b)
            }
            StmtKind::If(c, a, b) => {
                self.expr(c)?;
                self.stmt(a)?;
                if let Some(b) = b {
                    self.stmt(b)?;
                }
                Ok(())
            }
            StmtKind::Case(_, e, items) => {
                self.expr(e)?;
                for (vs, st) in items {
                    for v in vs.iter().flatten() {
                        self.expr(v)?;
                    }
                    self.stmt(st)?;
                }
                Ok(())
            }
            StmtKind::For(i, c, st, b) => {
                for x in i.iter().chain(st) {
                    self.stmt(x)?;
                }
                if let Some(c) = c {
                    self.expr(c)?;
                }
                self.stmt(b)
            }
            StmtKind::Foreach(e, _, b) => {
                self.expr(e)?;
                self.stmt(b)
            }
            StmtKind::While(e, b) | StmtKind::Repeat(e, b) | StmtKind::Wait(e, b) | StmtKind::DoWhile(b, e) => {
                self.expr(e)?;
                self.stmt(b)
            }
            StmtKind::Forever(b) => self.stmt(b),
            StmtKind::Timed(t, b) => {
                self.timing(t)?;
                self.stmt(b)
            }
            StmtKind::SysTask(_, args) => {
                for a in args.iter().flatten() {
                    self.expr(a)?;
                }
                Ok(())
            }
            StmtKind::Call(c, args) => {
                match &c.k {
                    ExprKind::Id(n) => self.name(n, Use::Call, c.loc)?,
                    ExprKind::Member(b, _) => self.head(b)?,
                    _ => {}
                }
                for a in args.iter().flatten() {
                    self.expr(a)?;
                }
                Ok(())
            }
            StmtKind::MethodCall(o, _, args) => {
                self.head(o)?;
                for a in args {
                    self.expr(a)?;
                }
                Ok(())
            }
            StmtKind::Return(Some(e)) => self.expr(e),
            StmtKind::Force(_, a, b) => {
                self.expr(a)?;
                if let Some(b) = b {
                    self.expr(b)?;
                }
                Ok(())
            }
            StmtKind::Trigger(e, _, d) => {
                self.expr(e)?;
                if let Some(d) = d {
                    self.expr(d)?;
                }
                Ok(())
            }
            StmtKind::Assert(e, a, b, ..) => {
                self.expr(e)?;
                for x in [a, b].into_iter().flatten() {
                    self.stmt(x)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// a simple name used as `u`. A subroutine call and a module /
    /// interface / program instance see the names of the whole scope; other
    /// references see the declarations that precede them, a later local
    /// declaration leaving an outer name visible (it is an error when there
    /// is none)
    fn name(&mut self, n: &str, u: Use, l: Loc) -> R {
        if self.locals.contains(n) {
            return Ok(());
        }
        let mut later = None;
        for sc in self.scopes.iter().rev() {
            let Some(&(k, at)) = sc.names.get(n) else { continue };
            let after = at > sc.pos;
            match (u, k) {
                (Use::Call, NK::Sub) => return Ok(()),
                (Use::Call, _) => return err(l, format!("{} is not a task or function: it names {} of this scope", n, what(k))),
                (Use::Type, NK::Inst) => return err(l, format!("{} is not a type: it names {} of this scope", n, what(k))),
                (_, NK::Inst | NK::Sub | NK::Other) => return Ok(()),
                _ if after => {
                    later.get_or_insert((k, at));
                    continue;
                }
                (Use::Type, NK::Gate) => return err(l, format!("{} is not a type: it names {} of this scope", n, what(k))),
                (Use::Value | Use::Head, NK::Gate) => return err(l, format!("{} names {} of this scope, which has no value", n, what(k))),
                _ => return Ok(()),
            }
        }
        // only declared later in this module: used before its declaration
        // (a type may have a forward typedef, which is not tracked here)
        match later {
            Some((NK::Data, _)) if !self.relaxed && !self.unit.contains(n) && !self.wild => err(l, format!("{} is used before its declaration", n)),
            _ => Ok(()),
        }
    }

    /// `.n`: a net or variable `n` must be visible
    fn implicit_conn(&mut self, n: &str, l: Loc) -> R {
        if self.scopes.iter().any(|s| s.names.contains_key(n)) {
            return self.name(n, Use::Value, l);
        }
        if self.unit.contains(n) || self.wild {
            return Ok(());
        }
        err(l, format!("implicit port connection .{}: there is no net or variable {} in this scope (.name does not declare an implicit net)", n, n))
    }
}

fn what(k: NK) -> &'static str {
    match k {
        NK::Data => "a net, variable or parameter",
        NK::Type => "a type",
        NK::Sub => "a task or function",
        NK::Gate => "a gate, switch or UDP instance",
        NK::Inst => "an instance",
        NK::Other => "a block",
    }
}

fn has_wild_import(items: &[Item]) -> bool {
    items.iter().any(|i| matches!(i, Item::Import(..)))
}

/// names declared anywhere in procedural code
fn stmt_locals(s: &Stmt, out: &mut HashSet<String>) {
    stmt_decl_names(s, out);
}
