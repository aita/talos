//! Abstract syntax of the supported SystemVerilog subset.
//!
//! Some syntax fields are kept for completeness and diagnostics although the
//! elaborator does not read them yet.
#![allow(dead_code)]

use num_bigint::BigUint;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Loc {
    pub line: u32,
    pub file: u16,
}

#[derive(Debug, Clone)]
pub struct Num {
    /// explicit size, None = unsized
    pub size: Option<u32>,
    pub signed: bool,
    pub a: BigUint,
    pub b: BigUint,
    pub width: u32,
    /// unbased unsized literal '0 '1 'x 'z
    pub fill: Option<char>,
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub k: ExprKind,
    pub loc: Loc,
}

#[derive(Debug, Clone)]
pub enum PatItem {
    Pos(Expr),
    Named(String, Expr),
    /// `key: value` with a key expression (index or associative array key)
    Keyed(Expr, Expr),
    Default(Expr),
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    Num(Num),
    Real(f64),
    Time(f64, i32),
    Str(String),
    Id(String),
    /// pkg::name
    Scoped(String, String),
    /// a name in the scope of a (class) type: `C #(args)::name`, `A::B::name`
    TScoped(Box<DataType>, String),
    Index(Box<Expr>, Box<Expr>),
    Range(Box<Expr>, Box<Expr>, Box<Expr>),
    /// base, start, width, true = +:
    IdxRange(Box<Expr>, Box<Expr>, Box<Expr>, bool),
    Member(Box<Expr>, String),
    Unop(&'static str, Box<Expr>),
    Binop(&'static str, Box<Expr>, Box<Expr>),
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
    Concat(Vec<Expr>),
    Repl(Box<Expr>, Vec<Expr>),
    Call(Box<Expr>, Vec<Option<Expr>>),
    MethodCall(Box<Expr>, String, Vec<Expr>),
    SysCall(String, Vec<Option<Expr>>),
    Cast(Box<Cast>, Box<Expr>),
    Inside(Box<Expr>, Vec<Expr>),
    /// '{ ... }
    Pattern(Vec<PatItem>),
    /// [a:b] value range inside `inside` / case-inside
    ValRange(Box<Expr>, Box<Expr>),
    /// a type used where an expression is expected ($bits(type), type casts)
    Type(Box<DataType>),
    Null,
    /// `$` in a queue index (the last index)
    Dollar,
    /// ++ / -- inside an expression: operand, operator, prefix form
    IncDec(Box<Expr>, &'static str, bool),
    /// `(a = b)` / `(a += b)` as an expression: the target and the value
    AssignX(Box<Expr>, Box<Expr>),
    /// streaming concatenation: true = `<<`, slice size (expression or type), items
    Stream(bool, Option<Box<Expr>>, Vec<Expr>),
    /// `new[size](init)` for dynamic arrays
    New(Box<Expr>, Option<Box<Expr>>),
    /// array method call with a `with (...)` clause
    With(Box<Expr>, Box<Expr>),
    /// class instance creation `new` / `new(args)`
    ClassNew(Vec<Option<Expr>>),
    /// shallow copy `new h`
    NewCopy(Box<Expr>),
    /// an omitted argument of a method call `m(a, , c)`
    Omitted,
    /// a named argument `.name(expr)` of a call (bound by name)
    NamedArg(String, Option<Box<Expr>>),
    /// `randomize(...) with [(ids)] { constraints }`: the call and the inline constraints
    RandWith(Box<Expr>, Option<Vec<String>>, Vec<Cons>),
    /// tagged union expression `tagged member [value]` (IEEE 1800-2017 11.9)
    Tagged(String, Option<Box<Expr>>),
    /// a conditional predicate with pattern matches or `&&&` (12.6): its
    /// items, each an expression or `expression matches pattern`; only the
    /// condition of an `if` or of `?:`
    CondPred(Vec<(Expr, Option<Pat>)>),
    /// a `let` declaration among the declarations of a block or function
    /// (the init of a `DKind::Let` declaration)
    LetDef(std::rc::Rc<LetDecl>),
}

/// a pattern (IEEE 1800-2017 12.6)
#[derive(Debug, Clone)]
pub struct Pat {
    pub k: PatKind,
    pub loc: Loc,
}

#[derive(Debug, Clone)]
pub enum PatKind {
    /// `.name`: a pattern variable
    Var(String),
    /// `.*`
    Wild,
    /// a constant expression
    Const(Expr),
    /// `tagged member [pattern]`
    Tagged(String, Option<Box<Pat>>),
    /// `'{p, ...}` (names None) or `'{name: p, ...}`
    Struct(Vec<(Option<String>, Pat)>),
}

/// a constraint item (IEEE 1800-2017 18.5)
#[derive(Debug, Clone)]
pub enum Cons {
    Expr(Expr),
    Soft(Expr),
    /// expression, items: value or range, weight, `:/` (per range)
    Dist(Expr, Vec<(Expr, Option<Expr>, bool)>),
    Impl(Expr, Vec<Cons>),
    If(Expr, Vec<Cons>, Vec<Cons>),
    Foreach(Expr, Vec<Option<String>>, Vec<Cons>),
    Before(Vec<Expr>, Vec<Expr>),
    Unique(Vec<Expr>),
}

/// a `let` declaration (IEEE 1800-2017 11.12)
#[derive(Debug, Clone)]
pub struct LetDecl {
    pub name: String,
    pub ports: Vec<LetPort>,
    pub body: Expr,
    pub loc: Loc,
}

/// a formal argument of a `let`: type (None = untyped), name, default
#[derive(Debug, Clone)]
pub struct LetPort {
    pub dt: Option<DataType>,
    pub name: String,
    pub default: Option<Expr>,
}

#[derive(Debug, Clone)]
pub struct ClassDecl {
    pub name: String,
    pub params: Vec<Param>,
    /// base class type (possibly parameterized) and constructor arguments of `extends B(args)`
    pub extends: Option<DataType>,
    /// constructor arguments of `extends B(args)`
    pub ext_args: Option<Vec<Option<Expr>>>,
    /// interface classes implemented (`implements I, J`), or, for an
    /// interface class, the interface classes it extends
    pub ifaces: Vec<DataType>,
    pub is_iface: bool,
    pub is_virtual: bool,
    /// `class :final C` (IEEE 1800-2023 8.20)
    pub is_final: bool,
    /// methods and constraints (true) with override specifiers (OVER_*)
    pub overs: Vec<(String, bool, u8, Loc)>,
    pub items: Vec<ClassItem>,
    pub loc: Loc,
}

/// kinds of constraint prototypes (18.5.1, 18.5.2)
pub const CONS_IMPLICIT: u8 = 0;
pub const CONS_EXTERN: u8 = 1;
pub const CONS_PURE: u8 = 2;

/// override specifiers `:initial`, `:extends`, `:final` (IEEE 1800-2023 8.20)
pub const OVER_INITIAL: u8 = 1;
pub const OVER_EXTENDS: u8 = 2;
pub const OVER_FINAL: u8 = 4;

/// the name of the `default` argument of a constructor: the arguments of the
/// constructor of the base class (IEEE 1800-2023 8.17)
pub const DEFAULT_ARGS: &str = "default$args";

/// member visibility: public, `protected` or `local`
pub const VIS_PUBLIC: u8 = 0;
pub const VIS_PROTECTED: u8 = 1;
pub const VIS_LOCAL: u8 = 2;

#[derive(Debug, Clone)]
pub enum ClassItem {
    /// property: declaration, static, rand (0 none, 1 rand, 2 randc), visibility
    Prop(Decl, bool, u8, u8),
    /// method: definition (body empty for prototypes), virtual, pure, static, extern, visibility
    Method(Func, bool, bool, bool, bool, u8),
    /// constraint block: name, items, static, visibility
    Constraint(String, Vec<Cons>, bool, u8),
    /// constraint prototype `[extern | pure] constraint name;`: name, static,
    /// kind (CONS_IMPLICIT / CONS_EXTERN / CONS_PURE), visibility, location
    ConsProto(String, bool, u8, u8, Loc),
    Typedef(String, DataType, Vec<UDim>),
    Param(Param),
    /// a nested class
    Class(std::rc::Rc<ClassDecl>),
    /// an embedded covergroup
    Covergroup(std::rc::Rc<Covergroup>),
}

#[derive(Debug, Clone)]
pub enum Cast {
    Signed,
    Unsigned,
    Type(DataType),
    Width(Expr),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Any,
    Pos,
    Neg,
}

#[derive(Debug, Clone)]
pub struct StructField {
    pub dt: DataType,
    pub name: String,
    pub udims: Vec<UDim>,
    /// the default member value of an unpacked struct member (7.2.2)
    pub init: Option<Expr>,
}

#[derive(Debug, Clone)]
pub enum TypeKind {
    /// logic reg bit int integer byte shortint longint time wire ...
    Base(&'static str),
    /// a typedef name, optionally package-qualified
    Named(Option<String>, String),
    /// a parameterized class specialization `C #(args)`: package, name, (param name, type or value)
    ClassSpec(Option<String>, String, Vec<(Option<String>, ParamArg)>),
    Enum(Option<Box<DataType>>, Vec<(String, Option<Expr>)>),
    /// a struct or union; `tagged`: a tagged union (void members have
    /// the type `Base("void")`)
    Struct { packed: bool, union: bool, tagged: bool, fields: Vec<StructField> },
    String,
    Real,
    Event,
    /// implicit type: only signing / packed dims given
    Implicit,
    /// a type declared in the scope of a class type: `C #(args)::T`, `A::B::T`
    Scoped(Box<DataType>, String),
    /// `virtual [interface] name[.modport]`: interface name
    VirtualIf(String),
    /// a type reference `type(expression)` / `type(data_type)` (6.23); a
    /// data type is an `ExprKind::Type` expression
    TypeOf(Box<Expr>),
}

#[derive(Debug, Clone)]
pub enum ParamArg {
    Type(DataType),
    Val(Expr),
}

#[derive(Debug, Clone)]
pub struct DataType {
    pub kind: TypeKind,
    pub signed: Option<bool>,
    pub packed: Vec<(Expr, Expr)>,
    pub loc: Loc,
}

#[derive(Debug, Clone)]
pub enum UDim {
    Range(Expr, Expr),
    Size(Expr),
    /// `[]` dynamic array
    Dyn,
    /// `[$]` / `[$:N]` queue
    Queue(Option<Expr>),
    /// `[type]` associative array; None = `[*]`
    Assoc(Option<DataType>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DKind {
    Var,
    Net,
    /// a typedef in a function or block (name = type name, dt + udims = type)
    Typedef,
    /// a parameter / localparam in a function or block (init = its value)
    Param,
    /// a package import in a function or block: name = "pkg::item" or "pkg::*"
    Import,
    /// a `let` declaration in a function or block (init = `ExprKind::LetDef`)
    Let,
}

/// drive strength (strength of a 0, strength of a 1: 0 = highz .. 7 = supply)
/// and delays (rise, fall, turn-off) of a continuous assignment, net or gate
#[derive(Debug, Clone, Default)]
pub struct Drive {
    pub strength: Option<(u8, u8)>,
    pub delays: Vec<Expr>,
}

#[derive(Debug, Clone)]
pub struct Decl {
    pub kind: DKind,
    pub dt: DataType,
    pub name: String,
    pub udims: Vec<UDim>,
    pub init: Option<Expr>,
    pub loc: Loc,
    pub is_const: bool,
    pub automatic: bool,
    /// declared `static` (a static variable inside an automatic function or block)
    pub is_static: bool,
    /// nets: drive strength and delay of the declaration assignment
    pub drive: Drive,
}

#[derive(Debug, Clone)]
pub struct Stmt {
    pub s: StmtKind,
    pub loc: Loc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseKind {
    Case,
    Casez,
    Casex,
    Inside,
}

#[derive(Debug, Clone)]
pub enum StmtKind {
    Block(Option<String>, Vec<Decl>, Vec<Stmt>),
    /// lhs, rhs, nonblocking, intra-assignment delay / event
    Assign(Expr, Expr, bool, Option<Timing>),
    IncDec(Expr, &'static str),
    /// `lhs op= rhs`: the target, the binary operator, the value
    OpAssign(Expr, &'static str, Expr),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    Case(CaseKind, Expr, Vec<(Option<Vec<Expr>>, Stmt)>),
    /// `case (e) matches`: items (pattern and `&&&` guard; None = default)
    CaseMatches(CaseKind, Expr, Vec<(Option<(Pat, Option<Expr>)>, Stmt)>),
    For(Vec<Stmt>, Option<Expr>, Vec<Stmt>, Box<Stmt>),
    Foreach(Expr, Vec<Option<String>>, Box<Stmt>),
    While(Expr, Box<Stmt>),
    DoWhile(Box<Stmt>, Expr),
    Repeat(Expr, Box<Stmt>),
    Forever(Box<Stmt>),
    Timed(Timing, Box<Stmt>),
    Wait(Expr, Box<Stmt>),
    WaitFork,
    SysTask(String, Vec<Option<Expr>>),
    /// task call or void function call; the callee may be hierarchical (a.b.t)
    Call(Expr, Vec<Option<Expr>>),
    MethodCall(Expr, String, Vec<Expr>),
    /// an expression evaluated for its side effects (array method with `with`)
    ExprStmt(Expr),
    Return(Option<Expr>),
    Break,
    Continue,
    Null,
    Fork(&'static str, Option<String>, Vec<Decl>, Vec<Stmt>),
    Disable(String),
    /// force / release / assign / deassign: kind, target, value
    Force(&'static str, Expr, Option<Expr>),
    /// `-> e` / `->> [#d] e`: event, nonblocking, delay
    Trigger(Expr, bool, Option<Expr>),
    /// immediate assertion: expr, pass action, fail action, kind, label
    Assert(Expr, Option<Box<Stmt>>, Option<Box<Stmt>>, &'static str, Option<String>),
    /// concurrent assertion in procedural code
    ConcAssert(Box<ConcAssert>),
    /// a checker instance in procedural code (17.3)
    Checker(std::rc::Rc<CheckerInst>),
    /// an if or case statement with a `unique`, `unique0` or `priority`
    /// qualifier (12.4.2, 12.5.3)
    Qualified(&'static str, Box<Stmt>),
}

#[derive(Debug, Clone)]
pub enum Timing {
    Delay(Expr),
    Event(EventSpec),
    /// intra-assignment `repeat (count) @(event)`
    Repeat(Box<Expr>, EventSpec),
    /// cycle delay `##n` (IEEE 1800-2017 14.11), also of a synchronous drive
    Cycle(Box<Expr>),
}

/// clocking skew (IEEE 1800-2017 14.4)
#[derive(Debug, Clone)]
pub enum Skew {
    /// `#1step`
    Step,
    Delay(Expr),
    /// `posedge` / `negedge` / `edge` [delay] (14.4): relative to that edge
    /// of the clock signal
    Edge(Edge, Option<Box<Skew>>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClkDir {
    In,
    Out,
    InOut,
}

/// a clockvar of a clocking block: `input #2 a = expr;`
#[derive(Debug, Clone)]
pub struct ClockVar {
    pub dir: ClkDir,
    pub in_skew: Option<Skew>,
    pub out_skew: Option<Skew>,
    pub name: String,
    /// the signal (default: the signal of the same name)
    pub expr: Option<Expr>,
    pub loc: Loc,
}

/// the items of a clocking block (IEEE 1800-2017 14.3)
#[derive(Debug, Clone, Default)]
pub struct ClockingBody {
    pub global: bool,
    pub def_in: Option<Skew>,
    pub def_out: Option<Skew>,
    pub vars: Vec<ClockVar>,
    /// sequence and property declarations (14.3)
    pub decls: Vec<std::rc::Rc<PropDecl>>,
}

#[derive(Debug, Clone)]
pub enum EventSpec {
    Star,
    Events(Vec<(Edge, Expr, Option<Expr>)>),
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub dt: Option<DataType>,
    /// unpacked dimensions: a constant array
    pub udims: Vec<UDim>,
    pub val: Option<Expr>,
    pub local: bool,
    pub is_type: bool,
    pub type_val: Option<DataType>,
    /// a type parameter restricted to a kind of type (IEEE 1800-2023
    /// 6.20.3): "enum", "struct", "union", "class" or "interface class"
    pub type_restrict: Option<&'static str>,
    /// a specify parameter (`specparam`, IEEE 1800-2017 6.20.5)
    pub spec: bool,
    pub loc: Loc,
}

#[derive(Debug, Clone)]
pub struct Port {
    /// None: non-ANSI name only
    pub dir: Option<&'static str>,
    pub kind: DKind,
    pub dt: Option<DataType>,
    pub name: String,
    pub udims: Vec<UDim>,
    pub loc: Loc,
    /// interface port: interface name and optional modport
    pub iface: Option<(String, Option<String>)>,
    pub default: Option<Expr>,
    /// explicit port `.ext(name)` / `.ext({a, b})`: the external name
    pub ext: Option<String>,
    /// a port expression that is a concatenation `{a, b}`: the internal
    /// ports it is made of, most significant first
    pub members: Vec<String>,
}

#[derive(Debug, Clone)]
pub enum Conn {
    Named(String, Option<Expr>),
    Positional(Expr),
    Wild,
    /// an ordered connection left blank: `m i(, b)`
    Empty,
}

/// flag of `FuncArg::refk`: the actual is a static variable
pub const REF_STATIC: u8 = 4;

#[derive(Debug, Clone)]
pub struct FuncArg {
    pub dir: &'static str,
    /// passed by reference: 1 `ref`, 2 `const ref` (dir is then inout /
    /// input), plus REF_STATIC for `ref static` (IEEE 1800-2023 13.5.2)
    pub refk: u8,
    pub dt: DataType,
    pub name: String,
    pub udims: Vec<UDim>,
    pub default: Option<Expr>,
}

#[derive(Debug, Clone)]
pub struct Func {
    pub name: String,
    /// None = void / task
    pub rtype: Option<DataType>,
    pub args: Vec<FuncArg>,
    pub decls: Vec<Decl>,
    pub body: Vec<Stmt>,
    pub is_task: bool,
    pub automatic: bool,
    pub loc: Loc,
    /// out-of-class method body `function C::m`: the class name
    pub cls: Option<String>,
}

/// `import "DPI-C"` declaration (IEEE 1800-2017 35.5): the prototype (no
/// body), the C name, context / pure
#[derive(Debug, Clone)]
pub struct DpiImport {
    pub func: Func,
    pub c_name: String,
    pub context: bool,
    pub pure_: bool,
    pub loc: Loc,
}

#[derive(Debug, Clone)]
pub struct Inst {
    pub mname: String,
    pub params: Vec<(Option<String>, Expr)>,
    pub iname: String,
    pub range: Option<(Expr, Expr)>,
    pub conns: Vec<Conn>,
    /// the ports connected by `.name` (IEEE 1800-2017 23.3.2.3)
    pub implicit: Vec<String>,
    pub loc: Loc,
}

#[derive(Debug, Clone)]
pub struct GenFor {
    pub var: String,
    pub init: Expr,
    pub cond: Expr,
    pub step: Expr,
    pub name: Option<String>,
    pub items: Vec<Item>,
    pub loc: Loc,
}

/// a modport: its name and the members it lists with their direction
/// (input, output, inout, ref, import, export or clocking)
#[derive(Debug, Clone)]
pub struct ModportDecl {
    pub name: String,
    pub ports: Vec<(String, &'static str)>,
    pub loc: Loc,
}

#[derive(Debug, Clone)]
pub struct GBlock {
    pub name: Option<String>,
    pub items: Vec<Item>,
    /// a conditional generate construct written without begin-end as the
    /// block of another one (`else if`): directly nested, not a scope of
    /// its own (IEEE 1800-2017 27.5)
    pub direct: bool,
}

#[derive(Debug, Clone)]
pub enum Item {
    /// a module, program or interface declared inside a module (IEEE
    /// 1800-2017 23.4): visible only there, and it sees the names of the
    /// enclosing scope
    Nested(std::rc::Rc<Module>),
    Decl(Decl),
    Param(Param),
    Port(Port),
    ContAssign(Expr, Expr, Loc, Drive),
    /// gate primitive instances: gate type, drive, (instance name, array range, terminals)
    Gate(String, Drive, Vec<(Option<String>, Option<(Expr, Expr)>, Vec<Expr>)>, Loc),
    /// defparam path = value
    Defparam(Expr, Expr, Loc),
    Always(&'static str, Stmt),
    Initial(Stmt),
    Final(Stmt),
    Inst(Inst),
    Func(Func),
    GenFor(GenFor),
    GenIf(Expr, GBlock, Option<GBlock>),
    GenCase(Expr, Vec<(Option<Vec<Expr>>, GBlock)>),
    GenBlock(GBlock),
    /// typedef name, type, unpacked dimensions
    Typedef(String, DataType, Vec<UDim>),
    /// `nettype data_type name [with resolution_function];` (6.6.7)
    Nettype(String, DataType, Option<Expr>, Loc),
    Genvar(Vec<String>),
    /// import pkg::name / pkg::*
    Import(String, Option<String>, Loc),
    Modport(Vec<ModportDecl>),
    /// `export p::*` (Some(p)) or `export *::*` (None) in a package
    Export(Option<String>),
    /// unsupported construct: ignored with a note
    Ignored(&'static str, Loc),
    /// concurrent assertion (assert/assume/cover property)
    Assertion(Box<ConcAssert>),
    /// property / sequence declaration
    PropDecl(std::rc::Rc<PropDecl>),
    /// clocking block or `default clocking name;` (`body` None)
    Clocking { name: Option<String>, ev: Option<EventSpec>, default: bool, body: Option<std::rc::Rc<ClockingBody>>, loc: Loc },
    /// default disable iff (expr);
    DefaultDisable(Expr, Loc),
    /// timeunit / timeprecision declaration (powers of ten of a second)
    TimeUnit(Option<i32>, Option<i32>),
    /// covergroup declaration
    Covergroup(std::rc::Rc<Covergroup>),
    Class(std::rc::Rc<ClassDecl>),
    /// out-of-class constraint block `[static] constraint C::name { ... }`:
    /// class (qualified as `Outer::Inner`), name, items, static, location
    ExternCons(String, String, Vec<Cons>, bool, Loc),
    /// specify block: module path delays and timing checks
    Specify(std::rc::Rc<Specify>),
    /// `import "DPI-C"` function or task
    DpiImport(std::rc::Rc<DpiImport>),
    /// `export "DPI-C" [c_name =] function / task name;`
    DpiExport { c_name: String, name: String, is_task: bool, loc: Loc },
    /// `let` declaration (11.12)
    Let(std::rc::Rc<LetDecl>),
    /// elaboration severity task (`$fatal` / `$error` / `$warning` /
    /// `$info` as a module or generate item, 20.11): name, arguments
    ElabTask(&'static str, Vec<Expr>, Loc),
    /// `bind target [: instance, ...] instantiation;` (23.11): target (a
    /// module name or an instance path), the instances of the target
    /// module it is limited to, the instances to add
    Bind(String, Vec<String>, Vec<Item>, Loc),
    Checker(std::rc::Rc<CheckerDecl>),
    CheckerInst(std::rc::Rc<CheckerInst>),
    Config(std::rc::Rc<ConfigDecl>),
}

/// a configuration (IEEE 1800-2017 33.4)
#[derive(Debug, Clone)]
pub struct ConfigDecl {
    pub name: String,
    pub params: Vec<Param>,
    /// `design [library.]cell ...`
    pub design: Vec<(Option<String>, String)>,
    /// `default liblist ...`
    pub default: Option<Vec<String>>,
    pub rules: Vec<ConfigRule>,
    pub loc: Loc,
}

#[derive(Debug, Clone)]
pub struct ConfigRule {
    pub target: ConfigTarget,
    pub act: ConfigAct,
    pub loc: Loc,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConfigTarget {
    /// the components of an instance path
    Inst(Vec<String>),
    Cell(Option<String>, String),
}

impl std::fmt::Display for ConfigTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            ConfigTarget::Inst(p) => write!(f, "instance {}", p.join(".")),
            ConfigTarget::Cell(Some(l), c) => write!(f, "cell {}.{}", l, c),
            ConfigTarget::Cell(None, c) => write!(f, "cell {}", c),
        }
    }
}

#[derive(Debug, Clone)]
pub enum ConfigAct {
    Liblist(Vec<String>),
    /// `use [cell] [#(...)] [:config]`; a parameter without a value gets
    /// the default of the cell
    Use { cell: Option<(Option<String>, String)>, params: Option<Vec<(String, Option<Expr>)>>, config: bool },
}

/// a checker declaration (IEEE 1800-2017 17.2)
#[derive(Debug, Clone)]
pub struct CheckerDecl {
    pub ports: Vec<CheckerPort>,
    /// free variables: name, `const`
    pub free: Vec<(String, bool)>,
    /// its name and items
    pub unit: Module,
}

#[derive(Debug, Clone)]
pub struct CheckerPort {
    pub output: bool,
    pub arg: PropArg,
    pub udims: Vec<UDim>,
    pub loc: Loc,
}

#[derive(Debug, Clone)]
pub struct CheckerInst {
    pub pkg: Option<String>,
    pub name: String,
    pub iname: String,
    /// (named or positional) actual arguments
    pub args: Vec<(Option<String>, Option<PExpr>)>,
    /// `.*`
    pub wild: bool,
    pub loc: Loc,
}

// ------------------------------------------------------------------ specify blocks (IEEE 1800-2017 §30, §31)

/// transitions of an edge-control specifier as a mask: bit k = (from, to)
/// in TC_EDGES order
pub const TC_EDGES: [(u8, u8); 6] = [(0, 1), (0, 2), (1, 0), (1, 2), (2, 0), (2, 1)];
pub const TC_POS: u8 = 0b100011;
pub const TC_NEG: u8 = 0b011100;
pub const TC_ANY: u8 = 0b111111;

#[derive(Debug, Clone)]
pub struct SpecPath {
    /// `if (cond)`; `ifnone` paths have `ifnone` set
    pub cond: Option<Expr>,
    pub ifnone: bool,
    /// edge of an edge-sensitive path (`posedge clk => ...`)
    pub edge: Edge,
    pub srcs: Vec<Expr>,
    /// `*>` (full) or `=>` (parallel)
    pub full: bool,
    pub dsts: Vec<Expr>,
    /// delay values (1, 2, 3, 6 or 12; the typical of min:typ:max)
    pub delays: Vec<Expr>,
    pub loc: Loc,
}

/// a timing check event: edges (TC_* mask), signal, `&&&` condition
#[derive(Debug, Clone)]
pub struct TcEvent {
    pub edges: u8,
    pub e: Expr,
    pub cond: Option<Expr>,
}

#[derive(Debug, Clone)]
pub enum TcArg {
    Event(TcEvent),
    Expr(Expr),
}

#[derive(Debug, Clone)]
pub struct TimingCheck {
    /// `$setup`, `$hold` ...
    pub name: String,
    pub args: Vec<Option<TcArg>>,
    pub loc: Loc,
}

#[derive(Debug, Clone, Default)]
pub struct Specify {
    pub paths: Vec<SpecPath>,
    pub checks: Vec<TimingCheck>,
    /// `PATHPULSE$[input$output] = (reject [, error])` (30.7.1)
    pub pulses: Vec<(String, Expr, Option<Expr>)>,
    /// `pulsestyle_onevent` / `pulsestyle_ondetect` / `showcancelled` /
    /// `noshowcancelled` declarations and their outputs (30.7.4)
    pub styles: Vec<(String, Vec<Expr>)>,
}

// ------------------------------------------------------------------ assertions (IEEE 1800-2017 §16)

/// upper bound of a cycle-delay or repetition range
#[derive(Debug, Clone)]
pub enum RangeHi {
    /// single value: [n]
    Same,
    Val(Expr),
    /// $
    Inf,
}

#[derive(Debug, Clone)]
pub struct PRange {
    pub lo: Expr,
    pub hi: RangeHi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepKind {
    /// [*m:n]
    Consec,
    /// [->m:n]
    Goto,
    /// [=m:n]
    NonConsec,
}

/// sequence or property expression
#[derive(Debug, Clone)]
pub enum PExpr {
    Bool(Expr),
    /// sequence/property instance: name, (named or positional) actual arguments
    Inst(String, Vec<(Option<String>, Option<PExpr>)>, Loc),
    Clocked(EventSpec, Box<PExpr>),
    DisableIff(Expr, Box<PExpr>),
    /// lhs (None: leading ##), delay range, rhs
    Delay(Option<Box<PExpr>>, PRange, Box<PExpr>),
    /// repetition: [*] [+] [->] [=]; None range = [*] i.e. [*0:$]
    Rep(Box<PExpr>, RepKind, PRange),
    /// binary operators: and or intersect within throughout |-> |=> #-# #=#
    /// until s_until until_with s_until_with implies iff
    Bin(&'static str, Box<PExpr>, Box<PExpr>),
    /// not first_match strong weak
    Un(&'static str, Box<PExpr>),
    /// nexttime s_nexttime always s_always eventually s_eventually with an optional range
    Ranged(&'static str, Option<PRange>, Box<PExpr>),
    If(Expr, Box<PExpr>, Option<Box<PExpr>>),
    /// abort operators (16.12.14): accept_on reject_on sync_accept_on
    /// sync_reject_on, the abort condition, the property
    Abort(&'static str, Expr, Box<PExpr>),
    /// `(seq, item, ...)`: sequence match items (local variable assignments,
    /// subroutine calls) run at each match of the sequence (16.10, 16.11)
    Match(Box<PExpr>, Vec<Stmt>),
    /// assignments to local variables run when the sequence or property
    /// starts (declaration assignments, local input formals); made by
    /// instance expansion
    Init(Vec<Stmt>, Box<PExpr>),
}

#[derive(Debug, Clone)]
pub struct ConcAssert {
    /// assert / assume / cover
    pub kind: &'static str,
    pub label: Option<String>,
    pub prop: PExpr,
    pub pass: Option<Stmt>,
    pub fail: Option<Stmt>,
    pub loc: Loc,
}

#[derive(Debug, Clone)]
pub struct PropArg {
    pub name: String,
    /// untyped / sequence / property / event, or a data type
    pub kind: &'static str,
    pub ty: Option<DataType>,
    pub default: Option<PExpr>,
    /// a local variable formal argument (16.8.2): its direction
    /// (input, inout, output)
    pub local: Option<&'static str>,
}

#[derive(Debug, Clone)]
pub struct PropDecl {
    pub name: String,
    pub is_seq: bool,
    pub args: Vec<PropArg>,
    /// local variable declarations (16.10)
    pub locals: Vec<Decl>,
    pub body: PExpr,
    pub loc: Loc,
}

// ------------------------------------------------------------------ functional coverage (IEEE 1800-2017 §19)

/// sampling event of a covergroup
#[derive(Debug, Clone)]
pub enum CgEvent {
    None,
    /// `@(...)`
    Clock(EventSpec),
    /// `@@(begin name)` (true) / `@@(end name)` (false)
    Block(bool, String),
    /// `with function sample(args)`
    Sample(Vec<FuncArg>),
}

/// `option.name = expr` / `type_option.name = expr`
#[derive(Debug, Clone)]
pub struct CgOption {
    pub type_opt: bool,
    pub name: String,
    pub val: Expr,
    pub loc: Loc,
}

/// one step of a transition: a value set with an optional repetition
#[derive(Debug, Clone)]
pub struct TransStep {
    /// values and `ValRange`s (`$` = `Dollar`)
    pub set: Vec<Expr>,
    pub rep: Option<(RepKind, Expr, Option<Expr>)>,
}

#[derive(Debug, Clone)]
pub enum BinsSpec {
    /// `{ value ranges }`
    Values(Vec<Expr>),
    Default,
    DefaultSeq,
    /// transition sets `(a => b), (c => d)`
    Trans(Vec<Vec<TransStep>>),
    /// `= coverpoint_name` (with a `with` clause)
    Point(String),
    /// `= expression` (set_covergroup_expression)
    Expr(Expr),
}

#[derive(Debug, Clone)]
pub struct BinsDecl {
    /// bins / ignore_bins / illegal_bins
    pub kind: &'static str,
    pub wildcard: bool,
    pub name: String,
    /// None: one bin; Some(None): `[]`; Some(Some(n)): `[n]`
    pub arr: Option<Option<Expr>>,
    pub spec: BinsSpec,
    pub with: Option<Expr>,
    pub iff: Option<Expr>,
    pub loc: Loc,
}

#[derive(Debug, Clone)]
pub struct Coverpoint {
    pub name: Option<String>,
    pub dt: Option<DataType>,
    pub e: Expr,
    pub iff: Option<Expr>,
    pub bins: Vec<BinsDecl>,
    pub opts: Vec<CgOption>,
    pub loc: Loc,
}

/// cross bin selection expression
#[derive(Debug, Clone)]
pub enum SelectExpr {
    /// binsof(point[.bin]) [intersect {ranges}]
    Binsof(String, Option<String>, Option<Vec<Expr>>, Loc),
    Not(Box<SelectExpr>),
    And(Box<SelectExpr>, Box<SelectExpr>),
    Or(Box<SelectExpr>, Box<SelectExpr>),
    /// `select with (expr) [matches n]` (n: `$` = all value tuples)
    With(Box<SelectExpr>, Expr, Option<Expr>, Loc),
    /// cross_set_expression `[matches n]`: a queue of value tuples
    /// (CrossQueueType), or the name of the cross itself
    Set(Expr, Option<Expr>, Loc),
}

#[derive(Debug, Clone)]
pub struct CrossBins {
    pub kind: &'static str,
    pub name: String,
    /// `bins b[] = ...`: one bin per selected cross product
    pub arr: bool,
    pub sel: SelectExpr,
    pub iff: Option<Expr>,
    pub loc: Loc,
}

#[derive(Debug, Clone)]
pub struct Cross {
    pub name: Option<String>,
    pub items: Vec<String>,
    pub iff: Option<Expr>,
    pub bins: Vec<CrossBins>,
    pub opts: Vec<CgOption>,
    /// functions declared in the cross body
    pub funcs: Vec<Func>,
    pub loc: Loc,
}

#[derive(Debug, Clone)]
pub struct Covergroup {
    pub name: String,
    pub args: Vec<FuncArg>,
    pub event: CgEvent,
    pub opts: Vec<CgOption>,
    pub points: Vec<Coverpoint>,
    pub crosses: Vec<Cross>,
    /// `covergroup extends NAME` (IEEE 1800-2023 19.4.1)
    pub extends: bool,
    pub loc: Loc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitKind {
    Module,
    Interface,
    Package,
    Primitive,
    /// a program block (IEEE 1800-2017 §24)
    Program,
    /// the body of a checker (17)
    Checker,
    /// a configuration (33.4): one `Item::Config`
    Config,
}

/// a user-defined primitive
#[derive(Debug, Clone)]
pub struct Udp {
    pub name: String,
    /// output first, then inputs
    pub ports: Vec<String>,
    pub sequential: bool,
    pub init: Option<Expr>,
    /// rows: input symbols, current state symbol (sequential), output symbol;
    /// an edge is written as "(vw)" or one of r f p n *
    pub rows: Vec<(Vec<String>, Option<char>, char)>,
    pub loc: Loc,
}

#[derive(Debug, Clone)]
pub struct Module {
    pub kind: UnitKind,
    pub name: String,
    pub params: Vec<Param>,
    pub ports: Vec<Port>,
    pub items: Vec<Item>,
    pub loc: Loc,
    /// time unit and precision (powers of ten of a second); None = not specified
    pub ts: Option<(i32, i32)>,
    /// user-defined primitive (kind == Primitive)
    pub udp: Option<Udp>,
    /// `unconnected_drive in effect at the module (IEEE 1800-2017 22.9):
    /// Some(true) pulls unconnected input ports up, Some(false) down
    pub pull: Option<bool>,
    /// a design element at the top level of the source: the number of
    /// compilation-unit items before it (IEEE 1800-2017 3.12.1)
    pub unit_pos: Option<usize>,
}

pub fn mk(k: ExprKind, loc: Loc) -> Expr {
    Expr { k, loc }
}
