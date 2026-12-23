//! Elaboration: AST -> width-annotated IR.
//!
//! - scopes and symbol tables, packages and imports, parameters, typedefs, enums, packed structs
//! - module and interface instances are flattened; ports become continuous assignments
//! - generate for / if / case
//! - expression sizing per IEEE 1800 11.6/11.8: `expr` computes self-determined types,
//!   `fin` pushes the context width and signedness down

use crate::ast::{self, Conn, DKind, ExprKind as AK, Item, Loc, Module, PatItem, StmtKind as SK, TypeKind, UDim, UnitKind};
use crate::eval::{self, Env, Ev, Flow};
use crate::ir::*;
use crate::value::{self as val, V};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

#[path = "elab_cont.rs"]
mod elab_cont;

pub use crate::strs::STR_W;

#[path = "elab_sva.rs"]
mod elab_sva;

#[path = "elab_cover.rs"]
mod elab_cover;
#[path = "elab_specify.rs"]
mod elab_specify;
#[path = "elab_sdf.rs"]
mod elab_sdf;
#[path = "elab_switch.rs"]
mod elab_switch;
#[path = "elab_port.rs"]
mod elab_port;
#[path = "elab_order.rs"]
mod elab_order;
#[path = "elab_aparam.rs"]
mod elab_aparam;
#[path = "elab_sevtask.rs"]
mod elab_sevtask;
#[path = "elab_bind.rs"]
mod elab_bind;
#[path = "elab_checker.rs"]
mod elab_checker;
#[path = "elab_config.rs"]
mod elab_config;
#[path = "elab_class.rs"]
mod elab_class;
#[path = "elab_dpi.rs"]
mod elab_dpi;
#[path = "elab_tagged.rs"]
mod elab_tagged;
#[path = "elab_clocking.rs"]
mod elab_clocking;
#[path = "elab_let.rs"]
mod elab_let;
#[path = "elab_typeop.rs"]
mod elab_typeop;
#[path = "elab_unique.rs"]
mod elab_unique;
#[path = "elab_str.rs"]
pub(crate) mod elab_str;
use elab_str::{is_str, to_string};
#[path = "elab_sdyn.rs"]
mod elab_sdyn;
#[path = "elab_recover.rs"]
mod elab_recover;
#[path = "elab_lint.rs"]
mod elab_lint;
#[path = "elab_ref.rs"]
mod elab_ref;
use elab_class::prop_expr;

#[derive(Debug)]
pub struct ElabError {
    pub loc: Loc,
    pub msg: String,
}
type R<T> = Result<T, ElabError>;

fn err<T>(loc: Loc, msg: impl Into<String>) -> R<T> {
    Err(ElabError { loc, msg: msg.into() })
}

// ------------------------------------------------------------------ types

#[derive(Debug, Clone)]
pub struct StructInfo {
    /// the typedef name (scope-qualified) for `$typename`; empty if anonymous
    pub name: String,
    /// name, lsb offset, type
    pub fields: Vec<(String, i64, Rc<Ty>)>,
    pub union: bool,
    pub packed: bool,
    /// a tagged union: the number of tag bits (IEEE 1800-2017 7.3.2). The
    /// tag (the member's index in declaration order) is in the most
    /// significant bits, the member's value right-justified below it; a
    /// void member has a 0-bit type
    pub tag: Option<u32>,
    /// the initial value of an unpacked struct with default member values
    /// (7.2.2), None without defaults
    pub defaults: Option<V>,
}

impl Ty {
    /// a value of this type holds handles (events, class handles, strings) inside its
    /// bits at arbitrary offsets: a struct with such members, or an array
    /// of them (plain events and class handles are not meant: their
    /// variables are scanned by kind)
    pub fn hh(&self) -> bool {
        self.kind == VKind::Logic && self.cont.is_none() && self.cls.is_none() && self.has_handles()
    }
    /// bit offsets (lsb) of the event handles inside a value of this type
    /// that is a struct or a fixed-size array holding events (each a new
    /// event object when a variable, element or property is created); empty
    /// for other types (plain events are handled by kind)
    pub fn ev_offs(&self) -> Vec<u32> {
        let mut out = Vec::new();
        // (a fixed-size array of events: the element of a container)
        if self.hh() || (self.kind == VKind::Event && self.elem.is_some()) {
            self.ev_offs_at(0, &mut out);
        }
        out
    }
    fn ev_offs_at(&self, base: u32, out: &mut Vec<u32>) {
        if self.cont.is_some() || self.cls.is_some() {
            return;
        }
        if let Some(si) = &self.strukt {
            // members of a union overlap: their events are not created
            let union = si.fields.len() > 1 && si.fields.iter().all(|f| f.1 == 0);
            if !union {
                for f in &si.fields {
                    f.2.ev_offs_at(base + f.1 as u32, out);
                }
            }
        } else if let Some(e) = &self.elem {
            if e.w > 0 {
                for i in 0..self.w / e.w {
                    e.ev_offs_at(base + i * e.w, out);
                }
            }
        } else if self.kind == VKind::Event {
            for i in 0..self.w / 64 {
                out.push(base + i * 64);
            }
        }
    }
    fn has_handles(&self) -> bool {
        self.kind == VKind::Event
            || self.kind == VKind::Str
            || self.cls.is_some()
            || self.cont.is_some()
            || self.strukt.as_ref().is_some_and(|s| s.fields.iter().any(|f| f.2.has_handles()))
            || self.elem.as_ref().is_some_and(|e| e.has_handles())
    }
}

impl Ty {
    /// a struct (or an array of structs) with members that are dynamic
    /// arrays, queues or associative arrays (held as handles, see sdyn.rs)
    pub fn has_conts(&self) -> bool {
        self.cont.is_none() && self.cls.is_none() && self.in_conts()
    }
    fn in_conts(&self) -> bool {
        self.cont.is_some() || self.strukt.as_ref().is_some_and(|s| s.fields.iter().any(|f| f.2.in_conts())) || self.elem.as_ref().is_some_and(|e| e.in_conts())
    }
}

#[derive(Debug, Clone)]
pub struct Ty {
    pub w: u32,
    pub s: bool,
    pub two: bool,
    pub kind: VKind,
    /// packed dimensions, outermost first (not including the element's own)
    pub dims: Vec<(i64, i64)>,
    /// element type below `dims` (struct / enum / named vector); None = single bits
    pub elem: Option<Rc<Ty>>,
    pub strukt: Option<Rc<StructInfo>>,
    pub enm: Option<Rc<EnumInfo>>,
    /// container type (dynamic array, queue, associative array)
    pub cont: Option<Rc<CInfo>>,
    /// unpacked dimensions of a typedef (applied to variables declared with it)
    pub un: Vec<UD>,
    /// class handle type: the class id
    pub cls: Option<u32>,
    /// virtual interface type: the interface name (the value is the 1-based
    /// index of an instance of that interface, 0 = null)
    pub vif: Option<Rc<str>>,
    /// the declared keyword of a built-in scalar type whose `$typename` is not
    /// recoverable from its width and signedness (byte, int, shortreal, ...)
    pub tn: Option<&'static str>,
}

/// a container type at elaboration: runtime type, element type and key type
#[derive(Debug)]
pub struct CInfo {
    pub ct: Rc<CTy>,
    pub elem: Rc<Ty>,
    /// key type of an associative array (None for `[*]`)
    pub key: Option<Rc<Ty>>,
}

/// an unpacked dimension
#[derive(Debug, Clone)]
pub enum UD {
    Fixed(i64, i64),
    Dyn,
    Queue(Option<u32>),
    /// associative array with a key type (None = `[*]`)
    Assoc(Option<Rc<Ty>>),
}

impl Ty {
    fn bits(w: u32, s: bool, two: bool) -> Ty {
        Ty { w, s, two, kind: VKind::Logic, dims: if w > 1 { vec![((w - 1) as i64, 0)] } else { vec![] }, elem: None, strukt: None, enm: None, cont: None, un: vec![], cls: None, vif: None, tn: None }
    }
    fn plain(&self) -> bool {
        self.strukt.is_none() && self.enm.is_none()
    }
}

/// `t` is one folded array dimension over an element type
pub(crate) fn is_arr(t: &Ty) -> bool {
    match (&t.elem, t.dims.as_slice()) {
        (Some(e), [d]) => t.cont.is_none() && t.strukt.is_none() && e.w * dim_len(*d) as u32 == t.w,
        _ => false,
    }
}

/// the `%p` layout string of `t` and whether it is structured (a struct, or an
/// array of structs / arrays) rather than one plain value
pub fn pfmt_str(t: &Ty) -> (String, bool) {
    fn go(t: &Ty, out: &mut String) -> bool {
        if let Some(c) = &t.cont {
            // a container member of a struct (see sdyn.rs)
            out.push_str(&format!("C{}", crate::sdyn::reg(&c.ct)));
            return true;
        }
        if let Some(si) = t.strukt.as_ref().filter(|s| s.tag.is_some()) {
            // a tagged union: the current member (void ones are `V`)
            out.push_str(&format!("T{},{}(", t.w, si.tag.unwrap_or(0)));
            for (k, (n, _, ft)) in si.fields.iter().enumerate() {
                if k > 0 {
                    out.push(';');
                }
                out.push_str(&format!("{}:", n));
                if ft.w == 0 {
                    out.push('V');
                } else {
                    go(ft, out);
                }
            }
            out.push(')');
            return true;
        }
        if let Some(si) = &t.strukt {
            out.push_str(&format!("S{}(", t.w));
            for (k, (n, off, ft)) in si.fields.iter().enumerate() {
                if k > 0 {
                    out.push(';');
                }
                out.push_str(&format!("{}:{}:", n, off));
                go(ft, out);
            }
            out.push(')');
            return true;
        }
        if let (Some(e), [d]) = (&t.elem, t.dims.as_slice()) {
            let n = dim_len(*d) as u32;
            if e.w * n == t.w {
                out.push_str(&format!("A{},{}(", n, e.w));
                let r = go(e, out);
                out.push(')');
                return r || is_arr(e);
            }
        }
        let mut f = String::new();
        if t.s {
            f.push('s');
        }
        if t.kind == VKind::Str {
            f.push('t');
        }
        if t.kind == VKind::Real {
            f.push('r');
        }
        if t.cls.is_some() {
            f.push('c');
        }
        out.push_str(&format!("L{},{}", t.w, f));
        false
    }
    let mut s = String::new();
    let r = go(t, &mut s);
    (s, r)
}

fn dim_len(d: (i64, i64)) -> i64 {
    (d.0 - d.1).abs() + 1
}

// ------------------------------------------------------------------ scopes

#[derive(Clone)]
enum Sym {
    Var(VarId),
    Const(V, Rc<Ty>),
    Func(Rc<RefCell<FEntry>>),
    Type(Rc<Ty>),
    Scope(ScopeRef),
    Block(BlockId),
    /// a class
    Class(u32),
    /// a parameterized class (specialized on use)
    ClassGen(Rc<elab_class::GenEntry>),
    /// a non-static class property: index, type
    Prop(u32, Rc<Ty>),
    /// a constraint block of a class
    Cons(String),
    /// a `let` declaration and the scope it is declared in
    Let(Rc<ast::LetDecl>, std::rc::Weak<RefCell<Scope>>),
    /// a checker and the scope it is declared in
    Checker(Rc<ast::CheckerDecl>, std::rc::Weak<RefCell<Scope>>),
    /// an event argument of a checker and the scope of its names
    Event(Rc<ast::EventSpec>, ScopeRef),
}

struct FEntry {
    def: Rc<ast::Func>,
    scope: ScopeRef,
    id: Option<FuncId>,
    /// a method of this class
    cls: Option<u32>,
    is_static: bool,
    /// vtable slot of a virtual method
    slot: Option<u32>,
    /// pure virtual (no body)
    pure_: bool,
    /// the scope of its arguments and variables, once elaborated
    body: Option<ScopeRef>,
}

type ScopeRef = Rc<RefCell<Scope>>;

pub(crate) struct Scope {
    tbl: HashMap<String, Sym>,
    parent: Option<ScopeRef>,
    path: String,
    gen_count: u32,
    imports: Vec<ScopeRef>,
    /// position (item index) of the import that made each package import /
    /// explicitly imported name visible: references in items before it do
    /// not see it (IEEE 1800 26.3)
    wild_pos: HashMap<usize, usize>,
    exp_pos: HashMap<String, usize>,
    /// item index of the declaration of each variable or net of a module or
    /// generate scope: a reference in an earlier item binds a declaration
    /// of that name in an enclosing scope, if there is one (IEEE 1800-2017
    /// 23.9: names are declared before use)
    decl_pos: HashMap<String, usize>,
    vars: Vec<VarId>,
    /// time unit and precision (powers of ten of a second)
    ts: (i32, i32),
    /// names of compilation-unit data objects declared after this module
    /// in the source: not visible through its `$unit` import (see elab_order)
    unit_hide: Option<Rc<std::collections::HashSet<String>>>,
}

thread_local! {
    /// scopes whose items are being elaborated: (scope, index of the current
    /// item); imports at or after that index are not yet visible there
    static IMPORT_CUT: RefCell<HashMap<usize, usize>> = RefCell::new(HashMap::new());
}

fn import_cut(sc: &Scope) -> Option<usize> {
    if sc.wild_pos.is_empty() && sc.exp_pos.is_empty() && sc.decl_pos.is_empty() {
        return None;
    }
    IMPORT_CUT.with(|c| c.borrow().get(&(sc as *const Scope as usize)).copied())
}

/// the visible symbol `name` of scope `s` itself (its table and its imports)
fn lookup_here(s: &Scope, name: &str, want: &dyn Fn(&Sym) -> bool) -> Option<Sym> {
    lookup_here_ord(s, name, want, true)
}

/// `ordered`: a variable declared in a later item than the one being
/// elaborated is not visible yet
fn lookup_here_ord(s: &Scope, name: &str, want: &dyn Fn(&Sym) -> bool, ordered: bool) -> Option<Sym> {
    let cut = import_cut(s);
    if let Some(x) = s.tbl.get(name) {
        let hidden = match (cut, s.exp_pos.get(name)) {
            (Some(c), Some(p)) => *p >= c,
            _ => false,
        } || ordered
            && match (cut, s.decl_pos.get(name)) {
                (Some(c), Some(p)) => *p > c,
                _ => false,
            };
        if !hidden && want(x) {
            return Some(x.clone());
        }
    }
    for imp in &s.imports {
        if let (Some(c), Some(p)) = (cut, s.wild_pos.get(&(Rc::as_ptr(imp) as usize))) {
            if *p >= c {
                continue;
            }
        }
        let ib = imp.borrow();
        if let Some(x) = ib.tbl.get(name) {
            if want(x) && !s.unit_hide.as_ref().is_some_and(|h| ib.path.is_empty() && h.contains(name)) {
                return Some(x.clone());
            }
        }
    }
    None
}

fn new_scope(parent: Option<&ScopeRef>, path: &str) -> ScopeRef {
    Rc::new(RefCell::new(Scope {
        tbl: HashMap::new(),
        parent: parent.cloned(),
        path: path.to_string(),
        gen_count: 0,
        imports: Vec::new(),
        wild_pos: HashMap::new(),
        exp_pos: HashMap::new(),
        decl_pos: HashMap::new(),
        vars: Vec::new(),
        ts: parent.map(|p| p.borrow().ts).unwrap_or((0, 0)),
        unit_hide: None,
    }))
}

/// Like `lookup`, but skips bindings that are not functions (a function's
/// own name is bound to its return variable inside its body).
fn lookup_func(sc: &ScopeRef, name: &str) -> Option<Sym> {
    let s = sc.borrow();
    if let Some(x) = lookup_here(&s, name, &|x| matches!(x, Sym::Func(_))) {
        return Some(x);
    }
    match &s.parent {
        Some(p) => lookup_func(p, name),
        None => None,
    }
}

fn lookup_by(sc: &ScopeRef, name: &str, want: &dyn Fn(&Sym) -> bool) -> Option<Sym> {
    lookup_by_ord(sc, name, want, true).or_else(|| lookup_by_ord(sc, name, want, false))
}

fn lookup_by_ord(sc: &ScopeRef, name: &str, want: &dyn Fn(&Sym) -> bool, ordered: bool) -> Option<Sym> {
    let s = sc.borrow();
    if let Some(x) = lookup_here_ord(&s, name, want, ordered) {
        return Some(x);
    }
    match &s.parent {
        Some(p) => lookup_by_ord(p, name, want, ordered),
        None => None,
    }
}

/// the symbol `name` used in an expression. The parser decides between a
/// type and a value by the declarations made before the reference (a
/// typedef declared later in an inner scope does not hide an outer value,
/// IEEE 1800-2017 6.18, 23.9), so an identifier parsed as a value binds the
/// nearest value of that name; a type only if there is none.
fn lookup(sc: &ScopeRef, name: &str) -> Option<Sym> {
    // a type declared before the reference in a nearer scope hides an
    // outer value (3.13): the caller reports a type used as a value
    if let Some(t @ Sym::Type(_)) = lookup_by_ord(sc, name, &|_| true, true) {
        return Some(t);
    }
    lookup_by(sc, name, &|x| !matches!(x, Sym::Type(_))).or_else(|| lookup_by(sc, name, &|_| true))
}

/// the symbol `name` used as a data type: the nearest type of that name (a
/// value declared later in an inner scope does not hide it), else any
fn lookup_type(sc: &ScopeRef, name: &str) -> Option<Sym> {
    lookup_by(sc, name, &|x| matches!(x, Sym::Type(_) | Sym::Class(_) | Sym::ClassGen(_))).or_else(|| lookup_by(sc, name, &|_| true))
}

/// a typed assignment pattern `T'{...}` assigned to an unpacked array or a
/// container: the pattern itself (the target's type is assignment
/// compatible with T)
fn untyped_pattern(e: &ast::Expr) -> &ast::Expr {
    match &e.k {
        AK::Cast(c, a) if matches!((&**c, &a.k), (ast::Cast::Type(_), AK::Pattern(_))) => a,
        _ => e,
    }
}

fn hname(sc: &ScopeRef, n: &str) -> String {
    let p = &sc.borrow().path;
    if p.is_empty() {
        n.to_string()
    } else {
        format!("{}.{}", p, n)
    }
}

// ------------------------------------------------------------------ constant evaluation env

struct ConstEnv<'a> {
    vars: &'a [Var],
    funcs: &'a [Func],
    mem: HashMap<(VarId, usize), V>,
    depth: u32,
    heap: crate::heap::Heap,
}

impl<'a> Env for ConstEnv<'a> {
    fn var(&self, v: VarId) -> &Var {
        &self.vars[v as usize]
    }
    fn func(&self, f: FuncId) -> &Func {
        &self.funcs[f as usize]
    }
    fn get(&mut self, v: VarId, off: usize) -> V {
        match self.mem.get(&(v, off)) {
            Some(x) => x.clone(),
            None => {
                let var = &self.vars[v as usize];
                if let Some(ai) = &var.arr_init {
                    if let Some(x) = ai.get(off) {
                        return x.clone();
                    }
                }
                var.init.clone()
            }
        }
    }
    fn put(&mut self, v: VarId, off: usize, x: V) {
        // a two-state variable keeps no x/z bits
        let x = if self.vars[v as usize].two_state && x.has_xz() { x.two_state() } else { x };
        self.mem.insert((v, off), x);
    }
    fn call_depth(&mut self) -> &mut u32 {
        &mut self.depth
    }
    fn heap(&mut self) -> &mut crate::heap::Heap {
        &mut self.heap
    }
    fn sysfunc(&mut self, name: &str, args: &[Expr], w: u32) -> Result<V, String> {
        match name.strip_prefix("$__str_") {
            Some(m) => eval::Ev::new(self).string_method(m, args, w),
            None => Err(format!("unsupported system function {}", name)),
        }
    }
    fn systask(&mut self, name: &str, _args: &[SysArg], _scope: &str, _loc: Loc) -> Result<Flow, String> {
        match name {
            "$display" | "$write" | "$info" | "$warning" => Ok(Flow::Normal),
            _ => Err(format!("{} in a constant function", name)),
        }
    }
}

// ------------------------------------------------------------------ the elaborator

pub struct Elab {
    pub d: Design,
    /// parameters whose value is `$` (unbounded): "scope path.name"
    unbounded: std::collections::HashSet<String>,
    /// variables declared with a built-in integer type (integer, int, ...), for VPI
    base_types: HashMap<VarId, &'static str>,
    /// declarations of the typedefs (by the type they name; the Rc keeps the
    /// address unique), for the DPI mapping by declared base type
    /// anonymous enum / struct / union counters per scope path, and whether
    /// a typedef is being resolved (its type gets the typedef name instead)
    anon_ty: HashMap<String, u32>,
    in_typedef: bool,
    pub(super) typedef_decls: HashMap<*const Ty, (Rc<Ty>, ast::DataType, ScopeRef)>,
    /// parameter overrides from the command line (-P NAME=VALUE, -P top.NAME=VALUE)
    pub cli_params: Vec<(String, String)>,
    modules: HashMap<String, Rc<Module>>,
    /// instances of each interface, in elaboration order: a virtual
    /// interface value k > 0 names instance k - 1
    vif_insts: HashMap<String, Vec<ScopeRef>>,
    /// inside a statement on a virtual interface member (vif_dispatch):
    /// its writes may never reach a given instance, so they are not
    /// procedural drivers for the check of mixed assignments
    in_vif_dispatch: u32,
    /// inside a procedural branch a constant condition never takes
    dead_code: u32,
    /// interface instance path -> (interface, 1-based index)
    vif_of_path: HashMap<String, (Rc<str>, u32)>,
    /// instance arrays and interface port arrays (by hierarchical name):
    /// their indices, left to right
    inst_arr: HashMap<String, Vec<i64>>,
    /// module instance scopes and procedural named block scopes by
    /// hierarchical name (for upward subroutine lookup and hierarchical
    /// references into named blocks)
    path_scopes: HashMap<String, ScopeRef>,
    /// module (definition) name of each instance path, recorded when its
    /// elaboration starts (upward references by module name, 23.8)
    inst_defs: HashMap<String, String>,
    /// SDF annotation support (elab_sdf.rs)
    sdf: elab_sdf::SdfElab,
    /// modules, programs and interfaces declared inside another module:
    /// their instances see the names of the instantiating scope
    nested_units: std::collections::HashSet<String>,
    /// variables declared `automatic` in a block of a static procedure
    block_autos: std::collections::HashSet<VarId>,
    /// elaborating the branches of a fork (of the current procedure or
    /// subroutine): the blocks there can run in several threads at once
    in_fork: u32,
    /// libraries and configurations
    pub libs: elab_config::Libs,
    chk: elab_checker::Checkers,
    /// formals passed by `ref` (true: `ref static`), and the ones of the
    /// subroutine being elaborated that a fork-join_any / join_none may not use
    ref_formals: HashMap<VarId, bool>,
    fork_refs: Vec<VarId>,
    /// number of instances of an interface when a virtual interface access
    /// to it was first elaborated
    vif_used: HashMap<String, (usize, Loc)>,
    packages: HashMap<String, ScopeRef>,
    /// nesting depth of let expansions (a let used in its own body)
    let_depth: u32,
    unit: Option<ScopeRef>,
    tops: HashMap<String, ScopeRef>,
    var_ty: Vec<Rc<Ty>>,
    nblocks: u32,
    /// the named block that is the body of a task (see func_ir_inner)
    task_block: HashMap<FuncId, BlockId>,
    /// named blocks (and task bodies) by hierarchical path
    block_paths: HashMap<String, BlockId>,
    /// `disable` of a block not known yet: placeholder id, candidate paths
    pending_disables: Vec<(BlockId, Vec<String>, Loc)>,
    tmp_count: u32,
    /// instance depth guard
    depth: u32,
    /// nesting of function bodies being elaborated (a body is elaborated
    /// when first called; guards against a parameterized class whose
    /// methods specialize it with ever-changing parameters)
    func_depth: u32,
    /// input ports of the module being elaborated that are connected to a
    /// whole variable: bound to that variable when the types match
    port_alias: HashMap<String, VarId>,
    /// hidden nets of selected bits watched by always_comb (see sens_net)
    sens_nets: HashMap<(VarId, Vec<bool>), VarId>,
    /// names of force / release targets (see declare_port)
    forced_names: std::collections::HashSet<String>,
    /// the element of an instance array being elaborated: (slice, number of
    /// instances); a connection n times as wide as its port is split
    inst_split: Option<(i64, i64)>,
    /// concurrent assertion state (declarations, clocks, sampled functions)
    sva: elab_sva::SvaCtx,
    /// clocking blocks
    clk: elab_clocking::ClkCtx,
    /// user-defined nettypes (by the address of their type): resolution function
    nettypes: HashMap<usize, Option<(ScopeRef, ast::Expr)>>,
    /// nets of a user-defined nettype: its resolution function
    nettype_nets: Vec<(VarId, Option<(ScopeRef, ast::Expr)>)>,
    /// initializers of virtual interface variables, elaborated after the
    /// instances of their scope: (scope, variable, value)
    vif_inits: Vec<(ScopeRef, VarId, ast::Expr, Loc)>,
    /// covergroup types and handles
    cover: elab_cover::CoverCtx,
    /// while elaborating the body of an automatic function or task: the
    /// variables created there (block locals, loop variables, temporaries)
    auto_locals: Option<Vec<VarId>>,
    /// while elaborating the body of a static function or task: the
    /// variables declared `automatic` there
    static_autos: Option<Vec<VarId>>,
    /// container bases of the queue indices being elaborated (for `$`)
    dollar: Vec<Expr>,
    /// global time precision (power of ten of a second): one simulation tick
    prec: i32,
    /// net types other than wire (wand, tri1, supply0, trireg ...)
    net_kind: HashMap<VarId, &'static str>,
    /// drive strengths of continuous assignments (by process index)
    drive_str: HashMap<usize, (u8, u8)>,
    /// gate drivers with strength (bufif, notif, MOS switches) by process
    /// index: (switch::gate_out code, data, control, strengths)
    gate_str: HashMap<usize, (i64, Expr, Expr, i64)>,
    /// defparam overrides by hierarchical parameter name
    defparams: HashMap<String, OverrideVal>,
    used_defparams: std::collections::HashSet<String>,
    /// defparams of a scope naming one of its own parameters by a simple
    /// name, by hierarchical parameter name: their values are evaluated
    /// when the parameter is
    own_defparams: HashMap<String, ast::Expr>,
    /// nets joined by `tran` switches
    trans: Vec<(VarId, VarId)>,
    /// nets whose strength variable is written by a resolution process
    str_done: std::collections::HashSet<VarId>,
    /// source files that are libraries (-v / -y): their modules are never tops
    pub lib_files: std::collections::HashSet<usize>,
    /// a design without a top-level module is accepted (talos check of
    /// packages and classes only): the compilation unit is still elaborated
    pub allow_no_top: bool,
    /// no top-level module: elaborate the bodies of all class methods so
    /// that `talos check` reports their errors
    check_all_methods: bool,
    /// classes (index = class id)
    classes: Vec<elab_class::ClassEl>,
    /// out-of-class method bodies: (class, method) -> definition
    extern_bodies: HashMap<(String, String), Rc<ast::Func>>,
    /// out-of-class constraint blocks: (class, constraint) -> items
    extern_cons: HashMap<(String, String), Rc<Vec<ast::Cons>>>,
    /// whether an out-of-class constraint block is declared `static`
    extern_static: HashMap<(String, String), bool>,
    /// elaborated constraint blocks: (class, name)
    cons_cache: HashMap<(u32, String), Rc<Vec<RC>>>,
    /// built-in classes: (kind, element type key) -> class id
    builtins: HashMap<String, u32>,
    /// program instance being elaborated (IEEE 1800-2017 §24)
    cur_program: Option<u32>,
    /// specify blocks are elaborated (-gspecify); otherwise ignored, as in iverilog
    pub specify: bool,
    /// `--relaxed-declaration-order`: `.*` also connects names declared
    /// after the instance
    pub relaxed_order: bool,
    /// ANSI ports whose type names a later declaration of the body
    /// (declared after the body's parameters; relaxed declaration order)
    late_header_ports: Vec<ast::Port>,
    /// bind directives (23.11): instances added to every instance of a
    /// module, and to the scope of an instance path (see elab_bind)
    bind_mods: HashMap<String, Vec<Item>>,
    bind_paths: HashMap<String, Vec<Item>>,
    /// switch primitives other than plain `tran` between whole nets:
    /// kind, terminals (net, lsb, width), control
    switches: Vec<(crate::switch::SwKind, (VarId, u32), (VarId, u32), u32, Option<Expr>)>,
    /// net port connections that port coercion may turn into trans
    port_conns: Vec<elab_port::PortConn>,
    /// generic interconnect nets not yet typed by a port connection (6.6.8)
    interconnects: std::collections::HashSet<VarId>,
    /// declaration order of the compilation unit's data objects
    unit_order: elab_order::UnitOrder,
    /// DPI imports and exports being elaborated
    dpi: elab_dpi::DpiCtx,
    /// the object of the method call whose arguments are being bound
    /// (default argument expressions may use its members)
    bind_this: Option<Expr>,
    /// statements that complete the copy-out of the output arguments bound
    /// by the last `bind_args` (a character of a string as the actual)
    out_post: Vec<Stmt>,
    /// variables declared `const`: never assigned after their declaration
    const_vars: std::collections::HashSet<VarId>,
    /// the lvalue being elaborated is the target of a streaming
    /// concatenation (its items need not be integral)
    stream_lv: bool,
    /// writes of variables (and uwire nets): continuous (true) or
    /// procedural, the region written, where (IEEE 1800-2017 6.5)
    drivers: HashMap<VarId, Vec<(bool, Region, Loc)>>,
    /// a defparam that names a local parameter
    local_defparam: Option<String>,
    defparam_locs: HashMap<String, Loc>,
    /// `uwire` nets
    uwires: std::collections::HashSet<VarId>,
    /// tag checks of the tagged union members written by the statement
    /// being elaborated (see elab_tagged.rs)
    tag_writes: Vec<Expr>,
    /// conditional predicates with patterns (by flag variable): the same
    /// condition as an expression and the values of its pattern variables
    pred_pure: HashMap<VarId, (Expr, Vec<(VarId, Expr)>)>,
    /// names whose declaration failed (elab_recover.rs)
    poison: elab_recover::Poison,
}

/// the part of a variable written by an assignment: the element (None:
/// any element) and the bit range inside it (None: all bits)
#[derive(Clone, Debug)]
struct Region {
    elem: Option<Vec<i64>>,
    bits: Option<(i64, i64)>,
}

impl Region {
    fn overlaps(&self, o: &Region) -> bool {
        let e = match (&self.elem, &o.elem) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        };
        let b = match (self.bits, o.bits) {
            (Some((a0, a1)), Some((b0, b1))) => a0 <= b1 && b0 <= a1,
            _ => true,
        };
        e && b
    }
}

/// limit on `func_depth`
const FUNC_DEPTH_MAX: u32 = 256;

fn bop_of(op: &str) -> Option<BOp> {
    Some(match op {
        "+" => BOp::Add,
        "-" => BOp::Sub,
        "*" => BOp::Mul,
        "/" => BOp::Div,
        "%" => BOp::Mod,
        "**" => BOp::Pow,
        "&" => BOp::And,
        "|" => BOp::Or,
        "^" => BOp::Xor,
        "~^" | "^~" => BOp::Xnor,
        "<<" => BOp::Shl,
        ">>" => BOp::Shr,
        "<<<" => BOp::Ashl,
        ">>>" => BOp::Ashr,
        "==" => BOp::Eq,
        "!=" => BOp::Ne,
        "===" => BOp::Ceq,
        "!==" => BOp::Cne,
        "==?" => BOp::Weq,
        "!=?" => BOp::Wne,
        "<" => BOp::Lt,
        "<=" => BOp::Le,
        ">" => BOp::Gt,
        ">=" => BOp::Ge,
        "&&" => BOp::LAnd,
        "||" => BOp::LOr,
        "->" => BOp::Impl,
        "<->" => BOp::Equiv,
        _ => return None,
    })
}

fn is_ctx_bop(op: BOp) -> bool {
    matches!(op, BOp::Add | BOp::Sub | BOp::Mul | BOp::Div | BOp::Mod | BOp::And | BOp::Or | BOp::Xor | BOp::Xnor)
}

/// push the context width/sign down into an expression produced by `expr`
pub fn fin(e: Expr, w: u32, s: bool) -> Expr {
    if e.real {
        return e;
    }
    if is_str(&e) {
        // a string is not widened: in an integral context of another width
        // it is converted
        return if w == STR_W { e } else { elab_str::str_bits(e, w, s) };
    }
    match e.k {
        EK::Bin(op, a, b) if is_ctx_bop(op) => {
            let a = fin(*a, w, s);
            let b = fin(*b, w, s);
            Expr::new(EK::Bin(op, Box::new(a), Box::new(b)), w, s)
        }
        EK::Bin(op @ (BOp::Shl | BOp::Shr | BOp::Ashl | BOp::Ashr | BOp::Pow), a, b) => {
            let a = fin(*a, w, s);
            Expr::new(EK::Bin(op, Box::new(a), b), w, s)
        }
        EK::Un(op @ (UOp::Neg | UOp::Not), a) => Expr::new(EK::Un(op, Box::new(fin(*a, w, s))), w, s),
        EK::Cond(c, t, f) => {
            let t = fin(*t, w, s);
            let f = fin(*f, w, s);
            Expr::new(EK::Cond(c, Box::new(t), Box::new(f)), w, s)
        }
        EK::Sys(ref n, _) if n.starts_with("$__fill") => {
            let mut e = e;
            e.w = w;
            e.s = s;
            e
        }
        EK::Const(ref v) if e.xext && w > e.w => {
            // the leftmost x or z bit of an unsized literal fills the context
            let top = val::get_bits(v, e.w, (e.w - 1) as i64, 1);
            let mut parts = vec![(top, 1); (w - e.w) as usize];
            parts.push((v.clone(), e.w));
            Expr::konst(w, s, val::concat(&parts, w))
        }
        _ => {
            if e.w == w && e.s == s {
                e
            } else {
                let st = e.st;
                let mut x = Expr::new(EK::Ext(Box::new(e)), w, s);
                x.st = st && w % 8 == 0;
                x
            }
        }
    }
}

pub fn self_det(e: Expr) -> Expr {
    let (w, s) = (e.w, e.s);
    fin(e, w, s)
}

/// convert to a target width (assignment-like): evaluate at max width with the rhs sign, then truncate
pub fn to_width(e: Expr, w: u32) -> Expr {
    if e.real {
        return Expr::new(EK::FromReal(Box::new(e)), w, false);
    }
    if is_str(&e) && w != STR_W {
        return elab_str::str_bits(e, w, false);
    }
    let cw = w.max(e.w);
    let s = e.s;
    let e2 = fin(e, cw, s);
    if cw == w {
        e2
    } else {
        Expr::new(EK::Ext(Box::new(e2)), w, s)
    }
}

fn to_real(e: Expr) -> Expr {
    if e.real {
        return e;
    }
    let e = self_det(e);
    let mut x = Expr::new(EK::ToReal(Box::new(e)), 64, true);
    x.real = true;
    x
}

fn pure(e: &Expr) -> bool {
    match &e.k {
        EK::Sys(n, a) => n.starts_with("$__fill") || (n == "$__2state" && a.iter().all(pure)),
        EK::Call(..) | EK::Var(_) | EK::Elem(..) | EK::EnumMethod(..) => false,
        EK::CIdx(..) | EK::CSlice(..) | EK::CLit(_) | EK::CNew(..) | EK::CCall(_) | EK::AssignE(..) => false,
        EK::Prop(..) | EK::New(..) | EK::VCall(..) | EK::DynCast(..) | EK::Randomize(..) | EK::Seq(..) => false,
        EK::Const(_) => true,
        EK::Slice { base, idx, .. } => pure(base) && idx.as_ref().map(|i| pure(i)).unwrap_or(true),
        EK::Un(_, a) | EK::Ext(a) | EK::Repl(_, a) | EK::ToReal(a) | EK::FromReal(a) => pure(a),
        EK::Bin(_, a, b) => pure(a) && pure(b),
        EK::Cond(a, b, c) => pure(a) && pure(b) && pure(c),
        EK::Concat(l) => l.iter().all(pure),
        EK::Inside(a, l) => {
            pure(a)
                && l.iter().all(|i| match i {
                    InsideItem::Val(x) => pure(x),
                    InsideItem::Range(x, y) => pure(x) && pure(y),
                })
        }
    }
}

fn base_type(b: &str) -> (u32, bool, bool) {
    match b {
        "int" => (32, true, true),
        "integer" => (32, true, false),
        "byte" => (8, true, true),
        "shortint" => (16, true, true),
        "longint" => (64, true, true),
        "chandle" => (64, false, true),
        "time" => (64, false, false),
        "bit" => (1, false, true),
        _ => (1, false, false),
    }
}

impl Elab {
    pub fn new() -> Self {
        Elab {
            d: Design::default(),
            base_types: HashMap::new(),
            anon_ty: HashMap::new(),
            in_typedef: false,
            typedef_decls: HashMap::new(),
            cli_params: Vec::new(),
            modules: HashMap::new(),
            vif_insts: HashMap::new(),
            in_vif_dispatch: 0,
            dead_code: 0,
            vif_of_path: HashMap::new(),
            inst_arr: HashMap::new(),
            path_scopes: HashMap::new(),
            inst_defs: HashMap::new(),
            sdf: Default::default(),
            nested_units: Default::default(),
            block_autos: Default::default(),
            in_fork: 0,
            libs: Default::default(),
            chk: Default::default(),
            ref_formals: HashMap::new(),
            fork_refs: Vec::new(),
            relaxed_order: false,
            late_header_ports: Vec::new(),
            bind_mods: HashMap::new(),
            bind_paths: HashMap::new(),
            vif_used: HashMap::new(),
            packages: HashMap::new(),
            let_depth: 0,
            unit: None,
            tops: HashMap::new(),
            var_ty: Vec::new(),
            nblocks: 0,
            task_block: HashMap::new(),
            block_paths: HashMap::new(),
            pending_disables: Vec::new(),
            tmp_count: 0,
            unbounded: Default::default(),
            depth: 0,
            port_alias: HashMap::new(),
            forced_names: Default::default(),
            sens_nets: HashMap::new(),
            inst_split: None,
            sva: elab_sva::SvaCtx::default(),
            clk: elab_clocking::ClkCtx::default(),
            vif_inits: Vec::new(),
            nettypes: HashMap::new(),
            nettype_nets: Vec::new(),
            cover: elab_cover::CoverCtx::default(),
            auto_locals: None,
            static_autos: None,
            dollar: Vec::new(),
            prec: 0,
            net_kind: HashMap::new(),
            drive_str: HashMap::new(),
            gate_str: HashMap::new(),
            defparams: HashMap::new(),
            used_defparams: Default::default(),
            own_defparams: HashMap::new(),
            trans: Vec::new(),
            str_done: Default::default(),
            lib_files: Default::default(),
            classes: Vec::new(),
            allow_no_top: false,
            check_all_methods: false,
            func_depth: 0,
            extern_bodies: HashMap::new(),
            extern_cons: HashMap::new(),
            extern_static: HashMap::new(),
            cons_cache: HashMap::new(),
            builtins: HashMap::new(),
            cur_program: None,
            specify: false,
            switches: Vec::new(),
            port_conns: Vec::new(),
            interconnects: Default::default(),
            unit_order: Default::default(),
            dpi: Default::default(),
            bind_this: None,
            out_post: Vec::new(),
            const_vars: Default::default(),
            stream_lv: false,
            tag_writes: Vec::new(),
            pred_pure: HashMap::new(),
            poison: Default::default(),
            drivers: HashMap::new(),
            local_defparam: None,
            defparam_locs: HashMap::new(),
            uwires: Default::default(),
        }
    }

    // ------------------------------------------------------------ constant evaluation

    fn eval_const(&self, e: &Expr) -> Result<V, String> {
        let mut env = ConstEnv { vars: &self.d.vars, funcs: &self.d.funcs, mem: HashMap::new(), depth: 0, heap: Default::default() };
        let mut ev = Ev::new(&mut env);
        ev.eval(e)
    }

    fn ceval(&self, e: &Expr, loc: Loc) -> R<V> {
        self.eval_const(e).map_err(|m| ElabError { loc, msg: m })
    }

    /// a bit / element index: integral (IEEE 1800-2017 7.4.6, 11.5.1)
    fn index_expr(&mut self, sc: &ScopeRef, x: &ast::Expr) -> R<Expr> {
        let e = self.expr(sc, x)?;
        if e.real {
            return err(x.loc, "a real value cannot be used as an index");
        }
        if e.st && !matches!(x.k, AK::Str(_)) {
            return err(x.loc, "a string cannot be used as an index");
        }
        let t = self_det(e);
        Ok(self.cidx(t))
    }

    /// `v` is not a constant (IEEE 1800-2017 6.20.6)
    fn check_not_const(&self, v: VarId, l: Loc) -> R<()> {
        if self.const_vars.contains(&v) {
            return err(l, format!("{} is a constant and cannot be assigned", self.d.vars[v as usize].name));
        }
        Ok(())
    }

    fn cidx(&self, e: Expr) -> Expr {
        if e.is_const() || !pure(&e) {
            return e;
        }
        match self.eval_const(&e) {
            Ok(v) => Expr::konst(e.w, e.s, v),
            Err(_) => e,
        }
    }

    /// a variable or net named in `e` (`e` is then not a constant expression)
    fn var_in(sc: &ScopeRef, e: &ast::Expr) -> Option<String> {
        let mut out = None;
        crate::check::visit_expr(e, &mut |x| {
            if let AK::Id(n) = &x.k {
                if out.is_none() && matches!(lookup(sc, n), Some(Sym::Var(_))) {
                    out = Some(n.clone());
                }
            }
        });
        out
    }

    fn const_int(&mut self, sc: &ScopeRef, e: &ast::Expr) -> R<i64> {
        let ie = self.expr(sc, e)?;
        let ie = if ie.real { to_width(ie, 64) } else { self_det(ie) };
        let ie = if ie.real { ie } else { ie };
        let v = self.ceval(&ie, e.loc)?;
        match eval::to_i64(&v, ie.w, ie.s || ie.real) {
            Some(n) => Ok(n),
            None => err(e.loc, "constant expression has x/z bits"),
        }
    }

    // ------------------------------------------------------------ variables

    /// the control bits of an immediate assertion: not part of an implicit
    /// sensitivity list (an assertion control task does not rerun the block)
    fn is_assert_ctl(&self, v: VarId) -> bool {
        self.d.vars[v as usize].name.contains(".$actl")
    }

    fn make_var(&mut self, sc: &ScopeRef, name: &str, t: &Rc<Ty>, udims: Vec<(i64, i64)>, is_net: bool, loc: Loc) -> VarId {
        let id = self.d.vars.len() as VarId;
        let init = if t.cont.is_some() {
            V::zero(64)
        } else if let Some(d) = t.strukt.as_ref().and_then(|s| s.defaults.clone()) {
            d
        } else if t.kind == VKind::Real {
            V::N(0f64.to_bits(), 0)
        } else if t.two || t.kind == VKind::Str {
            V::zero(t.w)
        } else if is_net {
            V::zall(t.w)
        } else {
            V::xall(t.w)
        };
        self.d.vars.push(Var {
            name: hname(sc, name),
            w: t.w,
            signed: t.s,
            two_state: t.two,
            kind: t.kind,
            udims,
            is_net,
            init,
            arr_init: None,
            enm: t.enm.clone(),
            loc,
            automatic: self.auto_locals.is_some(),
            fork_local: false,
            ct: t.cont.as_ref().map(|c| c.ct.clone()),
            hh: t.hh(),
            cm: t.has_conts(),
            evo: t.ev_offs(),
        });
        if let Some(l) = &mut self.auto_locals {
            l.push(id);
        }
        self.var_ty.push(t.clone());
        sc.borrow_mut().vars.push(id);
        id
    }

    fn declare(&mut self, sc: &ScopeRef, name: &str, sym: Sym, loc: Loc) -> R<()> {
        let mut s = sc.borrow_mut();
        if let Some(old) = s.tbl.get(name) {
            // allow redeclaring the same port as a variable (non-ANSI style) handled by caller
            let _ = old;
            return err(loc, format!("redeclaration of {}", name));
        }
        s.tbl.insert(name.to_string(), sym);
        Ok(())
    }

    // ------------------------------------------------------------ types

    fn resolve_type(&mut self, sc: &ScopeRef, dt: &ast::DataType) -> R<Rc<Ty>> {
        let mut dims = Vec::new();
        for (a, b) in &dt.packed {
            dims.push((self.const_int(sc, a)?, self.const_int(sc, b)?));
        }
        let dimw: i64 = dims.iter().map(|d| dim_len(*d)).product();
        let base: Rc<Ty> = match &dt.kind {
            TypeKind::Enum(ebase, members) => {
                let bt = match ebase {
                    Some(b) => self.resolve_type(sc, b)?,
                    None => Rc::new(Ty { tn: Some("int"), ..Ty::bits(32, true, true) }),
                };
                let mut next = V::zero(bt.w);
                let mut items: Vec<(String, V)> = Vec::new();
                let mut after_xz = false;
                for (n, init) in members {
                    let v = match init {
                        Some(e) => {
                            // a sized literal has the width of the base type (IEEE 1800-2017 6.19)
                            if let AK::Num(num) = &e.k {
                                if let Some(sz) = num.size {
                                    if sz != bt.w {
                                        return err(e.loc, format!("enum constant {}: the {}-bit literal does not have the {}-bit width of the base type", n, sz, bt.w));
                                    }
                                }
                            }
                            let ie = to_width(self.expr(sc, e)?, bt.w);
                            self.ceval(&ie, e.loc)?
                        }
                        None => {
                            if after_xz {
                                return err(dt.loc, format!("enum constant {} has no value and follows a constant with x or z bits", n));
                            }
                            next.clone()
                        }
                    };
                    if v.has_xz() {
                        if bt.two {
                            return err(dt.loc, format!("enum constant {} has x or z bits but the base type is 2-state", n));
                        }
                        after_xz = true;
                    } else {
                        after_xz = false;
                    }
                    if let Some((o, _)) = items.iter().find(|(_, x)| *x == v) {
                        return err(dt.loc, format!("enum constants {} and {} have the same value", o, n));
                    }
                    next = val::add(bt.w, &v, &V::from_u64(bt.w, 1));
                    items.push((n.clone(), v));
                }
                let info = Rc::new(EnumInfo { name: self.anon_name(sc, "e"), w: bt.w, items });
                let t = Rc::new(Ty { enm: Some(info.clone()), ..(*bt).clone() });
                for (n, v) in &info.items {
                    if !sc.borrow().tbl.contains_key(n) {
                        sc.borrow_mut().tbl.insert(n.clone(), Sym::Const(v.clone(), t.clone()));
                    }
                }
                t
            }
            TypeKind::Struct { packed, union, tagged, fields } => {
                if !packed {
                    // unpacked structs are laid out like packed ones (no padding semantics differ for simulation)
                }
                let mut ftys = Vec::new();
                let mut fdefs: Vec<Option<V>> = Vec::new();
                let mut any_default = false;
                for f in fields {
                    if matches!(f.dt.kind, TypeKind::Base("void")) {
                        fdefs.push(None);
                        if !f.udims.is_empty() {
                            return err(dt.loc, format!("void member {} cannot have unpacked dimensions", f.name));
                        }
                        ftys.push((f.name.clone(), Rc::new(Ty { w: 0, dims: vec![], ..Ty::bits(1, false, true) })));
                        continue;
                    }
                    let (b, tun) = self.resolve_type_un(sc, &f.dt)?;
                    let mut all = self.uds(sc, &f.udims)?;
                    all.extend(tun);
                    let ft = self.fold(b, &all, dt.loc)?;
                    if ft.cont.is_some() || ft.has_conts() {
                        // IEEE 1800-2017 7.2: unpacked structs may hold
                        // dynamic types; packed ones and unions only integral
                        // members (7.2.1, 7.3)
                        if *packed || *union {
                            return err(dt.loc, format!("member {}: a packed struct or a union cannot hold a dynamic array, queue or associative array", f.name));
                        }
                        any_default = true;
                    }
                    // a default member value (7.2.2): a constant expression,
                    // not allowed in packed structs and unions
                    let fd = match &f.init {
                        Some(e) => {
                            if *packed || *union {
                                return err(e.loc, format!("member {}: default member values are only allowed in unpacked structs", f.name));
                            }
                            let r = self.assign_rhs_ty(sc, &ft, e)?;
                            let c = self.ceval(&to_width(r, ft.w), e.loc)?;
                            any_default = true;
                            Some(c)
                        }
                        None => {
                            let nested = ft.strukt.as_ref().and_then(|s| s.defaults.clone());
                            any_default |= nested.is_some();
                            nested
                        }
                    };
                    fdefs.push(fd);
                    ftys.push((f.name.clone(), ft));
                }
                let tag = tagged.then(|| elab_tagged::tag_bits(ftys.len()));
                let total: u32 = if *union { ftys.iter().map(|f| f.1.w).max().unwrap_or(1) + tag.unwrap_or(0) } else { ftys.iter().map(|f| f.1.w).sum() };
                let total = total.max(1);
                let mut out = Vec::new();
                let mut pos = total as i64;
                for (n, t) in ftys {
                    if *union {
                        out.push((n, 0, t));
                    } else {
                        pos -= t.w as i64;
                        out.push((n, pos, t));
                    }
                }
                let two = out.iter().all(|f| f.2.two);
                // the initial value of a variable of the struct type: the
                // default member values, the other members at the default
                // initial value of their type
                let defaults = any_default.then(|| {
                    let mut v = V::zero(total);
                    for ((_, off, ft), fd) in out.iter().zip(&fdefs) {
                        let fv = match fd {
                            Some(c) => c.clone(),
                            None => elab_sdyn::init_bits(ft),
                        };
                        val::set_bits(&mut v, total, *off, ft.w, &fv);
                    }
                    v
                });
                let s = dt.signed.unwrap_or(false);
                let anon = self.anon_name(sc, if *union { "u" } else { "s" });
                Rc::new(Ty { w: total, s, two, kind: VKind::Logic, dims: vec![], elem: None, strukt: Some(Rc::new(StructInfo { name: anon, fields: out, union: *union, packed: *packed, tag, defaults })), enm: None, cont: None, un: vec![], cls: None, vif: None, tn: None })
            }
            TypeKind::ClassSpec(pkg, n, args) => self.class_spec_type(sc, pkg.as_deref(), n, args, dt.loc)?,
            TypeKind::Scoped(..) | TypeKind::Named(..) => {
                let (pkg, n, sym) = match &dt.kind {
                    TypeKind::Named(Some(p), n) => (Some(p.clone()), n, self.scoped_lookup(sc, p, n, dt.loc)?),
                    TypeKind::Named(None, n) => (None, n, lookup_type(sc, n)),
                    TypeKind::Scoped(t, n) => (Some(String::new()), n, self.tscoped_lookup(sc, t, n, dt.loc)?),
                    _ => unreachable!(),
                };
                if let Some(t) = self.class_type_of(sc, sym.as_ref(), pkg.as_deref(), n, dt.loc)? {
                    return Ok(t);
                }
                match sym {
                    // IEEE 1800-2017 7.4.1: packed dimensions apply to packed
                    // (or integral) types only
                    Some(Sym::Type(t)) if !dims.is_empty() && (!t.un.is_empty() || t.cont.is_some() || t.cls.is_some() || t.kind == VKind::Real || t.kind == VKind::Str || t.strukt.as_ref().is_some_and(|s| !s.packed)) => {
                        return err(dt.loc, format!("packed dimensions on {}, which is not a packed type", n));
                    }
                    Some(Sym::Type(t)) if !t.un.is_empty() => {
                        let un = t.un.clone();
                        let b = Rc::new(Ty { un: vec![], ..(*t).clone() });
                        self.fold(b, &un, dt.loc)?
                    }
                    Some(Sym::Type(t)) => t,
                    // built-in types parsed as names: chandle (an opaque C
                    // pointer) and shortreal (a real here, a float in DPI)
                    None if pkg.is_none() && n == "chandle" => Rc::new(Ty { tn: Some("chandle"), ..Ty::bits(64, false, true) }),
                    None if pkg.is_none() && (n == "shortreal" || n == "realtime") => {
                        let tn = if n == "shortreal" { "shortreal" } else { "realtime" };
                        Rc::new(Ty { w: 64, s: true, two: true, kind: VKind::Real, dims: vec![], elem: None, strukt: None, enm: None, cont: None, un: vec![], cls: None, vif: None, tn: Some(tn) })
                    }
                    _ => return err(dt.loc, format!("unknown type {}", n)),
                }
            }
            TypeKind::TypeOf(e) => {
                let t = self.type_of_ref(sc, e)?;
                if dims.is_empty() {
                    return Ok(t);
                }
                return err(dt.loc, "packed dimensions after a type reference are not supported");
            }
            TypeKind::VirtualIf(n) => {
                if self.ifaces_def(n).is_none() {
                    return err(dt.loc, format!("unknown interface {}", n));
                }
                Rc::new(Ty { vif: Some(Rc::from(n.as_str())), ..Ty::bits(32, false, true) })
            }
            TypeKind::String => Rc::new(Ty { w: STR_W, s: false, two: true, kind: VKind::Str, dims: vec![], elem: None, strukt: None, enm: None, cont: None, un: vec![], cls: None, vif: None, tn: None }),
            TypeKind::Real => Rc::new(Ty { w: 64, s: true, two: true, kind: VKind::Real, dims: vec![], elem: None, strukt: None, enm: None, cont: None, un: vec![], cls: None, vif: None, tn: None }),
            TypeKind::Event => Rc::new(Ty { w: 64, s: false, two: true, kind: VKind::Event, dims: vec![], elem: None, strukt: None, enm: None, cont: None, un: vec![], cls: None, vif: None, tn: None }),
            TypeKind::Base(b) => {
                let (bw, bs, two) = base_type(b);
                let s = dt.signed.unwrap_or(bs);
                if dims.is_empty() {
                    let mut t = Ty::bits(bw, s, two);
                    if let Some(k) = ["byte", "shortint", "int", "longint", "integer", "time", "chandle"].iter().find(|k| **k == *b) {
                        t.tn = Some(k);
                    }
                    return Ok(Rc::new(t));
                }
                if bw == 1 {
                    return Ok(Rc::new(Ty { w: dimw as u32, s, two, kind: VKind::Logic, dims, elem: None, strukt: None, enm: None, cont: None, un: vec![], cls: None, vif: None, tn: None }));
                }
                let et = Rc::new(Ty::bits(bw, s, two));
                return Ok(Rc::new(Ty { w: (dimw as u32) * bw, s, two, kind: VKind::Logic, dims, elem: Some(et), strukt: None, enm: None, cont: None, un: vec![], cls: None, vif: None, tn: None }));
            }
            TypeKind::Implicit => {
                let s = dt.signed.unwrap_or(false);
                if dims.is_empty() {
                    return Ok(Rc::new(Ty::bits(1, s, false)));
                }
                return Ok(Rc::new(Ty { w: dimw as u32, s, two: false, kind: VKind::Logic, dims, elem: None, strukt: None, enm: None, cont: None, un: vec![], cls: None, vif: None, tn: None }));
            }
        };
        if dims.is_empty() {
            if let Some(s) = dt.signed {
                let mut t = (*base).clone();
                t.s = s;
                return Ok(Rc::new(t));
            }
            return Ok(base);
        }
        // packed array of a named/struct/enum type
        let elem = if base.plain() && base.elem.is_none() && base.dims.len() <= 1 && base.w == 1 { None } else { Some(base.clone()) };
        let mut all = dims.clone();
        if elem.is_none() {
            // packed array of single bits
        }
        let w = (dimw as u32) * base.w;
        let s = dt.signed.unwrap_or(false);
        if elem.is_none() {
            all.truncate(dims.len());
        }
        Ok(Rc::new(Ty { w, s, two: base.two, kind: VKind::Logic, dims: all, elem, strukt: None, enm: None, cont: None, un: vec![], cls: None, vif: None, tn: None }))
    }

    /// resolve a type, keeping the unpacked dimensions of a typedef separate
    fn resolve_type_un(&mut self, sc: &ScopeRef, dt: &ast::DataType) -> R<(Rc<Ty>, Vec<UD>)> {
        if let TypeKind::Named(pkg, n) = &dt.kind {
            if dt.packed.is_empty() {
                let sym = match pkg {
                    Some(p) => self.scoped_lookup(sc, p, n, dt.loc)?,
                    None => lookup_type(sc, n),
                };
                if let Some(Sym::Type(t)) = sym {
                    if !t.un.is_empty() {
                        let un = t.un.clone();
                        return Ok((Rc::new(Ty { un: vec![], ..(*t).clone() }), un));
                    }
                    return Ok((t, vec![]));
                }
            }
        }
        Ok((self.resolve_type(sc, dt)?, vec![]))
    }

    /// evaluate unpacked dimensions
    fn uds(&mut self, sc: &ScopeRef, ud: &[UDim]) -> R<Vec<UD>> {
        let mut out = Vec::new();
        for d in ud {
            out.push(match d {
                UDim::Range(a, b) => UD::Fixed(self.const_int(sc, a)?, self.const_int(sc, b)?),
                UDim::Size(a) => UD::Fixed(0, self.const_int(sc, a)? - 1),
                UDim::Dyn => UD::Dyn,
                UDim::Queue(None) => UD::Queue(None),
                UDim::Queue(Some(e)) => {
                    let n = self.const_int(sc, e)?;
                    if n < 0 {
                        return err(e.loc, "negative queue bound");
                    }
                    UD::Queue(Some(n as u32))
                }
                UDim::Assoc(None) => UD::Assoc(None),
                UDim::Assoc(Some(kt)) => {
                    let k = self.resolve_type(sc, kt)?;
                    UD::Assoc(Some(k))
                }
            });
        }
        Ok(out)
    }

    /// the type of a container with element type `et`
    fn cont_ty(&mut self, ud: &UD, et: Rc<Ty>, loc: Loc) -> R<Rc<Ty>> {
        let (kind, key) = match ud {
            UD::Dyn => (CKind::Dyn, None),
            UD::Queue(b) => (CKind::Queue(*b), None),
            UD::Assoc(None) => (CKind::Assoc(AKey::Wild), None),
            UD::Assoc(Some(k)) => {
                let ak = if k.kind == VKind::Str {
                    AKey::Str
                } else if k.cont.is_some() || k.kind == VKind::Real || k.kind == VKind::Event {
                    return err(loc, "unsupported associative array key type");
                } else if k.w > 64 && k.s {
                    return err(loc, "signed associative array keys wider than 64 bits are not supported");
                } else {
                    AKey::Int { w: k.w, s: k.s }
                };
                (CKind::Assoc(ak), Some(k.clone()))
            }
            UD::Fixed(..) => unreachable!(),
        };
        let kcls = key.as_ref().and_then(|k| k.cls);
        // a struct or array key: its layout, for %p and for comparing keys
        // holding containers by contents (see sdyn.rs)
        let kdesc: Option<Rc<str>> = key.as_ref().and_then(|k| {
            let (d, st) = pfmt_str(k);
            (st && k.cls.is_none()).then(|| Rc::from(d))
        });
        let kdeep = key.as_ref().is_some_and(|k| k.has_conts());
        let khh = key.as_ref().is_some_and(|k| k.cls.is_none() && k.kind != VKind::Str && k.has_handles());
        let ct = match &et.cont {
            Some(c) => CTy { kind, ew: 64, es: false, ereal: false, est: false, einit: V::zero(64), econt: Some(c.ct.clone()), ecls: None, eev: false, ehh: false, eevo: vec![], eenm: None, kcls, epf: None, edeep: false, kdesc, kdeep, khh },
            None => {
                let einit = if let Some(d) = et.strukt.as_ref().and_then(|s| s.defaults.clone()) {
                    d
                } else if et.kind == VKind::Real {
                    V::N(0f64.to_bits(), 0)
                } else if et.two || et.kind == VKind::Str {
                    V::zero(et.w)
                } else {
                    V::xall(et.w)
                };
                let eev = et.kind == VKind::Event && et.elem.is_none();
                CTy { kind, ew: et.w, es: et.s, ereal: et.kind == VKind::Real, est: et.kind == VKind::Str, einit, econt: None, ecls: et.cls, eev, ehh: et.hh() || (et.kind == VKind::Event && et.elem.is_some()), eevo: et.ev_offs(), eenm: et.enm.clone(), kcls, epf: { let (d, st) = pfmt_str(&et); (st || is_arr(&et)).then(|| Rc::from(d)) }, edeep: et.has_conts(), kdesc, kdeep, khh }
            }
        };
        let info = CInfo { ct: Rc::new(ct), elem: et, key };
        Ok(Rc::new(Ty { w: 64, s: false, two: true, kind: VKind::Handle, dims: vec![], elem: None, strukt: None, enm: None, cont: Some(Rc::new(info)), un: vec![], cls: None, vif: None, tn: None }))
    }

    /// apply unpacked dimensions (outermost first) to a type: fixed dimensions
    /// are laid out like packed ones, dynamic ones make a container
    fn fold(&mut self, base: Rc<Ty>, ud: &[UD], loc: Loc) -> R<Rc<Ty>> {
        let mut t = base;
        for d in ud.iter().rev() {
            t = match d {
                UD::Fixed(a, b) => {
                    if t.cont.is_some() {
                        return err(loc, "fixed-size arrays of dynamic arrays/queues/associative arrays are only supported as variables");
                    }
                    if t.kind != VKind::Logic && t.kind != VKind::Event && t.kind != VKind::Real && t.kind != VKind::Str {
                        return err(loc, "unpacked arrays of this type are only supported as variables");
                    }
                    let n = dim_len((*a, *b)) as u32;
                    // a fixed-size array of events keeps the event kind (its
                    // words are event handles)
                    let kind = if t.kind == VKind::Event { VKind::Event } else { VKind::Logic };
                    Rc::new(Ty { w: n * t.w, s: false, two: t.two, kind, dims: vec![(*a, *b)], elem: Some(t.clone()), strukt: None, enm: None, cont: None, un: vec![], cls: None, vif: None, tn: None })
                }
                _ => self.cont_ty(d, t, loc)?,
            };
        }
        Ok(t)
    }

    /// type of a declared variable: the element type and the outer fixed
    /// unpacked dimensions (kept as a variable array)
    fn decl_type(&mut self, sc: &ScopeRef, dt: &ast::DataType, ud: &[UDim], loc: Loc) -> R<(Rc<Ty>, Vec<(i64, i64)>)> {
        let (b, tun) = self.resolve_type_un(sc, dt).map_err(|mut e| {
            if e.loc == Loc::default() {
                e.loc = loc;
            }
            e
        })?;
        let mut all = self.uds(sc, ud).map_err(|mut e| {
            e.loc = loc;
            e
        })?;
        all.extend(tun);
        // leading fixed dimensions stay variable-array dimensions; the rest is folded
        let nfix = all.iter().take_while(|d| matches!(d, UD::Fixed(..))).count();
        let outer: Vec<(i64, i64)> = all[..nfix].iter().map(|d| if let UD::Fixed(a, b) = d { (*a, *b) } else { unreachable!() }).collect();
        let t = self.fold(b, &all[nfix..], loc)?;
        Ok((t, outer))
    }

    fn pkg_lookup(&self, p: &str, n: &str, loc: Loc) -> R<Option<Sym>> {
        match self.packages.get(p) {
            Some(ps) => Ok(ps.borrow().tbl.get(n).cloned()),
            None => err(loc, format!("unknown package {}", p)),
        }
    }

    // ------------------------------------------------------------ expressions

    fn konst_num(&self, n: &ast::Num) -> Expr {
        let mut x = Expr::konst(n.width, n.signed, V::from_big(n.width, &n.a, &n.b));
        x.xext = n.size.is_none() && n.b.bit((n.width - 1) as u64);
        x
    }

    pub fn expr(&mut self, sc: &ScopeRef, e: &ast::Expr) -> R<Expr> {
        let l = e.loc;
        if let Some((x, lsc)) = self.let_expand(sc, e)? {
            return self.let_expr(&lsc, &x);
        }
        if let AK::Binop(op, a, b) = &e.k {
            if let Some(x) = self.type_compare(sc, op, a, b, l)? {
                return Ok(x);
            }
        }
        Ok(match &e.k {
            AK::Num(n) => match n.fill {
                Some(c) => Expr::new(EK::Sys(format!("$__fill{}", c), vec![]), 1, false),
                None => self.konst_num(n),
            },
            AK::Real(f) => {
                let mut x = Expr::konst(64, true, V::N(f.to_bits(), 0));
                x.real = true;
                x
            }
            AK::Time(v, exp) => {
                // a value in the time unit of the scope, rounded to its precision
                let (u, p) = sc.borrow().ts;
                let t = (v * 10f64.powi(exp - p)).round() / 10f64.powi(u - p);
                let mut x = Expr::konst(64, true, V::N(t.to_bits(), 0));
                x.real = true;
                x
            }
            AK::Str(s) => {
                let (w, v) = val::from_str(s);
                let mut x = Expr::konst(w, false, v);
                x.st = true;
                x
            }
            AK::Null => Expr::konst(32, false, V::zero(32)),
            AK::Tagged(m, _) => return err(l, format!("the type of `tagged {}` cannot be determined from its context", m)),
            AK::CondPred(_) => return err(l, "a pattern match (`matches`) or `&&&` is only allowed in the condition of an if statement or a conditional expression"),
            AK::NamedArg(n, _) => return err(l, format!("named argument .{}() not allowed here", n)),
            AK::Omitted => return err(l, "omitted argument"),
            AK::LetDef(d) => return err(l, format!("let declaration {} used as a value", d.name)),
            AK::Scoped(_, n) | AK::TScoped(_, n) if n == "new" && self.typed_new_class(sc, e)?.is_some() => {
                let c = self.typed_new_class(sc, e)?.unwrap();
                self.new_expr(sc, c, &[], l)?
            }
            AK::Id(_) | AK::Scoped(..) | AK::TScoped(..) | AK::Index(..) | AK::Range(..) | AK::IdxRange(..) | AK::Member(..) => self.select(sc, e)?.0,
            AK::Unop(op, a) => {
                if matches!(a.k, AK::Null) {
                    return err(l, format!("null cannot be an operand of the {} operator", op));
                }
                let ta = self.expr(sc, a)?;
                if ta.ct.is_some() {
                    return err(l, format!("operator {} on a dynamic array, queue or associative array", op));
                }
                if ta.real {
                    return Ok(match *op {
                        "-" => {
                            let mut x = Expr::new(EK::Un(UOp::Neg, Box::new(ta)), 64, true);
                            x.real = true;
                            x
                        }
                        "+" => ta,
                        "!" => Expr::new(EK::Un(UOp::LNot, Box::new(ta)), 1, false),
                        _ => return err(l, format!("operator {} on real", op)),
                    });
                }
                let (w, s) = (ta.w, ta.s);
                match *op {
                    "-" => Expr::new(EK::Un(UOp::Neg, Box::new(ta)), w, s),
                    "+" => ta,
                    "~" => Expr::new(EK::Un(UOp::Not, Box::new(ta)), w, s),
                    "!" => Expr::new(EK::Un(UOp::LNot, Box::new(self_det(ta))), 1, false),
                    "&" => Expr::new(EK::Un(UOp::RAnd, Box::new(self_det(ta))), 1, false),
                    "|" => Expr::new(EK::Un(UOp::ROr, Box::new(self_det(ta))), 1, false),
                    "^" => Expr::new(EK::Un(UOp::RXor, Box::new(self_det(ta))), 1, false),
                    "~&" => Expr::new(EK::Un(UOp::RNand, Box::new(self_det(ta))), 1, false),
                    "~|" => Expr::new(EK::Un(UOp::RNor, Box::new(self_det(ta))), 1, false),
                    "~^" | "^~" => Expr::new(EK::Un(UOp::RXnor, Box::new(self_det(ta))), 1, false),
                    _ => return err(l, format!("unknown unary operator {}", op)),
                }
            }
            AK::Binop(op, a, b) => {
                let bop = bop_of(op).ok_or_else(|| ElabError { loc: l, msg: format!("unknown operator {}", op) })?;
                // IEEE 1800-2017 25.9: virtual interfaces support == and !=
                // only (with another virtual interface, an interface
                // instance or null)
                if matches!(bop, BOp::Ceq | BOp::Cne) && (self.vif_value(sc, a).is_some() || self.vif_value(sc, b).is_some()) {
                    return err(l, format!("the {} operator cannot be used with a virtual interface", op));
                }
                // IEEE 1800-2017 8.4, 6.14: `null` is a class handle /
                // chandle / event / virtual interface value: it can only be
                // compared for equality with another such value
                if matches!(a.k, AK::Null) || matches!(b.k, AK::Null) {
                    let other = if matches!(a.k, AK::Null) { b } else { a };
                    let eq = matches!(bop, BOp::Eq | BOp::Ne | BOp::Ceq | BOp::Cne);
                    if !eq || matches!(other.k, AK::Num(_) | AK::Real(_) | AK::Str(_) | AK::Unop(..) | AK::Binop(..) | AK::Concat(_) | AK::Repl(..)) {
                        return err(l, format!("null cannot be an operand of the {} operator here", op));
                    }
                }
                if matches!(bop, BOp::Eq | BOp::Ne | BOp::Ceq | BOp::Cne) {
                    // `x == tagged m v`: the tagged expression has the type of x
                    if let (AK::Tagged(..), _) | (_, AK::Tagged(..)) = (&a.k, &b.k) {
                        let (ta, tb) = if let AK::Tagged(..) = &a.k {
                            let (xb, t) = self.select_or_expr(sc, b)?;
                            (self.assign_rhs_ty(sc, &t, a)?, xb)
                        } else {
                            let (xa, t) = self.select_or_expr(sc, a)?;
                            let xb = self.assign_rhs_ty(sc, &t, b)?;
                            (xa, xb)
                        };
                        let w = ta.w.max(tb.w);
                        return Ok(Expr::new(EK::Bin(bop, Box::new(to_width(ta, w)), Box::new(to_width(tb, w))), 1, false));
                    }
                    if let Some(x) = self.typed_eq(sc, bop, a, b, l)? {
                        return Ok(x);
                    }
                    if let Some(x) = self.array_eq(sc, bop, a, b, l)? {
                        return Ok(x);
                    }
                    // equality of unpacked arrays, queues, dynamic and associative arrays
                    let ca = match self.whole_array(sc, a)? {
                        Some(v) if self.d.vars[v as usize].udims.len() == 1 => Some(self.fixed_as_cont(v, l)?.0),
                        _ => self.cont_arg(sc, a)?.map(|x| x.0),
                    };
                    if let Some(ca) = ca {
                        let cb = match self.whole_array(sc, b)? {
                            Some(v) if self.d.vars[v as usize].udims.len() == 1 => self.fixed_as_cont(v, l)?.0,
                            _ => match self.cont_arg(sc, b)? {
                                Some(x) => x.0,
                                None => return err(l, format!("operator {}: a container compared with a value", op)),
                            },
                        };
                        let eq = Expr::new(EK::Sys("$__ceq".into(), vec![ca, cb]), 1, false);
                        return Ok(if matches!(bop, BOp::Ne | BOp::Cne) { Expr::new(EK::Un(UOp::LNot, Box::new(eq)), 1, false) } else { eq });
                    }
                }
                let ta = self.expr(sc, a)?;
                let tb = self.expr(sc, b)?;
                if ta.ct.is_some() || tb.ct.is_some() {
                    return err(l, format!("operator {} on a dynamic array, queue or associative array", op));
                }
                if (ta.real || tb.real) && matches!(bop, BOp::LAnd | BOp::LOr | BOp::Impl | BOp::Equiv) {
                    // each operand is tested on its own: an x in an integral
                    // operand stays unknown rather than converting to 0.0
                    let ra = if ta.real { ta } else { self_det(ta) };
                    let rb = if tb.real { tb } else { self_det(tb) };
                    return Ok(Expr::new(EK::Bin(bop, Box::new(ra), Box::new(rb)), 1, false));
                }
                if ta.real || tb.real {
                    let ra = to_real(ta);
                    let rb = to_real(tb);
                    return Ok(match bop {
                        BOp::Add | BOp::Sub | BOp::Mul | BOp::Div | BOp::Pow => {
                            let mut x = Expr::new(EK::Bin(bop, Box::new(ra), Box::new(rb)), 64, true);
                            x.real = true;
                            x
                        }
                        BOp::Eq | BOp::Ne | BOp::Lt | BOp::Le | BOp::Gt | BOp::Ge | BOp::Ceq | BOp::Cne => {
                            Expr::new(EK::Bin(bop, Box::new(ra), Box::new(rb)), 1, false)
                        }
                        BOp::LAnd | BOp::LOr => Expr::new(EK::Bin(bop, Box::new(ra), Box::new(rb)), 1, false),
                        _ => return err(l, format!("operator {} on real operands", op)),
                    });
                }
                match bop {
                    BOp::Pow | BOp::Shl | BOp::Shr | BOp::Ashl | BOp::Ashr => {
                        let (w, s) = (ta.w, ta.s);
                        Expr::new(EK::Bin(bop, Box::new(ta), Box::new(self_det(tb))), w, s)
                    }
                    BOp::Eq | BOp::Ne | BOp::Ceq | BOp::Cne | BOp::Weq | BOp::Wne | BOp::Lt | BOp::Le | BOp::Gt | BOp::Ge if is_str(&ta) || is_str(&tb) => elab_str::str_compare(bop, ta, tb),
                    BOp::Eq | BOp::Ne | BOp::Ceq | BOp::Cne | BOp::Weq | BOp::Wne | BOp::Lt | BOp::Le | BOp::Gt | BOp::Ge => {
                        let w = ta.w.max(tb.w);
                        let s = ta.s && tb.s;
                        Expr::new(EK::Bin(bop, Box::new(fin(ta, w, s)), Box::new(fin(tb, w, s))), 1, false)
                    }
                    BOp::LAnd | BOp::LOr | BOp::Impl | BOp::Equiv => {
                        Expr::new(EK::Bin(bop, Box::new(self_det(ta)), Box::new(self_det(tb))), 1, false)
                    }
                    _ => {
                        let w = ta.w.max(tb.w);
                        let s = ta.s && tb.s;
                        let st = ta.st && tb.st;
                        let mut x = Expr::new(EK::Bin(bop, Box::new(ta), Box::new(tb)), w, s);
                        x.st = st;
                        x
                    }
                }
            }
            AK::Cond(c, t, f) => {
                let mut pre = None;
                let (tt, tf, c) = if let AK::CondPred(items) = &c.k {
                    // pattern variables are visible in the first operand only (12.6.3)
                    let (st, m, bsc) = self.cond_pred(sc, items, l)?;
                    pre = Some(st);
                    (self.expr(&bsc, t)?, self.expr(sc, f)?, m)
                } else {
                    let tt = self.expr(sc, t)?;
                    let tf = self.expr(sc, f)?;
                    (tt, tf, self.expr(sc, c)?)
                };
                let c = if c.real { c } else { self_det(c) };
                let x = 'cx: {
                    if tt.ct.is_some() || tf.ct.is_some() {
                        if tt.ct.is_none() || tf.ct.is_none() {
                            return err(l, "?: mixes a container and a value");
                        }
                        let ct = tt.ct.clone();
                        let mut x = Expr::new(EK::Cond(Box::new(c), Box::new(tt), Box::new(tf)), 64, false);
                        x.ct = ct;
                        break 'cx x;
                    }
                    if tt.real || tf.real {
                        let mut x = Expr::new(EK::Cond(Box::new(c), Box::new(to_real(tt)), Box::new(to_real(tf))), 64, true);
                        x.real = true;
                        break 'cx x;
                    }
                    if is_str(&tt) || is_str(&tf) {
                        // a string operand: the other one is converted to a string
                        break 'cx elab_str::str_cond(c, to_string(tt), to_string(tf));
                    }
                    let w = tt.w.max(tf.w);
                    let s = tt.s && tf.s;
                    let st = tt.st || tf.st;
                    let cls = tt.cls.or(tf.cls);
                    let mut x = Expr::new(EK::Cond(Box::new(c), Box::new(tt), Box::new(tf)), w, s);
                    x.st = st;
                    x.cls = cls;
                    x
                };
                match pre {
                    Some(st) => self.matches_cond(st, x),
                    None => x,
                }
            }
            AK::Concat(parts) => {
                let mut ps = Vec::new();
                let mut st = true;
                let mut zero_rep = false;
                for p in parts {
                    // a zero replication is ignored inside a concatenation
                    // (IEEE 1800-2017 11.4.12.1); its operands are still checked
                    if let AK::Repl(n, inner) = &p.k {
                        if matches!(self.const_int(sc, n), Ok(0)) {
                            self.expr(sc, &ast::mk(AK::Concat(inner.clone()), p.loc))?;
                            zero_rep = true;
                            continue;
                        }
                    }
                    let x = self.expr(sc, p)?;
                    if x.ct.is_some() {
                        return err(p.loc, "a queue/dynamic array in a concatenation is only supported when assigned to a queue/dynamic array");
                    }
                    st &= x.st;
                    ps.push(self_det(x));
                }
                let w: u32 = ps.iter().map(|p| p.w).sum();
                if w == 0 {
                    if zero_rep {
                        return err(l, "a zero replication needs another operand of positive size in its concatenation");
                    }
                    return err(l, "empty concatenation");
                }
                if ps.iter().any(is_str) {
                    // concatenation involving strings: byte-wise, a string
                    // (IEEE 1800-2017 11.4.12.2); the other operands give their
                    // bytes without NULs
                    let mut x = Expr::new(EK::Sys("$__strcat".into(), ps), STR_W, false);
                    x.st = true;
                    return Ok(x);
                }
                let mut x = Expr::new(EK::Concat(ps), w, false);
                if st {
                    // string literals only: an integral value
                    x.st = true;
                }
                x
            }
            AK::Repl(n, parts) => {
                let inner = self.expr(sc, &ast::mk(AK::Concat(parts.clone()), l))?;
                // a replication of string literals only is a vector, not a string
                let lit_only = inner.st && !is_str(&inner) && matches!(self.const_int(sc, n), Ok(k) if k >= 1);
                if inner.st && !lit_only {
                    // string replication: the count need not be constant
                    let cnt = self_det(self.expr(sc, n)?);
                    let mut x = Expr::new(EK::Sys("$__strrepl".into(), vec![cnt, inner]), STR_W, false);
                    x.st = true;
                    return Ok(x);
                }
                let k = self.const_int(sc, n)?;
                if k < 0 {
                    return err(l, "replication count must be non-negative");
                }
                if k == 0 {
                    return err(l, "a zero replication is only allowed inside a concatenation with another operand of positive size");
                }
                let w = inner.w;
                let st = inner.st;
                let mut x = Expr::new(EK::Repl(k as u32, Box::new(inner)), (k as u32) * w, false);
                x.st = st;
                x
            }
            AK::Call(f, args) => match self.cover_static_call(sc, f, l)? {
                Some(e) => e,
                None => match self.typed_new_class(sc, f)? {
                    Some(c) => self.new_expr(sc, c, args, l)?,
                    None => self.call_expr(sc, f, args, l)?,
                },
            },
            AK::MethodCall(obj, m, args) => self.method_call(sc, obj, m, args, l)?,
            AK::SysCall(name, args) => self.sysfunc(sc, l, name, args)?,
            // a typed assignment pattern T'{...}
            AK::Cast(c, a) if matches!((&**c, &a.k), (ast::Cast::Type(_), AK::Pattern(_))) => {
                let (ast::Cast::Type(dt), AK::Pattern(items)) = (&**c, &a.k) else { unreachable!() };
                let (t, un) = self.resolve_type_un(sc, dt)?;
                if t.cont.is_some() || !un.is_empty() || !t.un.is_empty() {
                    return err(l, "a typed assignment pattern of an unpacked array type is only allowed as the value of an assignment");
                }
                self.pattern(sc, &t, items, l)?
            }
            AK::Cast(c, a) => {
                let ta = match &**c {
                    // a bit-stream cast of a struct holding containers (6.24.3)
                    ast::Cast::Type(_) if self.holds_conts(sc, a)? => self.stream_expr(sc, false, &None, std::slice::from_ref(&**a), l)?,
                    // (its bits are container handles)
                    _ if self.holds_conts(sc, a)? => return err(l, "a struct holding a dynamic array, queue or associative array is not an integral value"),
                    _ => self.expr(sc, a)?,
                };
                match &**c {
                    ast::Cast::Signed => {
                        let ta = self_det(ta);
                        let w = ta.w;
                        Expr::new(EK::Ext(Box::new(ta)), w, true)
                    }
                    ast::Cast::Unsigned => {
                        let ta = self_det(ta);
                        let w = ta.w;
                        Expr::new(EK::Ext(Box::new(ta)), w, false)
                    }
                    ast::Cast::Width(we) => {
                        let w = self.const_int(sc, we)?;
                        if w <= 0 {
                            return err(l, "bad cast width");
                        }
                        // as if assigned to a variable of that width (IEEE
                        // 1800-2017 6.24.1): the width is the context of the
                        // operand; the signedness passes through
                        let s = ta.s;
                        let ta = to_width(ta, w as u32);
                        // a cast is a width barrier: the outer context must
                        // not widen the operand's operators again
                        if ta.w == w as u32 && ta.s == s && !matches!(ta.k, EK::Bin(..) | EK::Un(..) | EK::Cond(..)) {
                            ta
                        } else {
                            Expr::new(EK::Ext(Box::new(ta)), w as u32, s)
                        }
                    }
                    ast::Cast::Type(dt) if matches!(&dt.kind, TypeKind::Named(None, n) if !matches!(lookup(sc, n), Some(Sym::Type(_)))) => {
                        // N'(e) with N a parameter or constant: width cast
                        let n = match &dt.kind {
                            TypeKind::Named(_, n) => n.clone(),
                            _ => unreachable!(),
                        };
                        let w = self.const_int(sc, &ast::mk(AK::Id(n), l))?;
                        if w <= 0 {
                            return err(l, "bad cast width");
                        }
                        let s = ta.s;
                        let ta = to_width(ta, w as u32);
                        // a cast is a width barrier: the outer context must
                        // not widen the operand's operators again
                        if ta.w == w as u32 && ta.s == s && !matches!(ta.k, EK::Bin(..) | EK::Un(..) | EK::Cond(..)) {
                            ta
                        } else {
                            Expr::new(EK::Ext(Box::new(ta)), w as u32, s)
                        }
                    }
                    ast::Cast::Type(dt) => {
                        let t = self.resolve_type(sc, dt)?;
                        if t.has_conts() && t.un.is_empty() {
                            return self.cast_to_conts(sc, &t, a, l);
                        }
                        if elab_cont::is_cpack(&ta) {
                            let x = self.stream_to(ta, &t, l)?;
                            if t.cont.is_some() || t.kind == VKind::Str || !t.two {
                                return Ok(x);
                            }
                            return Ok(Expr::new(EK::Sys("$__2state".into(), vec![x]), t.w, t.s));
                        }
                        if t.kind == VKind::Real {
                            // IEEE 1800-2017 6.24.1: a real type is not a
                            // bit-stream type (6.24.3): the operand of a cast
                            // to it is integral or real
                            if ta.ct.is_some() || ta.cls.is_some() || (ta.st && !matches!(ta.k, EK::Const(_))) {
                                return err(l, "a cast to a real type needs an integral or real operand (not a string, array or class handle)");
                            }
                            return Ok(to_real(ta));
                        }
                        if ta.real {
                            // int'(-2.5) is the signed -3
                            let mut x = to_width(ta, t.w);
                            x.s = t.s;
                            if t.two && t.kind == VKind::Logic {
                                // NaN / infinity convert to 0 in a two-state type
                                return Ok(Expr::new(EK::Sys("$__2state".into(), vec![x]), t.w, t.s));
                            }
                            return Ok(x);
                        }
                        if t.kind == VKind::Str {
                            return Ok(to_string(ta));
                        }
                        let ta = if is_str(&ta) { elab_str::str_bits(ta, t.w, false) } else { ta };
                        let ta = if ta.cls.is_some() || ta.st { self_det(ta) } else { to_width(ta, t.w) };
                        let s0 = ta.s;
                        let e1 = if ta.w == t.w && !matches!(ta.k, EK::Bin(..) | EK::Un(..) | EK::Cond(..)) { ta } else { Expr::new(EK::Ext(Box::new(ta)), t.w, s0) };
                        let e2 = if e1.s == t.s { e1 } else { Expr::new(EK::Ext(Box::new(e1)), t.w, t.s) };
                        let mut e3 = if t.two { Expr::new(EK::Sys("$__2state".into(), vec![e2]), t.w, t.s) } else { e2 };
                        e3.st = t.kind == VKind::Str;
                        e3
                    }
                }
            }
            AK::Inside(a, set) => {
                let ta = self.expr(sc, a)?;
                let mut items = Vec::new();
                let mut w = ta.w;
                let mut tmp = Vec::new();
                // containers in the set: membership tested at run time
                let mut conts = Vec::new();
                for x in set {
                    if !matches!(x.k, AK::ValRange(..)) {
                        if let Some(v) = self.whole_array(sc, x)? {
                            let (ce, _) = self.fixed_as_cont(v, x.loc)?;
                            conts.push(ce);
                            continue;
                        }
                    }
                    match &x.k {
                        AK::ValRange(lo, hi) => {
                            let lo = self.expr(sc, lo)?;
                            let hi = self.expr(sc, hi)?;
                            w = w.max(lo.w).max(hi.w);
                            tmp.push((lo, Some(hi)));
                        }
                        _ => {
                            let v = self.expr(sc, x)?;
                            if v.ct.is_some() {
                                if v.ct.as_ref().map(|c| c.econt.is_some() || c.ecls.is_some() || c.ereal).unwrap_or(false) {
                                    return err(x.loc, "inside: unsupported container element type");
                                }
                                conts.push(v);
                                continue;
                            }
                            w = w.max(v.w);
                            tmp.push((v, None));
                        }
                    }
                }
                if is_str(&ta) || tmp.iter().any(|(a, b)| is_str(a) || b.as_ref().is_some_and(is_str)) {
                    // strings: the other operands are converted to strings
                    // (ranges compare the characters)
                    let ta = to_string(ta);
                    if tmp.iter().all(|(_, b)| b.is_none()) {
                        // equal strings have equal handles
                        let items = tmp.into_iter().map(|(a, _)| InsideItem::Val(to_string(a))).collect();
                        let mut r = Expr::new(EK::Inside(Box::new(ta.clone()), items), 1, false);
                        for c in conts {
                            let t = Expr::new(EK::Sys("$__in_cont".into(), vec![ta.clone(), c]), 1, false);
                            r = Expr::new(EK::Bin(BOp::LOr, Box::new(r), Box::new(t)), 1, false);
                        }
                        return Ok(r);
                    }
                    let mut r: Option<Expr> = None;
                    for (a, b) in tmp {
                        let t = match b {
                            Some(b) => {
                                let lo = elab_str::str_compare(BOp::Ge, ta.clone(), a);
                                let hi = elab_str::str_compare(BOp::Le, ta.clone(), b);
                                Expr::new(EK::Bin(BOp::LAnd, Box::new(lo), Box::new(hi)), 1, false)
                            }
                            None => elab_str::str_compare(BOp::Eq, ta.clone(), a),
                        };
                        r = Some(match r {
                            Some(r) => Expr::new(EK::Bin(BOp::LOr, Box::new(r), Box::new(t)), 1, false),
                            None => t,
                        });
                    }
                    let mut r = r.unwrap_or_else(|| Expr::konst(1, false, V::zero(1)));
                    for c in conts {
                        let t = Expr::new(EK::Sys("$__in_cont".into(), vec![ta.clone(), c]), 1, false);
                        r = Expr::new(EK::Bin(BOp::LOr, Box::new(r), Box::new(t)), 1, false);
                    }
                    return Ok(r);
                }
                let s = ta.s && tmp.iter().all(|(a, b)| a.s && b.as_ref().map(|b| b.s).unwrap_or(true));
                let ta2 = ta.clone();
                for (a, b) in tmp {
                    match b {
                        Some(b) => items.push(InsideItem::Range(fin(a, w, s), fin(b, w, s))),
                        None => items.push(InsideItem::Val(fin(a, w, s))),
                    }
                }
                let mut r = Expr::new(EK::Inside(Box::new(fin(ta, w, s)), items), 1, false);
                for c in conts {
                    let t = Expr::new(EK::Sys("$__in_cont".into(), vec![ta2.clone(), c]), 1, false);
                    r = Expr::new(EK::Bin(BOp::LOr, Box::new(r), Box::new(t)), 1, false);
                }
                r
            }
            AK::Dollar => self.dollar_expr(l)?,
            AK::IncDec(a, op, prefix) => self.incdec_expr(sc, a, op, *prefix, l)?,
            AK::AssignX(a, r) => {
                let (lv, t) = self.lval(sc, a)?;
                if t.cont.is_some() || t.cls.is_some() {
                    return err(l, "an assignment expression of a container or class handle is not supported");
                }
                let v = self.assign_rhs(sc, &lv, &t, r)?;
                let mut e = Expr::new(EK::AssignE(Box::new(lv), Box::new(v), None), t.w, t.s);
                e.real = t.kind == VKind::Real;
                e.st = t.kind == VKind::Str;
                e
            }
            AK::Stream(left, slice, items) => self.stream_expr(sc, *left, slice, items, l)?,
            AK::New(..) => return err(l, "new[] is only allowed as the right-hand side of a dynamic array assignment"),
            AK::With(call, w) => match &call.k {
                AK::MethodCall(o, m, a) => self.method_call_w(sc, o, m, a, Some(w), l)?,
                _ => return err(l, "with clause after a non-method"),
            },
            AK::Pattern(_) => return err(l, "assignment pattern needs a target type here"),
            AK::ClassNew(_) => return err(l, "new needs a class handle target"),
            AK::NewCopy(src) => self.new_copy(sc, src, l)?,
            AK::RandWith(call, ids, items) => self.rand_with(sc, call, ids.as_deref(), items, l)?,
            AK::ValRange(..) => return err(l, "value range outside inside/case"),
            AK::Type(_) => return err(l, "type used as a value"),
        })
    }

    fn call_expr(&mut self, sc: &ScopeRef, f: &ast::Expr, args: &[Option<ast::Expr>], l: Loc) -> R<Expr> {
        if let Some(e) = self.special_call(sc, f, args, None, l)? {
            return Ok(e);
        }
        let fe = self.func_sym(sc, f)?;
        if fe.borrow().cls.is_some() {
            return self.method_by_name(sc, &fe, f, args, l);
        }
        let fid = self.func_ir(&fe)?;
        let func = self.d.funcs[fid as usize].clone();
        let ret = match func.ret {
            Some(r) => r,
            None => return err(l, format!("void function {} used in an expression", func.name)),
        };
        let mark = self.out_post.len();
        let (mut ins, outs) = self.bind_args(sc, &fe, &func, args, 0, l)?;
        let post = self.out_post.split_off(mark);
        // output / inout arguments: descriptors after the inputs (see Ev::call_av)
        for (lv, fv) in outs {
            let fe = self.var_expr(fv).0;
            let (w, s) = (fe.w, fe.s);
            ins.push(Expr::new(EK::AssignE(Box::new(lv), Box::new(fe), None), w, s));
        }
        let call = self.ret_expr(EK::Call(fid, ins), ret);
        Ok(self.with_post(sc, call, ret, post, l))
    }

    /// a call expression typed by the function's return variable
    fn ret_expr(&self, k: EK, ret: VarId) -> Expr {
        let rv = &self.d.vars[ret as usize];
        let (w, s, kind) = (rv.w, rv.signed, rv.kind);
        let ct = rv.ct.clone();
        let mut x = Expr::new(k, w, s);
        x.ct = ct;
        x.real = kind == VKind::Real;
        x.st = kind == VKind::Str;
        x.cls = self.var_ty[ret as usize].cls;
        x
    }

    /// input argument expressions (with defaults) and output lvalues
    /// `skip`: leading formals bound by the caller (the `this` handle of a method)
    /// statements completing the copy-out (see `out_post`) are appended to
    /// `out_post`; the caller takes those past the length before the call
    fn bind_args(&mut self, sc: &ScopeRef, fe: &Rc<RefCell<FEntry>>, func: &Func, args: &[Option<ast::Expr>], skip: usize, l: Loc) -> R<(Vec<Expr>, Vec<(LV, VarId)>)> {
        let mark = self.out_post.len();
        let r = self.bind_args_in(sc, fe, func, args, skip, l);
        if r.is_err() {
            self.out_post.truncate(mark);
        }
        r
    }

    fn bind_args_in(&mut self, sc: &ScopeRef, fe: &Rc<RefCell<FEntry>>, func: &Func, args: &[Option<ast::Expr>], skip: usize, l: Loc) -> R<(Vec<Expr>, Vec<(LV, VarId)>)> {
        if args.len() + skip > func.args.len() {
            return err(l, format!("too many arguments to {}", func.name));
        }
        let def = fe.borrow().def.clone();
        let fscope = fe.borrow().scope.clone();
        // omitted method arguments use the default
        let unomitted: Vec<Option<ast::Expr>>;
        let args: &[Option<ast::Expr>] = if args.iter().any(|a| matches!(a, Some(ast::Expr { k: AK::Omitted, .. }))) {
            unomitted = args.iter().map(|a| a.clone().filter(|x| !matches!(x.k, AK::Omitted))).collect();
            &unomitted
        } else {
            args
        };
        // named arguments `.name(expr)`: order them as the formals
        let named;
        let args: &[Option<ast::Expr>] = if args.iter().any(|a| matches!(a, Some(ast::Expr { k: AK::NamedArg(..), .. }))) {
            let mut v: Vec<Option<ast::Expr>> = vec![None; def.args.len()];
            for (k, a) in args.iter().enumerate() {
                match a {
                    Some(ast::Expr { k: AK::NamedArg(n, e), loc }) => match def.args.iter().position(|fa| fa.name == *n) {
                        Some(p) => v[p] = e.as_ref().map(|e| (**e).clone()),
                        None => return err(*loc, format!("{} has no argument named {}", func.name, n)),
                    },
                    other if k < v.len() => v[k] = other.clone(),
                    _ => return err(l, format!("too many arguments to {}", func.name)),
                }
            }
            named = v;
            &named
        } else {
            args
        };
        let mut ins = Vec::new();
        let mut outs = Vec::new();
        let this = self.bind_this.take();
        let mut this_tmp: Option<ScopeRef> = None;
        let mut this_set: Option<Stmt> = None;
        for (k, (dir, v)) in func.args.iter().skip(skip).enumerate() {
            if let Some(e) = self.dpi_range_arg(sc, &def, k, args, l)? {
                ins.push(e);
                continue;
            }
            let a = args.get(k).cloned().flatten();
            let mut is_default = false;
            let a = match a {
                Some(a) => Some((a, sc.clone())),
                None => {
                    is_default = true;
                    let d = def.args.get(k).and_then(|fa| fa.default.clone());
                    match (d, &this, fe.borrow().cls) {
                        (Some(d), Some(th), Some(c)) => {
                            // a default of a method: `this` is the called object,
                            // kept in a temporary set before the default is evaluated
                            if this_tmp.is_none() {
                                let tsc = new_scope(Some(&fscope), &fscope.borrow().path.clone());
                                let t = Rc::new(elab_class::handle_ty(c));
                                self.tmp_count += 1;
                                let tv = self.make_var(sc, &format!("$this{}", self.tmp_count), &t, vec![], false, l);
                                tsc.borrow_mut().tbl.insert("this".into(), Sym::Var(tv));
                                this_set = Some(Stmt::Assign(LV::Var(tv), th.clone()));
                                this_tmp = Some(tsc);
                            }
                            Some((d, this_tmp.clone().unwrap()))
                        }
                        (d, _, _) => d.map(|d| (d, fscope.clone())),
                    }
                }
            };
            let var = &self.d.vars[*v as usize];
            let (vw, vreal) = (var.w, var.kind == VKind::Real);
            if var.is_array() {
                // a fixed-size unpacked array formal: the actual is copied in
                // (and out) element by element in row-major order
                let n = var.elems();
                let (x, xs) = match &a {
                    Some(p) => p.clone(),
                    None => return err(l, format!("missing argument {} of {}", k + 1, func.name)),
                };
                let mut pre: Option<Stmt> = None;
                // a sub-array or slice passed by reference: the formal
                // aliases it (see ref_region); the first element's index list
                let mut alias: Option<(VarId, Vec<Expr>)> = None;
                let av = match self.whole_array(&xs, &x)? {
                    Some(av) => av,
                    None if *dir == "input" || *dir == "const ref" => {
                        // an array element of a container (stored packed) or a
                        // function result: unpacked into a temporary array first
                        let ft = self.var_ty[*v as usize].clone();
                        let ud = self.d.vars[*v as usize].udims.clone();
                        self.tmp_count += 1;
                        let tmp = self.make_var(sc, &format!("$aarg{}", self.tmp_count), &ft, ud, false, l);
                        match self.unpack_assign(&xs, tmp, &x, false) {
                            Ok(Some(st)) => pre = Some(st),
                            _ => return err(x.loc, format!("argument {} of {} must be an unpacked array", k + 1, func.name)),
                        }
                        tmp
                    }
                    None => {
                        // a sub-array, slice or element of a container of
                        // arrays as an output / inout (or ref) actual: passed
                        // in a temporary array, copied back after the call
                        let ft = self.var_ty[*v as usize].clone();
                        let ud = self.d.vars[*v as usize].udims.clone();
                        self.tmp_count += 1;
                        let name = format!("$aout{}", self.tmp_count);
                        let tmp = self.make_var(sc, &name, &ft, ud, false, l);
                        if *dir != "output" {
                            match self.array_assign(&xs, tmp, &x, false) {
                                Ok(Some(st)) => pre = Some(st),
                                _ => return err(x.loc, format!("argument {} of {} must be an unpacked array", k + 1, func.name)),
                            }
                        }
                        if def.args.get(k).is_some_and(|fa| fa.refk & 3 == 1) && func.refs.contains(v) {
                            alias = self.ref_region(&xs, &x, *v)?;
                        }
                        let bsc = new_scope(Some(&xs), &xs.borrow().path.clone());
                        bsc.borrow_mut().tbl.insert(name.clone(), Sym::Var(tmp));
                        if alias.is_some() {
                            // (the copy in is only used when the formal cannot
                            // alias the actual at run time: an index out of range)
                            tmp
                        } else {
                        let back = ast::Stmt { s: SK::Assign(x.clone(), ast::mk(AK::Id(name), x.loc), false, None), loc: x.loc };
                        match self.stmt(&bsc, &back) {
                            Ok(st) => self.out_post.push(st),
                            Err(_) => return err(x.loc, format!("argument {} of {} must be an unpacked array", k + 1, func.name)),
                        }
                        tmp
                        }
                    }
                };
                if self.d.vars[av as usize].elems() != n {
                    return err(x.loc, format!("unpacked array argument {} of {} has {} elements, the formal has {}", k + 1, func.name, self.d.vars[av as usize].elems(), n));
                }
                let (fct, act) = (self.d.vars[*v as usize].ct.clone(), self.d.vars[av as usize].ct.clone());
                match (&fct, &act) {
                    (None, None) => {}
                    // unpacked arrays of containers: element by element copies
                    (Some(f), Some(a)) if elab_sdyn::same_cty(f, a) && f.is_assoc() == a.is_assoc() => {}
                    _ => return err(x.loc, format!("argument {} of {}: an unpacked array of containers needs an actual of the same element type", k + 1, func.name)),
                }
                if *dir != "output" {
                    let et = self.var_ty[*v as usize].clone();
                    let t = self.cont_ty(&UD::Dyn, et, l)?;
                    let mut e = Expr::new(EK::CLit(vec![CItem::Arr(av)]), 64, false);
                    e.ct = t.cont.as_ref().map(|c| c.ct.clone());
                    if let Some(st) = pre {
                        let ct = e.ct.clone();
                        e = Expr::new(EK::Seq(Box::new(st), Box::new(e)), 64, false);
                        e.ct = ct;
                    }
                    ins.push(e);
                }
                if *dir == "output" || *dir == "inout" {
                    outs.push(match alias.take() {
                        Some((rv, first)) => (LV::Elem(rv, first), *v),
                        None => (LV::Var(av), *v),
                    });
                }
                continue;
            }
            if *dir != "output" {
                match &a {
                    Some((x, xs)) => {
                        let t = self.var_ty[*v as usize].clone();
                        let e = self.assign_rhs_ty(xs, &t, x)?;
                        let mut e = if t.cont.is_some() || vreal {
                            if vreal { to_real(e) } else { e }
                        } else {
                            to_width(e, vw)
                        };
                        if is_default {
                            if let Some(set) = this_set.take() {
                                // the first default using `this`: set the temporary first
                                let mut x = e.clone();
                                x.k = EK::Seq(Box::new(set), Box::new(e));
                                e = x;
                            }
                        }
                        ins.push(e)
                    }
                    None => return err(l, format!("missing argument {} of {}", k + 1, func.name)),
                }
            }
            if def.args.get(k).is_some_and(|fa| fa.refk > 0) && !is_default {
                if let Some((x, xs)) = &a {
                    self.ref_actual(xs, x, *v, def.args[k].refk & 3 == 2)?;
                    if def.args[k].refk & ast::REF_STATIC != 0 {
                        self.static_actual(xs, x)?;
                    }
                }
            }
            if *dir == "output" || *dir == "inout" {
                if let Some((x, xs)) = &a {
                    if let Some((slv, sb, si)) = self.str_char_lval(xs, x)? {
                        // `s[i]` of a string: copied out to a byte temporary,
                        // then written with `s.putc(i, tmp)` after the call
                        self.tmp_count += 1;
                        let tmp = self.make_var(sc, &format!("$sout{}", self.tmp_count), &Rc::new(Ty::bits(8, false, false)), vec![], false, l);
                        outs.push((LV::Var(tmp), *v));
                        let mut e = Expr::new(EK::Sys("$__str_putc".into(), vec![sb, si, self.var_expr(tmp).0]), STR_W, false);
                        e.st = true;
                        self.out_post.push(Stmt::Assign(slv, e));
                        continue;
                    }
                    let (lv, _) = self.lval(xs, x)?;
                    outs.push((lv, *v));
                }
            }
        }
        Ok((ins, outs))
    }

    /// a call expression followed by the statements `post` completing its
    /// copy-out: the result is kept in a temporary read after them
    fn with_post(&mut self, sc: &ScopeRef, call: Expr, ret: VarId, post: Vec<Stmt>, l: Loc) -> Expr {
        if post.is_empty() {
            return call;
        }
        let t = self.var_ty[ret as usize].clone();
        self.tmp_count += 1;
        let tmp = self.make_var(sc, &format!("$ret{}", self.tmp_count), &t, vec![], false, l);
        let mut b = vec![Stmt::Assign(LV::Var(tmp), call)];
        b.extend(post);
        let mut x = self.ret_expr(EK::Var(tmp), ret);
        x.k = EK::Seq(Box::new(Stmt::Block(None, b)), Box::new(self.var_expr(tmp).0));
        x
    }

    /// `s[i]` of a string variable `s`: its lvalue, `s` and the index
    fn str_char_lval(&mut self, sc: &ScopeRef, x: &ast::Expr) -> R<Option<(LV, Expr, Expr)>> {
        if let AK::Index(b, i) = &x.k {
            if self.array_base(sc, b)?.is_none() {
                let (_, bt) = self.select_or_expr(sc, b)?;
                if bt.kind == VKind::Str && bt.dims.is_empty() {
                    let (lv, _) = self.lval(sc, b)?;
                    return Ok(Some((lv, self.expr(sc, b)?, self_det(self.expr(sc, i)?))));
                }
            }
        }
        Ok(None)
    }

    /// the actual of an argument passed by reference is a variable (or an
    /// element of an unpacked array) of an equivalent type (IEEE 1800-2017 13.5.2)
    fn ref_actual(&mut self, sc: &ScopeRef, x: &ast::Expr, formal: VarId, is_const: bool) -> R<()> {
        if matches!(&x.k, AK::Id(n) if n == "this") {
            return err(x.loc, "`this` cannot be passed by reference");
        }
        let saved = if is_const { Some(std::mem::take(&mut self.const_vars)) } else { None };
        let r = self.lval(sc, x);
        if let Some(c) = saved {
            self.const_vars = c;
        }
        let (lv, t) = r.map_err(|e| ElabError { loc: x.loc, msg: format!("{} cannot be passed by reference: {}", show_name(x), e.msg) })?;
        let mut rs = Vec::new();
        self.lv_regions(&lv, &mut rs);
        for (v, _) in &rs {
            if self.d.vars[*v as usize].is_net {
                return err(x.loc, format!("the net {} cannot be passed by reference", self.d.vars[*v as usize].name));
            }
        }
        if matches!(x.k, AK::Index(..) | AK::Range(..) | AK::IdxRange(..)) && matches!(lv, LV::Slice { .. }) {
            return err(x.loc, format!("a bit or part select ({}) cannot be passed by reference", show_name(x)));
        }
        let ft = self.var_ty[formal as usize].clone();
        let plain = |t: &Ty| t.cont.is_none() && t.cls.is_none() && t.vif.is_none() && t.un.is_empty();
        if plain(&ft) && plain(&t) && !matches!(lv, LV::Concat(_)) && (ft.w != t.w || ft.two != t.two || ft.s != t.s || ft.kind != t.kind) {
            return err(x.loc, format!("{} is not of the type of the reference argument {}", show_name(x), self.d.vars[formal as usize].name));
        }
        Ok(())
    }

    /// `$stacktrace`: the scope and the line of the call (the callers are
    /// not known at elaboration)
    pub(super) fn stack_text(&self, sc: &ScopeRef, l: Loc) -> String {
        let file = self.d.files.get(l.file as usize).cloned().unwrap_or_default();
        format!("#0 {} ({}:{})", sc.borrow().path, file, l.line)
    }

    /// the actual of a `ref static` argument is a static variable
    fn static_actual(&mut self, sc: &ScopeRef, x: &ast::Expr) -> R<()> {
        let (lv, _) = self.lval(sc, x)?;
        let mut rs = Vec::new();
        self.lv_regions(&lv, &mut rs);
        if rs.is_empty() || matches!(lv, LV::CElem(..) | LV::Prop(..)) || rs.iter().any(|(v, _)| self.d.vars[*v as usize].automatic && self.ref_formals.get(v) != Some(&true)) {
            return err(x.loc, format!("{} is not a static variable: it cannot be passed to a ref static argument", show_name(x)));
        }
        Ok(())
    }

    /// `it.m` with `m` the name given to the index method of iterator `it`;
    /// the default name `index` is one only where the objects iterated over
    /// have no member of that name
    fn named_index(&mut self, sc: &ScopeRef, it: &ast::Expr, m: &str) -> Option<Expr> {
        let AK::Id(n) = &it.k else { return None };
        let Some(Sym::Var(v)) = lookup(sc, &format!("{}.{}", n, m)) else { return None };
        if m == "index" {
            if let Some(Sym::Var(o)) = lookup(sc, n) {
                let c = self.var_ty[o as usize].cls?;
                self.class_members(c, it.loc).ok()?;
                if self.classes[c as usize].builtin.is_some() || self.classes[c as usize].scope.borrow().tbl.contains_key(m) {
                    return None;
                }
            }
        }
        Some(self.var_expr(v).0)
    }

    fn func_sym(&mut self, sc: &ScopeRef, f: &ast::Expr) -> R<Rc<RefCell<FEntry>>> {
        let sym = match &f.k {
            AK::Id(n) => lookup_func(sc, n).or_else(|| self.upward_func(sc, n)),
            AK::Scoped(p, n) => self.scoped_lookup(sc, p, n, f.loc)?,
            AK::TScoped(t, n) => self.tscoped_lookup(sc, t, n, f.loc)?,
            AK::Member(b, n) => {
                let s = self.scope_of(sc, b)?;
                match s {
                    Some(s) => s.borrow().tbl.get(n).cloned(),
                    None => None,
                }
            }
            _ => None,
        };
        match sym {
            Some(Sym::Func(fe)) => Ok(fe),
            _ => err(f.loc, format!("unknown function or task {}", show_name(f))),
        }
    }

    fn method_call(&mut self, sc: &ScopeRef, obj: &ast::Expr, m: &str, args: &[ast::Expr], l: Loc) -> R<Expr> {
        self.method_call_w(sc, obj, m, args, None, l)
    }

    fn method_call_w(&mut self, sc: &ScopeRef, obj: &ast::Expr, m: &str, args: &[ast::Expr], with: Option<&ast::Expr>, l: Loc) -> R<Expr> {
        if with.is_none() {
            if let Some(e) = self.cover_method(sc, obj, m, args, l)? {
                return Ok(e);
            }
            if let Some(x) = self.named_index(sc, obj, m).filter(|_| args.is_empty()) {
                return Ok(x);
            }
            if let Some(r) = self.class_method_call(sc, obj, m, args, false, l)? {
                return match r {
                    elab_class::Inv::E(e) => Ok(e),
                    elab_class::Inv::S(_) => err(l, format!("task {} used in an expression", m)),
                };
            }
        }
        // `item.index` inside a with clause
        if let (AK::Id(n), true) = (&obj.k, args.is_empty()) {
            if let Some(Sym::Var(v)) = lookup(sc, &format!("{}.{}", n, m)) {
                return Ok(self.var_expr(v).0);
            }
        }
        // array methods of fixed-size unpacked arrays
        if let Some(v) = self.whole_array(sc, obj)? {
            let (be, bt) = self.fixed_as_cont(v, l)?;
            return self.cont_method(sc, be, &bt, m, args, with, l);
        }
        // hierarchical function call a.b.f(...)
        if let Ok(Some(s)) = self.scope_of(sc, obj) {
            if let Some(Sym::Func(_)) = s.borrow().tbl.get(m) {
                let f = ast::mk(AK::Member(Box::new(obj.clone()), m.to_string()), l);
                let a: Vec<Option<ast::Expr>> = args.iter().cloned().map(Some).collect();
                return self.call_expr(sc, &f, &a, l);
            }
        }
        let (x, t) = self.select(sc, obj)?;
        if t.cont.is_some() {
            return self.cont_method(sc, x, &t, m, args, with, l);
        }
        // ordering methods (7.12.2) of a fixed-size unpacked array held in a
        // class property or struct member: the elements are copied to a
        // dynamic array, reordered there and copied back
        if let (true, None, [(a, b)], Some(et)) = (matches!(m, "reverse" | "sort" | "rsort" | "shuffle"), with, t.dims.as_slice(), &t.elem) {
            let in_obj = match &obj.k {
                AK::Id(n) => matches!(lookup(sc, n), Some(Sym::Prop(..))),
                AK::Member(..) => true,
                _ => false,
            };
            if in_obj && et.kind == VKind::Logic && et.cont.is_none() && et.cls.is_none() {
                if !args.is_empty() {
                    return err(l, format!("{} takes no arguments", m));
                }
                let idxs: Vec<i64> = if a <= b { (*a..=*b).collect() } else { (*b..=*a).rev().collect() };
                let dt = self.cont_ty(&UD::Dyn, et.clone(), l)?;
                let bsc = new_scope(Some(sc), &sc.borrow().path.clone());
                let tv = self.tmp_var(&bsc, "$ord", &dt, l);
                let tn = format!("$ord{}", self.tmp_count);
                bsc.borrow_mut().tbl.insert(tn.clone(), Sym::Var(tv));
                let num = |i: i64| ast::mk(AK::Num(crate::parser::parse_number(l, &i.to_string()).unwrap()), l);
                let elem = |i: i64| ast::mk(AK::Index(Box::new(obj.clone()), Box::new(num(i))), l);
                let tid = ast::mk(AK::Id(tn.clone()), l);
                let st = |s: SK| ast::Stmt { s, loc: l };
                let mut body = vec![st(SK::Assign(tid.clone(), ast::mk(AK::Pattern(idxs.iter().map(|i| PatItem::Pos(elem(*i))).collect()), l), false, None))];
                body.push(st(SK::MethodCall(tid.clone(), m.to_string(), vec![])));
                for (k, i) in idxs.iter().enumerate() {
                    body.push(st(SK::Assign(elem(*i), ast::mk(AK::Index(Box::new(tid.clone()), Box::new(num(k as i64))), l), false, None)));
                }
                let s = self.stmt(&bsc, &st(SK::Block(None, vec![], body)))?;
                return Ok(Expr::new(EK::Seq(Box::new(s), Box::new(Expr::konst(1, false, V::zero(1)))), 1, false));
            }
        }
        // reduction methods of a fixed-size unpacked array held in a class
        // property or struct member (stored like a packed array): folded
        // over the elements, so that constraints see the element variables
        let op = match m {
            "sum" => Some(BOp::Add),
            "product" => Some(BOp::Mul),
            "and" => Some(BOp::And),
            "or" => Some(BOp::Or),
            "xor" => Some(BOp::Xor),
            _ => None,
        };
        let in_obj = match &obj.k {
            AK::Id(n) => matches!(lookup(sc, n), Some(Sym::Prop(..))),
            AK::Member(..) => true,
            _ => false,
        };
        // the iterator of a with clause: `item`, or the name given as argument
        let iter = match (with, args) {
            (None, []) => Some(None),
            (Some(_), []) => Some(Some("item")),
            (Some(_), [ast::Expr { k: AK::Id(n), .. }]) => Some(Some(n.as_str())),
            (Some(_), [ast::Expr { k: AK::Id(n), .. }, ast::Expr { k: AK::Id(_), .. }]) => Some(Some(n.as_str())),
            _ => None,
        };
        let index = match args {
            [_, ast::Expr { k: AK::Id(n), .. }] => n.as_str(),
            _ => "index",
        };
        if let (Some(op), true, Some(iter), [(a, b)], Some(et)) = (op, in_obj, iter, t.dims.as_slice(), &t.elem) {
            if et.kind == VKind::Logic && et.cont.is_none() {
                let idxs: Vec<i64> = if a <= b { (*a..=*b).collect() } else { (*b..=*a).rev().collect() };
                let mut acc: Option<Expr> = None;
                let (mut rw, mut rs) = (et.w, et.s);
                for i in idxs {
                    let num = ast::mk(AK::Num(crate::parser::parse_number(l, &i.to_string()).unwrap()), l);
                    let ix = ast::mk(AK::Index(Box::new(obj.clone()), Box::new(num.clone())), l);
                    let e = match (with, iter) {
                        // with clause: the expression for this element, its
                        // type is the type of the result (IEEE 1800-2017 7.12.3)
                        (Some(w), Some(it)) => {
                            let x = elab_sva::map_ast(w, &mut |n: &ast::Expr| {
                                Ok(match &n.k {
                                    AK::Id(id) if id == it => Some(ix.clone()),
                                    AK::MethodCall(o, mm, ma) if mm == index && ma.is_empty() && matches!(&o.k, AK::Id(id) if id == it) => Some(num.clone()),
                                    AK::Member(o, mm) if mm == index && matches!(&o.k, AK::Id(id) if id == it) => Some(num.clone()),
                                    _ => None,
                                })
                            })?;
                            let e = self.expr(sc, &x)?;
                            (rw, rs) = (e.w, e.s);
                            e
                        }
                        _ => self.expr(sc, &ix)?,
                    };
                    let e = Expr::new(EK::Ext(Box::new(e)), rw, rs);
                    acc = Some(match acc {
                        None => e,
                        Some(a) => Expr::new(EK::Bin(op, Box::new(a), Box::new(e)), rw, rs),
                    });
                }
                // self-determined: an extension node keeps the context width out
                return Ok(Expr::new(EK::Ext(Box::new(acc.unwrap())), rw, rs));
            }
        }
        if with.is_some() {
            return err(l, format!("with clause on method {} of a non-array", m));
        }
        if let Some(info) = &t.enm {
            return Ok(match m {
                "name" => {
                    let mut e = Expr::new(EK::EnumMethod(info.clone(), "name".into(), Box::new(x), None), STR_W, false);
                    e.st = true;
                    e
                }
                "next" | "prev" => {
                    let n = match args.first() {
                        Some(a) => Some(Box::new(self_det(self.expr(sc, a)?))),
                        None => None,
                    };
                    Expr::new(EK::EnumMethod(info.clone(), m.into(), Box::new(x), n), t.w, t.s)
                }
                "first" => Expr::konst(t.w, t.s, info.items[0].1.clone()),
                "last" => Expr::konst(t.w, t.s, info.items.last().unwrap().1.clone()),
                "num" => Expr::int32(info.items.len() as i64),
                _ => return err(l, format!("unknown enum method {}", m)),
            });
        }
        if t.kind == VKind::Str {
            // number of arguments of the string methods (IEEE 1800-2017 6.16)
            let nargs = match m {
                "len" | "atoreal" | "toupper" | "tolower" | "atoi" | "atohex" | "atobin" | "atooct" => Some(0),
                "getc" | "compare" | "icompare" => Some(1),
                "substr" => Some(2),
                _ => None,
            };
            if let Some(n) = nargs {
                if args.len() != n {
                    return err(l, format!("string method {} takes {} argument{}, not {}", m, n, if n == 1 { "" } else { "s" }, args.len()));
                }
                if matches!(m, "getc" | "substr") {
                    for a in args {
                        let e = self.expr(sc, a)?;
                        if e.st || e.real || e.ct.is_some() || e.cls.is_some() {
                            return err(a.loc, format!("the arguments of string method {} are integral", m));
                        }
                    }
                }
            }
            return Ok(match m {
                "len" => Expr::new(EK::Sys("$strlen".into(), vec![x]), 32, true),
                "atoreal" => {
                    let mut e = Expr::new(EK::Sys("$__str_atoreal".into(), vec![x]), 64, true);
                    e.real = true;
                    e
                }
                "toupper" | "tolower" | "atoi" | "atohex" | "atobin" | "atooct" | "substr" | "getc" | "compare" | "icompare" => {
                    let mut a = vec![x];
                    for y in args {
                        a.push(self_det(self.expr(sc, y)?));
                    }
                    let (w, s, st) = match m {
                        "toupper" | "tolower" | "substr" => (STR_W, false, true),
                        "getc" => (8, false, false),
                        _ => (32, true, false),
                    };
                    let mut e = Expr::new(EK::Sys(format!("$__str_{}", m), a), w, s);
                    e.st = st;
                    e
                }
                _ => return err(l, format!("unsupported string method {}", m)),
            });
        }
        err(l, format!("unsupported method {}", m))
    }

    /// an unpacked array variable, or a slice of a multi-dimensional one
    /// (`a[i]` of `a[2][3]`), as an argument printed with `%p`:
    /// `$__pfarr(var, layout, index...)` is formatted element by element at run
    /// time (see `Ev::fmt_uarr`)
    fn uarr_pfmt(&mut self, sc: &ScopeRef, x: &ast::Expr) -> R<Option<Expr>> {
        if !matches!(x.k, AK::Id(_) | AK::Member(..) | AK::Index(..) | AK::Scoped(..)) {
            return Ok(None);
        }
        let v = match self.array_base(sc, x) {
            Ok(Some(v)) => v,
            _ => return Ok(None),
        };
        let mut idx = Vec::new();
        let mut cur = x;
        while let AK::Index(bb, ii) = &cur.k {
            idx.push((**ii).clone());
            cur = bb;
        }
        idx.reverse();
        let var = &self.d.vars[v as usize];
        if idx.len() >= var.udims.len() {
            return Ok(None);
        }
        let layout = if var.ct.is_some() { "C".to_string() } else { pfmt_str(&self.var_ty[v as usize]).0 };
        let mut args = vec![Expr::int32(v as i64), {
            let (w, d) = val::from_str(&layout);
            let mut e = Expr::konst(w, false, d);
            e.st = true;
            e
        }];
        for i in &idx {
            args.push(self.index_expr(sc, i)?);
        }
        let mut e = Expr::new(EK::Sys("$__pfarr".into(), args), 64, false);
        e.st = true;
        Ok(Some(e))
    }

    /// an argument of a system task or $sformatf: a struct value carries its
    /// layout for `%p` (`$__pfmt`)
    fn disp_arg(&mut self, sc: &ScopeRef, x: &ast::Expr) -> R<Expr> {
        if let Some(e) = self.uarr_pfmt(sc, x)? {
            return Ok(e);
        }
        if matches!(x.k, AK::Id(_) | AK::Member(..) | AK::Index(..) | AK::Scoped(..)) {
            if let Ok((e, t)) = self.select(sc, x) {
                if e.ct.is_none() && e.cls.is_none() {
                    // a slice of a multi-dimensional array property is itself an array
                    let slice = match &x.k {
                        AK::Index(b, _) => matches!(self.select(sc, b), Ok((_, bt)) if is_arr(&bt) && bt.elem.as_deref().is_some_and(is_arr)),
                        _ => false,
                    };
                    let d = match pfmt_str(&t) {
                        (d, true) => Some(d),
                        (d, false) if (slice || matches!(e.k, EK::CIdx(..))) && is_arr(&t) => Some(d),
                        _ => None,
                    };
                    if let Some(d) = d {
                        let (w, s) = (e.w, e.s);
                        let (dw, dv) = val::from_str(&d);
                        let mut de = Expr::konst(dw, false, dv);
                        de.st = true;
                        return Ok(Expr::new(EK::Sys("$__pfmt".into(), vec![e, de]), w, s));
                    }
                }
            }
        }
        let e = self.expr(sc, x)?;
        Ok(if e.real { e } else { self_det(e) })
    }

    fn sysfunc(&mut self, sc: &ScopeRef, l: Loc, name: &str, args: &[Option<ast::Expr>]) -> R<Expr> {
        if let Some(e) = self.cover_sysfunc(sc, name, args, l)? {
            return Ok(e);
        }
        let args_e: Vec<&ast::Expr> = args.iter().flatten().collect();
        let a = |el: &mut Elab| -> R<Vec<Expr>> {
            let mut out = Vec::new();
            for x in &args_e {
                if matches!(name, "$sformatf" | "$psprintf") {
                    out.push(el.disp_arg(sc, x)?);
                    continue;
                }
                let e = el.expr(sc, x)?;
                out.push(if e.real { e } else { self_det(e) });
            }
            Ok(out)
        };
        let one = |v: Vec<Expr>| -> R<Expr> {
            v.into_iter().next().ok_or_else(|| ElabError { loc: l, msg: format!("{} needs an argument", name) })
        };
        Ok(match name {
            "$signed" => {
                let x = one(a(self)?)?;
                let w = x.w;
                Expr::new(EK::Ext(Box::new(x)), w, true)
            }
            "$unsigned" => {
                let x = one(a(self)?)?;
                let w = x.w;
                Expr::new(EK::Ext(Box::new(x)), w, false)
            }
            "$typename" => {
                let x = args_e.first().ok_or_else(|| ElabError { loc: l, msg: "$typename needs an argument".into() })?;
                // an unpacked array (or an array typedef) is named by its
                // element type and the unpacked dimensions: `int$[0:3]`
                {
                    let mut b: &ast::Expr = x;
                    let mut depth = 0;
                    while let AK::Index(i, _) = &b.k {
                        b = &**i;
                        depth += 1;
                    }
                    let un: Option<(Rc<Ty>, Vec<(i64, i64)>)> = match &b.k {
                        AK::Id(n) => match lookup(sc, n) {
                            Some(Sym::Var(v)) if !self.d.vars[v as usize].udims.is_empty() && self.var_ty[v as usize].cont.is_none() => {
                                Some((self.var_ty[v as usize].clone(), self.d.vars[v as usize].udims.clone()))
                            }
                            Some(Sym::Type(t)) if depth == 0 && !t.un.is_empty() && t.un.iter().all(|u| matches!(u, UD::Fixed(..))) => {
                                let d = t.un.iter().map(|u| if let UD::Fixed(a, b) = u { (*a, *b) } else { (0, 0) }).collect();
                                Some((Rc::new(Ty { un: vec![], ..(*t).clone() }), d))
                            }
                            _ => None,
                        },
                        _ => None,
                    };
                    if let Some((bt, dims)) = un {
                        if depth < dims.len() {
                            let ds: String = dims[depth..].iter().map(|(a, b)| format!("[{}:{}]", a, b)).collect();
                            let name = format!("{}${}", self.ty_name(&bt), ds);
                            let (w, v) = val::from_str(&name);
                            let mut e = Expr::konst(w, false, v);
                            e.st = true;
                            return Ok(e);
                        }
                    }
                }
                let t = match &x.k {
                    AK::Type(dt) => self.resolve_type(sc, dt)?,
                    AK::Id(n) if matches!(lookup(sc, n), Some(Sym::Type(_))) => match lookup(sc, n) {
                        Some(Sym::Type(t)) => t,
                        _ => unreachable!(),
                    },
                    _ => self.select_or_expr(sc, x)?.1,
                };
                let name = self.ty_name(&t);
                let (w, v) = val::from_str(&name);
                let mut e = Expr::konst(w, false, v);
                e.st = true;
                e
            }
            "$bits" => {
                let x = args_e.first().ok_or_else(|| ElabError { loc: l, msg: "$bits needs an argument".into() })?;
                Expr::int32(self.type_of_arg(sc, x)?.0 as i64)
            }
            "$size" | "$high" | "$low" | "$left" | "$right" | "$increment" | "$dimensions" | "$unpacked_dimensions" => {
                let x = args_e.first().ok_or_else(|| ElabError { loc: l, msg: format!("{} needs an argument", name) })?;
                if let Some((ce, ct)) = self.cont_arg(sc, x)? {
                    // the dimensions below the container are those of its element
                    // type when that is a fixed-size array (a `int q[$][2]`)
                    let mut inner: Vec<(i64, i64)> = Vec::new();
                    let mut nun = 0;
                    if let Some(info) = ct.cont.as_ref().filter(|i| i.elem.cont.is_none() && i.elem.kind == VKind::Logic) {
                        let mut t = info.elem.clone();
                        while is_arr(&t) {
                            inner.push(t.dims[0]);
                            t = t.elem.clone().unwrap();
                        }
                        nun = inner.len();
                        inner.extend(packed_dims_all(&t));
                    }
                    if name == "$dimensions" {
                        return Ok(Expr::int32(1 + inner.len() as i64));
                    }
                    if name == "$unpacked_dimensions" {
                        return Ok(Expr::int32(1 + nun as i64));
                    }
                    let dim = match args_e.get(1) {
                        Some(d) => self.const_int(sc, d)?,
                        None => 1,
                    };
                    if dim > 1 {
                        let (lft, rgt) = match inner.get(dim as usize - 2) {
                            Some(d) => *d,
                            None => return Ok(Expr::konst(32, true, V::xall(32))),
                        };
                        return Ok(Expr::int32(match name {
                            "$size" => dim_len((lft, rgt)),
                            "$high" => lft.max(rgt),
                            "$low" => lft.min(rgt),
                            "$left" => lft,
                            "$right" => rgt,
                            _ => if lft >= rgt { 1 } else { -1 },
                        }));
                    }
                    if dim != 1 {
                        return Ok(Expr::konst(32, true, V::xall(32)));
                    }
                    return self.cont_query(name, ce, l);
                }
                let dim = match args_e.get(1) {
                    Some(d) => self.const_int(sc, d)?,
                    None => 1,
                };
                let (_, dims, nun) = self.type_of_arg(sc, x)?;
                if name == "$dimensions" {
                    return Ok(Expr::int32(dims.len() as i64));
                }
                if name == "$unpacked_dimensions" {
                    return Ok(Expr::int32(nun as i64));
                }
                let (lft, rgt) = match dims.get((dim as usize).wrapping_sub(1)) {
                    Some(d) if dim >= 1 => *d,
                    // a dimension out of range: 'x (IEEE 1800-2017 20.7)
                    _ => return Ok(Expr::konst(32, true, V::xall(32))),
                };
                Expr::int32(match name {
                    "$size" => dim_len((lft, rgt)),
                    "$high" => lft.max(rgt),
                    "$low" => lft.min(rgt),
                    "$left" => lft,
                    "$right" => rgt,
                    _ => {
                        if lft >= rgt {
                            1
                        } else {
                            -1
                        }
                    }
                })
            }
            "$cast" => return self.dyncast_expr(sc, args, l),
            // the time unit / precision as a power of ten (IEEE 1800-2023 20.4)
            "$timeunit" | "$timeprecision" => {
                let ts = match args_e.first() {
                    None => sc.borrow().ts,
                    Some(x) if matches!(&x.k, AK::Id(n) | AK::SysCall(n, _) if n == "$root") => (self.prec, self.prec),
                    Some(x) => match self.scope_of(sc, x)? {
                        Some(s) => s.borrow().ts,
                        None => match &x.k {
                            // the enclosing module by its name
                            AK::Id(n) if *n == self.cover.unit => sc.borrow().ts,
                            _ => return err(l, format!("{}: {} is not a scope", name, show_name(x))),
                        },
                    },
                };
                Expr::int32(if name == "$timeunit" { ts.0 } else { ts.1 } as i64)
            }
            // the object behind a weak_reference (see lexer::WEAK_REFERENCE)
            "$__weak_id" | "$__weak_get" => {
                let v = a(self)?;
                match (name, v.as_slice()) {
                    ("$__weak_id", [o]) if o.cls.is_some() => Expr::new(EK::Sys(name.into(), vec![o.clone()]), 64, false),
                    ("$__weak_get", [h, o]) if o.cls.is_some() => {
                        let mut x = Expr::new(EK::Sys(name.into(), vec![h.clone()]), 64, false);
                        x.cls = o.cls;
                        x
                    }
                    _ => return err(l, "the parameter of weak_reference must be a class"),
                }
            }
            "$stacktrace" => {
                let s = self.stack_text(sc, l);
                return self.expr(sc, &ast::mk(AK::Str(s), l));
            }
            "$time" | "$stime" | "$realtime" => {
                // scaled to the time unit of the scope: k = unit - global precision
                let k = sc.borrow().ts.0 - self.prec;
                let (n, args) = if k == 0 { (name.to_string(), vec![]) } else { (format!("$__{}", &name[1..]), vec![Expr::int32(k as i64)]) };
                let mut x = Expr::new(EK::Sys(n, args), if name == "$stime" { 32 } else { 64 }, name == "$realtime");
                x.real = name == "$realtime";
                x
            }
            "$random" | "$dist_uniform" | "$dist_normal" | "$dist_exponential" | "$dist_poisson" | "$dist_chi_square" | "$dist_t" | "$dist_erlang" => Expr::new(EK::Sys(name.into(), a(self)?), 32, true),
            "$urandom" | "$urandom_range" => Expr::new(EK::Sys(name.into(), a(self)?), 32, false),
            "$clog2" | "$countones" => Expr::new(EK::Sys(name.into(), a(self)?), 32, true),
            "$onehot" | "$onehot0" | "$isunknown" => Expr::new(EK::Sys(name.into(), a(self)?), 1, false),
            "$itor" | "$bitstoreal" | "$sqrt" | "$ln" | "$log10" | "$exp" | "$floor" | "$ceil" | "$sin" | "$cos" | "$tan" | "$pow" => {
                let mut v = a(self)?;
                if !matches!(name, "$itor" | "$bitstoreal") {
                    v = v.into_iter().map(to_real).collect();
                }
                let mut x = Expr::new(EK::Sys(name.into(), v), 64, true);
                x.real = true;
                x
            }
            "$rtoi" => Expr::new(EK::Sys(name.into(), a(self)?.into_iter().map(to_real).collect()), 32, true),
            "$realtobits" => Expr::new(EK::Sys(name.into(), a(self)?.into_iter().map(to_real).collect()), 64, false),
            "$sformatf" | "$psprintf" => {
                // %m: the hierarchical name of the enclosing scope, known here
                if let Some(Some(ast::Expr { k: AK::Str(f), loc })) = args.first() {
                    if f.contains("%m") {
                        let path = sc.borrow().path.clone();
                        let mut args2 = args.to_vec();
                        args2[0] = Some(ast::mk(AK::Str(f.replace("%m", &path.replace('%', "%%"))), *loc));
                        return self.sysfunc(sc, l, name, &args2);
                    }
                }
                // the first hidden argument is the calling scope (for %t)
                let (pw, pv) = val::from_str(&sc.borrow().path);
                let mut args = vec![Expr::new(EK::Const(pv), pw.max(1), false)];
                args.extend(a(self)?);
                let mut x = Expr::new(EK::Sys(name.into(), args), STR_W, false);
                x.st = true;
                x
            }
            "$fopen" => Expr::new(EK::Sys(name.into(), a(self)?), 32, false),
            "$rose" | "$fell" | "$stable" | "$changed" | "$past" | "$sampled" | "$__sva_triggered" | "$__sva_ptrig" | "$__sva_matched" | "$__sva_pmatched" => return self.sva_sysfunc(sc, l, name, args),
            "$countdrivers" => {
                // (IEEE 1364-2005 17.11.1, IEEE 1800-2017 D.2): the net (a
                // scalar or a bit select), then optional output variables
                if args_e.is_empty() || args_e.len() > 6 {
                    return err(l, "$countdrivers takes a net and up to five variables");
                }
                let (net, nt) = self.lval(sc, args_e[0])?;
                let ok = match &net {
                    LV::Var(v) => self.d.vars[*v as usize].is_net && nt.w == 1,
                    LV::Slice { base, w: 1, .. } => matches!(**base, LV::Var(v) if self.d.vars[v as usize].is_net),
                    _ => false,
                };
                if !ok {
                    return err(l, "the first argument of $countdrivers must be a scalar net or a bit select of a vector net");
                }
                let ne = match &net {
                    LV::Slice { base, idx, mul, c, .. } => {
                        let LV::Var(bv) = **base else { unreachable!() };
                        let bw = self.d.vars[bv as usize].w;
                        Expr::new(EK::Slice { base: Box::new(Expr::new(EK::Var(bv), bw, false)), idx: idx.clone().map(Box::new), mul: *mul, c: *c }, 1, false)
                    }
                    _ => lv_as_expr(&net),
                };
                let mut v = vec![ne];
                for x in &args_e[1..] {
                    let (lv, _) = self.lval(sc, x)?;
                    v.push(lv_as_expr(&lv));
                }
                Expr::new(EK::Sys(name.into(), v), 32, false)
            }
            "$ferror" => {
                // $ferror(fd, str): str is an output
                if args_e.len() != 2 {
                    return err(l, "$ferror needs two arguments");
                }
                let fd = self_det(self.expr(sc, args_e[0])?);
                let (lv, _) = self.lval(sc, args_e[1])?;
                Expr::new(EK::Sys(name.into(), vec![fd, lv_as_expr(&lv)]), 32, true)
            }
            "$countbits" => {
                if args_e.len() < 2 {
                    return err(l, "$countbits needs an expression and at least one control bit");
                }
                Expr::new(EK::Sys(name.into(), a(self)?), 32, true)
            }
            "$isunbounded" => {
                // true for a parameter whose value is $ (IEEE 1800-2017 20.6.3)
                let x = args_e.first().ok_or_else(|| ElabError { loc: l, msg: "$isunbounded needs an argument".into() })?;
                let unb = match &x.k {
                    AK::Dollar => true,
                    AK::Id(n) => self.is_unbounded_param(sc, n),
                    _ => {
                        let e = self.expr(sc, x)?;
                        self.ceval(&e, l)?;
                        false
                    }
                };
                Expr::konst(1, false, V::bool1(unb))
            }
            "$bitstoshortreal" => {
                let x = one(a(self)?)?;
                let mut x = Expr::new(EK::Sys(name.into(), vec![to_width(x, 32)]), 64, true);
                x.real = true;
                x
            }
            "$shortrealtobits" => Expr::new(EK::Sys(name.into(), a(self)?.into_iter().map(to_real).collect()), 32, false),
            "$asin" | "$acos" | "$atan" | "$atan2" | "$hypot" | "$sinh" | "$cosh" | "$tanh" | "$asinh" | "$acosh" | "$atanh" => {
                let v: Vec<Expr> = a(self)?.into_iter().map(to_real).collect();
                let n = if matches!(name, "$atan2" | "$hypot") { 2 } else { 1 };
                if v.len() != n {
                    return err(l, format!("{} needs {} argument{}", name, n, if n == 1 { "" } else { "s" }));
                }
                let mut x = Expr::new(EK::Sys(name.into(), v), 64, true);
                x.real = true;
                x
            }
            "$feof" | "$fgetc" | "$fputc" | "$test$plusargs" | "$system" | "$ftell" | "$fseek" | "$rewind" | "$ungetc" => Expr::new(EK::Sys(name.into(), a(self)?), 32, true),
            "$fread" => {
                // IEEE 1800-2017 21.3.4.4: $fread(integral_var_or_memory, fd [, start [, count]])
                if args.len() < 2 || args[0].is_none() || args[1].is_none() {
                    return err(l, "$fread requires a variable or memory and a file descriptor".to_string());
                }
                if args.len() > 4 {
                    return err(l, format!("$fread takes at most four arguments, found {}", args.len()));
                }
                let mut out = Vec::new();
                for (k, x) in args_e.iter().enumerate() {
                    if k == 0 {
                        // a whole memory or an lvalue
                        if let AK::Id(n) = &x.k {
                            if let Some(Sym::Var(v)) = lookup(sc, n) {
                                if self.d.vars[v as usize].is_array() {
                                    out.push(Expr::new(EK::Var(v), 0, false));
                                    continue;
                                }
                            }
                        }
                        let (lv, t) = self.lval(sc, x)?;
                        if t.kind != VKind::Logic || t.cont.is_some() || t.cls.is_some() {
                            return err(x.loc, "$fread's first argument must be an integral variable or memory".to_string());
                        }
                        out.push(lv_as_expr(&lv));
                    } else {
                        out.push(self_det(self.expr(sc, x)?));
                    }
                }
                Expr::new(EK::Sys(name.into(), out), 32, true)
            }
            "$value$plusargs" | "$fscanf" | "$sscanf" | "$fgets" => {
                // first args are inputs, later ones are outputs: represent outputs as lvalue var ids
                let mut out = Vec::new();
                for (k, x) in args_e.iter().enumerate() {
                    let keep_in = match name {
                        "$value$plusargs" => 1,
                        "$fgets" => 0,
                        _ => 2,
                    };
                    if k < keep_in || (name == "$fgets" && k == 1) {
                        if name == "$fgets" && k == 0 {
                            let (lv, _) = self.lval(sc, x)?;
                            out.push(lv_as_expr(&lv));
                            continue;
                        }
                        out.push(self_det(self.expr(sc, x)?));
                    } else {
                        let (lv, _) = self.lval(sc, x)?;
                        out.push(lv_as_expr(&lv));
                    }
                }
                Expr::new(EK::Sys(name.into(), out), 32, true)
            }
            _ => match crate::vpi::user_sysfunc(name) {
                // a system function registered by a VPI module
                Some((w, sg, real)) => {
                    let mut x = Expr::new(EK::Sys(name.into(), a(self)?), w, sg);
                    x.real = real;
                    x
                }
                None => return err(l, format!("unsupported system function {}", name)),
            },
        })
    }

    /// width, dimensions (unpacked first, then packed), number of unpacked dims
    /// the name of a type as $typename gives it
    fn ty_name(&self, t: &Ty) -> String {
        if let Some(n) = &t.vif {
            return format!("virtual interface {}", n);
        }
        if let Some(ci) = &t.cont {
            let e = self.ty_name(&ci.elem);
            return match &ci.ct.kind {
                CKind::Dyn => format!("{}$[]", e),
                CKind::Queue(_) => format!("{}$[$]", e),
                CKind::Assoc(_) => match &ci.key {
                    Some(k) => format!("{}$[{}]", e, self.ty_name(k)),
                    None => format!("{}$[*]", e),
                },
            };
        }
        if let (Some(c), VKind::Handle) = (t.cls, t.kind) {
            let ce = &self.classes[c as usize];
            let n = ce.decl.as_ref().map(|d| d.name.clone()).unwrap_or_else(|| ce.name.clone());
            let ps = ce.scope.borrow().parent.clone().unwrap_or_else(|| ce.scope.clone());
            return format!("class {}", self.qual_name(&ps, &n));
        }
        match t.kind {
            VKind::Str => return "string".into(),
            VKind::Real => return t.tn.unwrap_or("real").into(),
            VKind::Event => return "event".into(),
            _ => {}
        }
        // a packed array of a named element type: the element name, then the dimensions
        if let Some(el) = &t.elem {
            if el.enm.is_some() || el.strukt.is_some() {
                let ds: String = t.dims.iter().map(|(a, b)| format!("[{}:{}]", a, b)).collect();
                return format!("{}{}", self.ty_name(el), ds);
            }
        }
        if let Some(e) = &t.enm {
            // the constants as sized literals, then the (generated) type name
            let b = self.ty_name(&Ty { enm: None, ..t.clone() });
            let items: Vec<String> = e
                .items
                .iter()
                .map(|(n, v)| {
                    let lit = match crate::eval::to_i64(v, e.w, t.s) {
                        Some(x) => format!("{}'{}d{}", e.w, if t.s { "s" } else { "" }, x),
                        None => format!("{}'b{}", e.w, (0..e.w).rev().map(|i| { let b = val::get_bits(v, e.w, i as i64, 1); if b.has_xz() { 'x' } else if b.lo() == 1 { '1' } else { '0' } }).collect::<String>()),
                    };
                    format!("{}={}", n, lit)
                })
                .collect();
            let base = if b == "int" || b == "bit signed[31:0]" { String::new() } else { format!(" {}", b) };
            return format!("enum{}{{{}}}{}", base, items.join(","), e.name);
        }
        if let Some(si) = &t.strukt {
            let mut out = String::from(if si.union { "union" } else { "struct" });
            if si.tag.is_some() {
                out.push_str(" tagged");
            }
            if si.packed {
                out.push_str(" packed");
            }
            if t.s {
                out.push_str(" signed");
            }
            out.push('{');
            for (n, _, ft) in si.fields.iter() {
                if si.tag.is_some() && ft.w == 0 {
                    out.push_str(&format!("void {};", n));
                    continue;
                }
                out.push_str(&format!("{} {};", self.ty_name(ft), n));
            }
            out.push('}');
            out.push_str(&si.name);
            return out;
        }
        if let (Some(k), true) = (t.tn, t.dims.len() <= 1 && t.elem.is_none()) {
            return match (k, t.s) {
                ("byte" | "shortint" | "int" | "longint" | "integer", false) => format!("{} unsigned", k),
                ("time", true) => format!("{} signed", k),
                _ => k.into(),
            };
        }
        let base = if t.two { "bit" } else { "logic" };
        let sg = if t.s { " signed" } else { "" };
        if t.w == 1 && t.dims.is_empty() {
            return format!("{}{}", base, sg);
        }
        let dims = if t.dims.is_empty() { vec![(t.w as i64 - 1, 0)] } else { t.dims.clone() };
        let ds: String = dims.iter().map(|(a, b)| format!("[{}:{}]", a, b)).collect();
        format!("{}{}{}", base, sg, ds)
    }

    fn type_of_arg(&mut self, sc: &ScopeRef, x: &ast::Expr) -> R<(u32, Vec<(i64, i64)>, usize)> {
        if let Some(id) = self.relaxed_value(sc, x) {
            return self.type_of_arg(sc, &id);
        }
        match &x.k {
            AK::Type(dt) => {
                let t = self.resolve_type(sc, dt)?;
                Ok((t.w, packed_dims_all(&t), 0))
            }
            AK::Id(n) => match lookup(sc, n) {
                Some(Sym::Type(t)) if !t.un.is_empty() && t.cont.is_none() && t.un.iter().all(|u| matches!(u, UD::Fixed(..))) => {
                    // a typedef with unpacked dimensions
                    let mut dims: Vec<(i64, i64)> = t.un.iter().map(|u| if let UD::Fixed(a, b) = u { (*a, *b) } else { (0, 0) }).collect();
                    let nun = dims.len();
                    let n: i64 = dims.iter().map(|d| dim_len(*d)).product();
                    dims.extend(packed_dims_all(&t));
                    Ok((t.w * n as u32, dims, nun))
                }
                Some(Sym::Type(t)) => Ok((t.w, packed_dims_all(&t), 0)),
                Some(Sym::Var(v)) => {
                    let var = &self.d.vars[v as usize];
                    let t = self.var_ty[v as usize].clone();
                    let mut dims = var.udims.clone();
                    let nun = dims.len();
                    dims.extend(packed_dims_all(&t));
                    let total = var.w * var.elems() as u32;
                    Ok((total, dims, nun))
                }
                _ => {
                    let e = self.expr(sc, x)?;
                    Ok((e.w, vec![((e.w - 1) as i64, 0)], 0))
                }
            },
            _ => {
                if let Some((v, mut dims)) = self.ushape(sc, x)? {
                    // a sub-array or slice of an unpacked array
                    let nun = dims.len();
                    let n: i64 = dims.iter().map(|d| dim_len(*d)).product();
                    let t = self.var_ty[v as usize].clone();
                    dims.extend(packed_dims_all(&t));
                    return Ok((self.d.vars[v as usize].w * n as u32, dims, nun));
                }
                let (e, t) = self.select_or_expr(sc, x)?;
                Ok((e.w, packed_dims_all(&t), 0))
            }
        }
    }

    /// the unpacked dimensions left by a select of an unpacked array
    /// variable (a sub-array `a[i]` or a slice `a[i:j]`, `a[i+:w]`), if
    /// it is still an unpacked array
    fn ushape(&mut self, sc: &ScopeRef, x: &ast::Expr) -> R<Option<(VarId, Vec<(i64, i64)>)>> {
        let r = match &x.k {
            AK::Id(_) | AK::Scoped(..) | AK::Member(..) => self.whole_array(sc, x)?.filter(|v| self.var_ty[*v as usize].cont.is_none()).map(|v| (v, self.d.vars[v as usize].udims.clone())),
            AK::Index(b, _) => self.ushape(sc, b)?.map(|(v, d)| (v, d[1..].to_vec())),
            AK::Range(b, i, j) => match self.ushape(sc, b)? {
                Some((v, mut d)) => {
                    d[0] = (self.const_int(sc, i)?, self.const_int(sc, j)?);
                    Some((v, d))
                }
                None => None,
            },
            AK::IdxRange(b, _, w, _) => match self.ushape(sc, b)? {
                Some((v, mut d)) => {
                    let n = self.const_int(sc, w)?;
                    d[0] = if d[0].0 <= d[0].1 { (0, n - 1) } else { (n - 1, 0) };
                    Some((v, d))
                }
                None => None,
            },
            _ => None,
        };
        Ok(r.filter(|(_, d)| !d.is_empty()))
    }

    fn select_or_expr(&mut self, sc: &ScopeRef, x: &ast::Expr) -> R<(Expr, Rc<Ty>)> {
        match &x.k {
            AK::Id(_) | AK::Index(..) | AK::Range(..) | AK::IdxRange(..) | AK::Member(..) | AK::Scoped(..) | AK::TScoped(..) => self.select(sc, x),
            _ => {
                let e = self.expr(sc, x)?;
                let t = self.expr_ty(&e);
                Ok((e, t))
            }
        }
    }

    /// resolve an expression as an instance / generate scope, if it names one
    fn scope_of(&mut self, sc: &ScopeRef, e: &ast::Expr) -> R<Option<ScopeRef>> {
        Ok(match &e.k {
            AK::Id(n) => match lookup(sc, n) {
                Some(Sym::Scope(s)) => Some(s),
                Some(Sym::Func(fe)) => self.static_func_scope(&fe)?,
                // a named block of a procedure: its scope (the block symbol
                // itself names it for `disable`)
                Some(Sym::Block(_)) => self.block_scope_of(sc, n),
                Some(_) => None,
                None => self.tops.get(n).cloned().or_else(|| self.block_scope_of(sc, n)).or_else(|| self.upward_scope(sc, n)),
            },
            AK::Index(b, i) => {
                if let AK::Id(n) = &b.k {
                    if matches!(lookup(sc, n), Some(Sym::Var(_))) {
                        // an element of an array variable
                        return Ok(None);
                    }
                    let k = self.const_int(sc, i)?;
                    let key = format!("{}[{}]", n, k);
                    match lookup(sc, &key) {
                        Some(Sym::Scope(s)) => Some(s),
                        _ => None,
                    }
                } else if let AK::Member(bb, n) = &b.k {
                    // a.g[k]: generate block / instance array element below scope a
                    match self.scope_of(sc, bb)? {
                        Some(s) => {
                            let k = self.const_int(sc, i)?;
                            let found = s.borrow().tbl.get(&format!("{}[{}]", n, k)).cloned();
                            match found {
                                Some(Sym::Scope(c)) => Some(c),
                                _ => None,
                            }
                        }
                        None => None,
                    }
                } else {
                    None
                }
            }
            AK::Member(b, n) => match self.scope_of(sc, b)? {
                Some(s) => {
                    let found = s.borrow().tbl.get(n).cloned();
                    match found {
                        Some(Sym::Scope(c)) => Some(c),
                        _ => self.path_scopes.get(&hname(&s, n)).cloned(),
                    }
                }
                None => None,
            },
            _ => None,
        })
    }

    /// the scope of the arguments and variables of a static task or
    /// function of a module, interface or package, which can be referenced
    /// hierarchically (IEEE 1800-2017 13.3.1, 23.6)
    fn static_func_scope(&mut self, fe: &Rc<RefCell<FEntry>>) -> R<Option<ScopeRef>> {
        {
            let f = fe.borrow();
            if f.cls.is_some() || f.def.automatic || self.dpi.import_of(&f.def).is_some() {
                return Ok(None);
            }
        }
        self.func_ir(fe)?;
        Ok(fe.borrow().body.clone())
    }

    /// automatic variables cannot be referenced by a hierarchical name
    /// (IEEE 1800-2017 6.21)
    fn no_hier_automatic(&self, sym: &Option<Sym>, f: &str, l: Loc) -> R<()> {
        match sym {
            Some(Sym::Var(v)) if self.d.vars[*v as usize].automatic || self.block_autos.contains(v) => err(l, format!("the automatic variable {} cannot be referenced by a hierarchical name", f)),
            _ => Ok(()),
        }
    }

    /// the scope of the named block `n` of a procedure, seen from `sc`: a
    /// block of `sc` or of a scope enclosing it
    fn block_scope_of(&self, sc: &ScopeRef, n: &str) -> Option<ScopeRef> {
        let mut cur = Some(sc.clone());
        while let Some(s) = cur {
            if let Some(b) = self.path_scopes.get(&hname(&s, n)) {
                return Some(b.clone());
            }
            cur = s.borrow().parent.clone();
        }
        None
    }

    /// a task or function named `n` in an instance enclosing the instance
    /// of `sc` (upward name referencing, IEEE 1800-2017 23.8): searched
    /// after the lexical scopes (the compilation unit included)
    fn upward_func(&self, sc: &ScopeRef, n: &str) -> Option<Sym> {
        let mut root = sc.clone();
        loop {
            let p = root.borrow().parent.clone();
            match p {
                Some(p) => root = p,
                None => break,
            }
        }
        let mut path = root.borrow().path.clone();
        loop {
            // drop the last path component (an instance name, maybe indexed)
            let mut depth = 0;
            let mut cut = None;
            for (k, c) in path.char_indices().rev() {
                match c {
                    ']' => depth += 1,
                    '[' => depth -= 1,
                    '.' if depth == 0 => {
                        cut = Some(k);
                        break;
                    }
                    _ => {}
                }
            }
            path.truncate(cut?);
            if let Some(s) = self.path_scopes.get(&path) {
                if let Some(x) = lookup_func(s, n) {
                    return Some(x);
                }
            }
        }
    }

    fn var_expr(&self, v: VarId) -> (Expr, Rc<Ty>) {
        let var = &self.d.vars[v as usize];
        let mut e = Expr::new(EK::Var(v), var.w, var.signed);
        e.real = var.kind == VKind::Real;
        e.st = var.kind == VKind::Str;
        e.ct = var.ct.clone();
        e.cls = self.var_ty[v as usize].cls;
        (e, self.var_ty[v as usize].clone())
    }

    /// is `n` an interface
    fn ifaces_def(&self, n: &str) -> Option<Rc<Module>> {
        self.modules.get(n).filter(|m| m.kind == UnitKind::Interface).cloned()
    }

    /// the instances of interface `n` a virtual interface access can reach
    fn vif_targets(&mut self, n: &str, l: Loc) -> R<Vec<ScopeRef>> {
        let insts = self.vif_insts.get(n).cloned().unwrap_or_default();
        if insts.is_empty() {
            return err(l, format!("virtual interface access, but interface {} has no instance", n));
        }
        self.vif_used.entry(n.to_string()).or_insert((insts.len(), l));
        Ok(insts)
    }

    /// `vif.f`: the member f of the interface instance selected by the value of `vif`
    fn vif_member(&mut self, vif: Expr, n: &str, f: &str, l: Loc) -> R<(Expr, Rc<Ty>)> {
        let insts = self.vif_targets(n, l)?;
        let mut out: Option<(Expr, Rc<Ty>)> = None;
        for (k, isc) in insts.iter().enumerate().rev() {
            let sym = match f.split_once('.') {
                // a clockvar `cb.a`
                Some((cb, m)) => match isc.borrow().tbl.get(cb) {
                    Some(Sym::Scope(s)) => s.borrow().tbl.get(m).cloned(),
                    _ => None,
                },
                None => isc.borrow().tbl.get(f).cloned(),
            };
            let (e, t) = match sym {
                Some(sym @ (Sym::Var(_) | Sym::Const(..))) => self.sym_value(sym, f, l)?,
                _ => return err(l, format!("{} is not a signal or parameter of interface {}", f, n)),
            };
            out = Some(match out {
                None => (e, t),
                Some((rest, _)) => {
                    let c = Expr::new(EK::Bin(BOp::Eq, Box::new(vif.clone()), Box::new(Expr::konst(32, false, V::from_u64(32, k as u64 + 1)))), 1, false);
                    let (w, sg) = (e.w.max(rest.w), e.s);
                    let mut x = Expr::new(EK::Cond(Box::new(c), Box::new(e.clone()), Box::new(rest)), w, sg);
                    x.real = e.real;
                    x.st = e.st;
                    (x, t)
                }
            });
        }
        Ok(out.unwrap())
    }

    /// `e` as a virtual interface value: (expression, interface)
    fn vif_value(&mut self, sc: &ScopeRef, e: &ast::Expr) -> Option<(Expr, Rc<str>)> {
        // only names, selects and members can be virtual interfaces
        let mut cur = e;
        loop {
            match &cur.k {
                AK::Index(b, _) | AK::Member(b, _) => cur = b,
                AK::Id(_) | AK::Scoped(..) => break,
                _ => return None,
            }
        }
        if !matches!(self.scope_of(sc, e), Ok(None)) || !matches!(self.array_base(sc, e), Ok(None)) {
            return None;
        }
        match self.select(sc, e) {
            Ok((x, t)) => t.vif.clone().map(|n| (x, n)),
            Err(_) => None,
        }
    }

    /// the virtual interface member access `vif.f` at the root of lvalue
    /// `lhs` (or the method `vif.f` of a call): (vif expression, its node, interface)
    fn vif_root<'a>(&mut self, sc: &ScopeRef, lhs: &'a ast::Expr) -> R<Option<(Expr, &'a ast::Expr, Rc<str>)>> {
        let mut cur = lhs;
        loop {
            match &cur.k {
                AK::Index(b, _) | AK::Range(b, ..) | AK::IdxRange(b, ..) => cur = b,
                AK::Member(b, _) => {
                    if let Some((be, n)) = self.vif_value(sc, b) {
                        return Ok(Some((be, cur, n)));
                    }
                    cur = b;
                }
                _ => return Ok(None),
            }
        }
    }

    /// a statement on a virtual interface member, run on the instance selected
    /// at run time: `mk(scope, node)` elaborates the statement with the member
    /// access `node` (vif.f) replaced by the name `$vifm` bound in `scope`
    fn vif_dispatch(&mut self, sc: &ScopeRef, vif: Expr, n: &str, node: &ast::Expr, l: Loc, mk: &mut dyn FnMut(&mut Self, &ScopeRef) -> R<Stmt>) -> R<Stmt> {
        let f = match &node.k {
            AK::Member(_, f) => f.clone(),
            _ => unreachable!(),
        };
        let insts = self.vif_targets(n, l)?;
        let mut out = Stmt::Null;
        for (k, isc) in insts.iter().enumerate().rev() {
            let sym = match isc.borrow().tbl.get(&f).cloned() {
                Some(s) => s,
                None => return err(l, format!("{} is not a member of interface {}", f, n)),
            };
            let bsc = new_scope(Some(sc), &sc.borrow().path.clone());
            // a task / function of the interface: called through its instance
            let sym = match sym {
                Sym::Func(_) => Sym::Scope(isc.clone()),
                s => s,
            };
            bsc.borrow_mut().tbl.insert("$vifm".into(), sym);
            self.in_vif_dispatch += 1;
            let s = mk(self, &bsc);
            self.in_vif_dispatch -= 1;
            let s = s?;
            out = if k + 1 == insts.len() {
                s
            } else {
                let c = Expr::new(EK::Bin(BOp::Eq, Box::new(vif.clone()), Box::new(Expr::konst(32, false, V::from_u64(32, k as u64 + 1)))), 1, false);
                Stmt::If(c, Box::new(s), Box::new(out))
            };
        }
        Ok(out)
    }

    fn sym_value(&mut self, sym: Sym, name: &str, l: Loc) -> R<(Expr, Rc<Ty>)> {
        match sym {
            Sym::Var(v) => {
                if self.d.vars[v as usize].is_array() {
                    return err(l, format!("array {} used without index", name));
                }
                Ok(self.var_expr(v))
            }
            Sym::Const(v, t) => {
                let mut e = Expr::konst(t.w, t.s, v);
                e.real = t.kind == VKind::Real;
                e.st = t.kind == VKind::Str;
                Ok((e, t))
            }
            Sym::Func(_) => {
                // call without parentheses
                let f = ast::mk(AK::Id(name.to_string()), l);
                Err(ElabError { loc: l, msg: format!("CALL:{}", show_name(&f)) })
            }
            Sym::Type(_) => err(l, format!("type {} used as a value", name)),
            Sym::Scope(sc) => {
                // an interface instance as the value of a virtual interface
                let path = sc.borrow().path.clone();
                match self.vif_of_path.get(&path) {
                    Some((n, k)) => {
                        let t = Rc::new(Ty { vif: Some(n.clone()), ..Ty::bits(32, false, true) });
                        Ok((Expr::konst(32, false, V::from_u64(32, *k as u64)), t))
                    }
                    None => err(l, format!("instance {} used as a value", name)),
                }
            }
            Sym::Block(_) => err(l, format!("block {} used as a value", name)),
            Sym::Class(_) | Sym::ClassGen(_) => err(l, format!("class {} used as a value", name)),
            Sym::Prop(..) => err(l, format!("property {} used outside an object context", name)),
            Sym::Cons(_) => err(l, format!("constraint {} used as a value", name)),
            Sym::Let(..) => err(l, format!("let {} used as a value with selects", name)),
            Sym::Checker(..) => err(l, format!("checker {} used as a value", name)),
            Sym::Event(..) => err(l, format!("event argument {} used as a value", name)),
        }
    }

    /// selects: returns the expression and its type (for further indexing / member access)
    fn select(&mut self, sc: &ScopeRef, e: &ast::Expr) -> R<(Expr, Rc<Ty>)> {
        let (mut x, t) = self.select_in(sc, e)?;
        // a string member of a struct, element of an array of strings ...
        if t.kind == VKind::Str && t.dims.is_empty() && t.elem.is_none() && x.w == STR_W && !x.real && x.ct.is_none() {
            x.st = true;
        }
        Ok((x, t))
    }

    fn select_in(&mut self, sc: &ScopeRef, e: &ast::Expr) -> R<(Expr, Rc<Ty>)> {
        let l = e.loc;
        match &e.k {
            AK::Id(name) => match lookup(sc, name) {
                Some(Sym::Func(_)) => {
                    let ex = self.call_expr(sc, e, &[], l)?;
                    let t = self.expr_ty(&ex);
                    Ok((ex, t))
                }
                Some(Sym::Prop(idx, t)) => {
                    let this = self.this_for(sc, name, l)?;
                    Ok((prop_expr(this, idx, &t), t))
                }
                Some(sym) => self.sym_value(sym, name, l),
                None if name == ast::DEFAULT_ARGS => err(l, "`default` is only allowed as an argument of super.new in a constructor with a default argument"),
                None => err(l, format!("undeclared identifier {}", name)),
            },
            AK::Scoped(p, n) => match self.scoped_lookup(sc, p, n, l)? {
                Some(Sym::Func(_)) => {
                    let ex = self.call_expr(sc, e, &[], l)?;
                    let t = self.expr_ty(&ex);
                    Ok((ex, t))
                }
                Some(sym) => self.sym_value(sym, n, l),
                None => err(l, format!("{}::{} not found", p, n)),
            },
            AK::TScoped(tt, n) => match self.tscoped_lookup(sc, tt, n, l)? {
                Some(Sym::Func(_)) => {
                    let ex = self.call_expr(sc, e, &[], l)?;
                    let t = self.expr_ty(&ex);
                    Ok((ex, t))
                }
                Some(sym) => self.sym_value(sym, n, l),
                None => err(l, format!("{} not found", show_name(e))),
            },
            AK::Member(b, f) => {
                if let Some(x) = self.sva_seq_member(sc, b, f, l)? {
                    return Ok((x, Rc::new(Ty::bits(1, false, true))));
                }
                if let Some(x) = self.named_index(sc, b, f) {
                    let t = Rc::new(Ty::bits(x.w, x.s, false));
                    return Ok((x, t));
                }
                if let Some(r) = self.class_member_sel(sc, b, f, l)? {
                    return Ok(r);
                }
                if let Some(s) = self.scope_of(sc, b)? {
                    let sym = s.borrow().tbl.get(f).cloned();
                    self.no_hier_automatic(&sym, f, l)?;
                    match sym {
                        Some(sym) => return self.sym_value(sym, f, l),
                        // a member of the value of a function called without parentheses
                        None if matches!(&b.k, AK::Id(n) if matches!(lookup(sc, n), Some(Sym::Func(_)))) => {}
                        None => return err(l, format!("{} not found in {}", f, s.borrow().path)),
                    }
                }
                if let AK::Id(n) = &b.k {
                    if let Some(Sym::Var(v)) = lookup(sc, &format!("{}.{}", n, f)) {
                        return Ok(self.var_expr(v));
                    }
                }
                if self.whole_array(sc, b)?.is_some() {
                    let ex = self.method_call(sc, b, f, &[], l)?;
                    let t = Rc::new(Ty::bits(ex.w, ex.s, false));
                    return Ok((ex, t));
                }
                if let AK::Member(bb, cbn) = &b.k {
                    // `vif.cb.a`: a clockvar of a clocking block of the interface
                    if let Some((ve, n)) = self.vif_clocking(sc, bb, cbn) {
                        return self.vif_member(ve, &n, &format!("{}.{}", cbn, f), l);
                    }
                }
                let (be, bt) = self.select(sc, b)?;
                if let Some(n) = bt.vif.clone() {
                    return self.vif_member(be, &n, f, l);
                }
                if bt.cont.is_some() {
                    let ex = self.cont_method(sc, be, &bt, f, &[], None, l)?;
                    let t = Rc::new(Ty::bits(ex.w, ex.s, false));
                    return Ok((ex, t));
                }
                if bt.kind == VKind::Event && bt.w == 64 && f == "triggered" {
                    // `e.triggered`: the event object was triggered in the current time step
                    let ex = Expr::new(EK::Sys("$__ev_trig".into(), vec![be]), 1, false);
                    return Ok((ex, Rc::new(Ty::bits(1, false, true))));
                }
                if (bt.enm.is_some() && matches!(f.as_str(), "name" | "next" | "prev" | "first" | "last" | "num")) || (bt.kind == VKind::Str && f == "len") {
                    // a method called without parentheses
                    let ex = self.method_call(sc, b, f, &[], l)?;
                    let t = self.expr_ty(&ex);
                    return Ok((ex, t));
                }
                if bt.strukt.is_none() && bt.elem.is_some() && bt.dims.len() == 1 && matches!(f.as_str(), "sum" | "product" | "and" | "or" | "xor") {
                    // a reduction method, without parentheses, of a fixed-size
                    // array held in a class property or struct member
                    let ex = self.method_call(sc, b, f, &[], l)?;
                    let t = self.expr_ty(&ex);
                    return Ok((ex, t));
                }
                match &bt.strukt {
                    Some(si) if si.tag.is_some() => match si.fields.iter().position(|x| x.0 == *f) {
                        Some(k) => {
                            let x = self.tagged_read(be, si, k, l)?;
                            Ok((x, si.fields[k].2.clone()))
                        }
                        None => err(l, format!("{} is not a member of the tagged union type {}", f, si.name)),
                    },
                    Some(si) => match si.fields.iter().find(|x| x.0 == *f) {
                        Some((_, off, ft)) => {
                            let mut x = Expr::new(EK::Slice { base: Box::new(be), idx: None, mul: 0, c: *off }, ft.w, ft.s);
                            x.real = ft.kind == VKind::Real;
                            // a container member: its handle (see sdyn.rs)
                            x.ct = ft.cont.as_ref().map(|c| c.ct.clone());
                            x.cls = ft.cls;
                            Ok((x, ft.clone()))
                        }
                        None => err(l, format!("no field {}", f)),
                    },
                    None => err(l, format!("{} is not a struct or instance", show_name(b))),
                }
            }
            AK::Index(b, i) => {
                // array element
                if let Some(v) = self.array_base(sc, b)? {
                    return self.array_index(sc, v, b, i, l);
                }
                if matches!(b.k, AK::Id(_) | AK::Member(..)) && !self.vif_of_path.is_empty() {
                    // an element of an array of interface instances (the
                    // value of a virtual interface)
                    if let Ok(Some(s)) = self.scope_of(sc, e) {
                        return self.sym_value(Sym::Scope(s), &show_name(e), l);
                    }
                }
                let (be, bt) = self.select(sc, b)?;
                if bt.cont.is_some() {
                    return self.cont_index(sc, be, &bt, i);
                }
                if bt.kind == VKind::Str && bt.dims.is_empty() {
                    // `s[i]`: the i-th character of a string, counted from the left
                    let ie = self.index_expr(sc, i)?;
                    let ex = Expr::new(EK::Sys("$__str_getc".into(), vec![be, ie]), 8, false);
                    return Ok((ex, Rc::new(Ty::bits(8, false, true))));
                }
                let ie = self.index_expr(sc, i)?;
                let (mul, c, ew, rt) = index_geom(&bt, l)?;
                let mut x = two_state_sel(bt.two, mk_slice(be, ie, mul, c, ew, rt.s));
                // an element of a fixed-size array of reals stored packed
                // (the element of a container)
                x.real = rt.kind == VKind::Real && rt.elem.is_none();
                // an element of a fixed-size array of strings stored packed
                x.st = rt.kind == VKind::Str && rt.elem.is_none();
                Ok((x, rt))
            }
            AK::Range(b, m, ls) => {
                let (be, bt) = self.select(sc, b)?;
                if bt.cont.is_some() {
                    return self.cont_slice(sc, be, &bt, m, ls, l);
                }
                let m = self.const_int(sc, m)?;
                let ls = self.const_int(sc, ls)?;
                let (off, n, rt) = range_geom(&bt, m, ls, l, self.dead_code > 0)?;
                let w = rt.w;
                let _ = n;
                Ok((Expr::new(EK::Slice { base: Box::new(be), idx: None, mul: 0, c: off }, w, false), rt))
            }
            AK::IdxRange(b, st, wd, plus) => {
                let (be, bt) = self.select(sc, b)?;
                let w = self.const_int(sc, wd)?;
                let ie = self.index_expr(sc, st)?;
                let (mul, c, rt) = idxrange_geom(&bt, w, *plus, l)?;
                let rw = rt.w;
                Ok((two_state_sel(bt.two, mk_slice(be, ie, mul, c, rw, false)), rt))
            }
            _ => {
                let x = self.expr(sc, e)?;
                if let AK::MethodCall(b, m, _) = &e.k {
                    if matches!(m.as_str(), "first" | "last") && x.is_const() {
                        // `e.first()` / `e.last()` keep the enum type
                        if let Ok((_, bt)) = self.select(sc, b) {
                            if bt.enm.is_some() {
                                return Ok((x, bt));
                            }
                        }
                    }
                }
                let t = self.expr_ty(&x);
                Ok((x, t))
            }
        }
    }

    /// an elaboration type for an expression known only by its IR type
    fn expr_ty(&mut self, x: &Expr) -> Rc<Ty> {
        match (&x.ct, x.cls) {
            (Some(ct), _) => elab_cont::ty_from_ct(ct),
            (None, Some(c)) => self.class_ty(c),
            _ => {
                // a function call: the declared return type (enum methods ...)
                let ret = match &x.k {
                    EK::Call(f, _) | EK::VCall(f, _, _) => self.d.funcs[*f as usize].ret,
                    EK::Seq(_, e) => return self.expr_ty(e),
                    EK::Sys(n, _) if n == "$__h_proc_status" => {
                        // process::status() returns a process::state
                        let mut t = Ty::bits(x.w, x.s, true);
                        t.enm = Some(elab_class::process_state_enum());
                        return Rc::new(t);
                    }
                    EK::EnumMethod(info, m, _, _) if m.as_str() != "name" => {
                        // `e.next()` / `e.prev()` keep the enum type (for chained methods)
                        let mut t = Ty::bits(x.w, x.s, false);
                        t.enm = Some(info.clone());
                        return Rc::new(t);
                    }
                    _ => None,
                };
                if let Some(r) = ret {
                    let t = self.var_ty[r as usize].clone();
                    if t.w == x.w && t.cont.is_none() && t.un.is_empty() {
                        return t;
                    }
                }
                let mut t = Ty::bits(x.w, x.s, false);
                if x.real {
                    t.kind = VKind::Real;
                }
                if x.st {
                    // (a string literal is taken for a string)
                    t = Ty::bits(STR_W, false, true);
                    t.kind = VKind::Str;
                }
                Rc::new(t)
            }
        }
    }

    /// if `b` (possibly with leading indices) names an unpacked array, return its var
    fn array_base(&mut self, sc: &ScopeRef, b: &ast::Expr) -> R<Option<VarId>> {
        let sym = match &b.k {
            AK::Id(n) => lookup(sc, n),
            AK::Scoped(p, n) => self.scoped_lookup(sc, p, n, b.loc)?,
            AK::TScoped(t, n) => self.tscoped_lookup(sc, t, n, b.loc)?,
            AK::Member(bb, n) => match self.scope_of(sc, bb)? {
                Some(s) => s.borrow().tbl.get(n).cloned(),
                None => self.static_member(sc, bb, n)?,
            },
            AK::Index(bb, _) => {
                // multi-dimensional: a[i][j]
                if let Some(v) = self.array_base(sc, bb)? {
                    let depth = count_index_depth(b);
                    if depth < self.d.vars[v as usize].udims.len() {
                        return Ok(Some(v));
                    }
                }
                None
            }
            _ => None,
        };
        Ok(match sym {
            Some(Sym::Var(v)) if self.d.vars[v as usize].is_array() => Some(v),
            _ => None,
        })
    }

    fn array_index(&mut self, sc: &ScopeRef, v: VarId, b: &ast::Expr, i: &ast::Expr, l: Loc) -> R<(Expr, Rc<Ty>)> {
        // collect all index expressions of a[i0][i1]...
        let mut idx = vec![i.clone()];
        let mut cur = b;
        while let AK::Index(bb, ii) = &cur.k {
            idx.push((**ii).clone());
            cur = bb;
        }
        idx.reverse();
        let nd = self.d.vars[v as usize].udims.len();
        if idx.len() != nd {
            return err(l, format!("array needs {} indices", nd));
        }
        let mut ie = Vec::new();
        for x in &idx {
            ie.push(self.index_expr(sc, x)?);
        }
        let (mut e, t) = self.var_expr(v);
        e.k = EK::Elem(v, ie);
        Ok((e, t))
    }

    // ------------------------------------------------------------ functions and tasks

    fn func_ir(&mut self, fe: &Rc<RefCell<FEntry>>) -> R<FuncId> {
        if let Some(id) = fe.borrow().id {
            return Ok(id);
        }
        let def = fe.borrow().def.clone();
        if self.func_depth >= FUNC_DEPTH_MAX {
            return err(def.loc, format!("{}: too many nested function elaborations (more than {}): a parameterized class specializing itself without end?", def.name, FUNC_DEPTH_MAX));
        }
        let fscope = fe.borrow().scope.clone();
        let fsc = new_scope(Some(&fscope), &hname(&fscope, &def.name));
        let id = self.d.funcs.len() as FuncId;
        let (mcls, mstatic) = (fe.borrow().cls, fe.borrow().is_static);
        let fname = match mcls {
            Some(c) => format!("{}::{}", self.classes[c as usize].name, def.name),
            None => def.name.clone(),
        };
        self.d.funcs.push(Func { name: fname, ret: None, args: vec![], locals: vec![], body: Stmt::Null, is_task: def.is_task, automatic: def.automatic, autos: vec![], refs: vec![], static_refs: vec![], statics: vec![] });
        fe.borrow_mut().id = Some(id);
        fe.borrow_mut().body = Some(fsc.clone());
        if mcls.is_none() && self.dpi.import_of(&def).is_none() {
            self.d.func_scopes.push((fsc.borrow().path.clone(), id));
        }
        let saved_dollar = std::mem::take(&mut self.dollar);
        // a subroutine body sees every import of its scopes
        let saved_cut = IMPORT_CUT.with(|c| std::mem::take(&mut *c.borrow_mut()));
        self.func_depth += 1;
        let r = self.func_ir_inner(&def, &fscope, &fsc, id, mcls, mstatic);
        self.func_depth -= 1;
        IMPORT_CUT.with(|c| *c.borrow_mut() = saved_cut);
        self.dollar = saved_dollar;
        r?;
        Ok(id)
    }

    fn func_ir_inner(&mut self, def: &Rc<ast::Func>, fscope: &ScopeRef, fsc: &ScopeRef, id: FuncId, mcls: Option<u32>, mstatic: bool) -> R<()> {
        if let Some(di) = self.dpi.import_of(def) {
            return self.dpi_import_ir(&di, def, fscope, fsc, id);
        }
        let (fscope, fsc) = (fscope.clone(), fsc.clone());
        // the arguments and locals made below belong to this function, not
        // to the automatic function whose body is being elaborated, if any
        // (this one may be elaborated at its first call, from that body)
        let outer_auto = self.auto_locals.take();
        // a method's first argument is the object handle `this`
        let mut args = Vec::new();
        if let (Some(c), false) = (mcls, mstatic) {
            let t = self.class_ty(c);
            let v = self.make_var(&fsc, "this", &t, vec![], false, def.loc);
            fsc.borrow_mut().tbl.insert("this".into(), Sym::Var(v));
            args.push(("input", v));
        }
        let ret = match &def.rtype {
            Some(t) => {
                let rt = self.resolve_type(&fscope, t)?;
                let v = self.make_var(&fsc, &def.name, &rt, vec![], false, def.loc);
                fsc.borrow_mut().tbl.insert(def.name.clone(), Sym::Var(v));
                fsc.borrow_mut().tbl.insert("$ret".into(), Sym::Var(v));
                Some(v)
            }
            None => None,
        };
        for a in &def.args {
            let (t, ud) = self.decl_type(&fscope, &a.dt, &a.udims, def.loc)?;
            let v = self.make_var(&fsc, &a.name, &t, ud, false, def.loc);
            if a.refk & 3 == 2 {
                // a `const ref` argument is read only (IEEE 1800-2017 13.5.2)
                self.const_vars.insert(v);
            }
            if a.refk > 0 && def.automatic {
                self.d.funcs[id as usize].refs.push(v);
                if a.refk & ast::REF_STATIC != 0 {
                    self.d.funcs[id as usize].static_refs.push(v);
                }
                self.ref_formals.insert(v, a.refk & ast::REF_STATIC != 0);
            }
            self.declare(&fsc, &a.name, Sym::Var(v), def.loc)?;
            args.push((a.dir, v));
        }
        let mut locals = Vec::new();
        let mut statics = Vec::new();
        let mut inits = Vec::new();
        for d in &def.decls {
            if d.kind == DKind::Typedef {
                self.typedef(&fsc, &d.name, &d.dt, &d.udims)?;
                continue;
            }
            if d.kind == DKind::Param {
                self.local_param(&fsc, d)?;
                continue;
            }
            if d.kind == DKind::Import {
                self.local_import(&fsc, d)?;
                continue;
            }
            if let (DKind::Let, Some(ast::Expr { k: AK::LetDef(ld), .. })) = (d.kind, &d.init) {
                self.let_declare(&fsc, ld)?;
                continue;
            }
            let v = self.declare_local(&fsc, d)?;
            if d.is_static || (!def.automatic && !d.automatic) {
                // a static variable: initialized once, before all processes
                // (IEEE 1800-2017 6.21)
                statics.push(v);
                if let Some(e) = &d.init {
                    self.static_local_init(&fsc, v, e, d.loc)?;
                }
                continue;
            }
            if !d.automatic || def.automatic {
                locals.push(v);
            }
            if let Some(e) = &d.init {
                inits.push((v, e.clone(), d.loc));
            }
        }
        {
            let f = &mut self.d.funcs[id as usize];
            f.ret = ret;
            f.args = args.clone();
            f.locals = locals.clone();
            f.statics = statics;
        }
        for v in ret.iter().chain(args.iter().map(|a| &a.1)).chain(locals.iter()) {
            self.d.vars[*v as usize].automatic = def.automatic;
        }
        self.auto_locals = outer_auto;
        let saved_auto = if def.automatic { self.auto_locals.replace(Vec::new()) } else { self.auto_locals.take() };
        let saved_sauto = if def.automatic { self.static_autos.take() } else { self.static_autos.replace(Vec::new()) };
        // the body of a task is a named block (for `disable task`)
        let bid = if def.is_task {
            let b = self.new_block();
            self.task_block.insert(id, b);
            if mcls.is_none() {
                self.block_paths.insert(fsc.borrow().path.clone(), b);
            }
            Some(b)
        } else {
            None
        };
        let in_fork = std::mem::replace(&mut self.in_fork, 0);
        let plain = self.d.funcs[id as usize].refs.iter().copied().filter(|v| self.ref_formals.get(v) == Some(&false)).collect();
        let fork_refs = std::mem::replace(&mut self.fork_refs, plain);
        let r = self.func_body(&fsc, def, inits);
        self.in_fork = in_fork;
        self.fork_refs = fork_refs;
        let extra = std::mem::replace(&mut self.auto_locals, saved_auto).unwrap_or_default();
        let autos = std::mem::replace(&mut self.static_autos, saved_sauto).unwrap_or_default();
        self.d.funcs[id as usize].autos = autos;
        let mut body = Stmt::Block(bid, r?);
        if !def.is_task {
            spawn_forks(&mut body, &mut self.d.fn_forks);
        }
        self.d.funcs[id as usize].locals.extend(extra);
        self.d.funcs[id as usize].body = body;
        Ok(())
    }

    fn func_body(&mut self, fsc: &ScopeRef, def: &ast::Func, inits: Vec<(VarId, ast::Expr, Loc)>) -> R<Vec<Stmt>> {
        let fsc = fsc.clone();
        let mut body = Vec::new();
        for (v, e, l) in inits {
            if let Some(s) = self.array_assign(&fsc, v, &e, false)? {
                body.push(s);
                continue;
            }
            let t = self.var_ty[v as usize].clone();
            let r = self.assign_rhs_ty(&fsc, &t, &e)?;
            body.push(Stmt::Line(l, Box::new(Stmt::Assign(LV::Var(v), r))));
        }
        for s in &def.body {
            body.push(self.stmt_or_skip(&fsc, s)?);
        }
        Ok(body)
    }

    /// `name` qualified with its scope: `$unit::n`, `pkg::n` or `top.inst.n`
    fn qual_name(&self, sc: &ScopeRef, n: &str) -> String {
        let p = sc.borrow().path.clone();
        if p.is_empty() {
            format!("$unit::{}", n)
        } else if self.packages.contains_key(&p) {
            format!("{}::{}", p, n)
        } else {
            format!("{}.{}", p, n)
        }
    }

    /// the generated name of an anonymous enum / struct / union (`e$1`)
    fn anon_name(&mut self, sc: &ScopeRef, k: &str) -> String {
        if self.in_typedef {
            return String::new();
        }
        let p = sc.borrow().path.clone();
        let c = self.anon_ty.entry(format!("{}{}", p, k)).or_insert(0);
        *c += 1;
        let c = *c;
        self.qual_name(sc, &format!("{}${}", k, c))
    }

    fn typedef(&mut self, sc: &ScopeRef, n: &str, dt: &ast::DataType, ud: &[UDim]) -> R<()> {
        self.in_typedef = true;
        let r = self.resolve_type_un(sc, dt);
        self.in_typedef = false;
        let (t, tun) = r?;
        let mut all = self.uds(sc, ud)?;
        all.extend(tun);
        let t = if all.is_empty() { t } else { Rc::new(Ty { un: all, ..(*t).clone() }) };
        // enum / struct / union typedefs are named by their typedef name,
        // qualified with the scope (IEEE 1800-2017 20.6.1)
        let qn = self.qual_name(sc, n);
        let t = match (&t.enm, &t.strukt) {
            (Some(e), _) if t.elem.is_none() => {
                let mut info = (**e).clone();
                info.name = qn;
                Rc::new(Ty { enm: Some(Rc::new(info)), ..(*t).clone() })
            }
            (_, Some(si)) if t.elem.is_none() => {
                let mut info = (**si).clone();
                info.name = qn;
                Rc::new(Ty { strukt: Some(Rc::new(info)), ..(*t).clone() })
            }
            _ => t,
        };
        if ud.is_empty() {
            self.typedef_decls.insert(Rc::as_ptr(&t), (t.clone(), dt.clone(), sc.clone()));
        }
        self.declare(sc, n, Sym::Type(t), dt.loc)
    }

    /// a package import in a block or function
    fn local_import(&mut self, sc: &ScopeRef, d: &ast::Decl) -> R<()> {
        let (p, n) = d.name.split_once("::").unwrap();
        self.import(sc, p, (n != "*").then_some(n), d.loc, None)
    }

    /// a parameter declared in a block or function: a named constant
    fn local_param(&mut self, sc: &ScopeRef, d: &ast::Decl) -> R<()> {
        let explicit = !(matches!(d.dt.kind, TypeKind::Implicit) && d.dt.packed.is_empty() && d.dt.signed.is_none());
        let p = ast::Param { name: d.name.clone(), dt: explicit.then(|| d.dt.clone()), udims: d.udims.clone(), val: d.init.clone(), local: true, is_type: false, type_val: None, type_restrict: None, spec: false, loc: d.loc };
        let s = self.param_value(sc, &p, None)?;
        self.declare(sc, &d.name, s, d.loc)
    }

    fn declare_local(&mut self, sc: &ScopeRef, d: &ast::Decl) -> R<VarId> {
        let (t, ud) = self.decl_type(sc, &d.dt, &d.udims, d.loc)?;
        let v = self.make_var(sc, &d.name, &t, ud, d.kind == DKind::Net, d.loc);
        if let TypeKind::Base(b) = d.dt.kind {
            if d.dt.packed.is_empty() {
                self.base_types.insert(v, b);
            }
        }
        if d.automatic {
            self.d.vars[v as usize].automatic = true;
            if let Some(l) = &mut self.static_autos {
                l.push(v);
            }
        }
        if d.is_const {
            self.const_vars.insert(v);
        }
        if d.is_static {
            // a static variable of an automatic function / block: one copy, kept between calls
            self.d.vars[v as usize].automatic = false;
            if let Some(l) = &mut self.auto_locals {
                l.retain(|x| *x != v);
            }
        }
        self.declare(sc, &d.name, Sym::Var(v), d.loc)?;
        Ok(v)
    }

    /// a statement setting local variable `v` to its initial value (a new
    /// instance of an automatic variable)
    fn reset_local(&mut self, v: VarId, l: Loc) -> Stmt {
        let var = &self.d.vars[v as usize];
        if !var.is_array() && var.ct.is_none() && var.evo.is_empty() && var.kind == VKind::Logic {
            let e = Expr::konst(var.w, var.signed, var.init.clone());
            return Stmt::Line(l, Box::new(Stmt::Assign(LV::Var(v), e)));
        }
        let id = Expr::konst(32, false, V::from_u64(32, v as u64));
        Stmt::Sys("$__init_local".into(), vec![SysArg::E(id)], "".into(), l)
    }

    /// the initializer of a `static` local variable: run once, before all processes
    fn static_local_init(&mut self, sc: &ScopeRef, v: VarId, e: &ast::Expr, l: Loc) -> R<()> {
        let s = match self.array_assign(sc, v, e, false)? {
            Some(s) => s,
            None => {
                let t = self.var_ty[v as usize].clone();
                let r = self.assign_rhs(sc, &LV::Var(v), &t, e)?;
                if pure(&r) {
                    if let Ok(c) = self.eval_const(&r) {
                        self.d.vars[v as usize].init = c;
                        return Ok(());
                    }
                }
                Stmt::Line(l, Box::new(Stmt::Assign(LV::Var(v), r)))
            }
        };
        let name = format!("{}.init", self.d.vars[v as usize].name);
        self.d.static_init.push(self.d.procs.len() as u32);
        self.add_proc(Proc { kind: PK::Initial, body: s, name, loc: l, sens: None, run_at_start: true });
        Ok(())
    }

    // ------------------------------------------------------------ lvalues

    fn lval(&mut self, sc: &ScopeRef, e: &ast::Expr) -> R<(LV, Rc<Ty>)> {
        let l = e.loc;
        match &e.k {
            AK::Id(_) | AK::Scoped(..) | AK::TScoped(..) => {
                let sym = match &e.k {
                    AK::Id(n) => lookup(sc, n),
                    AK::Scoped(p, n) => self.scoped_lookup(sc, p, n, l)?,
                    AK::TScoped(t, n) => self.tscoped_lookup(sc, t, n, l)?,
                    _ => unreachable!(),
                };
                match sym {
                    Some(Sym::Var(v)) => {
                        self.check_not_const(v, l)?;
                        Ok((LV::Var(v), self.var_ty[v as usize].clone()))
                    }
                    Some(Sym::Prop(idx, t)) => {
                        let n = show_name(e);
                        let this = self.this_for(sc, &n, l)?;
                        Ok((LV::Prop(Box::new(this), idx), t))
                    }
                    Some(_) => err(l, format!("{} is not assignable", show_name(e))),
                    None => err(l, format!("undeclared identifier {}", show_name(e))),
                }
            }
            AK::Member(b, f) => {
                if let Some(r) = self.class_member_lv(sc, b, f, l)? {
                    return Ok(r);
                }
                if let Some(s) = self.scope_of(sc, b)? {
                    let sym = s.borrow().tbl.get(f).cloned();
                    self.no_hier_automatic(&sym, f, l)?;
                    return match sym {
                        Some(Sym::Var(v)) => Ok((LV::Var(v), self.var_ty[v as usize].clone())),
                        _ => err(l, format!("{} is not assignable", f)),
                    };
                }
                let (bl, bt) = self.lval(sc, b)?;
                if let Some(si) = elab_tagged::tagged_info(&bt) {
                    let Some(k) = si.fields.iter().position(|x| x.0 == *f) else {
                        return err(l, format!("{} is not a member of the tagged union type {}", f, si.name));
                    };
                    let si = si.clone();
                    self.tagged_write(sc, b, &si, k, l)?;
                    let ft = si.fields[k].2.clone();
                    return Ok((LV::Slice { base: Box::new(bl), idx: None, mul: 0, c: 0, w: ft.w, bw: bt.w }, ft));
                }
                match &bt.strukt {
                    Some(si) => match si.fields.iter().find(|x| x.0 == *f) {
                        Some((_, off, ft)) => Ok((LV::Slice { base: Box::new(bl), idx: None, mul: 0, c: *off, w: ft.w, bw: bt.w }, ft.clone())),
                        None => err(l, format!("no field {}", f)),
                    },
                    None => err(l, "member access on a non-struct"),
                }
            }
            AK::Index(b, i) => {
                if let Some(v) = self.array_base(sc, b)? {
                    let (ex, t) = self.array_index(sc, v, b, i, l)?;
                    if let EK::Elem(v, idx) = ex.k {
                        return Ok((LV::Elem(v, idx), t));
                    }
                    unreachable!()
                }
                let (bl, bt) = self.lval(sc, b)?;
                if bt.cont.is_some() {
                    let (be, _) = self.select(sc, b)?;
                    let (ce, et) = self.cont_index(sc, be, &bt, i)?;
                    if let EK::CIdx(b, k) = ce.k {
                        return Ok((LV::CElem(b, k), et));
                    }
                    unreachable!()
                }
                let ie = self.index_expr(sc, i)?;
                let (mul, c, ew, rt) = index_geom(&bt, l)?;
                Ok((lslice(bl, ie, mul, c, ew, bt.w), rt))
            }
            AK::Range(b, m, ls) => {
                let (bl, bt) = self.lval(sc, b)?;
                if bt.cont.is_some() || bt.cls.is_some() {
                    return err(l, format!("a slice of {} cannot be assigned", show_name(b)));
                }
                let m = self.const_int(sc, m)?;
                let ls = self.const_int(sc, ls)?;
                let (off, _, rt) = range_geom(&bt, m, ls, l, self.dead_code > 0)?;
                Ok((LV::Slice { base: Box::new(bl), idx: None, mul: 0, c: off, w: rt.w, bw: bt.w }, rt))
            }
            AK::IdxRange(b, st, wd, plus) => {
                let (bl, bt) = self.lval(sc, b)?;
                let w = self.const_int(sc, wd)?;
                let ie = self.index_expr(sc, st)?;
                let (mul, c, rt) = idxrange_geom(&bt, w, *plus, l)?;
                Ok((lslice(bl, ie, mul, c, rt.w, bt.w), rt))
            }
            AK::Concat(parts) => {
                let mut ps = Vec::new();
                for p in parts {
                    let (lv, t) = self.lval(sc, p)?;
                    // the items of a concatenation are integral (IEEE 1800-2017 11.4.12)
                    let unpacked = matches!(lv, LV::Var(v) if self.d.vars[v as usize].is_array());
                    if !self.stream_lv && (unpacked || t.cls.is_some() || t.cont.is_some() || t.vif.is_some() || matches!(t.kind, VKind::Str | VKind::Real | VKind::Event)) {
                        return err(p.loc, format!("{} cannot be an item of a concatenation target: it is not of an integral type", show_name(p)));
                    }
                    ps.push((lv, t.w));
                }
                let w: u32 = ps.iter().map(|p| p.1).sum();
                Ok((LV::Concat(ps), Rc::new(Ty::bits(w, false, false))))
            }
            _ => err(l, "invalid assignment target"),
        }
    }

    /// copy of target `x` in which every index expression with side effects
    /// is replaced by a temporary (declared in `bsc`) set by a statement in `pre`
    /// `force`: the right-hand side has side effects, so every index and
    /// class handle of the target is computed first
    fn hoist_indices(&mut self, sc: &ScopeRef, bsc: &ScopeRef, x: &ast::Expr, pre: &mut Vec<Stmt>, force: bool) -> R<ast::Expr> {
        let impure = ast_impure;
        fn dollar(e: &ast::Expr) -> bool {
            match &e.k {
                AK::Dollar => true,
                AK::Binop(_, a, b) => dollar(a) || dollar(b),
                AK::Unop(_, a) => dollar(a),
                AK::Cond(a, b, c) => dollar(a) || dollar(b) || dollar(c),
                _ => false,
            }
        }
        let hoist = |el: &mut Self, i: &ast::Expr, pre: &mut Vec<Stmt>| -> R<ast::Expr> {
            if !(force || impure(i)) || dollar(i) || matches!(i.k, AK::Num(..)) {
                return Ok(i.clone());
            }
            let e = el.expr(sc, i)?;
            if e.ct.is_some() || e.st {
                return Ok(i.clone());
            }
            let e = if e.real { e } else { self_det(e) };
            el.tmp_count += 1;
            let name = format!("$idx{}", el.tmp_count);
            let mut t = Ty::bits(e.w, e.s, false);
            if e.real {
                t.kind = VKind::Real;
            }
            let v = el.make_var(sc, &name, &Rc::new(t), vec![], false, i.loc);
            bsc.borrow_mut().tbl.insert(name.clone(), Sym::Var(v));
            pre.push(Stmt::Assign(LV::Var(v), e));
            Ok(ast::mk(AK::Id(name), i.loc))
        };
        let k = match &x.k {
            AK::Index(b, i) => {
                let b = self.hoist_indices(sc, bsc, b, pre, force)?;
                AK::Index(Box::new(b), Box::new(hoist(self, i, pre)?))
            }
            AK::Range(b, i, j) => {
                let b = self.hoist_indices(sc, bsc, b, pre, force)?;
                AK::Range(Box::new(b), Box::new(hoist(self, i, pre)?), Box::new(hoist(self, j, pre)?))
            }
            AK::IdxRange(b, i, w, up) => {
                let b = self.hoist_indices(sc, bsc, b, pre, force)?;
                AK::IdxRange(Box::new(b), Box::new(hoist(self, i, pre)?), w.clone(), *up)
            }
            AK::Member(b, n) => {
                let b2 = self.hoist_indices(sc, bsc, b, pre, force)?;
                // the handle of a class property: kept in a temporary
                let h = if force || impure(b) {
                    match self.expr(bsc, &b2) {
                        Ok(e) if e.ct.is_none() && !e.st && !e.real && e.cls.is_some() && !matches!(b2.k, AK::Id(ref n) if n == "this" || n == "super") => Some(e),
                        _ => None,
                    }
                } else {
                    None
                };
                match h {
                    Some(e) => {
                        let c = e.cls.unwrap();
                        self.tmp_count += 1;
                        let name = format!("$obj{}", self.tmp_count);
                        let v = self.make_var(sc, &name, &Rc::new(elab_class::handle_ty(c)), vec![], false, b.loc);
                        bsc.borrow_mut().tbl.insert(name.clone(), Sym::Var(v));
                        pre.push(Stmt::Assign(LV::Var(v), e));
                        AK::Member(Box::new(ast::mk(AK::Id(name), b.loc)), n.clone())
                    }
                    None => AK::Member(Box::new(b2), n.clone()),
                }
            }
            AK::Concat(v) => AK::Concat(v.iter().map(|y| self.hoist_indices(sc, bsc, y, pre, force)).collect::<R<_>>()?),
            _ => return Ok(x.clone()),
        };
        Ok(ast::mk(k, x.loc))
    }

    fn lv_two_state(&self, lv: &LV) -> bool {
        match lv {
            LV::Var(v) | LV::Elem(v, _) => self.d.vars[*v as usize].two_state,
            LV::Slice { base, .. } => self.lv_two_state(base),
            LV::Concat(_) => false,
            LV::CElem(b, _) => b.ct.as_ref().map(|c| c.einit == V::zero(c.ew) && !c.ereal).unwrap_or(false),
            LV::Prop(..) => false,
        }
    }

    /// rhs for an assignment to a target of type t
    fn assign_rhs_ty(&mut self, sc: &ScopeRef, t: &Rc<Ty>, rhs: &ast::Expr) -> R<Expr> {
        if t.cls.is_some() {
            return self.class_rhs(sc, t, rhs);
        }
        if t.cont.is_some() {
            return self.cont_rhs(sc, t, rhs);
        }
        // IEEE 1800-2017 8.4, 6.14: null is assigned only to a class handle,
        // chandle, event or virtual interface
        if matches!(rhs.k, AK::Null) && t.vif.is_none() && t.kind != VKind::Event && t.tn != Some("chandle") {
            return err(rhs.loc, "null cannot be assigned to a value of this type (only to a class handle, chandle, event or virtual interface)");
        }
        if let AK::Stream(..) = &rhs.k {
            if t.has_conts() {
                return err(rhs.loc, "streaming into a struct holding a dynamic array, queue or associative array is not supported");
            }
            let r = self.expr(sc, rhs)?;
            if elab_cont::is_cpack(&r) {
                return self.stream_to(r, t, rhs.loc);
            }
            if t.kind == VKind::Logic && r.w < t.w {
                // a stream assigned to a wider target is left-justified
                return Ok(elab_cont::left_justify(r, t.w));
            }
            if t.kind == VKind::Logic && r.w > t.w && t.un.is_empty() {
                // IEEE 1800-2017 11.4.14: the target cannot be narrower than the stream
                return err(rhs.loc, format!("a {}-bit stream assigned to a {}-bit target", r.w, t.w));
            }
        }
        if let AK::Tagged(m, v) = &rhs.k {
            return self.tagged_expr(sc, t, m, v.as_deref(), rhs.loc);
        }
        if let (AK::Cond(c, a, b), Some(_)) = (&rhs.k, elab_tagged::tagged_info(t)) {
            // the operands of ?: get the tagged union type of the target (11.9)
            let (pre, c, asc) = match &c.k {
                AK::CondPred(items) => {
                    let (st, m, bsc) = self.cond_pred(sc, items, rhs.loc)?;
                    (Some(st), m, bsc)
                }
                _ => {
                    let c = self.expr(sc, c)?;
                    (None, if c.real { c } else { self_det(c) }, sc.clone())
                }
            };
            let ta = self.assign_rhs_ty(&asc, t, a)?;
            let tb = self.assign_rhs_ty(sc, t, b)?;
            let x = Expr::new(EK::Cond(Box::new(c), Box::new(to_width(ta, t.w)), Box::new(to_width(tb, t.w))), t.w, false);
            return Ok(match pre {
                Some(st) => self.matches_cond(st, x),
                None => x,
            });
        }
        if let AK::Cond(c, a, b) = &rhs.k {
            // an assignment pattern as an operand of ?: gets the type of the
            // target (10.9: its type comes from the assignment-like context)
            fn pat(e: &ast::Expr) -> bool {
                match &e.k {
                    AK::Pattern(_) => true,
                    AK::Cond(_, a, b) => pat(a) || pat(b),
                    _ => false,
                }
            }
            if (pat(a) || pat(b)) && t.kind == VKind::Logic && t.un.is_empty() && !matches!(c.k, AK::CondPred(_)) {
                let c = self.expr(sc, c)?;
                let c = if c.real { c } else { self_det(c) };
                let ta = self.assign_rhs_ty(sc, t, a)?;
                let tb = self.assign_rhs_ty(sc, t, b)?;
                return Ok(Expr::new(EK::Cond(Box::new(c), Box::new(to_width(ta, t.w)), Box::new(to_width(tb, t.w))), t.w, t.s));
            }
        }
        if let AK::Pattern(items) = &rhs.k {
            if let Some(si) = elab_tagged::tagged_info(t) {
                return err(rhs.loc, format!("an assignment pattern cannot be assigned to the tagged union type {}: use a tagged expression", si.name));
            }
            return self.pattern(sc, t, items, rhs.loc);
        }
        if let Some(info) = &t.enm {
            self.enum_rhs_check(sc, info, rhs)?;
        }
        if let (Some(n), false) = (&t.vif, matches!(rhs.k, AK::Null)) {
            if matches!(rhs.k, AK::Id(_) | AK::Member(..) | AK::Index(..) | AK::Scoped(..)) {
                if let Ok((_, rt)) = self.select(sc, rhs) {
                    if let Some(m) = &rt.vif {
                        if m != n {
                            return err(rhs.loc, format!("{} (interface {}) assigned to a virtual interface of type {}", show_name(rhs), m, n));
                        }
                    }
                }
            }
        }
        if t.kind == VKind::Logic && is_arr(t) && matches!(rhs.k, AK::Id(_) | AK::Member(..) | AK::Index(..) | AK::Scoped(..) | AK::Range(..) | AK::IdxRange(..)) {
            // a fixed-size unpacked array as the element of a container: the
            // elements are stored packed, the first one leftmost
            if let Some(x) = self.pack_region(sc, t, rhs)? {
                return Ok(x);
            }
        }
        let r = self.expr(sc, rhs)?;
        if r.ct.is_some() {
            return err(rhs.loc, "a dynamic array, queue or associative array used as a value");
        }
        if t.kind == VKind::Real {
            return Ok(to_real(r));
        }
        Ok(elab_str::to_target(r, t.kind == VKind::Str, t.w))
    }

    /// the enum type of `e` as far as it is known without elaboration:
    /// Some(None) for a value known not to be of an enum type
    fn ast_enum(&mut self, sc: &ScopeRef, e: &ast::Expr) -> Option<Option<Rc<EnumInfo>>> {
        match &e.k {
            AK::Num(_) | AK::Real(_) | AK::Str(_) => Some(None),
            AK::Binop(op, ..) if matches!(*op, "+" | "-" | "*" | "/" | "%" | "**" | "&" | "|" | "^" | "~^" | "^~" | "<<" | ">>" | "<<<" | ">>>") => Some(None),
            AK::Unop(op, _) if matches!(*op, "-" | "~" | "+") => Some(None),
            AK::Id(_) | AK::Scoped(..) => {
                let sym = match &e.k {
                    AK::Id(n) => lookup(sc, n),
                    AK::Scoped(p, n) => self.scoped_lookup(sc, p, n, e.loc).ok().flatten(),
                    _ => None,
                };
                match sym {
                    Some(Sym::Var(v)) => {
                        let t = &self.var_ty[v as usize];
                        if t.cont.is_some() || t.cls.is_some() || t.vif.is_some() || t.kind != VKind::Logic {
                            return None;
                        }
                        Some(t.enm.clone())
                    }
                    Some(Sym::Const(_, t)) if t.kind == VKind::Logic => Some(t.enm.clone()),
                    _ => None,
                }
            }
            AK::Cond(_, a, b) => match (self.ast_enum(sc, a), self.ast_enum(sc, b)) {
                (Some(Some(x)), Some(Some(y))) if x.items == y.items => Some(Some(x)),
                (Some(None), _) | (_, Some(None)) => Some(None),
                _ => None,
            },
            _ => None,
        }
    }

    /// an output port drives its actual as an assignment does: an enum
    /// actual needs a port of the same enum type (IEEE 1800-2017 6.19.3,
    /// 23.3.3)
    fn output_enum_check(&mut self, sc: &ScopeRef, csc: &ScopeRef, m: &Module, pname: &str, e: &ast::Expr, i: &ast::Inst) -> R<()> {
        let Ok((_, t)) = self.select(sc, e) else { return Ok(()) };
        let Some(info) = t.enm.clone() else { return Ok(()) };
        let dt = m.ports.iter().find(|p| p.name == pname).and_then(|p| p.dt.clone()).or_else(|| {
            m.items.iter().find_map(|it| match it {
                Item::Port(p) if p.name == pname => p.dt.clone(),
                _ => None,
            })
        });
        let Some(dt) = dt else { return Ok(()) };
        if matches!(dt.kind, TypeKind::Implicit) && dt.packed.is_empty() {
            // a port without a type: a net of the actual's width
            return Ok(());
        }
        let Ok(pt) = self.resolve_type(csc, &dt) else { return Ok(()) };
        if pt.enm.as_ref().is_none_or(|x| x.items != info.items) {
            return err(i.loc, format!("output port {} of {} drives the enum {} with a value of another type: a cast is needed", pname, i.iname, show_name(e)));
        }
        Ok(())
    }

    /// a value assigned to an enum variable is of the same enum type
    /// (IEEE 1800-2017 6.19.3)
    fn enum_rhs_check(&mut self, sc: &ScopeRef, info: &Rc<EnumInfo>, rhs: &ast::Expr) -> R<()> {
        match self.ast_enum(sc, rhs) {
            Some(None) => err(rhs.loc, format!("{} is not of the enum type of its target: a cast is needed", value_name(rhs))),
            Some(Some(x)) if x.items != info.items => err(rhs.loc, format!("{} is of another enum type than its target: a cast is needed", value_name(rhs))),
            _ => Ok(()),
        }
    }

    fn assign_rhs(&mut self, sc: &ScopeRef, lv: &LV, t: &Rc<Ty>, rhs: &ast::Expr) -> R<Expr> {
        let r = self.assign_rhs_ty(sc, t, rhs)?;
        if (self.lv_two_state(lv) || t.two) && t.kind == VKind::Logic && t.cls.is_none() && t.cont.is_none() && !r.real {
            let (w, s) = (r.w, r.s);
            return Ok(Expr::new(EK::Sys("$__2state".into(), vec![r]), w, s));
        }
        if mixed_two_state(t) && r.w == t.w && side_effect_free(&r) {
            // a packed struct with two-state and four-state members: x/z
            // written to a two-state member reads back as 0
            return Ok(two_state_members(t, &r, 0));
        }
        Ok(r)
    }

    /// '{...} for a packed struct or packed array type
    fn pattern(&mut self, sc: &ScopeRef, t: &Rc<Ty>, items: &[PatItem], l: Loc) -> R<Expr> {
        if let Some(si) = &t.strukt {
            let mut parts = Vec::new();
            let default = items.iter().find_map(|i| if let PatItem::Default(e) = i { Some(e) } else { None });
            let mut positional: Vec<ast::Expr> = items.iter().filter_map(|i| if let PatItem::Pos(e) = i { Some(e.clone()) } else { None }).collect();
            // '{n{a, b}}: the items repeated n times
            if let [ast::Expr { k: AK::Repl(cnt, inner), .. }] = positional.as_slice() {
                let k = self.const_int(sc, cnt)?;
                if k >= 0 && k as usize * inner.len() == si.fields.len() {
                    positional = (0..k).flat_map(|_| inner.iter().cloned()).collect();
                }
            }
            if !positional.is_empty() && positional.len() != si.fields.len() {
                return err(l, "assignment pattern has the wrong number of elements");
            }
            // type keys `int: v` (a name key that is not a member may name a type)
            let mut typed: Vec<(Rc<Ty>, &ast::Expr)> = Vec::new();
            for it in items {
                match it {
                    PatItem::Keyed(ast::Expr { k: AK::Type(dt), .. }, e) => typed.push((self.resolve_type(sc, dt)?, e)),
                    // IEEE 1800-2017 10.9.2: the keys of a structure pattern
                    // are member names, types and default
                    PatItem::Keyed(k, _) => return err(k.loc, "a structure assignment pattern key must be a member name, a type or default"),
                    PatItem::Named(n, e) if !si.fields.iter().any(|f| f.0 == *n) => match lookup(sc, n) {
                        Some(Sym::Type(tt)) => typed.push((tt, e)),
                        _ => return err(l, format!("no field {}", n)),
                    },
                    _ => {}
                }
            }
            for (k, (name, _, ft)) in si.fields.iter().enumerate() {
                if !positional.is_empty() {
                    parts.push(self.assign_rhs_ty(sc, ft, &positional[k])?);
                    continue;
                }
                let named = items.iter().find_map(|i| if let PatItem::Named(n, e) = i { if n == name { Some(e) } else { None } } else { None });
                let tk = typed.iter().rev().find(|(tt, _)| same_simple_type(tt, ft)).map(|(_, e)| *e);
                let e = match (named, tk, default) {
                    (Some(e), _, _) | (None, Some(e), _) => self.assign_rhs_ty(sc, ft, e)?,
                    (None, None, Some(d)) => {
                        if packed_aggregate(ft) && !matches!(d.k, AK::Pattern(_)) {
                            // a default applies to the members of a nested struct
                            let mut sub: Vec<PatItem> = items.iter().filter(|i| matches!(i, PatItem::Keyed(ast::Expr { k: AK::Type(_), .. }, _))).cloned().collect();
                            sub.push(PatItem::Default(d.clone()));
                            self.pattern(sc, ft, &sub, l)?
                        } else {
                            self.assign_rhs_ty(sc, ft, d)?
                        }
                    }
                    (None, None, None) => return err(l, format!("no value for field {}", name)),
                };
                parts.push(e);
            }
            for (p, (_, _, ft)) in parts.iter_mut().zip(si.fields.iter()) {
                if ft.cont.is_some() {
                    // a container member gets a new container (see sdyn.rs)
                    let x = std::mem::replace(p, Expr::int32(0));
                    *p = elab_sdyn::cbox(x);
                }
            }
            return Ok(Expr::new(EK::Concat(parts), t.w, false));
        }
        if !t.dims.is_empty() {
            let (lft, rgt) = t.dims[0];
            let n = dim_len((lft, rgt)) as usize;
            let et = index_geom(t, l)?.3;
            let default = items.iter().find_map(|i| if let PatItem::Default(e) = i { Some(e) } else { None });
            let positional: Vec<&ast::Expr> = items.iter().filter_map(|i| if let PatItem::Pos(e) = i { Some(e) } else { None }).collect();
            let mut parts = Vec::new();
            if !positional.is_empty() {
                // replication '{n{a, b}}
                if positional.len() == 1 {
                    if let AK::Repl(cnt, inner) = &positional[0].k {
                        let k = self.const_int(sc, cnt)?;
                        if k >= 0 && k as usize * inner.len() == n {
                            for _ in 0..k {
                                for x in inner {
                                    parts.push(self.assign_rhs_ty(sc, &et, x)?);
                                }
                            }
                            return Ok(Expr::new(EK::Concat(parts), t.w, false));
                        }
                    }
                }
                if positional.len() != n {
                    return err(l, "assignment pattern has the wrong number of elements");
                }
                for e in positional {
                    parts.push(self.assign_rhs_ty(sc, &et, e)?);
                }
            } else {
                // index keys: left index first
                let step: i64 = if lft >= rgt { -1 } else { 1 };
                let mut keyed = Vec::new();
                for i in items {
                    if let PatItem::Keyed(k, e) = i {
                        if let Some(n) = Self::var_in(sc, k) {
                            return err(k.loc, format!("an assignment pattern index must be a constant expression ({} is a variable)", n));
                        }
                        keyed.push((self.const_int(sc, k)?, e));
                    }
                }
                for k in 0..n as i64 {
                    let ix = lft + step * k;
                    match keyed.iter().find(|(x, _)| *x == ix).map(|(_, e)| *e) {
                        Some(e) => parts.push(self.assign_rhs_ty(sc, &et, e)?),
                        None => match default {
                            // a default applies to the elements of a nested aggregate
                            Some(d) if packed_aggregate(&et) && !matches!(d.k, AK::Pattern(_)) => parts.push(self.pattern(sc, &et, &[PatItem::Default(d.clone())], l)?),
                            Some(d) => parts.push(self.assign_rhs_ty(sc, &et, d)?),
                            None => return err(l, "incomplete assignment pattern"),
                        },
                    }
                }
            }
            return Ok(Expr::new(EK::Concat(parts), t.w, false));
        }
        // scalar: '{default:x} or '{x}
        match items.first() {
            Some(PatItem::Default(e)) | Some(PatItem::Pos(e)) if items.len() == 1 => self.assign_rhs_ty(sc, t, e),
            _ => err(l, "unsupported assignment pattern"),
        }
    }

    /// the element values (row-major, left index first) of an unpacked
    /// array with dimensions `dims` and element type `et` given by an
    /// assignment pattern or unpacked array concatenation `e`
    fn uarray_elems(&mut self, sc: &ScopeRef, dims: &[(i64, i64)], et: &Rc<Ty>, e: &ast::Expr, out: &mut Vec<Expr>) -> R<()> {
        let Some(&(lft, rgt)) = dims.first() else {
            let x = self.assign_rhs_ty(sc, et, e)?;
            out.push(x);
            return Ok(());
        };
        let rest = &dims[1..];
        let n = dim_len((lft, rgt)) as usize;
        let step: i64 = if lft >= rgt { -1 } else { 1 };
        // a whole array, sub-array or slice of the same shape
        if let Some(rg) = self.array_region(sc, e)? {
            let shape = dims.iter().map(|x| dim_len(*x)).collect::<Vec<_>>();
            if rg.shape() != shape {
                return err(e.loc, "unpacked array of a different shape");
            }
            let sv = rg.v;
            for ix in rg.elems {
                let (mut x, _) = self.var_expr(sv);
                x.k = EK::Elem(sv, ix);
                let x = if et.kind == VKind::Real { to_real(x) } else if et.kind == VKind::Logic && et.cls.is_none() && et.cont.is_none() { to_width(x, et.w) } else { x };
                out.push(x);
            }
            return Ok(());
        }
        if let (AK::Str(st), []) = (&e.k, rest) {
            // a string literal assigned to an unpacked array of bytes (5.9):
            // one character per element from the left, padded with zeros
            // or truncated on the right
            if et.kind != VKind::Logic || et.w != 8 || !et.two || et.cls.is_some() || et.cont.is_some() || et.strukt.is_some() || et.enm.is_some() {
                return err(e.loc, "a string literal can only be assigned to an unpacked array of 8-bit two-state elements (bytes)");
            }
            let bytes = st.as_bytes();
            for k in 0..n {
                let b = bytes.get(k).copied().unwrap_or(0);
                out.push(Expr::konst(8, et.s, V::from_u64(8, b as u64)));
            }
            return Ok(());
        }
        let items: Vec<PatItem> = match &e.k {
            AK::Pattern(items) => items.clone(),
            AK::Concat(xs) => xs.iter().cloned().map(PatItem::Pos).collect(),
            AK::Repl(..) => vec![PatItem::Pos(e.clone())],
            _ => return err(e.loc, "an unpacked array needs an assignment pattern or an array of the same shape"),
        };
        let positional: Vec<&ast::Expr> = items.iter().filter_map(|i| if let PatItem::Pos(x) = i { Some(x) } else { None }).collect();
        if !positional.is_empty() {
            if positional.len() != items.len() {
                return err(e.loc, "an assignment pattern mixes positional and keyed items");
            }
            // '{n{a, b}}: the items repeated n times
            let list: Vec<ast::Expr> = match positional.as_slice() {
                [x] if matches!(x.k, AK::Repl(..)) => {
                    let AK::Repl(cnt, inner) = &x.k else { unreachable!() };
                    if !pure(&self.expr(sc, cnt)?) {
                        return err(cnt.loc, "the replication count of an assignment pattern must be a constant");
                    }
                    let k = self.const_int(sc, cnt)?;
                    if k < 0 || k as usize * inner.len() > n.max(1) * 4 + 16 && k as usize * inner.len() != n {
                        return err(e.loc, format!("array pattern has {} elements, array has {}", k.max(0) as u128 * inner.len() as u128, n));
                    }
                    (0..k).flat_map(|_| inner.iter().cloned()).collect()
                }
                _ => positional.into_iter().cloned().collect(),
            };
            // unpacked array concatenation: an array item supplies its elements
            let mut flat: Vec<ast::Expr> = Vec::new();
            let mut spliced = Vec::new();
            for x in &list {
                if matches!(e.k, AK::Concat(_)) {
                    if let Some(sv) = self.whole_array(sc, x)? {
                        let sd = self.d.vars[sv as usize].udims.clone();
                        if sd.len() == rest.len() + 1 {
                            for k in 0..dim_len(sd[0]) {
                                spliced.push((flat.len(), sv, sd[0].0 + if sd[0].0 <= sd[0].1 { k } else { -k }));
                                flat.push(x.clone());
                            }
                            continue;
                        }
                    }
                }
                flat.push(x.clone());
            }
            if flat.len() != n {
                return err(e.loc, format!("array pattern has {} elements, array has {}", flat.len(), n));
            }
            for (k, x) in flat.iter().enumerate() {
                if let Some((_, sv, i)) = spliced.iter().find(|(p, _, _)| *p == k) {
                    let idx = ast::mk(AK::Index(Box::new(x.clone()), Box::new(ast::mk(AK::Num(crate::parser::parse_number(x.loc, &i.abs().to_string()).unwrap()), x.loc))), x.loc);
                    let idx = if *i < 0 { ast::mk(AK::Index(Box::new(x.clone()), Box::new(ast::mk(AK::Unop("-", Box::new(ast::mk(AK::Num(crate::parser::parse_number(x.loc, &i.abs().to_string()).unwrap()), x.loc))), x.loc))), x.loc) } else { idx };
                    let _ = sv;
                    self.uarray_elems(sc, rest, et, &idx, out)?;
                } else {
                    self.uarray_elems(sc, rest, et, x, out)?;
                }
            }
            return Ok(());
        }
        // keyed items: index keys, type keys, default
        let mut keyed = Vec::new();
        let mut typed = Vec::new();
        let mut default = None;
        for it in &items {
            match it {
                PatItem::Keyed(k, x) => match &k.k {
                    AK::Type(dt) => typed.push((self.resolve_type(sc, dt)?, x.clone())),
                    _ => {
                        // IEEE 1800-2017 10.9.1: an index key is a constant expression
                        if let Some(n) = Self::var_in(sc, k) {
                            return err(k.loc, format!("an assignment pattern index must be a constant expression ({} is a variable)", n));
                        }
                        keyed.push((self.const_int(sc, k)?, x.clone()))
                    }
                },
                PatItem::Named(nm, x) => match lookup(sc, nm) {
                    Some(Sym::Type(t)) => typed.push((t, x.clone())),
                    Some(Sym::Var(_)) => return err(e.loc, format!("an assignment pattern index must be a constant expression ({} is a variable)", nm)),
                    _ => keyed.push((self.const_int(sc, &ast::mk(AK::Id(nm.clone()), e.loc))?, x.clone())),
                },
                PatItem::Default(x) => default = Some(x.clone()),
                PatItem::Pos(_) => {}
            }
        }
        for (ix, _) in &keyed {
            let (lo, hi) = (lft.min(rgt), lft.max(rgt));
            if *ix < lo || *ix > hi {
                return err(e.loc, format!("assignment pattern index {} is outside the array range", ix));
            }
        }
        for k in 0..n as i64 {
            let ix = lft + step * k;
            if let Some((_, x)) = keyed.iter().rev().find(|(i, _)| *i == ix) {
                self.uarray_elems(sc, rest, et, x, out)?;
                continue;
            }
            let tk = if rest.is_empty() { typed.iter().rev().find(|(t, _)| same_simple_type(t, et)).map(|(_, x)| x.clone()) } else { None };
            match tk.or_else(|| default.clone()) {
                Some(x) => self.uarray_fill(sc, rest, et, &x, &typed, out)?,
                None => return err(e.loc, "incomplete assignment pattern"),
            }
        }
        Ok(())
    }

    /// a `default:` value of an array pattern applied to a sub-array
    fn uarray_fill(&mut self, sc: &ScopeRef, dims: &[(i64, i64)], et: &Rc<Ty>, x: &ast::Expr, typed: &[(Rc<Ty>, ast::Expr)], out: &mut Vec<Expr>) -> R<()> {
        if dims.is_empty() {
            let v = match typed.iter().rev().find(|(t, _)| same_simple_type(t, et)) {
                Some((_, tx)) => self.assign_rhs_ty(sc, et, tx)?,
                None => self.assign_rhs_ty(sc, et, x)?,
            };
            out.push(v);
            return Ok(());
        }
        if matches!(x.k, AK::Pattern(_)) {
            return self.uarray_elems(sc, dims, et, x, out);
        }
        for _ in 0..dim_len(dims[0]) {
            self.uarray_fill(sc, &dims[1..], et, x, typed, out)?;
        }
        Ok(())
    }

    /// `assign a = ...` to a whole unpacked array: one continuous
    /// assignment per element
    fn array_cont_assign(&mut self, sc: &ScopeRef, v: VarId, rhs: &ast::Expr, l: Loc, drive: &ast::Drive) -> R<()> {
        let var = self.d.vars[v as usize].clone();
        if var.elems() > 65536 {
            return err(l, "array too large for whole-array assignment");
        }
        let t = self.var_ty[v as usize].clone();
        let mut vals = Vec::new();
        if matches!(rhs.k, AK::Call(..) | AK::MethodCall(..)) && t.kind == VKind::Logic && t.cont.is_none() && t.cls.is_none() {
            // a function returning an array of this shape: its value goes
            // to a temporary, whose parts drive the elements
            let r = self.expr(sc, rhs)?;
            let n = var.elems() as u32;
            if r.ct.is_some() || r.real || r.st || r.w != n * var.w || !is_arr(&self.expr_ty(&r)) {
                return err(rhs.loc, "an unpacked array needs an assignment pattern or an array of the same shape");
            }
            self.tmp_count += 1;
            let tmp = self.make_var(sc, &format!("$atmp{}", self.tmp_count), &Rc::new(Ty::bits(r.w, false, false)), vec![], false, rhs.loc);
            self.cont_assign_drive(sc, LV::Var(tmp), r, l, &ast::Drive::default())?;
            for k in 0..n as usize {
                let (b, _) = self.var_expr(tmp);
                vals.push(Expr::new(EK::Slice { base: Box::new(b), idx: None, mul: 0, c: ((n as usize - 1 - k) as i64) * var.w as i64 }, var.w, var.signed));
            }
        } else {
            self.uarray_elems(sc, &var.udims, &t, rhs, &mut vals)?;
        }
        for (ix, r) in all_indices(&var.udims).into_iter().zip(vals) {
            let lv = LV::Elem(v, ix.iter().map(|i| Expr::int32(*i)).collect());
            let r = if self.lv_two_state(&lv) && t.kind == VKind::Logic && !r.real { Expr::new(EK::Sys("$__2state".into(), vec![r.clone()]), r.w, r.s) } else { r };
            self.cont_assign_drive(sc, lv, r, l, drive)?;
        }
        Ok(())
    }

    /// assignments of values to elements (index lists) of array `v`; all
    /// values are read before any element is written
    fn elem_writes(&mut self, sc: &ScopeRef, v: VarId, lvs: Vec<Vec<Expr>>, vals: Vec<Expr>, nb: bool, l: Loc) -> R<Vec<Stmt>> {
        let simple = vals.iter().all(|x| pure(x) || side_effect_free(x) && !reads_var(x, v));
        let mut stmts = Vec::new();
        let mut writes = Vec::new();
        for (ix, r) in lvs.into_iter().zip(vals) {
            let lv = LV::Elem(v, ix);
            self.proc_write(&lv, l)?;
            let r = if self.lv_two_state(&lv) && !r.real && !r.st && r.ct.is_none() && r.cls.is_none() && !pure(&r) { Expr::new(EK::Sys("$__2state".into(), vec![r.clone()]), r.w, r.s) } else { r };
            if simple || nb || r.ct.is_some() || r.cls.is_some() {
                stmts.push(if nb { Stmt::Nba(lv, r, None) } else { Stmt::Assign(lv, r) });
            } else {
                self.tmp_count += 1;
                let mut tt = Ty::bits(r.w, r.s, false);
                if r.real {
                    tt.kind = VKind::Real;
                } else if r.st {
                    tt.kind = VKind::Str;
                }
                let tmp = self.make_var(sc, &format!("$elem{}", self.tmp_count), &Rc::new(tt), vec![], false, l);
                let (mut te, _) = self.var_expr(tmp);
                te.st = r.st;
                stmts.push(Stmt::Assign(LV::Var(tmp), r));
                writes.push(Stmt::Assign(lv, te));
            }
        }
        stmts.extend(writes);
        Ok(stmts)
    }

    /// assignment to a sub-array or slice of a fixed-size unpacked array
    fn region_assign(&mut self, sc: &ScopeRef, rg: elab_cont::Region, rhs: &ast::Expr, nb: bool) -> R<Stmt> {
        let t = self.var_ty[rg.v as usize].clone();
        let mut vals = Vec::new();
        self.uarray_elems(sc, &rg.dims, &t, rhs, &mut vals)?;
        let stmts = self.elem_writes(sc, rg.v, rg.elems, vals, nb, rhs.loc)?;
        Ok(Stmt::Block(None, stmts))
    }

    /// assignment of an unpacked array pattern or array copy: expanded per element
    fn array_assign(&mut self, sc: &ScopeRef, v: VarId, rhs: &ast::Expr, nb: bool) -> R<Option<Stmt>> {
        let rhs = untyped_pattern(rhs);
        let var = self.d.vars[v as usize].clone();
        if !var.is_array() {
            return Ok(None);
        }
        let t = self.var_ty[v as usize].clone();
        let n = var.elems();
        if n > 65536 {
            return err(rhs.loc, "array too large for whole-array assignment");
        }
        let idxs = all_indices(&var.udims);
        let mut stmts = Vec::new();
        if t.cont.is_none() && var.udims.len() == 1 {
            if let Some((ce, ct)) = self.cont_arg(sc, rhs)? {
                // fixed array = dynamic array / queue: element by element
                let info = ct.cont.clone().unwrap();
                if info.ct.is_assoc() || info.elem.cont.is_some() {
                    return err(rhs.loc, "unsupported whole-array assignment");
                }
                for (k, ix) in idxs.iter().enumerate() {
                    let el = info.ct.elem_expr(EK::CIdx(Box::new(ce.clone()), Box::new(Expr::int32(k as i64))));
                    let r = if t.kind == VKind::Real { to_real(el) } else { to_width(el, var.w) };
                    let lv = LV::Elem(v, ix.iter().map(|i| Expr::int32(*i)).collect());
                    stmts.push(if nb { Stmt::Nba(lv, r, None) } else { Stmt::Assign(lv, r) });
                }
                return Ok(Some(Stmt::Block(None, stmts)));
            }
        }
        let region = matches!(rhs.k, AK::Index(..) | AK::Range(..) | AK::IdxRange(..)) && self.array_region(sc, rhs)?.is_some();
        match &rhs.k {
            // (a sub-array or slice of an unpacked array: element by element)
            _ if region => {
                let mut vals = Vec::new();
                self.uarray_elems(sc, &var.udims, &t, rhs, &mut vals)?;
                let lvs = idxs.iter().map(|ix| ix.iter().map(|i| Expr::int32(*i)).collect()).collect();
                stmts = self.elem_writes(sc, v, lvs, vals, nb, rhs.loc)?;
            }
            AK::Pattern(_) | AK::Concat(_) | AK::Repl(..) | AK::Str(_) => {
                let mut vals = Vec::new();
                self.uarray_elems(sc, &var.udims, &t, rhs, &mut vals)?;
                let lvs = idxs.iter().map(|ix| ix.iter().map(|i| Expr::int32(*i)).collect()).collect();
                stmts = self.elem_writes(sc, v, lvs, vals, nb, rhs.loc)?;
            }
            AK::Id(_) | AK::Member(..) | AK::Scoped(..) => {
                // (also an array named by a package or hierarchical name)
                match self.whole_array(sc, rhs)? {
                    Some(s) if self.d.vars[s as usize].elems() == n => {
                        let sidx = all_indices(&self.d.vars[s as usize].udims.clone());
                        for (ix, sx) in idxs.iter().zip(sidx.iter()) {
                            let (mut e, _) = self.var_expr(s);
                            e.k = EK::Elem(s, sx.iter().map(|i| Expr::int32(*i)).collect());
                            let r = if t.kind == VKind::Real { to_real(e) } else { to_width(e, var.w) };
                            let lv = LV::Elem(v, ix.iter().map(|i| Expr::int32(*i)).collect());
                            stmts.push(if nb { Stmt::Nba(lv, r, None) } else { Stmt::Assign(lv, r) });
                        }
                    }
                    _ => return self.unpack_assign(sc, v, rhs, nb),
                }
            }
            AK::Stream(left, slice, items) => {
                // a stream into a fixed-size array: its bits fill the
                // elements from the left
                let s = self.stream_expr(sc, *left, slice, items, rhs.loc)?;
                return self.fixed_from_bits(sc, v, s, nb, rhs.loc).map(Some);
            }
            _ => return self.unpack_assign(sc, v, rhs, nb),
        }
        Ok(Some(Stmt::Block(None, stmts)))
    }

    /// `a = x` where `x` is a value holding the packed elements of an array
    /// of the shape of `a` (an element of a container of arrays, a function
    /// result): the elements of `x` are evaluated once and distributed
    fn unpack_assign(&mut self, sc: &ScopeRef, v: VarId, rhs: &ast::Expr, nb: bool) -> R<Option<Stmt>> {
        let var = self.d.vars[v as usize].clone();
        let n = var.elems() as u32;
        let t = self.var_ty[v as usize].clone();
        let real = t.kind == VKind::Real;
        if t.cont.is_some() || var.ct.is_some() || !(t.kind == VKind::Logic || real) || t.cls.is_some() {
            return err(rhs.loc, "unsupported whole-array assignment");
        }
        // the leaf element type of a packed value of an array type
        fn leaf(t: &Rc<Ty>) -> Rc<Ty> {
            match &t.elem {
                Some(e) if is_arr(t) => leaf(e),
                _ => t.clone(),
            }
        }
        // only a value of an array type: not a scalar of the same width
        // (of reals for an array of reals)
        let arr_val = match &rhs.k {
            AK::Id(_) | AK::Member(..) | AK::Scoped(..) | AK::Index(..) => matches!(self.select(sc, rhs), Ok((_, rt)) if is_arr(&rt) && (leaf(&rt).kind == VKind::Real) == real),
            AK::Call(..) | AK::MethodCall(..) => !real,
            _ => false,
        };
        let r = if arr_val { self.expr(sc, rhs)? } else { return err(rhs.loc, "unsupported whole-array assignment") };
        if r.ct.is_some() || r.w != n * var.w || r.real || r.st || (n == 1 && matches!(rhs.k, AK::Call(..)) && !is_arr(&self.expr_ty(&r))) {
            return err(rhs.loc, "unsupported whole-array assignment");
        }
        self.tmp_count += 1;
        let tmp = self.make_var(sc, &format!("$atmp{}", self.tmp_count), &Rc::new(Ty::bits(r.w, false, false)), vec![], false, rhs.loc);
        let mut stmts = vec![Stmt::Assign(LV::Var(tmp), r)];
        for (k, ix) in all_indices(&var.udims).into_iter().enumerate() {
            let (b, _) = self.var_expr(tmp);
            let mut part = Expr::new(EK::Slice { base: Box::new(b), idx: None, mul: 0, c: ((n as usize - 1 - k) as i64) * var.w as i64 }, var.w, var.signed);
            part.real = real;
            let lv = LV::Elem(v, ix.iter().map(|i| Expr::int32(*i)).collect());
            self.proc_write(&lv, rhs.loc)?;
            stmts.push(if nb { Stmt::Nba(lv, part, None) } else { Stmt::Assign(lv, part) });
        }
        Ok(Some(Stmt::Block(None, stmts)))
    }

    // ------------------------------------------------------------ statements

    fn new_block(&mut self) -> BlockId {
        self.nblocks += 1;
        self.nblocks
    }

    fn timing(&mut self, sc: &ScopeRef, t: &ast::Timing) -> R<Timing> {
        Ok(match t {
            ast::Timing::Delay(d) => Timing::Delay(self.delay_expr(sc, d)?),
            ast::Timing::Event(ast::EventSpec::Star) => return err(Loc::default(), "@* is only allowed as a statement prefix"),
            ast::Timing::Event(ast::EventSpec::Events(evs)) => Timing::Event(self.ev_terms(sc, evs)?),
            ast::Timing::Repeat(_, ast::EventSpec::Star) => return err(Loc::default(), "@* is only allowed as a statement prefix"),
            ast::Timing::Repeat(n, ast::EventSpec::Events(evs)) => {
                let n = self.expr(sc, n)?;
                let n = if n.real { n } else { self_det(n) };
                Timing::Repeat(n, self.ev_terms(sc, evs)?)
            }
            ast::Timing::Cycle(n) => return err(n.loc, "a cycle delay ##n is only allowed as a statement or in a synchronous drive"),
        })
    }

    fn delay_expr(&mut self, sc: &ScopeRef, d: &ast::Expr) -> R<Expr> {
        let e = self.expr(sc, d)?;
        let e = if e.real { e } else { self_det(e) };
        Ok(self.scale_delay(sc, e))
    }

    /// convert a delay in the scope's time unit into simulation ticks
    /// (rounded to the scope's precision)
    fn scale_delay(&self, sc: &ScopeRef, e: Expr) -> Expr {
        let (u, p) = sc.borrow().ts;
        let (k1, k2) = (u - p, p - self.prec);
        if k1 == 0 && k2 == 0 {
            return e;
        }
        Expr::new(EK::Sys("$__delay".into(), vec![e, Expr::int32(k1 as i64), Expr::int32(k2 as i64)]), 64, false)
    }

    fn ev_terms(&mut self, sc: &ScopeRef, evs: &[(ast::Edge, ast::Expr, Option<ast::Expr>)]) -> R<Vec<EvTerm>> {
        let mut out = Vec::new();
        for (edge, x, iff) in evs {
            if let Some((ev, s)) = self.checker_event(sc, x) {
                let ast::EventSpec::Events(l) = &*ev else { return err(x.loc, "@* as an argument of a checker") };
                let iff = match iff {
                    Some(c) => Some(self_det(self.expr(sc, c)?)),
                    None => None,
                };
                for mut t in self.ev_terms(&s, l)? {
                    if *edge != ast::Edge::Any {
                        if t.edge != Edge::Any || matches!(&t.e.k, EK::Sys(n, _) if n == "$__ev_state") {
                            return err(x.loc, format!("posedge / negedge of the event argument {}", show_name(x)));
                        }
                        t.edge = if *edge == ast::Edge::Pos { Edge::Pos } else { Edge::Neg };
                    }
                    if let Some(c) = &iff {
                        t.iff = Some(match t.iff.take() {
                            Some(a) => Expr::new(EK::Bin(BOp::LAnd, Box::new(a), Box::new(c.clone())), 1, false),
                            None => c.clone(),
                        });
                    }
                    out.push(t);
                }
                continue;
            }
            // @(cb): the clocking block event (IEEE 1800-2017 14.13)
            let cb = match self.clocking_of(sc, x) {
                Some(k) => Some(self.clocking_term(k)),
                None => self.vif_clocking_term(sc, x)?,
            };
            if let Some(t) = cb {
                if *edge != ast::Edge::Any || iff.is_some() {
                    return err(x.loc, format!("posedge / negedge / iff of the clocking block {}", show_name(x)));
                }
                out.push(t);
                continue;
            }
            if let Some(t) = self.sva_seq_event(sc, x)? {
                // @seq: the end point of a named sequence (9.4.2.4)
                out.push(t);
                continue;
            }
            let vife = self.vif_event_term(sc, x)?;
            let e = match vife.map_or_else(|| self.event_expr(sc, x).ok_or(()), Ok) {
                // a member selected by a virtual interface
                Ok(e) if matches!(&e.k, EK::Sys(n, _) if n == "$__vifsel") => {
                    if *edge != ast::Edge::Any && (e.real || e.st || matches!(&e.k, EK::Sys(_, a) if a[1..].iter().any(|x| x.real || x.st || matches!(&x.k, EK::Sys(n, _) if n == "$__ev_state")))) {
                        return err(x.loc, format!("posedge / negedge of {}, which is not integral", show_name(x)));
                    }
                    e
                }
                Ok(h) => {
                    if *edge != ast::Edge::Any {
                        return err(x.loc, format!("posedge / negedge of the named event {}", show_name(x)));
                    }
                    Expr::new(EK::Sys("$__ev_state".into(), vec![h]), 64, false)
                }
                Err(()) => {
                    let e = self.expr(sc, x)?;
                    if *edge != ast::Edge::Any && (e.real || e.st) {
                        return err(x.loc, format!("posedge / negedge of {}, which is not integral", show_name(x)));
                    }
                    self_det(e)
                }
            };
            let iff = match iff {
                Some(c) => Some(self_det(self.expr(sc, c)?)),
                None => None,
            };
            let edge = match edge {
                ast::Edge::Any => Edge::Any,
                ast::Edge::Pos => Edge::Pos,
                ast::Edge::Neg => Edge::Neg,
            };
            out.push(EvTerm { edge, e, iff });
        }
        Ok(out)
    }

    /// the handle of an event if `x` names one (a variable, an element, a
    /// property)
    fn event_expr(&mut self, sc: &ScopeRef, x: &ast::Expr) -> Option<Expr> {
        match &x.k {
            AK::Id(n) if !matches!(lookup(sc, n), Some(Sym::Func(_))) => {}
            AK::Member(..) | AK::Index(..) | AK::Scoped(..) | AK::TScoped(..) => {}
            _ => return None,
        }
        match self.select(sc, x) {
            Ok((e, t)) if t.kind == VKind::Event && t.w == 64 && t.cont.is_none() => Some(e),
            _ => None,
        }
    }

    pub fn stmt(&mut self, sc: &ScopeRef, st: &ast::Stmt) -> R<Stmt> {
        let mark = self.tag_writes.len();
        let s = self.stmt_inner(sc, st);
        if self.tag_writes.len() > mark {
            let s = s?;
            return Ok(self.tag_guard(mark, s, st.loc));
        }
        s
    }

    fn stmt_inner(&mut self, sc: &ScopeRef, st: &ast::Stmt) -> R<Stmt> {
        let l = st.loc;
        let s = match &st.s {
            SK::Block(name, decls, body) => {
                let path = match name {
                    Some(n) => hname(sc, n),
                    None => sc.borrow().path.clone(),
                };
                let bsc = new_scope(Some(sc), &path);
                let bid = match name {
                    Some(n) => {
                        let b = self.new_block();
                        bsc.borrow_mut().tbl.insert(n.clone(), Sym::Block(b));
                        self.block_paths.insert(path.clone(), b);
                        self.path_scopes.entry(path.clone()).or_insert_with(|| bsc.clone());
                        Some(b)
                    }
                    None => None,
                };
                let mut out = Vec::new();
                let mut autos = Vec::new();
                for d in decls {
                    if d.kind == DKind::Typedef {
                        self.typedef(&bsc, &d.name, &d.dt, &d.udims)?;
                        continue;
                    }
                    if d.kind == DKind::Param {
                        self.local_param(&bsc, d)?;
                        continue;
                    }
                    if d.kind == DKind::Import {
                        self.local_import(&bsc, d)?;
                        continue;
                    }
                    if let (DKind::Let, Some(ast::Expr { k: AK::LetDef(ld), .. })) = (d.kind, &d.init) {
                        self.let_declare(&bsc, ld)?;
                        continue;
                    }
                    if let Some(s) = self.cover_local_decl(&bsc, d)? {
                        out.push(s);
                        continue;
                    }
                    let v = self.declare_local(&bsc, d)?;
                    if d.automatic {
                        self.block_autos.insert(v);
                    }
                    if self.d.vars[v as usize].automatic && d.kind != DKind::Net {
                        autos.push(v);
                    }
                    // a variable of a block in a static context is static
                    // unless declared automatic: its initializer runs once
                    // (IEEE 1800-2017 6.21)
                    let is_static = d.is_static || (!d.automatic && self.auto_locals.is_none());
                    if let (Some(e), true) = (&d.init, is_static) {
                        self.static_local_init(&bsc, v, e, d.loc)?;
                        continue;
                    }
                    if d.init.is_none() && self.d.vars[v as usize].automatic && d.kind != DKind::Net {
                        // an automatic variable (declared so, or of an
                        // automatic subroutine) is created afresh on each
                        // entry to its block (IEEE 1800-2017 6.21)
                        out.push(self.reset_local(v, d.loc));
                    }
                    if let Some(e) = &d.init {
                        let t = self.var_ty[v as usize].clone();
                        if let Some(s) = self.array_assign(&bsc, v, e, false)? {
                            out.push(s);
                        } else {
                            let r = self.assign_rhs(&bsc, &LV::Var(v), &t, e)?;
                            out.push(Stmt::Line(d.loc, Box::new(Stmt::Assign(LV::Var(v), r))));
                        }
                    }
                }
                for s in body {
                    out.push(self.stmt_or_skip(&bsc, s)?);
                }
                if !autos.is_empty() && (self.in_fork > 0 || out.iter().any(has_fork)) {
                    // threads forked inside the block keep the instances of
                    // its automatic variables they were forked with, and each
                    // fork branch running it has its own: each entry creates
                    // new ones (IEEE 1800-2017 6.21, 9.3.2)
                    out.insert(0, new_autos(&autos, l));
                }
                Stmt::Block(bid, out)
            }
            SK::Assign(lhs, rhs, nb, delay) => {
                self.lint_width(sc, lhs, rhs, l);
                if let Some(s) = self.clocking_drive(sc, lhs, rhs, *nb, delay, l)? {
                    return Ok(s);
                }
                if let Some((vif, node, n)) = self.vif_root(sc, lhs)? {
                    // assignment to a member of a virtual interface
                    let name = ast::mk(AK::Id("$vifm".into()), node.loc);
                    let lhs2 = replace_node(lhs, node, &name);
                    let st = ast::Stmt { s: SK::Assign(lhs2, rhs.clone(), *nb, delay.clone()), loc: l };
                    let s = self.vif_dispatch(sc, vif, &n, node, l, &mut |el, bsc| el.stmt(bsc, &st))?;
                    return Ok(Stmt::Line(l, Box::new(s)));
                }
                if let AK::Stream(left, slice, items) = &lhs.k {
                    if delay.is_some() {
                        return err(l, "intra-assignment delay with a streaming target");
                    }
                    let s = self.stream_assign(sc, *left, slice, items, rhs, *nb, l)?;
                    return Ok(Stmt::Line(l, Box::new(s)));
                }
                if let (AK::Stream(..), None) = (&rhs.k, delay) {
                    if self.holds_conts(sc, lhs)? {
                        // a stream unpacked into a struct holding containers
                        // (11.4.14, 6.24.3): into its members
                        let s = self.stream_assign(sc, false, &None, std::slice::from_ref(lhs), rhs, *nb, l)?;
                        return Ok(Stmt::Line(l, Box::new(s)));
                    }
                }
                if let (AK::Concat(parts), None) = (&lhs.k, delay) {
                    // a concatenation with characters of strings: assign the
                    // value to a temporary, then each part from its bits
                    let mut has_char = false;
                    for p in parts {
                        if let AK::Index(b, _) = &p.k {
                            if self.array_base(sc, b)?.is_none() {
                                let (_, bt) = self.select_or_expr(sc, b)?;
                                has_char |= bt.kind == VKind::Str && bt.dims.is_empty() && !*nb;
                            }
                        }
                        if !has_char && matches!(p.k, AK::Member(..) | AK::Range(..) | AK::IdxRange(..) | AK::Index(..)) {
                            // a two-state member or select of a four-state variable
                            if let Ok((plv, pt)) = self.lval(sc, p) {
                                has_char |= (pt.two || mixed_two_state(&pt)) && pt.kind == VKind::Logic && !self.lv_two_state(&plv) && !matches!(plv, LV::CElem(..) | LV::Prop(..));
                            }
                        }
                    }
                    if has_char {
                        let mut ws = Vec::new();
                        for p in parts {
                            ws.push(self_det(self.expr(sc, p)?).w);
                        }
                        let total: u32 = ws.iter().sum();
                        let r = to_width(self.expr(sc, rhs)?, total);
                        self.tmp_count += 1;
                        let name = format!("$cat{}", self.tmp_count);
                        let tv = self.make_var(sc, &name, &Rc::new(Ty::bits(total, false, false)), vec![], false, l);
                        let bsc = new_scope(Some(sc), &sc.borrow().path.clone());
                        bsc.borrow_mut().tbl.insert(name.clone(), Sym::Var(tv));
                        let num = |n: u32| ast::mk(AK::Num(crate::parser::parse_number(l, &n.to_string()).unwrap()), l);
                        let mut out = vec![Stmt::Assign(LV::Var(tv), r)];
                        let mut hi = total;
                        for (p, w) in parts.iter().zip(ws) {
                            let sel = ast::mk(AK::Range(Box::new(ast::mk(AK::Id(name.clone()), l)), Box::new(num(hi - 1)), Box::new(num(hi - w))), l);
                            hi -= w;
                            out.push(self.stmt(&bsc, &ast::Stmt { s: SK::Assign(p.clone(), sel, *nb, None), loc: l })?);
                        }
                        return Ok(Stmt::Line(l, Box::new(Stmt::Block(None, out))));
                    }
                }
                if let (AK::Index(b, i), false, None) = (&lhs.k, *nb, delay) {
                    // `s[i] = c` on a string is `s.putc(i, c)`
                    if self.array_base(sc, b)?.is_none() {
                        let (_, bt) = self.select_or_expr(sc, b)?;
                        if bt.kind == VKind::Str && bt.dims.is_empty() {
                            let (lv, _) = self.lval(sc, b)?;
                            let a = vec![self.expr(sc, b)?, self_det(self.expr(sc, i)?), self_det(self.expr(sc, rhs)?)];
                            let mut e = Expr::new(EK::Sys("$__str_putc".into(), a), STR_W, false);
                            e.st = true;
                            return Ok(Stmt::Line(l, Box::new(Stmt::Assign(lv, e))));
                        }
                    }
                }
                if !*nb && delay.is_none() {
                    if let Some(s) = self.cover_assign(sc, lhs, rhs, l)? {
                        return Ok(s);
                    }
                }
                if let AK::Id(n) = &lhs.k {
                    if let Some(Sym::Var(v)) = lookup(sc, n) {
                        if let Some(mut s) = self.array_assign(sc, v, rhs, *nb)? {
                            if let (true, Some(tm)) = (*nb, delay) {
                                // `a <= #d b` of a whole array: each element
                                // update has the intra-assignment timing
                                let tm = self.timing(sc, tm)?;
                                set_nba_timing(&mut s, &tm);
                            }
                            if let (false, Some(tm)) = (*nb, delay) {
                                // `a = #d b` of a whole array: b is evaluated now into a
                                // temporary array, which is assigned to a after the delay
                                let tm = self.timing(sc, tm)?;
                                let t = self.var_ty[v as usize].clone();
                                let udims = self.d.vars[v as usize].udims.clone();
                                self.tmp_count += 1;
                                let tmp = self.make_var(sc, &format!("$atmp{}", self.tmp_count), &t, udims.clone(), false, l);
                                retarget_elems(&mut s, v, tmp);
                                let mut copy = Vec::new();
                                for ix in all_indices(&udims) {
                                    let ixe: Vec<Expr> = ix.iter().map(|i| Expr::int32(*i)).collect();
                                    let (mut e, _) = self.var_expr(tmp);
                                    e.k = EK::Elem(tmp, ixe.clone());
                                    copy.push(Stmt::Assign(LV::Elem(v, ixe), e));
                                }
                                let copy = Stmt::Block(None, copy);
                                let tail = match tm {
                                    Timing::Repeat(n, terms) => vec![
                                        Stmt::Repeat(n, Box::new(Stmt::Timed(Timing::Event(terms), Box::new(Stmt::Null)))),
                                        copy,
                                    ],
                                    tm => vec![Stmt::Timed(tm, Box::new(copy))],
                                };
                                let mut all = vec![s];
                                all.extend(tail);
                                return Ok(Stmt::Line(l, Box::new(Stmt::Block(None, all))));
                            }
                            return Ok(Stmt::Line(l, Box::new(s)));
                        }
                    }
                } else if matches!(lhs.k, AK::Index(..) | AK::Range(..) | AK::IdxRange(..)) && delay.is_none() {
                    // a sub-array or slice of a fixed-size unpacked array
                    if let Some(rg) = self.array_region(sc, lhs)? {
                        let s = self.region_assign(sc, rg, rhs, *nb)?;
                        return Ok(Stmt::Line(l, Box::new(s)));
                    }
                }
                let (lv, t) = self.lval(sc, lhs)?;
                self.proc_write(&lv, l)?;
                let r = self.assign_rhs(sc, &lv, &t, rhs)?;
                // a nonblocking assignment of a whole container: the value is
                // a new container (taken now), whose handle the update stores
                // (see sdyn.rs)
                let r = if t.cont.is_some() && *nb { elab_sdyn::cbox(r) } else { r };
                if *nb {
                    let d = match delay {
                        Some(tm) => Some(self.timing(sc, tm)?),
                        None => None,
                    };
                    Stmt::Nba(lv, r, d)
                } else {
                    match delay {
                        None => Stmt::Assign(lv, r),
                        Some(tm) => {
                            // a = #d b  ->  tmp = b; #d a = tmp
                            self.tmp_count += 1;
                            let tt = if t.cont.is_some() { t.clone() } else { Rc::new(Ty::bits(r.w, r.s, false)) };
                            let tmp = self.make_var(sc, &format!("$tmp{}", self.tmp_count), &tt, vec![], false, l);
                            let tm = self.timing(sc, tm)?;
                            let (te, _) = self.var_expr(tmp);
                            match tm {
                                // a = repeat(n) @(e) b  ->  tmp = b; repeat (n) @(e); a = tmp
                                Timing::Repeat(n, terms) => Stmt::Block(
                                    None,
                                    vec![
                                        Stmt::Assign(LV::Var(tmp), r),
                                        Stmt::Repeat(n, Box::new(Stmt::Timed(Timing::Event(terms), Box::new(Stmt::Null)))),
                                        Stmt::Assign(lv, te),
                                    ],
                                ),
                                tm => Stmt::Block(None, vec![Stmt::Assign(LV::Var(tmp), r), Stmt::Timed(tm, Box::new(Stmt::Assign(lv, te)))]),
                            }
                        }
                    }
                }
            }
            SK::IncDec(lhs, op) => {
                let one = ast::mk(AK::Num(crate::parser::parse_number(l, "1").unwrap()), l);
                return self.stmt(sc, &ast::Stmt { s: SK::OpAssign(lhs.clone(), if *op == "++" { "+" } else { "-" }, one), loc: l });
            }
            SK::OpAssign(lhs, op, rhs) => {
                // the target is evaluated once (IEEE 1800 11.4.1): index
                // expressions with side effects are computed first
                let bsc = new_scope(Some(sc), &sc.borrow().path.clone());
                let mut pre = Vec::new();
                let force = ast_impure(rhs);
                let lhs = self.hoist_indices(sc, &bsc, lhs, &mut pre, force)?;
                let rhs = ast::mk(AK::Binop(op, Box::new(lhs.clone()), Box::new(rhs.clone())), l);
                let s = self.stmt(&bsc, &ast::Stmt { s: SK::Assign(lhs, rhs, false, None), loc: l })?;
                if pre.is_empty() {
                    return Ok(s);
                }
                pre.push(s);
                Stmt::Block(None, pre)
            }
            SK::If(ast::Expr { k: AK::CondPred(items), .. }, t, e) => self.if_matches(sc, items, t, e.as_deref(), l)?,
            SK::CaseMatches(kind, e, items) => self.case_matches(sc, *kind, e, items, l, None)?,
            SK::Qualified(q, s) => self.qualified_stmt(sc, q, s, l)?,
            SK::If(c, t, e) => {
                let c = self.expr(sc, c)?;
                let c = if c.real { c } else { self_det(c) };
                // a branch a constant condition never takes (code for other
                // parameter values) may hold selects that only make sense
                // there (see range_geom)
                let known = if pure(&c) { self.eval_const(&c).ok().map(|v| v.is_true()) } else { None };
                self.dead_code += (known == Some(false)) as u32;
                let t = self.stmt(sc, t);
                self.dead_code -= (known == Some(false)) as u32;
                let t = t?;
                self.dead_code += (known == Some(true)) as u32;
                let e = match e {
                    Some(e) => self.stmt(sc, e),
                    None => Ok(Stmt::Null),
                };
                self.dead_code -= (known == Some(true)) as u32;
                let e = e?;
                Stmt::If(c, Box::new(t), Box::new(e))
            }
            SK::Case(_, ast::Expr { k: AK::Type(dt), .. }, items) => self.type_case(sc, dt, items, l)?,
            SK::Case(kind, e, items) => {
                let te = self.expr(sc, e)?;
                let mut titems = Vec::new();
                let mut w = te.w;
                let mut s = te.s;
                for (labels, body) in items {
                    match labels {
                        None => titems.push((None, body)),
                        Some(ls) => {
                            let mut v = Vec::new();
                            for x in ls {
                                match &x.k {
                                    AK::ValRange(a, b) => {
                                        let a = self.expr(sc, a)?;
                                        let b = self.expr(sc, b)?;
                                        w = w.max(a.w).max(b.w);
                                        s = s && a.s && b.s;
                                        v.push((a, Some(b)));
                                    }
                                    _ => {
                                        let a = self.expr(sc, x)?;
                                        w = w.max(a.w);
                                        s = s && a.s;
                                        v.push((a, None));
                                    }
                                }
                            }
                            titems.push((Some(v), body));
                        }
                    }
                }
                let k = match kind {
                    ast::CaseKind::Case => CaseKind::Case,
                    ast::CaseKind::Casez => CaseKind::Casez,
                    ast::CaseKind::Casex => CaseKind::Casex,
                    ast::CaseKind::Inside => CaseKind::Inside,
                };
                // a string case expression or item: all are compared as
                // strings (equal strings have equal handles)
                let strc = is_str(&te) || titems.iter().any(|(ls, _)| ls.as_ref().is_some_and(|ls| ls.iter().any(|(a, b)| is_str(a) || b.as_ref().is_some_and(is_str))));
                let conv = |e: Expr| if strc { to_string(e) } else { fin(e, w, s) };
                let mut default = Stmt::Null;
                let mut its = Vec::new();
                for (labels, body) in titems {
                    let b = self.stmt(sc, body)?;
                    match labels {
                        None => default = b,
                        Some(ls) => {
                            let ls = ls
                                .into_iter()
                                .map(|(a, b)| match b {
                                    Some(b) => InsideItem::Range(conv(a), conv(b)),
                                    None => InsideItem::Val(conv(a)),
                                })
                                .collect();
                            its.push((ls, b));
                        }
                    }
                }
                Stmt::Case(k, conv(te), its, Box::new(default))
            }
            SK::For(init, c, step, body) => {
                let mut i = Vec::new();
                for x in init {
                    i.push(self.stmt(sc, x)?);
                }
                let c = match c {
                    Some(c) => Some(self_det(self.expr(sc, c)?)),
                    None => None,
                };
                let mut stp = Vec::new();
                for x in step {
                    stp.push(self.stmt(sc, x)?);
                }
                let b = self.stmt(sc, body)?;
                Stmt::For(Box::new(Stmt::Block(None, i)), c, Box::new(Stmt::Block(None, stp)), Box::new(b))
            }
            SK::Foreach(arr, vars, body) => return self.foreach(sc, arr, vars, body, l),
            SK::While(c, b) => Stmt::While(self_det(self.expr(sc, c)?), Box::new(self.stmt(sc, b)?)),
            SK::DoWhile(b, c) => Stmt::DoWhile(Box::new(self.stmt(sc, b)?), self_det(self.expr(sc, c)?)),
            SK::Repeat(c, b) => Stmt::Repeat(self_det(self.expr(sc, c)?), Box::new(self.stmt(sc, b)?)),
            SK::Forever(b) => Stmt::Forever(Box::new(self.stmt(sc, b)?)),
            SK::Timed(ast::Timing::Event(ast::EventSpec::Star), b) => {
                let body = self.stmt(sc, b)?;
                let mut reads = Vec::new();
                stmt_reads(&body, &mut reads, &self.d);
                let mut writes = Vec::new();
                stmt_writes(&body, &mut writes, &self.d);
                // only reads that can see a value from before the block ran: a loop
                // index or temporary assigned before use is left out (as in iverilog),
                // or two blocks sharing a loop index would wake each other forever
                let mut early = Vec::new();
                crate::ir::stmt_reads_before_write(&body, &mut early, &self.d);
                let reads: Vec<Sens> = normalize_sens(reads).into_iter().filter(|s| early.iter().any(|r| r.var == s.var) && !self.is_assert_ctl(s.var)).collect();
                let terms = reads
                    .into_iter()
                    .map(|s| {
                        let (e, _) = self.var_expr(s.var);
                        EvTerm { edge: Edge::Any, e, iff: None }
                    })
                    .collect();
                Stmt::Timed(Timing::Event(terms), Box::new(body))
            }
            SK::Timed(ast::Timing::Cycle(n), b) => {
                let w = self.cycle_delay(sc, n, l)?;
                Stmt::Block(None, vec![w, self.stmt(sc, b)?])
            }
            SK::Timed(t, b) => {
                let t = self.timing(sc, t).map_err(|mut e| {
                    e.loc = l;
                    e
                })?;
                Stmt::Timed(t, Box::new(self.stmt(sc, b)?))
            }
            SK::Wait(c, b) => Stmt::Wait(self_det(self.expr(sc, c)?), Box::new(self.stmt(sc, b)?)),
            SK::WaitFork => Stmt::WaitFork,
            SK::SysTask(name, args) => self.systask(sc, name, args, l)?,
            SK::Call(f, args) => {
                if let AK::Member(b, m) = &f.k {
                    // a task / function of the interface named by a virtual interface
                    if let Some((vif, n)) = self.vif_value(sc, b) {
                        let node = ast::mk(AK::Member(b.clone(), m.clone()), f.loc);
                        let call = ast::mk(AK::Member(Box::new(ast::mk(AK::Id("$vifm".into()), f.loc)), m.clone()), f.loc);
                        let st = ast::Stmt { s: SK::Call(call, args.clone()), loc: l };
                        let s = self.vif_dispatch(sc, vif, &n, &node, l, &mut |el, bsc| el.stmt(bsc, &st))?;
                        return Ok(Stmt::Line(l, Box::new(s)));
                    }
                }
                if let Some(e) = self.special_call(sc, f, args, None, l)? {
                    let s = self.discard(sc, e, l);
                    return Ok(Stmt::Line(l, Box::new(s)));
                }
                if let AK::Member(b, m) = &f.k {
                    let a: Vec<ast::Expr> = args.iter().flatten().cloned().collect();
                    if let Some(r) = self.class_method_call(sc, b, m, &a, true, l)? {
                        return Ok(Stmt::Line(l, Box::new(match r {
                            elab_class::Inv::S(s) => s,
                            elab_class::Inv::E(e) => self.discard(sc, e, l),
                        })));
                    }
                }
                // a void function or a task
                let fe = match self.func_sym(sc, f) {
                    Ok(fe) => fe,
                    Err(e) => {
                        // `obj.m;`: a built-in method called without parentheses
                        if let (AK::Member(b, m), true) = (&f.k, args.is_empty()) {
                            return self.stmt(sc, &ast::Stmt { s: SK::MethodCall((**b).clone(), m.clone(), vec![]), loc: l });
                        }
                        return Err(e);
                    }
                };
                if fe.borrow().cls.is_some() {
                    let s = match self.method_by_name_inv(sc, &fe, f, args, true, l)? {
                        elab_class::Inv::S(s) => s,
                        elab_class::Inv::E(e) => self.discard(sc, e, l),
                    };
                    return Ok(Stmt::Line(l, Box::new(s)));
                }
                let fid = self.func_ir(&fe)?;
                let func = self.d.funcs[fid as usize].clone();
                let mark = self.out_post.len();
                let (ins, outs) = self.bind_args(sc, &fe, &func, args, 0, l)?;
                let post = self.out_post.split_off(mark);
                if !post.is_empty() {
                    let mut b = vec![Stmt::Task(fid, ins, outs)];
                    b.extend(post);
                    Stmt::Block(None, b)
                } else if func.is_task || func.ret.is_none() || !outs.is_empty() {
                    Stmt::Task(fid, ins, outs)
                } else {
                    // function result discarded
                    let ret = func.ret.unwrap();
                    let w = self.d.vars[ret as usize].w;
                    self.tmp_count += 1;
                    let tt = Rc::new(Ty::bits(w, false, false));
                    let tmp = self.make_var(sc, &format!("$void{}", self.tmp_count), &tt, vec![], false, l);
                    Stmt::Assign(LV::Var(tmp), Expr::new(EK::Call(fid, ins), w, false))
                }
            }
            SK::MethodCall(obj, m, args) => {
                // a task / function of the interface named by a virtual interface
                if let Some((vif, n)) = self.vif_value(sc, obj) {
                    let node = ast::mk(AK::Member(Box::new(obj.clone()), m.clone()), l);
                    let call = ast::mk(AK::Member(Box::new(ast::mk(AK::Id("$vifm".into()), l)), m.clone()), l);
                    let st = ast::Stmt { s: SK::Call(call, args.iter().cloned().map(Some).collect()), loc: l };
                    let s = self.vif_dispatch(sc, vif, &n, &node, l, &mut |el, bsc| el.stmt(bsc, &st))?;
                    return Ok(Stmt::Line(l, Box::new(s)));
                }
                if let Some(r) = self.class_method_call(sc, obj, m, args, true, l)? {
                    return Ok(Stmt::Line(l, Box::new(match r {
                        elab_class::Inv::S(s) => s,
                        elab_class::Inv::E(e) => self.discard(sc, e, l),
                    })));
                }
                if let Ok(Some(s)) = self.scope_of(sc, obj) {
                    if let Some(Sym::Func(_)) = s.borrow().tbl.get(m.as_str()) {
                        let f = ast::mk(AK::Member(Box::new(obj.clone()), m.clone()), l);
                        let a: Vec<Option<ast::Expr>> = args.iter().cloned().map(Some).collect();
                        return self.stmt(sc, &ast::Stmt { s: SK::Call(f, a), loc: l });
                    }
                }
                // string methods that set the string: s.itoa(i), s.putc(i, c) ...
                if matches!(m.as_str(), "itoa" | "hextoa" | "octtoa" | "bintoa" | "realtoa" | "putc") {
                    let (_, t) = self.select_or_expr(sc, obj)?;
                    if t.kind == VKind::Str {
                        let fmt = match m.as_str() {
                            "itoa" => "%0d",
                            "hextoa" => "%0h",
                            "octtoa" => "%0o",
                            "bintoa" => "%0b",
                            "realtoa" => "%g",
                            _ => "",
                        };
                        if m == "putc" {
                            let (lv, _) = self.lval(sc, obj)?;
                            let mut a = vec![self.expr(sc, obj)?];
                            for y in args {
                                a.push(self_det(self.expr(sc, y)?));
                            }
                            let mut e = Expr::new(EK::Sys("$__str_putc".into(), a), STR_W, false);
                            e.st = true;
                            return Ok(Stmt::Line(l, Box::new(Stmt::Assign(lv, e))));
                        }
                        let rhs = {
                            let mut a = vec![Some(ast::mk(AK::Str(fmt.into()), l))];
                            a.extend(args.iter().cloned().map(Some));
                            ast::mk(AK::SysCall("$sformatf".into(), a), l)
                        };
                        return self.stmt(sc, &ast::Stmt { s: SK::Assign(obj.clone(), rhs, false, None), loc: l });
                    }
                }
                // value method with discarded result
                let e = self.method_call(sc, obj, m, args, l)?;
                if e.ct.is_some() {
                    return err(l, "container-valued method used as a statement");
                }
                self.tmp_count += 1;
                let tt = Rc::new(Ty::bits(e.w, false, false));
                let tmp = self.make_var(sc, &format!("$void{}", self.tmp_count), &tt, vec![], false, l);
                Stmt::Assign(LV::Var(tmp), e)
            }
            SK::Return(e) => match e {
                None => Stmt::Return(None),
                Some(x) => match lookup(sc, "$ret") {
                    Some(Sym::Var(r)) => {
                        let t = self.var_ty[r as usize].clone();
                        let rhs = self.assign_rhs_ty(sc, &t, x)?;
                        Stmt::Block(None, vec![Stmt::Assign(LV::Var(r), rhs), Stmt::Return(None)])
                    }
                    _ => return err(l, "return with a value outside a function"),
                },
            },
            SK::ExprStmt(e) => {
                let x = self.expr(sc, e)?;
                if x.ct.is_some() {
                    return err(l, "container-valued expression used as a statement");
                }
                self.tmp_count += 1;
                let tt = Rc::new(Ty::bits(x.w, false, false));
                let tmp = self.make_var(sc, &format!("$void{}", self.tmp_count), &tt, vec![], false, l);
                Stmt::Assign(LV::Var(tmp), x)
            }
            SK::Break => Stmt::Break,
            SK::Continue => Stmt::Continue,
            SK::Null => Stmt::Null,
            SK::Fork(kind, name, decls, body) => {
                let bsc = new_scope(Some(sc), &match name {
                    Some(n) => hname(sc, n),
                    None => sc.borrow().path.clone(),
                });
                // a named fork can be disabled: a named block around it
                let bid = match name {
                    Some(n) => {
                        let b = self.new_block();
                        bsc.borrow_mut().tbl.insert(n.clone(), Sym::Block(b));
                        self.block_paths.insert(bsc.borrow().path.clone(), b);
                        self.path_scopes.entry(bsc.borrow().path.clone()).or_insert_with(|| bsc.clone());
                        Some(b)
                    }
                    None => None,
                };
                let mut pre = Vec::new();
                for d in decls {
                    if d.kind == DKind::Typedef {
                        self.typedef(&bsc, &d.name, &d.dt, &d.udims)?;
                        continue;
                    }
                    if d.kind == DKind::Param {
                        self.local_param(&bsc, d)?;
                        continue;
                    }
                    if d.kind == DKind::Import {
                        self.local_import(&bsc, d)?;
                        continue;
                    }
                    if let (DKind::Let, Some(ast::Expr { k: AK::LetDef(ld), .. })) = (d.kind, &d.init) {
                        self.let_declare(&bsc, ld)?;
                        continue;
                    }
                    let v = self.declare_local(&bsc, d)?;
                    if self.d.vars[v as usize].automatic {
                        self.d.vars[v as usize].fork_local = true;
                        // every activation gets its own events (also those
                        // inside structs)
                        let var = &self.d.vars[v as usize];
                        if (var.kind == VKind::Event && var.ct.is_none()) || !var.evo.is_empty() {
                            let id = Expr::konst(32, false, V::from_u64(32, v as u64));
                            pre.push(Stmt::Sys("$__init_local".into(), vec![SysArg::E(id)], "".into(), l));
                        }
                    }
                    if let Some(e) = &d.init {
                        if let Some(s) = self.array_assign(&bsc, v, e, false)? {
                            pre.push(s);
                        } else {
                            let t = self.var_ty[v as usize].clone();
                            let r = self.assign_rhs(&bsc, &LV::Var(v), &t, e)?;
                            pre.push(Stmt::Assign(LV::Var(v), r));
                        }
                    }
                }
                let mut b = Vec::new();
                self.in_fork += 1;
                for s in body {
                    match self.stmt(&bsc, s) {
                        Ok(x) => b.push(x),
                        Err(e) => {
                            self.in_fork -= 1;
                            return Err(e);
                        }
                    }
                }
                self.in_fork -= 1;
                if *kind != "join" && !self.fork_refs.is_empty() {
                    // IEEE 1800-2017 9.3.2: the processes may outlive the actual
                    let used = crate::sim::fork_vars(&b, &self.d);
                    if let Some(v) = self.fork_refs.iter().find(|v| used.contains(v)) {
                        let n = self.d.vars[*v as usize].name.rsplit('.').next().unwrap_or("").to_string();
                        return err(l, format!("the reference argument {} cannot be used in a fork-{} (only a `ref static` argument can)", n, kind));
                    }
                }
                let k = match *kind {
                    "join" => ForkKind::All,
                    "join_any" => ForkKind::Any,
                    _ => ForkKind::None,
                };
                let f = Stmt::Fork(k, b);
                let f = if pre.is_empty() {
                    f
                } else {
                    pre.push(f);
                    Stmt::Block(None, pre)
                };
                match bid {
                    Some(b) => Stmt::Block(Some(b), vec![f]),
                    None => f,
                }
            }
            SK::Force(kind, lhs, rhs) => self.force_stmt(sc, kind, lhs, rhs.as_ref(), l)?,
            SK::Disable(n) => {
                if n == "fork" {
                    Stmt::DisableFork
                } else {
                    let tb = match lookup(sc, n) {
                        Some(Sym::Func(fe)) if fe.borrow().def.is_task => {
                            let f = self.func_ir(&fe)?;
                            self.task_block.get(&f).copied()
                        }
                        _ => None,
                    };
                    if let Some(Sym::Var(_) | Sym::Const(..) | Sym::Type(_) | Sym::Prop(..) | Sym::Class(_) | Sym::ClassGen(_) | Sym::Cons(_)) = lookup(sc, n) {
                        if !n.contains('.') {
                            return err(l, format!("disable {}: not a task or a named block", n));
                        }
                    }
                    // `scope.name` naming an item of an enclosing scope that
                    // is not a block or task (IEEE 1800-2017 9.6.2)
                    if let Some((pre, last)) = n.rsplit_once('.') {
                        let mut s = Some(sc.clone());
                        while let Some(x) = s {
                            let xb = x.borrow();
                            let lp = xb.path.rsplit('.').next().unwrap_or("");
                            if !xb.path.is_empty() && (pre == xb.path || pre == lp) {
                                if let Some(Sym::Var(_) | Sym::Const(..) | Sym::Type(_) | Sym::Class(_) | Sym::ClassGen(_)) = xb.tbl.get(last) {
                                    return err(l, format!("disable {}: not a task or a named block", n));
                                }
                            }
                            s = xb.parent.clone();
                        }
                    }
                    match lookup(sc, n) {
                        Some(Sym::Block(b)) => Stmt::Disable(b),
                        // `disable task`: the task body is a named block
                        _ if tb.is_some() => Stmt::Disable(tb.unwrap()),
                        _ => {
                            // a block elsewhere: a (relative or absolute)
                            // hierarchical name, resolved now or at the end
                            let mut cands = Vec::new();
                            let mut s = Some(sc.clone());
                            while let Some(x) = s {
                                let p = x.borrow().path.clone();
                                if !p.is_empty() && cands.last() != Some(&format!("{}.{}", p, n)) {
                                    cands.push(format!("{}.{}", p, n));
                                }
                                s = x.borrow().parent.clone();
                            }
                            cands.push(n.clone());
                            match cands.iter().find_map(|c| self.block_paths.get(c)) {
                                Some(b) => Stmt::Disable(*b),
                                None => {
                                    let b = self.new_block();
                                    self.pending_disables.push((b, cands, l));
                                    Stmt::Disable(b)
                                }
                            }
                        }
                    }
                }
            }
            SK::Trigger(e, nb, delay) => {
                let (x, t) = self.select(sc, e)?;
                if t.kind != VKind::Event || t.w != 64 || t.cont.is_some() {
                    return err(l, "-> needs an event");
                }
                let d = match delay {
                    Some(d) => Some(self.delay_expr(sc, d)?),
                    None => None,
                };
                Stmt::Trigger(x, *nb, d)
            }
            SK::Checker(c) => self.checker_stmt(sc, c)?,
            SK::ConcAssert(a) if a.kind == "expect" => self.sva_expect(sc, a)?,
            SK::ConcAssert(a) => match self.sva_proc_assert(sc, a) {
                Err(e) if e.msg.contains("not supported") => {
                    self.d.notes.push(format!("line {}: concurrent assertion ignored: {}", e.loc.line, e.msg));
                    Stmt::Null
                }
                r => r?,
            },
            SK::Assert(c, pass, fail, kind, label) => {
                // a deferred assertion: "assert #0" / "assert final"
                let mut kw = kind.split(' ');
                let kind = &kw.next().unwrap_or("assert");
                let deferred = kw.next();
                let c = self_det(self.expr(sc, c)?);
                let pass = match pass {
                    Some(p) => self.stmt(sc, p)?,
                    None => Stmt::Null,
                };
                let fail = match fail {
                    Some(f) => self.stmt(sc, f)?,
                    None => {
                        if *kind == "cover" {
                            Stmt::Null
                        } else {
                            // default action: $error
                            let path = sc.borrow().path.clone();
                            Stmt::Sys("$__assert_fail".into(), vec![], Rc::from(path.as_str()), l)
                        }
                    }
                };
                // the assertion control tasks act on it through its control
                // bits (IEEE 1800-2017 20.12)
                let imm = self.d.sva.imm.len() as u32;
                let ctl = {
                    let saved = self.auto_locals.take();
                    let v = self.make_var(sc, &format!("$actl{}", imm), &Rc::new(Ty::bits(crate::sva::IMM_CTL_W, false, true)), vec![], false, l);
                    self.auto_locals = saved;
                    v
                };
                let on = (1u64 << crate::sva::IMM_ON) | (1 << crate::sva::IMM_PASS) | (1 << crate::sva::IMM_FAIL);
                self.d.vars[ctl as usize].init = V::from_u64(crate::sva::IMM_CTL_W, on);
                let name = match label {
                    // the named block the label creates around the assertion
                    Some(n) if sc.borrow().path.rsplit('.').next() == Some(n.as_str()) => sc.borrow().path.clone(),
                    Some(n) => hname(sc, n),
                    None => hname(sc, &format!("{}@{}", kind, l.line)),
                };
                let atype = match deferred {
                    None => 2,
                    Some("final") => 8,
                    Some(_) => 4,
                };
                let dtype = match *kind {
                    "cover" => 2,
                    "assume" => 4,
                    _ => 1,
                };
                self.d.sva.imm.push(crate::sva::ImmDef { name, atype, dtype, ctl });
                // deferred: the action is put in the deferred assertion report
                // queue and runs when it matures (16.4.1): in the Reactive region
                // (#0) or the Postponed region (final)
                let (pass, fail) = match deferred {
                    Some(dk) => {
                        let path: Rc<str> = Rc::from(sc.borrow().path.as_str());
                        let mut wrap = |st: Stmt| -> Stmt {
                            if matches!(st, Stmt::Null) {
                                return st;
                            }
                            let i = self.d.deferred_actions.len();
                            self.d.deferred_actions.push((dk == "final", st));
                            Stmt::Sys("$__deferred".into(), vec![SysArg::E(Expr::int32(i as i64)), SysArg::E(Expr::int32(imm as i64))], path.clone(), l)
                        };
                        (wrap(pass), wrap(fail))
                    }
                    None => (pass, fail),
                };
                let (cv, _) = self.var_expr(ctl);
                let bit = |b: u32| Expr::new(EK::Slice { base: Box::new(cv.clone()), idx: None, mul: 0, c: b as i64 }, 1, false);
                let gate = |b: u32, st: Stmt| if matches!(st, Stmt::Null) { st } else { Stmt::If(bit(b), Box::new(st), Box::new(Stmt::Null)) };
                let pass = gate(crate::sva::IMM_PASS, pass);
                let fail = gate(crate::sva::IMM_FAIL, fail);
                // cover: pass action only; assert/assume: if (c) pass else fail;
                // not evaluated at all while turned off
                // the expression is true if it is nonzero (an x or z bit
                // with no 1 makes it fail): !!c == 1
                let c = if c.w == 1 && !c.real { c } else { Expr::new(EK::Un(UOp::LNot, Box::new(Expr::new(EK::Un(UOp::LNot, Box::new(c)), 1, false))), 1, false) };
                let tc = Expr::new(EK::Bin(BOp::Eq, Box::new(c), Box::new(Expr::konst(1, false, V::N(1, 0)))), 1, false);
                Stmt::If(bit(crate::sva::IMM_ON), Box::new(Stmt::If(tc, Box::new(pass), Box::new(fail))), Box::new(Stmt::Null))
            }
        };
        Ok(Stmt::Line(l, Box::new(s)))
    }

    fn foreach(&mut self, sc: &ScopeRef, arr: &ast::Expr, vars: &[Option<String>], body: &ast::Stmt, l: Loc) -> R<Stmt> {
        if let Some((be, bt)) = self.cont_arg(sc, arr)? {
            if vars.len() > 1 && vars[1..].iter().any(|v| v.is_some()) {
                // foreach (a[i, j]): nested loops, the inner one over a[i]
                let first = match &vars[0] {
                    Some(n) => n.clone(),
                    None => {
                        self.tmp_count += 1;
                        format!("$fe{}", self.tmp_count)
                    }
                };
                let sub = ast::mk(AK::Index(Box::new(arr.clone()), Box::new(ast::mk(AK::Id(first.clone()), l))), l);
                let inner = ast::Stmt { s: SK::Foreach(sub, vars[1..].to_vec(), Box::new(body.clone())), loc: l };
                return self.cont_foreach(sc, be, &bt, &[Some(first)], &inner, l);
            }
            return self.cont_foreach(sc, be, &bt, vars, body, l);
        }
        // foreach (a[i, j]) over a fixed-size array of containers: the inner
        // loop variables go over the container a[i]
        if let Some(v) = self.array_base(sc, arr)? {
            let nud = self.d.vars[v as usize].udims.len();
            if self.var_ty[v as usize].cont.is_some() && vars.len() > nud && vars[nud..].iter().any(|x| x.is_some()) {
                let mut outer = vars[..nud].to_vec();
                let mut sub = arr.clone();
                for o in outer.iter_mut() {
                    if o.is_none() {
                        self.tmp_count += 1;
                        *o = Some(format!("$fe{}", self.tmp_count));
                    }
                    let n = o.clone().unwrap();
                    sub = ast::mk(AK::Index(Box::new(sub), Box::new(ast::mk(AK::Id(n), l))), l);
                }
                let inner = ast::Stmt { s: SK::Foreach(sub, vars[nud..].to_vec(), Box::new(body.clone())), loc: l };
                return self.foreach(sc, arr, &outer, &inner, l);
            }
        }
        if self.array_base(sc, arr)?.is_none() && vars.len() == 1 {
            // the characters of a string: 0 .. len() - 1
            let (se, st) = self.select(sc, arr)?;
            if st.kind == VKind::Str && st.dims.is_empty() {
                let Some(n) = &vars[0] else { return Ok(Stmt::Null) };
                let bsc = new_scope(Some(sc), &sc.borrow().path.clone());
                let id = self.make_var(&bsc, n, &Rc::new(Ty::bits(32, true, true)), vec![], false, l);
                self.declare(&bsc, n, Sym::Var(id), l)?;
                let b = self.stmt(&bsc, body)?;
                let (ve, _) = self.var_expr(id);
                let len = Expr::new(EK::Sys("$strlen".into(), vec![se]), 32, true);
                let cond = Expr::new(EK::Bin(BOp::Lt, Box::new(ve.clone()), Box::new(len)), 1, false);
                let inc = Expr::new(EK::Bin(BOp::Add, Box::new(ve), Box::new(Expr::int32(1))), 32, true);
                let s = Stmt::For(Box::new(Stmt::Assign(LV::Var(id), Expr::int32(0))), Some(cond), Box::new(Stmt::Assign(LV::Var(id), inc)), Box::new(b));
                return Ok(Stmt::Line(l, Box::new(s)));
            }
        }
        // dimensions: unpacked dims of an array var, then packed dims
        let dims: Vec<(i64, i64)> = match self.array_base(sc, arr)? {
            Some(v) => {
                let mut d = self.d.vars[v as usize].udims.clone();
                d.extend(packed_dims_all(&self.var_ty[v as usize].clone()));
                d
            }
            None => {
                let (_, t) = self.select(sc, arr)?;
                packed_dims_all(&t)
            }
        };
        let bsc = new_scope(Some(sc), &sc.borrow().path.clone());
        let mut loop_vars = Vec::new();
        for (k, v) in vars.iter().enumerate() {
            if let Some(n) = v {
                if k >= dims.len() {
                    return err(l, "foreach has more loop variables than dimensions");
                }
                let t = Rc::new(Ty::bits(32, true, true));
                let id = self.make_var(&bsc, n, &t, vec![], false, l);
                self.declare(&bsc, n, Sym::Var(id), l)?;
                loop_vars.push((id, dims[k]));
            }
        }
        let mut s = self.stmt(&bsc, body)?;
        for (id, (lft, rgt)) in loop_vars.into_iter().rev() {
            let (ve, _) = self.var_expr(id);
            let (op, step) = if lft <= rgt { (BOp::Le, BOp::Add) } else { (BOp::Ge, BOp::Sub) };
            let cond = Expr::new(EK::Bin(op, Box::new(ve.clone()), Box::new(Expr::int32(rgt))), 1, false);
            let inc = Expr::new(EK::Bin(step, Box::new(ve), Box::new(Expr::int32(1))), 32, true);
            s = Stmt::For(
                Box::new(Stmt::Assign(LV::Var(id), Expr::int32(lft))),
                Some(cond),
                Box::new(Stmt::Assign(LV::Var(id), inc)),
                Box::new(s),
            );
        }
        Ok(Stmt::Line(l, Box::new(s)))
    }

    fn systask(&mut self, sc: &ScopeRef, name: &str, args: &[Option<ast::Expr>], l: Loc) -> R<Stmt> {
        if matches!(
            name,
            "$assertoff" | "$asserton" | "$assertkill" | "$assertcontrol" | "$assertpasson" | "$assertpassoff" | "$assertfailon" | "$assertfailoff" | "$assertnonvacuouson" | "$assertvacuousoff"
        ) {
            return self.sva_control_task(sc, name, args, l);
        }
        if let Some(s) = self.cover_systask(sc, name, args, l)? {
            return Ok(s);
        }
        if name == "$stacktrace" {
            let s = ast::mk(AK::Str(self.stack_text(sc, l)), l);
            let f = ast::mk(AK::Str("%s".into()), l);
            return self.systask(sc, "$display", &[Some(f), Some(s)], l);
        }
        if name == "$cast" {
            let e = self.dyncast_expr(sc, args, l)?;
            return Ok(self.discard(sc, e, l));
        }
        if matches!(name, "$sformat" | "$swrite") {
            // $sformat(s, fmt, args...) / $swrite(s, args...): s = $sformatf(...)
            let target = match args.first() {
                Some(Some(t)) => t.clone(),
                _ => return err(l, format!("{} needs an output argument", name)),
            };
            let rhs = ast::mk(AK::SysCall("$sformatf".into(), args[1..].to_vec()), l);
            return self.stmt(sc, &ast::Stmt { s: SK::Assign(target, rhs, false, None), loc: l });
        }
        let mut a = Vec::new();
        for (k, x) in args.iter().enumerate() {
            match x {
                None => a.push(SysArg::Empty),
                Some(x) => {
                    // whole arrays ($readmemh, $writememh, $dumpvars)
                    if let AK::Id(n) = &x.k {
                        match lookup(sc, n) {
                            Some(Sym::Var(v)) if self.d.vars[v as usize].is_array() => {
                                let disp = matches!(name, "$display" | "$write" | "$displayb" | "$displayh" | "$displayo" | "$writeb" | "$writeh" | "$writeo" | "$fdisplay" | "$fwrite" | "$info" | "$warning" | "$error" | "$fatal");
                                if disp {
                                    // a whole unpacked array printed with %p
                                    let e = self.disp_arg(sc, x)?;
                                    a.push(SysArg::E(e));
                                } else {
                                    a.push(SysArg::Arr(v));
                                }
                                continue;
                            }
                            Some(Sym::Scope(s)) => {
                                a.push(SysArg::Scope(s.borrow().path.clone()));
                                continue;
                            }
                            None if self.tops.contains_key(n) || self.modules.contains_key(n) => {
                                a.push(SysArg::Scope(n.clone()));
                                continue;
                            }
                            _ => {}
                        }
                    }
                    // a whole array named hierarchically (`$readmemh(f, top.mem.ram)`)
                    if matches!(x.k, AK::Member(..) | AK::Scoped(..)) && matches!(name, "$readmemh" | "$readmemb" | "$writememh" | "$writememb") {
                        if let Some(v) = self.whole_array(sc, x)? {
                            a.push(SysArg::Arr(v));
                            continue;
                        }
                    }
                    if name.starts_with("$dump") || name == "$printtimescale" || name == "$sdf_annotate" {
                        if let Ok(Some(s)) = self.scope_of(sc, x) {
                            a.push(SysArg::Scope(s.borrow().path.clone()));
                            continue;
                        }
                        // a path into another top-level module (maybe not
                        // elaborated yet): resolved by name at run time
                        if let (AK::Member(..), "$printtimescale") = (&x.k, name) {
                            let n = show_name(x);
                            let first = n.split(['.', '[']).next().unwrap_or("");
                            if self.tops.contains_key(first) && lookup(sc, first).is_none() {
                                a.push(SysArg::Scope(n));
                                continue;
                            }
                        }
                    }
                    if name == "$fscanf" || name == "$sscanf" || name == "$value$plusargs" {
                        if k >= 2 || (k == 1 && name == "$value$plusargs") {
                            let (lv, _) = self.lval(sc, x)?;
                            a.push(SysArg::E(lv_as_expr(&lv)));
                            continue;
                        }
                    }
                    a.push(SysArg::E(self.disp_arg(sc, x)?));
                }
            }
        }
        let path = sc.borrow().path.clone();
        Ok(Stmt::Sys(name.to_string(), a, Rc::from(path.as_str()), l))
    }

    // ------------------------------------------------------------ module items

    /// items a program block may not contain (IEEE 1800-2017 §24.3)
    fn program_check(&self, items: &[Item]) -> R<()> {
        for it in items {
            match it {
                Item::Always(_, b) => return err(b.loc, "always procedures are not allowed in a program"),
                Item::Inst(i) => {
                    if self.modules.get(&i.mname).map_or(false, |m| m.kind != UnitKind::Primitive) {
                        return err(i.loc, format!("a program cannot instantiate {}", i.mname));
                    }
                }
                Item::GenFor(g) => self.program_check(&g.items)?,
                Item::GenIf(_, a, b) => {
                    self.program_check(&a.items)?;
                    if let Some(b) = b {
                        self.program_check(&b.items)?;
                    }
                }
                Item::GenCase(_, l) => {
                    for (_, b) in l {
                        self.program_check(&b.items)?;
                    }
                }
                Item::GenBlock(b) => self.program_check(&b.items)?,
                _ => {}
            }
        }
        Ok(())
    }

    /// a member of a virtual interface cannot be used in a continuous
    /// assignment (IEEE 1800-2017 25.9)
    fn no_vif_member(&mut self, sc: &ScopeRef, x: &ast::Expr) -> R<()> {
        if self.vif_of_path.is_empty() {
            return Ok(());
        }
        let mut bad = None;
        elab_sva::map_ast(x, &mut |e| {
            if bad.is_none() && matches!(e.k, AK::Member(..)) && self.vif_root(sc, e)?.is_some() {
                bad = Some(e.clone());
            }
            Ok(None)
        })?;
        match bad {
            Some(e) => err(e.loc, format!("{}: a member of a virtual interface cannot be used in a continuous assignment", show_name(&e))),
            None => Ok(()),
        }
    }

    /// the deferred initializers of virtual interfaces of scope `sc` (all: None)
    fn vif_inits_of(&mut self, sc: Option<&ScopeRef>) -> R<()> {
        let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.vif_inits).into_iter().partition(|x| sc.map_or(true, |s| Rc::ptr_eq(s, &x.0)));
        self.vif_inits = rest;
        for (sc, v, e, l) in mine {
            let t = self.var_ty[v as usize].clone();
            let r = self.assign_rhs(&sc, &LV::Var(v), &t, &e)?;
            if let Some(c) = if pure(&r) { self.eval_const(&r).ok() } else { None } {
                self.d.vars[v as usize].init = c;
                continue;
            }
            let name = format!("{}.init", self.d.vars[v as usize].name);
            self.d.static_init.push(self.d.procs.len() as u32);
            self.add_proc(Proc { kind: PK::Initial, body: Stmt::Assign(LV::Var(v), r), name, loc: l, sens: None, run_at_start: true });
        }
        Ok(())
    }

    fn add_proc(&mut self, p: Proc) {
        self.d.procs.push(p);
    }

    fn param_value(&mut self, sc: &ScopeRef, p: &ast::Param, ov: Option<&OverrideVal>) -> R<Sym> {
        if p.is_type {
            let t = match ov {
                Some(OverrideVal::Type(t)) => t.clone(),
                Some(OverrideVal::Val(..) | OverrideVal::Arr(..)) => return err(p.loc, format!("type parameter {} given a value", p.name)),
                None => match &p.type_val {
                    Some(dt) => self.resolve_type(sc, dt)?,
                    None => return err(p.loc, format!("type parameter {} has no default", p.name)),
                },
            };
            if let Some(r) = p.type_restrict {
                // IEEE 1800-2023 6.20.3: the type must be of the restricted kind
                let plain = t.dims.is_empty() && t.un.is_empty();
                let ok = match r {
                    "enum" => t.un.is_empty() && t.enm.is_some(),
                    "struct" => plain && t.strukt.as_ref().is_some_and(|s| !s.union),
                    "union" => plain && t.strukt.as_ref().is_some_and(|s| s.union),
                    "class" => t.cls.is_some_and(|c| !self.classes[c as usize].is_iface),
                    _ => t.cls.is_some_and(|c| self.classes[c as usize].is_iface),
                };
                if !ok {
                    let want = match r {
                        "enum" => "an enum",
                        "struct" => "a struct",
                        "union" => "a union",
                        "class" => "a class",
                        _ => "an interface class",
                    };
                    return err(p.loc, format!("type parameter {} must be {} type, got {}", p.name, want, {
                        // the kind of the type, not its typedef name
                        let n = self.ty_name(&t);
                        match (&t.enm, &t.strukt) {
                            (Some(_), _) => "enum".to_string(),
                            (_, Some(si)) => if si.union { "union" } else { "struct" }.to_string(),
                            _ => n,
                        }
                    }));
                }
            }
            return Ok(Sym::Type(t));
        }
        if ov.is_none() && matches!(p.val.as_ref().map(|e| &e.k), Some(AK::Dollar)) {
            // `parameter int p = $;`: unbounded (IEEE 1800-2017 6.20.2), the
            // largest value of its type
            let t = match &p.dt {
                Some(dt) if !(matches!(dt.kind, TypeKind::Implicit) && dt.packed.is_empty()) => self.resolve_type(sc, dt)?,
                _ => Rc::new(Ty::bits(32, true, false)),
            };
            if t.kind == VKind::Real || t.cont.is_some() || t.w == 0 {
                return err(p.loc, format!("parameter {} of this type cannot be $", p.name));
            }
            let path = sc.borrow().path.clone();
            self.unbounded.insert(format!("{}.{}", path, p.name));
            let w = t.w.min(64);
            let max = if t.s { (1u64 << (w - 1)) - 1 } else if w == 64 { u64::MAX } else { (1u64 << w) - 1 };
            return Ok(Sym::Const(val::ext(&V::from_u64(w, max), w, t.w, false), t));
        }
        let (v, vt) = match ov {
            Some(OverrideVal::Val(e)) => (e.clone(), None),
            Some(OverrideVal::Type(_)) => return err(p.loc, format!("value parameter {} given a type", p.name)),
            Some(OverrideVal::Arr(..)) => return err(p.loc, format!("parameter {} given an unpacked array", p.name)),
            None => match &p.val {
                Some(e) => {
                    // the declared type may give a pattern its shape
                    match &p.dt {
                        Some(dt) if matches!(e.k, AK::Pattern(_)) => {
                            let t = self.resolve_type(sc, dt)?;
                            (self.assign_rhs_ty(sc, &t, e)?, Some(t))
                        }
                        _ => {
                            let x = self.expr(sc, e)?;
                            (if x.real { x } else { self_det(x) }, None)
                        }
                    }
                }
                None => return err(p.loc, format!("parameter {} has no value", p.name)),
            },
        };
        let explicit = match &p.dt {
            Some(dt) if !(matches!(dt.kind, TypeKind::Implicit) && dt.packed.is_empty()) => Some(self.resolve_type(sc, dt)?),
            _ => None,
        };
        let t = match (explicit, vt) {
            (Some(t), _) | (None, Some(t)) => t,
            (None, None) => {
                if is_str(&v) {
                    // the value is of type string (IEEE 1800-2017 6.20.2)
                    Rc::new(Ty { w: STR_W, s: false, two: true, kind: VKind::Str, dims: vec![], elem: None, strukt: None, enm: None, cont: None, un: vec![], cls: None, vif: None, tn: None })
                } else if v.real {
                    Rc::new(Ty { w: 64, s: true, two: true, kind: VKind::Real, dims: vec![], elem: None, strukt: None, enm: None, cont: None, un: vec![], cls: None, vif: None, tn: None })
                } else {
                    let s = match &p.dt {
                        Some(dt) => dt.signed.unwrap_or(v.s),
                        None => v.s,
                    };
                    let mut t = Ty::bits(v.w, s, false);
                    if v.st {
                        t.kind = VKind::Logic;
                    }
                    Rc::new(t)
                }
            }
        };
        let e = if t.kind == VKind::Real {
            to_real(v)
        } else if matches!(&v.k, EK::Sys(n, _) if n.starts_with("$__fill")) {
            // '0 / '1 / 'x / 'z fill the parameter's width
            fin(v, t.w, t.s)
        } else {
            elab_str::to_target(v, t.kind == VKind::Str, t.w)
        };
        let x = self.ceval(&e, p.loc)?;
        // a parameter of a two-state type holds no x/z bits
        let x = if t.two && t.kind == VKind::Logic && x.has_xz() { x.two_state() } else { x };
        Ok(Sym::Const(x, t))
    }

    /// `n` names a parameter whose value is `$`
    fn is_unbounded_param(&self, sc: &ScopeRef, n: &str) -> bool {
        let s = sc.borrow();
        if s.tbl.contains_key(n) {
            return self.unbounded.contains(&format!("{}.{}", s.path, n));
        }
        for imp in &s.imports {
            let i = imp.borrow();
            if i.tbl.contains_key(n) {
                return self.unbounded.contains(&format!("{}.{}", i.path, n));
            }
        }
        match &s.parent {
            Some(p) => self.is_unbounded_param(p, n),
            None => false,
        }
    }

    fn elab_package(&mut self, m: &Module) -> R<()> {
        let sc = new_scope(None, &if m.name == "$unit" { String::new() } else { m.name.clone() });
        sc.borrow_mut().ts = m.ts.unwrap_or((0, 0));
        if m.name != "$unit" {
            if let Some(u) = &self.unit {
                sc.borrow_mut().imports.push(u.clone());
            }
        }
        // registered first: items elaborated early (e.g. the body of a DPI
        // export) may name the package's own members as `pkg::name`
        if m.name != "$unit" {
            self.packages.insert(m.name.clone(), sc.clone());
        }
        self.elab_items(&sc, &m.items, &HashMap::new(), &mut HashMap::new())?;
        // the package's parameters, for VPI (`pkg::NAME`)
        if m.name != "$unit" {
            for it in &m.items {
                if let Item::Param(p) = it {
                    if let (false, Some(Sym::Const(v, t))) = (p.is_type, sc.borrow().tbl.get(&p.name)) {
                        let pi = ParamInfo { name: p.name.clone(), val: v.clone(), w: t.w, signed: t.s, real: t.kind == VKind::Real, string: t.kind == VKind::Str, local: p.local };
                        self.d.scope_params.push((m.name.clone(), pi));
                    }
                }
            }
        }
        // `export p::*` / `export *::*`: the names of the wildcard-imported
        // packages become visible to the importers of this one
        for it in &m.items {
            if let Item::Export(p) = it {
                let imps: Vec<ScopeRef> = sc.borrow().imports.iter().filter(|x| !self.unit.as_ref().map_or(false, |u| Rc::ptr_eq(u, x))).cloned().collect();
                for ps in imps {
                    if let Some(p) = p {
                        if !self.packages.get(p).map_or(false, |q| Rc::ptr_eq(q, &ps)) {
                            continue;
                        }
                    }
                    let syms: Vec<(String, Sym)> = ps.borrow().tbl.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                    let mut s = sc.borrow_mut();
                    for (k, v) in syms {
                        s.tbl.entry(k).or_insert(v);
                    }
                }
            }
        }
        if m.name == "$unit" {
            // `$unit::name` names its members
            self.packages.insert(m.name.clone(), sc.clone());
            self.unit = Some(sc);
        }
        Ok(())
    }

    /// Elaborate a module instance into scope `sc`. Returns the port list: (name, dir, var or interface scope).
    fn elab_module(&mut self, m: &Module, sc: &ScopeRef, overrides: &[(Option<String>, OverrideVal)], iface_ports: HashMap<String, Vec<ScopeRef>>, loc: Loc) -> R<Vec<(String, &'static str, Option<VarId>)>> {
        self.depth += 1;
        if self.depth > 64 {
            return err(loc, "instance hierarchy too deep (recursive instantiation?)");
        }
        if let Some(u) = &self.unit {
            sc.borrow_mut().imports.push(u.clone());
            // wildcard imports made in $unit
            let ui = u.borrow().imports.clone();
            for x in ui {
                if !sc.borrow().imports.iter().any(|y| Rc::ptr_eq(&x, y)) {
                    sc.borrow_mut().imports.push(x);
                }
            }
            let hide = self.unit_hidden(m);
            sc.borrow_mut().unit_hide = hide;
        }
        sc.borrow_mut().ts = m.ts.unwrap_or((0, 0));
        self.d.time_units.push((sc.borrow().path.clone(), sc.borrow().ts));
        self.inst_defs.insert(sc.borrow().path.clone(), m.name.clone());
        if m.kind == UnitKind::Interface {
            let l = self.vif_insts.entry(m.name.clone()).or_default();
            l.push(sc.clone());
            let k = l.len() as u32;
            self.vif_of_path.insert(sc.borrow().path.clone(), (Rc::from(m.name.as_str()), k));
        }
        // header imports (the leading imports; later ones take effect in
        // source order, IEEE 1800 26.3)
        for it in m.items.iter().take_while(|it| matches!(it, Item::Import(..))) {
            if let Item::Import(p, n, l) = it {
                self.import(sc, p, n.as_deref(), *l, None)?;
            }
        }
        let all_params: Vec<&ast::Param> = m.params.iter().chain(m.items.iter().filter_map(|i| if let Item::Param(p) = i { Some(p) } else { None })).collect();
        let overridable: Vec<&ast::Param> = if m.params.is_empty() {
            all_params.iter().filter(|p| !p.local).copied().collect()
        } else {
            m.params.iter().filter(|p| !p.local).collect()
        };
        let mut ov: HashMap<String, OverrideVal> = HashMap::new();
        let mut k = 0;
        for (n, e) in overrides {
            match n {
                Some(n) => {
                    if !all_params.iter().any(|p| p.name == *n && !p.local) {
                        return err(loc, format!("unknown parameter {}", n));
                    }
                    ov.insert(n.clone(), e.clone());
                }
                None => {
                    match overridable.get(k) {
                        Some(p) => ov.insert(p.name.clone(), e.clone()),
                        None => return err(loc, "too many parameter overrides"),
                    };
                    k += 1;
                }
            }
        }
        // (a parameter value may call a function of the module)
        self.declare_funcs(sc, &m.items)?;
        self.note_own_defparams(sc, &m.items, &m.params);
        for p in &m.params {
            if !p.udims.is_empty() && !p.is_type {
                self.array_param(sc, p, ov.get(&p.name))?;
                continue;
            }
            let dp = self.defparam_for(sc, p)?;
            let s = self.param_value(sc, p, dp.as_ref().or(ov.get(&p.name)))?;
            self.declare(sc, &p.name, s, p.loc)?;
        }
        // interface ports bound by the parent; the elements of an interface
        // port array, left to right, match those of the connected instance
        // array (IEEE 1800-2017 25.5)
        for p in &m.ports {
            let Some(ss) = iface_ports.get(&p.name) else { continue };
            if p.udims.is_empty() {
                sc.borrow_mut().tbl.insert(p.name.clone(), Sym::Scope(ss[0].clone()));
                continue;
            }
            let idx = match self.uds(sc, &p.udims)?.as_slice() {
                [UD::Fixed(a, b)] => {
                    let (a, b) = (*a, *b);
                    if a >= b { (b..=a).rev().collect::<Vec<i64>>() } else { (a..=b).collect() }
                }
                _ => return err(p.loc, format!("interface port {}: only a one-dimensional fixed-size array is supported", p.name)),
            };
            if idx.len() != ss.len() {
                return err(loc, format!("interface port array {} has {} elements, the connected instance array {}", p.name, idx.len(), ss.len()));
            }
            for (k, s) in idx.iter().zip(ss) {
                sc.borrow_mut().tbl.insert(format!("{}[{}]", p.name, k), Sym::Scope(s.clone()));
            }
            self.inst_arr.insert(hname(sc, &p.name), idx);
        }
        // port directions
        let mut dirs: HashMap<String, ast::Port> = HashMap::new();
        for p in &m.ports {
            if p.dir.is_some() {
                dirs.insert(p.name.clone(), p.clone());
            }
        }
        for it in &m.items {
            if let Item::Port(p) = it {
                dirs.insert(p.name.clone(), p.clone());
            }
        }
        let decl_names: Vec<String> = m.items.iter().filter_map(|i| if let Item::Decl(d) = i { Some(d.name.clone()) } else { None }).collect();
        for p in &m.ports {
            if p.dir.is_some() && p.iface.is_none() && !decl_names.contains(&p.name) {
                match self.declare_port(sc, p) {
                    Ok(()) => {}
                    Err(_) if self.relaxed_order => self.late_header_ports.push(p.clone()),
                    Err(e) => return Err(self.port_order_err(&m.items, e)),
                }
            }
        }
        let p0 = self.d.procs.len();
        let saved_prog = self.cur_program;
        let saved_unit = std::mem::replace(&mut self.cover.unit, m.name.clone());
        if m.kind == UnitKind::Program {
            self.program_check(&m.items)?;
            self.cur_program = Some(self.d.n_programs);
            self.d.n_programs += 1;
        }
        let path = sc.borrow().path.clone();
        self.register_binds(Some(&path), &m.items);
        let bound = self.bound_insts(&m.name, &path);
        let items: std::borrow::Cow<[Item]> = if bound.is_empty() { (&m.items[..]).into() } else { m.items.iter().cloned().chain(bound).collect::<Vec<_>>().into() };
        let r = self.specify_predeclare(sc, m).and_then(|_| self.elab_items(sc, &items, &dirs, &mut ov));
        self.cur_program = saved_prog;
        self.cover.unit = saved_unit;
        r?;
        self.specify_items(sc, m, p0)?;
        let mut out = Vec::new();
        for p in &m.ports {
            if p.iface.is_some() {
                out.push((p.name.clone(), "interface", None));
                continue;
            }
            // a concatenation port: each member is connected on its own
            for n in &p.members {
                let d = match dirs.get(n) {
                    Some(pp) => pp.dir.unwrap(),
                    None => return err(p.loc, format!("port {} has no direction", n)),
                };
                match lookup(sc, n) {
                    Some(Sym::Var(v)) => out.push((n.clone(), d, Some(v))),
                    _ => return err(p.loc, format!("port {} is not declared", n)),
                }
            }
            if !p.members.is_empty() {
                continue;
            }
            let d = match dirs.get(&p.name) {
                Some(pp) => pp.dir.unwrap(),
                None => return err(p.loc, format!("port {} has no direction", p.name)),
            };
            match lookup(sc, &p.name) {
                Some(Sym::Var(v)) => out.push((p.name.clone(), d, Some(v))),
                _ => return err(p.loc, format!("port {} is not declared", p.name)),
            }
        }
        self.record_inst(m, sc, &all_params, &out);
        self.sdf_ports(sc, &out);
        self.depth -= 1;
        Ok(out)
    }

    /// remember an elaborated instance for VPI: definition name, parameter values, ports
    fn record_inst(&mut self, m: &Module, sc: &ScopeRef, params: &[&ast::Param], ports: &[(String, &'static str, Option<VarId>)]) {
        let mut ps = Vec::new();
        for p in params {
            if p.is_type {
                continue;
            }
            if let Some(Sym::Const(v, t)) = sc.borrow().tbl.get(&p.name) {
                ps.push(ParamInfo { name: p.name.clone(), val: v.clone(), w: t.w, signed: t.s, real: t.kind == VKind::Real, string: t.kind == VKind::Str, local: p.local });
            }
        }
        self.d.insts.push(InstInfo { lib: self.library_of(m), path: sc.borrow().path.clone(), def: m.name.clone(), interface: m.kind == UnitKind::Interface, loc: m.loc, params: ps, ports: ports.to_vec() });
    }

    /// declared type class and packed range of every variable, for VPI
    fn record_var_decls(&mut self) {
        let mut out = Vec::with_capacity(self.d.vars.len());
        for (i, v) in self.d.vars.iter().enumerate() {
            let t = match self.var_ty.get(i) {
                Some(t) => t,
                None => {
                    out.push(VarDecl::default());
                    continue;
                }
            };
            let kind = if t.cls.is_some() && t.cont.is_none() && v.ct.is_none() {
                DeclKind::Class
            } else if t.cont.is_some() || t.cls.is_some() || v.kind == VKind::Event || v.kind == VKind::Handle {
                DeclKind::Other
            } else if v.kind == VKind::Real {
                DeclKind::Real
            } else if v.kind == VKind::Str {
                DeclKind::Str
            } else if t.strukt.is_some() {
                DeclKind::Struct
            } else if t.enm.is_some() {
                DeclKind::Enum
            } else if let Some(b) = self.base_types.get(&(i as VarId)).filter(|b| **b != "bit" && **b != "logic" && **b != "reg") {
                match *b {
                    "integer" => DeclKind::Integer,
                    "time" => DeclKind::Time,
                    "int" => DeclKind::Int,
                    "byte" => DeclKind::Byte,
                    "shortint" => DeclKind::ShortInt,
                    "longint" => DeclKind::LongInt,
                    _ => DeclKind::Logic,
                }
            } else if t.dims.is_empty() && t.elem.is_none() {
                match (t.w, t.two, t.s) {
                    (1, true, _) => DeclKind::Bit,
                    (1, false, _) => DeclKind::Logic,
                    (32, false, true) => DeclKind::Integer,
                    (64, false, false) => DeclKind::Time,
                    (8, true, _) => DeclKind::Byte,
                    (16, true, _) => DeclKind::ShortInt,
                    (32, true, _) => DeclKind::Int,
                    (64, true, _) => DeclKind::LongInt,
                    (_, true, _) => DeclKind::Bit,
                    _ => DeclKind::Logic,
                }
            } else if t.two {
                DeclKind::Bit
            } else {
                DeclKind::Logic
            };
            let range = if matches!(kind, DeclKind::Logic | DeclKind::Bit | DeclKind::Struct | DeclKind::Enum) { t.dims.first().copied() } else { None };
            out.push(VarDecl { kind, range, cls: if kind == DeclKind::Class { t.cls } else { None } });
        }
        self.d.var_decls = out;
    }

    fn declare_port(&mut self, sc: &ScopeRef, p: &ast::Port) -> R<()> {
        let dt = p.dt.clone().unwrap_or(ast::DataType { kind: TypeKind::Implicit, signed: None, packed: vec![], loc: p.loc });
        let (t, ud) = self.decl_type(sc, &dt, &p.udims, p.loc)?;
        let aliasable = match p.dir {
            Some("input") | Some("inout") => true,
            Some("output") => p.kind == DKind::Net,
            _ => false,
        };
        if aliasable && ud.is_empty() {
            if let Some(&pv) = self.port_alias.get(&p.name) {
                let pt = &self.var_ty[pv as usize];
                let var = &self.d.vars[pv as usize];
                // (an input port connected to a variable is a net driven by
                // it: forcing and releasing the port must not act on the
                // variable, IEEE 1800-2017 23.3.3, 10.6.2)
                let forced = !var.is_net && p.dir != Some("output") && self.forced_names.contains(&p.name);
                if !forced && pt.w == t.w && pt.s == t.s && pt.two == t.two && pt.kind == t.kind && t.kind == VKind::Logic && t.dims == pt.dims && t.strukt.is_none() && t.enm.is_none() && !var.is_array() {
                    // the port is the connected variable itself: no copy process
                    self.d.aliases.push((hname(sc, &p.name), pv));
                    return self.declare(sc, &p.name, Sym::Var(pv), p.loc);
                }
            }
        }
        let is_net = p.kind == DKind::Net;
        let v = self.make_var(sc, &p.name, &t, ud, is_net, p.loc);
        if let TypeKind::Base(b) = dt.kind {
            if dt.packed.is_empty() {
                self.base_types.insert(v, b);
            }
        }
        self.note_net_kind(v, &dt);
        self.declare(sc, &p.name, Sym::Var(v), p.loc)
    }

    /// `import p::*` / `import p::n` made by item `pos` of scope `sc`
    /// (None: visible to every item of the scope)
    fn import(&mut self, sc: &ScopeRef, p: &str, n: Option<&str>, loc: Loc, pos: Option<usize>) -> R<()> {
        let ps = match self.packages.get(p) {
            Some(ps) => ps.clone(),
            None => return err(loc, format!("unknown package {}", p)),
        };
        match n {
            None => {
                let already = sc.borrow().imports.iter().any(|x| Rc::ptr_eq(x, &ps));
                if !already {
                    // a package import is searched before the outer scopes,
                    // including $unit (kept in the import list)
                    let mut s = sc.borrow_mut();
                    let at = match &self.unit {
                        Some(u) => s.imports.iter().position(|x| Rc::ptr_eq(x, u)).unwrap_or(s.imports.len()),
                        None => s.imports.len(),
                    };
                    s.imports.insert(at, ps.clone());
                    if let Some(pos) = pos {
                        s.wild_pos.insert(Rc::as_ptr(&ps) as usize, pos);
                    }
                }
            }
            Some(n) => {
                let sym = ps.borrow().tbl.get(n).cloned();
                match sym {
                    Some(s) => {
                        let mut sb = sc.borrow_mut();
                        if let Some(pos) = pos {
                            let explicit_before = sb.exp_pos.contains_key(n);
                            if !sb.tbl.contains_key(n) || explicit_before {
                                sb.exp_pos.entry(n.to_string()).or_insert(pos);
                            }
                        }
                        sb.tbl.insert(n.to_string(), s);
                    }
                    None => return err(loc, format!("{}::{} not found", p, n)),
                }
            }
        }
        Ok(())
    }

    /// declare the functions and tasks of `items` (not class methods)
    fn declare_funcs(&mut self, sc: &ScopeRef, items: &[Item]) -> R<()> {
        for it in items {
            if let Item::Func(f) = it {
                if f.cls.is_some() {
                    continue;
                }
                let done = matches!(sc.borrow().tbl.get(&f.name), Some(Sym::Func(fe)) if fe.borrow().def.loc == f.loc);
                if !done {
                    let fe = Rc::new(RefCell::new(FEntry { def: Rc::new(f.clone()), scope: sc.clone(), id: None, cls: None, is_static: false, slot: None, pure_: false, body: None }));
                    self.declare(sc, &f.name, Sym::Func(fe), f.loc)?;
                }
            }
        }
        Ok(())
    }

    fn elab_items(&mut self, sc: &ScopeRef, items: &[Item], ports: &HashMap<String, ast::Port>, ov: &mut HashMap<String, OverrideVal>) -> R<()> {
        self.declare_classes(sc, items)?;
        elab_class::check_rand_decls(items)?;
        // functions and tasks first: a constant function may be called (in a
        // parameter value, say) before its declaration (IEEE 1800-2017 13.4.3)
        self.declare_funcs(sc, items)?;
        self.note_own_defparams(sc, items, &[]);
        // nested module declarations (IEEE 1800-2017 23.4)
        for it in items {
            if let Item::Nested(m) = it {
                self.modules.insert(m.name.clone(), m.clone());
                self.nested_units.insert(m.name.clone());
            }
        }
        // phase A: declarations
        let mut late_params = Vec::new();
        let mut late_ports = Vec::new();
        for (pos, it) in items.iter().enumerate() {
            let st = self.recover_point();
            let r: R<()> = (|| {
                match it {
                    Item::Param(p) if !p.udims.is_empty() && !p.is_type => {
                        // a constant array: an initialized, read-only array variable
                        if !sc.borrow().tbl.contains_key(&p.name) {
                            let dt = p.dt.clone().unwrap_or(ast::DataType { kind: TypeKind::Implicit, signed: None, packed: vec![], loc: p.loc });
                            let d = ast::Decl { kind: DKind::Var, dt, name: p.name.clone(), udims: p.udims.clone(), init: p.val.clone(), loc: p.loc, is_const: true, automatic: false, is_static: false, drive: Default::default() };
                            self.elab_items(sc, &[Item::Decl(d)], ports, ov)?;
                        }
                    }
                    Item::Param(p) => {
                        if !sc.borrow().tbl.contains_key(&p.name) {
                            let dp = self.defparam_for(sc, p)?;
                            match self.param_value(sc, p, dp.as_ref().or(ov.get(&p.name))) {
                                Ok(s) => self.declare(sc, &p.name, s, p.loc)?,
                                // may name a later declaration (see elab_order)
                                Err(_) if self.relaxed_order => late_params.push(p),
                                Err(e) => return Err(e),
                            }
                        }
                    }
                    Item::Import(p, n, l) => self.import(sc, p, n.as_deref(), *l, Some(pos))?,
                    Item::Typedef(n, dt, ud) => {
                        self.typedef(sc, n, dt, ud)?;
                        self.note_decl_pos(sc, n, pos);
                    }
                    Item::Nettype(n, dt, with, l) => self.nettype_decl(sc, n, dt, with.as_ref(), *l)?,
                    Item::Let(d) => self.let_declare(sc, d)?,
                    Item::Checker(d) => self.declare(sc, &d.unit.name, Sym::Checker(d.clone(), Rc::downgrade(sc)), d.unit.loc)?,
                    Item::Port(p) => {
                        if !sc.borrow().tbl.contains_key(&p.name) {
                            let decl_here = items.iter().any(|i| matches!(i, Item::Decl(d) if d.name == p.name));
                            if !decl_here {
                                match self.declare_port(sc, p) {
                                    Ok(()) => {}
                                    // its type may name a later declaration (a
                                    // localparam of the body, say)
                                    Err(_) if self.relaxed_order => late_ports.push(p),
                                    Err(e) => return Err(self.port_order_err(items, e)),
                                }
                            }
                        }
                    }
                    Item::Covergroup(cg) => self.cover_declare(sc, cg)?,
                    Item::Decl(d) => {
                        if self.cover_decl(sc, d)? {
                            return Ok(());
                        }
                        // "output [7:0] q; reg q;": take packed dims from the port declaration
                        let mut d = d.clone();
                        if let Some(p) = ports.get(&d.name) {
                            if d.dt.packed.is_empty() {
                                if let Some(pd) = &p.dt {
                                    if !pd.packed.is_empty() {
                                        d.dt.packed = pd.packed.clone();
                                    }
                                    if d.dt.signed.is_none() {
                                        d.dt.signed = pd.signed;
                                    }
                                }
                            }
                        }
                        let v = self.declare_local(sc, &d)?;
                        self.note_decl_pos(sc, &d.name, pos);
                        self.note_net_kind(v, &d.dt);
                        self.note_nettype_net(sc, v, &d.dt);
                        if let (Some(e), true) = (&d.init, self.var_ty[v as usize].vif.is_some() && !self.d.vars[v as usize].is_array() && d.kind != DKind::Net) {
                            // a virtual interface initialized with an interface
                            // instance: elaborated after the instances (phase C)
                            self.vif_inits.push((sc.clone(), v, e.clone(), d.loc));
                            return Ok(());
                        }
                        if let (Some(e), true) = (&d.init, d.kind != DKind::Net && !self.d.vars[v as usize].is_array()) {
                            if elab_order::names_instance(items, e) {
                                // `drv d = new(dut_if);`: an initializer naming an
                                // instance of this scope (an interface passed to
                                // a class constructor) waits for the instances
                                self.vif_inits.push((sc.clone(), v, e.clone(), d.loc));
                                return Ok(());
                            }
                        }
                        if let Some(e) = &d.init {
                            if d.kind == DKind::Net {
                                // a net declaration assignment: elaborated with
                                // the continuous assignments (phase C), it may
                                // refer to instances declared below
                            } else if self.d.vars[v as usize].is_array() {
                                // constant array initializer
                                let s = self.array_assign(sc, v, e, false)?.unwrap();
                                let mut vals = Vec::new();
                                let mut ok = true;
                                if let Stmt::Block(_, l) = &s {
                                    for x in l {
                                        if let Stmt::Assign(_, r) = x {
                                            match self.eval_const(r) {
                                                Ok(c) => vals.push(c),
                                                Err(_) => ok = false,
                                            }
                                        }
                                    }
                                }
                                if ok {
                                    // stored by element offset
                                    let var = &self.d.vars[v as usize];
                                    let mut by_off = vec![var.init.clone(); vals.len()];
                                    for (k, x) in vals.into_iter().enumerate() {
                                        if let Some(slot) = by_off.get_mut(crate::eval::decl_off(var, k)) {
                                            *slot = x;
                                        }
                                    }
                                    self.d.vars[v as usize].arr_init = Some(by_off);
                                } else {
                                    let name = format!("{}.init", hname(sc, &d.name));
                                    self.d.static_init.push(self.d.procs.len() as u32);
                                    self.add_proc(Proc { kind: PK::Initial, body: s, name, loc: d.loc, sens: None, run_at_start: true });
                                }
                            } else {
                                let t = self.var_ty[v as usize].clone();
                                let r = self.assign_rhs(sc, &LV::Var(v), &t, e)?;
                                let c = if pure(&r) { self.eval_const(&r).ok() } else { None };
                                match c {
                                    Some(c) => self.d.vars[v as usize].init = c,
                                    _ => {
                                        // non-constant initializer: runs once at time 0 before initial blocks
                                        let name = format!("{}.init", hname(sc, &d.name));
                                        self.d.static_init.push(self.d.procs.len() as u32);
                                        self.add_proc(Proc { kind: PK::Initial, body: Stmt::Assign(LV::Var(v), r), name, loc: d.loc, sens: None, run_at_start: true });
                                    }
                                }
                            }
                        }
                    }
                    Item::DpiImport(di) => self.dpi_import_decl(sc, di)?,
                    Item::PropDecl(pd) => self.sva_decl(sc, pd),
                    Item::Clocking { name, ev, default, loc, body } => self.sva_clocking(sc, name, ev, *default, body.as_deref(), *loc)?,
                    Item::DefaultDisable(e, _) => self.sva_default_disable(sc, e),
                    _ => {}
                }
                Ok(())
            })();
            if let Err(e) = r {
                self.item_failed(it, e, st, true)?;
            }
        }
        self.late_params(sc, late_params, ov)?;
        for p in late_ports {
            self.declare_port(sc, p)?;
        }
        for p in std::mem::take(&mut self.late_header_ports) {
            self.declare_port(sc, &p)?;
        }
        // defparams of this scope apply to the instances elaborated below
        for it in items {
            if let Item::Defparam(lhs, rhs, l) = it {
                let path = match self.defparam_path(sc, lhs) {
                    Some(p) => p,
                    None => return err(*l, "bad defparam target"),
                };
                let first = path.split(['.', '[']).next().unwrap_or("");
                let abs = self.tops.contains_key(first) && lookup(sc, first).is_none() && !items.iter().any(|i| matches!(i, Item::Inst(x) if x.iname == first));
                let key = if abs { path } else { hname(sc, &path) };
                if self.used_defparams.contains(&key) && matches!(lhs.k, AK::Id(_)) {
                    // (a parameter of this scope: already applied)
                    continue;
                }
                let v = self.defparam_value(sc, rhs)?;
                self.defparam_locs.insert(key.clone(), *l);
                self.defparams.insert(key, v);
            }
        }
        if items.iter().any(|it| matches!(it, Item::Clocking { body: Some(_), .. })) && items.iter().any(|it| matches!(it, Item::GenFor(_) | Item::GenIf(..) | Item::GenCase(..) | Item::GenBlock(_))) {
            self.clocking_blocks(sc, items, true)?;
        }
        // phase B: hierarchy (instances and generate)
        let skey = sc.as_ptr() as usize;
        let ordered = !sc.borrow().wild_pos.is_empty() || !sc.borrow().exp_pos.is_empty() || !sc.borrow().decl_pos.is_empty();
        let set_cut = |pos: Option<usize>| {
            if ordered {
                IMPORT_CUT.with(|c| match pos {
                    Some(p) => {
                        c.borrow_mut().insert(skey, p);
                    }
                    None => {
                        c.borrow_mut().remove(&skey);
                    }
                });
            }
        };
        let r = self.elab_items_bc(sc, items, &set_cut);
        set_cut(None);
        r
    }

    /// phases B and C of `elab_items`
    fn elab_items_bc(&mut self, sc: &ScopeRef, items: &[Item], set_cut: &dyn Fn(Option<usize>)) -> R<()> {
        for (pos, it) in items.iter().enumerate() {
            let st = self.recover_point();
            let r: R<()> = (|| {
                set_cut(Some(pos));
                match it {
                    Item::Inst(i) => self.instance(sc, i)?,
                    // a nested module that is not instantiated is instantiated
                    // once, under its own name (IEEE 1800-2017 23.4)
                    Item::Nested(m) if !items.iter().any(|x| matches!(x, Item::Inst(i) if i.mname == m.name)) => {
                        let i = ast::Inst { mname: m.name.clone(), params: vec![], iname: m.name.clone(), range: None, conns: vec![], implicit: vec![], loc: m.loc };
                        self.instance(sc, &i)?
                    }
                    Item::GenFor(g) => self.gen_for(sc, g)?,
                    Item::GenIf(c, t, e) => {
                        let cv = self.const_int(sc, c)?;
                        if cv != 0 {
                            self.gen_block(sc, t)?;
                        } else {
                            match e {
                                Some(e) => self.gen_block(sc, e)?,
                                None => sc.borrow_mut().gen_count += 1,
                            }
                        }
                    }
                    Item::GenCase(e, items) => {
                        let v = self_det(self.expr(sc, e)?);
                        let vv = self.ceval(&v, e.loc)?;
                        let mut chosen = None;
                        'outer: for (labels, b) in items {
                            if let Some(ls) = labels {
                                for x in ls {
                                    let xe = self_det(self.expr(sc, x)?);
                                    let xv = self.ceval(&xe, x.loc)?;
                                    let w = xe.w.max(v.w);
                                    if val::ceq(w, &val::ext(&vv, v.w, w, v.s), &val::ext(&xv, xe.w, w, xe.s)) {
                                        chosen = Some(b);
                                        break 'outer;
                                    }
                                }
                            }
                        }
                        if chosen.is_none() {
                            chosen = items.iter().find(|(l, _)| l.is_none()).map(|(_, b)| b);
                        }
                        match chosen {
                            Some(b) => self.gen_block(sc, b)?,
                            None => sc.borrow_mut().gen_count += 1,
                        }
                    }
                    Item::GenBlock(b) => {
                        if b.name.as_deref() == Some("") {
                            // multiple instances in one statement
                            for x in &b.items {
                                if let Item::Inst(i) = x {
                                    let st = self.recover_point();
                                    if let Err(e) = self.instance(sc, i) {
                                        self.item_failed(x, e, st, false)?;
                                    }
                                }
                            }
                        } else {
                            self.gen_block(sc, b)?
                        }
                    }
                    _ => {}
                }
                Ok(())
            })();
            if let Err(e) = r {
                self.item_failed(it, e, st, false)?;
            }
        }
        // initializers of virtual interfaces (see phase A)
        if !self.vif_inits.is_empty() {
            self.vif_inits_of(Some(sc))?;
        }
        // phase C: behaviour (clocking blocks first: processes refer to them)
        if items.iter().any(|it| matches!(it, Item::Clocking { body: Some(_), .. } | Item::Clocking { default: true, ev: None, .. })) {
            self.clocking_blocks(sc, items, false)?;
        }
        // (a clocking block can be an argument of a checker, and processes
        // refer to what is in it)
        for (pos, it) in items.iter().enumerate() {
            if let Item::CheckerInst(c) = it {
                set_cut(Some(pos));
                let st = self.recover_point();
                if let Err(e) = self.checker_inst(sc, c) {
                    self.item_failed(it, e, st, false)?;
                }
            }
        }
        for (pos, it) in items.iter().enumerate() {
            let st = self.recover_point();
            let r: R<()> = (|| {
                set_cut(Some(pos));
                match it {
                    Item::Decl(d) if d.kind == DKind::Net && d.init.is_some() => {
                        let e = d.init.as_ref().unwrap();
                        // (the scope is not kept borrowed: the expression can declare variables)
                        let sym = sc.borrow().tbl.get(&d.name).cloned();
                        if let Some(Sym::Var(v)) = sym {
                            self.no_vif_member(sc, e)?;
                            if self.d.vars[v as usize].is_array() {
                                self.array_cont_assign(sc, v, e, d.loc, &d.drive)?;
                            } else {
                                let t = self.var_ty[v as usize].clone();
                                let r = self.assign_rhs(sc, &LV::Var(v), &t, e)?;
                                self.cont_assign_drive(sc, LV::Var(v), r, d.loc, &d.drive)?;
                            }
                        }
                    }
                    Item::ContAssign(lhs, rhs, l, drive) => {
                        self.no_vif_member(sc, lhs)?;
                        self.no_vif_member(sc, rhs)?;
                        if let AK::Id(n) = &lhs.k {
                            if let Some(Sym::Var(v)) = lookup(sc, n) {
                                if self.d.vars[v as usize].is_array() {
                                    self.array_cont_assign(sc, v, rhs, *l, drive)?;
                                    return Ok(());
                                }
                            }
                        }
                        let (lv, t) = self.lval_implicit(sc, lhs, *l)?;
                        self.lint_width(sc, lhs, rhs, *l);
                        let r = self.assign_rhs(sc, &lv, &t, rhs)?;
                        self.cont_assign_drive(sc, lv, r, *l, drive)?;
                    }
                    Item::Gate(kind, drive, insts, l) => self.gates(sc, kind, drive, insts, *l)?,
                    Item::Always(kind, body) => self.always(sc, kind, body)?,
                    Item::Initial(body) => {
                        let b = self.stmt(sc, body)?;
                        let name = format!("{}.initial", sc.borrow().path);
                        if let Some(pg) = self.cur_program {
                            self.d.prog_procs.insert(self.d.procs.len() as u32, pg);
                        }
                        self.add_proc(Proc { kind: PK::Initial, body: b, name, loc: body.loc, sens: None, run_at_start: true });
                    }
                    Item::Final(body) => {
                        let b = self.stmt(sc, body)?;
                        let name = format!("{}.final", sc.borrow().path);
                        self.add_proc(Proc { kind: PK::Final, body: b, name, loc: body.loc, sens: None, run_at_start: false });
                    }
                    Item::Ignored("forward class typedef" | "forward typedef", _) => {}
                    Item::Ignored(what, l) => self.d.notes.push(format!("line {}: {} ignored", l.line, what)),
                    Item::ElabTask(name, args, l) => self.elab_task(sc, name, args, *l)?,
                    Item::Covergroup(cg) => self.cover_body(sc, cg)?,
                    Item::Assertion(a) => match if self.chk.proc.is_some() { self.checker_assertion(sc, a) } else { self.sva_assert(sc, a) } {
                        // unsupported assertion features: skip the assertion with a note
                        Err(e) if e.msg.contains("not supported") => self.d.notes.push(format!("line {}: concurrent assertion ignored: {}", e.loc.line, e.msg)),
                        r => r?,
                    },
                    _ => {}
                }
                Ok(())
            })();
            if let Err(e) = r {
                self.item_failed(it, e, st, false)?;
            }
        }
        set_cut(None);
        // DPI exports: once the scope is complete
        for it in items {
            if let Item::DpiExport { c_name, name, is_task, loc } = it {
                self.dpi_export(sc, c_name, name, *is_task, *loc)?;
            }
        }
        // register this scope for $dumpvars
        let path = sc.borrow().path.clone();
        let vars = sc.borrow().vars.clone();
        if !self.d.scopes.iter().any(|(p, _)| *p == path) {
            self.d.scopes.push((path, vars));
        } else if let Some(e) = self.d.scopes.iter_mut().find(|(p, _)| *p == path) {
            for v in vars {
                if !e.1.contains(&v) {
                    e.1.push(v);
                }
            }
        }
        Ok(())
    }

    fn gen_block(&mut self, sc: &ScopeRef, b: &ast::GBlock) -> R<()> {
        if b.direct {
            // a directly nested conditional generate construct (`else if`):
            // its blocks belong to the enclosing scope and share the number
            // of the outer construct (IEEE 1800-2017 27.5, 27.6)
            return self.elab_items(sc, &b.items, &HashMap::new(), &mut HashMap::new());
        }
        sc.borrow_mut().gen_count += 1;
        let gc = sc.borrow().gen_count;
        let name = b.name.clone().unwrap_or_else(|| format!("genblk{}", gc));
        let bsc = new_scope(Some(sc), &hname(sc, &name));
        sc.borrow_mut().tbl.insert(name, Sym::Scope(bsc.clone()));
        self.elab_items(&bsc, &b.items, &HashMap::new(), &mut HashMap::new())
    }

    fn gen_for(&mut self, sc: &ScopeRef, g: &ast::GenFor) -> R<()> {
        sc.borrow_mut().gen_count += 1;
        let gc = sc.borrow().gen_count;
        let name = g.name.clone().unwrap_or_else(|| format!("genblk{}", gc));
        let mut cur = self.const_int(sc, &g.init)?;
        let mut guard = 0;
        loop {
            let vsc = new_scope(Some(sc), &sc.borrow().path.clone());
            vsc.borrow_mut().tbl.insert(g.var.clone(), Sym::Const(V::from_i64(32, cur), Rc::new(Ty::bits(32, true, false))));
            if self.const_int(&vsc, &g.cond)? == 0 {
                break;
            }
            guard += 1;
            if guard > 100000 {
                return err(g.loc, "generate loop does not terminate");
            }
            let key = format!("{}[{}]", name, cur);
            let bsc = new_scope(Some(sc), &format!("{}[{}]", hname(sc, &name), cur));
            bsc.borrow_mut().tbl.insert(g.var.clone(), Sym::Const(V::from_i64(32, cur), Rc::new(Ty::bits(32, true, false))));
            sc.borrow_mut().tbl.insert(key, Sym::Scope(bsc.clone()));
            let gp = ParamInfo { name: g.var.clone(), val: V::from_i64(32, cur), w: 32, signed: true, real: false, string: false, local: true };
            self.d.scope_params.push((bsc.borrow().path.clone(), gp));
            self.elab_items(&bsc, &g.items, &HashMap::new(), &mut HashMap::new())?;
            cur = self.const_int(&vsc, &g.step)?;
        }
        Ok(())
    }

    fn lval_implicit(&mut self, sc: &ScopeRef, lhs: &ast::Expr, l: Loc) -> R<(LV, Rc<Ty>)> {
        if let AK::Id(n) = &lhs.k {
            if lookup(sc, n).is_none() {
                crate::lint::warn(l, "implicit-net", format!("{} is not declared: it becomes a 1-bit net", n));
                let t = Rc::new(Ty::bits(1, false, false));
                let v = self.make_var(sc, n, &t, vec![], true, l);
                self.declare(sc, n, Sym::Var(v), l)?;
            }
        }
        self.lval(sc, lhs)
    }

    /// the regions of variables written by `lv`
    fn lv_regions(&self, lv: &LV, out: &mut Vec<(VarId, Region)>) {
        fn konst(e: &Expr) -> Option<i64> {
            match &e.k {
                EK::Const(v) if !v.has_xz() => eval::to_i64(v, e.w, e.s),
                _ => None,
            }
        }
        fn go(lv: &LV) -> Option<(VarId, Region)> {
            match lv {
                LV::Var(v) => Some((*v, Region { elem: None, bits: None })),
                LV::Elem(v, idx) => {
                    let k: Option<Vec<i64>> = idx.iter().map(konst).collect();
                    Some((*v, Region { elem: k, bits: None }))
                }
                LV::Slice { base, idx, c, w, .. } => {
                    let (v, mut r) = go(base)?;
                    if r.elem.is_none() && matches!(**base, LV::Var(_)) {
                        // a slice of a plain variable: the variable's only element
                        r.elem = None;
                    }
                    r.bits = match (idx, r.bits) {
                        (None, None) => Some((*c, *c + *w as i64 - 1)),
                        (None, Some((o, _))) => Some((o + *c, o + *c + *w as i64 - 1)),
                        _ => None,
                    };
                    Some((v, r))
                }
                _ => None,
            }
        }
        match lv {
            LV::Concat(parts) => {
                for (p, _) in parts {
                    self.lv_regions(p, out);
                }
            }
            _ => {
                if let Some(x) = go(lv) {
                    out.push(x);
                }
            }
        }
    }

    /// a procedural write of `lv`: not a net; recorded for the check of
    /// mixed continuous and procedural assignments
    fn proc_write(&mut self, lv: &LV, l: Loc) -> R<()> {
        let mut rs = Vec::new();
        self.lv_regions(lv, &mut rs);
        for (v, r) in rs {
            let var = &self.d.vars[v as usize];
            if var.is_net {
                return err(l, format!("procedural assignment to the net {}", var.name));
            }
            if self.in_vif_dispatch == 0 {
                self.drivers.entry(v).or_default().push((false, r, l));
            }
        }
        Ok(())
    }

    fn cont_assign(&mut self, sc: &ScopeRef, lv: LV, r: Expr, l: Loc) {
        let mut rs = Vec::new();
        self.lv_regions(&lv, &mut rs);
        for (v, rg) in rs {
            if !self.d.vars[v as usize].is_net || self.uwires.contains(&v) {
                self.drivers.entry(v).or_default().push((true, rg, l));
            }
        }
        // a constant driving a variable: the variable holds the value from
        // the start, so processes reading it at time zero see it whatever
        // the scheduling order (the driver process still runs)
        if let LV::Var(v) = &lv {
            let var = &self.d.vars[*v as usize];
            if !var.is_net && !var.is_array() && pure(&r) {
                if let Ok(c) = self.eval_const(&r) {
                    self.d.vars[*v as usize].init = c;
                }
            }
        }
        let mut reads = Vec::new();
        expr_reads(&r, &mut reads, &self.d);
        let body = Stmt::Assign(lv, r);
        let mut lr = Vec::new();
        stmt_reads(&body, &mut lr, &self.d);
        let sens = normalize_sens(lr);
        let name = format!("{}.assign", sc.borrow().path);
        self.add_proc(Proc { kind: PK::Assign, body, name, loc: l, sens: Some(sens), run_at_start: true });
    }

    /// The implicit sensitivity of always_comb / always_latch body `b`
    /// (IEEE 1800-2017 9.2.2.2.1): the longest static prefixes read in the
    /// block or in the functions it calls, less what the block writes (a
    /// vector partly written by the block stays in the list for its other
    /// bits). A vector read only through constant selects by a block whose
    /// runs can be observed (system tasks, $time, ...) is watched through a
    /// hidden net holding just the selected bits, so a change of other bits
    /// does not wake the block; other blocks watch the whole vector, which
    /// only adds runs that change nothing.
    fn comb_sens(&mut self, sc: &ScopeRef, b: &Stmt, all: Vec<Sens>, writes: &[Sens], l: Loc) -> Vec<Sens> {
        let mut rd = HashMap::new();
        let mut calls = Vec::new();
        let precise = bit_reads_s(b, &self.d, &mut rd, &mut calls);
        let observable = side_effects(b);
        // read inside the called functions: whole variables
        let mut fr = Vec::new();
        let mut fw = Vec::new();
        for f in calls {
            expr_reads(&Expr::new(EK::Call(f, vec![]), 1, false), &mut fr, &self.d);
            if let Some(func) = self.d.funcs.get(f as usize) {
                stmt_writes(&func.body, &mut fw, &self.d);
            }
        }
        let mut out = Vec::new();
        for s in all {
            if self.is_assert_ctl(s.var) {
                continue;
            }
            let v = s.var;
            let var = &self.d.vars[v as usize];
            let w = var.w as usize;
            let whole = !precise || s.elem.is_some() || var.is_array() || var.kind != VKind::Logic || w == 0 || w > 4096 || fr.iter().any(|x| x.var == v) || fw.iter().any(|x| x.var == v);
            if whole {
                if !writes.iter().any(|x| x.var == v) {
                    out.push(s);
                }
                continue;
            }
            let mut m = rd.get(&v).cloned().unwrap_or_else(|| vec![true; w]);
            stmt_lvs(b, &mut |lv| {
                if let Some(wm) = lv_mask(lv, v, w as u32) {
                    for (a, x) in m.iter_mut().zip(wm) {
                        *a &= !x;
                    }
                }
            });
            if !m.iter().any(|x| *x) {
                continue;
            }
            if m.iter().all(|x| *x) || !observable {
                // (extra runs of a block without side effects change
                // nothing: its own writes do not wake it again)
                out.push(s);
                continue;
            }
            let h = self.sens_net(sc, v, &m, l);
            out.push(Sens { var: h, edge: Edge::Any, elem: None });
        }
        normalize_sens(out)
    }

    /// a hidden net continuously assigned the bits `m` of vector `v`
    fn sens_net(&mut self, sc: &ScopeRef, v: VarId, m: &[bool], l: Loc) -> VarId {
        if let Some(&h) = self.sens_nets.get(&(v, m.to_vec())) {
            return h;
        }
        let var = &self.d.vars[v as usize];
        let (vw, name) = (var.w, var.name.clone());
        // runs of selected bits, most significant first
        let mut parts = Vec::new();
        let mut b = m.len();
        while b > 0 {
            if !m[b - 1] {
                b -= 1;
                continue;
            }
            let hi = b;
            while b > 0 && m[b - 1] {
                b -= 1;
            }
            let n = (hi - b) as u32;
            parts.push(Expr::new(EK::Slice { base: Box::new(Expr::new(EK::Var(v), vw, false)), idx: None, mul: 0, c: b as i64 }, n, false));
        }
        let w: u32 = parts.iter().map(|x| x.w).sum();
        let r = if parts.len() == 1 { parts.pop().unwrap() } else { Expr::new(EK::Concat(parts), w, false) };
        self.tmp_count += 1;
        let h = self.make_var(sc, &format!("{}$sens{}", name, self.tmp_count), &Rc::new(Ty::bits(w, false, false)), vec![], true, l);
        self.d.vars[h as usize].init = V::xall(w);
        self.cont_assign(sc, LV::Var(h), r, l);
        self.sens_nets.insert((v, m.to_vec()), h);
        h
    }

    fn always(&mut self, sc: &ScopeRef, kind: &str, body: &ast::Stmt) -> R<()> {
        // the event control of a clocked always block clocks $past/$rose/... inside it
        let prev_ev = std::mem::replace(&mut self.sva.proc_ev, elab_sva::proc_clock(body));
        let b = self.stmt(sc, body);
        self.sva.proc_ev = prev_ev;
        let b = b?;
        let name = format!("{}.{}", sc.borrow().path, kind);
        let mut inner = &b;
        while let Stmt::Line(_, s) = inner {
            inner = s;
        }
        let timing = has_timing_f(&b, &self.d.funcs);
        if (kind == "always_comb" || kind == "always_latch") && !timing {
            let mut all = Vec::new();
            stmt_reads(&b, &mut all, &self.d);
            let all = normalize_sens(all);
            let mut writes = Vec::new();
            stmt_writes(&b, &mut writes, &self.d);
            // variables written in the block (loop variables, intermediates)
            // are not part of the implicit sensitivity (IEEE 1800 9.2.2.2);
            // with no other reads the block runs once at time zero only
            let sens = self.comb_sens(sc, &b, all, &writes, body.loc);
            self.add_proc(Proc { kind: if kind == "always_comb" { PK::Comb } else { PK::Latch }, body: b, name, loc: body.loc, sens: Some(sens), run_at_start: true });
            return Ok(());
        }
        if let Stmt::Timed(Timing::Event(evs), ib) = inner {
            let static_ok = !has_timing_f(ib, &self.d.funcs) && evs.iter().all(|t| matches!(t.e.k, EK::Var(_)) && t.iff.is_none());
            if static_ok {
                let sens: Vec<Sens> = evs
                    .iter()
                    .map(|t| match t.e.k {
                        EK::Var(v) => Sens { var: v, edge: t.edge, elem: None },
                        _ => unreachable!(),
                    })
                    .collect();
                let pk = if kind == "always_ff" { PK::Ff } else { PK::Always };
                // @(*) with an empty read set: never triggers
                self.add_proc(Proc { kind: pk, body: (**ib).clone(), name, loc: body.loc, sens: Some(normalize_sens_keep_edges(sens)), run_at_start: false });
                return Ok(());
            }
        }
        self.add_proc(Proc { kind: PK::Always, body: b, name, loc: body.loc, sens: None, run_at_start: true });
        Ok(())
    }

    fn instance(&mut self, sc: &ScopeRef, i: &ast::Inst) -> R<()> {
        if let Some((a, b)) = &i.range {
            // instance array: expand into name[k]
            let a = self.const_int(sc, a)?;
            let b = self.const_int(sc, b)?;
            let (lo, hi) = (a.min(b), a.max(b));
            let idx: Vec<i64> = if a >= b { (lo..=hi).rev().collect() } else { (lo..=hi).collect() };
            self.inst_arr.insert(hname(sc, &i.iname), idx);
            for k in lo..=hi {
                let mut ii = i.clone();
                ii.range = None;
                ii.iname = format!("{}[{}]", i.iname, k);
                // a connection as wide as the port goes to every instance; one n
                // times as wide is split, the left index taking the most
                // significant bits (IEEE 1800-2017 23.3.3.5, 28.3.6)
                self.inst_split = Some((if a >= b { k - b } else { b - k }, hi - lo + 1));
                self.instance(sc, &ii)?;
            }
            return Ok(());
        }
        let split = self.inst_split.take();
        let bound = self.config_bind(sc, i)?;
        let mname = bound.as_ref().map_or(&i.mname, |b| &b.key).clone();
        let m = match self.modules.get(&mname) {
            Some(m) => m.clone(),
            None => return err(i.loc, format!("unknown module {}", i.mname)),
        };
        if let Some(u) = &m.udp {
            if let Some((k, n)) = split {
                // the ports of a UDP are single bits
                let mut ii = i.clone();
                for c in ii.conns.iter_mut() {
                    match c {
                        Conn::Named(_, Some(e)) | Conn::Positional(e) => *e = self.split_conn(sc, e, k, n, 1),
                        _ => {}
                    }
                }
                return self.udp_instance(sc, u, &ii);
            }
            return self.udp_instance(sc, u, i);
        }
        let mut overrides = Vec::new();
        let mut pos = 0;
        for (n, e) in &i.params {
            let arr = self.is_array_param(&mname, n, pos);
            if n.is_none() {
                pos += 1;
            }
            let v = match &e.k {
                _ if arr => OverrideVal::Arr(e.clone(), sc.clone()),
                AK::Type(dt) => OverrideVal::Type(self.resolve_type(sc, dt)?),
                AK::Id(nm) if matches!(lookup(sc, nm), Some(Sym::Type(_))) => match lookup(sc, nm) {
                    Some(Sym::Type(t)) => OverrideVal::Type(t),
                    _ => unreachable!(),
                },
                _ => {
                    let x = self.expr(sc, e)?;
                    OverrideVal::Val(if x.real { x } else { self_det(x) })
                }
            };
            overrides.push((n.clone(), v));
        }
        if let Some(ps) = bound.and_then(|b| b.params) {
            // `use #(...)` of a configuration (33.4.3)
            if ps.is_empty() {
                overrides.clear();
            }
            // (the instance can give them by position)
            let names: Vec<&ast::Param> = m.params.iter().chain(m.items.iter().filter_map(|i| if let Item::Param(p) = i { Some(p) } else { None })).filter(|p| !p.local).collect();
            let mut pos = 0;
            for o in overrides.iter_mut().filter(|o| o.0.is_none()) {
                o.0 = names.get(pos).map(|p| p.name.clone());
                pos += 1;
            }
            for (n, v) in ps {
                overrides.retain(|o| o.0.as_ref() != Some(&n));
                if let Some(v) = v {
                    overrides.push((Some(n), v));
                }
            }
        }
        let chk = self.chk.scope.take();
        let parent = match &chk {
            Some(c) => Some(&c.parent),
            None => self.nested_units.contains(&i.mname).then_some(sc),
        };
        let csc = new_scope(parent, &hname(sc, &i.iname));
        if let Some(c) = chk {
            csc.borrow_mut().tbl.extend(c.syms);
        }
        sc.borrow_mut().tbl.insert(i.iname.clone(), Sym::Scope(csc.clone()));
        self.path_scopes.insert(csc.borrow().path.clone(), csc.clone());
        self.sdf_note_inst(sc, &csc, &i.iname);
        // interface ports: resolve connections to interface scopes first
        let mut ifp = HashMap::new();
        let mut conns: Vec<(String, Option<ast::Expr>)> = Vec::new();
        let mut pos = 0;
        // a port is connected by its external name; the connection list is
        // keyed by the internal name (by `{` and the external name for a
        // concatenation port, split into its members below)
        let port_ext = |p: &ast::Port| p.ext.clone().unwrap_or_else(|| p.name.clone());
        let port_key = |p: &ast::Port| if p.members.is_empty() { p.name.clone() } else { format!("{{{}", p.ext.as_deref().unwrap_or("")) };
        // with a relaxed declaration order, `.*` comes last (it also sees
        // the implicit nets of the connections after it)
        let mut order: Vec<&Conn> = i.conns.iter().filter(|c| !(self.relaxed_order && matches!(c, Conn::Wild))).collect();
        if self.relaxed_order {
            order.extend(i.conns.iter().filter(|c| matches!(c, Conn::Wild)));
        }
        for c in order {
            match c {
                Conn::Named(n, e) => {
                    let Some(p) = m.ports.iter().find(|p| port_ext(p) == *n) else {
                        return err(i.loc, format!("module {} has no port {}", i.mname, n));
                    };
                    // an undeclared identifier connected to a port is an
                    // implicit net (IEEE 1800-2017 6.10)
                    if let (Some(e), None) = (e, &p.iface) {
                        self.implicit_net(sc, e)?;
                    }
                    conns.push((port_key(p), e.clone()))
                }
                Conn::Positional(e) => {
                    let p = m.ports.get(pos).ok_or_else(|| ElabError { loc: i.loc, msg: "too many port connections".into() })?;
                    pos += 1;
                    if p.iface.is_none() {
                        self.implicit_net(sc, e)?;
                    }
                    conns.push((port_key(p), Some(e.clone())));
                }
                // a blank ordered connection: like an omitted port, an input
                // with a default value takes it (IEEE 1800-2017 23.2.2.4)
                Conn::Empty => {
                    if pos >= m.ports.len() {
                        return err(i.loc, "too many port connections");
                    }
                    pos += 1;
                }
                Conn::Wild => {
                    for p in &m.ports {
                        let x = port_ext(p);
                        // only names declared before the instance (and the
                        // implicit nets of the connections before `.*`)
                        if conns.iter().any(|(n, _)| *n == port_key(p)) || i.conns.iter().any(|c| matches!(c, Conn::Named(n, _) if *n == x)) {
                            continue;
                        }
                        match lookup_by_ord(sc, &x, &|_| true, !self.relaxed_order) {
                            Some(Sym::Type(_)) => return err(i.loc, format!("{} is a type and cannot be connected to port {} by .*", x, x)),
                            Some(_) => conns.push((port_key(p), Some(ast::mk(AK::Id(x), i.loc)))),
                            // a port left unconnected by `.*` takes its
                            // default value; without one there must be a
                            // name to connect (IEEE 1800-2017 23.3.2.4)
                            None if p.default.is_none() && p.iface.is_none() && !x.is_empty() => {
                                return err(i.loc, format!("no net or variable {} declared before the instance to connect to port {} by .*", x, x));
                            }
                            None => {}
                        }
                    }
                }
            }
        }
        for p in &m.ports {
            if p.iface.is_some() {
                let e = conns.iter().find(|(n, _)| *n == p.name).and_then(|(_, e)| e.clone());
                let e = match e {
                    Some(e) => e,
                    None => return err(i.loc, format!("interface port {} is not connected", p.name)),
                };
                if !p.udims.is_empty() {
                    match self.iface_array_of(sc, &e) {
                        Some(v) => {
                            ifp.insert(p.name.clone(), v);
                        }
                        None => return err(e.loc, format!("{} is not an interface instance array", show_name(&e))),
                    }
                    continue;
                }
                match self.scope_of(sc, &e)? {
                    Some(s) => {
                        ifp.insert(p.name.clone(), vec![s]);
                    }
                    None => return err(e.loc, format!("{} is not an interface instance", show_name(&e))),
                }
            }
        }
        let mut alias = HashMap::new();
        for (n, e) in &conns {
            if let Some(Some(pv)) = e.as_ref().map(|e| self.whole_var(sc, e)) {
                // an SDF load port keeps its own net (and a delay node)
                if !self.sdf_load(&csc, n) {
                    alias.insert(n.clone(), pv);
                }
            }
        }
        let saved = std::mem::replace(&mut self.port_alias, alias);
        let ports = self.elab_module(&m, &csc, &overrides, ifp, i.loc);
        self.port_alias = saved;
        let ports = ports?;
        // a concatenation port: each member takes its slice of the
        // connection (IEEE 1800-2017 23.2.2.1, 23.3.3)
        let conns: Vec<(String, Option<ast::Expr>)> = {
            let mut out = Vec::new();
            for (n, e) in conns {
                let Some(p) = n.strip_prefix('{').and_then(|x| m.ports.iter().find(|p| !p.members.is_empty() && p.ext.as_deref().unwrap_or("") == x)) else {
                    out.push((n, e));
                    continue;
                };
                let widths: Vec<i64> = p.members.iter().map(|mn| ports.iter().find(|q| q.0 == *mn).and_then(|q| q.2).map_or(1, |v| self.d.vars[v as usize].w as i64)).collect();
                let mut lo: i64 = widths.iter().sum();
                for (mn, w) in p.members.iter().zip(&widths) {
                    lo -= w;
                    let sub = match &e {
                        Some(e) => {
                            let s = self.conn_slice(sc, e, lo, lo + w - 1);
                            Some(s.unwrap_or_else(|| {
                                let l = e.loc;
                                let num = |x: i64| ast::mk(AK::Num(crate::parser::parse_number(l, &x.to_string()).unwrap()), l);
                                ast::mk(AK::Range(Box::new(e.clone()), Box::new(num(lo + w - 1)), Box::new(num(lo))), l)
                            }))
                        }
                        None => None,
                    };
                    out.push((mn.clone(), sub));
                }
            }
            out
        };
        // ports named in the connections (an explicitly empty `.p()` too)
        let named: std::collections::HashSet<String> = conns.iter().map(|(n, _)| n.clone()).collect();
        let connected: std::collections::HashSet<String> = conns.iter().filter(|(_, e)| e.is_some()).map(|(n, _)| n.clone()).collect();
        for (pname, e) in conns {
            let e = match e {
                Some(e) => e,
                None => continue,
            };
            let (d, pv) = match ports.iter().find(|p| p.0 == pname) {
                Some((_, d, pv)) => (*d, *pv),
                None => return err(i.loc, format!("module {} has no port {}", i.mname, pname)),
            };
            let pv = match pv {
                Some(v) => v,
                None => continue, // interface
            };
            if split.is_none() {
                self.interconnect_type(sc, &e, pv);
            }
            self.lint_port(sc, i, &pname, d, pv, &e, split.is_some());
            if self.d.vars[pv as usize].is_array() {
                self.array_port(sc, &csc, d, pv, &pname, &e, split.is_some(), i.loc)?;
                continue;
            }
            let e = match split {
                Some((k, n)) => self.split_conn(sc, &e, k, n, self.d.vars[pv as usize].w as i64),
                None => e,
            };
            if d == "input" {
                if self.whole_var(sc, &e) == Some(pv) {
                    continue; // aliased
                }
                let t = self.var_ty[pv as usize].clone();
                let r = self.assign_rhs(sc, &LV::Var(pv), &t, &e)?;
                let load = self.sdf_load(&csc, &pname);
                match self.sdf_input(&csc, &pname, pv, &r, load, i.loc) {
                    Some(h) => self.cont_assign(&csc, LV::Var(h), r, i.loc),
                    None => {
                        self.cont_assign(&csc, LV::Var(pv), r, i.loc);
                        self.note_input_conn(sc, &e, pv);
                    }
                }
            } else {
                if d == "output" {
                    self.output_enum_check(sc, &csc, &m, &pname, &e, i)?;
                }
                if self.whole_var(sc, &e) == Some(pv) {
                    continue; // aliased (inout, output net)
                }
                if d == "inout" && self.inout_tran(sc, &e, pv)? {
                    continue;
                }
                let (lv, t) = self.lval_implicit(sc, &e, i.loc)?;
                let load = d == "output" && self.sdf_load(&csc, &pname);
                let h = self.sdf_output(&csc, &pname, pv, &lv, load, i.loc);
                let (pe, _) = self.var_expr(h.unwrap_or(pv));
                let r = if t.kind == VKind::Real { to_real(pe) } else { elab_str::to_target(pe, t.kind == VKind::Str, t.w) };
                self.cont_assign(sc, lv.clone(), r, i.loc);
                if d == "output" && h.is_none() {
                    self.note_port_conn(pv, &lv, false);
                }
            }
        }
        if crate::lint::on() {
            for p in m.ports.iter().filter(|p| !named.contains(&p.name) && p.default.is_none()) {
                if ports.iter().any(|q| q.0 == p.name && q.1 == "input") {
                    crate::lint::warn(i.loc, "port-unconnected", format!("input port {} of {} ({}) is not connected", p.name, i.iname, i.mname));
                }
            }
        }
        self.pull_unconnected(&m, &csc, &ports, &connected, i.loc)?;
        // default values of the input ports left out of the connections
        // (omitted trailing ordered ports included; an explicitly empty
        // `.p()` leaves the port unconnected, IEEE 1800-2017 23.2.2.4)
        for p in &m.ports {
            if let Some(def) = &p.default {
                if !named.contains(&p.name) {
                    if let Some(Sym::Var(v)) = lookup(&csc, &p.name) {
                        let t = self.var_ty[v as usize].clone();
                        if self.d.vars[v as usize].is_array() && t.cont.is_none() {
                            // an unpacked array port: one default per element
                            let udims = self.d.vars[v as usize].udims.clone();
                            let mut vals = Vec::new();
                            self.uarray_elems(&csc, &udims, &t, def, &mut vals)?;
                            for (ix, r) in all_indices(&udims).into_iter().zip(vals) {
                                self.cont_assign(&csc, LV::Elem(v, ix.iter().map(|i| Expr::int32(*i)).collect()), r, i.loc);
                            }
                            continue;
                        }
                        let r = self.assign_rhs(&csc, &LV::Var(v), &t, def)?;
                        // a constant expression (IEEE 1800-2017 23.2.2.4)
                        let mut reads = Vec::new();
                        expr_reads(&r, &mut reads, &self.d);
                        if reads.iter().any(|x| !self.const_vars.contains(&x.var)) {
                            return err(def.loc, format!("the default value of port {} is not a constant expression", p.name));
                        }
                        self.cont_assign(&csc, LV::Var(v), r, i.loc);
                    }
                }
            }
        }
        Ok(())
    }

    /// the connection of an unpacked array port `pv` (IEEE 1800-2017
    /// 23.3.3.6): the actual is an unpacked array with as many elements,
    /// connected element by element in row-major order by continuous
    /// assignments (into the port for an input, out of it otherwise)
    #[allow(clippy::too_many_arguments)]
    fn array_port(&mut self, sc: &ScopeRef, csc: &ScopeRef, d: &str, pv: VarId, pname: &str, e: &ast::Expr, split: bool, l: Loc) -> R<()> {
        let pvar = self.d.vars[pv as usize].clone();
        let n = pvar.elems();
        let av = match self.whole_array(sc, e)? {
            Some(av) if !split => av,
            _ => return err(e.loc, format!("the unpacked array port {} needs an unpacked array of {} elements", pname, n)),
        };
        let avar = self.d.vars[av as usize].clone();
        if avar.elems() != n {
            return err(e.loc, format!("unpacked array port {} of {} elements connected to {} of {} elements", pname, n, avar.name, avar.elems()));
        }
        let (pt, at) = (self.var_ty[pv as usize].clone(), self.var_ty[av as usize].clone());
        let plain = |t: &Ty| t.cont.is_none() && t.cls.is_none() && t.vif.is_none() && matches!(t.kind, VKind::Logic | VKind::Real);
        if !plain(&pt) || !plain(&at) || pvar.ct.is_some() || avar.ct.is_some() {
            return err(e.loc, format!("unpacked array port {} of this type is not supported", pname));
        }
        let (pix, aix) = (all_indices(&pvar.udims), all_indices(&avar.udims));
        let elem = |el: &Self, v: VarId, ix: &[i64]| {
            let (mut x, _) = el.var_expr(v);
            x.k = EK::Elem(v, ix.iter().map(|i| Expr::int32(*i)).collect());
            x
        };
        let conv = |x: Expr, t: &Ty, w: u32| if t.kind == VKind::Real { to_real(x) } else { elab_str::to_target(x, t.kind == VKind::Str, w) };
        for (px, ax) in pix.iter().zip(aix.iter()) {
            if d == "input" {
                let r = conv(elem(self, av, ax), &pt, pvar.w);
                self.cont_assign(csc, LV::Elem(pv, px.iter().map(|i| Expr::int32(*i)).collect()), r, l);
            } else {
                let r = conv(elem(self, pv, px), &at, avar.w);
                self.cont_assign(sc, LV::Elem(av, ax.iter().map(|i| Expr::int32(*i)).collect()), r, l);
            }
        }
        Ok(())
    }

    /// An inout port net connected to a net or a constant part-select of
    /// one: the two are the same net (IEEE 1800-2017 23.3.3.7), joined
    /// like a `tran` so that drivers on both sides are resolved together
    /// and the other bits of the outer net are left alone.
    fn inout_tran(&mut self, sc: &ScopeRef, e: &ast::Expr, pv: VarId) -> R<bool> {
        let pvar = &self.d.vars[pv as usize];
        if !pvar.is_net || pvar.kind != VKind::Logic || pvar.is_array() {
            return Ok(false);
        }
        let pw = pvar.w;
        let (lv, _) = match self.lval(sc, e) {
            Ok(x) => x,
            Err(_) => return Ok(false),
        };
        let (v, lo, w) = match lv {
            LV::Var(v) => (v, 0, self.d.vars[v as usize].w),
            LV::Slice { base, idx: None, c, w, .. } if c >= 0 => match *base {
                LV::Var(v) => (v, c as u32, w),
                _ => return Ok(false),
            },
            _ => return Ok(false),
        };
        let var = &self.d.vars[v as usize];
        if !var.is_net || var.kind != VKind::Logic || var.is_array() || w != pw || v == pv {
            return Ok(false);
        }
        self.switches.push((crate::switch::SwKind::Tran, (pv, 0), (v, lo), w, None));
        Ok(true)
    }

    /// the elements, left to right, of the instance array (or interface port
    /// array) that a connection expression names as a whole
    fn iface_array_of(&self, sc: &ScopeRef, e: &ast::Expr) -> Option<Vec<ScopeRef>> {
        let AK::Id(n) = &e.k else { return None };
        let pre = format!("{}[", n);
        let mut cur = Some(sc.clone());
        while let Some(s) = cur {
            let b = s.borrow();
            if b.tbl.keys().any(|k| k.starts_with(&pre)) {
                let idx = self.inst_arr.get(&hname(&s, n))?;
                return idx
                    .iter()
                    .map(|k| match b.tbl.get(&format!("{}[{}]", n, k)) {
                        Some(Sym::Scope(c)) => Some(c.clone()),
                        _ => None,
                    })
                    .collect();
            }
            cur = b.parent.clone();
        }
        None
    }

    /// the variable a connection expression names as a whole, if it is a plain identifier
    fn whole_var(&self, sc: &ScopeRef, e: &ast::Expr) -> Option<VarId> {
        match &e.k {
            AK::Id(n) => match lookup(sc, n) {
                Some(Sym::Var(v)) if !self.d.vars[v as usize].is_array() => Some(v),
                _ => None,
            },
            _ => None,
        }
    }

    /// the k-th of n slices (counted from the least significant bit) of a
    /// connection to an instance array, if it is n times as wide as the port
    fn split_conn(&mut self, sc: &ScopeRef, e: &ast::Expr, k: i64, n: i64, pw: i64) -> ast::Expr {
        let w = match self.expr(sc, e) {
            Ok(x) => x.w as i64,
            Err(_) => return e.clone(),
        };
        if n == 1 || w != n * pw {
            return e.clone();
        }
        match self.conn_slice(sc, e, k * pw, (k + 1) * pw - 1) {
            Some(x) => x,
            None => {
                // not a vector variable, part-select or concatenation of them
                let l = e.loc;
                let num = |x: i64| ast::mk(AK::Num(crate::parser::parse_number(l, &x.to_string()).unwrap()), l);
                ast::mk(AK::Range(Box::new(e.clone()), Box::new(num((k + 1) * pw - 1)), Box::new(num(k * pw))), l)
            }
        }
    }

    /// bits lo..=hi (positions from the least significant bit) of a connection
    /// expression, as a part-select of the variables it names
    fn conn_slice(&mut self, sc: &ScopeRef, e: &ast::Expr, lo: i64, hi: i64) -> Option<ast::Expr> {
        let l = e.loc;
        let num = |x: i64| ast::mk(AK::Num(crate::parser::parse_number(l, &x.to_string()).unwrap()), l);
        // index of bit position p in a range [left:right]
        let at = |left: i64, right: i64, p: i64| if left >= right { right + p } else { right - p };
        let w = self.expr(sc, e).ok()?.w as i64;
        if lo == 0 && hi == w - 1 {
            return Some(e.clone());
        }
        match &e.k {
            AK::Concat(items) => {
                let mut ws = Vec::new();
                for x in items {
                    ws.push(self.expr(sc, x).ok()?.w as i64);
                }
                let mut top = ws.iter().sum::<i64>();
                let mut parts = Vec::new();
                for (x, iw) in items.iter().zip(ws) {
                    let base = top - iw;
                    let (a, b) = (lo.max(base), hi.min(top - 1));
                    if a <= b {
                        parts.push(self.conn_slice(sc, x, a - base, b - base)?);
                    }
                    top = base;
                }
                Some(if parts.len() == 1 { parts.pop()? } else { ast::mk(AK::Concat(parts), l) })
            }
            AK::Range(b, x, y) => {
                let (x, y) = (self.const_int(sc, x).ok()?, self.const_int(sc, y).ok()?);
                Some(ast::mk(AK::Range(b.clone(), Box::new(num(at(x, y, hi))), Box::new(num(at(x, y, lo)))), l))
            }
            _ => {
                let (x, t) = self.select(sc, e).ok()?;
                match t.dims.as_slice() {
                    [(left, right)] if (left - right).abs() + 1 == x.w as i64 => {
                        let (left, right) = (*left, *right);
                        Some(ast::mk(AK::Range(Box::new(e.clone()), Box::new(num(at(left, right, hi))), Box::new(num(at(left, right, lo)))), l))
                    }
                    // a multidimensional packed array: the slices of its elements
                    [(left, right), ..] if t.un.is_empty() && x.w as i64 % ((left - right).abs() + 1) == 0 => {
                        let (left, right) = (*left, *right);
                        let ew = x.w as i64 / ((left - right).abs() + 1);
                        let mut parts = Vec::new();
                        for j in (lo / ew..=hi / ew).rev() {
                            let el = ast::mk(AK::Index(Box::new(e.clone()), Box::new(num(at(left, right, j)))), l);
                            parts.push(self.conn_slice(sc, &el, lo.max(j * ew) - j * ew, hi.min(j * ew + ew - 1) - j * ew)?);
                        }
                        Some(if parts.len() == 1 { parts.pop()? } else { ast::mk(AK::Concat(parts), l) })
                    }
                    _ => None,
                }
            }
        }
    }

    // ------------------------------------------------------------ top level

    pub fn elaborate(&mut self, mods: &[Module], top: Option<&str>, files: Vec<String>) -> R<()> {
        self.d.files = files;
        self.forced_names = crate::check::forced_names(mods);
        {
            // pseudo variable standing for the heap (waits on class properties etc.)
            let hs = new_scope(None, "");
            let t = Rc::new(Ty::bits(1, false, true));
            let hv = self.make_var(&hs, "$heap", &t, vec![], false, Loc::default());
            self.d.heap_var = Some(hv);
            let ev = self.make_var(&hs, "$events", &t, vec![], false, Loc::default());
            self.d.ev_var = Some(ev);
        }
        for m in mods {
            if m.kind != UnitKind::Package {
                // a source-file module takes precedence over a library one
                let from_lib = self.lib_files.contains(&(m.loc.file as usize));
                if from_lib && self.modules.get(&m.name).is_some_and(|o| !self.lib_files.contains(&(o.loc.file as usize))) {
                    continue;
                }
                if !from_lib || !self.modules.contains_key(&m.name) {
                    self.modules.insert(m.name.clone(), Rc::new(m.clone()));
                }
            }
        }
        self.register_cells(mods);
        // one simulation tick: the finest precision of all modules
        self.prec = mods.iter().map(|m| m.ts.unwrap_or((0, 0)).1).min().unwrap_or(0);
        self.d.precision = self.prec;
        self.d.specify.precision = self.prec;
        self.d.specify.enabled = self.specify;
        self.sdf_prescan(mods);
        // packages and the compilation-unit items ($unit, one module per run
        // of items between packages) in source order; the $unit scope exists
        // from the start so that every package sees it. An import in $unit
        // of a package not declared yet is resolved once all packages exist.
        let mut unit_imports = Vec::new();
        self.unit_order_init(mods);
        if let Some(u) = mods.iter().find(|m| m.name == "$unit") {
            self.elab_package(&Module { items: vec![], ..u.clone() })?;
        }
        for m in mods {
            if m.kind == UnitKind::Package {
                if m.name == "$unit" {
                    let usc = self.unit.clone().unwrap();
                    let mut items = Vec::new();
                    for it in &m.items {
                        match it {
                            Item::Import(p, n, l) if !self.packages.contains_key(p) => unit_imports.push((p.clone(), n.clone(), *l)),
                            Item::Import(p, n, l) => self.import(&usc, p, n.as_deref(), *l, None)?,
                            _ => items.push(it.clone()),
                        }
                    }
                    self.elab_items(&usc, &items, &HashMap::new(), &mut HashMap::new())?;
                } else {
                    self.elab_package(m)?;
                }
            }
        }
        if let Some(u) = self.unit.clone() {
            for (p, n, l) in unit_imports {
                self.import(&u, &p, n.as_deref(), l, None)?;
            }
        }
        let mut instantiated = std::collections::HashSet::new();
        fn scan(items: &[Item], out: &mut std::collections::HashSet<String>) {
            for it in items {
                match it {
                    Item::Inst(i) => {
                        out.insert(i.mname.clone());
                    }
                    Item::GenFor(g) => scan(&g.items, out),
                    Item::GenIf(_, a, b) => {
                        scan(&a.items, out);
                        if let Some(b) = b {
                            scan(&b.items, out);
                        }
                    }
                    Item::GenCase(_, l) => {
                        for (_, b) in l {
                            scan(&b.items, out)
                        }
                    }
                    Item::GenBlock(b) => scan(&b.items, out),
                    Item::Bind(_, _, l, _) => {
                        for i in l {
                            if let Item::Inst(i) = i {
                                out.insert(i.mname.clone());
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        for m in mods {
            scan(&m.items, &mut instantiated);
        }
        let tops: Vec<Rc<Module>> = match top {
            Some(t) => self.named_tops(t)?,
            None => mods
                .iter()
                .filter(|m| matches!(m.kind, UnitKind::Module | UnitKind::Program) && !instantiated.contains(&m.name) && self.is_default_cell(m) && !self.lib_files.contains(&(m.loc.file as usize)))
                .map(|m| self.modules[&m.name].clone())
                .collect(),
        };
        if tops.is_empty() && !self.allow_no_top {
            return err(Loc::default(), "no top-level module");
        }
        if tops.is_empty() {
            self.check_all_methods = true;
            // nothing calls the package and compilation-unit subroutines:
            // check every body
            let mut pk: Vec<(String, ScopeRef)> = self.packages.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            pk.sort_by(|a, b| a.0.cmp(&b.0));
            for (_, sc) in pk {
                let mut fs: Vec<(String, Rc<RefCell<FEntry>>)> = sc
                    .borrow()
                    .tbl
                    .iter()
                    .filter_map(|(k, x)| match x {
                        Sym::Func(f) if f.borrow().cls.is_none() && Rc::ptr_eq(&f.borrow().scope, &sc) => Some((k.clone(), f.clone())),
                        _ => None,
                    })
                    .collect();
                fs.sort_by(|a, b| a.0.cmp(&b.0));
                for (_, fe) in fs {
                    if self.dpi.import_of(&fe.borrow().def).is_none() {
                        self.func_ir(&fe)?;
                    }
                }
            }
        }
        // create the top scopes first so that cross-top hierarchical references resolve
        let mut scs = Vec::new();
        for m in &tops {
            let sc = new_scope(None, &m.name);
            self.tops.insert(m.name.clone(), sc.clone());
            self.path_scopes.insert(sc.borrow().path.clone(), sc.clone());
            scs.push(sc);
        }
        for m in mods.iter().filter(|m| m.name == "$unit") {
            self.register_binds(None, &m.items);
        }
        // command-line parameter overrides act like defparams of the tops
        for (n, v) in std::mem::take(&mut self.cli_params) {
            let x = match cli_param_value(&v) {
                Some(x) => x,
                None => return err(Loc::default(), format!("bad parameter value {}={}", n, v)),
            };
            if n.contains('.') {
                self.defparams.insert(n, OverrideVal::Val(x));
            } else {
                for m in &tops {
                    self.defparams.insert(format!("{}.{}", m.name, n), OverrideVal::Val(x.clone()));
                }
            }
        }
        for (m, sc) in tops.iter().zip(scs.iter()) {
            let ports = match self.elab_module(m, sc, &[], HashMap::new(), m.loc) {
                Err(e) if crate::diag::push(e.loc, &e.msg) => continue,
                r => r?,
            };
            let _ = ports;
        }
        if crate::diag::count() > 0 {
            // (the checks below would see an incomplete design)
            return err(Loc::default(), "");
        }
        self.binds_done()?;
        self.configs_done();
        for k in self.defparams.keys() {
            if !self.used_defparams.contains(k) {
                self.d.notes.push(format!("defparam {} does not name a parameter", k));
            }
        }
        if let Some(k) = self.local_defparam.take() {
            let l = self.defparam_locs.get(&k).copied().unwrap_or_default();
            return err(l, format!("defparam {}: a local parameter cannot be overridden", k));
        }
        self.vif_inits_of(None)?;
        self.check_drivers()?;
        self.resolve_nets()?;
        self.dpi_finalize()?;
        self.finalize_classes()?;
        for (n, (k, l)) in &self.vif_used {
            if self.vif_insts.get(n).map_or(0, |v| v.len()) > *k {
                return err(*l, format!("virtual interface access elaborated before all instances of interface {} (declare the instances earlier)", n));
            }
        }
        for (b, cands, l) in std::mem::take(&mut self.pending_disables) {
            match cands.iter().find_map(|c| self.block_paths.get(c)) {
                Some(r) => {
                    self.d.block_alias.insert(b, *r);
                }
                None => self.d.notes.push(format!("line {}: disable {} ignored (no such block or task)", l.line, cands.last().unwrap())),
            }
        }
        self.record_var_decls();
        self.d.top = tops.iter().map(|m| m.name.clone()).collect::<Vec<_>>().join(",");
        Ok(())
    }
}

// ------------------------------------------------------------------ nets, gates, primitives

/// net type codes understood by `$__resolve`
fn net_code(k: &str) -> i64 {
    match k {
        "wand" | "triand" => 1,
        "wor" | "trior" => 2,
        "tri0" => 3,
        "tri1" => 4,
        "supply0" => 5,
        "supply1" => 6,
        "trireg" => 7,
        _ => 0,
    }
}

/// bits of `net` (width w) written through `lv`; None if lv does not write it
fn lv_mask(lv: &LV, net: VarId, w: u32) -> Option<Vec<bool>> {
    fn go(lv: &LV, net: VarId, w: u32) -> Option<(i64, u32, bool)> {
        // (offset, width, exact)
        match lv {
            LV::Var(v) if *v == net => Some((0, w, true)),
            LV::Var(_) => None,
            LV::Elem(v, _) if *v == net => Some((0, w, false)),
            LV::Elem(..) => None,
            LV::Slice { base, idx, c, w: sw, .. } => {
                let (o, _, ex) = go(base, net, w)?;
                if idx.is_some() || !ex {
                    Some((0, w, false))
                } else {
                    Some((o + c, *sw, true))
                }
            }
            LV::Concat(_) | LV::CElem(..) | LV::Prop(..) => None,
        }
    }
    match lv {
        LV::Concat(parts) => {
            let mut m: Option<Vec<bool>> = None;
            for (p, _) in parts {
                if let Some(pm) = lv_mask(p, net, w) {
                    let mm = m.get_or_insert_with(|| vec![false; w as usize]);
                    for (a, b) in mm.iter_mut().zip(pm) {
                        *a |= b;
                    }
                }
            }
            m
        }
        _ => go(lv, net, w).map(|(o, n, ex)| {
            if !ex {
                vec![true; w as usize]
            } else {
                (0..w as i64).map(|b| b >= o && b < o + n as i64).collect()
            }
        }),
    }
}

fn lv_rewrite(lv: &mut LV, net: VarId, drv: VarId) {
    match lv {
        LV::Var(v) if *v == net => *v = drv,
        LV::Slice { base, .. } => lv_rewrite(base, net, drv),
        LV::Concat(parts) => {
            for (p, _) in parts {
                lv_rewrite(p, net, drv)
            }
        }
        _ => {}
    }
}

fn stmt_lvs(s: &Stmt, f: &mut dyn FnMut(&LV)) {
    match s {
        Stmt::Assign(lv, _) | Stmt::Nba(lv, _, _) => f(lv),
        Stmt::Block(_, l) => l.iter().for_each(|x| stmt_lvs(x, f)),
        Stmt::Line(_, x) => stmt_lvs(x, f),
        Stmt::If(_, a, b) => {
            stmt_lvs(a, f);
            stmt_lvs(b, f)
        }
        _ => {}
    }
}

/// `e` with the node `target` (on its chain of selects / members) replaced by `with`
fn replace_node(e: &ast::Expr, target: *const ast::Expr, with: &ast::Expr) -> ast::Expr {
    if std::ptr::eq(e, target) {
        return with.clone();
    }
    let k = match &e.k {
        AK::Index(b, i) => AK::Index(Box::new(replace_node(b, target, with)), i.clone()),
        AK::Range(b, m, ls) => AK::Range(Box::new(replace_node(b, target, with)), m.clone(), ls.clone()),
        AK::IdxRange(b, st, wd, p) => AK::IdxRange(Box::new(replace_node(b, target, with)), st.clone(), wd.clone(), *p),
        AK::Member(b, f) => AK::Member(Box::new(replace_node(b, target, with)), f.clone()),
        k => k.clone(),
    };
    ast::Expr { k, ..e.clone() }
}

/// replace the `fork ... join_none` statements of a function body by
/// `$__spawn(k)` with the branches in `forks[k]`
/// a statement containing a fork
fn has_fork(s: &Stmt) -> bool {
    match s {
        Stmt::Fork(..) => true,
        Stmt::Block(_, l) => l.iter().any(has_fork),
        Stmt::If(_, a, b) => has_fork(a) || has_fork(b),
        Stmt::Case(_, _, arms, d) => arms.iter().any(|(_, x)| has_fork(x)) || has_fork(d),
        Stmt::For(a, _, b, c) => has_fork(a) || has_fork(b) || has_fork(c),
        Stmt::While(_, b) | Stmt::DoWhile(b, _) | Stmt::Repeat(_, b) | Stmt::Forever(b) | Stmt::Line(_, b) | Stmt::Timed(_, b) | Stmt::Wait(_, b) => has_fork(b),
        _ => false,
    }
}

/// `$__new_autos`: the running thread leaves the instances of automatic
/// variables `vs` it shares with threads it forked and gets new ones
fn new_autos(vs: &[VarId], l: Loc) -> Stmt {
    let args = vs.iter().map(|&v| SysArg::E(Expr::konst(32, false, V::from_u64(32, v as u64)))).collect();
    Stmt::Sys("$__new_autos".into(), args, "".into(), l)
}

fn spawn_forks(s: &mut Stmt, forks: &mut Vec<Vec<Stmt>>) {
    match s {
        Stmt::Fork(ForkKind::None, l) => {
            let k = forks.len();
            forks.push(std::mem::take(l));
            *s = Stmt::Sys("$__spawn".into(), vec![SysArg::E(Expr::int32(k as i64))], Rc::from(""), Loc::default());
        }
        Stmt::Block(_, l) => l.iter_mut().for_each(|x| spawn_forks(x, forks)),
        Stmt::If(_, a, b) => {
            spawn_forks(a, forks);
            spawn_forks(b, forks);
        }
        Stmt::Case(_, _, arms, d) => {
            arms.iter_mut().for_each(|(_, x)| spawn_forks(x, forks));
            spawn_forks(d, forks);
        }
        Stmt::For(a, _, b, c) => {
            spawn_forks(a, forks);
            spawn_forks(b, forks);
            spawn_forks(c, forks);
        }
        Stmt::While(_, b) | Stmt::DoWhile(b, _) | Stmt::Repeat(_, b) | Stmt::Line(_, b) => spawn_forks(b, forks),
        _ => {}
    }
}

fn stmt_rewrite(s: &mut Stmt, net: VarId, drv: VarId) {
    match s {
        Stmt::Assign(lv, _) | Stmt::Nba(lv, _, _) => lv_rewrite(lv, net, drv),
        Stmt::Block(_, l) => l.iter_mut().for_each(|x| stmt_rewrite(x, net, drv)),
        Stmt::Line(_, x) => stmt_rewrite(x, net, drv),
        Stmt::If(_, a, b) => {
            stmt_rewrite(a, net, drv);
            stmt_rewrite(b, net, drv)
        }
        _ => {}
    }
}

/// whether running `s` has effects other than its writes: system tasks,
/// or reading the time or a random generator
fn side_effects(s: &Stmt) -> bool {
    fn e_eff(e: &Expr) -> bool {
        match &e.k {
            EK::Sys(n, a) => matches!(n.as_str(), "$time" | "$stime" | "$realtime" | "$random" | "$urandom" | "$urandom_range") || n.starts_with("$dist_") || a.iter().any(e_eff),
            EK::Un(_, a) | EK::Ext(a) | EK::Repl(_, a) | EK::ToReal(a) | EK::FromReal(a) => e_eff(a),
            EK::Bin(_, a, b) => e_eff(a) || e_eff(b),
            EK::Cond(a, b, c) => e_eff(a) || e_eff(b) || e_eff(c),
            EK::Concat(l) | EK::Call(_, l) => l.iter().any(e_eff),
            EK::Slice { base, idx, .. } => e_eff(base) || idx.as_ref().map_or(false, |i| e_eff(i)),
            EK::Elem(_, l) => l.iter().any(e_eff),
            _ => false,
        }
    }
    match s {
        Stmt::Sys(n, ..) => !n.starts_with("$__"),
        Stmt::Block(_, l) => l.iter().any(side_effects),
        Stmt::Line(_, x) => side_effects(x),
        Stmt::Assign(_, e) | Stmt::Nba(_, e, _) => e_eff(e),
        Stmt::If(c, a, b) => e_eff(c) || side_effects(a) || side_effects(b),
        Stmt::Case(_, e, items, def) => e_eff(e) || items.iter().any(|(_, x)| side_effects(x)) || side_effects(def),
        Stmt::For(i, c, st, b) => side_effects(i) || c.as_ref().map_or(false, e_eff) || side_effects(st) || side_effects(b),
        Stmt::While(c, b) | Stmt::Repeat(c, b) | Stmt::DoWhile(b, c) => e_eff(c) || side_effects(b),
        _ => false,
    }
}

/// The bits of vectors read by statement `s` (see Elab::comb_sens): a
/// constant select of a variable reads its bits, any other use all of them
/// (arrays are not tracked); the functions called go to `calls`. False if
/// `s` holds something this analysis does not follow.
fn bit_reads_s(s: &Stmt, d: &Design, out: &mut HashMap<VarId, Vec<bool>>, calls: &mut Vec<FuncId>) -> bool {
    match s {
        Stmt::Block(_, l) => l.iter().all(|x| bit_reads_s(x, d, out, calls)),
        Stmt::Line(_, x) => bit_reads_s(x, d, out, calls),
        Stmt::Assign(lv, e) | Stmt::Nba(lv, e, None) => bit_reads_lv(lv, d, out, calls) && bit_reads_e(e, d, out, calls),
        Stmt::If(c, a, b) => bit_reads_e(c, d, out, calls) && bit_reads_s(a, d, out, calls) && bit_reads_s(b, d, out, calls),
        Stmt::Case(_, e, items, def) => {
            bit_reads_e(e, d, out, calls)
                && items.iter().all(|(xs, st)| {
                    xs.iter().all(|x| match x {
                        InsideItem::Val(a) => bit_reads_e(a, d, out, calls),
                        InsideItem::Range(a, b) => bit_reads_e(a, d, out, calls) && bit_reads_e(b, d, out, calls),
                    }) && bit_reads_s(st, d, out, calls)
                })
                && bit_reads_s(def, d, out, calls)
        }
        Stmt::For(i, c, st, body) => bit_reads_s(i, d, out, calls) && c.as_ref().map_or(true, |c| bit_reads_e(c, d, out, calls)) && bit_reads_s(st, d, out, calls) && bit_reads_s(body, d, out, calls),
        Stmt::While(c, body) | Stmt::Repeat(c, body) | Stmt::DoWhile(body, c) => bit_reads_e(c, d, out, calls) && bit_reads_s(body, d, out, calls),
        Stmt::Sys(_, args, ..) => args.iter().all(|a| match a {
            SysArg::E(e) => bit_reads_e(e, d, out, calls),
            _ => true,
        }),
        Stmt::Return(e) => e.as_ref().map_or(true, |e| bit_reads_e(e, d, out, calls)),
        Stmt::Break | Stmt::Continue | Stmt::Null => true,
        _ => false,
    }
}

fn bit_reads_lv(lv: &LV, d: &Design, out: &mut HashMap<VarId, Vec<bool>>, calls: &mut Vec<FuncId>) -> bool {
    match lv {
        LV::Var(_) => true,
        LV::Elem(_, idx) => idx.iter().all(|i| bit_reads_e(i, d, out, calls)),
        LV::Slice { base, idx, .. } => bit_reads_lv(base, d, out, calls) && idx.as_ref().map_or(true, |i| bit_reads_e(i, d, out, calls)),
        LV::Concat(ps) => ps.iter().all(|(p, _)| bit_reads_lv(p, d, out, calls)),
        _ => false,
    }
}

fn bit_reads_e(e: &Expr, d: &Design, out: &mut HashMap<VarId, Vec<bool>>, calls: &mut Vec<FuncId>) -> bool {
    let mut mark = |v: VarId, lo: i64, n: i64| {
        let var = &d.vars[v as usize];
        if var.is_array() {
            return;
        }
        let w = var.w as i64;
        let m = out.entry(v).or_insert_with(|| vec![false; w as usize]);
        for b in lo.max(0)..(lo + n).min(w) {
            m[b as usize] = true;
        }
    };
    match &e.k {
        EK::Const(_) => true,
        EK::Var(v) => {
            mark(*v, 0, i64::MAX / 2);
            true
        }
        EK::Elem(_, idx) => idx.iter().all(|i| bit_reads_e(i, d, out, calls)),
        EK::Slice { base, idx: None, c, .. } if matches!(base.k, EK::Var(_)) => {
            let EK::Var(v) = base.k else { unreachable!() };
            mark(v, *c, e.w as i64);
            true
        }
        EK::Slice { base, idx, .. } => bit_reads_e(base, d, out, calls) && idx.as_ref().map_or(true, |i| bit_reads_e(i, d, out, calls)),
        EK::Un(_, a) | EK::Ext(a) | EK::Repl(_, a) | EK::ToReal(a) | EK::FromReal(a) => bit_reads_e(a, d, out, calls),
        EK::Bin(_, a, b) => bit_reads_e(a, d, out, calls) && bit_reads_e(b, d, out, calls),
        EK::Cond(a, b, c) => bit_reads_e(a, d, out, calls) && bit_reads_e(b, d, out, calls) && bit_reads_e(c, d, out, calls),
        EK::Concat(l) | EK::Sys(_, l) => l.iter().all(|x| bit_reads_e(x, d, out, calls)),
        EK::Call(f, args) => {
            calls.push(*f);
            args.iter().all(|x| bit_reads_e(x, d, out, calls))
        }
        EK::Inside(a, items) => {
            bit_reads_e(a, d, out, calls)
                && items.iter().all(|x| match x {
                    InsideItem::Val(a) => bit_reads_e(a, d, out, calls),
                    InsideItem::Range(a, b) => bit_reads_e(a, d, out, calls) && bit_reads_e(b, d, out, calls),
                })
        }
        _ => false,
    }
}

/// stmt_rewrite for a driver of an element of array `net`: the element
/// becomes the scalar `drv`
fn stmt_rewrite_elem(s: &mut Stmt, net: VarId, drv: VarId) {
    match s {
        Stmt::Assign(lv, _) | Stmt::Nba(lv, _, _) => {
            if matches!(lv, LV::Elem(x, _) if *x == net) {
                *lv = LV::Var(drv);
            }
        }
        Stmt::Block(_, l) => l.iter_mut().for_each(|x| stmt_rewrite_elem(x, net, drv)),
        Stmt::Line(_, x) => stmt_rewrite_elem(x, net, drv),
        Stmt::If(_, a, b) => {
            stmt_rewrite_elem(a, net, drv);
            stmt_rewrite_elem(b, net, drv)
        }
        _ => {}
    }
}

fn not1(e: Expr) -> Expr {
    Expr::new(EK::Un(UOp::Not, Box::new(e)), 1, false)
}
fn bin1(op: BOp, a: Expr, b: Expr) -> Expr {
    Expr::new(EK::Bin(op, Box::new(a), Box::new(b)), 1, false)
}
fn z1() -> Expr {
    Expr::konst(1, false, V::zall(1))
}
fn cond1(c: Expr, a: Expr, b: Expr) -> Expr {
    Expr::new(EK::Cond(Box::new(c), Box::new(a), Box::new(b)), 1, false)
}

impl Elab {
    /// force / release / assign / deassign
    fn force_stmt(&mut self, sc: &ScopeRef, kind: &str, lhs: &ast::Expr, rhs: Option<&ast::Expr>, l: Loc) -> R<Stmt> {
        let (lv, t) = self.lval(sc, lhs)?;
        let fk = match kind {
            "force" => ForceKind::Force,
            "release" => ForceKind::Release,
            "assign" => ForceKind::Assign,
            _ => ForceKind::Deassign,
        };
        let path: Rc<str> = Rc::from(sc.borrow().path.as_str());
        let sys = |n: &str, k: usize| Stmt::Sys(n.into(), vec![SysArg::E(Expr::int32(k as i64))], path.clone(), l);
        // a concatenation: each operand is a target of its own, those with a
        // constant select that is out of range or unknown are no-ops (their
        // bits of the value are dropped)
        let parts: Vec<(LV, u32)> = match &lv {
            LV::Concat(ps) => ps.clone(),
            x => vec![(x.clone(), t.w)],
        };
        let mut valid = Vec::new();
        for (plv, _) in &parts {
            valid.push(self.force_target(kind, plv, l)?);
        }
        if !matches!(lv, LV::Concat(_)) {
            let v = match valid[0] {
                Some(v) => v,
                None => return Ok(Stmt::Null),
            };
            self.note_forced(v);
            let k = self.d.forces.len();
            return match rhs {
                None => {
                    self.d.forces.push(ForceStmt { kind: fk, target: lv, val: None });
                    Ok(sys("$__force", k))
                }
                Some(rhs) => {
                    // the value lives in a hidden variable kept up to date by a process
                    // a real target keeps a real value (converted from integral ones)
                    let ft = if t.kind == VKind::Real && t.un.is_empty() { t.clone() } else { Rc::new(Ty::bits(t.w, t.s, false)) };
                    self.tmp_count += 1;
                    let fv = self.make_var(sc, &format!("$force{}", self.tmp_count), &ft, vec![], false, l);
                    let r = self.assign_rhs(sc, &LV::Var(fv), &ft, rhs)?;
                    self.d.forces.push(ForceStmt { kind: fk, target: lv, val: Some(fv) });
                    let mut reads = Vec::new();
                    expr_reads(&r, &mut reads, &self.d);
                    let body = Stmt::Block(None, vec![Stmt::Assign(LV::Var(fv), r.clone()), sys("$__force_apply", k)]);
                    let name = format!("{}.{}", sc.borrow().path, kind);
                    self.add_proc(Proc { kind: PK::Always, body, name, loc: l, sens: Some(normalize_sens(reads)), run_at_start: false });
                    Ok(Stmt::Block(None, vec![Stmt::Assign(LV::Var(fv), r), sys("$__force", k)]))
                }
            };
        }
        // the whole value, then each target's slice of it
        let all = match rhs {
            Some(rhs) => {
                let ft = Rc::new(Ty::bits(t.w, false, false));
                self.tmp_count += 1;
                let fv = self.make_var(sc, &format!("$force{}", self.tmp_count), &ft, vec![], false, l);
                let r = self.assign_rhs(sc, &LV::Var(fv), &ft, rhs)?;
                Some((fv, r))
            }
            None => None,
        };
        let (mut run, mut upd) = (Vec::new(), Vec::new());
        if let Some((fv, r)) = &all {
            run.push(Stmt::Assign(LV::Var(*fv), r.clone()));
            upd.push(Stmt::Assign(LV::Var(*fv), r.clone()));
        }
        let mut pos = t.w as i64;
        let mut ks = Vec::new();
        for ((plv, pw), v) in parts.into_iter().zip(valid) {
            pos -= pw as i64;
            let v = match v {
                Some(v) => v,
                None => continue,
            };
            self.note_forced(v);
            let k = self.d.forces.len();
            let val = match &all {
                Some((fv, _)) => {
                    self.tmp_count += 1;
                    let pv = self.make_var(sc, &format!("$force{}", self.tmp_count), &Rc::new(Ty::bits(pw, false, false)), vec![], false, l);
                    let x = mk_slice(Expr::new(EK::Var(*fv), t.w, false), Expr::int32(0), 0, pos, pw, false);
                    run.push(Stmt::Assign(LV::Var(pv), x.clone()));
                    upd.push(Stmt::Assign(LV::Var(pv), x));
                    Some(pv)
                }
                None => None,
            };
            self.d.forces.push(ForceStmt { kind: fk, target: plv, val });
            ks.push(k);
        }
        for &k in &ks {
            run.push(sys("$__force", k));
            upd.push(sys("$__force_apply", k));
        }
        if let Some((_, r)) = &all {
            let mut reads = Vec::new();
            expr_reads(r, &mut reads, &self.d);
            let name = format!("{}.{}", sc.borrow().path, kind);
            self.add_proc(Proc { kind: PK::Always, body: Stmt::Block(None, upd), name, loc: l, sens: Some(normalize_sens(reads)), run_at_start: false });
        }
        Ok(Stmt::Block(None, run))
    }

    fn note_forced(&mut self, v: VarId) {
        if let Err(p) = self.d.force_vars.binary_search(&v) {
            self.d.force_vars.insert(p, v);
        }
    }

    /// the variable a force / release / assign / deassign target (not a
    /// concatenation) acts on; None for a target that is a no-op: a
    /// constant select that is unknown, or an element of a net array with
    /// a constant index out of range or unknown
    fn force_target(&mut self, kind: &str, lv: &LV, l: Loc) -> R<Option<VarId>> {
        let unknown = |e: &Expr| matches!(&e.k, EK::Const(c) if c.has_xz());
        let mut root = lv;
        let mut noop = false;
        let selected = matches!(lv, LV::Slice { .. });
        while let LV::Slice { base, idx, .. } = root {
            match idx {
                Some(i) if unknown(i) => noop = true,
                // (IEEE 1800-2017 10.6.2: constant bit and part selects)
                Some(_) => return err(l, format!("{} target cannot be a bit or part select with a variable index", kind)),
                None => {}
            }
            root = base;
        }
        if selected {
            // only nets of a built-in net type may be forced in part; a
            // procedural continuous assignment never takes a select
            // (IEEE 1800-2017 10.6.1, 10.6.2)
            let rv = match root {
                LV::Var(v) | LV::Elem(v, _) => Some(*v),
                _ => None,
            };
            if let Some(v) = rv {
                let udn = self.nettype_nets.iter().any(|(n, _)| *n == v);
                if !matches!(kind, "force" | "release") || !self.d.vars[v as usize].is_net || udn {
                    let what = if udn { "a net of a user-defined nettype" } else { "a variable" };
                    return err(l, format!("{} target cannot be a bit or part select of {}", kind, what));
                }
            }
        }
        match root {
            LV::Var(v) if !self.d.vars[*v as usize].is_array() => Ok(if noop { None } else { Some(*v) }),
            // an element of an unpacked array of nets or variables, with
            // constant indices (a no-op when out of range or unknown)
            LV::Elem(v, idx) if matches!(kind, "force" | "release") && idx.iter().all(|i| matches!(i.k, EK::Const(_))) => {
                let var = &self.d.vars[*v as usize];
                if var.ct.is_some() || var.kind != VKind::Logic || self.var_ty[*v as usize].cont.is_some() {
                    return err(l, format!("{} of an element of this array type is not supported", kind));
                }
                Ok(if noop || crate::ir::const_elem(&self.d, *v, idx).is_none() { None } else { Some(*v) })
            }
            LV::Elem(..) if matches!(kind, "force" | "release") => err(l, format!("{} target cannot be an array element with a variable index", kind)),
            _ => err(l, format!("{} target must be a variable, a net or a constant part select of one", kind)),
        }
    }

    /// the hierarchical name a defparam assigns ("u1.g[2].u.W")
    fn defparam_path(&mut self, sc: &ScopeRef, e: &ast::Expr) -> Option<String> {
        match &e.k {
            AK::Id(n) => Some(n.clone()),
            AK::Member(b, n) => Some(format!("{}.{}", self.defparam_path(sc, b)?, n)),
            AK::Index(b, i) => {
                let k = self.const_int(sc, i).ok()?;
                Some(format!("{}[{}]", self.defparam_path(sc, b)?, k))
            }
            _ => None,
        }
    }

    /// a variable is written by at most one continuous assignment and not
    /// also procedurally; a uwire net has one driver (IEEE 1800-2017 6.5, 6.6.2)
    fn check_drivers(&mut self) -> R<()> {
        let mut vs: Vec<VarId> = self.drivers.keys().copied().collect();
        vs.sort();
        for v in vs {
            let ds = &self.drivers[&v];
            for (i, (c1, r1, _)) in ds.iter().enumerate() {
                if !c1 {
                    continue;
                }
                for (j, (c2, r2, l2)) in ds.iter().enumerate() {
                    if i == j || (*c2 && j < i) || !r1.overlaps(r2) {
                        continue;
                    }
                    let var = &self.d.vars[v as usize];
                    let what = if var.is_net { "the uwire net" } else { "the variable" };
                    return err(*l2, if *c2 {
                        format!("{} {} has more than one continuous driver", what, var.name)
                    } else {
                        format!("procedural assignment to {} {}, which is also continuously assigned", what, var.name)
                    });
                }
            }
        }
        Ok(())
    }

    fn defparam_for(&mut self, sc: &ScopeRef, p: &ast::Param) -> R<Option<OverrideVal>> {
        if self.defparams.is_empty() && self.own_defparams.is_empty() {
            return Ok(None);
        }
        let key = hname(sc, &p.name);
        if p.local {
            if self.defparams.contains_key(&key) || self.own_defparams.contains_key(&key) {
                self.local_defparam = Some(key);
            }
            return Ok(None);
        }
        let mut v = self.defparams.get(&key).cloned();
        if v.is_none() {
            if let Some(rhs) = self.own_defparams.remove(&key) {
                v = Some(self.defparam_value(sc, &rhs)?);
            }
        }
        if v.is_some() {
            self.used_defparams.insert(key);
        }
        Ok(v)
    }

    /// the value a defparam assigns
    fn defparam_value(&mut self, sc: &ScopeRef, rhs: &ast::Expr) -> R<OverrideVal> {
        Ok(match &rhs.k {
            AK::Type(dt) => OverrideVal::Type(self.resolve_type(sc, dt)?),
            _ => {
                let x = self.expr(sc, rhs)?;
                OverrideVal::Val(if x.real { x } else { self_det(x) })
            }
        })
    }

    /// defparams of the scope's items that name a parameter of the scope
    /// itself (a simple identifier, IEEE 1800-2017 23.10.1)
    fn note_own_defparams(&mut self, sc: &ScopeRef, items: &[Item], hdr: &[ast::Param]) {
        for it in items {
            if let Item::Defparam(ast::Expr { k: AK::Id(n), .. }, rhs, _) = it {
                let own = hdr.iter().any(|p| p.name == *n) || items.iter().any(|i| matches!(i, Item::Param(p) if p.name == *n));
                if own {
                    self.own_defparams.insert(hname(sc, n), rhs.clone());
                }
            }
        }
    }

    fn note_net_kind(&mut self, v: VarId, dt: &ast::DataType) {
        if let TypeKind::Base("interconnect") = dt.kind {
            if dt.packed.is_empty() && !self.d.vars[v as usize].is_array() {
                self.interconnects.insert(v);
            }
        }
        if let TypeKind::Base("uwire") = dt.kind {
            self.uwires.insert(v);
        }
        if let TypeKind::Base(k) = dt.kind {
            if net_code(k) != 0 {
                self.net_kind.insert(v, k);
                if k == "trireg" {
                    // a capacitive net starts unknown
                    let w = self.d.vars[v as usize].w;
                    self.d.vars[v as usize].init = V::xall(w);
                }
            }
        }
    }

    /// delay expression (ticks) for a driver with the given delays and new value `val`
    fn drive_delay(&mut self, sc: &ScopeRef, delays: &[ast::Expr], val: &Expr) -> R<Option<Expr>> {
        self.drive_delay_st(sc, delays, val, None)
    }

    /// like drive_delay; with a highz0/highz1 drive strength the bits driven
    /// with highz count as z, so a transition to them takes the turn-off delay
    fn drive_delay_st(&mut self, sc: &ScopeRef, delays: &[ast::Expr], val: &Expr, st: Option<(u8, u8)>) -> R<Option<Expr>> {
        if delays.is_empty() {
            return Ok(None);
        }
        let mut ds = Vec::new();
        for d in delays.iter().take(3) {
            ds.push(self.delay_expr(sc, d)?);
        }
        if ds.len() == 1 {
            return Ok(ds.pop());
        }
        let mut args = vec![val.clone()];
        args.extend(ds);
        let name = match st {
            Some((_, 0)) => "$__gdelay_hz1",
            Some((0, _)) => "$__gdelay_hz0",
            _ => "$__gdelay",
        };
        Ok(Some(Expr::new(EK::Sys(name.into(), args), 64, false)))
    }

    /// a net with a delayed driver is unknown until the driver's first update
    fn delayed_init(&mut self, lv: &LV) {
        let mut root = lv;
        while let LV::Slice { base, .. } = root {
            root = base;
        }
        if let LV::Var(v) = root {
            let var = &mut self.d.vars[*v as usize];
            if var.is_net && var.kind == VKind::Logic {
                var.init = V::xall(var.w);
            }
        }
    }

    /// a continuous assignment with optional drive strength and delays
    fn cont_assign_drive(&mut self, sc: &ScopeRef, lv: LV, r: Expr, l: Loc, drive: &ast::Drive) -> R<()> {
        match self.drive_delay_st(sc, &drive.delays, &r, drive.strength)? {
            None => self.cont_assign(sc, lv, r, l),
            Some(d) => {
                self.delayed_init(&lv);
                let body = Stmt::Nba(lv, r, Some(Timing::Delay(d)));
                let mut lr = Vec::new();
                stmt_reads(&body, &mut lr, &self.d);
                let name = format!("{}.assign", sc.borrow().path);
                self.add_proc(Proc { kind: PK::Assign, body, name, loc: l, sens: Some(normalize_sens(lr)), run_at_start: true });
            }
        }
        if let Some(st) = drive.strength {
            if st != (6, 6) {
                self.drive_str.insert(self.d.procs.len() - 1, st);
            }
        }
        Ok(())
    }

    fn implicit_net(&mut self, sc: &ScopeRef, e: &ast::Expr) -> R<()> {
        if let AK::Id(n) = &e.k {
            if lookup(sc, n).is_none() && !self.modules.contains_key(n) {
                crate::lint::warn(e.loc, "implicit-net", format!("{} is not declared: it becomes a 1-bit net", n));
                let t = Rc::new(Ty::bits(1, false, false));
                let v = self.make_var(sc, n, &t, vec![], true, e.loc);
                self.declare(sc, n, Sym::Var(v), e.loc)?;
            }
        }
        Ok(())
    }

    /// gate primitive instances
    fn gates(&mut self, sc: &ScopeRef, kind: &str, drive: &ast::Drive, insts: &[(Option<String>, Option<(ast::Expr, ast::Expr)>, Vec<ast::Expr>)], l: Loc) -> R<()> {
        for (_, range, terms) in insts {
            let (n, r) = match range {
                Some((a, b)) => {
                    let a = self.const_int(sc, a)?;
                    let b = self.const_int(sc, b)?;
                    ((a - b).abs() + 1, Some((a, b)))
                }
                None => (1, None),
            };
            let nout = match kind {
                "buf" | "not" => terms.len().saturating_sub(1),
                "pullup" | "pulldown" => terms.len(),
                _ => 1,
            };
            let need = match kind {
                "pullup" | "pulldown" => 1,
                "buf" | "not" => 2,
                "bufif0" | "bufif1" | "notif0" | "notif1" | "nmos" | "pmos" | "rnmos" | "rpmos" => 3,
                "cmos" | "rcmos" => 4,
                "tran" if terms.len() == 2 => {
                    // a bidirectional always-on switch: both nets resolve all drivers of the pair
                    let mut vs = Vec::new();
                    for t in terms {
                        self.implicit_net(sc, t)?;
                        match self.lval(sc, t)? {
                            (LV::Var(v), _) if self.d.vars[v as usize].is_net => vs.push(v),
                            _ => return err(l, "tran terminals must be whole nets"),
                        }
                    }
                    let w0 = self.d.vars[vs[0] as usize].w;
                    if w0 != self.d.vars[vs[1] as usize].w || (r.is_some() && w0 as i64 != n) {
                        return err(l, "tran terminals must have the same width");
                    }
                    self.trans.push((vs[0], vs[1]));
                    continue;
                }
                "tran" | "rtran" | "tranif0" | "tranif1" | "rtranif0" | "rtranif1" => {
                    self.switch_inst(sc, kind, terms, n, r, l)?;
                    continue;
                }
                _ => 3,
            };
            if terms.len() < need || (need >= 3 && !matches!(kind, "and" | "nand" | "or" | "nor" | "xor" | "xnor") && terms.len() != need) {
                return err(l, format!("wrong number of terminals for {}", kind));
            }
            for t in terms {
                self.implicit_net(sc, t)?;
            }
            for k in 0..n {
                // instance k (0 = rightmost) of an array uses bit k of vector terminals
                let pos = match r {
                    Some((a, b)) => {
                        let i = if a >= b { b + k } else { b - k };
                        (i - b).abs()
                    }
                    None => 0,
                };
                let mut outs = Vec::new();
                for t in &terms[..nout] {
                    let (lv, ty) = self.lval(sc, t)?;
                    let lv = if n > 1 && ty.w as i64 == n {
                        LV::Slice { base: Box::new(lv), idx: None, mul: 0, c: pos, w: 1, bw: ty.w }
                    } else if ty.w > 1 {
                        LV::Slice { base: Box::new(lv), idx: None, mul: 0, c: 0, w: 1, bw: ty.w }
                    } else {
                        lv
                    };
                    outs.push(lv);
                }
                let mut ins = Vec::new();
                for t in &terms[nout..] {
                    let e = self_det(self.expr(sc, t)?);
                    let e = if n > 1 && e.w as i64 == n {
                        mk_slice(e, Expr::int32(0), 0, pos, 1, false)
                    } else if e.w != 1 {
                        mk_slice(e, Expr::int32(0), 0, 0, 1, false)
                    } else {
                        e
                    };
                    ins.push(e);
                }
                let fold = |op: BOp, ins: &[Expr]| -> Expr {
                    let mut acc = ins[0].clone();
                    for x in &ins[1..] {
                        acc = bin1(op, acc, x.clone());
                    }
                    if ins.len() == 1 {
                        // a one-input gate still turns z into x
                        acc = bin1(op, acc.clone(), acc);
                    }
                    acc
                };
                let mut drive = drive.clone();
                let mut rhs: Vec<Expr> = Vec::new();
                match kind {
                    "and" => rhs.push(fold(BOp::And, &ins)),
                    "nand" => rhs.push(not1(fold(BOp::And, &ins))),
                    "or" => rhs.push(fold(BOp::Or, &ins)),
                    "nor" => rhs.push(not1(fold(BOp::Or, &ins))),
                    "xor" => rhs.push(fold(BOp::Xor, &ins)),
                    "xnor" => rhs.push(not1(fold(BOp::Xor, &ins))),
                    "buf" => rhs.push(not1(not1(ins[0].clone()))),
                    "not" => rhs.push(not1(ins[0].clone())),
                    "bufif1" => rhs.push(cond1(ins[1].clone(), not1(not1(ins[0].clone())), z1())),
                    "bufif0" => rhs.push(cond1(ins[1].clone(), z1(), not1(not1(ins[0].clone())))),
                    "notif1" => rhs.push(cond1(ins[1].clone(), not1(ins[0].clone()), z1())),
                    "notif0" => rhs.push(cond1(ins[1].clone(), z1(), not1(ins[0].clone()))),
                    "nmos" | "rnmos" => rhs.push(cond1(ins[1].clone(), ins[0].clone(), z1())),
                    "pmos" | "rpmos" => rhs.push(cond1(ins[1].clone(), z1(), ins[0].clone())),
                    "cmos" | "rcmos" => {
                        rhs.push(cond1(ins[1].clone(), ins[0].clone(), z1()));
                        rhs.push(cond1(ins[2].clone(), z1(), ins[0].clone()));
                    }
                    "pullup" | "pulldown" => {
                        let up = kind == "pullup";
                        let st = drive.strength.unwrap_or((5, 5));
                        drive.strength = Some(if up { (0, st.1) } else { (st.0, 0) });
                        drive.delays.clear();
                        rhs.push(Expr::konst(1, false, if up { V::ones(1) } else { V::zero(1) }));
                    }
                    _ => return err(l, format!("unknown gate {}", kind)),
                }
                if matches!(kind, "rnmos" | "rpmos" | "rcmos") {
                    // resistive switches reduce strong to pull
                    let st = drive.strength.unwrap_or((6, 6));
                    drive.strength = Some((st.0.min(5), st.1.min(5)));
                }
                let st = drive.strength.unwrap_or((6, 6));
                let st = (st.0 as i64) | ((st.1 as i64) << 4);
                for lv in &outs {
                    for (ri, r) in rhs.iter().enumerate() {
                        self.cont_assign_drive(sc, lv.clone(), r.clone(), l, &drive)?;
                        // the output strength of the gate depends on its inputs
                        let g = match kind {
                            "bufif1" => Some((0, 1)),
                            "bufif0" => Some((1, 1)),
                            "notif1" => Some((2, 1)),
                            "notif0" => Some((3, 1)),
                            "nmos" => Some((4, 1)),
                            "pmos" => Some((5, 1)),
                            "rnmos" => Some((6, 1)),
                            "rpmos" => Some((7, 1)),
                            "cmos" => Some((4 + ri as i64, 1 + ri)),
                            "rcmos" => Some((6 + ri as i64, 1 + ri)),
                            _ => None,
                        };
                        if let Some((code, ci)) = g {
                            self.gate_str.insert(self.d.procs.len() - 1, (code, ins[0].clone(), ins[ci].clone(), st));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// an instance of a user-defined primitive: a process evaluating the table
    fn udp_instance(&mut self, sc: &ScopeRef, u: &ast::Udp, i: &ast::Inst) -> R<()> {
        let mut terms = Vec::new();
        for c in &i.conns {
            match c {
                Conn::Positional(e) => terms.push(e.clone()),
                Conn::Named(n, Some(e)) => {
                    let _ = n;
                    terms.push(e.clone())
                }
                _ => return err(i.loc, "primitive instances need positional connections"),
            }
        }
        if terms.len() != u.ports.len() {
            return err(i.loc, format!("primitive {} has {} ports", u.name, u.ports.len()));
        }
        for t in &terms {
            self.implicit_net(sc, t)?;
        }
        let (out, ot) = self.lval(sc, &terms[0])?;
        let out = if ot.w > 1 { LV::Slice { base: Box::new(out), idx: None, mul: 0, c: 0, w: 1, bw: ot.w } } else { out };
        let mut ins = Vec::new();
        for t in &terms[1..] {
            let e = self_det(self.expr(sc, t)?);
            ins.push(if e.w != 1 { mk_slice(e, Expr::int32(0), 0, 0, 1, false) } else { e });
        }
        let n = ins.len();
        for (syms, st, _) in &u.rows {
            if syms.len() != n || (u.sequential && st.is_none()) {
                return err(u.loc, format!("primitive {}: table row has the wrong number of fields", u.name));
            }
        }
        // the table as a string: "s s s:q:o;..."
        let mut tbl = String::new();
        for (syms, st, o) in &u.rows {
            tbl.push_str(&syms.join(" "));
            tbl.push(':');
            tbl.push(st.unwrap_or('_'));
            tbl.push(':');
            tbl.push(*o);
            tbl.push(';');
        }
        let (tw, tv) = val::from_str(&tbl);
        let mut tconst = Expr::konst(tw, false, tv);
        tconst.st = true;
        let path = hname(sc, &i.iname);
        let one = Rc::new(Ty::bits(1, false, false));
        let init = match &u.init {
            Some(e) => {
                let x = self_det(self.expr(sc, e)?);
                val::get_bits(&self.ceval(&x, i.loc)?, x.w, 0, 1)
            }
            None => V::xall(1),
        };
        let delays: Vec<ast::Expr> = i.params.iter().map(|(_, e)| e.clone()).collect();
        let body;
        let mut sens = Vec::new();
        for e in &ins {
            expr_reads(e, &mut sens, &self.d);
        }
        if u.sequential {
            let q = self.make_var(sc, &format!("{}$q", i.iname), &one, vec![], false, i.loc);
            self.d.vars[q as usize].init = init.clone();
            let pt = Rc::new(Ty::bits(n as u32, false, false));
            let prev = self.make_var(sc, &format!("{}$prev", i.iname), &pt, vec![], false, i.loc);
            let qe = Expr::new(EK::Var(q), 1, false);
            let pe = Expr::new(EK::Var(prev), n as u32, false);
            let mut args = vec![tconst, Expr::int32(1), qe.clone(), pe];
            args.extend(ins.iter().cloned());
            let f = Expr::new(EK::Sys("$__udp".into(), args), 1, false);
            let cat = if n == 1 { ins[0].clone() } else { Expr::new(EK::Concat(ins.iter().rev().cloned().collect()), n as u32, false) };
            let drive_out = match self.drive_delay(sc, &delays, &qe)? {
                Some(d) => {
                    self.delayed_init(&out);
                    Stmt::Nba(out, qe.clone(), Some(Timing::Delay(d)))
                }
                None => Stmt::Assign(out, qe.clone()),
            };
            body = Stmt::Block(None, vec![Stmt::Assign(LV::Var(q), f), Stmt::Assign(LV::Var(prev), cat), drive_out]);
        } else {
            let x = Expr::konst(1, false, V::xall(1));
            let mut args = vec![tconst, Expr::int32(0), x.clone(), Expr::konst(n as u32, false, V::xall(n as u32))];
            args.extend(ins.iter().cloned());
            let f = Expr::new(EK::Sys("$__udp".into(), args), 1, false);
            body = match self.drive_delay(sc, &delays, &f)? {
                Some(d) => {
                    self.delayed_init(&out);
                    Stmt::Nba(out, f, Some(Timing::Delay(d)))
                }
                None => Stmt::Assign(out, f),
            };
        }
        let _ = path;
        let name = format!("{}.{}", sc.borrow().path, i.iname);
        self.add_proc(Proc { kind: PK::Assign, body, name, loc: i.loc, sens: Some(normalize_sens(sens)), run_at_start: true });
        Ok(())
    }

    /// Nets with several drivers (or a resolving net type, or drive strengths):
    /// each driver writes its own hidden variable and a resolution process
    /// computes the net value from all of them.
    fn resolve_nets(&mut self) -> R<()> {
        self.resolve_nets_inner()?;
        self.d.four_state.sort_unstable();
        self.d.four_state.dedup();
        Ok(())
    }

    fn resolve_nets_inner(&mut self) -> R<()> {
        self.coerce_ports();
        if !self.switches.is_empty() || !self.trans.is_empty() {
            // every switch (plain tran included) joins the switch networks
            for (a, b) in std::mem::take(&mut self.trans) {
                let w = self.d.vars[a as usize].w;
                self.switches.push((crate::switch::SwKind::Tran, (a, 0), (b, 0), w, None));
            }
        }
        let nv = self.d.vars.len();
        let mut drivers: Vec<Vec<usize>> = vec![Vec::new(); nv];
        let mut other = vec![false; nv];
        for (i, p) in self.d.procs.iter().enumerate() {
            let mut w = Vec::new();
            stmt_writes(&p.body, &mut w, &self.d);
            for s in w {
                let v = s.var as usize;
                if p.kind == PK::Assign {
                    if !drivers[v].contains(&i) {
                        drivers[v].push(i);
                    }
                } else {
                    other[v] = true;
                }
            }
        }
        self.resolve_nettype_nets(&mut drivers)?;
        // a net whose data type is not 4-state integral (wire real, wire bit:
        // an extension of IEEE 1800-2017 6.7.1) has no resolution function,
        // so like an unresolved user-defined nettype (6.6.7) it takes at
        // most one continuous driver
        for (v, ds) in drivers.iter().enumerate() {
            let var = &self.d.vars[v];
            if var.is_net && ds.len() >= 2 && (var.kind == VKind::Real || var.two_state) {
                return err(var.loc, format!("net {} of type {} has no resolution function and cannot have multiple drivers", var.name, if var.kind == VKind::Real { "real" } else { "bit" }));
            }
        }
        let mut handled = self.resolve_tran_groups(&drivers, &other);
        self.switch_networks(&drivers, &other, &mut handled);
        self.resolve_net_arrays(&drivers, &other);
        for v in 0..nv {
            let var = &self.d.vars[v];
            if handled[v] || var.is_array() || var.kind != VKind::Logic || other[v] || var.automatic {
                continue;
            }
            let kind = self.net_kind.get(&(v as VarId)).copied().unwrap_or("wire");
            let code = net_code(kind);
            let ds = drivers[v].clone();
            if !(var.is_net || ds.len() >= 2) {
                continue;
            }
            let w = var.w;
            // bits written by each driver
            let mut masks = Vec::new();
            for &p in &ds {
                let mut m = vec![false; w as usize];
                stmt_lvs(&self.d.procs[p].body, &mut |lv| {
                    if let Some(pm) = lv_mask(lv, v as VarId, w) {
                        for (a, b) in m.iter_mut().zip(pm) {
                            *a |= b;
                        }
                    }
                });
                masks.push(m);
            }
            let overlap = (0..w as usize).any(|b| masks.iter().filter(|m| m[b]).count() > 1);
            let strengths = ds.iter().any(|p| self.drive_str.contains_key(p) || self.gate_str.contains_key(p));
            if code == 0 && !overlap && !strengths {
                if var.is_net && ds.len() == 1 {
                    self.d.single_drv.insert(v as VarId);
                }
                continue;
            }
            let name = self.d.vars[v].name.clone();
            let loc = self.d.vars[v].loc;
            let ty = self.var_ty[v].clone();
            let mut args = vec![Expr::int32(code), Expr::new(EK::Var(v as VarId), w, false)];
            let mut sens = Vec::new();
            let mut srcs = Vec::new();
            for (k, &p) in ds.iter().enumerate() {
                if let Some((g, pos)) = self.gate_driver(p, v as VarId, w) {
                    args.push(Expr::int32(0x100 | ((pos as i64) << 9)));
                    args.push(Expr::new(EK::Var(g), 8, false));
                    sens.push(Sens { var: g, edge: Edge::Any, elem: None });
                    srcs.push((g, pos as i64));
                    continue;
                }
                let id = self.d.vars.len() as VarId;
                // a delayed driver drives x until its first update
                // (IEEE 1364-2005 4.6), other bits of the net stay z
                let init = if self.proc_delayed(p) {
                    let mut a = num_bigint::BigUint::default();
                    for (b, on) in masks[k].iter().enumerate() {
                        if *on {
                            a.set_bit(b as u64, true);
                        }
                    }
                    let ones = (num_bigint::BigUint::from(1u32) << w) - 1u32;
                    V::from_big(w, &a, &ones)
                } else {
                    V::zall(w)
                };
                self.d.vars.push(Var {
                    name: format!("{}$drv{}", name, k),
                    w,
                    signed: false,
                    two_state: false,
                    kind: VKind::Logic,
                    udims: vec![],
                    is_net: false,
                    init,
                    arr_init: None,
                    enm: None,
                    loc,
                    automatic: false,
                    fork_local: false,
                    ct: None,
                    hh: false,
                    cm: false,
                    evo: vec![],
                });
                self.var_ty.push(ty.clone());
                stmt_rewrite(&mut self.d.procs[p].body, v as VarId, id);
                // the driver's sensitivity never includes its own target
                let (s0, s1) = self.drive_str.get(&p).copied().unwrap_or((6, 6));
                args.push(Expr::int32((s0 as i64) | ((s1 as i64) << 4)));
                args.push(Expr::new(EK::Var(id), w, false));
                sens.push(Sens { var: id, edge: Edge::Any, elem: None });
                srcs.push((id, -1));
            }
            self.d.drv_src.insert(v as VarId, srcs);
            for s in &sens {
                self.d.four_state.push(s.var);
            }
            self.d.four_state.push(v as VarId);
            let sv = self.str_var(v as VarId);
            self.str_done.insert(v as VarId);
            let body = Stmt::Block(
                None,
                vec![
                    Stmt::Assign(LV::Var(sv), Expr::new(EK::Sys("$__sw_res".into(), args), 8 * w, false)),
                    Stmt::Assign(LV::Var(v as VarId), Expr::new(EK::Sys("$__sw_val".into(), vec![Expr::new(EK::Var(sv), 8 * w, false)]), w, false)),
                ],
            );
            self.add_proc(Proc { kind: PK::Assign, body, name: format!("{}.resolve", name), loc, sens: Some(sens), run_at_start: true });
        }
        // nets whose strength is read (by MOS switches) but that have no
        // resolution: strong (supply) values
        let mut rest: Vec<(VarId, VarId)> = self.d.str_of.iter().filter(|(n, _)| !self.str_done.contains(n)).map(|(a, b)| (*a, *b)).collect();
        rest.sort_unstable();
        for (n, sv) in rest {
            let w = self.d.vars[n as usize].w;
            let s = match self.net_kind.get(&n).copied() {
                Some("supply0" | "supply1") => 7,
                _ => 6,
            };
            let body = Stmt::Assign(LV::Var(sv), Expr::new(EK::Sys("$__sw_strong".into(), vec![Expr::new(EK::Var(n), w, false), Expr::int32(s)]), 8 * w, false));
            let name = format!("{}.strength", self.d.vars[n as usize].name);
            let loc = self.d.vars[n as usize].loc;
            self.add_proc(Proc { kind: PK::Assign, body, name, loc, sens: Some(vec![Sens { var: n, edge: Edge::Any, elem: None }]), run_at_start: true });
        }
        Ok(())
    }

    /// Unpacked arrays of nets whose elements are driven by continuous
    /// assignments to constant elements (whole-array assignments included):
    /// an element with several drivers, drive strengths or a resolving net
    /// type is resolved like a net of its own. The strengths go to a hidden
    /// array of the same shape (str_of).
    fn resolve_net_arrays(&mut self, drivers: &[Vec<usize>], other: &[bool]) {
        for v in 0..drivers.len() {
            let var = &self.d.vars[v];
            if !var.is_net || !var.is_array() || var.kind != VKind::Logic || other[v] || var.automatic || drivers[v].is_empty() {
                continue;
            }
            let kind = self.net_kind.get(&(v as VarId)).copied().unwrap_or("wire");
            let code = net_code(kind);
            // the element each driver writes (whole elements only)
            let mut by_elem: std::collections::BTreeMap<u32, (Vec<Expr>, Vec<usize>)> = Default::default();
            let mut ok = true;
            for &p in &drivers[v] {
                if self.gate_str.contains_key(&p) {
                    ok = false;
                    break;
                }
                let mut elems = Vec::new();
                stmt_lvs(&self.d.procs[p].body, &mut |lv| match lv {
                    LV::Elem(x, idx) if *x as usize == v => elems.push(Some(idx.clone())),
                    _ if lv_mask(lv, v as VarId, 1).is_some() => elems.push(None),
                    _ => {}
                });
                match elems.as_slice() {
                    [Some(idx)] => match crate::ir::const_elem(&self.d, v as VarId, idx) {
                        Some(k) => by_elem.entry(k).or_insert_with(|| (idx.clone(), Vec::new())).1.push(p),
                        None => ok = false,
                    },
                    _ => ok = false,
                }
                if !ok {
                    break;
                }
            }
            if !ok || !by_elem.values().any(|(_, ds)| code != 0 || ds.len() > 1 || ds.iter().any(|p| self.drive_str.contains_key(p))) {
                continue;
            }
            let w = self.d.vars[v].w;
            let name = self.d.vars[v].name.clone();
            let loc = self.d.vars[v].loc;
            let ty = self.var_ty[v].clone();
            // the strengths: an array of the same shape, 8 bits per bit
            let sv = self.d.vars.len() as VarId;
            let mut sva = self.d.vars[v].clone();
            sva.name = format!("{}$str", name);
            sva.w = 8 * w;
            sva.is_net = false;
            sva.signed = false;
            sva.init = crate::switch::enc_vec(&vec![None; w as usize]);
            sva.arr_init = None;
            sva.enm = None;
            self.d.vars.push(sva);
            self.var_ty.push(Rc::new(Ty::bits(8 * w, false, false)));
            self.d.four_state.push(sv);
            self.d.str_of.insert(v as VarId, sv);
            self.str_done.insert(v as VarId);
            self.d.four_state.push(v as VarId);
            for (k, (idx, ds)) in by_elem {
                let elem = |x: VarId, ew: u32| Expr::new(EK::Elem(x, idx.clone()), ew, false);
                let mut args = vec![Expr::int32(code), elem(v as VarId, w)];
                let mut sens = Vec::new();
                for (n, p) in ds.into_iter().enumerate() {
                    let id = self.d.vars.len() as VarId;
                    let init = if self.proc_delayed(p) { V::xall(w) } else { V::zall(w) };
                    self.d.vars.push(Var {
                        name: format!("{}[{}]$drv{}", name, k, n),
                        w,
                        signed: false,
                        two_state: false,
                        kind: VKind::Logic,
                        udims: vec![],
                        is_net: false,
                        init,
                        arr_init: None,
                        enm: None,
                        loc,
                        automatic: false,
                        fork_local: false,
                        ct: None,
                        hh: false,
                        cm: false,
                        evo: vec![],
                    });
                    self.var_ty.push(ty.clone());
                    stmt_rewrite_elem(&mut self.d.procs[p].body, v as VarId, id);
                    let (s0, s1) = self.drive_str.get(&p).copied().unwrap_or((6, 6));
                    args.push(Expr::int32((s0 as i64) | ((s1 as i64) << 4)));
                    args.push(Expr::new(EK::Var(id), w, false));
                    sens.push(Sens { var: id, edge: Edge::Any, elem: None });
                    self.d.four_state.push(id);
                }
                let body = Stmt::Block(
                    None,
                    vec![
                        Stmt::Assign(LV::Elem(sv, idx.clone()), Expr::new(EK::Sys("$__sw_res".into(), args), 8 * w, false)),
                        Stmt::Assign(LV::Elem(v as VarId, idx.clone()), Expr::new(EK::Sys("$__sw_val".into(), vec![elem(sv, 8 * w)]), w, false)),
                    ],
                );
                self.add_proc(Proc { kind: PK::Assign, body, name: format!("{}[{}].resolve", name, k), loc, sens: Some(sens), run_at_start: true });
            }
        }
    }

    /// the hidden strength variable of net `v` (8 bits per bit, see switch::enc)
    pub(super) fn str_var(&mut self, v: VarId) -> VarId {
        if let Some(&s) = self.d.str_of.get(&v) {
            return s;
        }
        let var = &self.d.vars[v as usize];
        let w = var.w;
        let id = self.d.vars.len() as VarId;
        let nv = Var {
            name: format!("{}$str", var.name),
            w: 8 * w,
            signed: false,
            two_state: false,
            kind: VKind::Logic,
            udims: vec![],
            is_net: false,
            init: crate::switch::enc_vec(&vec![None; w as usize]),
            arr_init: None,
            enm: None,
            loc: var.loc,
            automatic: false,
            fork_local: false,
            ct: None,
            hh: false,
                    cm: false,
                    evo: vec![],
        };
        self.d.vars.push(nv);
        self.var_ty.push(Rc::new(Ty::bits(8 * w, false, false)));
        self.d.four_state.push(id);
        self.d.str_of.insert(v, id);
        id
    }

    /// if process `p` is a gate with strength driving bit `pos` of net `v`:
    /// turn it into a process computing the strength-encoded output into a
    /// new 8-bit variable; returns (that variable, pos)
    /// a continuous assignment or gate with a delay
    fn proc_delayed(&self, p: usize) -> bool {
        let mut body = &self.d.procs[p].body;
        while let Stmt::Line(_, b) = body {
            body = b;
        }
        matches!(body, Stmt::Nba(_, _, Some(_)))
    }

    pub(super) fn gate_driver(&mut self, p: usize, v: VarId, w: u32) -> Option<(VarId, u32)> {
        let (code, data, ctl, st) = self.gate_str.get(&p)?.clone();
        let mut pos = None;
        stmt_lvs(&self.d.procs[p].body, &mut |lv| {
            if let Some(m) = lv_mask(lv, v, w) {
                if let Some(b) = m.iter().position(|x| *x) {
                    pos = Some(b as u32);
                }
            }
        });
        let pos = pos?;
        let mut body = &self.d.procs[p].body;
        while let Stmt::Line(_, b) = body {
            body = b;
        }
        let timing = match body {
            Stmt::Assign(..) => None,
            Stmt::Nba(_, _, t) => t.clone(),
            _ => return None,
        };
        let id = self.d.vars.len() as VarId;
        let name = format!("{}$gate{}", self.d.vars[v as usize].name, p);
        // a delayed gate drives x of its strength until its first update
        let init = if timing.is_some() { (8 - (st & 15)) | ((8 + ((st >> 4) & 15)) << 4) } else { 0x88 };
        let loc = self.d.vars[v as usize].loc;
        self.d.vars.push(Var {
            name,
            w: 8,
            signed: false,
            two_state: false,
            kind: VKind::Logic,
            udims: vec![],
            is_net: false,
            init: V::from_u64(8, init as u64),
            arr_init: None,
            enm: None,
            loc,
            automatic: false,
            fork_local: false,
            ct: None,
            hh: false,
                    cm: false,
                    evo: vec![],
        });
        self.var_ty.push(Rc::new(Ty::bits(8, false, false)));
        self.d.four_state.push(id);
        let mut args = vec![Expr::int32(code), data.clone(), ctl, Expr::int32(st)];
        if code >= 4 {
            // a MOS switch passes the strength of a net
            let src = match &data.k {
                EK::Var(u) => Some((*u, 0)),
                EK::Slice { base, idx: None, c, .. } if data.w == 1 && *c >= 0 => match base.k {
                    EK::Var(u) => Some((u, *c as u32)),
                    _ => None,
                },
                _ => None,
            };
            if let Some((u, bit)) = src {
                if self.d.vars[u as usize].is_net && !self.d.vars[u as usize].is_array() {
                    let sv = self.str_var(u);
                    let sw = self.d.vars[sv as usize].w;
                    args.push(Expr::new(EK::Var(sv), sw, false));
                    args.push(Expr::int32(bit as i64));
                }
            }
        }
        let e = Expr::new(EK::Sys("$__sw_gate".into(), args), 8, false);
        let nb = match timing {
            None => Stmt::Assign(LV::Var(id), e),
            Some(t) => Stmt::Nba(LV::Var(id), e, Some(t)),
        };
        let mut lr = Vec::new();
        stmt_reads(&nb, &mut lr, &self.d);
        self.d.procs[p].body = nb;
        self.d.procs[p].sens = Some(normalize_sens(lr));
        Some((id, pos))
    }
}

impl Elab {
    /// Nets joined by `tran` form groups; every member is driven by the
    /// resolution of all drivers of the group. Returns the members handled.
    fn resolve_tran_groups(&mut self, drivers: &[Vec<usize>], other: &[bool]) -> Vec<bool> {
        let nv = drivers.len();
        let mut handled = vec![false; nv];
        if self.trans.is_empty() {
            return handled;
        }
        let mut parent: Vec<usize> = (0..nv).collect();
        fn find(p: &mut Vec<usize>, x: usize) -> usize {
            let mut r = x;
            while p[r] != r {
                r = p[r];
            }
            p[x] = r;
            r
        }
        for &(a, b) in &self.trans.clone() {
            let (ra, rb) = (find(&mut parent, a as usize), find(&mut parent, b as usize));
            parent[ra] = rb;
        }
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut gi: HashMap<usize, usize> = HashMap::new();
        for &(a, b) in &self.trans.clone() {
            for v in [a as usize, b as usize] {
                let r = find(&mut parent, v);
                let g = *gi.entry(r).or_insert_with(|| {
                    groups.push(Vec::new());
                    groups.len() - 1
                });
                if !groups[g].contains(&v) {
                    groups[g].push(v);
                }
            }
        }
        for members in groups {
            if members.iter().any(|&m| other[m] || self.d.vars[m].is_array()) {
                continue;
            }
            let w = self.d.vars[members[0]].w;
            let code = members.iter().map(|&m| net_code(self.net_kind.get(&(m as VarId)).copied().unwrap_or("wire"))).max().unwrap_or(0);
            let mut args = vec![Expr::int32(code), Expr::new(EK::Var(members[0] as VarId), w, false)];
            let mut sens = Vec::new();
            for &m in &members {
                let name = self.d.vars[m].name.clone();
                let loc = self.d.vars[m].loc;
                let ty = self.var_ty[m].clone();
                for (k, &p) in drivers[m].iter().enumerate() {
                    let id = self.d.vars.len() as VarId;
                    self.d.vars.push(Var {
                        name: format!("{}$drv{}", name, k),
                        w,
                        signed: false,
                        two_state: false,
                        kind: VKind::Logic,
                        udims: vec![],
                        is_net: false,
                        init: V::zall(w),
                        arr_init: None,
                        enm: None,
                        loc,
                        automatic: false,
                        fork_local: false,
                        ct: None,
                        hh: false,
                    cm: false,
                    evo: vec![],
                    });
                    self.var_ty.push(ty.clone());
                    stmt_rewrite(&mut self.d.procs[p].body, m as VarId, id);
                    let (s0, s1) = self.drive_str.get(&p).copied().unwrap_or((6, 6));
                    args.push(Expr::int32((s0 as i64) | ((s1 as i64) << 4)));
                    args.push(Expr::new(EK::Var(id), w, false));
                    sens.push(Sens { var: id, edge: Edge::Any, elem: None });
                    self.d.four_state.push(id);
                }
            }
            for &m in &members {
                handled[m] = true;
                self.d.four_state.push(m as VarId);
                let mut a = args.clone();
                a[1] = Expr::new(EK::Var(m as VarId), w, false);
                let body = Stmt::Assign(LV::Var(m as VarId), Expr::new(EK::Sys("$__resolve".into(), a), w, false));
                let name = format!("{}.resolve", self.d.vars[m].name);
                let loc = self.d.vars[m].loc;
                self.add_proc(Proc { kind: PK::Assign, body, name, loc, sens: Some(sens.clone()), run_at_start: true });
            }
        }
        handled
    }
}

/// value of a command-line parameter: integer (decimal, 0x.., or a sized
/// literal like 8'hff), real, or "string"
fn cli_param_value(v: &str) -> Option<Expr> {
    let v = v.trim();
    if let Some(st) = v.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
        let (w, x) = val::from_str(st);
        let mut e = Expr::new(EK::Const(x), w, false);
        e.st = true;
        return Some(e);
    }
    if let Ok(i) = v.parse::<i64>() {
        let w = if i32::try_from(i).is_ok() { 32 } else { 64 };
        return Some(Expr::new(EK::Const(V::from_i64(w, i)), w, true));
    }
    if let Some(h) = v.strip_prefix("0x") {
        let u = u64::from_str_radix(h, 16).ok()?;
        return Some(Expr::new(EK::Const(V::from_u64(64, u)), 64, false));
    }
    if let Some((w, rest)) = v.split_once('\'') {
        let w: u32 = w.trim().parse().ok()?;
        let rest = rest.trim_start_matches(['s', 'S']);
        let (radix, digits) = rest.split_at(1);
        let r = match radix {
            "h" | "H" => 16,
            "d" | "D" => 10,
            "o" | "O" => 8,
            "b" | "B" => 2,
            _ => return None,
        };
        let u = u64::from_str_radix(&digits.replace('_', ""), r).ok()?;
        return Some(Expr::new(EK::Const(V::from_u64(w, u & val::mask(w))), w, false));
    }
    if let Ok(f) = v.parse::<f64>() {
        let mut e = Expr::new(EK::Const(V::N(f.to_bits(), 0)), 64, true);
        e.real = true;
        return Some(e);
    }
    None
}

#[derive(Clone)]
enum OverrideVal {
    Val(Expr),
    Type(Rc<Ty>),
    /// the value of an unpacked array parameter, in the instantiating scope
    Arr(ast::Expr, ScopeRef),
}

fn normalize_sens_keep_edges(l: Vec<Sens>) -> Vec<Sens> {
    let mut out: Vec<Sens> = Vec::new();
    for s in l {
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// the text of a (class) type for messages
pub fn type_text(t: &ast::DataType) -> String {
    match &t.kind {
        TypeKind::Named(Some(p), n) => format!("{}::{}", p, n),
        TypeKind::Named(None, n) => n.clone(),
        TypeKind::ClassSpec(Some(p), n, _) => format!("{}::{} #(...)", p, n),
        TypeKind::ClassSpec(None, n, _) => format!("{} #(...)", n),
        TypeKind::Scoped(b, n) => format!("{}::{}", type_text(b), n),
        _ => "<type>".into(),
    }
}

/// a name for a value in a message
fn value_name(e: &ast::Expr) -> String {
    match show_name(e).as_str() {
        "<expr>" => "the value".into(),
        n => n.to_string(),
    }
}

fn show_name(e: &ast::Expr) -> String {
    match &e.k {
        AK::Id(n) => n.clone(),
        AK::Scoped(p, n) => format!("{}::{}", p, n),
        AK::TScoped(t, n) => format!("{}::{}", crate::elab::type_text(t), n),
        AK::Member(b, n) => format!("{}.{}", show_name(b), n),
        AK::Index(b, i) => format!("{}[{}]", show_name(b), index_text(i)),
        AK::Range(b, h, lo) => format!("{}[{}:{}]", show_name(b), index_text(h), index_text(lo)),
        AK::IdxRange(b, st, w, up) => format!("{}[{}{}:{}]", show_name(b), index_text(st), if *up { "+" } else { "-" }, index_text(w)),
        _ => "<expr>".into(),
    }
}

/// the source text of a simple index expression (names, small decimal
/// literals, unary / binary operators); `...` for anything else
fn index_text(e: &ast::Expr) -> String {
    match &e.k {
        AK::Num(n) if n.fill.is_none() && n.size.is_none() && n.b.bits() == 0 => n.a.to_string(),
        AK::Id(_) | AK::Scoped(..) | AK::Member(..) | AK::Index(..) => show_name(e),
        AK::Dollar => "$".into(),
        AK::Unop(o, x) => format!("{}{}", o, index_text(x)),
        AK::Binop(o, a, b) => format!("{}{}{}", index_text(a), o, index_text(b)),
        _ => "...".into(),
    }
}

fn count_index_depth(e: &ast::Expr) -> usize {
    match &e.k {
        AK::Index(b, _) => 1 + count_index_depth(b),
        _ => 0,
    }
}

/// all packed dims of a type including element dims (outermost first)
fn packed_dims_all(t: &Ty) -> Vec<(i64, i64)> {
    let mut d = t.dims.clone();
    if let Some(e) = &t.elem {
        d.extend(packed_dims_all(e));
    } else if d.is_empty() && t.w > 1 {
        d.push(((t.w - 1) as i64, 0));
    }
    d
}

/// geometry of a single index into a packed type: (mul, c, elem width, elem type)
/// bit and part selects apply to integral values only
fn select_ok(t: &Ty, l: Loc) -> R<()> {
    if !t.dims.is_empty() {
        // an array of events or reals laid out in a struct
        return Ok(());
    }
    match t.kind {
        VKind::Real => err(l, "a bit or part select of a real value"),
        VKind::Event => err(l, "a bit or part select of an event"),
        _ => Ok(()),
    }
}

fn index_geom(t: &Rc<Ty>, l: Loc) -> R<(i64, i64, u32, Rc<Ty>)> {
    select_ok(t, l)?;
    let (dims, elem): (Vec<(i64, i64)>, Option<Rc<Ty>>) = if t.dims.is_empty() {
        // a single bit (a scalar or a bit-select) has no dimension to select
        // (IEEE 1800-2017 7.4.6, 11.5.1)
        if t.w == 1 && t.kind == VKind::Logic && t.strukt.is_none() && t.elem.is_none() && t.enm.is_none() && t.cls.is_none() && t.cont.is_none() && t.vif.is_none() {
            return err(l, "too many indices: a single bit has no dimension left to select");
        }
        if t.w >= 1 && t.strukt.is_none() || t.strukt.is_some() {
            (vec![((t.w as i64) - 1, 0)], None)
        } else {
            return err(l, "too many indices");
        }
    } else {
        (t.dims.clone(), t.elem.clone())
    };
    let (dl, dr) = dims[0];
    let rest = &dims[1..];
    let ew: u32 = if !rest.is_empty() {
        t.w / dim_len((dl, dr)) as u32
    } else {
        match &elem {
            Some(e) => e.w,
            None => 1,
        }
    };
    let (mul, c) = if dl >= dr { (ew as i64, -dr * ew as i64) } else { (-(ew as i64), dr * ew as i64) };
    let rt = if !rest.is_empty() {
        Rc::new(Ty { w: ew, s: false, two: t.two, kind: VKind::Logic, dims: rest.to_vec(), elem, strukt: None, enm: None, cont: None, un: vec![], cls: None, vif: None, tn: None })
    } else {
        match elem {
            Some(e) => e,
            None => Rc::new(Ty::bits(1, false, t.two)),
        }
    };
    Ok((mul, c, ew, rt))
}

fn elem_w(t: &Ty) -> (i64, Vec<(i64, i64)>) {
    let dims: Vec<(i64, i64)> = if t.dims.is_empty() { vec![((t.w as i64) - 1, 0)] } else { t.dims.clone() };
    let rest = &dims[1..];
    let ew = if !rest.is_empty() {
        t.w as i64 / dim_len(dims[0])
    } else {
        match &t.elem {
            Some(e) => e.w as i64,
            None => 1,
        }
    };
    (ew, dims)
}

/// `dead`: in a branch a constant condition never takes, where a reversed
/// part select is accepted (it can never be evaluated)
fn range_geom(t: &Rc<Ty>, m: i64, ls: i64, l: Loc, dead: bool) -> R<(i64, u32, Rc<Ty>)> {
    select_ok(t, l)?;
    let (ew, dims) = elem_w(t);
    let (dl, dr) = dims[0];
    // the first index addresses the more significant end (IEEE 1364-2005
    // 5.2.1); a range of one element, [0:0], has no direction
    if m != ls && dl != dr && (dl > dr) != (m > ls) && !dead {
        return err(l, format!("part-select [{}:{}] is reversed with respect to the declared range [{}:{}]", m, ls, dl, dr));
    }
    let n = (m - ls).abs() + 1;
    let off = if dl >= dr { (m.min(ls) - dr) * ew } else { (dr - m.max(ls)) * ew };
    let mut nd = vec![if dl >= dr { (n - 1, 0) } else { (0, n - 1) }];
    nd.extend_from_slice(&dims[1..]);
    let rt = Rc::new(Ty { w: (n * ew) as u32, s: false, two: t.two, kind: VKind::Logic, dims: nd, elem: if t.dims.is_empty() { None } else { t.elem.clone() }, strukt: None, enm: None, cont: None, un: vec![], cls: None, vif: None, tn: None });
    Ok((off, n as u32, rt))
}

fn idxrange_geom(t: &Rc<Ty>, w: i64, plus: bool, l: Loc) -> R<(i64, i64, Rc<Ty>)> {
    select_ok(t, l)?;
    if w <= 0 {
        return err(l, format!("the width of an indexed part-select must be positive, not {}", w));
    }
    let (ew, dims) = elem_w(t);
    let (dl, dr) = dims[0];
    let (mul, c) = match (dl >= dr, plus) {
        (true, true) => (ew, -dr * ew),
        (true, false) => (ew, (-w + 1 - dr) * ew),
        (false, true) => (-ew, (dr - w + 1) * ew),
        (false, false) => (-ew, dr * ew),
    };
    let mut nd = vec![if dl >= dr { (w - 1, 0) } else { (0, w - 1) }];
    nd.extend_from_slice(&dims[1..]);
    let rt = Rc::new(Ty { w: (w * ew) as u32, s: false, two: t.two, kind: VKind::Logic, dims: nd, elem: if t.dims.is_empty() { None } else { t.elem.clone() }, strukt: None, enm: None, cont: None, un: vec![], cls: None, vif: None, tn: None });
    Ok((mul, c, rt))
}

/// a packed struct or a packed array of more than one dimension or of
/// structs: an assignment pattern `default:` applies to its elements
fn packed_aggregate(t: &Ty) -> bool {
    t.strukt.is_some() || (!t.dims.is_empty() && (t.dims.len() > 1 || t.elem.as_ref().map(|e| e.strukt.is_some()).unwrap_or(false)))
}

/// type `a` matches type `b` for a type key of an assignment pattern
fn same_simple_type(a: &Ty, b: &Ty) -> bool {
    a.kind == b.kind && a.w == b.w && a.s == b.s && a.two == b.two && a.strukt.is_none() == b.strukt.is_none() && a.cls == b.cls && a.cont.is_none() && b.cont.is_none()
}

/// expression `e` reads variable `v`
fn reads_var(e: &Expr, v: VarId) -> bool {
    match &e.k {
        EK::Var(x) => *x == v,
        EK::Elem(x, idx) => *x == v || idx.iter().any(|i| reads_var(i, v)),
        EK::Slice { base, idx, .. } => reads_var(base, v) || idx.as_ref().map(|i| reads_var(i, v)).unwrap_or(false),
        EK::Un(_, a) | EK::Ext(a) | EK::Repl(_, a) | EK::ToReal(a) | EK::FromReal(a) => reads_var(a, v),
        EK::Bin(_, a, b) => reads_var(a, v) || reads_var(b, v),
        EK::Cond(a, b, c) => reads_var(a, v) || reads_var(b, v) || reads_var(c, v),
        EK::Concat(l) | EK::Sys(_, l) => l.iter().any(|x| reads_var(x, v)),
        _ => true,
    }
}

/// a packed struct with both two-state and four-state members
fn mixed_two_state(t: &Ty) -> bool {
    match &t.strukt {
        Some(si) if !t.two && t.kind == VKind::Logic && si.tag.is_none() => {
            si.fields.iter().map(|f| f.2.w).sum::<u32>() == t.w && si.fields.iter().any(|f| f.2.two || mixed_two_state(&f.2))
        }
        _ => false,
    }
}

/// `r` (a value of packed struct type `t` at bit offset `off`) with the
/// bits of its two-state members converted to two-state
fn two_state_members(t: &Ty, r: &Expr, off: i64) -> Expr {
    let si = t.strukt.as_ref().unwrap();
    let mut fs: Vec<&(String, i64, Rc<Ty>)> = si.fields.iter().collect();
    fs.sort_by_key(|f| std::cmp::Reverse(f.1));
    let parts = fs
        .into_iter()
        .map(|(_, fo, ft)| {
            if mixed_two_state(ft) {
                return two_state_members(ft, r, off + fo);
            }
            let x = Expr::new(EK::Slice { base: Box::new(r.clone()), idx: None, mul: 0, c: off + fo }, ft.w, false);
            if ft.two {
                Expr::new(EK::Sys("$__2state".into(), vec![x]), ft.w, false)
            } else {
                x
            }
        })
        .collect();
    Expr::new(EK::Concat(parts), t.w, r.s)
}

/// evaluating `e` has no side effects (it may be evaluated more than once)
fn side_effect_free(e: &Expr) -> bool {
    match &e.k {
        EK::Const(_) | EK::Var(_) => true,
        EK::Elem(_, idx) => idx.iter().all(side_effect_free),
        EK::Sys(n, a) => (n.starts_with("$__fill") || n == "$__2state") && a.iter().all(side_effect_free),
        EK::Slice { base, idx, .. } => side_effect_free(base) && idx.as_ref().map(|i| side_effect_free(i)).unwrap_or(true),
        EK::Un(_, a) | EK::Ext(a) | EK::Repl(_, a) => side_effect_free(a),
        EK::Bin(_, a, b) => side_effect_free(a) && side_effect_free(b),
        EK::Cond(a, b, c) => side_effect_free(a) && side_effect_free(b) && side_effect_free(c),
        EK::Concat(l) => l.iter().all(side_effect_free),
        _ => false,
    }
}

/// a select with a variable index of a two-state value: bits out of range
/// (or an x/z index) read as 0 (IEEE 1800 11.5.1)
fn two_state_sel(two: bool, e: Expr) -> Expr {
    if two && matches!(&e.k, EK::Slice { idx: Some(_), .. }) {
        let (w, s) = (e.w, e.s);
        return Expr::new(EK::Sys("$__2state".into(), vec![e]), w, s);
    }
    e
}

fn mk_slice(be: Expr, ie: Expr, mul: i64, c: i64, w: u32, s: bool) -> Expr {
    if let EK::Const(v) = &ie.k {
        if !v.has_xz() {
            if let Some(k) = eval::to_i64(v, ie.w, ie.s) {
                return Expr::new(EK::Slice { base: Box::new(be), idx: None, mul: 0, c: mul * k + c }, w, s);
            }
        }
    }
    Expr::new(EK::Slice { base: Box::new(be), idx: Some(Box::new(ie)), mul, c }, w, s)
}

/// redirect the element writes of the whole-array assignment `s` from `from` to `to`
fn retarget_elems(s: &mut Stmt, from: VarId, to: VarId) {
    match s {
        Stmt::Assign(LV::Elem(v, _), _) if *v == from => *v = to,
        Stmt::Block(_, l) => l.iter_mut().for_each(|x| retarget_elems(x, from, to)),
        Stmt::Line(_, b) => retarget_elems(b, from, to),
        _ => {}
    }
}

/// give the nonblocking assignments of `s` (a whole-array assignment) the
/// intra-assignment timing `tm`
fn set_nba_timing(s: &mut Stmt, tm: &Timing) {
    match s {
        Stmt::Nba(_, _, t @ None) => *t = Some(tm.clone()),
        Stmt::Block(_, l) => l.iter_mut().for_each(|x| set_nba_timing(x, tm)),
        Stmt::Line(_, b) => set_nba_timing(b, tm),
        _ => {}
    }
}

fn lslice(bl: LV, ie: Expr, mul: i64, c: i64, w: u32, bw: u32) -> LV {
    if let EK::Const(v) = &ie.k {
        if !v.has_xz() {
            if let Some(k) = eval::to_i64(v, ie.w, ie.s) {
                return LV::Slice { base: Box::new(bl), idx: None, mul: 0, c: mul * k + c, w, bw };
            }
        }
    }
    LV::Slice { base: Box::new(bl), idx: Some(ie), mul, c, w, bw }
}

/// an lvalue passed where an expression is expected ($fscanf outputs): encode as Sys("$__lv")
fn lv_as_expr(lv: &LV) -> Expr {
    match lv {
        LV::Var(v) => Expr::new(EK::Var(*v), 0, false),
        LV::Elem(v, i) => Expr::new(EK::Elem(*v, i.clone()), 0, false),
        _ => Expr::new(EK::Sys("$__badlv".into(), vec![]), 0, false),
    }
}

fn all_indices(dims: &[(i64, i64)]) -> Vec<Vec<i64>> {
    let mut out = vec![vec![]];
    for (l, r) in dims {
        let step = if l <= r { 1 } else { -1 };
        let mut next = Vec::new();
        for prefix in &out {
            let mut i = *l;
            loop {
                let mut p = prefix.clone();
                p.push(i);
                next.push(p);
                if i == *r {
                    break;
                }
                i += step;
            }
        }
        out = next;
    }
    out
}

/// an expression with side effects (a call, an assignment, ...)
fn ast_impure(e: &ast::Expr) -> bool {
    match &e.k {
        AK::Call(..) | AK::MethodCall(..) | AK::SysCall(..) | AK::IncDec(..) | AK::AssignX(..) | AK::With(..) | AK::ClassNew(..) | AK::RandWith(..) => true,
        AK::Index(a, b) | AK::Binop(_, a, b) | AK::ValRange(a, b) => ast_impure(a) || ast_impure(b),
        AK::Range(a, b, c) | AK::IdxRange(a, b, c, _) | AK::Cond(a, b, c) => ast_impure(a) || ast_impure(b) || ast_impure(c),
        AK::Member(a, _) | AK::Unop(_, a) | AK::Cast(_, a) => ast_impure(a),
        AK::Concat(v) | AK::Inside(_, v) => v.iter().any(ast_impure),
        AK::Repl(a, v) => ast_impure(a) || v.iter().any(ast_impure),
        _ => false,
    }
}
