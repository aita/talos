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
    /// elements are handles of objects of this class
    pub ecls: Option<u32>,
    /// elements are events (handles of event objects, see heap.rs)
    pub eev: bool,
    /// elements are structs holding handles (events, class handles) at
    /// arbitrary bit offsets: the collector scans their bits
    pub ehh: bool,
    /// bit offsets of the events inside an element that is a struct (or an
    /// array of structs) holding events: a new element gets new event objects
    pub eevo: Vec<u32>,
    /// elements are of this enum type
    pub eenm: Option<Rc<EnumInfo>>,
    /// keys of an associative array are handles of objects of this class
    pub kcls: Option<u32>,
    /// `%p` layout of an element that is a struct (see `cont::fmt_desc`)
    pub epf: Option<Rc<str>>,
    /// elements are structs (or arrays of them) holding containers: they
    /// are compared and printed through their layout `epf` (see sdyn.rs)
    pub edeep: bool,
    /// `%p` layout of the key type of an associative array indexed by a
    /// struct or array (see `cont::fmt_desc`)
    pub kdesc: Option<Rc<str>>,
    /// the key type holds containers: keys are compared by contents
    /// (see sdyn.rs)
    pub kdeep: bool,
    /// the key type is a struct or array holding class handles or strings
    /// (not a class handle itself): the collector scans the key bits
    pub khh: bool,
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
        e.cls = self.ecls;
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
    /// (IEEE 1800-2023 7.12.5)
    Map,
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
    /// a struct (or array of structs) holding handles: the collector scans its bits
    pub hh: bool,
    /// a struct (or array of structs) holding containers of struct members
    /// (see sdyn.rs): its values are copied only by the interpreter
    pub cm: bool,
    /// bit offsets of the events inside each element of a struct (or array
    /// of structs) holding events: each gets a new event object at creation
    pub evo: Vec<u32>,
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
    /// a class handle of this (static) class
    pub cls: Option<u32>,
    /// an unsized literal whose leftmost bit is x or z: that bit fills
    /// a wider context (IEEE 1364-2005 3.5.1)
    pub xext: bool,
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
    /// property `idx` of the object whose handle `base` evaluates to
    Prop(Box<Expr>, u32),
    /// a new object of a class, then its constructor (if any) called with the
    /// handle followed by the arguments; the value is the handle
    New(u32, Option<FuncId>, Vec<Expr>),
    /// virtual method call: statically bound method (for the formals), vtable
    /// slot, arguments (the first one is the object handle)
    VCall(FuncId, u32, Vec<Expr>),
    /// `$cast(target, src)`: assigns when the cast succeeds; value 1/0
    DynCast(Box<LV>, Box<Expr>, CastTo),
    /// `randomize()` call
    Randomize(Box<RandCall>),
    /// a statement executed for its effects, then the value of the expression
    /// (a function call with output arguments inside an expression)
    Seq(Box<Stmt>, Box<Expr>),
}

/// target of a dynamic cast
#[derive(Debug, Clone)]
pub enum CastTo {
    /// a class handle of this class (or a derived one)
    Class(u32),
    Enum(Rc<EnumInfo>),
    /// any value (plain conversion)
    Any,
}

/// a constraint item (elaborated)
#[derive(Debug, Clone)]
pub enum RC {
    /// boolean constraint, soft
    Expr(Expr, bool),
    Impl(Expr, Vec<RC>),
    If(Expr, Vec<RC>, Vec<RC>),
    /// foreach over a container: container (storage expression), index variable
    Foreach(Expr, VarId, Vec<RC>),
    /// foreach over a fixed range: index variable, left, right
    ForRange(VarId, i64, i64, Vec<RC>),
    /// distribution: expression, items (low, high, weight, per range)
    Dist(Expr, Vec<(Expr, Option<Expr>, Expr, bool)>),
    Unique(Vec<Expr>),
    Before(Vec<Expr>, Vec<Expr>),
}

