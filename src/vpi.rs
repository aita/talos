//! VPI: the Verilog Procedural Interface (IEEE 1800-2017 clauses 36-38).
//!
//! VPI modules (`talos run -m MODULE` / `--vpi PATH`) are dlopen()ed before
//! elaboration and their `vlog_startup_routines` run; they register system
//! tasks/functions and callbacks. The vpi_* functions are exported from the
//! talos binary (see build.rs) with C linkage.
//!
//! Object model: the design hierarchy is rebuilt from the elaborated design
//! (instances, generate scopes, variables, parameters). Handles are small
//! integers (generation << 32 | slot + 1) into a table; objects of the
//! design are interned (the same object always has the same handle), while
//! iterators and callbacks are allocated and freed.
//!
//! Scheduling: the kernel calls the hooks below at region boundaries:
//! `start_of_slot` (cbNextSimTime, cbAtStartOfSimTime, cbAfterDelay),
//! `value_changes` after every process step (cbValueChange; changes are
//! collected by `Kernel::notify` for watched variables), `read_write` when
//! the active, inactive and NBA regions are empty (zero-delay timed
//! callbacks, cbReadWriteSynch), `read_only` in the postponed region
//! (cbReadOnlySynch, cbAtEndOfSimTime). Callbacks never run in the middle of
//! a process step.
//!
//! All state is thread-local; the kernel is reached through a raw pointer
//! set by every hook (the C code may call back into vpi_* functions from a
//! callback, which is the only time the kernel is used from here).

#![allow(non_upper_case_globals, non_snake_case, dead_code, clippy::missing_safety_doc)]

use crate::ast::Loc;
use crate::eval::{Env, Ev, Target};
use crate::ir::*;
use crate::sim::Kernel;
use crate::value::{self as val, V};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::ffi::{c_char, c_void, CStr, CString};
use std::io::Write;
use std::rc::Rc;

pub type Handle = *mut c_void;

#[path = "vpi_class.rs"]
mod cls;
use cls::{vpiConstraint, vpiIsConstraintEnabled, vpiIsRandomized, vpiMethods, vpiRandType, vpiVirtual};
#[path = "vpi_stmt.rs"]
mod stm;
#[path = "vpi_part.rs"]
mod part;
pub use stm::{exec_stmt, op_stmt};
use stm::{vpiAlwaysType, vpiBlocking, vpiElseStmt, vpiProcess, vpiStmt, OWN_FUNC};

// ------------------------------------------------------------------ vpi_user.h

const vpiConstant: i32 = 7;
const vpiFunction: i32 = 20;
const vpiIntegerVar: i32 = 25;
const vpiIterator: i32 = 27;
const vpiMemory: i32 = 29;
const vpiMemoryWord: i32 = 30;
const vpiModule: i32 = 32;
const vpiNamedEvent: i32 = 34;
const vpiNet: i32 = 36;
const vpiNetBit: i32 = 37;
const vpiOperation: i32 = 39;
const vpiParameter: i32 = 41;
const vpiPort: i32 = 44;
const vpiRealVar: i32 = 47;
const vpiReg: i32 = 48;
const vpiRegBit: i32 = 49;
const vpiSysFuncCall: i32 = 56;
const vpiSysTaskCall: i32 = 57;
const vpiTimeVar: i32 = 63;
const vpiUserSystf: i32 = 67;
const vpiCallback: i32 = 107;
const vpiNetArray: i32 = 114;
const vpiRange: i32 = 115;
const vpiRegArray: i32 = 116;
const vpiGenScopeArray: i32 = 133;
const vpiGenScope: i32 = 134;
const vpiLeftRange: i32 = 79;
const vpiParent: i32 = 81;
const vpiRightRange: i32 = 83;
const vpiScope: i32 = 84;
const vpiSysTfCall: i32 = 85;
const vpiArgument: i32 = 89;
const vpiBit: i32 = 90;
const vpiInternalScope: i32 = 92;
const vpiVariables: i32 = 100;
const vpiIndex: i32 = 78;
const vpiPackage: i32 = 600;
const vpiInterface: i32 = 601;
const vpiLongIntVar: i32 = 610;
const vpiShortIntVar: i32 = 611;
const vpiIntVar: i32 = 612;
const vpiByteVar: i32 = 614;
const vpiStringVar: i32 = 616;
const vpiEnumVar: i32 = 617;
const vpiStructVar: i32 = 618;
const vpiBitVar: i32 = 620;
const vpiEnumNet: i32 = 680;
const vpiIntegerNet: i32 = 681;
const vpiStructNet: i32 = 683;
const vpiRealNet: i32 = 527;
const vpiByteNet: i32 = 528;
const vpiShortIntNet: i32 = 529;
const vpiIntNet: i32 = 530;
const vpiLongIntNet: i32 = 531;
const vpiBitNet: i32 = 532;
const vpiInstance: i32 = 745;
const vpiTask: i32 = 59;
const vpiTaskFunc: i32 = 127;
const vpiHighConn: i32 = 76;
const vpiLowConn: i32 = 80;
const vpiPortIndex: i32 = 29;

const vpiUndefined: i32 = -1;
const vpiType: i32 = 1;
const vpiName: i32 = 2;
const vpiFullName: i32 = 3;
const vpiSize: i32 = 4;
const vpiFile: i32 = 5;
const vpiLineNo: i32 = 6;
const vpiTopModule: i32 = 7;
const vpiCellInstance: i32 = 8;
const vpiDefName: i32 = 9;
const vpiProtected: i32 = 10;
const vpiTimeUnit: i32 = 11;
const vpiTimePrecision: i32 = 12;
const vpiDefFile: i32 = 15;
const vpiDefLineNo: i32 = 16;
const vpiScalar: i32 = 17;
const vpiVector: i32 = 18;
const vpiDirection: i32 = 20;
const vpiNetType: i32 = 22;
const vpiArray: i32 = 28;
const vpiConstType: i32 = 40;
const vpiFuncType: i32 = 44;
const vpiAutomatic: i32 = 50;
const vpiMultiArray: i32 = 59;
const vpiSigned: i32 = 65;
const vpiLocalParam: i32 = 70;
const vpiIsMemory: i32 = 73;
const vpiPacked: i32 = 630;
const vpiClassVar: i32 = 615;
const vpiClassObj: i32 = 621;
const vpiClassDefn: i32 = 652;
const vpiArrayType: i32 = 606;

const vpiDecConst: i32 = 1;
const vpiRealConst: i32 = 2;
const vpiBinaryConst: i32 = 3;
const vpiStringConst: i32 = 6;

const vpiStop: i32 = 66;
const vpiFinish: i32 = 67;
const vpiReset: i32 = 68;

const vpiScaledRealTime: i32 = 1;
const vpiSimTime: i32 = 2;
const vpiSuppressTime: i32 = 3;

const vpiBinStrVal: i32 = 1;
const vpiOctStrVal: i32 = 2;
const vpiDecStrVal: i32 = 3;
const vpiHexStrVal: i32 = 4;
const vpiScalarVal: i32 = 5;
const vpiIntVal: i32 = 6;
const vpiRealVal: i32 = 7;
const vpiStringVal: i32 = 8;
const vpiVectorVal: i32 = 9;
const vpiStrengthVal: i32 = 10;
const vpiTimeVal: i32 = 11;
const vpiObjTypeVal: i32 = 12;
const vpiSuppressVal: i32 = 13;
const vpiShortIntVal: i32 = 14;
const vpiLongIntVal: i32 = 15;
const vpiShortRealVal: i32 = 16;
const vpiRawTwoStateVal: i32 = 17;
const vpiRawFourStateVal: i32 = 18;

const vpiNoDelay: i32 = 1;
const vpiInertialDelay: i32 = 2;
const vpiTransportDelay: i32 = 3;
const vpiPureTransportDelay: i32 = 4;
const vpiForceFlag: i32 = 5;
const vpiReleaseFlag: i32 = 6;

const vpi0: i32 = 0;
const vpi1: i32 = 1;
const vpiZ: i32 = 2;
const vpiX: i32 = 3;

const vpiSysTask: i32 = 1;
const vpiSysFunc: i32 = 2;
const vpiIntFunc: i32 = 1;
const vpiRealFunc: i32 = 2;
const vpiTimeFunc: i32 = 3;
const vpiSizedFunc: i32 = 4;
const vpiSizedSignedFunc: i32 = 5;

const vpiRun: i32 = 3;
const vpiWarning: i32 = 2;
const vpiError: i32 = 3;

const cbValueChange: i32 = 1;
const cbStmt: i32 = 2;
const cbForce: i32 = 3;
const cbRelease: i32 = 4;
const cbAtStartOfSimTime: i32 = 5;
const cbReadWriteSynch: i32 = 6;
const cbReadOnlySynch: i32 = 7;
const cbNextSimTime: i32 = 8;
const cbAfterDelay: i32 = 9;
const cbEndOfCompile: i32 = 10;
const cbStartOfSimulation: i32 = 11;
const cbEndOfSimulation: i32 = 12;
const cbError: i32 = 13;
const cbUnresolvedSystf: i32 = 24;
const cbNBASynch: i32 = 30;
const cbAtEndOfSimTime: i32 = 31;

const vpiInput: i32 = 1;
const vpiOutput: i32 = 2;
const vpiInout: i32 = 3;
const vpiNoDirection: i32 = 5;
const vpiWire: i32 = 1;

