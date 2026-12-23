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

pub(crate) type R = Result<(), CheckError>;

pub(crate) fn err(loc: Loc, msg: impl Into<String>) -> R {
    Err(CheckError { loc, msg: msg.into() })
}

/// go on after an error while errors are collected (diag.rs)
pub(crate) fn keep(r: R) -> R {
    match r {
        Err(e) if crate::diag::push(e.loc, &e.msg) => Ok(()),
        r => r,
    }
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

/// IEEE 1800-2017 8.19: a static constant property is assigned only by its
/// declaration; an instance constant only by its declaration or, when it
/// has no initializer, by the constructor
fn const_props(c: &ClassDecl, f: &Func) -> R {
    let consts: HashMap<&str, bool> = c
        .items
        .iter()
        .filter_map(|it| match it {
            ClassItem::Prop(d, is_static, ..) if d.is_const => Some((d.name.as_str(), *is_static || d.init.is_some() || f.name != "new")),
            _ => None,
        })
        .collect();
    if consts.is_empty() {
        return Ok(());
    }
    let mut local: HashSet<String> = f.args.iter().map(|a| a.name.clone()).collect();
    for d in &f.decls {
        local.insert(d.name.clone());
    }
    for s in &f.body {
        stmt_decl_names(s, &mut local);
    }
    let target = |e: &Expr| -> Option<String> {
        let mut b = e;
        loop {
            match &b.k {
                ExprKind::Index(x, _) | ExprKind::Range(x, ..) | ExprKind::IdxRange(x, ..) => b = x,
                ExprKind::Member(x, n) => match &x.k {
                    ExprKind::Id(t) if t == "this" => return Some(n.clone()),
                    _ => b = x,
                },
                ExprKind::Id(n) if !local.contains(n) => return Some(n.clone()),
                ExprKind::Scoped(cn, n) if *cn == c.name => return Some(n.clone()),
                _ => return None,
            }
        }
    };
    let mut bad = None;
    for s in &f.body {
        visit_stmts(s, &mut |st| {
            let lhs = match &st.s {
                StmtKind::Assign(a, ..) | StmtKind::OpAssign(a, ..) | StmtKind::IncDec(a, _) => a,
                _ => return,
            };
            if let Some(n) = target(lhs) {
                if consts.get(n.as_str()) == Some(&true) && bad.is_none() {
                    bad = Some((st.loc, n));
                }
            }
        });
    }
    if let Some((l, n)) = bad {
        return err(l, format!("{} is a constant property of class {} and cannot be assigned here", n, c.name));
    }
    Ok(())
}

/// the modport members visible through the interface port `pn` of module
/// `m` that names no modport: those of a port with a modport of an
/// instantiating module it is connected to (forwarded) by name
fn inherited_modport<'a>(m: &Module, pn: &str, ifaces: &HashMap<&str, &'a Module>, mods: &HashMap<&str, &'a Module>, depth: usize) -> Option<HashMap<&'a str, &'static str>> {
    if depth > 16 {
        return None;
    }
    let idx = m.ports.iter().position(|p| p.name == pn)?;
    for pm in mods.values() {
        for it in &pm.items {
            let Item::Inst(i) = it else { continue };
            if i.mname != m.name {
                continue;
            }
            let mut actual = None;
            for (k, c) in i.conns.iter().enumerate() {
                match c {
                    Conn::Named(n, Some(e)) if n == pn => actual = Some(e),
                    Conn::Positional(e) if k == idx => actual = Some(e),
                    _ => {}
                }
            }
            let Some(ExprKind::Id(an)) = actual.map(|e| &e.k) else { continue };
            let Some(pp) = pm.ports.iter().find(|p| p.name == *an) else { continue };
            let Some((iname, mp)) = &pp.iface else { continue };
            let found = match mp {
                Some(mp) => ifaces.get(iname.as_str()).and_then(|idef| {
                    idef.items.iter().find_map(|it| match it {
                        Item::Modport(v) => v.iter().find(|d| d.name == *mp).map(|d| d.ports.iter().map(|(n, k)| (n.as_str(), *k)).collect()),
                        _ => None,
                    })
                }),
                None => inherited_modport(pm, an, ifaces, mods, depth + 1),
            };
            if found.is_some() {
                return found;
            }
        }
    }
    None
}