/// a `randomize()` call
#[derive(Debug, Clone)]
pub struct RandCall {
    /// the object (None: std::randomize)
    pub obj: Option<Expr>,
    /// variable bound to the object handle while inline constraints are evaluated
    pub with_this: Option<VarId>,
    pub with: Vec<RC>,
    /// explicit random variables: randomize(a, b) / std::randomize(a, b)
    pub vars: Vec<Expr>,
}

/// a class property at run time
#[derive(Debug, Clone)]
pub struct FieldRt {
    pub name: String,
    pub w: u32,
    pub s: bool,
    pub kind: VKind,
    /// container property: the element storage descriptor
    pub ct: Option<Rc<CTy>>,
    /// a class handle (of this class)
    pub cls: Option<u32>,
    pub enm: Option<Rc<EnumInfo>>,
    /// initial value of a new object
    pub init: V,
    /// 0 none, 1 rand, 2 randc
    pub rand: u8,
    /// a fixed-size array laid out in the property: element width, count,
    /// signedness, enum type
    pub elem: Option<(u32, u32, bool, Option<Rc<EnumInfo>>)>,
    /// the same for the innermost elements of a multi-dimensional array
    /// (the solver's variables)
    pub leaf: Option<(u32, u32, bool, Option<Rc<EnumInfo>>)>,
    /// descriptor used for writes (element width, init)
    pub desc: Rc<CTy>,
    /// declared type class, for VPI (of the elements of an array property:
    /// `edecl`), and the declared range of a fixed-size array property
    pub decl: DeclKind,
    pub edecl: DeclKind,
    pub udim: Option<(i64, i64)>,
}

/// a constraint block at run time
#[derive(Debug, Clone)]
pub struct ConsRt {
    pub name: String,
    pub items: Vec<RC>,
    /// the class it was declared in (whose `this` variable it uses)
    pub owner: u32,
}

/// built-in classes
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Builtin {
    Mailbox,
    Semaphore,
    Process,
}

/// a class at run time
#[derive(Debug, Clone, Default)]
pub struct ClassRt {
    pub name: String,
    pub parent: Option<u32>,
    pub fields: Vec<FieldRt>,
    /// virtual methods by slot (u32::MAX: pure virtual)
    pub vtable: Vec<FuncId>,
    /// constraint blocks (inherited ones first, overridden by name)
    pub cons: Vec<ConsRt>,
    /// the variable holding the object handle in this class's constraints
    pub this_var: VarId,
    /// static random properties: variable, variable holding its rand_mode
    pub static_rand: Vec<(VarId, VarId)>,
    /// static constraint blocks: name, variable holding its constraint_mode
    pub static_cons: Vec<(String, VarId)>,
    pub pre_rand: Option<FuncId>,
    pub post_rand: Option<FuncId>,
    pub builtin: Option<Builtin>,
    /// derived from a built-in class: the property holding the built-in object
    pub bbase: Option<u32>,
    /// interface classes implemented (transitively)
    pub ifaces: Vec<u32>,
    /// interface method -> implementation (calls with slot IFACE_SLOT)
    pub imap: Vec<(FuncId, FuncId)>,
}

/// the vtable slot of a call through an interface class handle: the method
/// is found in the object's class interface map
pub const IFACE_SLOT: u32 = u32::MAX;

impl ClassRt {
    /// is class `c` this class `d`, derived from it or an implementation of interface class `d`
    pub fn derives(classes: &[ClassRt], mut c: u32, d: u32) -> bool {
        loop {
            if c == d || classes.get(c as usize).map(|x| x.ifaces.contains(&d)).unwrap_or(false) {
                return true;
            }
            match classes.get(c as usize).and_then(|x| x.parent) {
                Some(p) => c = p,
                None => return false,
            }
        }
    }
}

