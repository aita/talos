//! Semantic checks on the syntax tree that need no elaboration: rules of
//! IEEE 1800-2017 whose violation is a compile-time error (duplicate names,
//! illegal method qualifiers, out-of-block method declarations that do not
//! match their prototypes, illegal statements in a context ...).
//!
//! The checks look at the source as written, before parameters are
//! evaluated, so they only reject what is illegal whatever the parameter
//! values: a check that cannot decide stays silent.

use crate::ast::*;
use std::collections::{HashMap, HashSet};

pub struct CheckError {
    pub loc: Loc,
    pub msg: String,
}

type R = Result<(), CheckError>;

fn err(loc: Loc, msg: impl Into<String>) -> R {
    Err(CheckError { loc, msg: msg.into() })
}

/// all classes of the design by name (None: the name is declared more than once)
struct Classes<'a> {
    by_name: HashMap<&'a str, Option<&'a ClassDecl>>,
}

impl<'a> Classes<'a> {
    fn get(&self, n: &str) -> Option<&'a ClassDecl> {
        self.by_name.get(n).copied().flatten()
    }
    fn known(&self, n: &str) -> bool {
        self.by_name.contains_key(n)
    }
    /// the class named by a base class type (`B`, `p::B`, `B #(...)`)
    fn of_type(&self, dt: &DataType) -> Option<&'a ClassDecl> {
        match &dt.kind {
            TypeKind::Named(_, n) | TypeKind::ClassSpec(_, n, _) => self.get(n),
            _ => None,
        }
    }
    /// `sub` is `sup` or derives from it; None when unknown
    fn derives(&self, sub: &str, sup: &str) -> Option<bool> {
        let mut cur = sub.to_string();
        for _ in 0..64 {
            if cur == sup {
                return Some(true);
            }
            let c = self.get(&cur)?;
            match &c.extends {
                Some(b) => match &b.kind {
                    TypeKind::Named(_, n) | TypeKind::ClassSpec(_, n, _) => cur = n.clone(),
                    _ => return None,
                },
                None => return Some(false),
            }
        }
        None
    }
}

fn collect_classes<'a>(items: &'a [Item], out: &mut HashMap<&'a str, Option<&'a ClassDecl>>) {
    fn add<'a>(c: &'a ClassDecl, out: &mut HashMap<&'a str, Option<&'a ClassDecl>>) {
        match out.get(c.name.as_str()) {
            Some(_) => {
                out.insert(&c.name, None);
            }
            None => {
                out.insert(&c.name, Some(c));
            }
        }
        for it in &c.items {
            if let ClassItem::Class(n) = it {
                add(n, out);
            }
        }
    }
    for it in items {
        match it {
            Item::Class(c) => add(c, out),
            Item::GenFor(g) => collect_classes(&g.items, out),
            Item::GenIf(_, a, b) => {
                collect_classes(&a.items, out);
                if let Some(b) = b {
                    collect_classes(&b.items, out);
                }
            }
            Item::GenCase(_, arms) => {
                for (_, b) in arms {
                    collect_classes(&b.items, out);
                }
            }
            Item::GenBlock(b) => collect_classes(&b.items, out),
            _ => {}
        }
    }
}

pub fn check(mods: &[Module]) -> Result<(), CheckError> {
    let mut by_name = HashMap::new();
    for m in mods {
        collect_classes(&m.items, &mut by_name);
    }
    let cls = Classes { by_name };
    let mut ck = Checker { cls: &cls };
    for m in mods {
        ck.items(&m.items)?;
        for p in &m.ports {
            if let Some(dt) = &p.dt {
                ck.dtype(dt)?;
            }
        }
    }
    Ok(())
}

struct Checker<'a> {
    cls: &'a Classes<'a>,
}

/// context of a statement
#[derive(Clone, Copy, Default)]
struct SCtx {
    /// inside a fork-join
    in_fork: bool,
}