/// IEEE 1800-2017 25.3 - 25.5: an interface port names a declared
/// interface (and one of its modports); the actual connected to it is an
/// instance (or interface port) of that interface; through a modport, only
/// the listed members are visible and an `input` member is not written
fn iface_ports(m: &Module, ifaces: &HashMap<&str, &Module>, mods: &HashMap<&str, &Module>) -> R {
    // port -> (interface, members of its modport: name -> direction)
    let mut ports: HashMap<&str, (&str, Option<HashMap<&str, &str>>)> = HashMap::new();
    for p in &m.ports {
        let Some((iname, mp)) = &p.iface else { continue };
        if iname == "interface" {
            continue;
        }
        let Some(idef) = ifaces.get(iname.as_str()) else {
            if mods.contains_key(iname.as_str()) {
                return err(p.loc, format!("interface port {}: {} is not an interface", p.name, iname));
            }
            return err(p.loc, format!("interface port {}: unknown interface type {}", p.name, iname));
        };
        let members = match mp {
            // a port without a modport connected to a port with one keeps
            // its restriction (25.5)
            None => inherited_modport(m, &p.name, ifaces, mods, 0),
            Some(mp) => {
                let found = idef.items.iter().find_map(|it| match it {
                    Item::Modport(v) => v.iter().find(|d| d.name == *mp),
                    _ => None,
                });
                match found {
                    Some(d) => Some(d.ports.iter().map(|(n, k)| (n.as_str(), *k)).collect()),
                    None => return err(p.loc, format!("interface port {}: interface {} has no modport {}", p.name, iname, mp)),
                }
            }
        };
        ports.insert(p.name.as_str(), (iname.as_str(), members));
    }
    // the actuals of the interface ports of the instances in `m`
    check_iface_actuals(m, &m.items, ifaces, mods, &ports)?;
    if ports.values().all(|(_, mp)| mp.is_none()) {
        return Ok(());
    }
    let vars_of = |iname: &str| -> HashSet<&str> {
        ifaces.get(iname).map(|d| d.items.iter().filter_map(|it| if let Item::Decl(x) = it { Some(x.name.as_str()) } else { None }).collect()).unwrap_or_default()
    };
    // `port.member` accesses: (port, member, written, location)
    let mut bad: Option<(Loc, String)> = None;
    let mut look = |e: &Expr, written: bool, local: &HashSet<String>| {
        visit_expr(e, &mut |x| {
            if bad.is_some() {
                return;
            }
            if let ExprKind::Member(b, mem) = &x.k {
                // an element of an interface port array: `bus[0].m`
                let mut b = &**b;
                while let ExprKind::Index(y, _) = &b.k {
                    b = y;
                }
                if let ExprKind::Id(pn) = &b.k {
                    if local.contains(pn) {
                        return;
                    }
                    if let Some((iname, Some(mp))) = ports.get(pn.as_str()) {
                        match mp.get(mem.as_str()) {
                            None if vars_of(iname).contains(mem.as_str()) => {
                                bad = Some((x.loc, format!("interface member {} is not listed in the modport of port {}", mem, pn)));
                            }
                            Some(&"input") if written && std::ptr::eq(x, e) => {
                                bad = Some((x.loc, format!("{}.{} is an input of the modport of port {} and cannot be written", pn, mem, pn)));
                            }
                            _ => {}
                        }
                    }
                }
            }
        });
    };
    let lhs_base = |e: &Expr| -> Expr {
        let mut b = e;
        while let ExprKind::Index(x, _) | ExprKind::Range(x, ..) | ExprKind::IdxRange(x, ..) = &b.k {
            b = x;
        }
        b.clone()
    };
    let none = HashSet::new();
    for it in &m.items {
        match it {
            Item::ContAssign(a, b, _, _) => {
                look(&lhs_base(a), true, &none);
                look(a, false, &none);
                look(b, false, &none);
            }
            Item::Always(_, st) | Item::Initial(st) | Item::Final(st) => {
                let mut local = HashSet::new();
                stmt_decl_names(st, &mut local);
                visit_stmts(st, &mut |x| match &x.s {
                    StmtKind::Assign(a, ..) | StmtKind::OpAssign(a, ..) | StmtKind::IncDec(a, _) | StmtKind::Force(_, a, _) => look(&lhs_base(a), true, &local),
                    _ => {}
                });
                visit_stmt_exprs(st, &mut |x| look(x, false, &local));
            }
            _ => {}
        }
    }
    match bad {
        Some((l, msg)) => err(l, msg),
        None => Ok(()),
    }
}