impl Expr {
    pub fn new(k: EK, w: u32, s: bool) -> Expr {
        Expr { k, w, s, real: false, st: false, ct: None, cls: None, xext: false }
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
    /// property of an object: handle expression, property index
    Prop(Box<Expr>, u32),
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
    /// intra-assignment `repeat (count) @(event)` (non-blocking assignments only)
    Repeat(Expr, Vec<EvTerm>),
    /// synchronous drive of a clocking block output (IEEE 1800-2017 14.16)
    Drive(Box<ClkDrive>),
}

/// timing of a synchronous drive `cb.out <= ##n v`: the update is made `n`
/// clocking events later (with n = 0: at the clocking event of the current
/// time step if it already occurred, else at the next one), plus the
/// output skew
#[derive(Debug, Clone)]
pub struct ClkDrive {
    pub n: Expr,
    /// the clocking block event
    pub ev: Vec<EvTerm>,
    pub skew: Expr,
    /// the clocking event occurred in the current time step
    pub fired: Expr,
    /// an edge output skew (14.4) other than the edge of the clocking
    /// event: after the clocking event the drive waits for this edge of the
    /// clock signal, unless the condition (the event was such an edge)
    /// holds; the skew delay follows
    pub edge: Option<(Vec<EvTerm>, Expr)>,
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
    /// virtual task (or void function) call: statically bound method, vtable slot,
    /// inputs (the first one is the object handle), outputs (formals of the static method)
    VTask(FuncId, u32, Vec<Expr>, Vec<(LV, VarId)>),
    Return(Option<Expr>),
    Break,
    Continue,
    Disable(BlockId),
    DisableFork,
    Null,
    Fork(ForkKind, Vec<Stmt>),
    /// `-> e` (false) / `->> [#d] e` (true): an expression of event type (a
    /// handle of an event object, see heap.rs), nonblocking, delay
    Trigger(Expr, bool, Option<Expr>),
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
    /// variables declared `automatic` in the blocks of a static task or
    /// function: a fresh copy for each call (IEEE 1800-2017 6.21)
    pub autos: Vec<VarId>,
    /// formals passed by reference (`ref`, `const ref`): aliases of their
    /// actuals while the call runs (IEEE 1800-2017 13.5.2)
    pub refs: Vec<VarId>,
    /// the ones declared `ref static`: always aliases
    pub static_refs: Vec<VarId>,
    /// static variables declared in the subroutine (not in `locals`: they
    /// keep their values between calls)
    pub statics: Vec<VarId>,
}

impl Func {
    /// whether `v` is a variable of the subroutine's frame (an argument, a
    /// local, the return value)
    pub fn owns(&self, v: VarId) -> bool {
        self.ret == Some(v) || self.args.iter().any(|a| a.1 == v) || self.locals.contains(&v) || self.autos.contains(&v)
    }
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
    /// action blocks of deferred immediate assertions: (final, action), run
    /// through `$__deferred(index)`
    pub deferred_actions: Vec<(bool, Stmt)>,
    /// `disable` of a block elaborated after the statement: the block's id
    pub block_alias: std::collections::HashMap<BlockId, BlockId>,
    /// hierarchical scope paths of module tasks and functions (for VPI)
    pub func_scopes: Vec<(String, FuncId)>,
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
    /// messages of elaboration `$warning` / `$info` tasks (20.11), printed
    /// before the simulation starts
    pub elab_msgs: Vec<String>,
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
    /// statement, toggle and FSM state coverage (see codecov.rs)
    pub code_cov: crate::codecov::CodeCov,
    /// classes (index = class id)
    pub classes: Vec<ClassRt>,
    /// a pseudo variable touched whenever an object in the heap changes
    /// (wakes up waits on class properties, mailboxes, semaphores)
    pub heap_var: Option<VarId>,
    /// a pseudo variable touched whenever an event object is triggered
    /// (wakes up waits on events, see `$__ev_state`)
    pub ev_var: Option<VarId>,
    /// module / interface instances (for VPI): filled by elaboration
    pub insts: Vec<InstInfo>,
    /// declared type of each variable (index = variable id), for VPI
    pub var_decls: Vec<VarDecl>,
    /// parameters of non-instance scopes (genvars of generate loops), for VPI
    pub scope_params: Vec<(String, ParamInfo)>,
    /// initial procedures of program blocks: process -> program instance
    pub prog_procs: std::collections::HashMap<u32, u32>,
    /// number of program instances
    pub n_programs: u32,
    /// specify blocks: path delays and timing checks
    pub specify: crate::specify::SpecifyDesign,
    /// bidirectional switch networks
    pub switches: crate::switch::SwitchDesign,
    /// nets with strength: net -> its hidden strength variable (8 bits per
    /// bit, see switch::enc), for %v and MOS switches
    pub str_of: std::collections::HashMap<VarId, VarId>,
    /// $countdrivers: the drivers of a net that is not part of a switch
    /// network: (variable, -1) holds a driver's value with the net's
    /// width, (variable, b) the strength-encoded output of a gate driving
    /// bit b (see switch::enc); a net with no entry is its own driver if
    /// it has one continuous driver
    pub drv_src: std::collections::HashMap<VarId, Vec<(VarId, i64)>>,
    /// nets with exactly one continuous driver and no resolution
    pub single_drv: std::collections::HashSet<VarId>,
    /// DPI-C imports and exports
    pub dpi: crate::dpi::DpiDesign,
    /// processes that run non-constant variable initializers: started
    /// before all other processes (static initialization)
    pub static_init: Vec<u32>,
    /// branches of `fork ... join_none` statements inside functions: run as
    /// new threads by `$__spawn(k)` (a function cannot suspend)
    pub fn_forks: Vec<Vec<Stmt>>,
}

/// declared type class of a variable (selects its VPI object type)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DeclKind {
    #[default]
    Logic,
    Bit,
    Integer,
    Time,
    Byte,
    ShortInt,
    Int,
    LongInt,
    Real,
    Str,
    Struct,
    Enum,
    /// a class handle (see VarDecl::cls)
    Class,
    /// events, containers: not visible through VPI
    Other,
}