impl<'a> Checker<'a> {
    fn items(&mut self, items: &[Item]) -> R {
        // out-of-block method declarations: they must be in the scope of their class
        let local_classes: HashMap<&str, &ClassDecl> = items
            .iter()
            .filter_map(|i| if let Item::Class(c) = i { Some((c.name.as_str(), &**c)) } else { None })
            .collect();
        let mut bodies: HashSet<(String, String)> = HashSet::new();
        for it in items {
            if let Item::Func(f) = it {
                if let Some(cn) = &f.cls {
                    if cn.contains("::") {
                        continue;
                    }
                    match local_classes.get(cn.as_str()) {
                        Some(c) => self.extern_body(c, f)?,
                        None if self.cls.known(cn) => {
                            return err(f.loc, format!("the out-of-block declaration of {}::{} is not in the scope of class {}", cn, f.name, cn));
                        }
                        None => {
                            // a class from a package or a forward-declared type:
                            // not resolvable here
                        }
                    }
                    if !bodies.insert((cn.clone(), f.name.clone())) {
                        return err(f.loc, format!("{}::{} is defined more than once", cn, f.name));
                    }
                }
            }
        }
        for it in items {
            self.item(it)?;
        }
        Ok(())
    }

    fn gblock(&mut self, b: &GBlock) -> R {
        self.items(&b.items)
    }

    fn item(&mut self, it: &Item) -> R {
        match it {
            Item::Decl(d) => self.decl(d),
            Item::Param(p) => {
                if let Some(dt) = &p.dt {
                    self.dtype(dt)?;
                }
                if let Some(e) = &p.val {
                    self.rhs(e)?;
                }
                Ok(())
            }
            Item::Port(p) => {
                if let Some(dt) = &p.dt {
                    self.dtype(dt)?;
                }
                Ok(())
            }
            Item::ContAssign(a, b, _, _) => {
                self.rhs(a)?;
                self.rhs(b)
            }
            Item::Gate(_, _, insts, _) => {
                for (_, _, terms) in insts {
                    for t in terms {
                        self.expr(t)?;
                    }
                }
                Ok(())
            }
            Item::Defparam(lhs, v, l) => {
                if has_select(lhs) {
                    return err(*l, "a defparam target must be a parameter, not a select of it");
                }
                self.expr(v)
            }
            Item::Always(_, s) | Item::Initial(s) | Item::Final(s) => self.stmt(s, SCtx::default()),
            Item::Inst(i) => self.inst(i),
            Item::Func(f) => self.func(f, None),
            Item::GenFor(g) => self.items(&g.items),
            Item::GenIf(_, a, b) => {
                self.gblock(a)?;
                if let Some(b) = b {
                    self.gblock(b)?;
                }
                Ok(())
            }
            Item::GenCase(_, arms) => {
                for (_, b) in arms {
                    self.gblock(b)?;
                }
                Ok(())
            }
            Item::GenBlock(b) => self.gblock(b),
            Item::Typedef(_, dt, _) => self.dtype(dt),
            Item::Class(c) => self.class(c),
            _ => Ok(()),
        }
    }

    fn inst(&mut self, i: &Inst) -> R {
        let mut seen = HashSet::new();
        for (n, e) in &i.params {
            if let Some(n) = n {
                if !seen.insert(n.as_str()) {
                    return err(i.loc, format!("parameter {} of instance {} is assigned more than once", n, i.iname));
                }
            }
            self.expr(e)?;
        }
        let mut seen = HashSet::new();
        let mut wild = false;
        for c in &i.conns {
            match c {
                Conn::Named(n, e) => {
                    if !seen.insert(n.as_str()) {
                        return err(i.loc, format!("port {} of instance {} is connected more than once", n, i.iname));
                    }
                    if let Some(e) = e {
                        self.rhs(e)?;
                    }
                }
                Conn::Wild => {
                    if wild {
                        return err(i.loc, format!("`.*` appears more than once in the port connections of instance {}", i.iname));
                    }
                    wild = true;
                }
                Conn::Positional(e) => self.rhs(e)?,
            }
        }
        Ok(())
    }

    fn decl(&mut self, d: &Decl) -> R {
        self.dtype(&d.dt)?;
        if let Some(e) = &d.init {
            self.rhs(e)?;
        }
        Ok(())
    }