/// IEEE 1800-2017 13.4.3: a constant function calls only constant functions
/// of its module or of a package: a function that calls a function through a
/// hierarchical name (`m.f(...)`) cannot be called in a parameter value
fn const_funcs(m: &Module, mods: &HashMap<&str, &Module>) -> R {
    let funcs: HashMap<&str, &Func> = m.items.iter().filter_map(|it| if let Item::Func(f) = it { (f.cls.is_none() && !f.is_task).then_some((f.name.as_str(), f)) } else { None }).collect();
    if funcs.is_empty() {
        return Ok(());
    }
    let insts: HashSet<&str> = m.items.iter().filter_map(|it| if let Item::Inst(i) = it { Some(i.iname.as_str()) } else { None }).collect();
    // calls of a function body: (hierarchical callee, local callees)
    let calls = |f: &Func| -> (Option<(Loc, String)>, Vec<String>) {
        let mut hier = None;
        let mut local = Vec::new();
        for st in &f.body {
            visit_stmt_exprs(st, &mut |x| {
                let callee = match &x.k {
                    ExprKind::Call(c, _) => match &c.k {
                        ExprKind::Member(b, fname) => Some((&**b, fname)),
                        ExprKind::Id(n) => {
                            local.push(n.clone());
                            None
                        }
                        _ => None,
                    },
                    ExprKind::MethodCall(b, fname, _) => Some((&**b, fname)),
                    _ => None,
                };
                if let Some((b, fname)) = callee {
                    if let ExprKind::Id(h) = &b.k {
                        if hier.is_none() && (insts.contains(h.as_str()) || mods.get(h.as_str()).is_some_and(|x| x.kind != UnitKind::Package)) {
                            hier = Some((x.loc, format!("{}.{}", h, fname)));
                        }
                    }
                }
            });
        }
        (hier, local)
    };
    // non-constant functions and why, to a fixpoint over local calls
    let mut bad: HashMap<&str, String> = HashMap::new();
    let info: HashMap<&str, (Option<(Loc, String)>, Vec<String>)> = funcs.iter().map(|(n, f)| (*n, calls(f))).collect();
    for (n, (h, _)) in &info {
        if let Some((_, h)) = h {
            bad.insert(n, format!("it calls {} through a hierarchical name", h));
        }
    }
    loop {
        let mut more = Vec::new();
        for (n, (_, loc)) in &info {
            if bad.contains_key(n) {
                continue;
            }
            if let Some(c) = loc.iter().find(|c| bad.contains_key(c.as_str())) {
                more.push((*n, format!("it calls {}, which is not a constant function", c)));
            }
        }
        if more.is_empty() {
            break;
        }
        bad.extend(more);
    }
    if bad.is_empty() {
        return Ok(());
    }
    let params = m.params.iter().chain(m.items.iter().filter_map(|it| if let Item::Param(p) = it { Some(p) } else { None }));
    for p in params {
        let Some(v) = &p.val else { continue };
        let mut found = None;
        visit_expr(v, &mut |x| {
            if let ExprKind::Call(c, _) = &x.k {
                if let ExprKind::Id(n) = &c.k {
                    if found.is_none() {
                        if let Some(why) = bad.get(n.as_str()) {
                            found = Some(format!("{} is not a constant function ({}): it cannot be called in the value of parameter {}", n, why, p.name));
                        }
                    }
                }
            }
        });
        if let Some(msg) = found {
            return err(p.loc, msg);
        }
    }
    Ok(())
}

/// the actual of an interface port is an instance of its interface
fn check_iface_actuals(m: &Module, items: &[Item], ifaces: &HashMap<&str, &Module>, mods: &HashMap<&str, &Module>, ports: &HashMap<&str, (&str, Option<HashMap<&str, &str>>)>) -> R {
    // the interface instances of `m` (top-level items) by name
    let insts: HashMap<&str, &str> = m.items.iter().filter_map(|it| if let Item::Inst(i) = it { ifaces.contains_key(i.mname.as_str()).then_some((i.iname.as_str(), i.mname.as_str())) } else { None }).collect();
    for it in items {
        let Item::Inst(i) = it else { continue };
        let Some(cm) = mods.get(i.mname.as_str()) else { continue };
        for (k, c) in i.conns.iter().enumerate() {
            let (p, e) = match c {
                Conn::Named(n, Some(e)) => (cm.ports.iter().find(|p| p.name == *n), e),
                Conn::Positional(e) => (cm.ports.get(k), e),
                _ => continue,
            };
            let Some(p) = p else { continue };
            let Some((want, _)) = &p.iface else { continue };
            let ExprKind::Id(a) = &e.k else { continue };
            let got = insts.get(a.as_str()).copied().or_else(|| ports.get(a.as_str()).map(|x| x.0));
            if let Some(got) = got {
                if want != "interface" && got != want {
                    return err(i.loc, format!("interface port {} of {} expects interface {}, but {} is a {}", p.name, i.iname, want, a, got));
                }
            }
        }
    }
    Ok(())
}

/// the names an item declares (`*` for a package import)
fn item_names(it: &Item, out: &mut HashMap<String, ()>) {
    fn labels(dt: &DataType, out: &mut HashMap<String, ()>) {
        if let TypeKind::Enum(_, ls) = &dt.kind {
            for (n, _) in ls {
                out.insert(n.clone(), ());
            }
        }
    }
    match it {
        Item::Decl(d) => {
            out.insert(d.name.clone(), ());
            labels(&d.dt, out);
        }
        Item::Param(p) => {
            out.insert(p.name.clone(), ());
        }
        Item::Typedef(n, dt, _) => {
            out.insert(n.clone(), ());
            labels(dt, out);
        }
        Item::Import(..) => {
            out.insert("*".into(), ());
        }
        Item::Class(c) => {
            out.insert(c.name.clone(), ());
        }
        Item::Func(f) => {
            out.insert(f.name.clone(), ());
        }
        _ => {}
    }
}