/// declared type of a variable, for VPI
#[derive(Debug, Clone, Default)]
pub struct VarDecl {
    pub kind: DeclKind,
    /// outermost packed range [left:right] of a vector (None: scalar or a
    /// built-in integer type, whose range is [w-1:0])
    pub range: Option<(i64, i64)>,
    /// the class of a class handle variable
    pub cls: Option<u32>,
}

/// a parameter or localparam of an instance, for VPI
#[derive(Debug, Clone)]
pub struct ParamInfo {
    pub name: String,
    pub val: V,
    pub w: u32,
    pub signed: bool,
    pub real: bool,
    pub string: bool,
    pub local: bool,
}

/// a module or interface instance, for VPI
#[derive(Debug, Clone)]
pub struct InstInfo {
    pub path: String,
    /// the library of the module
    pub lib: String,
    /// module (definition) name
    pub def: String,
    pub interface: bool,
    pub loc: Loc,
    pub params: Vec<ParamInfo>,
    /// ports: name, direction ("input", "output", "inout", "ref", "interface"), variable
    pub ports: Vec<(String, &'static str, Option<VarId>)>,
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

/// like has_timing, but task calls count only if the task body has timing
pub fn has_timing_f(s: &Stmt, funcs: &[Func]) -> bool {
    let _t = Trav::new();
    fn go(s: &Stmt, funcs: &[Func], depth: u32) -> bool {
        match s {
            Stmt::Task(f, ..) => {
                if !first_visit(2, *f) {
                    return false;
                }
                depth < 32 && funcs.get(*f as usize).map(|f| go(&f.body, funcs, depth + 1)).unwrap_or(true)
            }
            // a virtual task may be overridden by one with timing
            Stmt::VTask(f, ..) => funcs.get(*f as usize).map(|f| f.is_task).unwrap_or(true),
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
    let _t = Trav::new();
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
            if let EK::Sys(n, _) = &e.k {
                // heap-dependent built-ins (mailboxes, semaphores, processes)
                if n.starts_with("$__h") {
                    heap_reads(out, des);
                }
                // the state of an event object
                if n.starts_with("$__ev_") {
                    if let Some(v) = des.ev_var {
                        out.push(Sens { var: v, edge: Edge::Any, elem: None });
                    }
                }
            }
        }
        EK::Prop(b, _) => {
            expr_reads(b, out, des);
            heap_reads(out, des);
        }
        EK::New(_, _, args) => {
            for x in args {
                expr_reads(x, out, des);
            }
        }
        EK::DynCast(l, a, _) => {
            lv_reads(l, out, des);
            expr_reads(a, out, des);
        }
        EK::Seq(st, x) => {
            // variables the statement sets (temporaries, pattern variables,
            // output arguments) are written before they are read here
            let mut rs = Vec::new();
            stmt_reads_depth(st, &mut rs, des, 1);
            expr_reads(x, &mut rs, des);
            let mut ws = Vec::new();
            stmt_writes(st, &mut ws, des);
            out.extend(rs.into_iter().filter(|r| !ws.iter().any(|w| w.var == r.var && w.elem.is_none() && !des.vars[w.var as usize].is_array())));
        }
        EK::Randomize(rc) => {
            if let Some(o) = &rc.obj {
                expr_reads(o, out, des);
            }
            for x in &rc.vars {
                expr_reads(x, out, des);
            }
            heap_reads(out, des);
        }
        EK::VCall(f, _, args) | EK::Call(f, args) => {
            // output / inout arguments follow the inputs as
            // `AssignE(target, Var(formal))` (see Ev::call_av): the formal
            // is written by the call, not read by the caller; only the
            // target's index expressions are read
            let n_in = des.funcs.get(*f as usize).map_or(args.len(), |func| func.args.iter().filter(|a| a.0 != "output").count());
            for (k, x) in args.iter().enumerate() {
                match &x.k {
                    EK::AssignE(lv, fv, None) if k >= n_in && matches!(fv.k, EK::Var(_)) => lv_reads(lv, out, des),
                    _ => expr_reads(x, out, des),
                }
            }
            // a function reads globals referenced in its body (not the
            // variables it declares, static ones included: IEEE 1800-2017
            // 9.2.2.2.1; a continuous assignment of f(a) where f counts with
            // a static loop variable would wake itself up forever)
            if !first_visit(0, *f) {
                return;
            }
            if let Some(func) = des.funcs.get(*f as usize) {
                let mut inner = Vec::new();
                stmt_reads_depth(&func.body, &mut inner, des, 1);
                let own: Vec<VarId> = func.args.iter().map(|a| a.1).chain(func.locals.iter().copied()).chain(func.statics.iter().copied()).chain(func.ret).collect();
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

pub fn lv_reads(lv: &LV, out: &mut Vec<Sens>, des: &Design) {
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
        LV::Prop(b, _) => expr_reads(b, out, des),
    }
}

/// the heap pseudo variable is read
fn heap_reads(out: &mut Vec<Sens>, des: &Design) {
    if let Some(h) = des.heap_var {
        out.push(Sens { var: h, edge: Edge::Any, elem: None });
    }
}

pub fn stmt_reads(s: &Stmt, out: &mut Vec<Sens>, des: &Design) {
    let _t = Trav::new();
    stmt_reads_depth(s, out, des, 0)
}

// Function bodies are visited once per traversal (reads, writes, timing):
// recursive methods would otherwise make the walks exponential or endless.
thread_local! {
    static SEEN: std::cell::RefCell<(u32, std::collections::HashSet<(u8, FuncId)>)> = Default::default();
}

/// a traversal in progress (the set of visited functions is reset when the outermost one starts)
struct Trav;
impl Trav {
    fn new() -> Trav {
        SEEN.with(|s| {
            let mut s = s.borrow_mut();
            if s.0 == 0 {
                s.1.clear();
            }
            s.0 += 1;
        });
        Trav
    }
}
impl Drop for Trav {
    fn drop(&mut self) {
        SEEN.with(|s| s.borrow_mut().0 -= 1);
    }
}

/// first visit of function `f` in the current traversal of this kind
fn first_visit(kind: u8, f: FuncId) -> bool {
    SEEN.with(|s| s.borrow_mut().1.insert((kind, f)))
}

fn stmt_reads_depth(s: &Stmt, out: &mut Vec<Sens>, des: &Design, depth: u32) {
    if depth > 16 {
        return;
    }
    let r = |e: &Expr, out: &mut Vec<Sens>| expr_reads(e, out, des);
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
        Stmt::VTask(f, _, ins, outs) | Stmt::Task(f, ins, outs) => {
            for e in ins {
                r(e, out);
            }
            for (lv, _) in outs {
                lv_reads(lv, out, des);
            }
            if !first_visit(0, *f) {
                return;
            }
            if let Some(func) = des.funcs.get(*f as usize) {
                let mut inner = Vec::new();
                stmt_reads_depth(&func.body, &mut inner, des, depth + 1);
                let own: Vec<VarId> = func.args.iter().map(|a| a.1).chain(func.locals.iter().copied()).chain(func.statics.iter().copied()).collect();
                out.extend(inner.into_iter().filter(|s| !own.contains(&s.var)));
            }
        }
        Stmt::Return(Some(e)) => r(e, out),
        Stmt::Trigger(e, _, d) => {
            r(e, out);
            if let Some(d) = d {
                r(d, out)
            }
        }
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
            LV::Prop(..) => {
                if let Some(h) = des.heap_var {
                    out.push(Sens { var: h, edge: Edge::Any, elem: None })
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
            Stmt::VTask(f, _, _, outs) | Stmt::Task(f, _, outs) => {
                for (lv, _) in outs {
                    lv_w(lv, out, des)
                }
                if depth < 16 && first_visit(1, *f) {
                    if let Some(func) = des.funcs.get(*f as usize) {
                        go(&func.body, out, des, depth + 1)
                    }
                }
            }
            _ => {}
        }
    }
    let _t = Trav::new();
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

/// Reads of `s` that may observe a value from before the statement started:
/// reads of a variable after it has been fully assigned (by a blocking
/// assignment on every path so far) are left out. This is what `@*` is
/// sensitive to, as in iverilog: a loop index or temporary set before use
/// does not wake the block, a variable read before its write does.
pub fn stmt_reads_before_write(s: &Stmt, out: &mut Vec<Sens>, des: &Design) {
    use std::collections::HashSet;
    fn keep(rs: Vec<Sens>, def: &HashSet<VarId>, out: &mut Vec<Sens>) {
        out.extend(rs.into_iter().filter(|r| !def.contains(&r.var)));
    }
    fn go(s: &Stmt, def: &mut HashSet<VarId>, out: &mut Vec<Sens>, des: &Design) {
        match s {
            Stmt::Block(_, l) => {
                for x in l {
                    go(x, def, out, des)
                }
            }
            Stmt::Line(_, b) => go(b, def, out, des),
            Stmt::Assign(lv, e) => {
                let mut rs = Vec::new();
                expr_reads(e, &mut rs, des);
                lv_reads(lv, &mut rs, des);
                keep(rs, def, out);
                if let LV::Var(v) = lv {
                    def.insert(*v);
                }
            }
            Stmt::If(c, a, b) => {
                let mut rs = Vec::new();
                expr_reads(c, &mut rs, des);
                keep(rs, def, out);
                let mut da = def.clone();
                go(a, &mut da, out, des);
                let mut db = def.clone();
                go(b, &mut db, out, des);
                *def = da.intersection(&db).copied().collect();
            }
            Stmt::Case(..) | Stmt::While(..) | Stmt::DoWhile(..) | Stmt::Repeat(..) => {
                // no definite writes are tracked through these
                let mut rs = Vec::new();
                stmt_reads(s, &mut rs, des);
                keep(rs, def, out);
            }
            Stmt::For(a, c, b, body) => {
                go(a, def, out, des);
                let mut rs = Vec::new();
                if let Some(c) = c {
                    expr_reads(c, &mut rs, des);
                }
                keep(rs, def, out);
                let mut d2 = def.clone();
                go(body, &mut d2, out, des);
                go(b, &mut d2, out, des);
            }
            _ => {
                let mut rs = Vec::new();
                stmt_reads(s, &mut rs, des);
                keep(rs, def, out);
            }
        }
    }
    let _t = Trav::new();
    go(s, &mut HashSet::new(), out, des)
}