    /// struct / union members are unique
    fn dtype(&mut self, dt: &DataType) -> R {
        if let TypeKind::Struct { fields, union, .. } = &dt.kind {
            let mut seen = HashSet::new();
            for f in fields {
                if !seen.insert(f.name.as_str()) {
                    return err(dt.loc, format!("member {} is declared more than once in this {}", f.name, if *union { "union" } else { "struct" }));
                }
                self.dtype(&f.dt)?;
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------ classes

    fn class(&mut self, c: &ClassDecl) -> R {
        // class items share one name space (IEEE 1800-2017 8.3, 3.13)
        let mut names: HashMap<String, &'static str> = HashMap::new();
        let mut add = |n: &str, what: &'static str, l: Loc| -> R {
            if let Some(prev) = names.insert(n.to_string(), what) {
                return err(l, format!("{} is declared more than once in class {} (as a {} and as a {})", n, c.name, prev, what));
            }
            Ok(())
        };
        for p in &c.params {
            add(&p.name, "parameter", p.loc)?;
        }
        for it in &c.items {
            match it {
                ClassItem::Prop(d, ..) => add(&d.name, "property", d.loc)?,
                ClassItem::Method(f, ..) => add(&f.name, if f.is_task { "task" } else { "function" }, f.loc)?,
                ClassItem::Typedef(n, dt, _) => {
                    add(n, "type", dt.loc)?;
                    if let TypeKind::Enum(_, labels) = &dt.kind {
                        for (ln, _) in labels {
                            add(ln, "enum constant", dt.loc)?;
                        }
                    }
                }
                ClassItem::Param(p) => add(&p.name, "parameter", p.loc)?,
                ClassItem::Class(n) => add(&n.name, "class", n.loc)?,
                _ => {}
            }
        }
        let nonstatic: HashSet<&str> = c
            .items
            .iter()
            .filter_map(|it| match it {
                ClassItem::Prop(d, false, ..) => Some(d.name.as_str()),
                ClassItem::Method(f, _, _, false, ..) if f.name != "new" => Some(f.name.as_str()),
                _ => None,
            })
            .collect();
        for it in &c.items {
            match it {
                ClassItem::Prop(d, ..) => self.decl(d)?,
                ClassItem::Typedef(_, dt, _) => self.dtype(dt)?,
                ClassItem::Class(n) => self.class(n)?,
                ClassItem::Method(f, is_virtual, is_pure, is_static, _, _) => {
                    if f.name == "new" && *is_static {
                        return err(f.loc, format!("the constructor of class {} cannot be static", c.name));
                    }
                    if f.name == "new" && (*is_virtual || *is_pure) {
                        return err(f.loc, format!("the constructor of class {} cannot be virtual", c.name));
                    }
                    if *is_pure && !c.is_virtual && !c.is_iface {
                        return err(f.loc, format!("pure virtual method {} in class {}, which is not an abstract (virtual) class", f.name, c.name));
                    }
                    if matches!(f.name.as_str(), "rand_mode" | "constraint_mode" | "randomize") {
                        return err(f.loc, format!("{} is a built-in method and cannot be redefined (class {})", f.name, c.name));
                    }
                    if c.extends.is_none() && mentions(f, "super") {
                        return err(f.loc, format!("`super` used in class {}, which has no base class", c.name));
                    }
                    if *is_static {
                        self.static_method(c, f, &nonstatic)?;
                    }
                    self.override_check(c, f)?;
                    self.func(f, Some(c))?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// a static method has no `this`: it cannot use `this` nor the
    /// non-static members of its class (IEEE 1800-2017 8.10, 8.11)
    fn static_method(&mut self, c: &ClassDecl, f: &Func, nonstatic: &HashSet<&str>) -> R {
        if mentions(f, "this") {
            return err(f.loc, format!("`this` used in static method {}::{}", c.name, f.name));
        }
        // names declared in the method shadow the class members
        let mut local: HashSet<String> = f.args.iter().map(|a| a.name.clone()).collect();
        local.insert(f.name.clone());
        for d in &f.decls {
            local.insert(d.name.clone());
        }
        for s in &f.body {
            stmt_decl_names(s, &mut local);
        }
        let mut bad = None;
        for s in &f.body {
            visit_stmt_exprs(s, &mut |e| {
                if bad.is_some() {
                    return;
                }
                if let ExprKind::Id(n) = &e.k {
                    if nonstatic.contains(n.as_str()) && !local.contains(n.as_str()) {
                        bad = Some((e.loc, n.clone()));
                    }
                }
            });
        }
        if let Some((l, n)) = bad {
            return err(l, format!("non-static member {} used in static method {}::{}", n, c.name, f.name));
        }
        Ok(())
    }

    /// a method that overrides a virtual method keeps its prototype
    /// (IEEE 1800-2017 8.20)
    fn override_check(&mut self, c: &ClassDecl, f: &Func) -> R {
        if f.name == "new" {
            return Ok(());
        }
        let mut base = c.extends.as_ref().and_then(|b| self.cls.of_type(b));
        let mut nearest: Option<(&ClassDecl, &Func)> = None;
        let mut is_virtual = false;
        for _ in 0..64 {
            let Some(b) = base else { break };
            for it in &b.items {
                if let ClassItem::Method(bf, v, _, _, _, _) = it {
                    if bf.name == f.name {
                        if nearest.is_none() {
                            nearest = Some((b, bf));
                        }
                        is_virtual |= *v;
                    }
                }
            }
            base = b.extends.as_ref().and_then(|x| self.cls.of_type(x));
        }
        let Some((b, bf)) = nearest else { return Ok(()) };
        if !is_virtual || !b.params.is_empty() || !c.params.is_empty() {
            return Ok(());
        }
        let what = format!("{}::{} overrides virtual method {}::{} but", c.name, f.name, b.name, f.name);
        if bf.is_task != f.is_task {
            return err(f.loc, format!("{} is not of the same kind (task / function)", what));
        }
        if bf.args.len() != f.args.len() {
            return err(f.loc, format!("{} has {} arguments instead of {}", what, f.args.len(), bf.args.len()));
        }
        for (a, x) in bf.args.iter().zip(&f.args) {
            if a.dir != x.dir {
                return err(f.loc, format!("{} argument {} has direction {} instead of {}", what, x.name, x.dir, a.dir));
            }
            if self.type_conflict(&a.dt, &x.dt, false) || udims_conflict(&a.udims, &x.udims) {
                return err(f.loc, format!("{} argument {} has a different type", what, x.name));
            }
        }
        match (&bf.rtype, &f.rtype) {
            (None, Some(t)) | (Some(t), None) if !matches!(t.kind, TypeKind::Implicit) => {
                return err(f.loc, format!("{} its return type differs", what));
            }
            (Some(a), Some(x)) if self.type_conflict(a, x, true) => {
                return err(f.loc, format!("{} its return type differs", what));
            }
            _ => {}
        }
        Ok(())
    }

    /// an out-of-block method declaration matches its prototype (IEEE 1800-2017 8.24)
    fn extern_body(&mut self, c: &ClassDecl, f: &Func) -> R {
        let proto = c.items.iter().find_map(|it| match it {
            ClassItem::Method(p, _, _, _, ext, _) if p.name == f.name => Some((p, *ext)),
            _ => None,
        });
        let p = match proto {
            None => return err(f.loc, format!("class {} has no prototype for method {}", c.name, f.name)),
            Some((_, false)) => return err(f.loc, format!("method {}::{} is defined in the class: it has no extern prototype", c.name, f.name)),
            Some((p, true)) => p,
        };
        let what = format!("the out-of-block declaration of {}::{} does not match its prototype:", c.name, f.name);
        if p.is_task != f.is_task {
            return err(f.loc, format!("{} one is a task, the other a function", what));
        }
        if p.args.len() != f.args.len() {
            return err(f.loc, format!("{} {} arguments instead of {}", what, f.args.len(), p.args.len()));
        }
        for (a, x) in p.args.iter().zip(&f.args) {
            if a.name != x.name {
                return err(f.loc, format!("{} argument {} is named {} in the prototype", what, x.name, a.name));
            }
            if a.dir != x.dir {
                return err(f.loc, format!("{} argument {} has direction {} instead of {}", what, x.name, x.dir, a.dir));
            }
            if self.type_conflict(&a.dt, &x.dt, false) || udims_conflict(&a.udims, &x.udims) {
                return err(f.loc, format!("{} argument {} has a different type", what, x.name));
            }
        }
        if f.name != "new" {
            match (&p.rtype, &f.rtype) {
                (None, Some(t)) | (Some(t), None) if !matches!(t.kind, TypeKind::Implicit) => {
                    return err(f.loc, format!("{} the return type differs", what));
                }
                (Some(a), Some(x)) if self.type_conflict(a, x, false) => {
                    return err(f.loc, format!("{} the return type differs", what));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// two data types as written certainly differ (false when undecidable:
    /// typedef names, parameters, expressions); `covariant`: a class `b`
    /// derived from class `a` is accepted
    fn type_conflict(&self, a: &DataType, b: &DataType, covariant: bool) -> bool {
        use TypeKind::*;
        fn base(k: &str) -> &str {
            match k {
                "reg" => "logic",
                x => x,
            }
        }
        match (&a.kind, &b.kind) {
            (Base(x), Base(y)) => {
                if base(x) != base(y) {
                    return true;
                }
            }
            (Real, Base(_)) | (Base(_), Real) | (String, Base(_)) | (Base(_), String) | (Real, String) | (String, Real) => return true,
            (Named(_, x), Real) | (Real, Named(_, x)) if x == "shortreal" => return true,
            (Named(_, x), Base(_) | String) | (Base(_) | String, Named(_, x)) if x == "realtime" => return true,
            (Named(_, x), Named(_, y)) if x != y => {
                if x == "shortreal" || y == "shortreal" {
                    return true;
                }
                if self.cls.get(x).is_some() && self.cls.get(y).is_some() {
                    return !(covariant && self.cls.derives(y, x) == Some(true));
                }
                return false;
            }
            (Implicit, Implicit) => {}
            _ => return false,
        }
        if a.packed.len() != b.packed.len() {
            // `logic` vs `logic [0:0]` are the same: only literal widths decide
            return packed_width(a) != packed_width(b) && packed_width(a).is_some() && packed_width(b).is_some();
        }
        for ((m1, l1), (m2, l2)) in a.packed.iter().zip(&b.packed) {
            match (lit(m1), lit(l1), lit(m2), lit(l2)) {
                (Some(a1), Some(b1), Some(a2), Some(b2)) if (a1 - b1).abs() != (a2 - b2).abs() => return true,
                _ => {}
            }
        }
        false
    }

    // ------------------------------------------------------------ functions and statements

    fn func(&mut self, f: &Func, cls: Option<&ClassDecl>) -> R {
        // arguments by reference need an automatic subroutine (IEEE 1800-2017 13.5.2)
        if cls.is_none() && f.cls.is_none() && !f.automatic {
            if let Some(a) = f.args.iter().find(|a| a.refk > 0) {
                return err(f.loc, format!("argument {} of the static {} {} is passed by reference: the {} must be automatic", a.name, if f.is_task { "task" } else { "function" }, f.name, if f.is_task { "task" } else { "function" }));
            }
        }
        // a function's name is declared as its return variable in its scope
        // (IEEE 1800-2017 13.4.1)
        if !f.is_task && f.rtype.is_some() && f.name != "new" {
            for a in &f.args {
                if a.name == f.name {
                    return err(f.loc, format!("argument {} has the name of its function", a.name));
                }
            }
            for d in &f.decls {
                if d.name == f.name {
                    return err(d.loc, format!("{} is declared in function {}, whose name is its return variable", d.name, f.name));
                }
            }
            if let [Stmt { s: StmtKind::Block(Some(n), _, _), loc }] = f.body.as_slice() {
                if *n == f.name {
                    return err(*loc, format!("block {} has the name of its function", n));
                }
            }
        }
        for a in &f.args {
            self.dtype(&a.dt)?;
            if let Some(e) = &a.default {
                self.rhs(e)?;
            }
        }
        for d in &f.decls {
            self.decl(d)?;
        }
        for s in &f.body {
            self.stmt(s, SCtx::default())?;
        }
        Ok(())
    }

    fn stmt(&mut self, s: &Stmt, cx: SCtx) -> R {
        match &s.s {
            StmtKind::Block(_, decls, ss) => {
                for d in decls {
                    self.decl(d)?;
                }
                for x in ss {
                    self.stmt(x, cx)?;
                }
            }
            StmtKind::Fork(_, _, decls, ss) => {
                for d in decls {
                    self.decl(d)?;
                }
                let cx = SCtx { in_fork: true };
                for x in ss {
                    self.stmt(x, cx)?;
                }
            }
            StmtKind::Return(e) => {
                if cx.in_fork {
                    return err(s.loc, "`return` inside a fork-join block");
                }
                if let Some(e) = e {
                    self.rhs(e)?;
                }
            }
            StmtKind::Case(_, e, items) => {
                self.expr(e)?;
                let mut defaults = 0;
                for (vals, st) in items {
                    match vals {
                        None => {
                            defaults += 1;
                            if defaults > 1 {
                                return err(st.loc, "more than one default item in a case statement");
                            }
                        }
                        Some(vs) => {
                            for v in vs {
                                self.expr(v)?;
                            }
                        }
                    }
                    self.stmt(st, cx)?;
                }
            }
            StmtKind::Assign(a, b, _, _) => {
                self.rhs(a)?;
                self.rhs(b)?;
            }
            StmtKind::If(c, a, b) => {
                self.expr(c)?;
                self.stmt(a, cx)?;
                if let Some(b) = b {
                    self.stmt(b, cx)?;
                }
            }
            StmtKind::For(i, c, st, b) => {
                for x in i.iter().chain(st) {
                    self.stmt(x, cx)?;
                }
                if let Some(c) = c {
                    self.expr(c)?;
                }
                self.stmt(b, cx)?;
            }
            StmtKind::Foreach(e, _, b) => {
                self.expr(e)?;
                self.stmt(b, cx)?;
            }
            StmtKind::While(e, b) | StmtKind::Repeat(e, b) | StmtKind::Wait(e, b) => {
                self.expr(e)?;
                self.stmt(b, cx)?;
            }
            StmtKind::DoWhile(b, e) => {
                self.stmt(b, cx)?;
                self.expr(e)?;
            }
            StmtKind::Forever(b) | StmtKind::Timed(_, b) | StmtKind::Qualified(_, b) => self.stmt(b, cx)?,
            StmtKind::Assert(e, a, b, ..) => {
                self.expr(e)?;
                for x in [a, b].into_iter().flatten() {
                    self.stmt(x, cx)?;
                }
            }
            StmtKind::Call(f, args) => {
                self.expr(f)?;
                for a in args.iter().flatten() {
                    self.rhs(a)?;
                }
            }
            StmtKind::SysTask(n, args) => {
                if n == "$cast" && matches!(args.first(), Some(Some(Expr { k: ExprKind::Id(t), .. })) if t == "this") {
                    return err(s.loc, "`this` cannot be the destination of $cast");
                }
                for a in args.iter().flatten() {
                    self.rhs(a)?;
                }
            }
            StmtKind::MethodCall(o, _, args) => {
                self.expr(o)?;
                for a in args {
                    self.rhs(a)?;
                }
            }
            StmtKind::ExprStmt(e) | StmtKind::IncDec(e, _) => self.expr(e)?,
            StmtKind::Force(_, a, b) => {
                self.rhs(a)?;
                if let Some(b) = b {
                    self.rhs(b)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// an expression that is not the value of an assignment
    fn expr(&mut self, e: &Expr) -> R {
        self.expr_in(e, false)
    }

    /// the value or target of an assignment, or an argument
    fn rhs(&mut self, e: &Expr) -> R {
        self.expr_in(e, true)
    }

    fn expr_in(&mut self, e: &Expr, assign: bool) -> R {
        let mut r = Ok(());
        visit_expr(e, &mut |x| {
            if r.is_ok() {
                r = expr_rule(x);
            }
        });
        r?;
        stream_place(e, assign)
    }
}

/// checks on one expression node
fn expr_rule(e: &Expr) -> R {
    if let ExprKind::SysCall(n, args) = &e.k {
        if n == "$cast" && matches!(args.first(), Some(Some(Expr { k: ExprKind::Id(t), .. })) if t == "this") {
            return err(e.loc, "`this` cannot be the destination of $cast");
        }
    }
    if let ExprKind::Pattern(items) = &e.k {
        // assignment pattern keys (IEEE 1800-2017 10.9)
        let mut defaults = 0;
        let mut names = HashSet::new();
        let mut keys = HashSet::new();
        for it in items {
            match it {
                PatItem::Default(_) => {
                    defaults += 1;
                    if defaults > 1 {
                        return err(e.loc, "`default` appears more than once in an assignment pattern");
                    }
                }
                PatItem::Named(n, _) => {
                    if !names.insert(n.as_str()) {
                        return err(e.loc, format!("key {} appears more than once in an assignment pattern", n));
                    }
                }
                PatItem::Keyed(k, _) => {
                    if let ExprKind::Real(_) = k.k {
                        return err(e.loc, "an assignment pattern index key must be an integral constant, not a real");
                    }
                    if let Some(v) = lit(k) {
                        if !keys.insert(v) {
                            return err(e.loc, format!("index key {} appears more than once in an assignment pattern", v));
                        }
                    }
                }
                PatItem::Pos(_) => {}
            }
        }
    }
    Ok(())
}

/// a streaming concatenation is the value or target of an assignment,
/// the operand of a cast or an item of a streaming concatenation
/// (IEEE 1800-2017 11.4.14); arguments count as assignments
fn stream_place(e: &Expr, ok: bool) -> R {
    use ExprKind::*;
    match &e.k {
        Stream(_, _, items) => {
            if !ok {
                return err(e.loc, "a streaming concatenation used as an operand (it can only be assigned, cast or streamed)");
            }
            for x in items {
                stream_place(x, true)?;
            }
            Ok(())
        }
        Cast(_, a) => stream_place(a, true),
        NamedArg(_, Some(a)) => stream_place(a, ok),
        AssignX(a, b) => {
            stream_place(a, true)?;
            stream_place(b, true)
        }
        Call(f, args) => {
            stream_place(f, false)?;
            for a in args.iter().flatten() {
                stream_place(a, true)?;
            }
            Ok(())
        }
        SysCall(_, args) | ClassNew(args) => {
            for a in args.iter().flatten() {
                stream_place(a, true)?;
            }
            Ok(())
        }
        MethodCall(o, _, args) => {
            stream_place(o, false)?;
            for a in args {
                stream_place(a, true)?;
            }
            Ok(())
        }
        _ => {
            for c in children(e) {
                stream_place(c, false)?;
            }
            Ok(())
        }
    }
}

// ------------------------------------------------------------------ helpers

fn lit(e: &Expr) -> Option<i64> {
    match &e.k {
        ExprKind::Num(n) if n.fill.is_none() && n.b == num_bigint::BigUint::from(0u32) => i64::try_from(&n.a).ok(),
        ExprKind::Unop("-", x) => lit(x).map(|v| -v),
        _ => None,
    }
}

fn packed_width(t: &DataType) -> Option<i64> {
    let mut w = 1;
    for (m, l) in &t.packed {
        w *= (lit(m)? - lit(l)?).abs() + 1;
    }
    Some(w)
}

fn udims_conflict(a: &[UDim], b: &[UDim]) -> bool {
    if a.len() != b.len() {
        return true;
    }
    let size = |d: &UDim| -> Option<i64> {
        match d {
            UDim::Range(m, l) => Some((lit(m)? - lit(l)?).abs() + 1),
            UDim::Size(n) => lit(n),
            _ => None,
        }
    };
    for (x, y) in a.iter().zip(b) {
        let kind = |d: &UDim| match d {
            UDim::Range(..) | UDim::Size(_) => 0,
            UDim::Dyn => 1,
            UDim::Queue(_) => 2,
            UDim::Assoc(_) => 3,
        };
        if kind(x) != kind(y) {
            return true;
        }
        if let (Some(p), Some(q)) = (size(x), size(y)) {
            if p != q {
                return true;
            }
        }
    }
    false
}

fn has_select(e: &Expr) -> bool {
    match &e.k {
        ExprKind::Index(..) | ExprKind::Range(..) | ExprKind::IdxRange(..) => true,
        _ => false,
    }
}

/// the method body uses the identifier `n` (`this`, `super`)
fn mentions(f: &Func, n: &str) -> bool {
    let mut found = false;
    let mut look = |e: &Expr| {
        if matches!(&e.k, ExprKind::Id(x) if x == n) {
            found = true;
        }
    };
    for s in &f.body {
        visit_stmt_exprs(s, &mut look);
    }
    for d in &f.decls {
        if let Some(e) = &d.init {
            visit_expr(e, &mut look);
        }
    }
    found
}

/// names declared in blocks and loops of a statement
fn stmt_decl_names(s: &Stmt, out: &mut HashSet<String>) {
    visit_stmts(s, &mut |st| match &st.s {
        StmtKind::Block(_, d, _) | StmtKind::Fork(_, _, d, _) => {
            for x in d {
                out.insert(x.name.clone());
            }
        }
        StmtKind::Foreach(_, vs, _) => {
            for v in vs.iter().flatten() {
                out.insert(v.clone());
            }
        }
        StmtKind::For(init, ..) => {
            for i in init {
                if let StmtKind::Assign(Expr { k: ExprKind::Id(n), .. }, ..) = &i.s {
                    out.insert(n.clone());
                }
            }
        }
        _ => {}
    });
}

/// calls `f` on `s` and every statement nested in it
fn visit_stmts(s: &Stmt, f: &mut dyn FnMut(&Stmt)) {
    f(s);
    match &s.s {
        StmtKind::Block(_, _, ss) | StmtKind::Fork(_, _, _, ss) => {
            for x in ss {
                visit_stmts(x, f);
            }
        }
        StmtKind::If(_, a, b) => {
            visit_stmts(a, f);
            if let Some(b) = b {
                visit_stmts(b, f);
            }
        }
        StmtKind::Case(_, _, items) => {
            for (_, x) in items {
                visit_stmts(x, f);
            }
        }
        StmtKind::For(i, _, st, b) => {
            for x in i.iter().chain(st) {
                visit_stmts(x, f);
            }
            visit_stmts(b, f);
        }
        StmtKind::Foreach(_, _, b) | StmtKind::While(_, b) | StmtKind::Repeat(_, b) | StmtKind::Wait(_, b) | StmtKind::DoWhile(b, _) | StmtKind::Forever(b) | StmtKind::Timed(_, b) | StmtKind::Qualified(_, b) => visit_stmts(b, f),
        StmtKind::Assert(_, a, b, ..) => {
            for x in [a, b].into_iter().flatten() {
                visit_stmts(x, f);
            }
        }
        _ => {}
    }
}

/// calls `f` on every expression node of `s` and its nested statements
fn visit_stmt_exprs(s: &Stmt, f: &mut dyn FnMut(&Expr)) {
    visit_stmts(s, &mut |st| {
        let mut go = |e: &Expr| visit_expr(e, f);
        match &st.s {
            StmtKind::Block(_, d, _) | StmtKind::Fork(_, _, d, _) => {
                for x in d {
                    if let Some(e) = &x.init {
                        go(e);
                    }
                }
            }
            StmtKind::Assign(a, b, _, t) => {
                go(a);
                go(b);
                if let Some(Timing::Delay(e)) = t {
                    go(e);
                }
            }
            StmtKind::IncDec(e, _) | StmtKind::ExprStmt(e) | StmtKind::If(e, ..) | StmtKind::Foreach(e, ..) | StmtKind::While(e, _) | StmtKind::DoWhile(_, e) | StmtKind::Repeat(e, _) | StmtKind::Wait(e, _) | StmtKind::Assert(e, ..) => go(e),
            StmtKind::Return(Some(e)) => go(e),
            StmtKind::Case(_, e, items) => {
                go(e);
                for v in items.iter().filter_map(|x| x.0.as_ref()).flatten() {
                    go(v);
                }
            }
            StmtKind::For(_, Some(c), ..) => go(c),
            StmtKind::SysTask(_, args) => {
                for a in args.iter().flatten() {
                    go(a);
                }
            }
            StmtKind::Call(c, args) => {
                go(c);
                for a in args.iter().flatten() {
                    go(a);
                }
            }
            StmtKind::MethodCall(o, _, args) => {
                go(o);
                for a in args {
                    go(a);
                }
            }
            StmtKind::Force(_, a, b) => {
                go(a);
                if let Some(b) = b {
                    go(b);
                }
            }
            StmtKind::Trigger(e, _, d) => {
                go(e);
                if let Some(d) = d {
                    go(d);
                }
            }
            _ => {}
        }
    });
}

/// calls `f` on `e` and every expression nested in it
pub fn visit_expr(e: &Expr, f: &mut dyn FnMut(&Expr)) {
    f(e);
    for c in children(e) {
        visit_expr(c, f);
    }
}

/// the expressions directly nested in `e`
fn children(e: &Expr) -> Vec<&Expr> {
    use ExprKind::*;
    let mut out: Vec<&Expr> = Vec::new();
    match &e.k {
        Index(a, b) | Binop(_, a, b) | ValRange(a, b) | AssignX(a, b) | With(a, b) => {
            out.push(a);
            out.push(b);
        }
        Range(a, b, c) | IdxRange(a, b, c, _) | Cond(a, b, c) => {
            out.push(a);
            out.push(b);
            out.push(c);
        }
        Member(a, _) | Unop(_, a) | IncDec(a, _, _) | NewCopy(a) | RandWith(a, _, _) => out.push(a),
        Concat(v) => out.extend(v.iter()),
        Repl(a, v) | Inside(a, v) | MethodCall(a, _, v) => {
            out.push(a);
            out.extend(v.iter());
        }
        Call(a, v) => {
            out.push(a);
            out.extend(v.iter().flatten());
        }
        SysCall(_, v) | ClassNew(v) => out.extend(v.iter().flatten()),
        Cast(c, a) => {
            if let crate::ast::Cast::Width(w) = &**c {
                out.push(w);
            }
            out.push(a);
        }
        Pattern(items) => {
            for it in items {
                match it {
                    PatItem::Pos(x) | PatItem::Named(_, x) | PatItem::Default(x) => out.push(x),
                    PatItem::Keyed(k, x) => {
                        out.push(k);
                        out.push(x);
                    }
                }
            }
        }
        Stream(_, sz, v) => {
            if let Some(s) = sz {
                out.push(s);
            }
            out.extend(v.iter());
        }
        New(a, b) => {
            out.push(a);
            if let Some(b) = b {
                out.push(b);
            }
        }
        NamedArg(_, Some(a)) => out.push(a),
        _ => {}
    }
    out
}