pub fn check(mods: &[Module], relaxed_order: bool) -> Result<(), CheckError> {
    let mut by_name = HashMap::new();
    for m in mods {
        collect_classes(&m.items, &mut by_name);
    }
    let cls = Classes { by_name };
    let mut ck = Checker { cls: &cls, in_gen: false, subs: Vec::new(), in_class: Vec::new() };
    // the subroutines of the compilation unit
    for m in mods.iter().filter(|m| m.name == "$unit") {
        ck.subs.push(sub_kinds(&m.items));
    }
    // names of the compilation unit
    let mut unit = HashSet::new();
    for m in mods.iter().filter(|m| m.name == "$unit") {
        let mut names = HashMap::new();
        for it in &m.items {
            item_names(it, &mut names);
        }
        unit.extend(names.into_keys());
    }
    let udps: HashSet<String> = mods.iter().filter(|m| m.kind == UnitKind::Primitive).map(|m| m.name.clone()).collect();
    for m in mods {
        if m.name != "$unit" && m.kind != UnitKind::Primitive {
            keep(crate::check_names::Names::module(m, &unit, &udps, relaxed_order))?;
        }
    }
    let ifaces: HashMap<&str, &Module> = mods.iter().filter(|m| m.kind == UnitKind::Interface).map(|m| (m.name.as_str(), m)).collect();
    let by_name: HashMap<&str, &Module> = mods.iter().map(|m| (m.name.as_str(), m)).collect();
    for m in mods {
        keep(iface_ports(m, &ifaces, &by_name))?;
        keep(const_funcs(m, &by_name))?;
    }
    for m in mods {
        if m.kind == UnitKind::Interface {
            // IEEE 1800-2017 25.9: a virtual interface cannot be an item of an interface
            if let Some(d) = m.items.iter().find_map(|i| match i {
                Item::Decl(d) if matches!(d.dt.kind, TypeKind::VirtualIf(_)) => Some(d),
                _ => None,
            }) {
                return err(d.loc, format!("virtual interface {} cannot be declared as an item of interface {}", d.name, m.name));
            }
        }
        keep(ck.items(&m.items))?;
        for p in &m.ports {
            if let Some(dt) = &p.dt {
                keep(ck.dtype(dt))?;
            }
        }
    }
    Ok(())
}

struct Checker<'a> {
    cls: &'a Classes<'a>,
    /// inside a generate block
    in_gen: bool,
    /// the tasks (true) and functions (false) of the enclosing scopes, the
    /// innermost last
    subs: Vec<HashMap<String, bool>>,
    /// the classes whose bodies (or out-of-block method bodies) enclose
    /// the current item, the innermost last
    in_class: Vec<String>,
}

/// the tasks (true) and functions (false) declared by `items`
fn sub_kinds(items: &[Item]) -> HashMap<String, bool> {
    let mut m = HashMap::new();
    for it in items {
        match it {
            Item::Func(f) if f.cls.is_none() => {
                m.insert(f.name.clone(), f.is_task);
            }
            Item::DpiImport(d) => {
                m.insert(d.func.name.clone(), d.func.is_task);
            }
            _ => {}
        }
    }
    m
}

