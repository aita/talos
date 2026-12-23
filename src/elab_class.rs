//! Elaboration of classes (IEEE 1800-2017 clause 8): declarations and
//! specializations of parameterized classes, properties, methods, virtual
//! dispatch, constructors, the built-in classes mailbox / semaphore / process,
//! `$cast`, constraint blocks and `randomize()` calls.
//!
//! Object model: a class handle is a 64-bit two-state value naming a heap
//! object (0 = null).  Properties are numbered, inherited ones first, so that
//! a property has the same index in every derived class.  Methods are
//! functions whose first argument is the handle `this`; virtual methods get a
//! vtable slot and are called through `EK::VCall` / `Stmt::VTask`.
//!
//! Interface classes have no properties; their pure virtual methods are
//! called with slot `IFACE_SLOT` and found at run time in the interface map
//! of the object's class (interface method -> implementation), since a class
//! may implement several unrelated interface classes.  Nested classes are
//! declared in the scope of the enclosing class.  An event property holds a
//! trigger count and the time of its last trigger; an embedded covergroup
//! is a property holding the instance, whose object is a hidden first
//! constructor argument of the covergroup (see elab_cover.rs).  `local` and
//! `protected` members are checked where they are named.

use super::*;

/// the type of a handle of class `c`
pub fn handle_ty(c: u32) -> Ty {
    Ty { w: 64, s: false, two: true, kind: VKind::Handle, dims: vec![], elem: None, strukt: None, enm: None, cont: None, un: vec![], cls: Some(c), vif: None, tn: None }
}

/// property `idx` (of type `t`) of the object `base`
pub(super) fn prop_expr(base: Expr, idx: u32, t: &Rc<Ty>) -> Expr {
    let mut e = Expr::new(EK::Prop(Box::new(base), idx), t.w, t.s);
    e.real = t.kind == VKind::Real;
    e.st = t.kind == VKind::Str;
    e.ct = t.cont.as_ref().map(|c| c.ct.clone());
    e.cls = t.cls;
    e
}

/// result of elaborating a method invocation
pub(super) enum Inv {
    E(Expr),
    S(Stmt),
}

/// a parameterized class declaration and its specializations
pub(super) struct GenEntry {
    pub(super) decl: Rc<ast::ClassDecl>,
    pub(super) scope: ScopeRef,
    /// (parameter key, class id)
    pub(super) specs: RefCell<Vec<(String, u32)>>,
}

/// a class (or a specialization of a parameterized class) during elaboration
pub(super) struct ClassEl {
    pub(super) name: String,
    pub(super) decl: Option<Rc<ast::ClassDecl>>,
    pub(super) gen: Option<Rc<GenEntry>>,
    /// class scope: parameters, typedefs, members (inherited ones copied in)
    pub(super) scope: ScopeRef,
    /// 0: declared, 1: members being elaborated, 2: members done
    pub(super) state: u8,
    pub(super) parent: Option<u32>,
    /// all properties: name, type, rand (0 / 1 rand / 2 randc)
    pub(super) fields: Vec<(String, Rc<Ty>, u8)>,
    /// methods by name (inherited ones included; "new" is the constructor)
    pub(super) methods: HashMap<String, Rc<RefCell<FEntry>>>,
    /// virtual methods by vtable slot
    pub(super) vslots: Vec<Rc<RefCell<FEntry>>>,
    /// constraint blocks: name, items, declaring class
    pub(super) cons: Vec<(String, Rc<Vec<ast::Cons>>, u32)>,
    pub(super) is_virtual: bool,
    /// an interface class
    pub(super) is_iface: bool,
    /// interface classes implemented (transitively, those of the base
    /// classes and the ones they extend included)
    pub(super) ifaces: Vec<u32>,
    /// interface method -> implementing method (filled by finalize_classes)
    pub(super) imap: Vec<(FuncId, FuncId)>,
    /// members that are not public: name -> (visibility, declaring class)
    pub(super) vis: HashMap<String, (u8, u32)>,
    /// handle variable used by this class's constraint blocks
    pub(super) this_var: Option<VarId>,
    /// static random properties (inherited ones included): variable and
    /// the variable holding its rand_mode (shared by all instances)
    pub(super) static_rand: Vec<(VarId, VarId)>,
    /// static constraint blocks (inherited ones included): name and the
    /// variable holding its constraint_mode (shared by all instances)
    pub(super) static_cons: Vec<(String, VarId)>,
    pub(super) builtin: Option<Builtin>,
    /// element type of a parameterized mailbox
    pub(super) elem: Option<Rc<Ty>>,
    pub(super) ty: Rc<Ty>,
    /// a class derived from a built-in class (mailbox, semaphore): that
    /// built-in class and the hidden property holding the built-in object
    /// (made by `super.new()`), which the built-in methods work on
    pub(super) bbase: Option<(u32, u32)>,
}

/// a key identifying a type for specialization
fn ty_key(t: &Ty) -> String {
    format!(
        "{}/{}/{}/{:?}/{:?}/{:?}/{:?}/{:?}/{:?}/{:?}/{:?}",
        t.w,
        t.s,
        t.two,
        t.kind,
        t.cls,
        t.dims,
        t.enm.as_ref().map(|e| Rc::as_ptr(e) as usize),
        t.strukt.as_ref().map(|e| Rc::as_ptr(e) as usize),
        t.cont.as_ref().map(|e| Rc::as_ptr(e) as usize),
        t.elem.as_ref().map(|e| ty_key(e)),
        t.vif,
    )
}

fn is_super_new(s: &ast::Stmt) -> bool {
    match &s.s {
        SK::MethodCall(o, m, _) => m == "new" && matches!(&o.k, AK::Id(n) if n == "super"),
        SK::Call(f, _) => matches!(&f.k, AK::Member(o, m) if m == "new" && matches!(&o.k, AK::Id(n) if n == "super")),
        _ => false,
    }
}

/// the name of a (class) type for messages
fn type_name(dt: &ast::DataType) -> String {
    match &dt.kind {
        TypeKind::Named(Some(p), n) => format!("{}::{}", p, n),
        TypeKind::Named(None, n) => n.clone(),
        _ => "this type".into(),
    }
}

fn sys(n: &str, a: Vec<Expr>, w: u32, s: bool) -> Expr {
    Expr::new(EK::Sys(n.into(), a), w, s)
}

/// `while (!c) wait (c);`
fn wait_until(c: Expr) -> Stmt {
    let nc = Expr::new(EK::Un(UOp::LNot, Box::new(c.clone())), 1, false);
    Stmt::While(nc, Box::new(Stmt::Wait(c, Box::new(Stmt::Null))))
}

pub(super) fn process_state_enum() -> Rc<EnumInfo> {
    let items = ["FINISHED", "RUNNING", "WAITING", "SUSPENDED", "KILLED"].iter().enumerate().map(|(i, n)| (n.to_string(), V::from_u64(32, i as u64))).collect();
    Rc::new(EnumInfo { name: "state".into(), w: 32, items })
}

impl Elab {
    // ------------------------------------------------------------ declarations