#[repr(C)]
pub struct SVpiTime {
    pub type_: i32,
    pub high: u32,
    pub low: u32,
    pub real: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SVpiVecval {
    pub aval: i32,
    pub bval: i32,
}

#[repr(C)]
pub struct SVpiStrength {
    pub logic: i32,
    pub s0: i32,
    pub s1: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union ValueU {
    pub str_: *mut c_char,
    pub scalar: i32,
    pub integer: i32,
    pub real: f64,
    pub time: *mut SVpiTime,
    pub vector: *mut SVpiVecval,
    pub strength: *mut SVpiStrength,
    pub misc: *mut c_char,
}

#[repr(C)]
pub struct SVpiValue {
    pub format: i32,
    pub value: ValueU,
}

type CbRtn = unsafe extern "C" fn(*mut SCbData) -> i32;
type TfRtn = unsafe extern "C" fn(*mut c_char) -> i32;

#[repr(C)]
pub struct SCbData {
    pub reason: i32,
    pub cb_rtn: Option<CbRtn>,
    pub obj: Handle,
    pub time: *mut SVpiTime,
    pub value: *mut SVpiValue,
    pub index: i32,
    pub user_data: *mut c_char,
}

#[repr(C)]
pub struct SVpiSystfData {
    pub type_: i32,
    pub sysfunctype: i32,
    pub tfname: *mut c_char,
    pub calltf: Option<TfRtn>,
    pub compiletf: Option<TfRtn>,
    pub sizetf: Option<TfRtn>,
    pub user_data: *mut c_char,
}

#[repr(C)]
pub struct SVpiVlogInfo {
    pub argc: i32,
    pub argv: *mut *mut c_char,
    pub product: *mut c_char,
    pub version: *mut c_char,
}

#[repr(C)]
pub struct SVpiErrorInfo {
    pub state: i32,
    pub level: i32,
    pub message: *mut c_char,
    pub product: *mut c_char,
    pub code: *mut c_char,
    pub file: *mut c_char,
    pub line: i32,
}

// ------------------------------------------------------------------ state

/// a variable as seen from one scope (ports bound to the connected
/// variable appear in both scopes, with different names)
struct NamedVar {
    var: VarId,
    scope: u32,
    name: String,
    dir: Option<&'static str>,
    /// a port bound to the connected variable of the parent: a net here
    alias: bool,
}

struct ScopeI {
    path: String,
    name: String,
    parent: Option<u32>,
    /// index into Design::insts for module / interface instances
    inst: Option<usize>,
    kids: Vec<u32>,
    vars: Vec<u32>,
    params: Vec<ParamInfo>,
    /// the scope of a task or function
    func: Option<FuncId>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Obj {
    Scope(u32),
    /// named variable `nv`, `depth` unpacked indices applied (flat offset
    /// prefix `pre`); depth == number of unpacked dimensions: one element
    Var { nv: u32, depth: u8, pre: u32 },
    /// bit `idx` (declared index) of element `pre` of named variable nv
    Bit { nv: u32, pre: u32, idx: i64 },
    /// part select `[l:r]` (declared indices) of element `pre` of nv (vpi_part.rs)
    Part { nv: u32, pre: u32, l: i64, r: i64 },
    Param { scope: u32, i: u32 },
    /// a range: unpacked dimension `dim` of nv, or its packed range (dim = 255)
    Range { nv: u32, dim: u8 },
    Int(i64),
    Systf(u32),
    Call(u32),
    /// an argument of a system task/function call that is an expression
    Arg { call: u32, i: u32 },
    /// port i of the module instance of scope `scope`
    Port { scope: u32, i: u32 },
    /// a class object (heap handle `h` of class `c`)
    ClassObj { h: u64, c: u32 },
    /// a class definition
    ClassDefn(u32),
    /// property `idx` of the class object `h` of class `c`
    Prop { h: u64, c: u32, idx: u32 },
    /// element `i` (in index order) of the array property `idx` of `h`
    PropElem { h: u64, c: u32, idx: u32, i: u32 },
    /// method (function or task `f`) declared in class `c`
    Method { c: u32, f: u32 },
    /// constraint block `i` of class `c` (of object `h`; 0: of the class definition)
    Cons { h: u64, c: u32, i: u32 },
    /// a process (initial, always, final)
    Proc(u32),
    /// statement node `s` (see vpi_stmt.rs) of process `o` (or task /
    /// function `o & !OWN_FUNC`)
    Stmt { s: u64, o: u32 },
}

enum Ent {
    Free,
    Obj(Obj),
    Iter { items: Vec<u64>, pos: usize },
    Cb(u32),
}

struct Cb {
    reason: i32,
    rtn: Option<CbRtn>,
    obj: Handle,
    target: Option<Obj>,
    user_data: *mut c_char,
    time_type: i32,
    value_format: Option<i32>,
    alive: bool,
    handle: u64,
    /// value at registration / last report (value-change callbacks)
    last: Option<V>,
    /// watched variable
    var: Option<VarId>,
}

struct Systf {
    kind: i32,
    functype: i32,
    name: String,
    calltf: Option<TfRtn>,
    compiletf: Option<TfRtn>,
    sizetf: Option<TfRtn>,
    user_data: *mut c_char,
}

struct Call {
    systf: u32,
    scope: String,
    loc: Loc,
    args: Rc<Vec<SysArg>>,
    ret: Option<V>,
    func_w: Option<u32>,
    userdata: *mut c_void,
    compiled: bool,
}

#[derive(Default)]
struct State {
    built: bool,
    scopes: Vec<ScopeI>,
    nvars: Vec<NamedVar>,
    scope_by_path: HashMap<String, u32>,
    nv_by_name: HashMap<String, u32>,
    /// primary named variable of each variable
    nv_of_var: HashMap<VarId, u32>,
    tops: Vec<u32>,
    ents: Vec<(u32, Ent)>,
    free: Vec<u32>,
    intern: HashMap<Obj, u32>,
    cbs: Vec<Cb>,
    free_cbs: Vec<u32>,
    // callback lists hold callback handles: a removed callback's handle no
    // longer resolves, even when its slot was reused
    watch: HashMap<VarId, Vec<u64>>,
    timed: BTreeMap<u64, Vec<u64>>,
    rw: Vec<u64>,
    ro: Vec<u64>,
    next_sim: Vec<u64>,
    once: HashMap<i32, Vec<u64>>,
    systfs: Vec<Systf>,
    calls: Vec<Call>,
    call_by_site: HashMap<(String, String, u16, u32), u32>,
    cur_call: Vec<u32>,
    strs: HashMap<String, CString>,
    /// file names of the channels opened with vpi_mcd_open
    mcd_names: HashMap<u32, String>,
    ring: Vec<Vec<u8>>,
    ring_pos: usize,
    err: Option<(i32, CString)>,
    finish: bool,
    argv: Vec<CString>,
    argv_ptrs: Vec<*mut c_char>,
    /// value-change callbacks of named events, cbForce / cbRelease callbacks
    ev_cbs: Vec<u64>,
    force_cbs: Vec<u64>,
    /// statement callbacks: by statement node the interpreter runs, by
    /// thread code position
    stmt_cbs: HashMap<usize, Vec<u64>>,
    op_cbs: HashMap<usize, Vec<u64>>,
    /// cbError callbacks
    err_cbs: Vec<u64>,
    loaded: bool,
    in_ro: bool,
}

thread_local! {
    static ST: RefCell<State> = RefCell::new(State::default());
    static KERNEL: Cell<*mut Kernel> = const { Cell::new(std::ptr::null_mut()) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    ST.with(|s| f(&mut s.borrow_mut()))
}

fn kernel<'a>() -> Option<&'a mut Kernel> {
    let p = KERNEL.with(|k| k.get());
    if p.is_null() {
        None
    } else {
        Some(unsafe { &mut *p })
    }
}

/// make the kernel reachable from vpi_* calls for the duration of a hook
struct KGuard(*mut Kernel);
impl KGuard {
    fn new(k: &mut Kernel) -> KGuard {
        KGuard(KERNEL.with(|c| c.replace(k as *mut Kernel)))
    }
}
impl Drop for KGuard {
    fn drop(&mut self) {
        KERNEL.with(|c| c.set(self.0));
    }
}

/// make the kernel reachable from vpi_* calls while foreign code runs (DPI)
pub fn kernel_guard(k: &mut Kernel) -> impl Drop {
    KGuard::new(k)
}

fn set_err(level: i32, msg: String) {
    with(|s| s.err = Some((level, CString::new(msg).unwrap_or_default())));
    // cbError: errors of VPI routines (not those its own callbacks cause)
    thread_local! {
        static IN_ERR: Cell<bool> = const { Cell::new(false) };
    }
    if level >= vpiError && !IN_ERR.with(|x| x.get()) {
        let hs = with(|s| s.err_cbs.clone());
        if let (false, Some(k)) = (hs.is_empty(), kernel()) {
            IN_ERR.with(|x| x.set(true));
            for h in hs {
                fire(k, h, false);
            }
            IN_ERR.with(|x| x.set(false));
        }
    }
}

// ------------------------------------------------------------------ handles

fn mk_handle(gen: u32, slot: u32) -> u64 {
    ((gen as u64) << 32) | (slot as u64 + 1)
}

fn slot_of(s: &State, h: Handle) -> Option<usize> {
    let x = h as u64;
    if x == 0 {
        return None;
    }
    let slot = ((x & 0xffff_ffff) - 1) as usize;
    let gen = (x >> 32) as u32;
    match s.ents.get(slot) {
        Some((g, e)) if *g == gen && !matches!(e, Ent::Free) => Some(slot),
        _ => None,
    }
}

fn alloc(s: &mut State, e: Ent) -> u64 {
    match s.free.pop() {
        Some(i) => {
            let g = s.ents[i as usize].0.wrapping_add(1);
            s.ents[i as usize] = (g, e);
            mk_handle(g, i)
        }
        None => {
            s.ents.push((0, e));
            mk_handle(0, (s.ents.len() - 1) as u32)
        }
    }
}

fn release(s: &mut State, h: u64) {
    if let Some(slot) = slot_of(s, h as Handle) {
        if !matches!(s.ents[slot].1, Ent::Obj(_)) {
            s.ents[slot].1 = Ent::Free;
            s.free.push(slot as u32);
        }
    }
}

fn obj_handle(s: &mut State, o: Obj) -> u64 {
    if let Some(&i) = s.intern.get(&o) {
        return mk_handle(s.ents[i as usize].0, i);
    }
    s.ents.push((0, Ent::Obj(o)));
    let i = (s.ents.len() - 1) as u32;
    s.intern.insert(o, i);
    mk_handle(0, i)
}

fn h_obj(s: &State, h: Handle) -> Option<Obj> {
    match slot_of(s, h) {
        Some(i) => match &s.ents[i].1 {
            Ent::Obj(o) => Some(*o),
            _ => None,
        },
        None => None,
    }
}

fn get_obj(h: Handle) -> Option<Obj> {
    with(|s| h_obj(s, h))
}

fn handle_of(o: Obj) -> Handle {
    with(|s| obj_handle(s, o)) as Handle
}

fn cstr(s: &mut State, x: &str) -> *mut c_char {
    if let Some(c) = s.strs.get(x) {
        return c.as_ptr() as *mut c_char;
    }
    let c = CString::new(x.replace('\0', "")).unwrap();
    let p = c.as_ptr() as *mut c_char;
    s.strs.insert(x.to_string(), c);
    p
}

/// a buffer valid until a few more values were read
fn ring_buf(s: &mut State, bytes: Vec<u8>) -> *mut u8 {
    const N: usize = 32;
    if s.ring.len() < N {
        s.ring.resize(N, Vec::new());
    }
    s.ring_pos = (s.ring_pos + 1) % N;
    s.ring[s.ring_pos] = bytes;
    s.ring[s.ring_pos].as_mut_ptr()
}

// ------------------------------------------------------------------ hierarchy

fn build(s: &mut State, d: &Design) {
    if s.built {
        return;
    }
    s.built = true;
    fn add_scope(s: &mut State, path: &str) -> u32 {
        if let Some(&i) = s.scope_by_path.get(path) {
            return i;
        }
        // parent: the longest prefix ending at a '.' outside brackets
        let mut cut = None;
        let mut depth = 0i32;
        for (i, c) in path.char_indices() {
            match c {
                '[' => depth += 1,
                ']' => depth -= 1,
                '.' if depth == 0 => cut = Some(i),
                _ => {}
            }
        }
        let (parent, name) = match cut {
            Some(i) => (Some(add_scope(s, &path[..i])), path[i + 1..].to_string()),
            None => (None, path.to_string()),
        };
        let id = s.scopes.len() as u32;
        s.scopes.push(ScopeI { path: path.to_string(), name, parent, inst: None, kids: Vec::new(), vars: Vec::new(), params: Vec::new(), func: None });
        s.scope_by_path.insert(path.to_string(), id);
        match parent {
            Some(p) => s.scopes[p as usize].kids.push(id),
            None => s.tops.push(id),
        }
        id
    }
    for (i, inst) in d.insts.iter().enumerate() {
        let sc = add_scope(s, &inst.path);
        s.scopes[sc as usize].inst = Some(i);
        s.scopes[sc as usize].params = inst.params.clone();
    }
    for (path, _) in &d.scopes {
        if !path.is_empty() {
            add_scope(s, path);
        }
    }
    for (path, f) in &d.func_scopes {
        let sc = add_scope(s, path);
        if s.scopes[sc as usize].inst.is_none() {
            s.scopes[sc as usize].func = Some(*f);
        }
    }
    for (path, p) in &d.scope_params {
        if let Some(&sc) = s.scope_by_path.get(path) {
            s.scopes[sc as usize].params.push(p.clone());
        }
    }
    let visible = |v: VarId| -> bool {
        let var = &d.vars[v as usize];
        let kind = d.var_decls.get(v as usize).map(|x| x.kind).unwrap_or_default();
        !var.automatic && !var.fork_local && (kind != DeclKind::Other || (var.kind == VKind::Event && var.ct.is_none()))
    };
    for (path, vars) in &d.scopes {
        let sc = match s.scope_by_path.get(path) {
            Some(&x) => x,
            None => continue,
        };
        for &v in vars {
            let var = &d.vars[v as usize];
            let name = match var.name.strip_prefix(path.as_str()).and_then(|x| x.strip_prefix('.')) {
                Some(n) => n.to_string(),
                None => continue,
            };
            if name.contains('$') || name.contains('.') || !visible(v) || s.nv_by_name.contains_key(&var.name) {
                continue;
            }
            let id = s.nvars.len() as u32;
            s.nvars.push(NamedVar { var: v, scope: sc, name, dir: None, alias: false });
            s.nv_by_name.insert(var.name.clone(), id);
            s.nv_of_var.entry(v).or_insert(id);
            s.scopes[sc as usize].vars.push(id);
        }
    }
    // ports bound to the variable connected to them
    for (hn, v) in &d.aliases {
        if s.nv_by_name.contains_key(hn) || !visible(*v) {
            continue;
        }
        let cut = match hn.rfind('.') {
            Some(c) => c,
            None => continue,
        };
        let sc = match s.scope_by_path.get(&hn[..cut]) {
            Some(&x) => x,
            None => continue,
        };
        let id = s.nvars.len() as u32;
        s.nvars.push(NamedVar { var: *v, scope: sc, name: hn[cut + 1..].to_string(), dir: None, alias: true });
        s.nv_by_name.insert(hn.clone(), id);
        s.nv_of_var.entry(*v).or_insert(id);
        s.scopes[sc as usize].vars.push(id);
    }
    // child scopes in name order
    for i in 0..s.scopes.len() {
        let mut kids = std::mem::take(&mut s.scopes[i].kids);
        kids.sort_by(|a, b| s.scopes[*a as usize].name.cmp(&s.scopes[*b as usize].name));
        s.scopes[i].kids = kids;
    }
    // port directions; ports come first, in port order
    for inst in &d.insts {
        let mut first = Vec::new();
        for (pn, dir, _) in &inst.ports {
            if let Some(&nv) = s.nv_by_name.get(&format!("{}.{}", inst.path, pn)) {
                s.nvars[nv as usize].dir = Some(dir);
                first.push(nv);
            }
        }
        if let Some(&sc) = s.scope_by_path.get(&inst.path) {
            let rest: Vec<u32> = s.scopes[sc as usize].vars.iter().copied().filter(|x| !first.contains(x)).collect();
            first.extend(rest);
            s.scopes[sc as usize].vars = first;
        }
    }
}

/// the variable of port i of the instance of scope `scope`
fn port_var(s: &State, d: &Design, scope: u32, i: u32) -> Option<VarId> {
    let sc = &s.scopes[scope as usize];
    let p = d.insts[sc.inst?].ports.get(i as usize)?;
    p.2.or_else(|| s.nv_by_name.get(&format!("{}.{}", sc.path, p.0)).map(|&nv| s.nvars[nv as usize].var))
}

fn ensure_built(k: &Kernel) {
    with(|s| build(s, &k.d));
}

// ------------------------------------------------------------------ object properties

fn udims(d: &Design, nv: &NamedVar) -> Vec<(i64, i64)> {
    d.vars[nv.var as usize].udims.clone()
}

fn dim_size(l: i64, r: i64) -> u32 {
    ((l - r).unsigned_abs() + 1) as u32
}

/// declared indices of the flat prefix `pre` over the first `depth` dimensions
fn indices(dims: &[(i64, i64)], depth: usize, pre: u32) -> Vec<i64> {
    let mut out = vec![0; depth];
    let mut p = pre as u64;
    for k in (0..depth).rev() {
        let (l, r) = dims[k];
        let n = dim_size(l, r) as u64;
        out[k] = l.min(r) + (p % n) as i64;
        p /= n;
    }
    out
}

fn var_type(d: &Design, v: VarId, is_elem_of_array: bool) -> i32 {
    let var = &d.vars[v as usize];
    let kind = d.var_decls.get(v as usize).map(|x| x.kind).unwrap_or_default();
    let net = var.is_net;
    let _ = is_elem_of_array;
    if var.kind == VKind::Event {
        return vpiNamedEvent;
    }
    match kind {
        DeclKind::Logic => {
            if net {
                vpiNet
            } else {
                vpiReg
            }
        }
        DeclKind::Bit => {
            if net {
                vpiBitNet
            } else {
                vpiBitVar
            }
        }
        DeclKind::Integer => {
            if net {
                vpiIntegerNet
            } else {
                vpiIntegerVar
            }
        }
        DeclKind::Time => vpiTimeVar,
        DeclKind::Byte => {
            if net {
                vpiByteNet
            } else {
                vpiByteVar
            }
        }
        DeclKind::ShortInt => {
            if net {
                vpiShortIntNet
            } else {
                vpiShortIntVar
            }
        }
        DeclKind::Int => {
            if net {
                vpiIntNet
            } else {
                vpiIntVar
            }
        }
        DeclKind::LongInt => {
            if net {
                vpiLongIntNet
            } else {
                vpiLongIntVar
            }
        }
        DeclKind::Real => {
            if net {
                vpiRealNet
            } else {
                vpiRealVar
            }
        }
        DeclKind::Str => vpiStringVar,
        DeclKind::Struct => {
            if net {
                vpiStructNet
            } else {
                vpiStructVar
            }
        }
        DeclKind::Enum => {
            if net {
                vpiEnumNet
            } else {
                vpiEnumVar
            }
        }
        DeclKind::Class => vpiClassVar,
        DeclKind::Other => vpiUndefined,
    }
}

/// object type of a whole named variable (or of one of its elements)
fn nv_type(s: &State, d: &Design, nv: u32) -> i32 {
    let n = &s.nvars[nv as usize];
    let t = var_type(d, n.var, false);
    if n.alias && t == vpiReg {
        vpiNet
    } else {
        t
    }
}

fn obj_type(s: &State, d: &Design, o: Obj) -> i32 {
    match o {
        Obj::Scope(i) => match s.scopes[i as usize].inst {
            Some(ii) if d.insts[ii].interface => vpiInterface,
            Some(_) => vpiModule,
            None => match s.scopes[i as usize].func {
                Some(f) if d.funcs[f as usize].is_task => vpiTask,
                Some(_) => vpiFunction,
                None => vpiGenScope,
            },
        },
        Obj::Port { .. } => vpiPort,
        Obj::Var { nv, depth, .. } => {
            let n = &s.nvars[nv as usize];
            let var = &d.vars[n.var as usize];
            if (depth as usize) < var.udims.len() {
                if var.is_net {
                    vpiNetArray
                } else {
                    vpiRegArray
                }
            } else {
                nv_type(s, d, nv)
            }
        }
        Obj::Bit { nv, .. } => {
            if nv_type(s, d, nv) == vpiNet {
                vpiNetBit
            } else {
                vpiRegBit
            }
        }
        Obj::Part { .. } => part::obj_type(),
        Obj::ClassObj { .. } => vpiClassObj,
        Obj::ClassDefn(_) => vpiClassDefn,
        Obj::Prop { c, idx, .. } => cls::field(d, c, idx).map_or(vpiUndefined, cls::prop_type),
        Obj::PropElem { c, idx, .. } => cls::field(d, c, idx).map_or(vpiUndefined, cls::elem_type),
        Obj::Method { f, .. } => {
            if d.funcs[f as usize].is_task {
                vpiTask
            } else {
                vpiFunction
            }
        }
        Obj::Cons { .. } => vpiConstraint,
        Obj::Proc(p) => stm::proc_type(d, p),
        Obj::Stmt { s, .. } => stm::stmt_type(s),
        Obj::Param { .. } => vpiParameter,
        Obj::Range { .. } => vpiRange,
        Obj::Int(_) => vpiConstant,
        Obj::Systf(_) => vpiUserSystf,
        Obj::Call(c) => {
            if s.systfs[s.calls[c as usize].systf as usize].kind == vpiSysFunc {
                vpiSysFuncCall
            } else {
                vpiSysTaskCall
            }
        }
        Obj::Arg { call, i } => match s.calls[call as usize].args.get(i as usize) {
            Some(SysArg::E(e)) if e.is_const() => vpiConstant,
            _ => vpiOperation,
        },
    }
}

fn type_name(t: i32) -> &'static str {
    match t {
        vpiConstant => "vpiConstant",
        vpiIntegerVar => "vpiIntegerVar",
        vpiIterator => "vpiIterator",
        vpiMemory => "vpiMemory",
        vpiMemoryWord => "vpiMemoryWord",
        vpiModule => "vpiModule",
        vpiNet => "vpiNet",
        vpiNetBit => "vpiNetBit",
        part::vpiPartSelect => "vpiPartSelect",
        vpiOperation => "vpiOperation",
        vpiParameter => "vpiParameter",
        vpiRealVar => "vpiRealVar",
        vpiReg => "vpiReg",
        vpiRegBit => "vpiRegBit",
        vpiSysFuncCall => "vpiSysFuncCall",
        vpiSysTaskCall => "vpiSysTaskCall",
        vpiTimeVar => "vpiTimeVar",
        vpiUserSystf => "vpiUserSystf",
        vpiCallback => "vpiCallback",
        vpiNetArray => "vpiNetArray",
        vpiRange => "vpiRange",
        vpiRegArray => "vpiRegArray",
        vpiGenScope => "vpiGenScope",
        vpiGenScopeArray => "vpiGenScopeArray",
        vpiInterface => "vpiInterface",
        vpiLongIntVar => "vpiLongIntVar",
        vpiShortIntVar => "vpiShortIntVar",
        vpiIntVar => "vpiIntVar",
        vpiByteVar => "vpiByteVar",
        vpiStringVar => "vpiStringVar",
        vpiEnumVar => "vpiEnumVar",
        vpiStructVar => "vpiStructVar",
        vpiBitVar => "vpiBitVar",
        vpiEnumNet => "vpiEnumNet",
        vpiIntegerNet => "vpiIntegerNet",
        vpiStructNet => "vpiStructNet",
        vpiRealNet => "vpiRealNet",
        vpiByteNet => "vpiByteNet",
        vpiShortIntNet => "vpiShortIntNet",
        vpiIntNet => "vpiIntNet",
        vpiLongIntNet => "vpiLongIntNet",
        vpiBitNet => "vpiBitNet",
        vpiNamedEvent => "vpiNamedEvent",
        vpiTask => "vpiTask",
        vpiFunction => "vpiFunction",
        vpiPort => "vpiPort",
        vpiClassVar => "vpiClassVar",
        vpiClassObj => "vpiClassObj",
        vpiClassDefn => "vpiClassDefn",
        vpiConstraint => "vpiConstraint",
        _ => "vpiUnknown",
    }
}

/// packed range [left:right] of a variable's elements
fn packed_range(d: &Design, v: VarId) -> (i64, i64) {
    let w = d.vars[v as usize].w.max(1) as i64;
    match d.var_decls.get(v as usize).and_then(|x| x.range) {
        Some(r) if dim_size(r.0, r.1) as i64 == w => r,
        _ => (w - 1, 0),
    }
}

fn is_vector(d: &Design, v: VarId) -> bool {
    let var = &d.vars[v as usize];
    matches!(var.kind, VKind::Logic) && (var.w > 1 || d.var_decls.get(v as usize).and_then(|x| x.range).is_some())
}

fn obj_name(s: &State, d: &Design, o: Obj, full: bool) -> Option<String> {
    Some(match o {
        Obj::Scope(i) => {
            let sc = &s.scopes[i as usize];
            if full {
                sc.path.clone()
            } else {
                sc.name.clone()
            }
        }
        Obj::Var { nv, depth, pre } => {
            let n = &s.nvars[nv as usize];
            let mut x = if full { format!("{}.{}", s.scopes[n.scope as usize].path, n.name) } else { n.name.clone() };
            for i in indices(&udims(d, n), depth as usize, pre) {
                x.push_str(&format!("[{}]", i));
            }
            x
        }
        Obj::Bit { nv, pre, idx } => {
            let n = &s.nvars[nv as usize];
            let nd = d.vars[n.var as usize].udims.len();
            let mut x = obj_name(s, d, Obj::Var { nv, depth: nd as u8, pre }, full)?;
            x.push_str(&format!("[{}]", idx));
            x
        }
        Obj::Part { nv, pre, l, r } => part::name(s, d, nv, pre, l, r, full)?,
        Obj::Param { scope, i } => {
            let sc = &s.scopes[scope as usize];
            let p = &sc.params[i as usize];
            if full {
                format!("{}.{}", sc.path, p.name)
            } else {
                p.name.clone()
            }
        }
        Obj::ClassDefn(c) | Obj::ClassObj { c, .. } => d.classes[c as usize].name.clone(),
        Obj::Prop { c, idx, .. } => {
            let f = d.classes[c as usize].fields.get(idx as usize)?;
            if full {
                format!("{}::{}", d.classes[c as usize].name, f.name)
            } else {
                f.name.clone()
            }
        }
        Obj::PropElem { h, c, idx, i } => {
            let l = cls::label(kernel()?, h, c, idx, i)?;
            format!("{}[{}]", obj_name(s, d, Obj::Prop { h, c, idx }, full)?, l)
        }
        Obj::Method { f, .. } => {
            let n = &d.funcs[f as usize].name;
            if full {
                n.clone()
            } else {
                n.rsplit("::").next().unwrap_or(n).to_string()
            }
        }
        Obj::Cons { c, i, .. } => {
            let n = cls::cons_name(d, c, i)?;
            if full {
                format!("{}::{}", d.classes[c as usize].name, n)
            } else {
                n
            }
        }
        Obj::Systf(i) => s.systfs[i as usize].name.clone(),
        Obj::Call(c) => s.systfs[s.calls[c as usize].systf as usize].name.clone(),
        Obj::Port { scope, i } => {
            let sc = &s.scopes[scope as usize];
            let n = &d.insts[sc.inst?].ports.get(i as usize)?.0;
            if full {
                format!("{}.{}", sc.path, n)
            } else {
                n.clone()
            }
        }
        _ => return None,
    })
}

/// value, width, signedness, real, string of a readable object
fn obj_read(k: &mut Kernel, o: Obj) -> Option<(V, u32, bool, bool, bool)> {
    let d = k.d.clone();
    match o {
        Obj::Var { nv, depth, pre } => {
            let v = with(|s| s.nvars[nv as usize].var);
            let var = &d.vars[v as usize];
            if (depth as usize) < var.udims.len() || var.kind == VKind::Event {
                return None;
            }
            let x = k.get(v, pre as usize);
            Some((x, var.w, var.signed, var.kind == VKind::Real, var.kind == VKind::Str))
        }
        Obj::Bit { nv, pre, idx } => {
            let v = with(|s| s.nvars[nv as usize].var);
            let var = &d.vars[v as usize];
            let x = k.get(v, pre as usize);
            let pos = bit_pos(&d, v, idx)?;
            Some((val::get_bits(&x, var.w, pos, 1), 1, false, false, false))
        }
        Obj::Part { .. } => part::read(k, o),
        Obj::Prop { h, c, idx } => {
            let f = d.classes[c as usize].fields.get(idx as usize)?;
            if f.ct.is_some() || f.elem.is_some() {
                return None;
            }
            let x = match k.heap().get(h) {
                Some(crate::heap::Obj::Class(cc, fl, _)) if *cc == c => fl.get(idx as usize)?.clone(),
                _ => return None,
            };
            Some((x, f.w.max(1), f.s, f.kind == VKind::Real, f.kind == VKind::Str))
        }
        Obj::PropElem { h, c, idx, i } => cls::read(k, h, c, idx, i),
        Obj::Param { scope, i } => {
            let p = with(|s| s.scopes[scope as usize].params[i as usize].clone());
            Some((p.val.clone(), p.w.max(1), p.signed, p.real, p.string))
        }
        Obj::Int(i) => Some((V::from_i64(32, i), 32, true, false, false)),
        Obj::Arg { call, i } => {
            let e = with(|s| match s.calls[call as usize].args.get(i as usize) {
                Some(SysArg::E(e)) => Some(e.clone()),
                _ => None,
            })?;
            let mut ev = Ev::new(k);
            let x = ev.eval(&e).ok()?;
            Some((x, e.w.max(1), e.s, e.real, e.st))
        }
        Obj::Call(c) => {
            let (r, w) = with(|s| (s.calls[c as usize].ret.clone(), s.calls[c as usize].func_w.unwrap_or(32)));
            Some((r.unwrap_or_else(|| V::zero(w)), w, false, false, false))
        }
        _ => None,
    }
}

fn bit_pos(d: &Design, v: VarId, idx: i64) -> Option<i64> {
    let (l, r) = packed_range(d, v);
    let pos = if l >= r { idx - r } else { r - idx };
    if pos < 0 || pos >= d.vars[v as usize].w as i64 {
        None
    } else {
        Some(pos)
    }
}

// ------------------------------------------------------------------ value conversion

fn bin_str(v: &V, w: u32) -> String {
    let mut out = String::with_capacity(w as usize);
    for i in (0..w).rev() {
        out.push(match v.bit(i) {
            (false, false) => '0',
            (true, false) => '1',
            (false, true) => 'z',
            (true, true) => 'x',
        });
    }
    out
}

fn radix_str(v: &V, w: u32, bits: u32) -> String {
    let n = w.div_ceil(bits);
    let mut out = String::new();
    for g in (0..n).rev() {
        let lo = g * bits;
        let nb = bits.min(w - lo);
        let (mut a, mut b) = (0u32, 0u32);
        for j in 0..nb {
            let (x, y) = v.bit(lo + j);
            a |= (x as u32) << j;
            b |= (y as u32) << j;
        }
        let full = (1u32 << nb) - 1;
        out.push(if b == 0 {
            std::char::from_digit(a, 16).unwrap()
        } else if b == full && a == full {
            'x'
        } else if b == full && a == 0 {
            'z'
        } else if (a & b) != 0 {
            'X'
        } else {
            'Z'
        });
    }
    out
}

fn int_val(v: &V, w: u32, s: bool) -> i64 {
    let a = v.a_word(0) & !v.b_word(0);
    if s && w < 64 {
        val::sext(a & val::mask(w), w)
    } else {
        a as i64
    }
}

/// fill `out` with the value of `o` in format out.format
/// VPI strength constant of a strength level (0 high impedance .. 7 supply)
fn vpi_strength(level: i8) -> i32 {
    [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80][level.clamp(0, 7) as usize]
}

/// vpiStrengthVal: one s_vpi_strengthval per bit, LSB first, from the
/// strength variable of a net with strength (see switch.rs), else strong
fn strength_value(k: &mut Kernel, o: Obj, out: &mut SVpiValue) -> bool {
    let d = k.d.clone();
    let (v, pre, lo, n) = match o {
        Obj::Var { nv, depth, pre } => {
            let v = with(|s| s.nvars[nv as usize].var);
            let var = &d.vars[v as usize];
            if (depth as usize) < var.udims.len() || var.kind != VKind::Logic {
                set_err(vpiError, "vpi_get_value: object has no strength value".into());
                return false;
            }
            (v, pre as usize, 0, var.w)
        }
        Obj::Bit { nv, pre, idx } => {
            let v = with(|s| s.nvars[nv as usize].var);
            match bit_pos(&d, v, idx) {
                Some(p) => (v, pre as usize, p as u32, 1),
                None => return false,
            }
        }
        _ => {
            set_err(vpiError, "vpi_get_value: object has no strength value".into());
            return false;
        }
    };
    let w = d.vars[v as usize].w;
    let x = k.get(v, pre);
    let sx = d.str_of.get(&v).map(|sv| k.get(*sv, pre));
    let mut out_v: Vec<SVpiStrength> = Vec::with_capacity(n as usize);
    for b in lo..lo + n {
        let bit = x.bit(b);
        let strong = match bit {
            (false, false) => Some((-6, -6)),
            (true, false) => Some((6, 6)),
            (false, true) => None,
            (true, true) => Some((-6, 6)),
        };
        let rg = match &sx {
            Some(sx) => crate::switch::get_enc(sx, w * 8, b).or(if bit == (false, true) { None } else { strong }),
            None => strong,
        };
        out_v.push(match rg {
            None => SVpiStrength { logic: vpiZ, s0: vpi_strength(0), s1: vpi_strength(0) },
            Some((l, h)) if l > 0 => SVpiStrength { logic: vpi1, s0: 0, s1: vpi_strength(h) },
            Some((l, h)) if h < 0 => SVpiStrength { logic: vpi0, s0: vpi_strength(-l), s1: 0 },
            Some((l, h)) => SVpiStrength { logic: vpiX, s0: vpi_strength(-l), s1: vpi_strength(h) },
        });
    }
    let bytes = unsafe { std::slice::from_raw_parts(out_v.as_ptr() as *const u8, out_v.len() * std::mem::size_of::<SVpiStrength>()).to_vec() };
    out.value.strength = with(|st| ring_buf(st, bytes)) as *mut SVpiStrength;
    true
}

fn get_value(k: &mut Kernel, o: Obj, out: &mut SVpiValue) -> bool {
    get_value_as(k, o, out, None)
}

/// get_value; with `at`, the object's value is that one (a value it had
/// earlier in the time step: value-change callbacks)
fn get_value_as(k: &mut Kernel, o: Obj, out: &mut SVpiValue, at: Option<V>) -> bool {
    if out.format == vpiStrengthVal {
        return strength_value(k, o, out);
    }
    let (x, w, s, real, string) = match obj_read(k, o) {
        Some(mut r) => {
            if let Some(x) = at {
                r.0 = x;
            }
            r
        }
        None => {
            set_err(vpiError, "vpi_get_value: object has no value".into());
            return false;
        }
    };
    let mut fmt = out.format;
    if fmt == vpiObjTypeVal {
        fmt = if real {
            vpiRealVal
        } else if string {
            vpiStringVal
        } else if w == 1 {
            vpiScalarVal
        } else if w <= 32 && !x.has_xz() && matches!(o, Obj::Int(_)) {
            vpiIntVal
        } else {
            vpiVectorVal
        };
        out.format = fmt;
    }
    // a string read in another format than vpiStringVal: the integral
    // value of its characters
    let (x, w) = if string && w == crate::strs::STR_W && fmt != vpiStringVal {
        let h = x.lo();
        let n = (8 * crate::strs::len(h) as u32).max(8);
        (crate::strs::to_bits(h, n), n)
    } else {
        (x, w)
    };
    let rv = if real { f64::from_bits(x.a_word(0)) } else { val::to_f64(w, s, &x) };
    // vectors read from a real variable: the rounded integer
    let (x, w) = if real && !matches!(fmt, vpiRealVal) { (val::from_f64(64, f64::from_bits(x.a_word(0))), 64) } else { (x, w) };
    let mkstr = |st: &mut State, t: String| -> *mut c_char {
        let mut b = t.into_bytes();
        b.push(0);
        ring_buf(st, b) as *mut c_char
    };
    match fmt {
        vpiBinStrVal => {
            let t = bin_str(&x, w);
            out.value.str_ = with(|st| mkstr(st, t));
        }
        vpiOctStrVal => {
            let t = radix_str(&x, w, 3);
            out.value.str_ = with(|st| mkstr(st, t));
        }
        vpiHexStrVal => {
            let t = radix_str(&x, w, 4);
            out.value.str_ = with(|st| mkstr(st, t));
        }
        vpiDecStrVal => {
            let t = if x.has_xz() {
                let b = bin_str(&x, w);
                if b.chars().all(|c| c == 'z') {
                    "z".to_string()
                } else {
                    "x".to_string()
                }
            } else {
                val::to_dec_string(w, s, &x)
            };
            out.value.str_ = with(|st| mkstr(st, t));
        }
        vpiScalarVal => {
            out.value.scalar = match x.bit(0) {
                (false, false) => vpi0,
                (true, false) => vpi1,
                (false, true) => vpiZ,
                (true, true) => vpiX,
            }
        }
        vpiIntVal => out.value.integer = if real { rv.round() as i64 as i32 } else { int_val(&x, w, s) as i32 },
        vpiRealVal => out.value.real = rv,
        vpiStringVal => {
            let t = val::to_str(w, &x);
            out.value.str_ = with(|st| mkstr(st, t));
        }
        vpiVectorVal => {
            let n = w.div_ceil(32).max(1) as usize;
            let mut words = Vec::with_capacity(n);
            for i in 0..n {
                let (aw, bw) = (x.a_word(i / 2), x.b_word(i / 2));
                let sh = 32 * (i % 2);
                words.push(SVpiVecval { aval: (aw >> sh) as u32 as i32, bval: (bw >> sh) as u32 as i32 });
            }
            let bytes = unsafe { std::slice::from_raw_parts(words.as_ptr() as *const u8, n * 8).to_vec() };
            out.value.vector = with(|st| ring_buf(st, bytes)) as *mut SVpiVecval;
        }
        vpiTimeVal => {
            let t = x.a_word(0);
            let tm = SVpiTime { type_: vpiSimTime, high: (t >> 32) as u32, low: t as u32, real: 0.0 };
            let bytes = unsafe { std::slice::from_raw_parts(&tm as *const SVpiTime as *const u8, std::mem::size_of::<SVpiTime>()).to_vec() };
            out.value.time = with(|st| ring_buf(st, bytes)) as *mut SVpiTime;
        }
        vpiSuppressVal => {}
        // (extensions of the s_vpi_value union, as for vpi_get_value_array:
        // a short integer in `integer`, a long integer in the eight bytes of
        // the union, raw vectors as bytes behind `misc`)
        vpiShortIntVal => out.value.integer = int_val(&x, w, s) as i16 as i32,
        vpiLongIntVal => {
            out.value = ValueU { real: 0.0 };
            unsafe { *(&mut out.value as *mut ValueU as *mut i64) = if real { rv.round() as i64 } else { int_val(&x, w, s) } };
        }
        vpiShortRealVal => {
            out.value = ValueU { real: 0.0 };
            unsafe { *(&mut out.value as *mut ValueU as *mut f32) = rv as f32 };
        }
        vpiRawTwoStateVal | vpiRawFourStateVal => {
            let bytes = raw_bytes(&x, w, fmt == vpiRawFourStateVal);
            out.value.misc = with(|st| ring_buf(st, bytes)) as *mut c_char;
        }
        _ => {
            set_err(vpiError, format!("vpi_get_value: unsupported format {}", fmt));
            return false;
        }
    }
    true
}

/// the raw bytes of a vector: ceil(w/8) bytes, least significant first
/// (x and z read as 0 in the two-state format); the four-state format has
/// the a plane bytes followed by the b plane bytes (1 in b: x or z; a is
/// then 1 for x and 0 for z)
fn raw_bytes(x: &V, w: u32, four: bool) -> Vec<u8> {
    let n = w.div_ceil(8).max(1) as usize;
    let plane = |f: &dyn Fn(usize) -> u64| -> Vec<u8> { (0..n).map(|i| (f(i / 8) >> (8 * (i % 8))) as u8).collect() };
    let m = |i: usize| if (i + 1) * 64 <= w as usize { u64::MAX } else { val::mask(w - (i as u32) * 64) };
    if four {
        let mut o = plane(&|i| x.a_word(i) & m(i));
        o.extend(plane(&|i| x.b_word(i) & m(i)));
        o
    } else {
        plane(&|i| x.a_word(i) & !x.b_word(i) & m(i))
    }
}

/// a vector of width w from raw bytes (see raw_bytes)
unsafe fn raw_vec(p: *const u8, w: u32, four: bool) -> V {
    let n = w.div_ceil(8).max(1) as usize;
    let nw = val::nwords(w).max(1);
    let (mut a, mut b) = (vec![0u64; nw], vec![0u64; nw]);
    for i in 0..n {
        a[i / 8] |= (*p.add(i) as u64) << (8 * (i % 8));
        if four {
            b[i / 8] |= (*p.add(n + i) as u64) << (8 * (i % 8));
        }
    }
    if w % 64 != 0 {
        a[nw - 1] &= val::mask(w % 64);
        b[nw - 1] &= val::mask(w % 64);
    }
    V::from_words(w, &a, &b)
}

fn parse_radix(t: &[u8], w: u32, bits: u32) -> V {
    let mut v = V::zero(w);
    let mut pos = 0u32;
    for &c in t.iter().rev() {
        if pos >= w {
            break;
        }
        let (a, b): (u32, u32) = match c {
            b'x' | b'X' => ((1 << bits) - 1, (1 << bits) - 1),
            b'z' | b'Z' | b'?' => (0, (1 << bits) - 1),
            b'_' => continue,
            _ => ((c as char).to_digit(1 << bits).unwrap_or(0), 0),
        };
        for j in 0..bits {
            if pos + j < w {
                let bit = V::N(((a >> j) & 1) as u64, ((b >> j) & 1) as u64);
                val::set_bits(&mut v, w, (pos + j) as i64, 1, &bit);
            }
        }
        pos += bits;
    }
    v
}

/// the value in `p` converted to an object of width w
unsafe fn from_value(p: &SVpiValue, w: u32, s: bool, real: bool, string: bool) -> Option<V> {
    if string && w == crate::strs::STR_W && p.format != vpiStringVal {
        // a string given in another format: the characters of the value
        let n = if p.format == vpiIntVal { 32 } else { 4096 };
        return from_value(p, n, s, real, false).map(|x| crate::strs::from_bits(n, &x));
    }
    let str_of = |ptr: *mut c_char| -> Option<Vec<u8>> {
        if ptr.is_null() {
            None
        } else {
            Some(CStr::from_ptr(ptr).to_bytes().to_vec())
        }
    };
    Some(match p.format {
        vpiBinStrVal => parse_radix(&str_of(p.value.str_)?, w, 1),
        vpiOctStrVal => parse_radix(&str_of(p.value.str_)?, w, 3),
        vpiHexStrVal => parse_radix(&str_of(p.value.str_)?, w, 4),
        vpiDecStrVal => {
            let t = String::from_utf8_lossy(&str_of(p.value.str_)?).trim().replace('_', "");
            if t.eq_ignore_ascii_case("x") {
                V::xall(w)
            } else if t.eq_ignore_ascii_case("z") {
                V::zall(w)
            } else {
                let b = num_bigint::BigInt::parse_bytes(t.as_bytes(), 10)?;
                let m = num_bigint::BigInt::from(1) << w;
                let u = ((b % &m) + &m) % &m;
                let (_, mag) = u.into_parts();
                V::from_big(w, &mag, &num_bigint::BigUint::from(0u32))
            }
        }
        vpiScalarVal => {
            let b = match p.value.scalar {
                vpi0 => V::N(0, 0),
                vpi1 => V::N(1, 0),
                vpiZ => V::N(0, 1),
                _ => V::N(1, 1),
            };
            val::ext(&b, 1, w, false)
        }
        vpiIntVal => {
            if real {
                V::N((p.value.integer as f64).to_bits(), 0)
            } else {
                let _ = s;
                V::from_i64(w, p.value.integer as i64)
            }
        }
        vpiRealVal => {
            if real {
                V::N(p.value.real.to_bits(), 0)
            } else {
                val::from_f64(w, p.value.real)
            }
        }
        vpiStringVal => {
            let b = str_of(p.value.str_)?;
            if string && w == crate::strs::STR_W {
                // a string of any length
                crate::strs::val(&b)
            } else {
                crate::strs::bytes_bits(&b, w)
            }
        }
        vpiVectorVal => {
            let vp = p.value.vector;
            if vp.is_null() {
                return None;
            }
            let n = w.div_ceil(32).max(1) as usize;
            let words = std::slice::from_raw_parts(vp, n);
            let nw = val::nwords(w).max(1);
            let mut a = vec![0u64; nw];
            let mut b = vec![0u64; nw];
            for (i, x) in words.iter().enumerate() {
                a[i / 2] |= (x.aval as u32 as u64) << (32 * (i % 2));
                b[i / 2] |= (x.bval as u32 as u64) << (32 * (i % 2));
            }
            if w % 64 != 0 {
                a[nw - 1] &= val::mask(w % 64);
                b[nw - 1] &= val::mask(w % 64);
            }
            V::from_words(w, &a, &b)
        }
        vpiTimeVal => {
            let t = p.value.time;
            if t.is_null() {
                return None;
            }
            V::from_u64(w, ((*t).high as u64) << 32 | (*t).low as u64)
        }
        vpiShortIntVal => V::from_i64(w, p.value.integer as i16 as i64),
        vpiLongIntVal => {
            let l = *(&p.value as *const ValueU as *const i64);
            if real {
                V::N((l as f64).to_bits(), 0)
            } else {
                V::from_i64(w, l)
            }
        }
        vpiShortRealVal => {
            let f = *(&p.value as *const ValueU as *const f32) as f64;
            if real {
                V::N(f.to_bits(), 0)
            } else {
                val::from_f64(w, f)
            }
        }
        vpiRawTwoStateVal | vpiRawFourStateVal => {
            if p.value.misc.is_null() {
                return None;
            }
            raw_vec(p.value.misc as *const u8, w, p.format == vpiRawFourStateVal)
        }
        _ => return None,
    })
}

// ------------------------------------------------------------------ time

fn scope_unit(d: &Design, path: &str) -> i32 {
    d.time_units.iter().find(|(p, _)| p == path).map(|(_, (u, _))| *u).unwrap_or(d.precision)
}

fn obj_scope_path(s: &State, o: Obj) -> Option<String> {
    match o {
        Obj::Scope(i) => Some(s.scopes[i as usize].path.clone()),
        Obj::Var { nv, .. } | Obj::Bit { nv, .. } | Obj::Part { nv, .. } | Obj::Range { nv, .. } => Some(s.scopes[s.nvars[nv as usize].scope as usize].path.clone()),
        Obj::Param { scope, .. } => Some(s.scopes[scope as usize].path.clone()),
        _ => None,
    }
}

/// time unit (power of ten) of an object: its module's unit, else the precision
fn unit_of(d: &Design, o: Option<Obj>) -> i32 {
    let p = match o {
        Some(o) => with(|s| obj_scope_path(s, o)),
        None => None,
    };
    match p {
        Some(mut p) => loop {
            if let Some((_, (u, _))) = d.time_units.iter().find(|(x, _)| *x == p) {
                return *u;
            }
            match p.rfind('.') {
                Some(c) => p.truncate(c),
                None => return d.precision,
            }
        },
        None => d.precision,
    }
}

unsafe fn delay_ticks(d: &Design, o: Option<Obj>, t: *const SVpiTime) -> u64 {
    if t.is_null() {
        return 0;
    }
    match (*t).type_ {
        vpiScaledRealTime => {
            let u = unit_of(d, o);
            let f = (*t).real * 10f64.powi(u - d.precision);
            if f <= 0.0 {
                0
            } else {
                f.round() as u64
            }
        }
        _ => ((*t).high as u64) << 32 | (*t).low as u64,
    }
}

fn fill_time(d: &Design, now: u64, t: &mut SVpiTime, o: Option<Obj>) {
    match t.type_ {
        vpiScaledRealTime => t.real = now as f64 / 10f64.powi(unit_of(d, o) - d.precision),
        vpiSuppressTime => {}
        _ => {
            t.type_ = vpiSimTime;
            t.high = (now >> 32) as u32;
            t.low = now as u32;
        }
    }
}

// ------------------------------------------------------------------ loading and kernel hooks

extern "C" {
    fn dlopen(filename: *const c_char, flag: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *mut c_char;
    fn fflush(f: *mut c_void) -> i32;
}

/// flush C stdio after foreign code ran, so that its output and ours stay in order
fn flush_c() {
    unsafe {
        fflush(std::ptr::null_mut());
    }
}
const RTLD_NOW: i32 = 2;
const RTLD_GLOBAL: i32 = 0x100;

/// remember the command line for vpi_get_vlog_info
pub fn set_args(args: &[String]) {
    std::hint::black_box(keep_exports());
    with(|s| {
        s.argv = args.iter().map(|a| CString::new(a.as_str()).unwrap_or_default()).collect();
        s.argv_ptrs = s.argv.iter().map(|c| c.as_ptr() as *mut c_char).collect();
        s.argv_ptrs.push(std::ptr::null_mut());
    });
}

/// find a VPI module like vvp: MOD, MOD.vpi, MOD.so, MOD.vpl in the -M directories
pub fn find_module(name: &str, dirs: &[std::path::PathBuf]) -> Option<std::path::PathBuf> {
    let p = std::path::PathBuf::from(name);
    if p.is_file() {
        return Some(p);
    }
    let mut all: Vec<std::path::PathBuf> = dirs.to_vec();
    all.push(".".into());
    for d in &all {
        for ext in ["", ".vpi", ".so", ".vpl"] {
            let c = d.join(format!("{}{}", name, ext));
            if c.is_file() {
                return Some(c);
            }
        }
    }
    None
}

/// load a VPI module and run its startup routines (or the given entry point)
pub fn load_module(path: &std::path::Path, entry: Option<&str>) -> Result<(), String> {
    let cp = CString::new(path.to_string_lossy().as_bytes()).map_err(|_| "bad path")?;
    let h = unsafe { dlopen(cp.as_ptr(), RTLD_NOW | RTLD_GLOBAL) };
    if h.is_null() {
        let e = unsafe { dlerror() };
        let msg = if e.is_null() { String::new() } else { unsafe { CStr::from_ptr(e) }.to_string_lossy().into_owned() };
        return Err(format!("cannot load VPI module {}: {}", path.display(), msg));
    }
    with(|s| s.loaded = true);
    match entry {
        Some(f) => {
            let cf = CString::new(f).map_err(|_| "bad entry point")?;
            let p = unsafe { dlsym(h, cf.as_ptr()) };
            if p.is_null() {
                return Err(format!("{}: no entry point {}", path.display(), f));
            }
            let fun: extern "C" fn() = unsafe { std::mem::transmute(p) };
            fun();
        }
        None => {
            let cf = CString::new("vlog_startup_routines").unwrap();
            let p = unsafe { dlsym(h, cf.as_ptr()) } as *const Option<extern "C" fn()>;
            if p.is_null() {
                return Err(format!("{}: no vlog_startup_routines", path.display()));
            }
            let mut i = 0;
            loop {
                let f = unsafe { *p.add(i) };
                match f {
                    Some(f) => f(),
                    None => break,
                }
                i += 1;
            }
        }
    }
    Ok(())
}

/// make VPI available without a VPI module (for DPI libraries that use it)
pub fn enable() {
    with(|s| s.loaded = true);
}

/// a module was loaded
pub fn active() -> bool {
    with(|s| s.loaded)
}

/// attach VPI to a kernel (after elaboration and JIT installation)
pub fn attach(k: &mut Kernel) {
    if !active() {
        return;
    }
    k.vpi_on = true;
    k.vpi_watch = vec![0; k.d.vars.len()];
    ensure_built(k);
    let _g = KGuard::new(k);
    fire_list(k, cbEndOfCompile);
}

/// width, signedness and realness of a user system function (for elaboration)
pub fn user_sysfunc(name: &str) -> Option<(u32, bool, bool)> {
    let (ft, sizetf, ud) = with(|s| s.systfs.iter().find(|t| t.name == name && t.kind == vpiSysFunc).map(|t| (t.functype, t.sizetf, t.user_data)))?;
    Some(match ft {
        vpiRealFunc => (64, true, true),
        vpiTimeFunc => (64, false, false),
        vpiSizedFunc | vpiSizedSignedFunc => {
            let w = match sizetf {
                Some(f) => unsafe { f(ud) },
                None => 32,
            };
            (w.max(1) as u32, ft == vpiSizedSignedFunc, false)
        }
        _ => (32, true, false),
    })
}

fn flush_out(k: &mut Kernel) {
    let _ = k.out.flush();
}

/// the live callback of handle h
fn cb_of(s: &State, h: u64) -> Option<u32> {
    match slot_of(s, h as Handle) {
        Some(i) => match s.ents[i].1 {
            Ent::Cb(id) if s.cbs[id as usize].alive => Some(id),
            _ => None,
        },
        None => None,
    }
}

/// run the callback of handle h (one-shot callbacks are removed first)
fn fire(k: &mut Kernel, h: u64, one_shot: bool) {
    fire_with(k, h, one_shot, None)
}

/// fire, for object `about` (callbacks registered without an object)
fn fire_with(k: &mut Kernel, h: u64, one_shot: bool, about: Option<Obj>) {
    fire_at(k, h, one_shot, about, None)
}

/// fire_with, the object having value `at` (see get_value_as)
fn fire_at(k: &mut Kernel, h: u64, one_shot: bool, about: Option<Obj>, at: Option<V>) {
    let info = with(|s| {
        let id = cb_of(s, h)?;
        let c = &mut s.cbs[id as usize];
        if !c.alive {
            return None;
        }
        if one_shot {
            c.alive = false;
        }
        Some((c.reason, c.rtn, c.obj, c.target, c.user_data, c.time_type, c.value_format, c.handle))
    });
    let (reason, rtn, mut obj, mut target, ud, tt, vf, handle) = match info {
        Some(x) => x,
        None => return,
    };
    if let Some(o) = about {
        target = Some(o);
        obj = handle_of(o);
    }
    if one_shot {
        with(|s| {
            if let Some(slot) = slot_of(s, handle as Handle) {
                if let Ent::Cb(id) = s.ents[slot].1 {
                    s.free_cbs.push(id);
                }
            }
            release(s, handle);
        });
    }
    let rtn = match rtn {
        Some(r) => r,
        None => return,
    };
    let mut tm = SVpiTime { type_: tt, high: 0, low: 0, real: 0.0 };
    let d = k.d.clone();
    fill_time(&d, k.time, &mut tm, target);
    let mut vv = SVpiValue { format: vf.unwrap_or(vpiSuppressVal), value: ValueU { integer: 0 } };
    if let (Some(o), Some(f)) = (target, vf) {
        let event = match o {
            Obj::Var { nv, .. } => k.d.vars[with(|s| s.nvars[nv as usize].var) as usize].kind == VKind::Event,
            _ => false,
        };
        if event {
            vv.format = vpiSuppressVal;
        } else if f != vpiSuppressVal {
            get_value_as(k, o, &mut vv, at);
        }
    }
    let mut data = SCbData {
        reason,
        cb_rtn: Some(rtn),
        obj,
        time: if tt == vpiSuppressTime { std::ptr::null_mut() } else { &mut tm },
        value: if vf.is_some() { &mut vv } else { std::ptr::null_mut() },
        index: 0,
        user_data: ud,
    };
    flush_out(k);
    unsafe {
        rtn(&mut data);
    }
    flush_c();
    if with(|s| std::mem::take(&mut s.finish)) {
        k.finished = true;
    }
}

fn fire_list(k: &mut Kernel, reason: i32) {
    let ids = with(|s| s.once.remove(&reason).unwrap_or_default());
    for id in ids {
        fire(k, id, true);
    }
}

pub fn start_of_simulation(k: &mut Kernel) {
    let _g = KGuard::new(k);
    fire_list(k, cbStartOfSimulation);
    dispatch_changes(k);
}

pub fn end_of_simulation(k: &mut Kernel) {
    let _g = KGuard::new(k);
    fire_list(k, cbEndOfSimulation);
    flush_out(k);
}

/// next time with timed callbacks (combined with the kernel's next event time)
pub fn next_time(next: Option<u64>) -> Option<u64> {
    let t = with(|s| s.timed.keys().next().copied());
    match (next, t) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// a time slot starts: cbNextSimTime (if time advanced), then timed callbacks due now
pub fn start_of_slot(k: &mut Kernel, advanced: bool) {
    let _g = KGuard::new(k);
    if advanced {
        let ids = with(|s| std::mem::take(&mut s.next_sim));
        for id in ids {
            fire(k, id, true);
            if k.finished {
                return;
            }
        }
    }
    fire_timed(k);
    dispatch_changes(k);
}

fn fire_timed(k: &mut Kernel) -> bool {
    let mut any = false;
    loop {
        let ids = with(|s| {
            let t = *s.timed.keys().next()?;
            if t > k.time {
                return None;
            }
            s.timed.remove(&t)
        });
        let ids = match ids {
            Some(x) => x,
            None => break,
        };
        for id in ids {
            let r = with(|s| cb_of(s, id).map(|c| (s.cbs[c as usize].reason, true)));
            match r {
                // delayed read-write / read-only synch: now due
                Some((cbReadWriteSynch, true)) => with(|s| s.rw.push(id)),
                Some((cbReadOnlySynch | cbAtEndOfSimTime, true)) => with(|s| s.ro.push(id)),
                Some((_, true)) => {
                    any = true;
                    fire(k, id, true);
                }
                _ => {}
            }
            if k.finished {
                return true;
            }
        }
    }
    any
}

/// report changes of watched variables to their value-change callbacks
pub fn value_changes(k: &mut Kernel) {
    let _g = KGuard::new(k);
    dispatch_changes(k);
}

/// cbValueChange of named events that were triggered, cbForce / cbRelease
fn dispatch_events(k: &mut Kernel) {
    let evs = std::mem::take(&mut k.vpi_events);
    for h in evs {
        let ids = with(|s| s.ev_cbs.clone());
        for id in ids {
            let var = with(|s| cb_of(s, id).and_then(|c| s.cbs[c as usize].var));
            if let Some(v) = var {
                if k.get(v, 0).lo() == h {
                    fire(k, id, false);
                }
            }
        }
    }
    let fs = std::mem::take(&mut k.vpi_forces);
    for (v, release) in fs {
        let want = if release { cbRelease } else { cbForce };
        let ids = with(|s| s.force_cbs.clone());
        for id in ids {
            let m = with(|s| cb_of(s, id).map(|c| (s.cbs[c as usize].reason, s.cbs[c as usize].var)));
            match m {
                Some((r, cv)) if r == want && cv.is_none_or(|x| x == v) => {
                    let o = with(|s| s.nv_of_var.get(&v).map(|&nv| Obj::Var { nv, depth: 0, pre: 0 }));
                    fire_with(k, id, false, if cv.is_none() { o } else { None });
                }
                _ => {}
            }
        }
    }
}

/// the active region has run what the writes scheduled by vpi_put_value
/// (vpiInertialDelay, ...) woke: report their value changes (deferred by
/// Kernel::vpi_store). A value written through VPI has then propagated
/// through the continuous assignments reading it, as nets propagate at once
/// in iverilog: a callback on the change of a clock written together with
/// the inputs of the design (cocotb's writes) sees the inputs' effects.
pub fn deferred(k: &mut Kernel) {
    let _g = KGuard::new(k);
    let mut ch = std::mem::take(&mut k.vpi_deferred);
    ch.append(&mut k.vpi_vals);
    k.vpi_vals = ch;
    k.vpi_changes.push((VarId::MAX, 0));
    dispatch_changes(k);
}

fn dispatch_changes(k: &mut Kernel) {
    let mut rounds = 0;
    if !k.vpi_events.is_empty() || !k.vpi_forces.is_empty() {
        dispatch_events(k);
    }
    while !k.vpi_changes.is_empty() {
        rounds += 1;
        if rounds > 100_000 {
            k.vpi_changes.clear();
            k.vpi_vals.clear();
            break;
        }
        // (each change of a watched element, with its value, in order:
        // also a change that did not last, 38.36.1)
        k.vpi_changes.clear();
        let ch = std::mem::take(&mut k.vpi_vals);
        if !k.vpi_events.is_empty() || !k.vpi_forces.is_empty() {
            dispatch_events(k);
        }
        for (v, off, x) in ch {
            let ids = with(|s| s.watch.get(&v).cloned().unwrap_or_default());
            for id in ids {
                let info = with(|s| cb_of(s, id).map(|c| &s.cbs[c as usize]).filter(|c| c.reason == cbValueChange).map(|c| (c.target, c.last.clone())));
                let (target, last) = match info {
                    Some(x) => x,
                    None => continue,
                };
                let target = match target {
                    Some(t) => t,
                    None => continue,
                };
                // element / bit callbacks: only changes of their element; the
                // value of an element or a bit is the one it changed to
                let (elem_ok, at) = match target {
                    Obj::Var { nv, depth, pre } => {
                        let var = with(|s| s.nvars[nv as usize].var);
                        let nd = k.d.vars[var as usize].udims.len();
                        if depth as usize >= nd {
                            (pre as usize == off || nd == 0, Some(x.clone()))
                        } else {
                            let span: u32 = k.d.vars[var as usize].udims[depth as usize..].iter().map(|(l, r)| dim_size(*l, *r)).product();
                            let first = pre as usize * span as usize;
                            (off >= first && off < first + span as usize, None)
                        }
                    }
                    Obj::Bit { nv, pre, idx } => {
                        let var = with(|s| s.nvars[nv as usize].var);
                        let w = k.d.vars[var as usize].w;
                        let at = bit_pos(&k.d, var, idx).map(|p| val::get_bits(&x, w, p, 1));
                        (pre as usize == off, at)
                    }
                    Obj::Part { pre, .. } => {
                        let at = with(|s| part::bits(s, &k.d, target)).map(|(v, _, lo, n)| val::get_bits(&x, k.d.vars[v as usize].w, lo, n));
                        (pre as usize == off, at)
                    }
                    _ => (true, None),
                };
                if !elem_ok {
                    continue;
                }
                let now = match &at {
                    Some(a) => Some(a.clone()),
                    None => obj_read(k, target).map(|r| r.0),
                };
                if now.is_some() && now == last {
                    continue;
                }
                with(|s| {
                    if let Some(c) = cb_of(s, id) {
                        s.cbs[c as usize].last = now;
                    }
                });
                fire_at(k, id, false, None, at);
                if k.finished {
                    return;
                }
            }
        }
    }
}

/// the active, inactive and NBA regions are empty: zero-delay timed
/// callbacks, then cbReadWriteSynch. Returns true if a callback ran.
pub fn read_write(k: &mut Kernel) -> bool {
    let _g = KGuard::new(k);
    let mut any = fire_timed(k);
    if !any {
        let ids = with(|s| std::mem::take(&mut s.rw));
        for id in &ids {
            fire(k, *id, true);
            if k.finished {
                break;
            }
        }
        any = !ids.is_empty();
    }
    dispatch_changes(k);
    any
}

/// postponed region: cbReadOnlySynch and cbAtEndOfSimTime
pub fn read_only(k: &mut Kernel) {
    let _g = KGuard::new(k);
    let ids = with(|s| {
        s.in_ro = true;
        std::mem::take(&mut s.ro)
    });
    for id in ids {
        fire(k, id, true);
    }
    with(|s| s.in_ro = false);
    dispatch_changes(k);
}

/// call a user system task / function registered with vpi_register_systf;
/// None if `name` is not one
pub fn call_systf(k: &mut Kernel, name: &str, args: &[SysArg], func_w: Option<u32>, scope: &str, loc: Loc) -> Option<Result<V, String>> {
    let ti = with(|s| s.systfs.iter().position(|t| t.name == name))? as u32;
    ensure_built(k);
    let key = (name.to_string(), scope.to_string(), loc.file, loc.line);
    let cid = with(|s| {
        if let Some(&c) = s.call_by_site.get(&key) {
            return c;
        }
        let c = s.calls.len() as u32;
        s.calls.push(Call { systf: ti, scope: scope.to_string(), loc, args: Rc::new(args.to_vec()), ret: None, func_w, userdata: std::ptr::null_mut(), compiled: false });
        s.call_by_site.insert(key, c);
        c
    });
    let (calltf, compiletf, ud, compiled) = with(|s| {
        let t = &s.systfs[ti as usize];
        let c = &mut s.calls[cid as usize];
        c.args = Rc::new(args.to_vec());
        let was = c.compiled;
        c.compiled = true;
        (t.calltf, t.compiletf, t.user_data, was)
    });
    let _g = KGuard::new(k);
    with(|s| s.cur_call.push(cid));
    flush_out(k);
    if !compiled {
        if let Some(f) = compiletf {
            unsafe { f(ud) };
        }
    }
    if let Some(f) = calltf {
        unsafe { f(ud) };
    }
    flush_c();
    with(|s| s.cur_call.pop());
    if with(|s| std::mem::take(&mut s.finish)) {
        k.finished = true;
    }
    let w = func_w.unwrap_or(32);
    let r = with(|s| s.calls[cid as usize].ret.take());
    Some(Ok(match r {
        Some(x) => val::ext(&x, w, w, false),
        None => V::zero(w),
    }))
}

// ------------------------------------------------------------------ lookup

fn lookup_name(s: &State, d: &Design, name: &str) -> Option<Obj> {
    let name = name.trim();
    if let Some(n) = part::alias(name) {
        return lookup_name(s, d, &n);
    }
    if let Some(&i) = s.scope_by_path.get(name) {
        return Some(Obj::Scope(i));
    }
    if let Some(&nv) = s.nv_by_name.get(name) {
        return Some(Obj::Var { nv, depth: 0, pre: 0 });
    }
    // parameter
    if let Some(c) = name.rfind('.') {
        if let Some(&sc) = s.scope_by_path.get(&name[..c]) {
            if let Some(pi) = s.scopes[sc as usize].params.iter().position(|p| p.name == name[c + 1..]) {
                return Some(Obj::Param { scope: sc, i: pi as u32 });
            }
        }
    }
    // trailing part select or index
    if let Some(o) = part::lookup(s, d, name) {
        return Some(o);
    }
    if name.ends_with(']') {
        let open = name.rfind('[')?;
        let idx: i64 = name[open + 1..name.len() - 1].trim().parse().ok()?;
        let base = lookup_name(s, d, &name[..open])?;
        return by_index(s, d, base, idx);
    }
    None
}

fn by_index(s: &State, d: &Design, o: Obj, idx: i64) -> Option<Obj> {
    let x = idx;
    match o {
        Obj::Var { nv, depth, pre } => {
            let var = &d.vars[s.nvars[nv as usize].var as usize];
            let dims = &var.udims;
            if (depth as usize) < dims.len() {
                let (l, r) = dims[depth as usize];
                if idx < l.min(r) || idx > l.max(r) {
                    return None;
                }
                let n = dim_size(l, r);
                Some(Obj::Var { nv, depth: depth + 1, pre: pre * n + (idx - l.min(r)) as u32 })
            } else {
                bit_pos(d, s.nvars[nv as usize].var, idx)?;
                if !is_vector(d, s.nvars[nv as usize].var) {
                    return None;
                }
                Some(Obj::Bit { nv, pre, idx })
            }
        }
        Obj::Prop { h, c, idx } if cls::field(d, c, idx).is_some_and(cls::is_array) => cls::by_index(kernel()?, h, c, idx, x).map(|i| Obj::PropElem { h, c, idx, i }),
        _ => None,
    }
}

fn children(s: &State, d: &Design, o: Option<Obj>, ty: i32) -> Option<Vec<Obj>> {
    let mut out = Vec::new();
    match o {
        None => match ty {
            vpiModule | vpiInstance => {
                for &t in &s.tops {
                    out.push(Obj::Scope(t));
                }
            }
            vpiUserSystf => {
                for i in 0..s.systfs.len() {
                    out.push(Obj::Systf(i as u32));
                }
            }
            _ => return None,
        },
        Some(Obj::Scope(i)) => {
            let sc = &s.scopes[i as usize];
            match ty {
                vpiModule => {
                    for &c in &sc.kids {
                        if s.scopes[c as usize].inst.is_some_and(|ii| !d.insts[ii].interface) {
                            out.push(Obj::Scope(c));
                        }
                    }
                }
                vpiInterface => {
                    for &c in &sc.kids {
                        if s.scopes[c as usize].inst.is_some_and(|ii| d.insts[ii].interface) {
                            out.push(Obj::Scope(c));
                        }
                    }
                }
                vpiInternalScope => {
                    for &c in &sc.kids {
                        out.push(Obj::Scope(c));
                    }
                }
                vpiProcess => out = stm::processes(d, &sc.path),
                vpiParameter => {
                    for k in 0..sc.params.len() {
                        out.push(Obj::Param { scope: i, i: k as u32 });
                    }
                }
                vpiTask | vpiFunction | vpiTaskFunc => {
                    for &c in &sc.kids {
                        if let Some(f) = s.scopes[c as usize].func {
                            let t = d.funcs[f as usize].is_task;
                            if ty == vpiTaskFunc || (ty == vpiTask) == t {
                                out.push(Obj::Scope(c));
                            }
                        }
                    }
                }
                vpiPort => {
                    if let Some(ii) = sc.inst {
                        for k in 0..d.insts[ii].ports.len() {
                            out.push(Obj::Port { scope: i, i: k as u32 });
                        }
                    }
                }
                _ => {
                    for &nv in &sc.vars {
                        let v = s.nvars[nv as usize].var;
                        let var = &d.vars[v as usize];
                        let t = nv_type(s, d, nv);
                        let arr = var.is_array();
                        let ok = match ty {
                            vpiNet => !arr && t == vpiNet,
                            vpiReg => !arr && t == vpiReg,
                            vpiNetArray => arr && var.is_net,
                            vpiRegArray | vpiMemory => arr && !var.is_net,
                            vpiVariables => !var.is_net && !arr && t != vpiNet && t != vpiNamedEvent,
                            _ => !arr && t == ty,
                        };
                        if ok {
                            out.push(Obj::Var { nv, depth: 0, pre: 0 });
                        }
                    }
                }
            }
        }
        Some(Obj::Var { nv, depth, pre }) => {
            let v = s.nvars[nv as usize].var;
            let var = &d.vars[v as usize];
            let dims = &var.udims;
            if ty == vpiRange {
                if (depth as usize) < dims.len() {
                    for k in depth as usize..dims.len() {
                        out.push(Obj::Range { nv, dim: k as u8 });
                    }
                } else if is_vector(d, v) {
                    out.push(Obj::Range { nv, dim: 255 });
                } else {
                    return None;
                }
            } else if (depth as usize) < dims.len() {
                if !matches!(ty, vpiReg | vpiNet | vpiMemoryWord | vpiVariables) && ty != var_type(d, v, true) {
                    return None;
                }
                let (l, r) = dims[depth as usize];
                let n = dim_size(l, r);
                for j in 0..n {
                    let idx = if l <= r { j } else { n - 1 - j };
                    out.push(Obj::Var { nv, depth: depth + 1, pre: pre * n + idx });
                }
            } else if matches!(ty, vpiBit | vpiNetBit | vpiRegBit) && is_vector(d, v) {
                let (l, r) = packed_range(d, v);
                let step = if l >= r { -1 } else { 1 };
                let mut i = l;
                loop {
                    out.push(Obj::Bit { nv, pre, idx: i });
                    if i == r {
                        break;
                    }
                    i += step;
                }
            } else {
                return None;
            }
        }
        // the properties of a class object, as variables (arrays included)
        Some(Obj::ClassObj { h, c }) if ty == vpiVariables || ty == vpiRegArray => {
            for (idx, f) in d.classes[c as usize].fields.iter().enumerate() {
                let t = cls::prop_type(f);
                if t != vpiUndefined && (ty == vpiVariables || t == ty) {
                    out.push(Obj::Prop { h, c, idx: idx as u32 });
                }
            }
        }
        // the elements of an array property
        Some(Obj::Prop { h, c, idx }) if cls::field(d, c, idx).is_some_and(|f| cls::is_array(f) && matches!(ty, vpiReg | vpiMemoryWord | vpiVariables) || ty == cls::elem_type(f)) => {
            out = cls::elems(kernel()?, h, c, idx);
        }
        Some(Obj::ClassObj { c, .. } | Obj::ClassDefn(c)) if ty == vpiMethods => out = cls::methods(d, c),
        Some(Obj::ClassObj { h, c }) if ty == vpiConstraint => out = cls::constraints(d, c, h),
        Some(Obj::ClassDefn(c)) if ty == vpiConstraint => out = cls::constraints(d, c, 0),
        Some(Obj::Stmt { s, o }) if ty == vpiStmt => out = stm::block_stmts(s, o)?,
        Some(Obj::Call(c)) if ty == vpiArgument => {
            let call = &s.calls[c as usize];
            for (i, a) in call.args.iter().enumerate() {
                out.push(match a {
                    SysArg::E(e) => {
                        let mut e = e;
                        while let EK::Ext(x) = &e.k {
                            if x.w == e.w {
                                e = x;
                            } else {
                                break;
                            }
                        }
                        match &e.k {
                            EK::Var(v) if s.nv_of_var.contains_key(v) => Obj::Var { nv: s.nv_of_var[v], depth: 0, pre: 0 },
                            _ => Obj::Arg { call: c, i: i as u32 },
                        }
                    }
                    SysArg::Arr(v) => match s.nv_of_var.get(v) {
                        Some(&nv) => Obj::Var { nv, depth: 0, pre: 0 },
                        None => continue,
                    },
                    SysArg::Scope(p) => match s.scope_by_path.get(p) {
                        Some(&sc) => Obj::Scope(sc),
                        None => continue,
                    },
                    SysArg::Empty => continue,
                });
            }
        }
        _ => return None,
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

// ------------------------------------------------------------------ the C API

#[no_mangle]
pub unsafe extern "C" fn vpi_register_cb(p: *mut SCbData) -> Handle {
    if p.is_null() {
        return std::ptr::null_mut();
    }
    let p = &*p;
    let target = get_obj(p.obj);
    let k = kernel();
    let tt = if p.time.is_null() { vpiSuppressTime } else { (*p.time).type_ };
    let vf = if p.value.is_null() { None } else { Some((*p.value).format) };
    let reason = p.reason;
    // callbacks that cannot be delivered are refused rather than accepted
    // and never called: statement callbacks need statement handles (which
    // are not exposed), errors are not reported through VPI, and the
    // simulator-specific reasons (>= 600) are not known
    if (reason == cbStmt && !matches!(target, Some(Obj::Stmt { .. }))) || reason == cbUnresolvedSystf || !(1..=31).contains(&reason) {
        let what = match reason {
            cbStmt => "cbStmt needs a statement handle",
            cbUnresolvedSystf => "cbUnresolvedSystf is not supported (an unknown system task is an elaboration error)",
            _ => "unknown or unsupported callback reason",
        };
        set_err(vpiError, format!("vpi_register_cb: {} ({})", what, reason));
        eprintln!("error: vpi_register_cb: {} ({})", what, reason);
        return std::ptr::null_mut();
    }
    if reason == cbError {
        return with(|s| {
            let id = new_cb(s, reason, p, target, tt, vf, None, None);
            let h = s.cbs[id as usize].handle;
            s.err_cbs.push(h);
            h as Handle
        });
    }
    // statement callbacks: before each run of the statement (38.36.2);
    // from now on the interpreter runs every process
    if let (cbStmt, Some(Obj::Stmt { s: st, .. })) = (reason, target) {
        let k = match k {
            Some(k) => k,
            None => {
                set_err(vpiError, "vpi_register_cb: cbStmt before the start of simulation".into());
                return std::ptr::null_mut();
            }
        };
        let (nodes, pcs) = stm::sites(k, st);
        if !k.vpi_stmt {
            k.vpi_stmt = true;
            k.jit_deopt_all();
        }
        return with(|s| {
            let id = new_cb(s, reason, p, target, tt, vf, None, None);
            let h = s.cbs[id as usize].handle;
            for n in nodes {
                s.stmt_cbs.entry(n).or_default().push(h);
            }
            for pc in pcs {
                s.op_cbs.entry(pc).or_default().push(h);
            }
            h as Handle
        });
    }
    let is_event = |o: Option<Obj>| -> bool {
        match (o, kernel()) {
            (Some(Obj::Var { nv, .. }), Some(k)) => k.d.vars[with(|s| s.nvars[nv as usize].var) as usize].kind == VKind::Event,
            _ => false,
        }
    };
    if (reason == cbValueChange && is_event(target)) || reason == cbForce || reason == cbRelease {
        let var = match target {
            Some(Obj::Var { nv, .. }) | Some(Obj::Bit { nv, .. }) | Some(Obj::Part { nv, .. }) => Some(with(|s| s.nvars[nv as usize].var)),
            None if reason != cbValueChange => None,
            _ => {
                set_err(vpiError, "vpi_register_cb: cbForce / cbRelease need a variable, net or NULL".into());
                return std::ptr::null_mut();
            }
        };
        return with(|s| {
            let id = new_cb(s, reason, p, target, tt, vf, None, None);
            let h = s.cbs[id as usize].handle;
            s.cbs[id as usize].var = var;
            if reason == cbValueChange {
                s.ev_cbs.push(h);
            } else {
                s.force_cbs.push(h);
            }
            h as Handle
        });
    }
    if reason == cbValueChange {
        let var = match target {
            Some(Obj::Var { nv, .. }) | Some(Obj::Bit { nv, .. }) | Some(Obj::Part { nv, .. }) => with(|s| s.nvars[nv as usize].var),
            _ => {
                set_err(vpiError, "vpi_register_cb: cbValueChange needs a variable or net".into());
                return std::ptr::null_mut();
            }
        };
        let k = match k {
            Some(k) => k,
            None => {
                set_err(vpiError, "vpi_register_cb: cbValueChange before the start of simulation".into());
                return std::ptr::null_mut();
            }
        };
        let last = obj_read(k, target.unwrap()).map(|r| r.0);
        if k.vpi_watch.len() < k.d.vars.len() {
            k.vpi_watch.resize(k.d.vars.len(), 0);
        }
        k.vpi_watch[var as usize] += 1;
        // compiled code reports writes of variables with bit 0 set; code
        // that may change it more than once in a run is interpreted
        if let Some(f) = k.jit_flags.get_mut(var as usize) {
            *f |= 1;
        }
        if k.jit_on {
            k.jit_deopt_glitch(var);
        }
        return with(|s| {
            let id = new_cb(s, reason, p, target, tt, vf, Some(var), last);
            let h = s.cbs[id as usize].handle;
            s.watch.entry(var).or_default().push(h);
            s.cbs[id as usize].handle as Handle
        });
    }
    let now = k.as_ref().map(|k| k.time).unwrap_or(0);
    let delay = match &k {
        Some(k) if !p.time.is_null() && tt != vpiSuppressTime => delay_ticks(&k.d, target, p.time),
        _ => 0,
    };
    with(|s| {
        let cid = new_cb(s, reason, p, target, tt, vf, None, None);
        let id = s.cbs[cid as usize].handle;
        match reason {
            cbAfterDelay => s.timed.entry(now + delay).or_default().push(id),
            cbAtStartOfSimTime => {
                // absolute time
                let at = if p.time.is_null() { now } else { ((*p.time).high as u64) << 32 | (*p.time).low as u64 };
                s.timed.entry(at.max(now)).or_default().push(id)
            }
            cbReadWriteSynch | cbNBASynch => {
                if delay > 0 {
                    s.timed.entry(now + delay).or_default().push(id)
                } else {
                    s.rw.push(id)
                }
            }
            cbReadOnlySynch | cbAtEndOfSimTime => {
                if delay > 0 {
                    s.timed.entry(now + delay).or_default().push(id)
                } else {
                    s.ro.push(id)
                }
            }
            cbNextSimTime => s.next_sim.push(id),
            cbEndOfCompile | cbStartOfSimulation | cbEndOfSimulation => s.once.entry(reason).or_default().push(id),
            _ => {
                // accepted, never called
            }
        }
        id as Handle
    })
}

#[allow(clippy::too_many_arguments)]
fn new_cb(s: &mut State, reason: i32, p: &SCbData, target: Option<Obj>, tt: i32, vf: Option<i32>, var: Option<VarId>, last: Option<V>) -> u32 {
    let cb = Cb { reason, rtn: p.cb_rtn, obj: p.obj, target, user_data: p.user_data, time_type: tt, value_format: vf, alive: true, handle: 0, last, var };
    let id = match s.free_cbs.pop() {
        Some(i) => {
            s.cbs[i as usize] = cb;
            i
        }
        None => {
            s.cbs.push(cb);
            (s.cbs.len() - 1) as u32
        }
    };
    let h = alloc(s, Ent::Cb(id));
    s.cbs[id as usize].handle = h;
    id
}

#[no_mangle]
pub unsafe extern "C" fn vpi_remove_cb(h: Handle) -> i32 {
    let r = with(|s| {
        let slot = slot_of(s, h)?;
        let id = match s.ents[slot].1 {
            Ent::Cb(id) => id,
            _ => return None,
        };
        let c = &mut s.cbs[id as usize];
        if !c.alive {
            return None;
        }
        c.alive = false;
        let counted = c.reason == cbValueChange && !s.ev_cbs.contains(&(h as u64));
        let var = if counted { c.var } else { None };
        s.ev_cbs.retain(|x| *x != h as u64);
        s.force_cbs.retain(|x| *x != h as u64);
        s.err_cbs.retain(|x| *x != h as u64);
        if c.reason == cbStmt {
            for m in [&mut s.stmt_cbs, &mut s.op_cbs] {
                m.values_mut().for_each(|l| l.retain(|x| *x != h as u64));
                m.retain(|_, l| !l.is_empty());
            }
            if s.stmt_cbs.is_empty() && s.op_cbs.is_empty() {
                if let Some(k) = kernel() {
                    k.vpi_stmt = false;
                }
            }
        }
        if let Some(v) = var {
            if let Some(l) = s.watch.get_mut(&v) {
                l.retain(|x| *x != h as u64);
            }
        }
        release(s, h as u64);
        s.free_cbs.push(id);
        Some(var)
    });
    match r {
        Some(var) => {
            if let (Some(v), Some(k)) = (var, kernel()) {
                if let Some(w) = k.vpi_watch.get_mut(v as usize) {
                    *w = w.saturating_sub(1);
                }
            }
            1
        }
        None => 0,
    }
}

#[no_mangle]
pub unsafe extern "C" fn vpi_get_cb_info(h: Handle, p: *mut SCbData) {
    if p.is_null() {
        return;
    }
    with(|s| {
        if let Some(slot) = slot_of(s, h) {
            if let Ent::Cb(id) = s.ents[slot].1 {
                let c = &s.cbs[id as usize];
                (*p).reason = c.reason;
                (*p).cb_rtn = c.rtn;
                (*p).obj = c.obj;
                (*p).user_data = c.user_data;
            }
        }
    });
}

#[no_mangle]
pub unsafe extern "C" fn vpi_register_systf(p: *mut SVpiSystfData) -> Handle {
    if p.is_null() || (*p).tfname.is_null() {
        return std::ptr::null_mut();
    }
    let p = &*p;
    let name = CStr::from_ptr(p.tfname).to_string_lossy().into_owned();
    with(|s| {
        s.systfs.push(Systf { kind: p.type_, functype: p.sysfunctype, name, calltf: p.calltf, compiletf: p.compiletf, sizetf: p.sizetf, user_data: p.user_data });
        // calls of user system tasks reach the kernel only when VPI is on
        s.loaded = true;
        let i = (s.systfs.len() - 1) as u32;
        obj_handle(s, Obj::Systf(i)) as Handle
    })
}

#[no_mangle]
pub unsafe extern "C" fn vpi_get_systf_info(h: Handle, p: *mut SVpiSystfData) {
    if p.is_null() {
        return;
    }
    with(|s| {
        let i = match h_obj(s, h) {
            Some(Obj::Systf(i)) => i,
            Some(Obj::Call(c)) => s.calls[c as usize].systf,
            _ => return,
        };
        let t = &s.systfs[i as usize];
        let name = t.name.clone();
        (*p).type_ = t.kind;
        (*p).sysfunctype = t.functype;
        (*p).calltf = t.calltf;
        (*p).compiletf = t.compiletf;
        (*p).sizetf = t.sizetf;
        (*p).user_data = t.user_data;
        (*p).tfname = cstr(s, &name);
    });
}

#[no_mangle]
pub unsafe extern "C" fn vpi_handle(ty: i32, r: Handle) -> Handle {
    let k = kernel();
    if let Some(k) = &k {
        ensure_built(k);
    }
    let o = get_obj(r);
    let res = with(|s| -> Option<Obj> {
        if r.is_null() {
            return match ty {
                vpiSysTfCall => s.cur_call.last().map(|c| Obj::Call(*c)),
                _ => None,
            };
        }
        let d = &kernel()?.d;
        let o = o?;
        match (ty, o) {
            (vpiScope, Obj::Scope(i)) => s.scopes[i as usize].parent.map(Obj::Scope),
            (vpiScope, Obj::Call(c)) => s.scope_by_path.get(&s.calls[c as usize].scope).map(|x| Obj::Scope(*x)),
            (vpiScope | vpiModule, Obj::Var { nv, .. } | Obj::Bit { nv, .. } | Obj::Part { nv, .. }) if ty == vpiScope => Some(Obj::Scope(s.nvars[nv as usize].scope)),
            (vpiScope, Obj::Param { scope, .. }) => Some(Obj::Scope(scope)),
            // class objects (IEEE 1800-2017 37.29): the object a class variable
            // or class-typed property refers to, and its class definition
            (vpiClassObj, Obj::Var { nv, depth, pre }) => {
                let v = s.nvars[nv as usize].var;
                if d.var_decls.get(v as usize).map(|x| x.kind) != Some(DeclKind::Class) || depth as usize != d.vars[v as usize].udims.len() {
                    return None;
                }
                let k = kernel()?;
                let h = k.get(v, pre as usize).lo();
                match k.heap().get(h) {
                    Some(crate::heap::Obj::Class(c, ..)) => Some(Obj::ClassObj { h, c: *c }),
                    _ => None,
                }
            }
            (vpiClassObj, Obj::Prop { h, c, idx }) => {
                let f = d.classes[c as usize].fields.get(idx as usize)?;
                f.cls?;
                let k = kernel()?;
                let x = match k.heap().get(h) {
                    Some(crate::heap::Obj::Class(cc, fl, _)) if *cc == c => fl.get(idx as usize)?.lo(),
                    _ => return None,
                };
                match k.heap().get(x) {
                    Some(crate::heap::Obj::Class(c2, ..)) => Some(Obj::ClassObj { h: x, c: *c2 }),
                    _ => None,
                }
            }
            (vpiClassDefn, Obj::ClassObj { c, .. }) => Some(Obj::ClassDefn(c)),
            (vpiClassDefn, Obj::Var { nv, .. }) => {
                let v = s.nvars[nv as usize].var;
                d.var_decls.get(v as usize).and_then(|x| x.cls).map(Obj::ClassDefn)
            }
            (vpiParent, Obj::Prop { h, c, .. }) => Some(Obj::ClassObj { h, c }),
            (vpiParent, Obj::PropElem { h, c, idx, .. }) => Some(Obj::Prop { h, c, idx }),
            (vpiClassObj, Obj::PropElem { h, c, idx, i }) => cls::elem_obj(kernel()?, h, c, idx, i),
            (vpiClassDefn | vpiParent, Obj::Method { c, .. } | Obj::Cons { c, h: 0, .. }) => Some(Obj::ClassDefn(c)),
            (vpiParent, Obj::Cons { c, h, .. }) => Some(Obj::ClassObj { h, c }),
            // processes and statements
            (vpiStmt, Obj::Proc(p)) => Some(stm::top(d, p)),
            (vpiStmt, Obj::Scope(i)) => s.scopes[i as usize].func.map(|f| stm::top(d, OWN_FUNC | f)),
            (vpiStmt | vpiElseStmt, Obj::Stmt { s: st, o }) => stm::sub_stmt(st, o, ty),
            (vpiParent, Obj::Stmt { s: st, o }) => stm::parent(d, st, o).or(if o & OWN_FUNC == 0 { Some(Obj::Proc(o)) } else { None }),
            (vpiScope | vpiModule, Obj::Proc(p) | Obj::Stmt { o: p, .. }) if p & OWN_FUNC == 0 => {
                let mut sc = s.scope_by_path.get(stm::proc_scope(d, p)).copied();
                while let Some(i) = sc {
                    if ty == vpiScope || s.scopes[i as usize].inst.is_some() {
                        break;
                    }
                    sc = s.scopes[i as usize].parent;
                }
                sc.map(Obj::Scope)
            }
            (vpiClassDefn, Obj::Cons { c, .. }) => Some(Obj::ClassDefn(c)),
            (vpiModule, _) => {
                let mut sc = match o {
                    Obj::Scope(i) => Some(i),
                    Obj::Var { nv, .. } | Obj::Bit { nv, .. } | Obj::Part { nv, .. } => Some(s.nvars[nv as usize].scope),
                    Obj::Param { scope, .. } | Obj::Port { scope, .. } => Some(scope),
                    Obj::Call(c) => s.scope_by_path.get(&s.calls[c as usize].scope).copied(),
                    _ => None,
                };
                while let Some(i) = sc {
                    if s.scopes[i as usize].inst.is_some() {
                        return Some(Obj::Scope(i));
                    }
                    sc = s.scopes[i as usize].parent;
                }
                None
            }
            (vpiParent, Obj::Var { nv, depth, pre }) if depth > 0 => {
                let v = s.nvars[nv as usize].var;
                let (l, r) = d.vars[v as usize].udims[depth as usize - 1];
                Some(Obj::Var { nv, depth: depth - 1, pre: pre / dim_size(l, r) })
            }
            (vpiParent, Obj::Bit { nv, pre, .. }) => {
                let v = s.nvars[nv as usize].var;
                Some(Obj::Var { nv, depth: d.vars[v as usize].udims.len() as u8, pre })
            }
            (vpiParent, Obj::Part { nv, pre, .. }) => Some(part::parent(s, d, nv, pre)),
            (vpiLeftRange, Obj::Part { l, .. }) => Some(Obj::Int(l)),
            (vpiRightRange, Obj::Part { r, .. }) => Some(Obj::Int(r)),
            (vpiLeftRange | vpiRightRange, Obj::Var { nv, depth, .. }) | (vpiLeftRange | vpiRightRange, Obj::Range { nv, dim: depth }) => {
                let v = s.nvars[nv as usize].var;
                let dims = &d.vars[v as usize].udims;
                let (l, r) = if depth != 255 && (depth as usize) < dims.len() {
                    dims[depth as usize]
                } else if is_vector(d, v) || matches!(o, Obj::Range { .. }) {
                    packed_range(d, v)
                } else {
                    let w = d.vars[v as usize].w as i64;
                    (w - 1, 0)
                };
                Some(Obj::Int(if ty == vpiLeftRange { l } else { r }))
            }
            (vpiLeftRange | vpiRightRange, Obj::Param { scope, i }) => {
                let p = &s.scopes[scope as usize].params[i as usize];
                Some(Obj::Int(if ty == vpiLeftRange { p.w as i64 - 1 } else { 0 }))
            }
            (vpiIndex, Obj::Var { nv, depth, pre }) if depth > 0 => {
                let v = s.nvars[nv as usize].var;
                let ix = indices(&d.vars[v as usize].udims, depth as usize, pre);
                Some(Obj::Int(*ix.last()?))
            }
            (vpiIndex, Obj::Bit { idx, .. }) => Some(Obj::Int(idx)),
            (vpiUserSystf, Obj::Call(c)) => Some(Obj::Systf(s.calls[c as usize].systf)),
            (vpiLowConn, Obj::Port { scope, i }) => {
                let sc = &s.scopes[scope as usize];
                let pn = &d.insts[sc.inst?].ports.get(i as usize)?.0;
                s.nv_by_name.get(&format!("{}.{}", sc.path, pn)).map(|&nv| Obj::Var { nv, depth: 0, pre: 0 })
            }
            (vpiHighConn, Obj::Port { scope, i }) => {
                // the variable of the parent the port is bound to
                let sc = &s.scopes[scope as usize];
                let pn = &d.insts[sc.inst?].ports.get(i as usize)?.0;
                let nv = *s.nv_by_name.get(&format!("{}.{}", sc.path, pn))?;
                let pv = *s.nv_of_var.get(&s.nvars[nv as usize].var)?;
                if s.nvars[pv as usize].scope != scope {
                    Some(Obj::Var { nv: pv, depth: 0, pre: 0 })
                } else {
                    None
                }
            }
            (vpiParent | vpiScope, Obj::Port { scope, .. }) => Some(Obj::Scope(scope)),
            _ => None,
        }
    });
    match res {
        Some(o) => handle_of(o),
        None => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn vpi_handle_by_name(name: *mut c_char, scope: Handle) -> Handle {
    if name.is_null() {
        return std::ptr::null_mut();
    }
    let k = match kernel() {
        Some(k) => k,
        None => return std::ptr::null_mut(),
    };
    ensure_built(k);
    let n = CStr::from_ptr(name).to_string_lossy().into_owned();
    let sc = get_obj(scope);
    let d = k.d.clone();
    let r = with(|s| {
        if let Some(Obj::Scope(i)) = sc {
            let full = format!("{}.{}", s.scopes[i as usize].path, n);
            if let Some(o) = lookup_name(s, &d, &full) {
                return Some(o);
            }
        }
        lookup_name(s, &d, &n)
    });
    match r {
        Some(o) => handle_of(o),
        None => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn vpi_handle_by_index(obj: Handle, idx: i32) -> Handle {
    let k = match kernel() {
        Some(k) => k,
        None => return std::ptr::null_mut(),
    };
    let d = k.d.clone();
    let r = with(|s| by_index(s, &d, h_obj(s, obj)?, idx as i64));
    match r {
        Some(o) => handle_of(o),
        None => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn vpi_handle_by_multi_index(obj: Handle, n: i32, idx: *mut i32) -> Handle {
    let mut h = obj;
    for i in 0..n.max(0) as usize {
        h = vpi_handle_by_index(h, *idx.add(i));
        if h.is_null() {
            break;
        }
    }
    h
}

#[no_mangle]
pub unsafe extern "C" fn vpi_iterate(ty: i32, r: Handle) -> Handle {
    let k = kernel();
    let d = match &k {
        Some(k) => {
            ensure_built(k);
            Some(k.d.clone())
        }
        None => None,
    };
    let o = get_obj(r);
    if !r.is_null() && o.is_none() {
        return std::ptr::null_mut();
    }
    with(|s| {
        let items = match &d {
            Some(d) => children(s, d, o, ty),
            None if r.is_null() && ty == vpiUserSystf => Some((0..s.systfs.len() as u32).map(Obj::Systf).collect()),
            None => None,
        };
        match items {
            Some(v) => {
                let hs: Vec<u64> = v.into_iter().map(|o| obj_handle(s, o)).collect();
                alloc(s, Ent::Iter { items: hs, pos: 0 }) as Handle
            }
            None => std::ptr::null_mut(),
        }
    })
}

#[no_mangle]
pub unsafe extern "C" fn vpi_scan(it: Handle) -> Handle {
    with(|s| {
        let slot = match slot_of(s, it) {
            Some(x) => x,
            None => return std::ptr::null_mut(),
        };
        let next = match &mut s.ents[slot].1 {
            Ent::Iter { items, pos } => {
                let r = items.get(*pos).copied();
                *pos += 1;
                r
            }
            _ => return std::ptr::null_mut(),
        };
        match next {
            Some(h) => h as Handle,
            None => {
                // an exhausted iterator is freed
                release(s, it as u64);
                std::ptr::null_mut()
            }
        }
    })
}

#[no_mangle]
pub unsafe extern "C" fn vpi_free_object(h: Handle) -> i32 {
    with(|s| match slot_of(s, h) {
        Some(slot) => {
            if let Ent::Iter { .. } = s.ents[slot].1 {
                release(s, h as u64);
            }
            1
        }
        None => 0,
    })
}

#[no_mangle]
pub unsafe extern "C" fn vpi_release_handle(h: Handle) -> i32 {
    vpi_free_object(h)
}

#[no_mangle]
pub unsafe extern "C" fn vpi_compare_objects(a: Handle, b: Handle) -> i32 {
    with(|s| match (h_obj(s, a), h_obj(s, b)) {
        (Some(x), Some(y)) => (x == y) as i32,
        _ => (a == b) as i32,
    })
}

#[no_mangle]
pub unsafe extern "C" fn vpi_get(prop: i32, h: Handle) -> i32 {
    let k = kernel();
    if h.is_null() {
        return match (prop, &k) {
            (vpiTimePrecision | vpiTimeUnit, Some(k)) => k.d.precision,
            _ => vpiUndefined,
        };
    }
    // non-object handles
    let kind = with(|s| slot_of(s, h).map(|i| match s.ents[i].1 {
        Ent::Iter { .. } => 1,
        Ent::Cb(_) => 2,
        _ => 0,
    }));
    match (kind, prop) {
        (Some(1), vpiType) => return vpiIterator,
        (Some(2), vpiType) => return vpiCallback,
        (Some(1 | 2), _) | (None, _) => return vpiUndefined,
        _ => {}
    }
    let o = match get_obj(h) {
        Some(o) => o,
        None => return vpiUndefined,
    };
    if let Obj::Systf(i) = o {
        return with(|s| match prop {
            vpiType => vpiUserSystf,
            vpiFuncType => s.systfs[i as usize].functype,
            _ => vpiUndefined,
        });
    }
    let k = match k {
        Some(k) => k,
        None => return vpiUndefined,
    };
    let d = k.d.clone();
    with(|s| {
        let var_of = |o: Obj| -> Option<VarId> {
            match o {
                Obj::Var { nv, .. } | Obj::Bit { nv, .. } | Obj::Part { nv, .. } | Obj::Range { nv, .. } => Some(s.nvars[nv as usize].var),
                _ => None,
            }
        };
        match prop {
            vpiType => obj_type(s, &d, o),
            vpiSize => match o {
                Obj::Var { nv, depth, .. } => {
                    let var = &d.vars[s.nvars[nv as usize].var as usize];
                    if (depth as usize) < var.udims.len() {
                        var.udims[depth as usize..].iter().map(|(l, r)| dim_size(*l, *r)).product::<u32>() as i32
                    } else if var.kind == VKind::Str {
                        let x = k.get(s.nvars[nv as usize].var, 0);
                        val::to_str(var.w, &x).len() as i32
                    } else {
                        var.w as i32
                    }
                }
                Obj::Bit { .. } => 1,
                Obj::Part { .. } => part::bits(s, &d, o).map_or(vpiUndefined, |b| b.3 as i32),
                Obj::Param { scope, i } => s.scopes[scope as usize].params[i as usize].w as i32,
                Obj::Range { nv, dim } => {
                    let v = s.nvars[nv as usize].var;
                    let (l, r) = if dim == 255 { packed_range(&d, v) } else { d.vars[v as usize].udims[dim as usize] };
                    dim_size(l, r) as i32
                }
                Obj::Int(_) => 32,
                Obj::Call(c) => s.calls[c as usize].func_w.unwrap_or(0) as i32,
                Obj::Arg { call, i } => match s.calls[call as usize].args.get(i as usize) {
                    Some(SysArg::E(e)) => e.w as i32,
                    _ => vpiUndefined,
                },
                Obj::Port { scope, i } => port_var(s, &d, scope, i).map(|v| d.vars[v as usize].w as i32).unwrap_or(vpiUndefined),
                Obj::Prop { h, c, idx } => match d.classes[c as usize].fields.get(idx as usize) {
                    Some(f) if cls::is_array(f) => cls::len(k, h, c, idx).map_or(vpiUndefined, |n| n as i32),
                    Some(f) if f.kind == VKind::Str => obj_read(k, o).map(|r| val::to_str(r.1, &r.0).len() as i32).unwrap_or(0),
                    Some(f) => f.w as i32,
                    None => vpiUndefined,
                },
                Obj::PropElem { .. } => match obj_read(k, o) {
                    Some((x, w, _, _, true)) => val::to_str(w, &x).len() as i32,
                    Some((_, w, ..)) => w as i32,
                    None => vpiUndefined,
                },
                Obj::Scope(_) | Obj::Systf(_) | Obj::ClassObj { .. } | Obj::ClassDefn(_) | Obj::Method { .. } | Obj::Cons { .. } | Obj::Proc(_) | Obj::Stmt { .. } => vpiUndefined,
            },
            vpiVector | vpiScalar if matches!(o, Obj::Port { .. }) => match o {
                Obj::Port { scope, i } => match port_var(s, &d, scope, i) {
                    Some(v) => ((d.vars[v as usize].w > 1 || is_vector(&d, v)) == (prop == vpiVector)) as i32,
                    None => vpiUndefined,
                },
                _ => vpiUndefined,
            },
            vpiPortIndex => match o {
                Obj::Port { i, .. } => i as i32,
                _ => vpiUndefined,
            },
            vpiVector => match o {
                Obj::Var { nv, depth, .. } => {
                    let v = s.nvars[nv as usize].var;
                    ((depth as usize) >= d.vars[v as usize].udims.len() && is_vector(&d, v)) as i32
                }
                Obj::Param { scope, i } => (s.scopes[scope as usize].params[i as usize].w > 1) as i32,
                Obj::Part { .. } => 1,
                _ => 0,
            },
            vpiScalar => match o {
                Obj::Var { nv, depth, .. } => {
                    let v = s.nvars[nv as usize].var;
                    ((depth as usize) >= d.vars[v as usize].udims.len() && d.vars[v as usize].w == 1 && d.vars[v as usize].kind == VKind::Logic) as i32
                }
                Obj::Bit { .. } => 1,
                _ => 0,
            },
            vpiSigned => match o {
                Obj::Var { .. } => var_of(o).map(|v| d.vars[v as usize].signed as i32).unwrap_or(0),
                Obj::Prop { c, idx, .. } => cls::field(&d, c, idx).map_or(0, |f| (f.s && !cls::is_array(f) && f.kind == VKind::Logic) as i32),
                Obj::PropElem { .. } => obj_read(k, o).map_or(0, |r| (r.2 && !r.3 && !r.4) as i32),
                Obj::Param { scope, i } => s.scopes[scope as usize].params[i as usize].signed as i32,
                Obj::Int(_) => 1,
                Obj::Arg { call, i } => match s.calls[call as usize].args.get(i as usize) {
                    Some(SysArg::E(e)) => e.s as i32,
                    _ => 0,
                },
                _ => 0,
            },
            vpiArray if matches!(o, Obj::Prop { .. }) => match o {
                Obj::Prop { c, idx, .. } => cls::field(&d, c, idx).map_or(0, |f| cls::is_array(f) as i32),
                _ => 0,
            },
            vpiArrayType if matches!(o, Obj::Prop { .. }) => match o {
                Obj::Prop { c, idx, .. } => cls::field(&d, c, idx).filter(|f| cls::is_array(f)).map_or(vpiUndefined, cls::array_type),
                _ => vpiUndefined,
            },
            vpiRandType => match o {
                Obj::Prop { c, idx, .. } => cls::field(&d, c, idx).map_or(vpiUndefined, cls::rand_type),
                _ => vpiUndefined,
            },
            vpiIsRandomized => match o {
                Obj::Prop { h, c, idx } => cls::is_randomized(k, h, c, idx),
                _ => vpiUndefined,
            },
            vpiIsConstraintEnabled => match o {
                Obj::Cons { h, c, i } if h != 0 => cls::cons_enabled(k, h, c, i),
                Obj::Cons { .. } => 1,
                _ => vpiUndefined,
            },
            vpiVirtual => match o {
                Obj::Method { c, f } => cls::is_virtual(&d, c, f) as i32,
                _ => vpiUndefined,
            },
            vpiAutomatic if matches!(o, Obj::Method { .. }) => match o {
                Obj::Method { f, .. } => d.funcs[f as usize].automatic as i32,
                _ => 0,
            },
            vpiArray | vpiIsMemory => match o {
                Obj::Var { depth, .. } => {
                    let v = var_of(o).unwrap();
                    ((depth as usize) < d.vars[v as usize].udims.len() || (prop == vpiArray && d.vars[v as usize].is_array())) as i32
                }
                _ => 0,
            },
            vpiMultiArray => var_of(o).map(|v| (d.vars[v as usize].udims.len() > 1) as i32).unwrap_or(0),
            vpiArrayType => match o {
                Obj::Var { depth, .. } if (depth as usize) < d.vars[var_of(o).unwrap() as usize].udims.len() => 1,
                _ => vpiUndefined,
            },
            vpiPacked => var_of(o).map(|v| matches!(d.var_decls.get(v as usize).map(|x| x.kind), Some(DeclKind::Struct)) as i32).unwrap_or(0),
            vpiTimeUnit => match o {
                Obj::Scope(i) => scope_unit(&d, &s.scopes[i as usize].path),
                _ => d.precision,
            },
            vpiTimePrecision => d.precision,
            vpiTopModule => match o {
                Obj::Scope(i) => s.scopes[i as usize].parent.is_none() as i32,
                _ => 0,
            },
            vpiCellInstance | vpiProtected | vpiAutomatic => 0,
            vpiConstType => match o {
                Obj::Param { scope, i } => match Some(&s.scopes[scope as usize].params[i as usize]) {
                    Some(p) => {
                        if p.real {
                            vpiRealConst
                        } else if p.string {
                            vpiStringConst
                        } else if p.val.has_xz() || !p.signed {
                            vpiBinaryConst
                        } else {
                            vpiDecConst
                        }
                    }
                    None => vpiUndefined,
                },
                Obj::Int(_) => vpiDecConst,
                Obj::Arg { call, i } => match s.calls[call as usize].args.get(i as usize) {
                    Some(SysArg::E(e)) if e.st => vpiStringConst,
                    Some(SysArg::E(e)) if e.real => vpiRealConst,
                    Some(SysArg::E(e)) if e.s => vpiDecConst,
                    _ => vpiBinaryConst,
                },
                _ => vpiUndefined,
            },
            vpiLocalParam => match o {
                Obj::Param { scope, i } => s.scopes[scope as usize].params[i as usize].local as i32,
                _ => 0,
            },
            vpiDirection => match o {
                Obj::Port { scope, i } => match s.scopes[scope as usize].inst.and_then(|ii| d.insts[ii].ports.get(i as usize)).map(|p| p.1) {
                    Some("input") => vpiInput,
                    Some("output") => vpiOutput,
                    Some("inout") => vpiInout,
                    _ => vpiNoDirection,
                },
                Obj::Var { nv, .. } => match s.nvars[nv as usize].dir {
                    Some("input") => vpiInput,
                    Some("output") => vpiOutput,
                    Some("inout") => vpiInout,
                    _ => vpiNoDirection,
                },
                _ => vpiUndefined,
            },
            vpiNetType => match var_of(o) {
                Some(v) if d.vars[v as usize].is_net => vpiWire,
                _ => vpiUndefined,
            },
            vpiAlwaysType => match o {
                Obj::Proc(p) => stm::always_type(&d, p),
                _ => vpiUndefined,
            },
            vpiBlocking => match o {
                Obj::Stmt { s: st, .. } => stm::blocking(st),
                _ => vpiUndefined,
            },
            vpiLineNo => match o {
                Obj::Proc(p) => d.procs[p as usize].loc.line as i32,
                Obj::Stmt { s: st, o: p } => stm::stmt_loc(&d, st, p).line as i32,
                Obj::Var { .. } | Obj::Bit { .. } => var_of(o).map(|v| d.vars[v as usize].loc.line as i32).unwrap_or(0),
                Obj::Scope(i) => s.scopes[i as usize].inst.map(|ii| d.insts[ii].loc.line as i32).unwrap_or(0),
                Obj::Call(c) => s.calls[c as usize].loc.line as i32,
                _ => 0,
            },
            vpiDefLineNo => match o {
                Obj::Scope(i) => s.scopes[i as usize].inst.map(|ii| d.insts[ii].loc.line as i32).unwrap_or(0),
                _ => 0,
            },
            vpiFuncType => match o {
                Obj::Call(c) => s.systfs[s.calls[c as usize].systf as usize].functype,
                Obj::Scope(_) | Obj::Method { .. } => match (match o {
                    Obj::Scope(sc) => s.scopes[sc as usize].func,
                    Obj::Method { f, .. } => Some(f),
                    _ => None,
                })
                .map(|f| &d.funcs[f as usize])
                {
                    Some(f) if !f.is_task => match f.ret.map(|r| &d.vars[r as usize]) {
                        Some(r) if r.kind == VKind::Real => vpiRealFunc,
                        Some(_) if matches!(d.var_decls.get(f.ret.unwrap() as usize).map(|x| x.kind), Some(DeclKind::Integer | DeclKind::Int)) => vpiIntFunc,
                        Some(_) if matches!(d.var_decls.get(f.ret.unwrap() as usize).map(|x| x.kind), Some(DeclKind::Time)) => vpiTimeFunc,
                        Some(r) if r.signed => vpiSizedSignedFunc,
                        _ => vpiSizedFunc,
                    },
                    _ => vpiUndefined,
                },
                _ => vpiUndefined,
            },
            _ => vpiUndefined,
        }
    })
}

#[no_mangle]
pub unsafe extern "C" fn vpi_get64(prop: i32, h: Handle) -> i64 {
    vpi_get(prop, h) as i64
}

#[no_mangle]
pub unsafe extern "C" fn vpi_get_str(prop: i32, h: Handle) -> *mut c_char {
    let k = kernel();
    let o = match get_obj(h) {
        Some(o) => o,
        None => return std::ptr::null_mut(),
    };
    if let Obj::Systf(i) = o {
        return with(|s| {
            let n = s.systfs[i as usize].name.clone();
            match prop {
                vpiName | vpiFullName => cstr(s, &n),
                vpiType => cstr(s, "vpiUserSystf"),
                _ => std::ptr::null_mut(),
            }
        });
    }
    let k = match k {
        Some(k) => k,
        None => return std::ptr::null_mut(),
    };
    let d = k.d.clone();
    with(|s| {
        let r: Option<String> = match prop {
            vpiName => obj_name(s, &d, o, false),
            vpiFullName => obj_name(s, &d, o, true),
            vpiType => Some(type_name(obj_type(s, &d, o)).to_string()),
            vpiDefName => match o {
                Obj::Scope(i) => s.scopes[i as usize].inst.map(|ii| d.insts[ii].def.clone()),
                _ => None,
            },
            vpiFile | vpiDefFile => {
                let loc = match o {
                    Obj::Scope(i) => s.scopes[i as usize].inst.map(|ii| d.insts[ii].loc),
                    Obj::Var { nv, .. } | Obj::Bit { nv, .. } | Obj::Part { nv, .. } => Some(d.vars[s.nvars[nv as usize].var as usize].loc),
                    Obj::Call(c) => Some(s.calls[c as usize].loc),
                    Obj::Port { scope, .. } => s.scopes[scope as usize].inst.map(|ii| d.insts[ii].loc),
                    Obj::Proc(p) => Some(d.procs[p as usize].loc),
                    Obj::Stmt { s: st, o: p } => Some(stm::stmt_loc(&d, st, p)),
                    _ => None,
                };
                loc.and_then(|l| d.files.get(l.file as usize).cloned())
            }
            _ => None,
        };
        match r {
            Some(x) => cstr(s, &x),
            None => std::ptr::null_mut(),
        }
    })
}

#[no_mangle]
pub unsafe extern "C" fn vpi_get_value(h: Handle, p: *mut SVpiValue) {
    if p.is_null() {
        return;
    }
    let (o, k) = match (get_obj(h), kernel()) {
        (Some(o), Some(k)) => (o, k),
        _ => {
            set_err(vpiError, "vpi_get_value: bad handle".into());
            return;
        }
    };
    get_value(k, o, &mut *p);
}

#[no_mangle]
pub unsafe extern "C" fn vpi_put_value(h: Handle, p: *mut SVpiValue, t: *mut SVpiTime, flags: i32) -> Handle {
    if p.is_null() {
        return std::ptr::null_mut();
    }
    let (o, k) = match (get_obj(h), kernel()) {
        (Some(o), Some(k)) => (o, k),
        _ => {
            set_err(vpiError, "vpi_put_value: bad handle".into());
            return std::ptr::null_mut();
        }
    };
    let flag = flags & 0xfff;
    // the return value of a user system function
    if let Obj::Call(c) = o {
        let (w, real) = with(|s| {
            let call = &s.calls[c as usize];
            (call.func_w.unwrap_or(32), s.systfs[call.systf as usize].functype == vpiRealFunc)
        });
        if let Some(x) = from_value(&*p, w, false, real, false) {
            with(|s| s.calls[c as usize].ret = Some(x));
        }
        return std::ptr::null_mut();
    }
    let d = k.d.clone();
    // an element of an array property
    if let Obj::PropElem { h, c, idx, i } = o {
        let ok = match cls::write_fmt(&d, c, idx) {
            Some((w, sg, real, st)) => match from_value(&*p, w, sg, real, st) {
                Some(x) => cls::write(k, h, c, idx, i, x),
                None => false,
            },
            None => false,
        };
        if !ok {
            set_err(vpiError, "vpi_put_value: bad value or the element no longer exists".into());
        }
        return std::ptr::null_mut();
    }
    // a property of a class object
    if let Obj::Prop { h, c, idx } = o {
        let f = match d.classes[c as usize].fields.get(idx as usize) {
            Some(f) if f.ct.is_none() && f.elem.is_none() => f,
            _ => {
                set_err(vpiError, "vpi_put_value: this property cannot be written".into());
                return std::ptr::null_mut();
            }
        };
        match from_value(&*p, f.w, f.s, f.kind == VKind::Real, f.kind == VKind::Str) {
            Some(x) if matches!(k.heap().get(h), Some(crate::heap::Obj::Class(cc, ..)) if *cc == c) => {
                let mut ev = Ev::new(k);
                ev.prop_set(h, idx, x);
                ev.heap_touch();
            }
            _ => set_err(vpiError, "vpi_put_value: bad value or the object no longer exists".into()),
        }
        return std::ptr::null_mut();
    }
    // writing a named event triggers it
    if let Obj::Var { nv, depth, pre } = o {
        let v = with(|s| s.nvars[nv as usize].var);
        if d.vars[v as usize].kind == VKind::Event && depth as usize >= d.vars[v as usize].udims.len() {
            let h = k.get(v, pre as usize).lo();
            if let Err(e) = Ev::new(k).ev_fire(h) {
                set_err(vpiError, format!("vpi_put_value: {}", e));
            }
            return std::ptr::null_mut();
        }
    }
    // the written variable element and bit range
    let tgt: Option<(VarId, usize, i64, u32)> = match o {
        Obj::Var { nv, depth, pre } => {
            let v = with(|s| s.nvars[nv as usize].var);
            if (depth as usize) < d.vars[v as usize].udims.len() {
                None
            } else {
                Some((v, pre as usize, 0, d.vars[v as usize].w))
            }
        }
        Obj::Bit { nv, pre, idx } => {
            let v = with(|s| s.nvars[nv as usize].var);
            bit_pos(&d, v, idx).map(|pos| (v, pre as usize, pos, 1))
        }
        Obj::Part { .. } => with(|s| part::bits(s, &d, o)),
        Obj::Arg { call, i } => {
            let e = with(|s| match s.calls[call as usize].args.get(i as usize) {
                Some(SysArg::E(e)) => Some(e.clone()),
                _ => None,
            });
            match e {
                Some(e) => {
                    if let EK::Elem(v, idx) = &e.k {
                        let mut ev = Ev::new(k);
                        let iv: Vec<V> = idx.iter().filter_map(|x| ev.eval(x).ok()).collect();
                        let var = &d.vars[*v as usize];
                        crate::eval::elem_offset(var, &iv, idx).map(|off| (*v, off, 0, var.w))
                    } else {
                        None
                    }
                }
                None => None,
            }
        }
        _ => None,
    };
    let (v, off, lo, n) = match tgt {
        Some(t) => t,
        None => {
            set_err(vpiError, "vpi_put_value: object cannot be written".into());
            return std::ptr::null_mut();
        }
    };
    let var = &d.vars[v as usize];
    let real = var.kind == VKind::Real && n == var.w;
    // vpiStrengthVal: one s_vpi_strengthval per bit, LSB first; the value
    // of each bit is its logic, the strength goes to the net's strength variable
    let mut str_put: Option<Vec<Option<(i8, i8)>>> = None;
    let x = if flag == vpiReleaseFlag {
        // a release reads no value (IEEE 1800-2017 38.34)
        V::zero(n)
    } else if (*p).format == vpiStrengthVal {
        let sp = (*p).value.strength;
        if sp.is_null() || var.kind != VKind::Logic {
            set_err(vpiError, "vpi_put_value: vpiStrengthVal needs a vector or net and a strength array".into());
            return std::ptr::null_mut();
        }
        // the strongest level named by a VPI strength constant
        let lvl = |c: i32| -> i8 { (0..8i8).rev().find(|b| c & (1 << b) != 0).unwrap_or(0) };
        let mut x = V::zero(n);
        let mut rs = Vec::with_capacity(n as usize);
        for i in 0..n as usize {
            let st = &*sp.add(i);
            let (bit, rg) = match st.logic {
                vpi0 => ((false, false), Some((-lvl(st.s0), -lvl(st.s0)))),
                vpi1 => ((true, false), Some((lvl(st.s1), lvl(st.s1)))),
                vpiZ => ((false, true), None),
                _ => ((true, true), Some((-lvl(st.s0), lvl(st.s1)))),
            };
            val::set_bits(&mut x, n, i as i64, 1, &V::N(bit.0 as u64, bit.1 as u64));
            rs.push(rg);
        }
        str_put = Some(rs);
        x
    } else {
        match from_value(&*p, n, var.signed, real, var.kind == VKind::Str) {
            Some(x) => x,
            None => {
                set_err(vpiError, format!("vpi_put_value: unsupported value format {}", (*p).format));
                return std::ptr::null_mut();
            }
        }
    };
    let full = lo == 0 && n == var.w;
    if k.jit_on && !matches!(flag, vpiForceFlag | vpiReleaseFlag) {
        // a deposit lasts until a driver of the variable runs again: the
        // compiled settle pass must not run its writers when nothing changed
        k.jit_deopt_deposit(v);
    }
    match flag {
        vpiForceFlag | vpiReleaseFlag => {
            if var.is_array() {
                k.vpi_force_elem(v, off, lo, n, &x, flag == vpiReleaseFlag);
            } else {
                k.vpi_force(v, lo, n, &x, flag == vpiReleaseFlag);
            }
            // value_p receives the value after the release (38.34), as from
            // vpi_get_value
            if flag == vpiReleaseFlag {
                vpi_get_value(h, p);
            }
        }
        vpiInertialDelay | vpiTransportDelay | vpiPureTransportDelay => {
            let dl = delay_ticks(&d, Some(o), t);
            let t = Target { var: v, off, lo, n, full, valid: true, cel: None };
            k.vpi_schedule(k.time + dl, t, x);
        }
        _ => {
            let _ = vpiNoDelay;
            if full {
                k.put(v, off, x);
            } else {
                k.put_bits(v, off, lo, n, &x);
            }
            if let (Some(rs), Some(&sv)) = (&str_put, d.str_of.get(&v)) {
                let w8 = var.w * 8;
                let mut sx = k.get(sv, off);
                val::set_bits(&mut sx, w8, lo * 8, n * 8, &crate::switch::enc_vec(rs));
                k.put(sv, off, sx);
            }
        }
    }
    std::ptr::null_mut()
}

const vpiUserAllocFlag: u32 = 0x2000;

#[repr(C)]
pub struct SVpiArrayValue {
    pub format: u32,
    pub flags: u32,
    /// integers, shortints, longints, rawvals, vectors, times, reals or shortreals
    pub value: *mut c_void,
}

/// the elements `num` of the array `h` (an array of variables, indices of
/// the dimensions that are left in `index_p`, row-major order from there)
unsafe fn array_elems(h: Handle, index_p: *const i32, num: u32) -> Option<(Vec<Obj>, u32)> {
    let k = kernel()?;
    let d = k.d.clone();
    let mut o = get_obj(h)?;
    let (nv, depth) = match o {
        Obj::Var { nv, depth, .. } => (nv, depth as usize),
        _ => return None,
    };
    let var = with(|s| d.vars[s.nvars[nv as usize].var as usize].clone());
    if depth >= var.udims.len() {
        return None;
    }
    // the first element, by the indices of the remaining dimensions
    for i in 0..var.udims.len() - depth {
        let idx = if index_p.is_null() { var.udims[depth + i].0.min(var.udims[depth + i].1) } else { *index_p.add(i) as i64 };
        o = with(|s| by_index(s, &d, o, idx))?;
    }
    let (first, total) = match o {
        Obj::Var { pre, .. } => {
            // elements left in the array from the first one: those of the
            // sub-array the handle names (its prefix)
            let inner: u32 = var.udims[depth..].iter().map(|&(l, r)| dim_size(l, r)).product();
            let base = match get_obj(h) {
                Some(Obj::Var { pre, .. }) => pre,
                _ => 0,
            };
            (pre, base * inner + inner)
        }
        _ => return None,
    };
    let n = num.min(total.saturating_sub(first));
    let elems = (0..n).map(|i| Obj::Var { nv, depth: var.udims.len() as u8, pre: first + i }).collect();
    let w = var.w;
    Some((elems, w))
}

#[no_mangle]
pub unsafe extern "C" fn vpi_get_value_array(h: Handle, p: *mut SVpiArrayValue, index_p: *mut i32, num: u32) {
    if p.is_null() {
        return;
    }
    let (elems, w) = match array_elems(h, index_p, num) {
        Some(x) => x,
        None => {
            set_err(vpiError, "vpi_get_value_array: the object is not an array of variables".into());
            return;
        }
    };
    let k = match kernel() {
        Some(k) => k,
        None => return,
    };
    let fmt = (*p).format as i32;
    let mut buf: Vec<u8> = Vec::new();
    for o in elems {
        let mut tmp = SVpiValue { format: fmt, value: ValueU { real: 0.0 } };
        if !get_value(k, o, &mut tmp) {
            return;
        }
        match fmt {
            vpiIntVal | vpiShortIntVal => {
                let x = tmp.value.integer;
                if fmt == vpiIntVal {
                    buf.extend(x.to_le_bytes());
                } else {
                    buf.extend((x as i16).to_le_bytes());
                }
            }
            vpiLongIntVal => buf.extend((*(&tmp.value as *const ValueU as *const i64)).to_le_bytes()),
            vpiRealVal => buf.extend(tmp.value.real.to_le_bytes()),
            vpiShortRealVal => buf.extend((*(&tmp.value as *const ValueU as *const f32)).to_le_bytes()),
            vpiVectorVal => {
                let n = w.div_ceil(32).max(1) as usize;
                buf.extend(std::slice::from_raw_parts(tmp.value.vector as *const u8, n * 8));
            }
            vpiRawTwoStateVal | vpiRawFourStateVal => {
                let n = w.div_ceil(8).max(1) as usize * if fmt == vpiRawFourStateVal { 2 } else { 1 };
                buf.extend(std::slice::from_raw_parts(tmp.value.misc as *const u8, n));
            }
            vpiTimeVal => buf.extend(std::slice::from_raw_parts(tmp.value.time as *const u8, std::mem::size_of::<SVpiTime>())),
            _ => {
                set_err(vpiError, format!("vpi_get_value_array: unsupported format {}", fmt));
                return;
            }
        }
    }
    if (*p).flags & vpiUserAllocFlag != 0 && !(*p).value.is_null() {
        std::ptr::copy_nonoverlapping(buf.as_ptr(), (*p).value as *mut u8, buf.len());
    } else {
        (*p).value = with(|st| ring_buf(st, buf)) as *mut c_void;
    }
}

#[no_mangle]
pub unsafe extern "C" fn vpi_put_value_array(h: Handle, p: *mut SVpiArrayValue, index_p: *mut i32, num: u32) {
    if p.is_null() || (*p).value.is_null() {
        return;
    }
    let (elems, w) = match array_elems(h, index_p, num) {
        Some(x) => x,
        None => {
            set_err(vpiError, "vpi_put_value_array: the object is not an array of variables".into());
            return;
        }
    };
    let fmt = (*p).format as i32;
    let src = (*p).value as *const u8;
    let mut at = 0usize;
    for o in elems {
        let mut tmp = SVpiValue { format: fmt, value: ValueU { real: 0.0 } };
        let mut vec_buf: Vec<SVpiVecval> = Vec::new();
        let mut time_buf = SVpiTime { type_: vpiSimTime, high: 0, low: 0, real: 0.0 };
        match fmt {
            vpiIntVal => {
                tmp.value.integer = std::ptr::read_unaligned(src.add(at) as *const i32);
                at += 4;
            }
            vpiShortIntVal => {
                tmp.value.integer = std::ptr::read_unaligned(src.add(at) as *const i16) as i32;
                at += 2;
            }
            vpiLongIntVal => {
                *(&mut tmp.value as *mut ValueU as *mut i64) = std::ptr::read_unaligned(src.add(at) as *const i64);
                at += 8;
            }
            vpiRealVal => {
                tmp.value.real = std::ptr::read_unaligned(src.add(at) as *const f64);
                at += 8;
            }
            vpiShortRealVal => {
                *(&mut tmp.value as *mut ValueU as *mut f32) = std::ptr::read_unaligned(src.add(at) as *const f32);
                at += 4;
            }
            vpiVectorVal => {
                let n = w.div_ceil(32).max(1) as usize;
                for i in 0..n {
                    vec_buf.push(std::ptr::read_unaligned(src.add(at + 8 * i) as *const SVpiVecval));
                }
                at += 8 * n;
                tmp.value.vector = vec_buf.as_mut_ptr();
            }
            vpiRawTwoStateVal | vpiRawFourStateVal => {
                let n = w.div_ceil(8).max(1) as usize * if fmt == vpiRawFourStateVal { 2 } else { 1 };
                tmp.value.misc = src.add(at) as *mut c_char;
                at += n;
            }
            vpiTimeVal => {
                time_buf.high = std::ptr::read_unaligned(src.add(at + 4) as *const u32);
                time_buf.low = std::ptr::read_unaligned(src.add(at + 8) as *const u32);
                at += std::mem::size_of::<SVpiTime>();
                tmp.value.time = &mut time_buf;
            }
            _ => {
                set_err(vpiError, format!("vpi_put_value_array: unsupported format {}", fmt));
                return;
            }
        }
        let eh = handle_of(o);
        vpi_put_value(eh, &mut tmp, std::ptr::null_mut(), vpiNoDelay);
        vpi_free_object(eh);
    }
}

#[no_mangle]
pub unsafe extern "C" fn vpi_get_time(h: Handle, t: *mut SVpiTime) {
    if t.is_null() {
        return;
    }
    match kernel() {
        Some(k) => {
            let d = k.d.clone();
            fill_time(&d, k.time, &mut *t, get_obj(h));
        }
        None => {
            (*t).high = 0;
            (*t).low = 0;
            (*t).real = 0.0;
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn vpi_get_vlog_info(p: *mut SVpiVlogInfo) -> i32 {
    if p.is_null() {
        return 0;
    }
    with(|s| {
        (*p).argc = s.argv.len() as i32;
        (*p).argv = if s.argv_ptrs.is_empty() { std::ptr::null_mut() } else { s.argv_ptrs.as_mut_ptr() };
        (*p).product = cstr(s, "Talos");
        (*p).version = cstr(s, env!("CARGO_PKG_VERSION"));
    });
    1
}

#[no_mangle]
pub unsafe extern "C" fn vpi_chk_error(p: *mut SVpiErrorInfo) -> i32 {
    with(|s| {
        let (level, msg) = match s.err.take() {
            Some(e) => e,
            None => return 0,
        };
        let m = msg.to_string_lossy().into_owned();
        if !p.is_null() {
            (*p).state = vpiRun;
            (*p).level = level;
            (*p).message = cstr(s, &m);
            (*p).product = cstr(s, "Talos");
            (*p).code = cstr(s, "");
            (*p).file = cstr(s, "");
            (*p).line = 0;
        }
        level
    })
}

#[no_mangle]
pub unsafe extern "C" fn vpi_put_userdata(h: Handle, data: *mut c_void) -> i32 {
    with(|s| match h_obj(s, h) {
        Some(Obj::Call(c)) => {
            s.calls[c as usize].userdata = data;
            1
        }
        _ => 0,
    })
}

#[no_mangle]
pub unsafe extern "C" fn vpi_get_userdata(h: Handle) -> *mut c_void {
    with(|s| match h_obj(s, h) {
        Some(Obj::Call(c)) => s.calls[c as usize].userdata,
        _ => std::ptr::null_mut(),
    })
}

#[no_mangle]
pub unsafe extern "C" fn vpi_flush() -> i32 {
    if let Some(k) = kernel() {
        let _ = k.out.flush();
    }
    let _ = std::io::stdout().flush();
    0
}

#[no_mangle]
pub unsafe extern "C" fn vpi_mcd_flush(mcd: u32) -> i32 {
    if let Some(k) = kernel() {
        k.mcd_flush(mcd);
    }
    vpi_flush()
}

/// open a file on a multichannel descriptor channel shared with $fopen
/// (IEEE 1800-2017 38.20); 0 on failure
#[no_mangle]
pub unsafe extern "C" fn vpi_mcd_open(name: *mut c_char) -> u32 {
    if name.is_null() {
        return 0;
    }
    let n = CStr::from_ptr(name).to_string_lossy().into_owned();
    let Some(k) = kernel() else {
        return 0;
    };
    let mcd = k.mcd_open(&n);
    if mcd != 0 {
        with(|s| s.mcd_names.insert(mcd, n));
    }
    mcd
}

/// close the channels of `mcd`; returns those that were not open (38.18)
#[no_mangle]
pub unsafe extern "C" fn vpi_mcd_close(mcd: u32) -> u32 {
    let unclosed = match kernel() {
        Some(k) => k.mcd_close(mcd),
        None => mcd,
    };
    with(|s| s.mcd_names.retain(|c, _| mcd & c == 0));
    unclosed
}

/// the file name of a single channel (38.19); "stdout" for channel 1
#[no_mangle]
pub unsafe extern "C" fn vpi_mcd_name(mcd: u32) -> *mut c_char {
    with(|s| {
        let n = match mcd {
            1 => "stdout".to_string(),
            _ => match s.mcd_names.get(&mcd) {
                Some(n) if kernel().is_some_and(|k| k.mcd_open_channels(mcd) == mcd) => n.clone(),
                _ => return std::ptr::null_mut(),
            },
        };
        cstr(s, &n)
    })
}

/// output of vpi_printf / vpi_mcd_printf (called by the C shim)
#[no_mangle]
pub unsafe extern "C" fn talos_vpi_write(mcd: u32, p: *const c_char, len: i32) -> i32 {
    if p.is_null() || len < 0 {
        return 0;
    }
    let b = std::slice::from_raw_parts(p as *const u8, len as usize);
    if mcd & 1 != 0 || mcd == 0 {
        match kernel() {
            Some(k) => {
                let _ = k.out.write_all(b);
            }
            None => {
                let _ = std::io::stdout().write_all(b);
            }
        }
    }
    // channels 2..30: files of vpi_mcd_open or $fopen; channel 2 without
    // an open file writes to stderr
    match kernel() {
        Some(k) => {
            k.mcd_write(mcd & !1, b);
            if mcd & 2 != 0 && k.mcd_open_channels(2) == 0 {
                let _ = std::io::stderr().write_all(b);
            }
        }
        None if mcd & 2 != 0 => {
            let _ = std::io::stderr().write_all(b);
        }
        None => {}
    }
    len
}

/// vpi_control(vpiFinish | vpiStop, ...) (called by the C shim)
#[no_mangle]
pub unsafe extern "C" fn talos_vpi_control(op: i32, _arg: i32) -> i32 {
    match op {
        vpiFinish | vpiStop => {
            with(|s| s.finish = true);
            if let Some(k) = kernel() {
                k.finished = true;
            }
            1
        }
        // the state of the whole simulation (compiled code, DPI libraries,
        // VPI modules, the heap) cannot be rewound: refused, as a simulator
        // without $reset support does (vpi_control returns 0)
        vpiReset => {
            set_err(vpiWarning, "vpi_control(vpiReset): resetting the simulation is not supported".into());
            eprintln!("warning: vpi_control(vpiReset): resetting the simulation is not supported");
            0
        }
        _ => 0,
    }
}

#[cfg(talos_no_vpi_c)]
mod no_c {
    use super::*;
    #[no_mangle]
    pub unsafe extern "C" fn vpi_printf(fmt: *const c_char) -> i32 {
        if fmt.is_null() {
            return 0;
        }
        let n = CStr::from_ptr(fmt).to_bytes().len();
        talos_vpi_write(1, fmt, n as i32)
    }
    #[no_mangle]
    pub unsafe extern "C" fn vpi_control(op: i32, arg: i32) -> i32 {
        talos_vpi_control(op, arg)
    }
}

#[cfg(not(talos_no_vpi_c))]
extern "C" {
    fn vpi_printf(fmt: *const c_char, ...) -> i32;
    fn vpi_vprintf(fmt: *const c_char, ap: *mut c_void) -> i32;
    fn vpi_mcd_printf(mcd: u32, fmt: *const c_char, ...) -> i32;
    fn vpi_mcd_vprintf(mcd: u32, fmt: *const c_char, ap: *mut c_void) -> i32;
    fn vpi_control(op: i32, ...) -> i32;
    fn vpi_sim_control(op: i32, ...) -> i32;
}

/// keeps the exported entry points in the binary: they are only called by
/// dynamically loaded modules, so nothing else references them
fn keep_exports() -> usize {
    let mut v: Vec<usize> = vec![
        vpi_register_cb as *const () as usize,
        vpi_remove_cb as *const () as usize,
        vpi_get_cb_info as *const () as usize,
        vpi_register_systf as *const () as usize,
        vpi_get_systf_info as *const () as usize,
        vpi_handle as *const () as usize,
        vpi_handle_by_name as *const () as usize,
        vpi_handle_by_index as *const () as usize,
        vpi_handle_by_multi_index as *const () as usize,
        vpi_iterate as *const () as usize,
        vpi_scan as *const () as usize,
        vpi_free_object as *const () as usize,
        vpi_release_handle as *const () as usize,
        vpi_compare_objects as *const () as usize,
        vpi_get as *const () as usize,
        vpi_get64 as *const () as usize,
        vpi_get_str as *const () as usize,
        vpi_get_value as *const () as usize,
        vpi_put_value as *const () as usize,
        vpi_get_time as *const () as usize,
        vpi_get_value_array as *const () as usize,
        vpi_put_value_array as *const () as usize,
        vpi_get_vlog_info as *const () as usize,
        vpi_chk_error as *const () as usize,
        vpi_put_userdata as *const () as usize,
        vpi_get_userdata as *const () as usize,
        vpi_flush as *const () as usize,
        vpi_mcd_flush as *const () as usize,
        vpi_mcd_open as *const () as usize,
        vpi_mcd_close as *const () as usize,
        vpi_mcd_name as *const () as usize,
        talos_vpi_write as *const () as usize,
        talos_vpi_control as *const () as usize,
    ];
    #[cfg(not(talos_no_vpi_c))]
    v.extend([vpi_printf as *const () as usize, vpi_vprintf as *const () as usize, vpi_mcd_printf as *const () as usize, vpi_mcd_vprintf as *const () as usize, vpi_control as *const () as usize, vpi_sim_control as *const () as usize]);
    #[cfg(talos_no_vpi_c)]
    v.extend([no_c::vpi_printf as *const () as usize, no_c::vpi_control as *const () as usize]);
    std::hint::black_box(v).iter().sum()
}