/// IEEE 1800-2017 13.4: a function executes in zero time: it cannot
/// contain a timing control, a wait, a fork-join / fork-join_any nor
/// enable a task (statements of a fork-join_none run as a separate process,
/// 13.4.4). 9.2.3: the statements of a final procedure are those allowed in
/// a function. `is_task` tells whether a called name is a task.
fn zero_time(s: &Stmt, is_task: &dyn Fn(&str) -> Option<bool>) -> Option<(Loc, &'static str)> {
    fn go(s: &Stmt, is_task: &dyn Fn(&str) -> Option<bool>, out: &mut Option<(Loc, &'static str)>) {
        if out.is_some() {
            return;
        }
        let bad = match &s.s {
            StmtKind::Timed(..) | StmtKind::Assign(_, _, false, Some(_)) => Some("a timing control"),
            StmtKind::Wait(..) => Some("a wait statement"),
            StmtKind::WaitFork => Some("a wait fork statement"),
            StmtKind::Fork(k, ..) if *k != "join_none" => Some("a fork-join block"),
            StmtKind::Call(Expr { k: ExprKind::Id(n), .. }, _) if is_task(n) == Some(true) => Some("a task call"),
            _ => None,
        };
        if bad.is_some() {
            *out = bad.map(|b| (s.loc, b));
            return;
        }
        match &s.s {
            StmtKind::Fork(..) => {}
            StmtKind::Block(_, _, ss) => ss.iter().for_each(|x| go(x, is_task, out)),
            StmtKind::If(_, a, b) => {
                go(a, is_task, out);
                if let Some(b) = b {
                    go(b, is_task, out);
                }
            }
            StmtKind::Case(_, _, items) => items.iter().for_each(|(_, x)| go(x, is_task, out)),
            StmtKind::CaseMatches(_, _, items) => items.iter().for_each(|(_, x)| go(x, is_task, out)),
            StmtKind::For(i, _, st, b) => {
                i.iter().chain(st).for_each(|x| go(x, is_task, out));
                go(b, is_task, out);
            }
            StmtKind::Foreach(_, _, b) | StmtKind::While(_, b) | StmtKind::Repeat(_, b) | StmtKind::DoWhile(b, _) | StmtKind::Forever(b) => go(b, is_task, out),
            StmtKind::Assert(_, a, b, ..) => {
                for x in [a, b].into_iter().flatten() {
                    go(x, is_task, out);
                }
            }
            _ => {}
        }
    }
    let mut out = None;
    go(s, is_task, &mut out);
    out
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
                        None if !items.iter().any(|i| matches!(i, Item::Typedef(n, ..) if n == cn)) => {
                            // IEEE 1800-2017 8.24: the class_scope of an
                            // out-of-block declaration names a declared class
                            return err(f.loc, format!("the out-of-block declaration {}::{} names {}, which is not a class", cn, f.name, cn));
                        }
                        None => {
                            // a type alias: not resolvable here
                        }
                    }
                    if !bodies.insert((cn.clone(), f.name.clone())) {
                        return err(f.loc, format!("{}::{} is defined more than once", cn, f.name));
                    }
                }
            }
        }
        // IEEE 1800-2017 6.20.5: a specparam cannot be used in the value
        // of a module parameter
        let specs: HashSet<&str> = items.iter().filter_map(|i| if let Item::Param(p) = i { p.spec.then_some(p.name.as_str()) } else { None }).collect();
        if !specs.is_empty() {
            for it in items {
                if let Item::Param(p) = it {
                    if let (false, Some(v)) = (p.spec, &p.val) {
                        let mut bad = None;
                        visit_expr(v, &mut |e| {
                            if let ExprKind::Id(n) = &e.k {
                                if bad.is_none() && specs.contains(n.as_str()) {
                                    bad = Some(n.clone());
                                }
                            }
                        });
                        if let Some(n) = bad {
                            return err(p.loc, format!("specparam {} cannot be used in the value of parameter {}", n, p.name));
                        }
                    }
                }
            }
        }
        self.subs.push(sub_kinds(items));
        let r = items.iter().try_for_each(|it| self.item(it));
        self.subs.pop();
        r
    }

    /// whether a subroutine called by name from a module scope (or from a
    /// method of `cls`) is a task; None when unknown
    fn task_kind(&self, n: &str, cls: Option<&ClassDecl>) -> Option<bool> {
        let mut c = cls;
        for _ in 0..64 {
            let Some(cd) = c else { break };
            for it in &cd.items {
                match it {
                    ClassItem::Method(f, ..) if f.name == n => return Some(f.is_task),
                    ClassItem::Prop(d, ..) if d.name == n => return None,
                    _ => {}
                }
            }
            c = cd.extends.as_ref().and_then(|b| self.cls.of_type(b));
            if c.is_none() && cd.extends.is_some() {
                // a base class that cannot be resolved here
                return None;
            }
        }
        self.subs.iter().rev().find_map(|m| m.get(n).copied())
    }

    /// the body of a function or a final procedure runs in zero time
    fn zero_time_body(&self, body: &[Stmt], cls: Option<&ClassDecl>, what: &str) -> R {
        let is_task = |n: &str| self.task_kind(n, cls);
        for s in body {
            if let Some((l, bad)) = zero_time(s, &is_task) {
                return err(l, format!("{} cannot contain {} (it executes in zero time)", what, bad));
            }
        }
        Ok(())
    }

    fn gblock(&mut self, b: &GBlock) -> R {
        let save = std::mem::replace(&mut self.in_gen, true);
        let r = self.items(&b.items);
        self.in_gen = save;
        r
    }

    fn item(&mut self, it: &Item) -> R {
        match it {
            Item::Decl(d) => self.decl(d),
            // IEEE 1800-2017 A.1.4: specparams and specify blocks are module
            // items, not generate items
            Item::Param(p) if p.spec && self.in_gen => err(p.loc, format!("specparam {} declared in a generate block", p.name)),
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
            Item::Final(s) => {
                self.zero_time_body(std::slice::from_ref(s), None, "a final procedure")?;
                self.stmt(s, SCtx::default())
            }
            Item::Always(_, s) | Item::Initial(s) => {
                checker_places(s)?;
                self.stmt(s, SCtx::default())
            }
            Item::Checker(d) => {
                let save = std::mem::replace(&mut self.in_gen, false);
                let r = self.items(&d.unit.items);
                self.in_gen = save;
                r
            }
            Item::Inst(i) => self.inst(i),
            Item::Func(f) => {
                // an out-of-block method body is in the scope of its class
                let cn = f.cls.as_ref().map(|c| c.rsplit("::").next().unwrap_or(c).to_string());
                if let Some(c) = &cn {
                    self.in_class.push(c.clone());
                }
                let r = self.func(f, None);
                if cn.is_some() {
                    self.in_class.pop();
                }
                r
            }
            Item::GenFor(g) => {
                let save = std::mem::replace(&mut self.in_gen, true);
                let r = self.items(&g.items);
                self.in_gen = save;
                r
            }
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
                Conn::Empty => {}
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
                // IEEE 1800-2017 25.9: a virtual interface cannot be a member of a union
                if *union && matches!(f.dt.kind, TypeKind::VirtualIf(_)) {
                    return err(dt.loc, format!("member {} of a union cannot be a virtual interface", f.name));
                }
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
        self.in_class.push(c.name.clone());
        let r = self.class_body(c);
        self.in_class.pop();
        r
    }

    fn class_body(&mut self, c: &ClassDecl) -> R {
        self.iface_inheritance(c)?;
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
        self.override_specs(c)?;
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
                    const_props(c, f)?;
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

    /// `:initial`, `:extends` and `:final` of methods, constraints and
    /// classes (IEEE 1800-2023 8.20)
    fn override_specs(&mut self, c: &ClassDecl) -> R {
        // the base classes, nearest first, and whether all of them are known
        let mut bases: Vec<&ClassDecl> = Vec::new();
        let mut known = true;
        let mut todo: Vec<&DataType> = c.extends.iter().chain(&c.ifaces).collect();
        while let Some(t) = if todo.is_empty() { None } else { Some(todo.remove(0)) } {
            match self.cls.of_type(t) {
                Some(b) if bases.len() < 256 && b.name != c.name => {
                    bases.push(b);
                    todo.extend(b.extends.iter().chain(&b.ifaces));
                }
                _ => known = false,
            }
        }
        if let Some(b) = c.extends.as_ref().and_then(|t| self.cls.of_type(t)).filter(|b| b.is_final) {
            return err(c.loc, format!("class {} extends class {}, which is declared :final", c.name, b.name));
        }
        // the members `n` of class `b`: Some(virtual)
        let member = |b: &ClassDecl, n: &str, cons: bool| {
            b.items.iter().find_map(|it| match it {
                ClassItem::Method(f, v, p, ..) if !cons && f.name == n => Some(*v || *p),
                ClassItem::Constraint(m, ..) | ClassItem::ConsProto(m, ..) if cons && m == n => Some(true),
                _ => None,
            })
        };
        for it in &c.items {
            let (n, cons, l) = match it {
                ClassItem::Method(f, ..) if f.name != "new" => (&f.name, false, f.loc),
                ClassItem::Constraint(n, ..) => (n, true, c.loc),
                ClassItem::ConsProto(n, _, _, _, l) => (n, true, *l),
                _ => continue,
            };
            let spec = |k: &ClassDecl| k.overs.iter().find(|o| o.0 == *n && o.1 == cons).map(|o| (o.2, o.3));
            let (o, l) = spec(c).unwrap_or((0, l));
            let what = if cons { "constraint" } else { "method" };
            let overridden = bases.iter().find(|b| member(b, n, cons) == Some(true));
            for b in &bases {
                if member(b, n, cons).is_some() && spec(b).is_some_and(|s| s.0 & OVER_FINAL != 0) {
                    return err(l, format!("{}::{} overrides {} {}::{}, which is declared :final", c.name, n, what, b.name, n));
                }
            }
            if let (true, Some(b)) = (o & OVER_INITIAL != 0, overridden) {
                return err(l, format!("{} {}::{} is declared :initial but overrides {}::{}", what, c.name, n, b.name, n));
            }
            if o & OVER_EXTENDS != 0 && known && overridden.is_none() {
                return err(l, format!("{} {}::{} is declared :extends but overrides no {} of a base class", what, c.name, n, if cons { "constraint" } else { "virtual method" }));
            }
            if o != 0 && known && overridden.is_none() && member(c, n, cons) == Some(false) {
                return err(l, format!("method {}::{} has an override specifier but is not virtual", c.name, n));
            }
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

    /// `C::name` with a parameterized class `C` written without a
    /// specialization is legal only inside `C` or its out-of-block method
    /// declarations (IEEE 1800-2017 8.25.1)
    fn unspecialized_scope(&self, cn: &str, n: &str, l: Loc) -> R {
        let Some(c) = self.cls.get(cn) else { return Ok(()) };
        if c.params.is_empty() || self.in_class.iter().any(|x| x == cn) {
            return Ok(());
        }
        err(l, format!("{}::{}: parameterized class {} must be specialized (`{} #(...)::`) outside its own declaration", cn, n, cn, cn))
    }

    /// the interface classes that class `c` implements or (for an interface
    /// class) extends, transitively: (type as written, class)
    fn iface_bases<'b>(&self, c: &'b ClassDecl) -> Vec<(&'b DataType, &'b ClassDecl)>
    where
        'a: 'b,
    {
        let mut out: Vec<(&'b DataType, &'b ClassDecl)> = Vec::new();
        let mut todo: Vec<&'b DataType> = c.ifaces.iter().collect();
        while let Some(t) = todo.pop() {
            if out.len() > 256 {
                break;
            }
            let Some(b) = self.cls.of_type(t) else { continue };
            out.push((t, b));
            todo.extend(b.ifaces.iter());
        }
        out
    }

    /// conflicts in what an (interface) class inherits from interface
    /// classes (IEEE 1800-2017 8.26.6)
    fn iface_inheritance(&self, c: &ClassDecl) -> R {
        if c.ifaces.is_empty() {
            return Ok(());
        }
        let bases = self.iface_bases(c);
        // 8.26.6.3: an interface class inherited along several paths must
        // be the same specialization; only literal specializations are
        // compared (parameter names are resolved in different scopes)
        let mut seen: HashMap<&str, String> = HashMap::new();
        for (t, b) in &bases {
            let TypeKind::ClassSpec(..) = &t.kind else { continue };
            let key = strip_locs(&format!("{:?}", t.kind));
            if key.contains("Named(") || key.contains("Id(") || key.contains("Scoped(") {
                continue;
            }
            if let Some(prev) = seen.insert(b.name.as_str(), key.clone()) {
                if prev != key {
                    return err(c.loc, format!("class {} inherits interface class {} with two different specializations", c.name, b.name));
                }
            }
        }
        // 8.26.6.2: an interface class inherits the parameters and types of
        // the interface classes it extends; the same name from two of them
        // must be redeclared by the class
        if c.is_iface {
            let own: HashSet<&str> = c
                .params
                .iter()
                .map(|p| p.name.as_str())
                .chain(c.items.iter().filter_map(|it| match it {
                    ClassItem::Param(p) => Some(p.name.as_str()),
                    ClassItem::Typedef(n, ..) => Some(n.as_str()),
                    _ => None,
                }))
                .collect();
            let mut from: HashMap<&str, &str> = HashMap::new();
            for (_, b) in &bases {
                let names = b.params.iter().map(|p| p.name.as_str()).chain(b.items.iter().filter_map(|it| match it {
                    ClassItem::Param(p) => Some(p.name.as_str()),
                    ClassItem::Typedef(n, ..) => Some(n.as_str()),
                    _ => None,
                }));
                for n in names {
                    if own.contains(n) {
                        continue;
                    }
                    if let Some(prev) = from.insert(n, b.name.as_str()) {
                        if prev != b.name {
                            return err(c.loc, format!("interface class {} inherits {} from both {} and {}; it must declare {} itself", c.name, n, prev, b.name, n));
                        }
                    }
                }
            }
        }
        // 8.26.6.1: a method of a class implementing interface classes
        // matches every interface method prototype of the same name
        if !c.is_iface {
            for it in &c.items {
                let ClassItem::Method(f, ..) = it else { continue };
                for (_, b) in &bases {
                    if !b.params.is_empty() {
                        continue;
                    }
                    for bi in &b.items {
                        let ClassItem::Method(bf, ..) = bi else { continue };
                        if bf.name != f.name {
                            continue;
                        }
                        let what = format!("{}::{} implements interface method {}::{} but", c.name, f.name, b.name, f.name);
                        if bf.is_task != f.is_task {
                            return err(f.loc, format!("{} is not of the same kind (task / function)", what));
                        }
                        if bf.args.len() != f.args.len() {
                            return err(f.loc, format!("{} has {} arguments instead of {}", what, f.args.len(), bf.args.len()));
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
                    }
                }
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
        if let Some(l) = f.body.iter().find_map(checker_in) {
            return err(l, format!("a checker instance is not allowed in a subroutine ({})", f.name));
        }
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
        if !f.is_task {
            let ocls = match (cls, &f.cls) {
                (Some(c), _) => Some(c),
                (None, Some(cn)) => self.cls.get(cn),
                _ => None,
            };
            if cls.is_some() || f.cls.is_none() || ocls.is_some() {
                self.zero_time_body(&f.body, ocls, &format!("function {}", f.name))?;
            }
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
            if r.is_ok() {
                if let ExprKind::Scoped(cn, n) = &x.k {
                    r = self.unspecialized_scope(cn, n, x.loc);
                }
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

/// a Debug rendering without source locations
pub(crate) fn strip_locs(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("Loc {") {
        out.push_str(&rest[..i]);
        match rest[i..].find('}') {
            Some(j) => rest = &rest[i + j + 1..],
            None => {
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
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
pub(crate) fn stmt_decl_names(s: &Stmt, out: &mut HashSet<String>) {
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

/// the names (last components of the hierarchical names) of the targets of
/// `force` and `release` statements anywhere in the design
pub fn forced_names(mods: &[Module]) -> HashSet<String> {
    fn target(e: &Expr, out: &mut HashSet<String>) {
        match &e.k {
            ExprKind::Id(n) | ExprKind::Member(_, n) => {
                out.insert(n.clone());
            }
            ExprKind::Index(b, _) | ExprKind::Range(b, ..) | ExprKind::IdxRange(b, ..) => target(b, out),
            ExprKind::Concat(l) => l.iter().for_each(|x| target(x, out)),
            _ => {}
        }
    }
    fn stmt(s: &Stmt, out: &mut HashSet<String>) {
        visit_stmts(s, &mut |st| {
            if let StmtKind::Force("force" | "release", t, _) = &st.s {
                target(t, out);
            }
        });
    }
    fn items(its: &[Item], out: &mut HashSet<String>) {
        for it in its {
            match it {
                Item::Always(_, s) | Item::Initial(s) | Item::Final(s) => stmt(s, out),
                Item::Func(f) => f.body.iter().for_each(|s| stmt(s, out)),
                Item::GenFor(g) => items(&g.items, out),
                Item::GenIf(_, a, b) => {
                    items(&a.items, out);
                    if let Some(b) = b {
                        items(&b.items, out);
                    }
                }
                Item::GenCase(_, arms) => arms.iter().for_each(|(_, b)| items(&b.items, out)),
                Item::GenBlock(b) => items(&b.items, out),
                Item::Checker(d) => items(&d.unit.items, out),
                _ => {}
            }
        }
    }
    let mut out = HashSet::new();
    for m in mods {
        items(&m.items, &mut out);
    }
    out
}

/// the first checker instance in a statement
fn checker_in(s: &Stmt) -> Option<Loc> {
    let mut at = None;
    visit_stmts(s, &mut |x| {
        if let StmtKind::Checker(c) = &x.s {
            at.get_or_insert(c.loc);
        }
    });
    at
}

/// checker instances in a fork or a loop of a procedure (IEEE 1800-2017 17.3)
fn checker_places(s: &Stmt) -> R {
    let mut bad = None;
    visit_stmts(s, &mut |x| {
        let place = match &x.s {
            StmtKind::Fork(..) => "a fork-join block",
            StmtKind::For(..) | StmtKind::Foreach(..) | StmtKind::While(..) | StmtKind::DoWhile(..) | StmtKind::Repeat(..) | StmtKind::Forever(..) => "a procedural loop",
            _ => return,
        };
        if let (None, Some(l)) = (&bad, checker_in(x)) {
            bad = Some((l, place));
        }
    });
    match bad {
        Some((l, p)) => err(l, format!("a checker instance is not allowed in {}", p)),
        None => Ok(()),
    }
}

/// the variables a procedure assigns, except those it declares
pub(crate) fn assigned_roots(s: &Stmt) -> Vec<(String, Loc)> {
    let mut own = HashSet::new();
    stmt_decl_names(s, &mut own);
    let mut out = Vec::new();
    visit_stmts(s, &mut |x| {
        if let StmtKind::Assign(l, ..) | StmtKind::OpAssign(l, ..) | StmtKind::IncDec(l, _) = &x.s {
            lv_roots(l, &mut |n| {
                if !own.contains(n) {
                    out.push((n.to_string(), x.loc));
                }
            });
        }
    });
    out
}

/// the variables an assignment target names
pub(crate) fn lv_roots(e: &Expr, f: &mut dyn FnMut(&str)) {
    match &e.k {
        ExprKind::Id(n) => f(n),
        ExprKind::Index(b, _) | ExprKind::Range(b, ..) | ExprKind::IdxRange(b, ..) | ExprKind::Member(b, _) => lv_roots(b, f),
        ExprKind::Concat(l) => l.iter().for_each(|x| lv_roots(x, f)),
        _ => {}
    }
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
pub(crate) fn children(e: &Expr) -> Vec<&Expr> {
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