    /// register the classes and out-of-class method bodies of a scope
    /// (before anything else, so that classes can be used before their declaration)
    pub(super) fn declare_classes(&mut self, sc: &ScopeRef, items: &[Item]) -> R<()> {
        for it in items {
            match it {
                Item::Class(cd) => {
                    if let Some(Sym::Class(_) | Sym::ClassGen(_)) = sc.borrow().tbl.get(&cd.name) {
                        // the same scope elaborated again (e.g. $unit seen by several modules)
                        continue;
                    }
                    let sym = if cd.params.is_empty() {
                        Sym::Class(self.new_class(cd.clone(), sc, &[], None, &cd.name)?)
                    } else {
                        Sym::ClassGen(Rc::new(GenEntry { decl: cd.clone(), scope: sc.clone(), specs: RefCell::new(Vec::new()) }))
                    };
                    self.declare(sc, &cd.name, sym, cd.loc)?;
                }
                Item::Func(f) => {
                    if let Some(c) = &f.cls {
                        self.extern_bodies.insert((c.clone(), f.name.clone()), Rc::new(f.clone()));
                    }
                }
                Item::ExternCons(c, n, cons, stat, _) => {
                    self.extern_cons.insert((c.clone(), n.clone()), Rc::new(cons.clone()));
                    self.extern_static.insert((c.clone(), n.clone()), *stat);
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// name of class `c` qualified by its enclosing classes ("Outer::Inner"),
    /// as out-of-class method definitions name it
    fn class_qual_name(&self, c: u32) -> String {
        let ce = &self.classes[c as usize];
        let n = ce.decl.as_ref().map(|d| d.name.clone()).unwrap_or_else(|| ce.name.clone());
        let parent = ce.scope.borrow().parent.clone();
        if let Some(p) = parent {
            if let Some(oc) = self.classes.iter().position(|x| Rc::ptr_eq(&x.scope, &p)) {
                return format!("{}::{}", self.class_qual_name(oc as u32), n);
            }
        }
        n
    }

    /// create a class shell (members are elaborated on first use)
    fn new_class(&mut self, decl: Rc<ast::ClassDecl>, dscope: &ScopeRef, ovs: &[Option<OverrideVal>], gen: Option<Rc<GenEntry>>, name: &str) -> R<u32> {
        let id = self.classes.len() as u32;
        let scope = new_scope(Some(dscope), &hname(dscope, name));
        scope.borrow_mut().tbl.insert(decl.name.clone(), Sym::Class(id));
        self.classes.push(ClassEl {
            name: name.to_string(),
            decl: Some(decl.clone()),
            gen,
            scope: scope.clone(),
            state: 0,
            parent: None,
            fields: vec![],
            methods: HashMap::new(),
            vslots: vec![],
            cons: vec![],
            is_virtual: decl.is_virtual || decl.is_iface,
            is_iface: decl.is_iface,
            ifaces: vec![],
            imap: vec![],
            vis: HashMap::new(),
            this_var: None,
            static_rand: vec![],
            static_cons: vec![],
            builtin: None,
            elem: None,
            ty: Rc::new(handle_ty(id)),
            bbase: None,
        });
        let saved = self.auto_locals.take();
        let r = (|| -> R<()> {
            for (k, p) in decl.params.iter().enumerate() {
                let s = self.param_value(&scope, p, ovs.get(k).and_then(|x| x.as_ref()))?;
                scope.borrow_mut().tbl.insert(p.name.clone(), s);
            }
            Ok(())
        })();
        self.auto_locals = saved;
        r?;
        Ok(id)
    }

    /// a built-in class (mailbox, semaphore, process); `elem`: mailbox element type
    pub(super) fn builtin_class(&mut self, n: &str, elem: Option<Rc<Ty>>) -> u32 {
        let key = match &elem {
            Some(t) => format!("{}#{}", n, ty_key(t)),
            None => n.to_string(),
        };
        if let Some(c) = self.builtins.get(&key) {
            return *c;
        }
        let id = self.classes.len() as u32;
        let b = match n {
            "mailbox" => Builtin::Mailbox,
            "semaphore" => Builtin::Semaphore,
            _ => Builtin::Process,
        };
        self.classes.push(ClassEl {
            name: n.to_string(),
            decl: None,
            gen: None,
            scope: new_scope(None, n),
            state: 2,
            parent: None,
            fields: vec![],
            methods: HashMap::new(),
            vslots: vec![],
            cons: vec![],
            is_virtual: false,
            is_iface: false,
            ifaces: vec![],
            imap: vec![],
            vis: HashMap::new(),
            this_var: None,
            static_rand: vec![],
            static_cons: vec![],
            builtin: Some(b),
            elem,
            ty: Rc::new(handle_ty(id)),
            bbase: None,
        });
        self.builtins.insert(key, id);
        id
    }

    pub(super) fn class_ty(&self, c: u32) -> Rc<Ty> {
        self.classes[c as usize].ty.clone()
    }

    /// is class `c` class `d`, derived from it or an implementation of interface class `d`
    pub(super) fn derives(&self, mut c: u32, d: u32) -> bool {
        loop {
            if c == d || self.classes[c as usize].ifaces.contains(&d) {
                return true;
            }
            match self.classes[c as usize].parent {
                Some(p) => c = p,
                None => return false,
            }
        }
    }

    /// specialize a parameterized class
    fn specialize(&mut self, sc: &ScopeRef, g: &Rc<GenEntry>, args: &[(Option<String>, ast::ParamArg)], loc: Loc) -> R<u32> {
        let decl = g.decl.clone();
        let overridable: Vec<usize> = decl.params.iter().enumerate().filter(|(_, p)| !p.local).map(|(i, _)| i).collect();
        let mut ovs: Vec<Option<OverrideVal>> = vec![None; decl.params.len()];
        for (k, (name, a)) in args.iter().enumerate() {
            let pi = match name {
                Some(n) => decl.params.iter().position(|p| p.name == *n),
                None => overridable.get(k).copied(),
            };
            let pi = match pi {
                Some(i) => i,
                None => return err(loc, format!("too many or unknown parameters for class {}", decl.name)),
            };
            let p = &decl.params[pi];
            ovs[pi] = Some(match a {
                ast::ParamArg::Type(dt) => OverrideVal::Type(self.resolve_type(sc, dt)?),
                ast::ParamArg::Val(e) if p.is_type => {
                    // a type name parsed as a value
                    let n = match &e.k {
                        AK::Id(n) => n.clone(),
                        _ => return err(e.loc, format!("type parameter {} needs a type", p.name)),
                    };
                    let dt = ast::DataType { kind: TypeKind::Named(None, n), signed: None, packed: vec![], loc: e.loc };
                    OverrideVal::Type(self.resolve_type(sc, &dt)?)
                }
                ast::ParamArg::Val(e) => {
                    let x = self.expr(sc, e)?;
                    OverrideVal::Val(if x.real { x } else { self_det(x) })
                }
            });
        }
        // the key: the values of all parameters, defaults included, so that
        // C #(x) and C #(x, <default>) are the same specialization
        let mut key = String::new();
        {
            let tsc = new_scope(Some(&g.scope), &hname(&g.scope, &decl.name));
            let saved = self.auto_locals.take();
            let r = (|| -> R<()> {
                for (k, p) in decl.params.iter().enumerate() {
                    let s = self.param_value(&tsc, p, ovs[k].as_ref())?;
                    match &s {
                        Sym::Type(t) => key.push_str(&format!("T{};", ty_key(t))),
                        Sym::Const(v, t) => key.push_str(&format!("V{}:{:?}:{:?};", t.w, t.kind, v)),
                        _ => key.push_str("-;"),
                    }
                    tsc.borrow_mut().tbl.insert(p.name.clone(), s);
                }
                Ok(())
            })();
            self.auto_locals = saved;
            r?;
        }
        if let Some((_, c)) = g.specs.borrow().iter().find(|(k, _)| *k == key) {
            return Ok(*c);
        }
        let n = g.specs.borrow().len();
        let name = if n == 0 { decl.name.clone() } else { format!("{}#{}", decl.name, n) };
        let c = self.new_class(decl, &g.scope.clone(), &ovs, Some(g.clone()), &name)?;
        g.specs.borrow_mut().push((key, c));
        Ok(c)
    }

    /// `C #(args)` as a type
    pub(super) fn class_spec_type(&mut self, sc: &ScopeRef, pkg: Option<&str>, n: &str, args: &[(Option<String>, ast::ParamArg)], loc: Loc) -> R<Rc<Ty>> {
        let sym = match pkg {
            Some(p) => self.scoped_lookup(sc, p, n, loc)?,
            None => lookup_type(sc, n),
        };
        let g = match &sym {
            Some(Sym::ClassGen(g)) => Some(g.clone()),
            Some(Sym::Class(c)) => self.classes[*c as usize].gen.clone(),
            _ => None,
        };
        if let Some(g) = g {
            let c = self.specialize(sc, &g, args, loc)?;
            return Ok(self.class_ty(c));
        }
        let builtin = match &sym {
            None => matches!(pkg, None | Some("std")),
            Some(Sym::Class(c)) => self.classes[*c as usize].builtin.is_some(),
            _ => false,
        };
        if builtin && n == "mailbox" {
            let et = match args.first() {
                Some((_, ast::ParamArg::Type(dt))) => self.resolve_type(sc, dt)?,
                Some((_, ast::ParamArg::Val(e))) => match &e.k {
                    AK::Id(tn) => {
                        let dt = ast::DataType { kind: TypeKind::Named(None, tn.clone()), signed: None, packed: vec![], loc: e.loc };
                        self.resolve_type(sc, &dt)?
                    }
                    _ => return err(loc, "mailbox parameter must be a type"),
                },
                None => {
                    let c = self.builtin_class("mailbox", None);
                    return Ok(self.class_ty(c));
                }
            };
            let c = self.builtin_class("mailbox", Some(et));
            return Ok(self.class_ty(c));
        }
        err(loc, format!("{} is not a parameterized class", n))
    }

    /// the class type named by a symbol (or a built-in class name)
    pub(super) fn class_type_of(&mut self, sc: &ScopeRef, sym: Option<&Sym>, pkg: Option<&str>, n: &str, loc: Loc) -> R<Option<Rc<Ty>>> {
        match sym {
            Some(Sym::Class(c)) => Ok(Some(self.class_ty(*c))),
            Some(Sym::ClassGen(g)) => {
                let g = g.clone();
                let c = self.specialize(sc, &g, &[], loc)?;
                Ok(Some(self.class_ty(c)))
            }
            None if matches!(pkg, None | Some("std")) && matches!(n, "mailbox" | "semaphore" | "process") => {
                let c = self.builtin_class(n, None);
                Ok(Some(self.class_ty(c)))
            }
            _ => Ok(None),
        }
    }

    /// `p::n`: a class scope (static members, typedefs, parameters), `std::`, or a package
    pub(super) fn scoped_lookup(&mut self, sc: &ScopeRef, p: &str, n: &str, loc: Loc) -> R<Option<Sym>> {
        if p == "local" {
            // `local::n` in the inline constraints of `randomize() with`:
            // the name in the scope of the call, past the object's members
            // (18.7.1)
            let mut s = Some(sc.clone());
            while let Some(x) = s {
                if x.borrow().tbl.contains_key("$with") {
                    let parent = x.borrow().parent.clone();
                    return Ok(parent.and_then(|p| lookup(&p, n)));
                }
                s = x.borrow().parent.clone();
            }
            return err(loc, "local:: is only allowed in the constraints of randomize() with");
        }
        if p == "std" {
            if matches!(n, "mailbox" | "semaphore" | "process") {
                return Ok(Some(Sym::Class(self.builtin_class(n, None))));
            }
            return Ok(None);
        }
        // a nested class scope "Outer::Inner"
        let outer = match p.rsplit_once("::") {
            Some((pp, last)) => Some(self.scoped_lookup(sc, pp, last, loc)?),
            None => None,
        };
        let cls = match outer.unwrap_or_else(|| lookup_type(sc, p)) {
            Some(Sym::Class(c)) => Some(c),
            Some(Sym::ClassGen(g)) => Some(self.specialize(sc, &g, &[], loc)?),
            // a typedef or type parameter naming a class
            Some(Sym::Type(t)) if t.kind == VKind::Handle && t.cls.is_some() => t.cls,
            None if p == "process" && !self.packages.contains_key(p) => Some(self.builtin_class("process", None)),
            _ => None,
        };
        if let Some(c) = cls {
            if self.classes[c as usize].builtin == Some(Builtin::Process) {
                let info = process_state_enum();
                if let Some((_, v)) = info.items.iter().find(|(x, _)| x == n) {
                    let t = Rc::new(Ty { enm: Some(info.clone()), ..Ty::bits(32, false, true) });
                    return Ok(Some(Sym::Const(v.clone(), t)));
                }
                return Ok(None);
            }
            self.class_members(c, loc)?;
            return Ok(self.classes[c as usize].scope.borrow().tbl.get(n).cloned());
        }
        self.pkg_lookup(p, n, loc)
    }

    /// `T::n` with T a (class) type
    pub(super) fn tscoped_lookup(&mut self, sc: &ScopeRef, t: &ast::DataType, n: &str, loc: Loc) -> R<Option<Sym>> {
        let ty = self.resolve_type(sc, t)?;
        match ty.cls {
            Some(c) if ty.kind == VKind::Handle => {
                self.class_members(c, loc)?;
                Ok(self.classes[c as usize].scope.borrow().tbl.get(n).cloned())
            }
            _ => err(loc, format!("{} is not a class type", crate::elab::type_text(t))),
        }
    }

    // ------------------------------------------------------------ members

    /// elaborate the members of class `c` (once)
    pub(super) fn class_members(&mut self, c: u32, loc: Loc) -> R<()> {
        if self.classes[c as usize].state != 0 {
            return Ok(());
        }
        self.classes[c as usize].state = 1;
        let saved = self.auto_locals.take();
        let saved_dollar = std::mem::take(&mut self.dollar);
        let r = self.class_members_inner(c, loc);
        self.auto_locals = saved;
        self.dollar = saved_dollar;
        r?;
        self.classes[c as usize].state = 2;
        Ok(())
    }

    fn class_members_inner(&mut self, c: u32, _loc: Loc) -> R<()> {
        let decl = self.classes[c as usize].decl.clone().unwrap();
        let scope = self.classes[c as usize].scope.clone();
        let mut fields = Vec::new();
        let mut methods: HashMap<String, Rc<RefCell<FEntry>>> = HashMap::new();
        let mut vslots = Vec::new();
        let mut cons = Vec::new();
        let mut static_rand = Vec::new();
        let mut static_cons: Vec<(String, VarId)> = Vec::new();
        let mut parent = None;
        let mut ifaces: Vec<u32> = Vec::new();
        let mut vis: HashMap<String, (u8, u32)> = HashMap::new();
        let mut bbase = None;
        let mut builtin_parent = false;
        let mut ext_p = None;
        if let Some(ext) = &decl.extends {
            let pt = self.resolve_type(&scope, ext)?;
            let p = match pt.cls {
                Some(p) => p,
                None => return err(ext.loc, format!("class {} extends a non-class type", decl.name)),
            };
            ext_p = Some(p);
            if let Some(b) = self.classes[p as usize].builtin {
                // IEEE 1800-2017 9.7: the process class cannot be extended
                if b == Builtin::Process {
                    return err(ext.loc, "the built-in class process cannot be extended");
                }
                // mailbox, semaphore: the built-in object is held by a hidden
                // property (see ClassEl::bbase)
                fields = vec![("$builtin".to_string(), self.class_ty(p), 0)];
                bbase = Some((p, 0));
                builtin_parent = true;
                parent = Some(p);
            }
        }
        if let (Some(ext), Some(p), false) = (&decl.extends, ext_p, builtin_parent) {
            if self.classes[p as usize].is_iface {
                return err(ext.loc, format!("class {} extends the interface class {} (use implements)", decl.name, self.classes[p as usize].name));
            }
            if self.classes[p as usize].state == 1 {
                return err(ext.loc, format!("circular inheritance of class {}", decl.name));
            }
            self.class_members(p, ext.loc)?;
            let pc = &self.classes[p as usize];
            bbase = pc.bbase;
            fields = pc.fields.clone();
            methods = pc.methods.clone();
            methods.remove("new");
            vslots = pc.vslots.clone();
            cons = pc.cons.clone();
            static_rand = pc.static_rand.clone();
            static_cons = pc.static_cons.clone();
            ifaces = pc.ifaces.clone();
            vis = pc.vis.clone();
            let ptbl: Vec<(String, Sym)> = pc.scope.borrow().tbl.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            let mut s = scope.borrow_mut();
            for (k, v) in ptbl {
                if !s.tbl.contains_key(&k) {
                    s.tbl.insert(k, v);
                }
            }
            parent = Some(p);
        }
        self.classes[c as usize].parent = parent;
        // interface classes: the ones implemented, or those an interface class extends
        for dt in &decl.ifaces {
            let t = self.resolve_type(&scope, dt)?;
            let i = match t.cls {
                Some(i) if self.classes[i as usize].is_iface => i,
                _ => return err(dt.loc, format!("class {}: {} is not an interface class", decl.name, type_name(dt))),
            };
            if self.classes[i as usize].state == 1 {
                return err(dt.loc, format!("circular inheritance of interface class {}", decl.name));
            }
            self.class_members(i, dt.loc)?;
            let ic = &self.classes[i as usize];
            for x in std::iter::once(i).chain(ic.ifaces.iter().copied()) {
                if !ifaces.contains(&x) {
                    ifaces.push(x);
                }
            }
            if decl.is_iface {
                // an interface class inherits the prototypes, types and parameters
                for (k, m) in ic.methods.iter() {
                    methods.entry(k.clone()).or_insert_with(|| m.clone());
                }
                let itbl: Vec<(String, Sym)> = ic.scope.borrow().tbl.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                let mut s = scope.borrow_mut();
                for (k, v) in itbl {
                    if !s.tbl.contains_key(&k) {
                        s.tbl.insert(k, v);
                    }
                }
            }
        }
        // methods of the implemented interface classes are virtual
        let iface_names: std::collections::HashSet<String> = if decl.is_iface {
            Default::default()
        } else {
            ifaces.iter().flat_map(|i| self.classes[*i as usize].methods.keys().cloned().collect::<Vec<_>>()).collect()
        };
        // nested classes, parameters and typedefs first: property types may use them
        for it in &decl.items {
            match it {
                ast::ClassItem::Class(cd) => {
                    scope.borrow_mut().tbl.remove(&cd.name);
                    self.declare_classes(&scope, &[Item::Class(cd.clone())])?;
                }
                ast::ClassItem::Typedef(n, dt, ud) => {
                    scope.borrow_mut().tbl.remove(n);
                    self.elab_items(&scope, &[Item::Typedef(n.clone(), dt.clone(), ud.clone())], &HashMap::new(), &mut HashMap::new())?;
                }
                ast::ClassItem::Param(p) => {
                    scope.borrow_mut().tbl.remove(&p.name);
                    let s = self.param_value(&scope, p, None)?;
                    scope.borrow_mut().tbl.insert(p.name.clone(), s);
                }
                _ => {}
            }
        }
        let set_vis = |vis: &mut HashMap<String, (u8, u32)>, n: &str, v: u8| {
            vis.remove(n);
            if v != ast::VIS_PUBLIC {
                vis.insert(n.to_string(), (v, c));
            }
        };
        let mut inits: Vec<(String, ast::Expr, Loc)> = Vec::new();
        let mut ctor_def: Option<ast::Func> = None;
        let mut cgs = Vec::new();
        let mut statics = Vec::new();
        for it in &decl.items {
            match it {
                ast::ClassItem::Prop(..) | ast::ClassItem::Constraint(..) | ast::ClassItem::ConsProto(..) | ast::ClassItem::Covergroup(_) if decl.is_iface => {
                    let l = match it {
                        ast::ClassItem::Prop(d, ..) => d.loc,
                        _ => decl.loc,
                    };
                    return err(l, format!("interface class {} may only declare pure virtual methods, parameters and types", decl.name));
                }
                ast::ClassItem::Prop(d, true, rand, v) => {
                    // declared once the methods are known: the initializer may call them
                    scope.borrow_mut().tbl.remove(&d.name);
                    set_vis(&mut vis, &d.name, *v);
                    statics.push((d.clone(), *rand));
                }
                ast::ClassItem::Prop(d, false, rand, v) => {
                    let (b, tun) = self.resolve_type_un(&scope, &d.dt)?;
                    let mut all = self.uds(&scope, &d.udims)?;
                    all.extend(tun);
                    let mut init = d.init.clone();
                    // a fixed-size array of non-integral elements becomes a dynamic array of that size
                    if let [UD::Fixed(a, b2)] = all.as_slice() {
                        if b.kind != VKind::Logic || b.cont.is_some() {
                            if *a.min(b2) != 0 {
                                return err(d.loc, "fixed-size arrays of class handles, strings or reals in classes must be declared [N] or [0:N-1]");
                            }
                            let n = dim_len((*a, *b2));
                            all = vec![UD::Dyn];
                            if init.is_none() {
                                let num = ast::mk(AK::Num(crate::parser::parse_number(d.loc, &n.to_string()).unwrap()), d.loc);
                                init = Some(ast::mk(AK::New(Box::new(num), None), d.loc));
                            }
                        }
                    }
                    let t = self.fold(b, &all, d.loc)?;
                    let idx = fields.len() as u32;
                    fields.push((d.name.clone(), t.clone(), *rand));
                    set_vis(&mut vis, &d.name, *v);
                    scope.borrow_mut().tbl.insert(d.name.clone(), Sym::Prop(idx, t));
                    if let Some(e) = init {
                        inits.push((d.name.clone(), e, d.loc));
                    }
                }
                ast::ClassItem::Covergroup(cg) if cg.extends => {
                    // the merged covergroup takes the place of the inherited one
                    let (all, idx, base) = self.cover_extend(&scope, cg, &decl.name)?;
                    scope.borrow_mut().tbl.remove(&format!("{}$cg", cg.name));
                    let t = self.cover_declare_class(&scope, &all, c)?;
                    self.d.cover.derived.push((c, base, self.d.cover.types.len() - 1));
                    scope.borrow_mut().tbl.insert(cg.name.clone(), Sym::Prop(idx, t));
                    cgs.push(all);
                }
                ast::ClassItem::Covergroup(cg) => {
                    let t = self.cover_declare_class(&scope, cg, c)?;
                    let idx = fields.len() as u32;
                    fields.push((cg.name.clone(), t.clone(), 0));
                    vis.remove(&cg.name);
                    scope.borrow_mut().tbl.insert(cg.name.clone(), Sym::Prop(idx, t));
                    cgs.push(cg.clone());
                }
                ast::ClassItem::Method(f, virt, pure_, stat, ext, v) => {
                    if decl.is_iface && !(*pure_ && *virt) {
                        return err(f.loc, format!("method {} of interface class {} must be pure virtual", f.name, decl.name));
                    }
                    let mut def = if *ext {
                        let qual = self.class_qual_name(c);
                        match self.extern_bodies.get(&(qual.clone(), f.name.clone())) {
                            Some(b) => {
                                let mut b = (**b).clone();
                                for (k, a) in b.args.iter_mut().enumerate() {
                                    if a.default.is_none() {
                                        a.default = f.args.get(k).and_then(|x| x.default.clone());
                                    }
                                }
                                b
                            }
                            None => return err(f.loc, format!("no body for extern method {}::{}", qual, f.name)),
                        }
                    } else {
                        f.clone()
                    };
                    def.automatic = true;
                    def.cls = None;
                    set_vis(&mut vis, &f.name, *v);
                    if f.name == "new" {
                        ctor_def = Some(def);
                        continue;
                    }
                    let slot = if decl.is_iface {
                        // dispatched through the implementing class's interface map
                        Some(0)
                    } else {
                        let inherited_slot = methods.get(&f.name).and_then(|m| m.borrow().slot);
                        match inherited_slot {
                            Some(s) => Some(s),
                            None if *virt || *pure_ || iface_names.contains(&f.name) => Some(vslots.len() as u32),
                            None => None,
                        }
                    };
                    let fe = Rc::new(RefCell::new(FEntry { def: Rc::new(def), scope: scope.clone(), id: None, cls: Some(c), is_static: *stat, slot, pure_: *pure_, body: None }));
                    if let (Some(s), false) = (slot, decl.is_iface) {
                        if s as usize == vslots.len() {
                            vslots.push(fe.clone());
                        } else {
                            vslots[s as usize] = fe.clone();
                        }
                    }
                    methods.insert(f.name.clone(), fe.clone());
                    scope.borrow_mut().tbl.insert(f.name.clone(), Sym::Func(fe));
                }
                ast::ClassItem::Constraint(n, items, stat, v) => {
                    static_cons.retain(|x| x.0 != *n);
                    if *stat {
                        let mt = Rc::new(Ty::bits(1, false, true));
                        let mv = self.make_var(&scope, &format!("{}$constraint_mode", n), &mt, vec![], false, decl.loc);
                        self.d.vars[mv as usize].init = V::from_u64(1, 1);
                        static_cons.push((n.clone(), mv));
                    }
                    cons.retain(|x: &(String, Rc<Vec<ast::Cons>>, u32)| x.0 != *n);
                    cons.push((n.clone(), Rc::new(items.clone()), c));
                    set_vis(&mut vis, n, *v);
                    scope.borrow_mut().tbl.insert(n.clone(), Sym::Cons(n.clone()));
                }
                ast::ClassItem::ConsProto(n, stat, kind, v, _) => {
                    let stat = *stat || matches!(self.extern_static.get(&(self.class_qual_name(c), n.clone())), Some(true));
                    static_cons.retain(|x| x.0 != *n);
                    if stat {
                        let mt = Rc::new(Ty::bits(1, false, true));
                        let mv = self.make_var(&scope, &format!("{}$constraint_mode", n), &mt, vec![], false, decl.loc);
                        self.d.vars[mv as usize].init = V::from_u64(1, 1);
                        static_cons.push((n.clone(), mv));
                    }
                    // the body of a prototype is defined outside the class; an
                    // implicit prototype without one, and a pure constraint
                    // (which a derived class overrides), constrain nothing
                    let items = match self.extern_cons.get(&(self.class_qual_name(c), n.clone())) {
                        Some(b) if *kind != ast::CONS_PURE => b.clone(),
                        _ => Rc::new(vec![]),
                    };
                    cons.retain(|x: &(String, Rc<Vec<ast::Cons>>, u32)| x.0 != *n);
                    cons.push((n.clone(), items, c));
                    set_vis(&mut vis, n, *v);
                    scope.borrow_mut().tbl.insert(n.clone(), Sym::Cons(n.clone()));
                }
                _ => {}
            }
        }
        // a class that can be instantiated implements every interface method
        if !decl.is_iface && !decl.is_virtual {
            for i in &ifaces {
                let ic = &self.classes[*i as usize];
                let mut names: Vec<&String> = ic.methods.keys().collect();
                names.sort();
                for m in names {
                    let ok = methods.get(m).map(|fe| !fe.borrow().pure_).unwrap_or(false);
                    if !ok {
                        return err(decl.loc, format!("class {} does not implement method {} of interface class {}", decl.name, m, ic.name));
                    }
                }
            }
        }
        // constructor: super.new(...), property initializers, then the body
        let parent_ctor = parent.and_then(|p| self.classes[p as usize].methods.get("new").cloned());
        if ctor_def.is_some() || !inits.is_empty() || parent_ctor.is_some() || decl.ext_args.is_some() || builtin_parent {
            let mut def = ctor_def.unwrap_or(ast::Func { name: "new".into(), rtype: None, args: vec![], decls: vec![], body: vec![], is_task: false, automatic: true, loc: decl.loc, cls: None });
            let is_default = |a: &ast::Expr| matches!(&a.k, AK::Id(n) if n == ast::DEFAULT_ARGS);
            let ext_default = decl.ext_args.as_ref().is_some_and(|a| a.iter().flatten().any(is_default));
            if ext_default && !def.args.iter().any(|a| a.name == ast::DEFAULT_ARGS) {
                if !def.args.is_empty() || !def.body.is_empty() {
                    return err(def.loc, format!("the constructor of class {} needs a default argument, as its base class is extended with (default)", decl.name));
                }
                def.args.push(ast::FuncArg { dir: "input", refk: 0, dt: ast::DataType { kind: TypeKind::Implicit, signed: None, packed: vec![], loc: def.loc }, name: ast::DEFAULT_ARGS.into(), udims: vec![], default: None });
            }
            // the arguments of the base class constructor in the place of
            // `default`; their types are the ones they have there
            let mut passed = Vec::new();
            if let Some(k) = def.args.iter().position(|a| a.name == ast::DEFAULT_ARGS) {
                let (pdef, pscope) = match &parent_ctor {
                    Some(f) => (f.borrow().def.clone(), f.borrow().scope.clone()),
                    None if decl.extends.is_some() && !builtin_parent => (Rc::new(ast::Func { args: vec![], ..def.clone() }), scope.clone()),
                    None => return err(def.loc, format!("class {}: a default argument needs a base class with a constructor", decl.name)),
                };
                let mut args = Vec::new();
                for (j, a) in pdef.args.iter().enumerate() {
                    if def.args.iter().any(|x| x.name == a.name) {
                        return err(def.loc, format!("the constructor of class {} has an argument {}, as the constructor of its base class", decl.name, a.name));
                    }
                    let mut a = a.clone();
                    let t = self.resolve_type(&pscope, &a.dt)?;
                    let tn = format!("default$type{}", j);
                    scope.borrow_mut().tbl.insert(tn.clone(), Sym::Type(t));
                    a.dt = ast::DataType { kind: TypeKind::Named(None, tn), signed: None, packed: vec![], loc: a.dt.loc };
                    passed.push(ast::mk(AK::Id(a.name.clone()), def.loc));
                    args.push(a);
                }
                def.args.splice(k..=k, args);
            }
            let spread = |v: Vec<ast::Expr>| if v.iter().any(is_default) { passed.clone() } else { v };
            let mut rest = std::mem::take(&mut def.body);
            if let Some(s) = rest.first_mut().filter(|s| is_super_new(s)) {
                match &mut s.s {
                    SK::MethodCall(_, _, a) => *a = spread(std::mem::take(a)),
                    SK::Call(_, a) if a.iter().flatten().any(is_default) => *a = passed.iter().cloned().map(Some).collect(),
                    _ => {}
                }
            }
            let mut body = Vec::new();
            if rest.first().map(is_super_new).unwrap_or(false) {
                if decl.ext_args.is_some() {
                    return err(rest[0].loc, format!("class {}: super.new() is called although the extends clause gives constructor arguments", decl.name));
                }
                body.push(rest.remove(0));
            } else if parent_ctor.is_some() || decl.ext_args.is_some() || builtin_parent {
                // `extends Base(args)`: the arguments of the implicit super.new()
                let args: Vec<ast::Expr> = decl.ext_args.clone().unwrap_or_default().into_iter().flatten().collect();
                let args = spread(args);
                let sup = ast::mk(AK::Id("super".into()), def.loc);
                body.push(ast::Stmt { s: SK::MethodCall(sup, "new".into(), args), loc: def.loc });
            }
            for (n, e, l) in inits {
                let this = ast::mk(AK::Id("this".into()), l);
                let lhs = ast::mk(AK::Member(Box::new(this), n), l);
                body.push(ast::Stmt { s: SK::Assign(lhs, e, false, None), loc: l });
            }
            body.extend(rest);
            def.body = body;
            let fe = Rc::new(RefCell::new(FEntry { def: Rc::new(def), scope: scope.clone(), id: None, cls: Some(c), is_static: false, slot: None, pure_: false, body: None }));
            methods.insert("new".into(), fe);
        }
        let this_var = {
            let t = self.class_ty(c);
            self.make_var(&scope, "this$", &t, vec![], false, decl.loc)
        };
        let ce = &mut self.classes[c as usize];
        ce.fields = fields;
        ce.methods = methods;
        ce.vslots = vslots;
        ce.cons = cons;
        ce.ifaces = ifaces;
        ce.vis = vis;
        ce.this_var = Some(this_var);
        ce.bbase = bbase;
        for (d, rand) in statics {
            let (name, l) = (d.name.clone(), d.loc);
            self.elab_items(&scope, &[Item::Decl(d)], &HashMap::new(), &mut HashMap::new())?;
            if rand != 0 {
                let sym = scope.borrow().tbl.get(&name).cloned();
                if let Some(Sym::Var(v)) = sym {
                    if self.d.vars[v as usize].ct.is_some() || self.d.vars[v as usize].kind != VKind::Logic {
                        return err(l, format!("static random property {} must be integral", name));
                    }
                    let mt = Rc::new(Ty::bits(1, false, true));
                    let mv = self.make_var(&scope, &format!("{}$rand_mode", name), &mt, vec![], false, l);
                    self.d.vars[mv as usize].init = V::from_u64(1, 1);
                    static_rand.retain(|x: &(VarId, VarId)| x.0 != v);
                    static_rand.push((v, mv));
                }
            }
        }
        self.classes[c as usize].static_rand = static_rand;
        self.classes[c as usize].static_cons = static_cons;
        // embedded covergroups: their bodies see every member
        for cg in cgs {
            self.cover_body(&scope, &cg)?;
        }
        Ok(())
    }

    // ------------------------------------------------------------ objects and members

    /// the variable `this` visible for a member named `name` found by lookup from `sc`
    pub(super) fn this_for(&mut self, sc: &ScopeRef, name: &str, l: Loc) -> R<Expr> {
        let mut cur = Some(sc.clone());
        let mut this_v = None;
        while let Some(s) = cur {
            let b = s.borrow();
            if let Some(Sym::Var(v)) = b.tbl.get("this") {
                this_v = Some(*v);
            }
            if b.tbl.contains_key(name) {
                break;
            }
            cur = b.parent.clone();
        }
        match this_v {
            Some(v) => {
                // a local member of a base class is not visible by name
                if let Some(c) = self.var_ty[v as usize].cls {
                    if let Some((ast::VIS_LOCAL, owner)) = self.classes.get(c as usize).and_then(|ce| ce.vis.get(name)).copied() {
                        if owner != c {
                            return err(l, format!("local member {} of class {} is not accessible in class {}", name, self.classes[owner as usize].name, self.classes[c as usize].name));
                        }
                    }
                }
                Ok(self.var_expr(v).0)
            }
            None => err(l, format!("non-static member {} used without an object", name)),
        }
    }

    /// the classes whose scopes enclose `sc`, innermost first
    fn enclosing_classes(&self, sc: &ScopeRef) -> Vec<u32> {
        let mut out = Vec::new();
        let mut cur = Some(sc.clone());
        while let Some(s) = cur {
            if let Some(i) = self.classes.iter().position(|ce| Rc::ptr_eq(&ce.scope, &s)) {
                out.push(i as u32);
            }
            cur = s.borrow().parent.clone();
        }
        out
    }

    /// `obj.name` from scope `sc` where `obj` is of class `c`: local members
    /// are visible in their class (and classes nested in it), protected ones
    /// also in derived classes
    pub(super) fn check_access(&self, sc: &ScopeRef, c: u32, name: &str, l: Loc) -> R<()> {
        let (v, owner) = match self.classes.get(c as usize).and_then(|ce| ce.vis.get(name)) {
            Some(x) => *x,
            None => return Ok(()),
        };
        let ok = self.enclosing_classes(sc).into_iter().any(|x| if v == ast::VIS_LOCAL { x == owner } else { self.derives(x, owner) });
        if ok {
            return Ok(());
        }
        let what = if v == ast::VIS_LOCAL { "local" } else { "protected" };
        err(l, format!("{} member {} of class {} is not accessible here", what, name, self.classes[owner as usize].name))
    }

    /// if `e` denotes a class object: its handle expression, its class and whether it is `super`
    pub(super) fn class_obj(&mut self, sc: &ScopeRef, e: &ast::Expr) -> R<Option<(Expr, u32, bool)>> {
        let l = e.loc;
        Ok(match &e.k {
            AK::Id(n) if n == "super" => {
                let v = match lookup(sc, "this") {
                    Some(Sym::Var(v)) => v,
                    _ => return err(l, "super used outside a method"),
                };
                let c = self.var_ty[v as usize].cls.unwrap_or(0);
                let p = match self.classes[c as usize].parent {
                    Some(p) => p,
                    None => return err(l, format!("class {} has no base class", self.classes[c as usize].name)),
                };
                let mut x = self.var_expr(v).0;
                x.cls = Some(p);
                Some((x, p, true))
            }
            AK::Id(n) => match lookup(sc, n) {
                Some(Sym::Var(v)) => match self.var_ty[v as usize].cls {
                    Some(c) if !self.d.vars[v as usize].is_array() => Some((self.var_expr(v).0, c, false)),
                    _ => None,
                },
                Some(Sym::Prop(idx, t)) => match t.cls {
                    Some(c) => {
                        let th = self.this_for(sc, n, l)?;
                        Some((prop_expr(th, idx, &t), c, false))
                    }
                    None => None,
                },
                _ => None,
            },
            AK::Scoped(p, n) => match self.scoped_lookup(sc, p, n, l)? {
                Some(Sym::Var(v)) => self.var_ty[v as usize].cls.map(|c| (self.var_expr(v).0, c, false)),
                _ => None,
            },
            AK::TScoped(t, n) => match self.tscoped_lookup(sc, t, n, l)? {
                Some(Sym::Var(v)) => self.var_ty[v as usize].cls.map(|c| (self.var_expr(v).0, c, false)),
                _ => None,
            },
            AK::Member(b, f) => {
                if let Some((be, c, _)) = self.class_obj(sc, b)? {
                    self.class_members(c, l)?;
                    self.check_access(sc, c, f, l)?;
                    let sym = self.classes[c as usize].scope.borrow().tbl.get(f).cloned();
                    match sym {
                        Some(Sym::Prop(idx, t)) => t.cls.map(|c2| (prop_expr(be, idx, &t), c2, false)),
                        Some(Sym::Var(v)) => self.var_ty[v as usize].cls.map(|c2| (self.var_expr(v).0, c2, false)),
                        Some(Sym::Func(_)) => {
                            let x = self.select(sc, e)?.0;
                            x.cls.map(|c2| (x, c2, false))
                        }
                        _ => None,
                    }
                } else if let Some(s) = self.scope_of(sc, b)? {
                    let sym = s.borrow().tbl.get(f).cloned();
                    match sym {
                        Some(Sym::Var(v)) if !self.d.vars[v as usize].is_array() => self.var_ty[v as usize].cls.map(|c2| (self.var_expr(v).0, c2, false)),
                        _ => None,
                    }
                } else {
                    // a class handle member of a struct (`s.c`)
                    match self.select(sc, e) {
                        Ok((x, _)) => x.cls.map(|c| (x, c, false)),
                        Err(_) => None,
                    }
                }
            }
            AK::Index(..) | AK::Call(..) | AK::MethodCall(..) => {
                // an element of a generate-block array or instance array is a scope
                if matches!(e.k, AK::Index(..)) && matches!(self.scope_of(sc, e), Ok(Some(_))) {
                    return Ok(None);
                }
                if let AK::MethodCall(o, _, _) = &e.k {
                    // a hierarchical function call
                    if let Ok(Some(_)) = self.scope_of(sc, o) {
                        let x = self.select_or_expr(sc, e)?.0;
                        return Ok(x.cls.map(|c| (x, c, false)));
                    }
                }
                let x = self.select_or_expr(sc, e)?.0;
                x.cls.map(|c| (x, c, false))
            }
            AK::Cast(_, _) => {
                let x = self.expr(sc, e)?;
                x.cls.map(|c| (x, c, false))
            }
            _ => None,
        })
    }

    /// `b.f` where `b` is a class object
    pub(super) fn class_member_sel(&mut self, sc: &ScopeRef, b: &ast::Expr, f: &str, l: Loc) -> R<Option<(Expr, Rc<Ty>)>> {
        let (be, c, is_super) = match self.class_obj(sc, b)? {
            Some(x) => x,
            None => return Ok(None),
        };
        self.class_members(c, l)?;
        if self.classes[c as usize].builtin.is_some() {
            return match self.class_method_call(sc, b, f, &[], false, l)? {
                Some(Inv::E(e)) => {
                    let t = self.expr_ty(&e);
                    Ok(Some((e, t)))
                }
                _ => err(l, format!("task {} used as a value", f)),
            };
        }
        self.check_access(sc, c, f, l)?;
        let sym = self.classes[c as usize].scope.borrow().tbl.get(f).cloned();
        match sym {
            Some(Sym::Prop(idx, t)) => Ok(Some((prop_expr(be, idx, &t), t))),
            Some(Sym::Func(fe)) => match self.invoke(sc, &fe, Some(be), !is_super, &[], false, l)? {
                Inv::E(e) => {
                    let t = self.expr_ty(&e);
                    Ok(Some((e, t)))
                }
                Inv::S(_) => err(l, format!("task {} used as a value", f)),
            },
            Some(sym) => Ok(Some(self.sym_value(sym, f, l)?)),
            None => err(l, format!("class {} has no member {}", self.classes[c as usize].name, f)),
        }
    }

    /// `b.n` where `b` is a class object and `n` a static property (a
    /// variable of the class scope)
    pub(super) fn static_member(&mut self, sc: &ScopeRef, b: &ast::Expr, n: &str) -> R<Option<Sym>> {
        let c = match self.class_obj(sc, b) {
            Ok(Some((_, c, _))) => c,
            _ => return Ok(None),
        };
        self.class_members(c, b.loc)?;
        let sym = self.classes[c as usize].scope.borrow().tbl.get(n).cloned();
        Ok(match sym {
            Some(Sym::Var(v)) => {
                self.check_access(sc, c, n, b.loc)?;
                Some(Sym::Var(v))
            }
            _ => None,
        })
    }

    /// `b.f` as an assignment target where `b` is a class object
    pub(super) fn class_member_lv(&mut self, sc: &ScopeRef, b: &ast::Expr, f: &str, l: Loc) -> R<Option<(LV, Rc<Ty>)>> {
        let (be, c, _) = match self.class_obj(sc, b)? {
            Some(x) => x,
            None => return Ok(None),
        };
        self.class_members(c, l)?;
        self.check_access(sc, c, f, l)?;
        let sym = self.classes[c as usize].scope.borrow().tbl.get(f).cloned();
        match sym {
            Some(Sym::Prop(idx, t)) => Ok(Some((LV::Prop(Box::new(be), idx), t))),
            Some(Sym::Var(v)) => {
                self.check_not_const(v, l)?;
                Ok(Some((LV::Var(v), self.var_ty[v as usize].clone())))
            }
            Some(_) => err(l, format!("{} is not assignable", f)),
            None => err(l, format!("class {} has no member {}", self.classes[c as usize].name, f)),
        }
    }

    // ------------------------------------------------------------ method calls

    /// a function value as a statement (result discarded)
    pub(super) fn discard(&mut self, sc: &ScopeRef, e: Expr, l: Loc) -> Stmt {
        self.tmp_count += 1;
        let tt = Rc::new(Ty::bits(e.w.max(1), false, false));
        let tmp = self.make_var(sc, &format!("$void{}", self.tmp_count), &tt, vec![], false, l);
        let mut e = e;
        if e.real {
            e = to_width(e, tt.w);
        }
        Stmt::Assign(LV::Var(tmp), e)
    }

    fn inv(&mut self, sc: &ScopeRef, e: Expr, stmt: bool, l: Loc) -> Inv {
        if stmt {
            Inv::S(self.discard(sc, e, l))
        } else {
            Inv::E(e)
        }
    }

    /// call method `fe` on object `this`; `virt`: dispatch virtual methods dynamically
    pub(super) fn invoke(&mut self, sc: &ScopeRef, fe: &Rc<RefCell<FEntry>>, this: Option<Expr>, virt: bool, args: &[Option<ast::Expr>], stmt: bool, l: Loc) -> R<Inv> {
        let (is_static, slot, pure_) = {
            let f = fe.borrow();
            (f.is_static, f.slot, f.pure_)
        };
        if pure_ && !virt {
            return err(l, format!("call of pure virtual method {}", fe.borrow().def.name));
        }
        let fid = self.func_ir(fe)?;
        let func = self.d.funcs[fid as usize].clone();
        let skip = if is_static { 0 } else { 1 };
        self.bind_this = if is_static { None } else { this.clone() };
        let mark = self.out_post.len();
        let r = self.bind_args(sc, fe, &func, args, skip, l);
        self.bind_this = None;
        let (mut ins, outs) = r?;
        let post = self.out_post.split_off(mark);
        if !is_static {
            let t = match this {
                Some(t) => t,
                None => return err(l, format!("method {} called without an object", fe.borrow().def.name)),
            };
            ins.insert(0, t);
        }
        let owner_iface = fe.borrow().cls.map(|c| self.classes[c as usize].is_iface).unwrap_or(false);
        let vs = if owner_iface {
            // an interface method: looked up in the object's interface map
            Some(IFACE_SLOT)
        } else if virt && !is_static {
            slot
        } else {
            None
        };
        if !stmt {
            let ret = match func.ret {
                Some(r) if !func.is_task => r,
                _ => return err(l, format!("void function or task {} used in an expression", fe.borrow().def.name)),
            };
            if !outs.is_empty() {
                // call as a statement copying the result into a temporary too
                let t = self.var_ty[ret as usize].clone();
                self.tmp_count += 1;
                let tmp = self.make_var(sc, &format!("$ret{}", self.tmp_count), &t, vec![], false, l);
                let mut outs = outs;
                outs.push((LV::Var(tmp), ret));
                let mut st = match vs {
                    Some(s) => Stmt::VTask(fid, s, ins, outs),
                    None => Stmt::Task(fid, ins, outs),
                };
                if !post.is_empty() {
                    let mut b = vec![st];
                    b.extend(post);
                    st = Stmt::Block(None, b);
                }
                let mut x = self.ret_expr(EK::Var(tmp), ret);
                x.k = EK::Seq(Box::new(st), Box::new(self.var_expr(tmp).0));
                return Ok(Inv::E(x));
            }
            let k = match vs {
                Some(s) => EK::VCall(fid, s, ins),
                None => EK::Call(fid, ins),
            };
            return Ok(Inv::E(self.ret_expr(k, ret)));
        }
        if func.is_task || func.ret.is_none() || !outs.is_empty() || vs.is_some() {
            let st = match vs {
                Some(s) => Stmt::VTask(fid, s, ins, outs),
                None => Stmt::Task(fid, ins, outs),
            };
            if !post.is_empty() {
                let mut b = vec![st];
                b.extend(post);
                return Ok(Inv::S(Stmt::Block(None, b)));
            }
            return Ok(Inv::S(st));
        }
        let e = self.ret_expr(EK::Call(fid, ins), func.ret.unwrap());
        Ok(Inv::S(self.discard(sc, e, l)))
    }

    /// a method called by name (`m(...)`, `C::m(...)`) from inside a class
    pub(super) fn method_by_name_inv(&mut self, sc: &ScopeRef, fe: &Rc<RefCell<FEntry>>, f: &ast::Expr, args: &[Option<ast::Expr>], stmt: bool, l: Loc) -> R<Inv> {
        let is_static = fe.borrow().is_static;
        let (this, virt) = match &f.k {
            _ if is_static => (None, false),
            AK::Id(n) => (Some(self.this_for(sc, n, l)?), true),
            AK::Scoped(_, n) | AK::TScoped(_, n) => (Some(self.this_for(sc, n, l)?), false),
            _ => (None, false),
        };
        self.invoke(sc, fe, this, virt, args, stmt, l)
    }

    pub(super) fn method_by_name(&mut self, sc: &ScopeRef, fe: &Rc<RefCell<FEntry>>, f: &ast::Expr, args: &[Option<ast::Expr>], l: Loc) -> R<Expr> {
        match self.method_by_name_inv(sc, fe, f, args, false, l)? {
            Inv::E(e) => Ok(e),
            Inv::S(_) => err(l, "task used in an expression"),
        }
    }

    /// `obj.m(args)` where `obj` is a class object (None if it is not)
    pub(super) fn class_method_call(&mut self, sc: &ScopeRef, obj: &ast::Expr, m: &str, args: &[ast::Expr], stmt: bool, l: Loc) -> R<Option<Inv>> {
        if m == "rand_mode" || m == "constraint_mode" {
            if let Some(r) = self.member_mode_call(sc, obj, m, args, stmt, l)? {
                return Ok(Some(r));
            }
        }
        let (be, c, is_super) = match self.class_obj(sc, obj)? {
            Some(x) => x,
            None => return Ok(None),
        };
        self.class_members(c, l)?;
        if let Some(b) = self.classes[c as usize].builtin {
            if m == "new" && is_super {
                // `super.new(...)` in a class derived from a built-in class:
                // the built-in object
                let v = match lookup(sc, "this") {
                    Some(Sym::Var(v)) => v,
                    _ => return err(l, "super used outside a method"),
                };
                let this = self.var_expr(v).0;
                let a: Vec<Option<ast::Expr>> = args.iter().cloned().map(Some).collect();
                let ne = self.new_expr(sc, c, &a, l)?;
                return Ok(Some(Inv::S(Stmt::Assign(LV::Prop(Box::new(this), 0), ne))));
            }
            return self.builtin_method(sc, be, c, b, m, args, stmt, l).map(Some);
        }
        if let Some((p, _)) = self.classes[c as usize].bbase {
            // a method of the built-in base class (the object is found at
            // run time through the hidden property)
            if !self.classes[c as usize].methods.contains_key(m) && m != "new" {
                let b = self.classes[p as usize].builtin.unwrap();
                return self.builtin_method(sc, be, p, b, m, args, stmt, l).map(Some);
            }
        }
        if m != "new" {
            self.check_access(sc, c, m, l)?;
        }
        let a: Vec<Option<ast::Expr>> = args.iter().cloned().map(Some).collect();
        if !self.classes[c as usize].methods.contains_key(m) || m == "new" {
            match m {
                "randomize" => {
                    let e = self.randomize_obj(sc, be, c, args, None, l)?;
                    return Ok(Some(self.inv(sc, e, stmt, l)));
                }
                "rand_mode" | "constraint_mode" => {
                    let (on, query) = match args.first() {
                        Some(x) => (to_width(self.expr(sc, x)?, 1), false),
                        None => (Expr::konst(1, false, V::zero(1)), true),
                    };
                    if query {
                        return err(l, format!("{}() query needs a property or constraint", m));
                    }
                    let e = if m == "rand_mode" {
                        sys("$__h_randmode", vec![be, Expr::int32(-1), on], 32, true)
                    } else {
                        let (w, v) = val::from_str("");
                        let mut ne = Expr::konst(w.max(8), false, if w == 0 { V::zero(8) } else { v });
                        ne.st = true;
                        sys("$__h_consmode", vec![be, ne, on], 32, true)
                    };
                    return Ok(Some(self.inv(sc, e, true, l)));
                }
                "new" if is_super => {
                    return match self.classes[c as usize].methods.get("new").cloned() {
                        Some(fe) => Ok(Some(self.invoke(sc, &fe, Some(be), false, &a, stmt, l)?)),
                        None => Ok(Some(Inv::S(Stmt::Null))),
                    };
                }
                "srandom" => {
                    let x = match args.first() {
                        Some(x) => to_width(self.expr(sc, x)?, 64),
                        None => return err(l, "srandom needs a seed"),
                    };
                    let e = sys("$__h_srandom", vec![be, x], 32, true);
                    return Ok(Some(self.inv(sc, e, true, l)));
                }
                "get_randstate" => {
                    let mut e = sys("$__h_getrs", vec![be], STR_W, false);
                    e.st = true;
                    return Ok(Some(self.inv(sc, e, stmt, l)));
                }
                "set_randstate" => {
                    let x = match args.first() {
                        Some(x) => super::to_string(self.expr(sc, x)?),
                        None => return err(l, "set_randstate needs a state"),
                    };
                    let e = sys("$__h_setrs", vec![be, x], 32, true);
                    return Ok(Some(self.inv(sc, e, true, l)));
                }
                _ => return err(l, format!("class {} has no method {}", self.classes[c as usize].name, m)),
            }
        }
        let fe = self.classes[c as usize].methods.get(m).cloned().unwrap();
        Ok(Some(self.invoke(sc, &fe, Some(be), !is_super, &a, stmt, l)?))
    }

    /// `obj.x.rand_mode(on)`, `obj.c.constraint_mode(on)` (and the query forms)
    fn member_mode_call(&mut self, sc: &ScopeRef, obj: &ast::Expr, m: &str, args: &[ast::Expr], stmt: bool, l: Loc) -> R<Option<Inv>> {
        let (be, c, name) = match &obj.k {
            AK::Member(b, f) => match self.class_obj(sc, b)? {
                Some((be, c, _)) => (be, c, f.clone()),
                None => return Ok(None),
            },
            AK::Id(f) => match lookup(sc, f) {
                Some(Sym::Prop(..)) | Some(Sym::Cons(_)) => {
                    let th = self.this_for(sc, f, l)?;
                    let c = th.cls.unwrap_or(0);
                    (th, c, f.clone())
                }
                _ => return Ok(None),
            },
            _ => return Ok(None),
        };
        self.class_members(c, l)?;
        self.check_access(sc, c, &name, l)?;
        let sym = self.classes[c as usize].scope.borrow().tbl.get(&name).cloned();
        let on = match args.first() {
            Some(x) => Some(to_width(self_det(self.expr(sc, x)?), 1)),
            None => None,
        };
        // a static random property: its mode is shared by all instances
        if let (Some(Sym::Var(v)), "rand_mode") = (&sym, m) {
            let mv = match self.classes[c as usize].static_rand.iter().find(|x| x.0 == *v) {
                Some(x) => x.1,
                None => return err(l, format!("{} is not a random property", name)),
            };
            let _ = be;
            return Ok(Some(match on {
                Some(on) => Inv::S(Stmt::Assign(LV::Var(mv), on)),
                None => {
                    let e = to_width(self.var_expr(mv).0, 32);
                    self.inv(sc, e, stmt, l)
                }
            }));
        }
        // a static constraint block: its mode is shared by all instances
        if let (Some(Sym::Cons(cn)), "constraint_mode") = (&sym, m) {
            if let Some(mv) = self.classes[c as usize].static_cons.iter().find(|x| x.0 == *cn).map(|x| x.1) {
                return Ok(Some(match on {
                    Some(on) => Inv::S(Stmt::Assign(LV::Var(mv), on)),
                    None => {
                        let e = to_width(self.var_expr(mv).0, 32);
                        self.inv(sc, e, stmt, l)
                    }
                }));
            }
        }
        let key = match (&sym, m) {
            (Some(Sym::Prop(idx, _)), "rand_mode") => Expr::int32(*idx as i64),
            (Some(Sym::Cons(n)), "constraint_mode") => {
                let (w, v) = val::from_str(n);
                let mut e = Expr::konst(w, false, v);
                e.st = true;
                e
            }
            (Some(Sym::Prop(..)), _) | (Some(Sym::Cons(_)), _) => return err(l, format!("{} on {}", m, name)),
            _ => return Ok(None),
        };
        let n = if m == "rand_mode" { "$__h_randmode" } else { "$__h_consmode" };
        Ok(Some(match on {
            Some(on) => {
                let e = sys(n, vec![be, key, on], 32, true);
                self.inv(sc, e, true, l)
            }
            None => {
                let e = sys(&format!("{}_q", n), vec![be, key], 32, true);
                self.inv(sc, e, stmt, l)
            }
        }))
    }

    /// methods of mailbox, semaphore and process
    #[allow(clippy::too_many_arguments)]
    fn builtin_method(&mut self, sc: &ScopeRef, h: Expr, c: u32, b: Builtin, m: &str, args: &[ast::Expr], stmt: bool, l: Loc) -> R<Inv> {
        let arg = |k: usize| -> R<&ast::Expr> { args.get(k).ok_or_else(|| ElabError { loc: l, msg: format!("{} needs an argument", m) }) };
        let count = |el: &mut Elab| -> R<Expr> {
            Ok(match args.first() {
                Some(x) => to_width(self_det(el.expr(sc, x)?), 32),
                None => Expr::int32(1),
            })
        };
        let e = match (b, m) {
            (Builtin::Mailbox, "num") => sys("$__h_mb_num", vec![h], 32, true),
            (Builtin::Mailbox, "put") => {
                let x = self.mb_value(sc, c, arg(0)?)?;
                let can = sys("$__h_mb_canput", vec![h.clone()], 1, false);
                let push = sys("$__h_mb_push", vec![h, x], 1, false);
                let d = self.discard(sc, push, l);
                return Ok(Inv::S(Stmt::Block(None, vec![wait_until(can), d])));
            }
            (Builtin::Mailbox, "try_put") => {
                let x = self.mb_value(sc, c, arg(0)?)?;
                sys("$__h_mb_tryput", vec![h, x], 32, true)
            }
            (Builtin::Mailbox, "get" | "peek") => {
                let (lv, t) = self.lval(sc, arg(0)?)?;
                let mut x = sys(if m == "get" { "$__h_mb_pop" } else { "$__h_mb_peekv" }, vec![h.clone()], t.w, t.s);
                x.cls = t.cls;
                // a container message: a copy of the one in the mailbox
                x.ct = t.cont.as_ref().map(|c| c.ct.clone());
                let can = sys("$__h_mb_canget", vec![h], 1, false);
                return Ok(Inv::S(Stmt::Block(None, vec![wait_until(can), Stmt::Assign(lv, x)])));
            }
            (Builtin::Mailbox, "try_get" | "try_peek") => {
                let (lv, t) = self.lval(sc, arg(0)?)?;
                let mut x = sys(if m == "try_get" { "$__h_mb_pop" } else { "$__h_mb_peekv" }, vec![h.clone()], t.w, t.s);
                let ae = match &t.cont {
                    Some(c) => {
                        x.ct = Some(c.ct.clone());
                        Expr::new(EK::Seq(Box::new(Stmt::Assign(lv, x)), Box::new(Expr::int32(0))), 32, true)
                    }
                    None => Expr::new(EK::AssignE(Box::new(lv), Box::new(x), None), t.w, t.s),
                };
                sys(if m == "try_get" { "$__h_mb_tryget" } else { "$__h_mb_trypeek" }, vec![h, ae], 32, true)
            }
            (Builtin::Semaphore, "get") => {
                let n = count(self)?;
                let can = sys("$__h_sem_canget", vec![h.clone(), n.clone()], 1, false);
                let take = sys("$__h_sem_take", vec![h, n], 1, false);
                let d = self.discard(sc, take, l);
                return Ok(Inv::S(Stmt::Block(None, vec![wait_until(can), d])));
            }
            (Builtin::Semaphore, "put") => {
                let n = count(self)?;
                let e = sys("$__h_sem_put", vec![h, n], 1, false);
                return Ok(Inv::S(self.discard(sc, e, l)));
            }
            (Builtin::Semaphore, "try_get") => {
                let n = count(self)?;
                sys("$__h_sem_tryget", vec![h, n], 32, true)
            }
            (Builtin::Process, "status") => sys("$__h_proc_status", vec![h], 32, false),
            (Builtin::Process, "kill") => {
                let e = sys("$__h_proc_kill", vec![h], 1, false);
                return Ok(Inv::S(self.discard(sc, e, l)));
            }
            (Builtin::Process, "suspend") => {
                // `$__h_proc_suspend` is true when the process suspended
                // itself: it then waits until another process resumes it
                let susp = sys("$__h_proc_suspend", vec![h.clone()], 1, false);
                let st = sys("$__h_proc_status", vec![h], 32, false);
                let not_susp = Expr::new(EK::Bin(BOp::Ne, Box::new(st), Box::new(Expr::konst(32, false, V::from_u64(32, 3)))), 1, false);
                return Ok(Inv::S(Stmt::If(susp, Box::new(wait_until(not_susp)), Box::new(Stmt::Null))));
            }
            (Builtin::Process, "resume") => {
                let e = sys("$__h_proc_resume", vec![h], 1, false);
                return Ok(Inv::S(self.discard(sc, e, l)));
            }
            (Builtin::Process, "await") => {
                let done = sys("$__h_proc_done", vec![h], 1, false);
                return Ok(Inv::S(wait_until(done)));
            }
            (Builtin::Process, "srandom") => {
                let x = to_width(self.expr(sc, arg(0)?)?, 64);
                let e = sys("$__h_psrandom", vec![h, x], 32, true);
                return Ok(Inv::S(self.discard(sc, e, l)));
            }
            (Builtin::Process, "get_randstate") => {
                let mut e = sys("$__h_pgetrs", vec![h], STR_W, false);
                e.st = true;
                e
            }
            (Builtin::Process, "set_randstate") => {
                let x = super::to_string(self.expr(sc, arg(0)?)?);
                let e = sys("$__h_psetrs", vec![h, x], 32, true);
                return Ok(Inv::S(self.discard(sc, e, l)));
            }
            _ => return err(l, format!("unsupported method {} of the built-in class {}", m, self.classes[c as usize].name)),
        };
        Ok(self.inv(sc, e, stmt, l))
    }

    /// a value put into a mailbox
    fn mb_value(&mut self, sc: &ScopeRef, c: u32, x: &ast::Expr) -> R<Expr> {
        // a container is put as a copy (held by the mailbox, see sdyn.rs)
        match self.classes[c as usize].elem.clone() {
            Some(t) if t.cont.is_some() => Ok(elab_sdyn::cbox(self.assign_rhs_ty(sc, &t, x)?)),
            Some(t) => self.assign_rhs_ty(sc, &t, x),
            None => {
                let e = self.expr(sc, x)?;
                if e.ct.is_some() {
                    return Ok(elab_sdyn::cbox(e));
                }
                Ok(if e.real { e } else { self_det(e) })
            }
        }
    }

    // ------------------------------------------------------------ construction, copies, casts

    /// right-hand side for a target of class type `t`
    pub(super) fn class_rhs(&mut self, sc: &ScopeRef, t: &Rc<Ty>, rhs: &ast::Expr) -> R<Expr> {
        let c = t.cls.unwrap();
        let l = rhs.loc;
        let mut e = match &rhs.k {
            AK::ClassNew(args) => self.new_expr(sc, c, args, l)?,
            AK::Null => Expr::konst(64, false, V::zero(64)),
            _ => {
                let e = self.expr(sc, rhs)?;
                if e.ct.is_some() || e.real || e.st {
                    return err(l, "incompatible value assigned to a class handle");
                }
                if let Some(ec) = e.cls {
                    // the base classes of ec are known once its members are
                    self.class_members(ec, l)?;
                    let bi = self.classes[c as usize].builtin.is_some() || self.classes[ec as usize].builtin.is_some();
                    if !bi && !self.derives(ec, c) {
                        return err(l, format!("a handle of class {} cannot be assigned to a handle of class {} (use $cast)", self.classes[ec as usize].name, self.classes[c as usize].name));
                    }
                }
                to_width(e, 64)
            }
        };
        e.cls = Some(c);
        Ok(e)
    }

    /// `new(args)` for class `c`
    pub(super) fn new_expr(&mut self, sc: &ScopeRef, c: u32, args: &[Option<ast::Expr>], l: Loc) -> R<Expr> {
        self.class_members(c, l)?;
        let mut e = match self.classes[c as usize].builtin {
            Some(Builtin::Mailbox) => {
                let b = match args.first().cloned().flatten() {
                    Some(x) => to_width(self_det(self.expr(sc, &x)?), 32),
                    None => Expr::int32(0),
                };
                sys("$__h_mb_new", vec![b], 64, false)
            }
            Some(Builtin::Semaphore) => {
                let b = match args.first().cloned().flatten() {
                    Some(x) => to_width(self_det(self.expr(sc, &x)?), 32),
                    None => Expr::int32(0),
                };
                sys("$__h_sem_new", vec![b], 64, false)
            }
            Some(Builtin::Process) => return err(l, "process objects cannot be created with new"),
            None => {
                if self.classes[c as usize].is_iface {
                    return err(l, format!("cannot create an object of the interface class {}", self.classes[c as usize].name));
                }
                if self.classes[c as usize].is_virtual {
                    return err(l, format!("cannot create an object of the virtual class {}", self.classes[c as usize].name));
                }
                self.check_access(sc, c, "new", l)?;
                match self.classes[c as usize].methods.get("new").cloned() {
                    Some(fe) => {
                        let fid = self.func_ir(&fe)?;
                        let func = self.d.funcs[fid as usize].clone();
                        let mark = self.out_post.len();
                        let (ins, _) = self.bind_args(sc, &fe, &func, args, 1, l)?;
                        self.out_post.truncate(mark);
                        Expr::new(EK::New(c, Some(fid), ins), 64, false)
                    }
                    None => {
                        if args.iter().any(|a| a.is_some()) {
                            return err(l, format!("class {} has no constructor with arguments", self.classes[c as usize].name));
                        }
                        Expr::new(EK::New(c, None, vec![]), 64, false)
                    }
                }
            }
        };
        e.cls = Some(c);
        Ok(e)
    }

    /// a typed constructor call `C::new`, `C#(...)::new(args)` (8.8): the
    /// class named before `::new`, None if `f` is not of that form
    pub(super) fn typed_new_class(&mut self, sc: &ScopeRef, f: &ast::Expr) -> R<Option<u32>> {
        let dt = match &f.k {
            AK::Scoped(p, n) if n == "new" => {
                if self.packages.contains_key(p) && !matches!(lookup(sc, p), Some(Sym::Class(_) | Sym::ClassGen(_) | Sym::Type(_))) {
                    return Ok(None);
                }
                ast::DataType { kind: TypeKind::Named(None, p.clone()), signed: None, packed: vec![], loc: f.loc }
            }
            AK::TScoped(t, n) if n == "new" => (**t).clone(),
            _ => return Ok(None),
        };
        let t = self.resolve_type(sc, &dt)?;
        match t.cls {
            Some(c) => Ok(Some(c)),
            None => err(f.loc, "::new needs a class type"),
        }
    }

    /// `new h`: a shallow copy
    pub(super) fn new_copy(&mut self, sc: &ScopeRef, src: &ast::Expr, l: Loc) -> R<Expr> {
        let e = self.expr(sc, src)?;
        let c = match e.cls {
            Some(c) if self.classes[c as usize].builtin.is_none() => c,
            _ => return err(l, "new h needs a class object"),
        };
        let mut x = sys("$__h_copy", vec![e], 64, false);
        x.cls = Some(c);
        Ok(x)
    }

    /// `$cast(dest, src)`: value 1 if the cast succeeded
    pub(super) fn dyncast_expr(&mut self, sc: &ScopeRef, args: &[Option<ast::Expr>], l: Loc) -> R<Expr> {
        let (d, s) = match args {
            [Some(d), Some(s)] => (d, s),
            _ => return err(l, "$cast needs two arguments"),
        };
        let (lv, t) = self.lval(sc, d)?;
        let src = self.expr(sc, s)?;
        if src.ct.is_some() || t.cont.is_some() {
            return err(l, "$cast of containers is not supported");
        }
        let (to, src) = if let Some(c) = t.cls {
            (CastTo::Class(c), to_width(src, 64))
        } else if let Some(e) = &t.enm {
            (CastTo::Enum(e.clone()), if src.real { to_width(src, t.w) } else { self_det(src) })
        } else if t.kind == VKind::Real {
            (CastTo::Any, to_real(src))
        } else {
            (CastTo::Any, super::elab_str::to_target(src, t.kind == VKind::Str, t.w))
        };
        Ok(Expr::new(EK::DynCast(Box::new(lv), Box::new(src), to), 32, true))
    }

    // ------------------------------------------------------------ randomization

    /// special function calls: `randomize(...)`, `std::randomize(...)`, `process::self()`
    pub(super) fn special_call(&mut self, sc: &ScopeRef, f: &ast::Expr, args: &[Option<ast::Expr>], with: Option<(Option<&[String]>, &[ast::Cons])>, l: Loc) -> R<Option<Expr>> {
        let flat = |a: &[Option<ast::Expr>]| -> Vec<ast::Expr> { a.iter().flatten().cloned().collect() };
        match &f.k {
            AK::Id(n) if n == "randomize" && lookup_func(sc, "randomize").is_none() => {
                if let Some(Sym::Var(v)) = lookup(sc, "this") {
                    let th = self.var_expr(v).0;
                    let c = th.cls.unwrap_or(0);
                    return Ok(Some(self.randomize_obj(sc, th, c, &flat(args), with, l)?));
                }
                Ok(Some(self.randomize_std(sc, &flat(args), with, l)?))
            }
            AK::Scoped(p, n) if p == "std" && n == "randomize" => Ok(Some(self.randomize_std(sc, &flat(args), with, l)?)),
            AK::Scoped(p, n) if p == "process" && n == "self" && !matches!(lookup(sc, "process"), Some(Sym::Class(_) | Sym::ClassGen(_))) => {
                let c = self.builtin_class("process", None);
                let mut e = sys("$__h_proc_self", vec![], 64, false);
                e.cls = Some(c);
                Ok(Some(e))
            }
            _ => Ok(None),
        }
    }

    /// `randomize(...) with {...}`
    pub(super) fn rand_with(&mut self, sc: &ScopeRef, call: &ast::Expr, ids: Option<&[String]>, items: &[ast::Cons], l: Loc) -> R<Expr> {
        match &call.k {
            AK::MethodCall(o, _, args) => match self.class_obj(sc, o)? {
                Some((be, c, _)) => self.randomize_obj(sc, be, c, args, Some((ids, items)), l),
                None => err(l, "randomize() with on a non-class object"),
            },
            AK::Call(f, args) => match self.special_call(sc, f, args, Some((ids, items)), l)? {
                Some(e) => Ok(e),
                None => err(l, "randomize() with on a user function"),
            },
            _ => err(l, "bad randomize() with call"),
        }
    }

    /// `obj.randomize(vars) [with {...}]`
    fn randomize_obj(&mut self, sc: &ScopeRef, be: Expr, c: u32, args: &[ast::Expr], with: Option<(Option<&[String]>, &[ast::Cons])>, l: Loc) -> R<Expr> {
        self.class_members(c, l)?;
        if self.classes[c as usize].builtin.is_some() {
            return err(l, "randomize() of a built-in class");
        }
        // inline constraints see the object's members first, then the caller's scope
        let ws = new_scope(Some(sc), &sc.borrow().path.clone());
        self.tmp_count += 1;
        let t = self.class_ty(c);
        let wv = self.make_var(&ws, &format!("$wthis{}", self.tmp_count), &t, vec![], false, l);
        {
            let ctbl: Vec<(String, Sym)> = self.classes[c as usize].scope.borrow().tbl.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            let mut w = ws.borrow_mut();
            for (k, v) in ctbl {
                let keep = matches!(v, Sym::Prop(..) | Sym::Var(_) | Sym::Func(_) | Sym::Const(..) | Sym::Cons(_));
                let listed = match with.and_then(|w| w.0) {
                    Some(ids) => ids.contains(&k),
                    None => true,
                };
                if keep && listed {
                    w.tbl.insert(k, v);
                }
            }
            w.tbl.insert("this".into(), Sym::Var(wv));
            // marks the scope of inline constraints for `local::`
            w.tbl.insert("$with".into(), Sym::Var(wv));
        }
        let mut vars = Vec::new();
        for a in args {
            if matches!(a.k, AK::Null) {
                // randomize(null): no random variable, the constraints are
                // only checked (18.11.1)
                if args.len() != 1 {
                    return err(a.loc, "randomize(null) takes no other argument");
                }
                vars.push(Expr::konst(64, false, V::zero(64)));
                continue;
            }
            let (x, _) = self.select(&ws, a)?;
            vars.push(x);
        }
        let items = match with {
            Some((_, items)) => self.cons_items(&ws, items)?,
            None => vec![],
        };
        let rc = RandCall { obj: Some(to_width(be, 64)), with_this: Some(wv), with: items, vars };
        Ok(Expr::new(EK::Randomize(Box::new(rc)), 32, true))
    }

    /// `std::randomize(vars) [with {...}]`
    fn randomize_std(&mut self, sc: &ScopeRef, args: &[ast::Expr], with: Option<(Option<&[String]>, &[ast::Cons])>, l: Loc) -> R<Expr> {
        let mut vars = Vec::new();
        for a in args {
            if let Some(v) = self.whole_array(sc, a)? {
                // a fixed-size array: every element
                if self.d.vars[v as usize].ct.is_some() || self.d.vars[v as usize].kind != VKind::Logic {
                    return err(a.loc, "std::randomize of this array type is not supported");
                }
                vars.extend(self.fixed_elems(v));
                continue;
            }
            let (x, _) = self.select(sc, a)?;
            if x.st {
                return err(a.loc, "std::randomize of a string variable");
            }
            vars.push(x);
        }
        let _ = l;
        let items = match with {
            Some((_, items)) => self.cons_items(sc, items)?,
            None => vec![],
        };
        let rc = RandCall { obj: None, with_this: None, with: items, vars };
        Ok(Expr::new(EK::Randomize(Box::new(rc)), 32, true))
    }

    /// the elements of fixed-size array variable `v` (constant indices)
    fn fixed_elems(&self, v: VarId) -> Vec<Expr> {
        let var = &self.d.vars[v as usize];
        let mut idx: Vec<Vec<i64>> = vec![vec![]];
        for &(l, r) in &var.udims {
            let (lo, hi) = (l.min(r), l.max(r));
            idx = idx.into_iter().flat_map(|p| (lo..=hi).map(move |k| { let mut q = p.clone(); q.push(k); q })).collect();
        }
        let (w, s) = (var.w, var.signed);
        idx.into_iter()
            .map(|ix| {
                let ie = ix.iter().map(|k| Expr::new(EK::Const(V::from_i64(64, *k)), 64, true)).collect();
                Expr::new(EK::Elem(v, ie), w, s)
            })
            .collect()
    }

    fn cons_bool(&mut self, sc: &ScopeRef, e: &ast::Expr) -> R<Expr> {
        let x = self.expr(sc, e)?;
        if x.ct.is_some() {
            return err(e.loc, "a container used as a constraint");
        }
        Ok(if x.real { Expr::new(EK::Bin(BOp::Ne, Box::new(x), Box::new(to_real(Expr::int32(0)))), 1, false) } else { self_det(x) })
    }

    fn cons_val(&mut self, sc: &ScopeRef, e: &ast::Expr) -> R<Expr> {
        let x = self.expr(sc, e)?;
        if x.real {
            return err(e.loc, "real values in constraints are not supported");
        }
        Ok(if x.ct.is_some() { x } else { self_det(x) })
    }

    /// elaborate constraint items
    pub(super) fn cons_items(&mut self, sc: &ScopeRef, items: &[ast::Cons]) -> R<Vec<RC>> {
        let mut out = Vec::new();
        for it in items {
            out.push(match it {
                ast::Cons::Expr(e) => RC::Expr(self.cons_bool(sc, e)?, false),
                ast::Cons::Soft(e) => RC::Expr(self.cons_bool(sc, e)?, true),
                ast::Cons::Dist(e, ds) => {
                    let x = self.cons_val(sc, e)?;
                    let mut v = Vec::new();
                    for (it, w, per) in ds {
                        let (lo, hi) = match &it.k {
                            AK::Dollar => (sys(crate::rand::DIST_DEFAULT, vec![], 1, false), None),
                            AK::ValRange(a, b) => (self.cons_val(sc, a)?, Some(self.cons_val(sc, b)?)),
                            _ => (self.cons_val(sc, it)?, None),
                        };
                        let we = match w {
                            Some(w) => self.cons_val(sc, w)?,
                            None => Expr::int32(1),
                        };
                        v.push((lo, hi, we, *per));
                    }
                    RC::Dist(x, v)
                }
                ast::Cons::Impl(c, b) => RC::Impl(self.cons_bool(sc, c)?, self.cons_items(sc, b)?),
                ast::Cons::If(c, t, e) => RC::If(self.cons_bool(sc, c)?, self.cons_items(sc, t)?, self.cons_items(sc, e)?),
                ast::Cons::Foreach(arr, vars, body) => self.cons_foreach(sc, arr, vars, body)?,
                ast::Cons::Before(a, b) => {
                    let mut xa = Vec::new();
                    for x in a {
                        xa.push(self.cons_val(sc, x)?);
                    }
                    let mut xb = Vec::new();
                    for x in b {
                        xb.push(self.cons_val(sc, x)?);
                    }
                    RC::Before(xa, xb)
                }
                ast::Cons::Unique(xs) => {
                    let mut v = Vec::new();
                    for x in xs {
                        // a fixed-size array variable: its elements
                        if let Some(av) = self.whole_array(sc, x)? {
                            if self.d.vars[av as usize].ct.is_none() && self.d.vars[av as usize].kind == VKind::Logic {
                                v.extend(self.fixed_elems(av));
                                continue;
                            }
                        }
                        let e = match self.cont_arg(sc, x)? {
                            Some((e, _)) => e,
                            None => self.cons_val(sc, x)?,
                        };
                        v.push(e);
                    }
                    RC::Unique(v)
                }
            });
        }
        Ok(out)
    }

    fn cons_foreach(&mut self, sc: &ScopeRef, arr: &ast::Expr, vars: &[Option<String>], body: &[ast::Cons]) -> R<RC> {
        let l = arr.loc;
        let tmp_name = |me: &mut Self| {
            me.tmp_count += 1;
            format!("$cf{}", me.tmp_count)
        };
        if let Some((x, _)) = self.cont_arg(sc, arr)? {
            if vars.len() > 1 && vars[1..].iter().any(|v| v.is_some()) {
                // foreach (a[i, j]) over a container: nested loops, the
                // inner one over a[i]
                let first = match &vars[0] {
                    Some(n) => n.clone(),
                    None => tmp_name(self),
                };
                let sub = ast::mk(AK::Index(Box::new(arr.clone()), Box::new(ast::mk(AK::Id(first.clone()), l))), l);
                let inner = vec![ast::Cons::Foreach(sub, vars[1..].to_vec(), body.to_vec())];
                return self.cons_foreach(sc, arr, &[Some(first)], &inner);
            }
            let bsc = new_scope(Some(sc), &sc.borrow().path.clone());
            let name = vars.first().cloned().flatten().unwrap_or_else(|| tmp_name(self));
            let iv = self.cons_loop_var(&bsc, &name, l)?;
            let items = self.cons_items(&bsc, body)?;
            return Ok(RC::Foreach(x, iv, items));
        }
        // dimensions: unpacked dims of an array variable, then packed dims
        let dims: Vec<(i64, i64)> = match self.array_base(sc, arr)? {
            Some(v) => {
                let nud = self.d.vars[v as usize].udims.len();
                if self.var_ty[v as usize].cont.is_some() && vars.len() > nud && vars[nud..].iter().any(|x| x.is_some()) {
                    // a fixed-size array of containers: the inner loop
                    // variables go over the container a[i]
                    let mut outer = vars[..nud].to_vec();
                    let mut sub = arr.clone();
                    for o in outer.iter_mut() {
                        if o.is_none() {
                            *o = Some(tmp_name(self));
                        }
                        sub = ast::mk(AK::Index(Box::new(sub), Box::new(ast::mk(AK::Id(o.clone().unwrap()), l))), l);
                    }
                    let inner = vec![ast::Cons::Foreach(sub, vars[nud..].to_vec(), body.to_vec())];
                    return self.cons_foreach(sc, arr, &outer, &inner);
                }
                let mut d = self.d.vars[v as usize].udims.clone();
                d.extend(packed_dims_all(&self.var_ty[v as usize].clone()));
                d
            }
            None => {
                let (_, t) = self.select(sc, arr)?;
                packed_dims_all(&t)
            }
        };
        if dims.is_empty() {
            return err(l, "foreach over a scalar");
        }
        if vars.len() > dims.len() && vars[dims.len()..].iter().any(|v| v.is_some()) {
            return err(l, "foreach has more loop variables than dimensions");
        }
        // a loop over each dimension with a loop variable (an empty one
        // does not iterate); a single empty variable still iterates
        let bsc = new_scope(Some(sc), &sc.borrow().path.clone());
        let mut loops = Vec::new();
        for (k, v) in vars.iter().enumerate().take(dims.len()) {
            let name = match v {
                Some(n) => n.clone(),
                None if vars.len() == 1 => tmp_name(self),
                None => continue,
            };
            let iv = self.cons_loop_var(&bsc, &name, l)?;
            loops.push((iv, dims[k]));
        }
        let mut items = self.cons_items(&bsc, body)?;
        for (iv, (a, b)) in loops.into_iter().rev() {
            items = vec![RC::ForRange(iv, a, b, items)];
        }
        Ok(match items.len() {
            1 => items.pop().unwrap(),
            _ => RC::If(Expr::int32(1), items, vec![]),
        })
    }

    /// a loop variable of a foreach constraint
    fn cons_loop_var(&mut self, bsc: &ScopeRef, name: &str, l: Loc) -> R<VarId> {
        let it = Rc::new(Ty::bits(32, true, true));
        let saved = self.auto_locals.take();
        let iv = self.make_var(bsc, name, &it, vec![], false, l);
        self.auto_locals = saved;
        self.declare(bsc, name, Sym::Var(iv), l)?;
        Ok(iv)
    }

    /// constraint block `name` declared in class `owner`
    fn cons_rt(&mut self, owner: u32, name: &str, items: &Rc<Vec<ast::Cons>>) -> R<Rc<Vec<RC>>> {
        if let Some(x) = self.cons_cache.get(&(owner, name.to_string())) {
            return Ok(x.clone());
        }
        let scope = self.classes[owner as usize].scope.clone();
        let cs = new_scope(Some(&scope), &scope.borrow().path.clone());
        let tv = self.classes[owner as usize].this_var.unwrap();
        cs.borrow_mut().tbl.insert("this".into(), Sym::Var(tv));
        let saved = self.auto_locals.take();
        let r = self.cons_items(&cs, items);
        self.auto_locals = saved;
        let r = Rc::new(r?);
        self.cons_cache.insert((owner, name.to_string()), r.clone());
        Ok(r)
    }

    // ------------------------------------------------------------ finalization

    /// elaborate all classes, their virtual methods, constructors and constraints,
    /// and build the run-time class table
    pub(super) fn finalize_classes(&mut self) -> R<()> {
        loop {
            let n = self.classes.len();
            for c in 0..n as u32 {
                let loc = self.classes[c as usize].decl.as_ref().map(|d| d.loc).unwrap_or_default();
                self.class_members(c, loc)?;
                let vs = self.classes[c as usize].vslots.clone();
                for fe in vs {
                    if !fe.borrow().pure_ {
                        self.func_ir(&fe)?;
                    }
                }
                let mut ms: Vec<Rc<RefCell<FEntry>>> = ["new", "pre_randomize", "post_randomize"].iter().filter_map(|m| self.classes[c as usize].methods.get(*m).cloned()).collect();
                if self.check_all_methods {
                    // nothing instantiates the classes: check every method body
                    let mut own: Vec<(String, Rc<RefCell<FEntry>>)> = self.classes[c as usize].methods.iter().filter(|(_, f)| f.borrow().cls == Some(c) && !f.borrow().pure_).map(|(k, f)| (k.clone(), f.clone())).collect();
                    own.sort_by(|a, b| a.0.cmp(&b.0));
                    ms.extend(own.into_iter().map(|(_, f)| f));
                }
                for fe in ms {
                    self.func_ir(&fe)?;
                }
                let cons = self.classes[c as usize].cons.clone();
                for (name, items, owner) in cons {
                    self.cons_rt(owner, &name, &items)?;
                }
                // interface methods -> implementations
                if !self.classes[c as usize].is_iface && self.classes[c as usize].imap.is_empty() {
                    let mut imap = Vec::new();
                    for i in self.classes[c as usize].ifaces.clone() {
                        let ims: Vec<(String, Rc<RefCell<FEntry>>)> = self.classes[i as usize].methods.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                        for (name, ife) in ims {
                            let imp = match self.classes[c as usize].methods.get(&name).cloned() {
                                Some(m) if !m.borrow().pure_ => m,
                                _ => continue,
                            };
                            let fi = self.func_ir(&ife)?;
                            let ft = self.func_ir(&imp)?;
                            if !imap.iter().any(|(x, _)| *x == fi) {
                                imap.push((fi, ft));
                            }
                        }
                    }
                    self.classes[c as usize].imap = imap;
                }
            }
            if self.classes.len() == n {
                break;
            }
        }
        let mut out = Vec::new();
        for ce in &self.classes {
            let fields = ce
                .fields
                .iter()
                .map(|(name, t, rand)| {
                    let init = if t.cont.is_some() || t.cls.is_some() || t.two || t.kind == VKind::Str {
                        V::zero(t.w)
                    } else if t.kind == VKind::Real {
                        V::N(0f64.to_bits(), 0)
                    } else {
                        V::xall(t.w)
                    };
                    let desc = Rc::new(CTy {
                        kind: CKind::Dyn,
                        ew: t.w,
                        es: t.s,
                        ereal: t.kind == VKind::Real,
                        est: t.kind == VKind::Str,
                        einit: init.clone(),
                        econt: t.cont.as_ref().map(|c| c.ct.clone()),
                        ecls: t.cls,
                        eev: t.kind == VKind::Event && t.elem.is_none() && t.cont.is_none(),
                        ehh: t.hh(),
                        eevo: t.ev_offs(),
                        eenm: t.enm.clone(),
                        kcls: None,
                        epf: None,
                        edeep: false,
                        kdesc: None,
                        kdeep: false,
                        khh: false,
                    });
                    let elem = match (&t.elem, t.dims.as_slice()) {
                        (Some(e), [d]) if t.cont.is_none() && t.strukt.is_none() && e.w * dim_len(*d) as u32 == t.w => Some((e.w, dim_len(*d) as u32, e.s, e.enm.clone())),
                        _ => None,
                    };
                    let udim = if elem.is_some() { t.dims.first().copied() } else { None };
                    let et = t.cont.as_ref().map(|c| c.elem.clone()).or_else(|| if elem.is_some() { t.elem.clone() } else { None });
                    let (decl, edecl) = (decl_kind(t), et.as_deref().map_or(DeclKind::Other, decl_kind));
                    // the innermost elements: an array of arrays laid out
                    // without padding
                    let mut leaf = elem.clone();
                    if leaf.is_some() {
                        let mut e = t.elem.clone().unwrap();
                        let mut n = leaf.as_ref().unwrap().1;
                        while let (Some(e2), [d]) = (&e.elem, e.dims.as_slice()) {
                            if e.strukt.is_some() || e.cont.is_some() || e2.w * dim_len(*d) as u32 != e.w {
                                break;
                            }
                            n *= dim_len(*d) as u32;
                            leaf = Some((e2.w, n, e2.s, e2.enm.clone()));
                            e = e2.clone();
                        }
                    }
                    FieldRt { name: name.clone(), w: t.w, s: t.s, kind: t.kind, ct: t.cont.as_ref().map(|c| c.ct.clone()), cls: t.cls, enm: t.enm.clone(), init, rand: *rand, elem, leaf, desc, decl, edecl, udim }
                })
                .collect();
            let vtable = ce.vslots.iter().map(|fe| if fe.borrow().pure_ { u32::MAX } else { fe.borrow().id.unwrap_or(u32::MAX) }).collect();
            let cons = ce
                .cons
                .iter()
                .map(|(name, _, owner)| ConsRt { name: name.clone(), items: (*self.cons_cache[&(*owner, name.clone())]).clone(), owner: *owner })
                .collect();
            let fid = |m: &str| ce.methods.get(m).and_then(|fe| fe.borrow().id);
            out.push(ClassRt {
                name: ce.name.clone(),
                parent: ce.parent,
                fields,
                vtable,
                cons,
                this_var: ce.this_var.unwrap_or(0),
                static_rand: ce.static_rand.clone(),
                static_cons: ce.static_cons.clone(),
                ifaces: ce.ifaces.clone(),
                imap: ce.imap.clone(),
                pre_rand: fid("pre_randomize"),
                post_rand: fid("post_randomize"),
                builtin: ce.builtin,
                bbase: ce.bbase.map(|b| b.1),
            });
        }
        self.d.classes = out;
        Ok(())
    }
}

// ------------------------------------------------------------ declaration checks of randomization

use std::collections::HashSet;

/// whether expression `e` refers to one of `names` (as a plain identifier)
fn mentions(e: &ast::Expr, names: &HashSet<String>) -> bool {
    let m = |x: &ast::Expr| mentions(x, names);
    match &e.k {
        AK::Id(n) => names.contains(n),
        AK::Index(a, b) | AK::Binop(_, a, b) | AK::ValRange(a, b) => m(a) || m(b),
        AK::Range(a, b, c) | AK::IdxRange(a, b, c, _) | AK::Cond(a, b, c) => m(a) || m(b) || m(c),
        AK::Member(a, _) | AK::Unop(_, a) | AK::Cast(_, a) => m(a),
        AK::Concat(v) => v.iter().any(m),
        AK::Inside(a, v) => m(a) || v.iter().any(m),
        _ => false,
    }
}

fn cons_check(items: &[ast::Cons], randc: &HashSet<String>, cls: &str) -> R<()> {
    for c in items {
        match c {
            ast::Cons::Soft(e) if mentions(e, randc) => {
                return err(e.loc, format!("class {}: soft constraints may not be specified on randc variables", cls));
            }
            ast::Cons::Dist(e, _) if mentions(e, randc) => {
                return err(e.loc, format!("class {}: a distribution may not be applied to a randc variable", cls));
            }
            ast::Cons::Before(a, b) => {
                if let Some(e) = a.iter().chain(b.iter()).find(|e| mentions(e, randc)) {
                    return err(e.loc, format!("class {}: randc variables are not allowed in solve-before constraints", cls));
                }
            }
            ast::Cons::Impl(_, v) | ast::Cons::Foreach(_, _, v) => cons_check(v, randc, cls)?,
            ast::Cons::If(_, a, b) => {
                cons_check(a, randc, cls)?;
                cons_check(b, randc, cls)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// checks of the class declarations of a scope that need no elaboration
/// (done for every class, used or not): constraint prototypes and their
/// out-of-class definitions (18.5.1), pure constraints (18.5.2), built-in
/// methods that cannot be overridden (18.6.1, 18.8, 18.9) and constraints
/// not allowed on randc variables (18.5.4, 18.5.10, 18.5.14)
pub(super) fn check_rand_decls(items: &[Item]) -> R<()> {
    // classes of the scope, nested ones by their qualified name
    fn collect<'a>(prefix: &str, cd: &'a ast::ClassDecl, out: &mut Vec<(String, &'a ast::ClassDecl)>) {
        let q = if prefix.is_empty() { cd.name.clone() } else { format!("{}::{}", prefix, cd.name) };
        for it in &cd.items {
            if let ast::ClassItem::Class(n) = it {
                collect(&q, n, out);
            }
        }
        out.push((q, cd));
    }
    let mut classes = Vec::new();
    for it in items {
        if let Item::Class(cd) = it {
            collect("", cd, &mut classes);
        }
    }
    let externs: Vec<(&String, &String, &Vec<ast::Cons>, Loc)> = items
        .iter()
        .filter_map(|it| match it {
            Item::ExternCons(c, n, v, _, l) => Some((c, n, v, *l)),
            _ => None,
        })
        .collect();
    let find = |n: &str| classes.iter().find(|(q, _)| q == n).map(|x| x.1);
    let base_name = |cd: &ast::ClassDecl| match cd.extends.as_ref().map(|t| &t.kind) {
        Some(TypeKind::Named(None, b)) => Some(b.clone()),
        _ => None,
    };
    for (c, n, _, l) in &externs {
        if let Some(cd) = find(c) {
            if !cd.items.iter().any(|it| matches!(it, ast::ClassItem::ConsProto(p, _, k, _, _) if p == *n && *k != ast::CONS_PURE)) {
                return err(*l, format!("constraint {}::{} has no prototype in class {}", c, n, c));
            }
        }
    }
    for (q, cd) in &classes {
        let mut randc = HashSet::new();
        // randc properties of the class and of the base classes declared here
        let mut k = Some(*cd);
        let mut depth = 0;
        while let Some(d) = k {
            for it in &d.items {
                if let ast::ClassItem::Prop(p, _, 2, _) = it {
                    randc.insert(p.name.clone());
                }
            }
            k = base_name(d).and_then(|b| find(&b));
            depth += 1;
            if depth > 64 {
                break;
            }
        }
        for it in &cd.items {
            match it {
                ast::ClassItem::Method(f, ..) if matches!(f.name.as_str(), "randomize" | "rand_mode" | "constraint_mode") => {
                    return err(f.loc, format!("class {}: the built-in method {}() cannot be overridden", q, f.name));
                }
                ast::ClassItem::ConsProto(n, _, ast::CONS_EXTERN, _, l) if !externs.iter().any(|(c, x, _, _)| *c == q && *x == n) => {
                    return err(*l, format!("extern constraint {}::{} has no definition", q, n));
                }
                ast::ClassItem::ConsProto(n, _, ast::CONS_PURE, _, l) if !cd.is_virtual => {
                    return err(*l, format!("pure constraint {} in class {}, which is not virtual", n, q));
                }
                ast::ClassItem::Constraint(_, v, _, _) => cons_check(v, &randc, q)?,
                _ => {}
            }
        }
        for (c, _, v, _) in &externs {
            if *c == q {
                cons_check(v, &randc, q)?;
            }
        }
        // a non-virtual class overrides every pure constraint it inherits
        if !cd.is_virtual && !cd.is_iface {
            let mut defined: HashSet<&str> = HashSet::new();
            let mut k = Some(*cd);
            let mut depth = 0;
            while let Some(d) = k {
                for it in &d.items {
                    match it {
                        ast::ClassItem::Constraint(n, ..) => {
                            defined.insert(n);
                        }
                        ast::ClassItem::ConsProto(n, _, kind, _, l) => {
                            if *kind != ast::CONS_PURE {
                                defined.insert(n);
                            } else if !defined.contains(n.as_str()) {
                                return err(*l, format!("class {} does not override the pure constraint {} of class {}", q, n, d.name));
                            }
                        }
                        _ => {}
                    }
                }
                k = base_name(d).and_then(|b| find(&b));
                depth += 1;
                if depth > 64 {
                    break;
                }
            }
        }
    }
    Ok(())
}

/// declared type class of a class property (or of the elements of an array
/// property) for VPI: from the type, as `record_var_decls` does for variables
fn decl_kind(t: &Ty) -> DeclKind {
    if t.cont.is_some() || t.kind == VKind::Event || t.kind == VKind::Handle {
        DeclKind::Other
    } else if t.cls.is_some() {
        DeclKind::Class
    } else if t.kind == VKind::Real {
        DeclKind::Real
    } else if t.kind == VKind::Str {
        DeclKind::Str
    } else if t.strukt.is_some() {
        DeclKind::Struct
    } else if t.enm.is_some() {
        DeclKind::Enum
    } else {
        match t.tn {
            Some("integer") => DeclKind::Integer,
            Some("time") => DeclKind::Time,
            Some("int") => DeclKind::Int,
            Some("byte") => DeclKind::Byte,
            Some("shortint") => DeclKind::ShortInt,
            Some("longint") => DeclKind::LongInt,
            Some(_) => DeclKind::Other,
            None if t.two => DeclKind::Bit,
            None => DeclKind::Logic,
        }
    }
}
