//! DPI-C: the SystemVerilog Direct Programming Interface (IEEE 1800-2017
//! chapter 35 and Annex H).
//!
//! Shared libraries named with `-sv_lib` / `--sv-lib` are dlopen()ed after
//! elaboration. Imported functions are looked up by their C name in those
//! libraries (then in the whole process) on their first call; a small
//! Cranelift thunk per C signature calls them with the platform C ABI.
//! Arguments follow Annex H: small integer types, real, shortreal, chandle,
//! string and scalar bit / logic by value (inputs) or by pointer (outputs);
//! packed vectors as svBitVecVal / svLogicVecVal arrays in the canonical
//! layout; unpacked arrays as a pointer to a C array (sized formals) or an
//! svOpenArrayHandle (open formals `[]`).
//!
//! Exported functions and tasks need C symbols with their names: a stub per
//! export is generated in C and compiled with the system C compiler (`cc`,
//! or $CC) into a shared library loaded before the user libraries. A stub
//! packs pointers to its arguments and calls `talos_dpi_export`, which runs
//! the SystemVerilog function in the scope set by svSetScope (the calling
//! import's scope by default).
//!
//! Imported tasks of a design that exports tasks run their C code as a
//! coroutine on a thread of its own: an exported task called from there
//! suspends the coroutine until the SystemVerilog thread has run the task
//! (which may consume time), see elab_dpi.rs. Only one thread runs at any
//! time; exported functions called from a coroutine run on the simulation
//! thread.
//!
//! svdpi.h functions that need the simulator (scopes, user data, versions)
//! are exported from the talos binary by this module; the bit / part select
//! and open array functions are plain C (src/c/dpi.c).

#![allow(non_snake_case, clippy::missing_safety_doc)]

use crate::ast::Loc;
use crate::eval::{Env, Ev, Flow};
use crate::ir::*;
use crate::sim::Kernel;
use crate::value::{self as val, V};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::io::Write;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;

// ------------------------------------------------------------------ design side

/// the C type of a DPI argument or result
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DTy {
    Byte,
    ShortInt,
    Int,
    LongInt,
    Real,
    ShortReal,
    Chandle,
    Str,
    /// svBit
    Bit,
    /// svLogic
    Logic,
    /// packed 2-state vector of this width: svBitVecVal[]
    BitVec(u32),
    /// packed 4-state vector of this width: svLogicVecVal[]
    LogicVec(u32),
}

/// unpacked dimension of a DPI formal
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DArr {
    None,
    /// sized `[l:r]`: a pointer to a C array
    Fixed(i64, i64),
    /// open `[]`: an svOpenArrayHandle
    Open,
    /// several unpacked dimensions or an open packed dimension `bit []`:
    /// an svOpenArrayHandle over the actual variable itself, which the
    /// hidden input `range` names (variable id + 1)
    Ref,
}

#[derive(Debug, Clone)]
pub struct DArg {
    pub name: String,
    pub dir: &'static str,
    pub ty: DTy,
    pub signed: bool,
    pub arr: DArr,
    /// the formal variable
    pub var: VarId,
    /// open arrays: the hidden input holding the actual's range (`Ref`:
    /// the actual variable)
    pub range: Option<VarId>,
    /// an open packed dimension (`bit []`, `logic []`): the element type
    /// is the actual's packed vector
    pub popen: bool,
}

#[derive(Debug, Clone)]
#[allow(dead_code)] // descriptive fields kept for diagnostics
pub struct DImport {
    pub c_name: String,
    pub sv_name: String,
    pub func: FuncId,
    pub args: Vec<DArg>,
    /// result type, signedness, result variable
    pub ret: Option<(DTy, bool, VarId)>,
    pub context: bool,
    pub pure_: bool,
    pub is_task: bool,
    /// scope of the declaration (instance path, package name or $unit)
    pub scope: String,
    pub loc: Loc,
    /// an imported task run as a coroutine: the variable holding its handle
    pub co: Option<VarId>,
    /// the hidden input holding the call site ((file << 32) | line)
    pub caller: Option<VarId>,
}

#[derive(Debug, Clone)]
#[allow(dead_code)] // descriptive fields kept for diagnostics
pub struct DExport {
    pub c_name: String,
    pub sv_name: String,
    pub func: FuncId,
    pub args: Vec<DArg>,
    pub ret: Option<(DTy, bool, VarId)>,
    pub is_task: bool,
    pub scope: String,
    /// tasks: staging variables (one per argument) of calls from coroutines
    pub stage: Vec<VarId>,
    pub loc: Loc,
}

#[derive(Debug, Clone, Default)]
pub struct DpiDesign {
    pub imports: Vec<DImport>,
    pub exports: Vec<DExport>,
}

impl DpiDesign {
    /// distinct C names of the exports, in order of first appearance
    pub fn export_names(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for e in &self.exports {
            if !out.contains(&e.c_name) {
                out.push(e.c_name.clone());
            }
        }
        out
    }
}

// ------------------------------------------------------------------ C types

fn nw32(w: u32) -> usize {
    (w.max(1) as usize).div_ceil(32)
}

/// bytes of one value in C
fn elem_size(t: DTy) -> usize {
    match t {
        DTy::Byte | DTy::Bit | DTy::Logic => 1,
        DTy::ShortInt => 2,
        DTy::Int | DTy::ShortReal => 4,
        DTy::LongInt | DTy::Real | DTy::Chandle | DTy::Str => 8,
        DTy::BitVec(w) => 4 * nw32(w),
        DTy::LogicVec(w) => 8 * nw32(w),
    }
}

/// passed by value as an input (the rest by pointer)
fn by_value(t: DTy) -> bool {
    !matches!(t, DTy::BitVec(_) | DTy::LogicVec(_))
}

/// C spelling of a type (for stubs and headers)
fn c_type(t: DTy, signed: bool) -> String {
    let u = if signed { "" } else { "unsigned " };
    match t {
        DTy::Byte => format!("{}char", u),
        DTy::ShortInt => format!("{}short", u),
        DTy::Int => format!("{}int", u),
        DTy::LongInt => format!("{}long long", u),
        DTy::Real => "double".into(),
        DTy::ShortReal => "float".into(),
        DTy::Chandle => "void*".into(),
        DTy::Str => "const char*".into(),
        DTy::Bit => "svBit".into(),
        DTy::Logic => "svLogic".into(),
        DTy::BitVec(_) => "svBitVecVal".into(),
        DTy::LogicVec(_) => "svLogicVecVal".into(),
    }
}

/// C and C++ keywords (and names svdpi.h defines) that are not SystemVerilog
/// keywords, so may name a formal
const C_RESERVED: &[&str] = &[
    "asm", "auto", "bool", "catch", "char", "char16_t", "char32_t", "char8_t", "constexpr", "delete", "double",
    "explicit", "false", "float", "friend", "goto", "inline", "long", "mutable", "namespace", "noexcept", "nullptr",
    "operator", "private", "protected", "public", "register", "restrict", "short", "signed", "sizeof", "switch",
    "template", "throw", "true", "try", "typeid", "typename", "unsigned", "using", "volatile", "wchar_t",
    "_Bool", "_Complex", "_Imaginary", "_Alignas", "_Alignof", "_Atomic", "_Generic", "_Noreturn",
    "_Static_assert", "_Thread_local", "alignas", "alignof", "decltype", "thread_local", "concept", "requires",
    "co_await", "co_return", "co_yield", "consteval", "constinit", "and", "and_eq", "bitand", "bitor", "compl",
    "not", "not_eq", "or", "or_eq", "xor", "xor_eq", "NULL", "svBit", "svLogic", "svBitVecVal", "svLogicVecVal",
    "svScope", "svOpenArrayHandle", "svBitVec32", "svLogicVec32", "sv_0", "sv_1", "sv_z", "sv_x",
];

/// the C name of formal i in a header: its SystemVerilog name unless that
/// is reserved in C or C++
fn c_formal_name(a: &DArg, i: usize) -> String {
    if C_RESERVED.contains(&a.name.as_str()) {
        format!("{}_{}", a.name, i)
    } else {
        a.name.clone()
    }
}

/// C declaration of a formal named `n`
fn c_param(a: &DArg, n: &str) -> String {
    let t = c_type(a.ty, a.signed);
    match (a.arr, a.dir) {
        (DArr::Open | DArr::Ref, _) => format!("const svOpenArrayHandle {}", n),
        (DArr::Fixed(..), "input") => format!("const {}* {}", t, n),
        (DArr::Fixed(..), _) => format!("{}* {}", t, n),
        (DArr::None, "input") if by_value(a.ty) => format!("{} {}", t, n),
        (DArr::None, "input") => format!("const {}* {}", t, n),
        (DArr::None, _) if a.ty == DTy::Str => format!("const char** {}", n),
        (DArr::None, _) => format!("{}* {}", t, n),
    }
}

fn c_ret(ret: &Option<(DTy, bool, VarId)>, is_task: bool) -> String {
    match ret {
        _ if is_task => "int".into(),
        Some((DTy::BitVec(_), _, _)) => "svBitVecVal".into(),
        Some((t, s, _)) => c_type(*t, *s),
        None => "void".into(),
    }
}

/// the C prototype; `name` gives the C name of formal i
fn prototype(c_name: &str, args: &[DArg], ret: &Option<(DTy, bool, VarId)>, is_task: bool, name: impl Fn(&DArg, usize) -> String) -> String {
    let ps: Vec<String> = args.iter().enumerate().map(|(i, a)| c_param(a, &name(a, i))).collect();
    format!("{} {}({})", c_ret(ret, is_task), c_name, if ps.is_empty() { "void".to_string() } else { ps.join(", ") })
}

/// a C header with the prototypes of the imports and exports (like the
/// -dpiheader option of other simulators)
pub fn header(d: &Design) -> String {
    let mut s = String::from("/* DPI-C prototypes of the design, generated by talos */\n#ifndef TALOS_DPI_PROTOTYPES_H\n#define TALOS_DPI_PROTOTYPES_H\n#include \"svdpi.h\"\n#ifdef __cplusplus\nextern \"C\" {\n#endif\n\n");
    let mut seen = std::collections::HashSet::new();
    let mut any = false;
    for i in &d.dpi.imports {
        if seen.insert(i.c_name.clone()) {
            if !any {
                s.push_str("/* imported functions and tasks (implemented in C) */\n");
                any = true;
            }
            s.push_str(&format!("extern {};\n", prototype(&i.c_name, &i.args, &i.ret, i.is_task, c_formal_name)));
        }
    }
    let mut any = false;
    for e in &d.dpi.exports {
        if seen.insert(e.c_name.clone()) {
            if !any {
                s.push_str("\n/* exported functions and tasks (implemented in SystemVerilog) */\n");
                any = true;
            }
            s.push_str(&format!("extern {};\n", prototype(&e.c_name, &e.args, &e.ret, e.is_task, c_formal_name)));
        }
    }
    s.push_str("\n#ifdef __cplusplus\n}\n#endif\n#endif\n");
    s
}

// ------------------------------------------------------------------ values <-> C

/// C bytes of a value of type t (variable width w); strings are kept alive in `strs`
fn encode(t: DTy, v: &V, w: u32, out: &mut [u8], strs: &mut Vec<CString>) {
    let put = |out: &mut [u8], x: u64, n: usize| out[..n].copy_from_slice(&x.to_le_bytes()[..n]);
    match t {
        DTy::Byte => put(out, v.a_word(0), 1),
        DTy::ShortInt => put(out, v.a_word(0), 2),
        DTy::Int => put(out, v.a_word(0), 4),
        DTy::LongInt | DTy::Real | DTy::Chandle => put(out, v.a_word(0), 8),
        DTy::ShortReal => put(out, (f64::from_bits(v.a_word(0)) as f32).to_bits() as u64, 4),
        DTy::Str => {
            let mut b = val::to_bytes(w, v);
            b.retain(|c| *c != 0);
            let c = CString::new(b).unwrap_or_default();
            put(out, c.as_ptr() as u64, 8);
            strs.push(c);
        }
        DTy::Bit => out[0] = (v.a_word(0) & 1) as u8,
        DTy::Logic => out[0] = ((v.a_word(0) & 1) | ((v.b_word(0) & 1) << 1)) as u8,
        DTy::BitVec(vw) => {
            for i in 0..nw32(vw) {
                let x = (v.a_word(i / 2) >> (32 * (i % 2))) as u32;
                out[4 * i..4 * i + 4].copy_from_slice(&x.to_le_bytes());
            }
        }
        DTy::LogicVec(vw) => {
            for i in 0..nw32(vw) {
                let a = (v.a_word(i / 2) >> (32 * (i % 2))) as u32;
                let b = (v.b_word(i / 2) >> (32 * (i % 2))) as u32;
                out[8 * i..8 * i + 4].copy_from_slice(&a.to_le_bytes());
                out[8 * i + 4..8 * i + 8].copy_from_slice(&b.to_le_bytes());
            }
        }
    }
}

fn le(b: &[u8], n: usize) -> u64 {
    let mut x = [0u8; 8];
    x[..n].copy_from_slice(&b[..n]);
    u64::from_le_bytes(x)
}

/// the value (of variable width w) of C bytes of type t
fn decode(t: DTy, b: &[u8], w: u32) -> V {
    match t {
        DTy::Byte => V::from_u64(w, le(b, 1)),
        DTy::ShortInt => V::from_u64(w, le(b, 2)),
        DTy::Int => V::from_u64(w, le(b, 4)),
        DTy::LongInt | DTy::Real | DTy::Chandle => V::from_u64(w, le(b, 8)),
        DTy::ShortReal => V::from_u64(w, (f32::from_bits(le(b, 4) as u32) as f64).to_bits()),
        DTy::Str => {
            let p = le(b, 8) as *const c_char;
            let s: &[u8] = if p.is_null() { b"" } else { unsafe { CStr::from_ptr(p) }.to_bytes() };
            if w == crate::strs::STR_W {
                // a string of any length
                return crate::strs::val(s);
            }
            // a vector: the leading characters that fit
            val::bytes_val(w, &s[..s.len().min((w / 8) as usize)])
        }
        DTy::Bit => V::from_u64(w, (b[0] & 1) as u64),
        DTy::Logic => V::from_words(w, &[(b[0] & 1) as u64], &[((b[0] >> 1) & 1) as u64]),
        DTy::BitVec(vw) | DTy::LogicVec(vw) => {
            let n = nw32(vw);
            let four = matches!(t, DTy::LogicVec(_));
            let mut a = vec![0u64; n.div_ceil(2)];
            let mut bb = vec![0u64; n.div_ceil(2)];
            for i in 0..n {
                let (x, y) = if four { (le(&b[8 * i..], 4), le(&b[8 * i + 4..], 4)) } else { (le(&b[4 * i..], 4), 0) };
                a[i / 2] |= x << (32 * (i % 2));
                bb[i / 2] |= y << (32 * (i % 2));
            }
            // bits above the width are dropped
            let r = w % 64;
            if r != 0 {
                let last = (w as usize - 1) / 64;
                for v in [&mut a, &mut bb] {
                    if last < v.len() {
                        v[last] &= (1u64 << r) - 1;
                        v.truncate(last + 1);
                    }
                }
            }
            V::from_words(w, &a, &bb)
        }
    }
}

// ------------------------------------------------------------------ open arrays (accessed by src/dpi_svdpi.rs)

/// svdpi.h bit / part selects and open-array access
#[path = "dpi_svdpi.rs"]
mod svdpi;

const OA_MAXD: usize = 8;

#[repr(C)]
pub struct OpenArray {
    data: *mut c_void,
    elem_size: c_int,
    /// packed dimension of the elements [pleft:pright]
    pleft: c_int,
    pright: c_int,
    /// 0: integer / real / chandle / string elements, 1: bit, 2: logic
    kind: c_int,
    /// unpacked dimensions [ul[k]:ur[k]]; elements are stored in
    /// increasing index order in each, the first varying slowest
    nd: c_int,
    ul: [c_int; OA_MAXD],
    ur: [c_int; OA_MAXD],
}

impl OpenArray {
    fn new(data: *mut c_void, ty: DTy, dims: &[(i64, i64)], packed: Option<(i64, i64)>) -> OpenArray {
        let (kind, pl) = packed_kind(ty);
        let (pleft, pright) = packed.map_or((pl, 0), |(l, r)| (l as c_int, r as c_int));
        let mut oa = OpenArray { data, elem_size: elem_size(ty) as c_int, pleft, pright, kind, nd: dims.len().min(OA_MAXD) as c_int, ul: [0; OA_MAXD], ur: [0; OA_MAXD] };
        for (k, (l, r)) in dims.iter().take(OA_MAXD).enumerate() {
            oa.ul[k] = *l as c_int;
            oa.ur[k] = *r as c_int;
        }
        oa
    }
}

/// the actual variable of a `Ref` formal (from its hidden input)
fn ref_var(k: &mut Kernel, a: &DArg) -> Option<VarId> {
    let x = k.get(a.range?, 0).lo();
    if x == 0 || x as usize > k.d.vars.len() {
        None
    } else {
        Some((x - 1) as VarId)
    }
}

/// the C type of the elements of a `Ref` formal bound to variable v
fn ref_ty(k: &Kernel, a: &DArg, v: VarId) -> DTy {
    let w = k.d.vars[v as usize].w;
    match a.ty {
        DTy::BitVec(_) | DTy::Bit if a.popen => DTy::BitVec(w),
        DTy::LogicVec(_) | DTy::Logic if a.popen => DTy::LogicVec(w),
        t => t,
    }
}

// ------------------------------------------------------------------ marshaling

/// the C side of one call: a slot per parameter and the storage behind it
struct Frame {
    slots: Vec<u64>,
    /// per argument: storage (8-aligned), element count
    bufs: Vec<(Vec<u64>, usize)>,
    oas: Vec<Box<OpenArray>>,
    strs: Vec<CString>,
    ret: u64,
}

fn bytes_mut(b: &mut [u64]) -> &mut [u8] {
    unsafe { std::slice::from_raw_parts_mut(b.as_mut_ptr() as *mut u8, b.len() * 8) }
}
fn bytes(b: &[u64]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(b.as_ptr() as *const u8, b.len() * 8) }
}

/// an open array formal bound to an actual of `n` elements declared [hi:lo]
fn open_desc(k: &mut Kernel, a: &DArg, n: usize) -> bool {
    let rg = a.range.map_or(0, |r| k.get(r, 0).lo());
    let (l, r) = ((rg >> 32) as u32 as i32 as i64, rg as u32 as i32 as i64);
    rg != 0 && l > r && ((l - r).unsigned_abs() + 1) as usize == n
}

/// elements of the container held by formal `v`
fn cont_elems(k: &mut Kernel, v: VarId) -> Vec<V> {
    let h = k.get(v, 0).lo();
    match k.heap().get(h) {
        Some(crate::heap::Obj::Seq(q)) => q.iter().cloned().collect(),
        _ => Vec::new(),
    }
}

/// store elements into the container held by formal `v`
fn set_cont_elems(k: &mut Kernel, v: VarId, elems: Vec<V>) {
    let h = k.get(v, 0).lo();
    let q: std::collections::VecDeque<V> = elems.into();
    match k.heap().get_mut(h) {
        Some(crate::heap::Obj::Seq(old)) => *old = q,
        _ => {
            let h = k.heap().alloc(crate::heap::Obj::Seq(q));
            k.put(v, 0, V::from_u64(64, h));
        }
    }
}

fn elem_w(k: &Kernel, a: &DArg) -> u32 {
    let var = &k.d.vars[a.var as usize];
    match (&var.ct, a.arr) {
        (Some(ct), DArr::Fixed(..) | DArr::Open) => ct.ew,
        _ => var.w,
    }
}

fn packed_kind(t: DTy) -> (c_int, c_int) {
    match t {
        DTy::Bit => (1, 0),
        DTy::Logic => (2, 0),
        DTy::BitVec(w) => (1, w as c_int - 1),
        DTy::LogicVec(w) => (2, w as c_int - 1),
        DTy::Byte => (0, 7),
        DTy::ShortInt => (0, 15),
        DTy::Int => (0, 31),
        DTy::LongInt => (0, 63),
        _ => (0, 0),
    }
}

/// marshal the inputs of a call (the values of the formals)
fn marshal(k: &mut Kernel, args: &[DArg]) -> Frame {
    let mut f = Frame { slots: Vec::with_capacity(args.len()), bufs: Vec::with_capacity(args.len()), oas: Vec::new(), strs: Vec::new(), ret: 0 };
    for a in args {
        if a.arr == DArr::Ref {
            // the elements of the actual variable
            let (vals, t, w) = match ref_var(k, a) {
                Some(v) => {
                    let n = k.d.vars[v as usize].elems().max(1);
                    ((0..n).map(|i| k.get(v, i)).collect::<Vec<V>>(), ref_ty(k, a, v), k.d.vars[v as usize].w)
                }
                None => (Vec::new(), a.ty, 1),
            };
            let es = elem_size(t);
            let mut buf = vec![0u64; (vals.len() * es).div_ceil(8).max(1)];
            {
                let b = bytes_mut(&mut buf);
                for (i, x) in vals.iter().enumerate() {
                    encode(t, x, w, &mut b[i * es..(i + 1) * es], &mut f.strs);
                }
            }
            f.bufs.push((buf, vals.len()));
            continue;
        }
        let es = elem_size(a.ty);
        let w = elem_w(k, a);
        let vals: Vec<V> = match a.arr {
            DArr::None => vec![if a.dir == "output" { V::zero(w) } else { k.get(a.var, 0) }],
            DArr::Fixed(l, r) => {
                let n = ((l - r).unsigned_abs() + 1) as usize;
                let mut e = cont_elems(k, a.var);
                e.resize(n, V::zero(w));
                e
            }
            DArr::Open => {
                // the formal holds the elements left to right; C sees them
                // in increasing index order
                let mut e = cont_elems(k, a.var);
                if open_desc(k, a, e.len()) {
                    e.reverse();
                }
                e
            }
            DArr::Ref => unreachable!(),
        };
        let n = vals.len();
        let mut buf = vec![0u64; (n * es).div_ceil(8).max(1)];
        {
            let b = bytes_mut(&mut buf);
            for (i, x) in vals.iter().enumerate() {
                encode(a.ty, x, w, &mut b[i * es..(i + 1) * es], &mut f.strs);
            }
        }
        f.bufs.push((buf, n));
    }
    let ranges: Vec<u64> = args.iter().map(|a| a.range.map_or(0, |r| k.get(r, 0).lo())).collect();
    for ((a, (buf, n)), rg) in args.iter().zip(f.bufs.iter_mut()).zip(ranges) {
        let p = buf.as_mut_ptr() as u64;
        let slot = match a.arr {
            DArr::Open => {
                // the actual's range (elements are stored in increasing index order)
                let (l, r) = ((rg >> 32) as u32 as i32, rg as u32 as i32);
                let (left, right) = if rg != 0 && ((l as i64 - r as i64).unsigned_abs() + 1) as usize == *n { (l, r) } else { (0, *n as c_int - 1) };
                let oa = Box::new(OpenArray::new(p as *mut c_void, a.ty, &[(left as i64, right as i64)], None));
                let q = &*oa as *const OpenArray as u64;
                f.oas.push(oa);
                q
            }
            DArr::Ref => {
                let v = ref_var(k, a);
                let oa = match v {
                    Some(v) => {
                        let var = &k.d.vars[v as usize];
                        let packed = if a.popen {
                            let w = var.w.max(1) as i64;
                            Some(match k.d.var_decls.get(v as usize).and_then(|x| x.range) {
                                Some((l, r)) if (l - r).abs() + 1 == w => (l, r),
                                _ => (w - 1, 0),
                            })
                        } else {
                            None
                        };
                        OpenArray::new(p as *mut c_void, ref_ty(k, a, v), &var.udims.clone(), packed)
                    }
                    None => OpenArray::new(p as *mut c_void, a.ty, &[], None),
                };
                let oa = Box::new(oa);
                let q = &*oa as *const OpenArray as u64;
                f.oas.push(oa);
                q
            }
            DArr::Fixed(..) => p,
            DArr::None if a.dir == "input" && by_value(a.ty) => buf[0],
            DArr::None => p,
        };
        f.slots.push(slot);
    }
    f
}

/// write back the outputs and the result of a call into the formals
fn unmarshal(k: &mut Kernel, args: &[DArg], ret: &Option<(DTy, bool, VarId)>, f: &Frame) {
    for (a, (buf, n)) in args.iter().zip(f.bufs.iter()) {
        if a.dir == "input" {
            continue;
        }
        if a.arr == DArr::Ref {
            if let Some(v) = ref_var(k, a) {
                let t = ref_ty(k, a, v);
                let (es, w) = (elem_size(t), k.d.vars[v as usize].w);
                let b = bytes(buf);
                for i in 0..*n {
                    let x = decode(t, &b[i * es..(i + 1) * es], w);
                    k.put(v, i, x);
                }
            }
            continue;
        }
        let es = elem_size(a.ty);
        let w = elem_w(k, a);
        let b = bytes(buf);
        match a.arr {
            DArr::None => {
                let v = decode(a.ty, b, w);
                k.put(a.var, 0, v);
            }
            _ => {
                let mut elems: Vec<V> = (0..*n).map(|i| decode(a.ty, &b[i * es..(i + 1) * es], w)).collect();
                if a.arr == DArr::Open && open_desc(k, a, elems.len()) {
                    elems.reverse();
                }
                set_cont_elems(k, a.var, elems);
            }
        }
    }
    if let Some((t, _, rv)) = ret {
        let w = k.d.vars[*rv as usize].w;
        let v = decode(*t, &f.ret.to_le_bytes(), w);
        k.put(*rv, 0, v);
    }
}

// ------------------------------------------------------------------ calling C: Cranelift thunks

type Thunk = unsafe extern "C" fn(*const c_void, *const u64, *mut u64);

struct Thunks {
    module: cranelift_jit::JITModule,
    cache: HashMap<String, Thunk>,
}

fn cl_type(t: DTy, by_val: bool) -> (cranelift_codegen::ir::Type, i8) {
    use cranelift_codegen::ir::types::*;
    if !by_val {
        return (I64, 0);
    }
    match t {
        DTy::Byte => (I8, 1),
        DTy::Bit | DTy::Logic => (I8, -1),
        DTy::ShortInt => (I16, 1),
        DTy::Int => (I32, 1),
        DTy::LongInt | DTy::Chandle | DTy::Str => (I64, 0),
        DTy::Real => (F64, 0),
        DTy::ShortReal => (F32, 0),
        DTy::BitVec(_) => (I32, -1),
        DTy::LogicVec(_) => (I64, 0),
    }
}

/// (type, extension: 1 sign, -1 zero) of each parameter and the result
type Sig = (Vec<(cranelift_codegen::ir::Type, i8)>, Option<(cranelift_codegen::ir::Type, i8)>);

fn sig_of(args: &[DArg], ret: &Option<(DTy, bool, VarId)>, is_task: bool) -> Sig {
    let ext = |(t, e): (cranelift_codegen::ir::Type, i8), s: bool| (t, if e == 1 && !s { -1 } else { e });
    let ps = args.iter().map(|a| ext(cl_type(a.ty, a.arr == DArr::None && a.dir == "input" && by_value(a.ty)), a.signed)).collect();
    let r = if is_task { Some((cranelift_codegen::ir::types::I32, 1)) } else { ret.map(|(t, s, _)| ext(cl_type(t, true), s)) };
    (ps, r)
}

fn thunk(sig: &Sig) -> Result<Thunk, String> {
    use cranelift_codegen::ir::{AbiParam, InstBuilder, MemFlagsData as MemFlags};
    use cranelift_codegen::settings::{self, Configurable};
    use cranelift_module::Module;
    thread_local! {
        static TH: RefCell<Option<Thunks>> = const { RefCell::new(None) };
    }
    let key = format!("{:?}", sig);
    TH.with(|th| {
        let mut th = th.borrow_mut();
        if th.is_none() {
            let mut fb = settings::builder();
            fb.set("opt_level", "speed").map_err(|e| e.to_string())?;
            let isa = cranelift_native::builder().map_err(|e| e.to_string())?.finish(settings::Flags::new(fb)).map_err(|e| e.to_string())?;
            let jb = cranelift_jit::JITBuilder::with_isa(isa, cranelift_module::default_libcall_names());
            *th = Some(Thunks { module: cranelift_jit::JITModule::new(jb), cache: HashMap::new() });
        }
        let th = th.as_mut().unwrap();
        if let Some(t) = th.cache.get(&key) {
            return Ok(*t);
        }
        let m = &mut th.module;
        let i64t = cranelift_codegen::ir::types::I64;
        let abi = |(t, e): (cranelift_codegen::ir::Type, i8)| match e {
            1 => AbiParam::new(t).sext(),
            -1 => AbiParam::new(t).uext(),
            _ => AbiParam::new(t),
        };
        let mut csig = m.make_signature();
        for p in &sig.0 {
            csig.params.push(abi(*p));
        }
        if let Some(r) = sig.1 {
            csig.returns.push(abi(r));
        }
        let mut cx = m.make_context();
        for _ in 0..3 {
            cx.func.signature.params.push(AbiParam::new(i64t));
        }
        let mut fctx = cranelift_frontend::FunctionBuilderContext::new();
        {
            let sref = cx.func.import_signature(csig);
            let mut b = cranelift_frontend::FunctionBuilder::new(&mut cx.func, &mut fctx);
            let entry = b.create_block();
            b.append_block_params_for_function_params(entry);
            b.switch_to_block(entry);
            let (fp, ap, rp) = (b.block_params(entry)[0], b.block_params(entry)[1], b.block_params(entry)[2]);
            let mut vals = Vec::new();
            for (i, (t, _)) in sig.0.iter().enumerate() {
                vals.push(b.ins().load(*t, MemFlags::trusted(), ap, (8 * i) as i32));
            }
            let call = b.ins().call_indirect(sref, fp, &vals);
            if sig.1.is_some() {
                let r = b.inst_results(call)[0];
                b.ins().store(MemFlags::trusted(), r, rp, 0);
            }
            b.ins().return_(&[]);
            b.seal_all_blocks();
            b.finalize(m.isa().frontend_config());
        }
        let id = m.declare_anonymous_function(&cx.func.signature).map_err(|e| e.to_string())?;
        m.define_function(id, &mut cx).map_err(|e| format!("DPI thunk: {:?}", e))?;
        m.clear_context(&mut cx);
        m.finalize_definitions().map_err(|e| e.to_string())?;
        let t: Thunk = unsafe { std::mem::transmute::<*const u8, Thunk>(m.get_finalized_function(id)) };
        th.cache.insert(key, t);
        Ok(t)
    })
}

// ------------------------------------------------------------------ libraries

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *mut c_char;
    fn fflush(f: *mut c_void) -> c_int;
    fn mkdtemp(template: *mut c_char) -> *mut c_char;
}
#[cfg(not(talos_no_vpi_c))]
extern "C" {
    /// in src/c/dpi.c: keeps the variadic part of svdpi.h linked in
    fn talos_dpi_c_anchor() -> c_int;
}
#[cfg(talos_no_vpi_c)]
unsafe fn talos_dpi_c_anchor() -> c_int {
    0
}
const RTLD_LAZY: c_int = 1;
const RTLD_NOW: c_int = 2;
const RTLD_GLOBAL: c_int = 0x100;

fn dl_error() -> String {
    let e = unsafe { dlerror() };
    if e.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(e) }.to_string_lossy().into_owned()
    }
}

/// state of the simulation thread
#[derive(Default)]
struct Main {
    libs: Vec<usize>,
    /// resolved C functions of the imports (0: not yet)
    fns: Vec<usize>,
    /// distinct C names of the exports -> export entries
    exports: Vec<Vec<usize>>,
    /// coroutines of imported tasks (index + 1 = handle)
    cos: Vec<Option<Co>>,
    /// the design (set by `attach`)
    d: Option<std::rc::Rc<Design>>,
}

thread_local! {
    static MAIN: RefCell<Main> = RefCell::new(Main::default());
    /// the kernel, while C code called from the simulation thread runs
    static KERNEL: Cell<*mut Kernel> = const { Cell::new(std::ptr::null_mut()) };
    /// error raised inside an export (reported when the import returns)
    static PENDING_ERR: RefCell<Option<String>> = const { RefCell::new(None) };
    /// the calling context of this thread: (scope id, import index, call
    /// site as (file << 32) | line, 0 if unknown)
    static CTX: RefCell<Vec<(usize, usize, u64)>> = const { RefCell::new(Vec::new()) };
    /// a coroutine thread: 1 once its import task was disabled (§35.9),
    /// 2 once C acknowledged that
    static DISABLED: Cell<u8> = const { Cell::new(0) };
    /// a coroutine thread: its link to the simulation thread
    static LINK: RefCell<Option<Link>> = const { RefCell::new(None) };
}

/// find a library like -sv_lib: as given, NAME.so, libNAME.so, in the -sv_root directories
pub fn find_lib(name: &str, roots: &[std::path::PathBuf]) -> Option<std::path::PathBuf> {
    let mut dirs: Vec<std::path::PathBuf> = roots.to_vec();
    dirs.push(".".into());
    let p = std::path::PathBuf::from(name);
    if p.is_file() && (p.is_absolute() || roots.is_empty()) {
        return Some(p);
    }
    let ext = if cfg!(target_os = "macos") { ".dylib" } else { ".so" };
    for d in &dirs {
        for c in [name.to_string(), format!("{}{}", name, ext), format!("{}.so", name), format!("lib{}{}", name, ext)] {
            let q = d.join(&c);
            if q.is_file() {
                return Some(q);
            }
        }
    }
    None
}

/// generate and compile the C stubs of the exports, then load the user libraries
pub fn load(d: &Design, libs: &[std::path::PathBuf]) -> Result<(), String> {
    std::hint::black_box(keep_exports());
    if !d.dpi.exports.is_empty() {
        load_export_stubs(d)?;
    }
    for p in libs {
        // a path, not a name for the dynamic linker to search
        let p = std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
        let cp = CString::new(p.to_string_lossy().as_bytes()).map_err(|_| "bad path")?;
        let h = unsafe { dlopen(cp.as_ptr(), RTLD_LAZY | RTLD_GLOBAL) };
        if h.is_null() {
            return Err(format!("cannot load DPI library {}: {}", p.display(), dl_error()));
        }
        MAIN.with(|m| m.borrow_mut().libs.push(h as usize));
    }
    Ok(())
}

fn load_export_stubs(d: &Design) -> Result<(), String> {
    // x86-64 Linux: a shared object written directly, no C compiler needed
    // (TALOS_DPI_EXPORT_CC=1 forces the compiled stubs)
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    if std::env::var_os("TALOS_DPI_EXPORT_CC").is_none() {
        match load_elf_stubs(d) {
            Ok(()) => return Ok(()),
            Err(e) => {
                if std::env::var_os("TALOS_DPI_DEBUG").is_some() {
                    eprintln!("note: generated export stubs not loaded ({}); using the C compiler", e);
                }
            }
        }
    }
    let names = d.dpi.export_names();
    let mut src = String::from("/* DPI export stubs generated by talos */\n#include <stdint.h>\ntypedef unsigned char svBit;\ntypedef unsigned char svLogic;\ntypedef uint32_t svBitVecVal;\ntypedef struct { uint32_t aval, bval; } svLogicVecVal;\ntypedef void *svOpenArrayHandle;\nextern int talos_dpi_export(int idx, void **args);\n\n");
    for (idx, n) in names.iter().enumerate() {
        let e = d.dpi.exports.iter().find(|e| &e.c_name == n).unwrap();
        let rt = c_ret(&e.ret, e.is_task);
        let mut body = String::new();
        // generated names: the SystemVerilog formals may be C keywords or
        // clash with the locals
        body.push_str(&format!("    void *talos_p_[{}];\n", e.args.len() + 1));
        if e.is_task || e.ret.is_none() {
            body.push_str("    talos_p_[0] = 0;\n");
        } else {
            body.push_str(&format!("    {} talos_r_ = 0;\n    talos_p_[0] = (void *)&talos_r_;\n", rt));
        }
        for (i, a) in e.args.iter().enumerate() {
            if a.dir == "input" && a.arr == DArr::None && by_value(a.ty) {
                body.push_str(&format!("    talos_p_[{}] = (void *)&a{};\n", i + 1, i));
            } else {
                body.push_str(&format!("    talos_p_[{}] = (void *)a{};\n", i + 1, i));
            }
        }
        if e.is_task {
            body.push_str(&format!("    return talos_dpi_export({}, talos_p_);\n", idx));
        } else if e.ret.is_none() {
            body.push_str(&format!("    talos_dpi_export({}, talos_p_);\n", idx));
        } else {
            body.push_str(&format!("    talos_dpi_export({}, talos_p_);\n    return talos_r_;\n", idx));
        }
        src.push_str(&format!("{} {{\n{}}}\n\n", prototype(n, &e.args, &e.ret, e.is_task, |_, i| format!("a{}", i)), body));
    }
    // a fresh directory only this user can write (mkdtemp: mode 0700,
    // never an existing one), so nobody can plant or swap the library
    // that is loaded; removed on every path out of here
    let tmp = PrivateDir::new()?;
    let dir = &tmp.0;
    let c = dir.join("exports.c");
    let so = dir.join("exports.so");
    std::fs::write(&c, &src).map_err(|e| format!("{}: {}", c.display(), e))?;
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let mut cmd = std::process::Command::new(&cc);
    cmd.args(["-shared", "-fPIC", "-O1", "-o"]).arg(&so).arg(&c);
    if cfg!(target_os = "macos") {
        cmd.args(["-undefined", "dynamic_lookup"]);
    }
    let out = cmd.output().map_err(|e| format!("DPI exports need a C compiler ({}): {}", cc, e))?;
    if !out.status.success() {
        return Err(format!("compiling the DPI export stubs failed:\n{}", String::from_utf8_lossy(&out.stderr)));
    }
    let cp = CString::new(so.to_string_lossy().as_bytes()).map_err(|_| "bad path")?;
    let h = unsafe { dlopen(cp.as_ptr(), RTLD_NOW | RTLD_GLOBAL) };
    drop(tmp);
    if h.is_null() {
        return Err(format!("cannot load the DPI export stubs: {}", dl_error()));
    }
    Ok(())
}

/// Export stubs without a C compiler (x86-64 Linux). The stub of an export
/// saves the argument registers of the System V calling convention in a
/// frame, calls `talos_dpi_export_regs` with the export number, the frame
/// and the stack arguments, and returns the result it finds in the frame
/// (rax / xmm0). The stubs are written as a minimal ELF shared object (a
/// dynamic symbol table with one function per export) that is loaded with
/// dlopen like the compiled stubs.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn stub_code(idx: u32) -> Vec<u8> {
    let mut c: Vec<u8> = Vec::new();
    c.extend([0x55, 0x48, 0x89, 0xE5]); // push rbp; mov rbp, rsp
    c.extend([0x48, 0x81, 0xEC, 0x80, 0x00, 0x00, 0x00]); // sub rsp, 0x80
    c.extend([0x48, 0x89, 0x3C, 0x24]); // mov [rsp], rdi
    c.extend([0x48, 0x89, 0x74, 0x24, 0x08]); // rsi
    c.extend([0x48, 0x89, 0x54, 0x24, 0x10]); // rdx
    c.extend([0x48, 0x89, 0x4C, 0x24, 0x18]); // rcx
    c.extend([0x4C, 0x89, 0x44, 0x24, 0x20]); // r8
    c.extend([0x4C, 0x89, 0x4C, 0x24, 0x28]); // r9
    for n in 0..8u8 {
        // movq [rsp + 0x30 + 8 n], xmm n
        c.extend([0x66, 0x0F, 0xD6, 0x44 + 8 * n, 0x24, 0x30 + 8 * n]);
    }
    c.extend([0x48, 0xC7, 0x44, 0x24, 0x70, 0, 0, 0, 0]); // mov qword [rsp+0x70], 0
    c.extend([0x48, 0xC7, 0x44, 0x24, 0x78, 0, 0, 0, 0]); // mov qword [rsp+0x78], 0
    c.push(0xBF); // mov edi, idx
    c.extend(idx.to_le_bytes());
    c.extend([0x48, 0x89, 0xE6]); // mov rsi, rsp
    c.extend([0x48, 0x8D, 0x55, 0x10]); // lea rdx, [rbp + 16]
    c.extend([0x48, 0xB8]); // movabs rax, handler
    c.extend((talos_dpi_export_regs as *const () as u64).to_le_bytes());
    c.extend([0xFF, 0xD0]); // call rax
    c.extend([0x48, 0x8B, 0x44, 0x24, 0x70]); // mov rax, [rsp+0x70]
    c.extend([0xF3, 0x0F, 0x7E, 0x44, 0x24, 0x78]); // movq xmm0, [rsp+0x78]
    c.extend([0xC9, 0xC3]); // leave; ret
    while c.len() % 16 != 0 {
        c.push(0xCC);
    }
    c
}

/// the bytes of an ELF64 shared object exporting one function per name
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn elf_stubs(names: &[String]) -> Vec<u8> {
    fn elf_hash(n: &str) -> u32 {
        let mut h: u32 = 0;
        for b in n.bytes() {
            h = (h << 4).wrapping_add(b as u32);
            let g = h & 0xf000_0000;
            if g != 0 {
                h ^= g >> 24;
            }
            h &= !g;
        }
        h
    }
    let nsym = names.len() + 1;
    // string table
    let mut strtab = vec![0u8];
    let mut name_off = Vec::new();
    for n in names {
        name_off.push(strtab.len() as u32);
        strtab.extend(n.bytes());
        strtab.push(0);
    }
    let soname = strtab.len() as u32;
    strtab.extend(b"talos_dpi_exports.so\0");
    let align = |x: usize, a: usize| x.div_ceil(a) * a;
    // layout: headers, hash, dynsym, dynstr, code (RX segment), dynamic (RW segment)
    let phnum = 4usize;
    let hash_off = 64 + 56 * phnum;
    let nbucket = nsym.next_power_of_two().max(1);
    let hash_len = 4 * (2 + nbucket + nsym);
    let dynsym_off = align(hash_off + hash_len, 8);
    let dynstr_off = dynsym_off + 24 * nsym;
    let code_off = align(dynstr_off + strtab.len(), 16);
    let codes: Vec<Vec<u8>> = (0..names.len()).map(|i| stub_code(i as u32)).collect();
    let code_len: usize = codes.iter().map(|c| c.len()).sum();
    let rx_end = code_off + code_len;
    let dyn_off = align(rx_end, 0x1000);
    let dyn_entries = 7usize;
    let dyn_len = 16 * dyn_entries;
    let total = dyn_off + dyn_len;
    let mut o = vec![0u8; total];
    let w16 = |o: &mut Vec<u8>, at: usize, v: u16| o[at..at + 2].copy_from_slice(&v.to_le_bytes());
    let w32 = |o: &mut Vec<u8>, at: usize, v: u32| o[at..at + 4].copy_from_slice(&v.to_le_bytes());
    let w64 = |o: &mut Vec<u8>, at: usize, v: u64| o[at..at + 8].copy_from_slice(&v.to_le_bytes());
    // ELF header
    o[0..4].copy_from_slice(b"\x7fELF");
    o[4] = 2; // 64-bit
    o[5] = 1; // little endian
    o[6] = 1; // version
    w16(&mut o, 16, 3); // ET_DYN
    w16(&mut o, 18, 62); // x86-64
    w32(&mut o, 20, 1);
    w64(&mut o, 32, 64); // program headers
    w16(&mut o, 52, 64);
    w16(&mut o, 54, 56);
    w16(&mut o, 56, phnum as u16);
    w16(&mut o, 58, 64);
    // program headers: PT_LOAD RX, PT_LOAD RW, PT_DYNAMIC, PT_GNU_STACK
    let mut ph = |i: usize, ty: u32, fl: u32, off: usize, len: usize, al: u64| {
        let at = 64 + 56 * i;
        w32(&mut o, at, ty);
        w32(&mut o, at + 4, fl);
        w64(&mut o, at + 8, off as u64);
        w64(&mut o, at + 16, off as u64);
        w64(&mut o, at + 24, off as u64);
        w64(&mut o, at + 32, len as u64);
        w64(&mut o, at + 40, len as u64);
        w64(&mut o, at + 48, al);
    };
    ph(0, 1, 5, 0, rx_end, 0x1000);
    ph(1, 1, 6, dyn_off, dyn_len, 0x1000);
    ph(2, 2, 6, dyn_off, dyn_len, 8);
    ph(3, 0x6474e551, 6, 0, 0, 16);
    // hash table: every symbol on the chain of its bucket
    w32(&mut o, hash_off, nbucket as u32);
    w32(&mut o, hash_off + 4, nsym as u32);
    let mut bucket = vec![0u32; nbucket];
    let mut chain = vec![0u32; nsym];
    for (i, n) in names.iter().enumerate() {
        let sym = i + 1;
        let b = elf_hash(n) as usize % nbucket;
        chain[sym] = bucket[b];
        bucket[b] = sym as u32;
    }
    for (i, b) in bucket.iter().enumerate() {
        w32(&mut o, hash_off + 8 + 4 * i, *b);
    }
    for (i, c) in chain.iter().enumerate() {
        w32(&mut o, hash_off + 8 + 4 * nbucket + 4 * i, *c);
    }
    // symbols
    let mut at = code_off;
    for (i, c) in codes.iter().enumerate() {
        let s = dynsym_off + 24 * (i + 1);
        w32(&mut o, s, name_off[i]);
        o[s + 4] = 0x12; // global function
        w16(&mut o, s + 6, 1); // defined (any section index but UNDEF / ABS)
        w64(&mut o, s + 8, at as u64);
        w64(&mut o, s + 16, c.len() as u64);
        o[at..at + c.len()].copy_from_slice(c);
        at += c.len();
    }
    o[dynstr_off..dynstr_off + strtab.len()].copy_from_slice(&strtab);
    // dynamic section
    let dy = [(4u64, hash_off as u64), (5, dynstr_off as u64), (6, dynsym_off as u64), (10, strtab.len() as u64), (11, 24), (14, soname as u64), (0, 0)];
    for (i, (t, v)) in dy.iter().enumerate() {
        w64(&mut o, dyn_off + 16 * i, *t);
        w64(&mut o, dyn_off + 16 * i + 8, *v);
    }
    o
}

/// what the generated stubs need to know of an export
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[derive(Clone)]
struct StubSig {
    is_task: bool,
    /// the result of a function: whether it is a floating point value
    ret: Option<bool>,
    /// per argument: passed by value, floating point
    args: Vec<(bool, bool)>,
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
static STUB_SIGS: Mutex<Vec<StubSig>> = Mutex::new(Vec::new());

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn load_elf_stubs(d: &Design) -> Result<(), String> {
    let names = d.dpi.export_names();
    let sigs: Vec<StubSig> = names
        .iter()
        .map(|n| {
            let e = d.dpi.exports.iter().find(|e| &e.c_name == n).unwrap();
            StubSig {
                is_task: e.is_task,
                ret: if e.is_task { None } else { e.ret.map(|r| matches!(r.0, DTy::Real | DTy::ShortReal)) },
                args: e
                    .args
                    .iter()
                    .map(|a| {
                        let by_val = a.dir == "input" && a.arr == DArr::None && by_value(a.ty);
                        (by_val, by_val && matches!(a.ty, DTy::Real | DTy::ShortReal))
                    })
                    .collect(),
            }
        })
        .collect();
    *STUB_SIGS.lock().unwrap() = sigs;
    let img = elf_stubs(&names);
    let tmp = PrivateDir::new()?;
    let so = tmp.0.join("exports.so");
    std::fs::write(&so, &img).map_err(|e| format!("{}: {}", so.display(), e))?;
    let cp = CString::new(so.to_string_lossy().as_bytes()).map_err(|_| "bad path")?;
    let h = unsafe { dlopen(cp.as_ptr(), RTLD_NOW | RTLD_GLOBAL) };
    drop(tmp);
    if h.is_null() {
        return Err(dl_error());
    }
    Ok(())
}

/// the C entry of the generated stubs: `regs` holds the integer argument
/// registers (rdi, rsi, rdx, rcx, r8, r9), then the first eight SSE
/// registers, then the integer and floating point results; `stack` the
/// arguments that did not fit in registers
#[no_mangle]
pub unsafe extern "C" fn talos_dpi_export_regs(idx: c_int, regs: *mut u64, stack: *const u64) {
    // (this may run on a coroutine thread: the signatures are global)
    let sig = STUB_SIGS.lock().unwrap().get(idx as usize).cloned();
    let Some(sig) = sig else { return };
    let mut p: Vec<*mut c_void> = vec![std::ptr::null_mut(); sig.args.len() + 1];
    if let Some(fp) = sig.ret {
        p[0] = regs.add(if fp { 15 } else { 14 }) as *mut c_void;
    }
    let (mut ni, mut ns, mut nst) = (0usize, 0usize, 0usize);
    for (i, &(by_val, fp)) in sig.args.iter().enumerate() {
        // where the System V convention puts this argument
        let slot: *mut u64 = if fp && ns < 8 {
            ns += 1;
            regs.add(6 + ns - 1)
        } else if !fp && ni < 6 {
            ni += 1;
            regs.add(ni - 1)
        } else {
            nst += 1;
            stack.add(nst - 1) as *mut u64
        };
        p[i + 1] = if by_val { slot as *mut c_void } else { *slot as *mut c_void };
    }
    let r = talos_dpi_export(idx, p.as_mut_ptr());
    if sig.is_task {
        *regs.add(14) = r as u32 as u64;
    }
}

/// a private temporary directory (in $TMPDIR or /tmp), removed when dropped
struct PrivateDir(std::path::PathBuf);

impl PrivateDir {
    fn new() -> Result<Self, String> {
        use std::os::unix::ffi::OsStrExt;
        let tmpl = std::env::temp_dir().join("talos-dpi-XXXXXX");
        let mut buf = tmpl.as_os_str().as_bytes().to_vec();
        buf.push(0);
        let p = unsafe { mkdtemp(buf.as_mut_ptr() as *mut c_char) };
        if p.is_null() {
            return Err(format!("cannot create a temporary directory {}: {}", tmpl.display(), std::io::Error::last_os_error()));
        }
        buf.pop();
        Ok(PrivateDir(std::path::PathBuf::from(std::ffi::OsStr::from_bytes(&buf))))
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// make the DPI state ready for a kernel (after elaboration)
pub fn attach(d: &std::rc::Rc<Design>) {
    let names = d.dpi.export_names();
    MAIN.with(|m| {
        let mut m = m.borrow_mut();
        m.fns = vec![0; d.dpi.imports.len()];
        m.exports = names.iter().map(|n| (0..d.dpi.exports.len()).filter(|&j| &d.dpi.exports[j].c_name == n).collect()).collect();
        m.d = Some(d.clone());
    });
    let mut sc = SCOPES.lock().unwrap();
    let mut add = |n: &str| {
        if !sc.by_name.contains_key(n) {
            let i = sc.names.len();
            sc.by_name.insert(n.to_string(), i);
            sc.names.push(CString::new(n).unwrap_or_default());
        }
    };
    for i in &d.insts {
        add(&i.path);
    }
    for (p, _) in &d.scopes {
        if !p.is_empty() {
            add(p);
        }
    }
    for i in &d.dpi.imports {
        add(&i.scope);
    }
    for e in &d.dpi.exports {
        add(&e.scope);
    }
}

/// the C function of import k
fn import_fn(k: usize, c_name: &str) -> Result<usize, String> {
    if let Some(f) = MAIN.with(|m| m.borrow().fns.get(k).copied().filter(|f| *f != 0)) {
        return Ok(f);
    }
    let cn = CString::new(c_name).map_err(|_| "bad name")?;
    let libs = MAIN.with(|m| m.borrow().libs.clone());
    let mut p = std::ptr::null_mut();
    for h in libs {
        p = unsafe { dlsym(h as *mut c_void, cn.as_ptr()) };
        if !p.is_null() {
            break;
        }
    }
    if p.is_null() {
        // anywhere in the process (VPI modules, the C library)
        p = unsafe { dlsym(std::ptr::null_mut(), cn.as_ptr()) };
    }
    if p.is_null() {
        return Err(format!("DPI import {}: no C function {} in the loaded libraries (use -sv_lib)", c_name, c_name));
    }
    MAIN.with(|m| {
        let mut m = m.borrow_mut();
        if k < m.fns.len() {
            m.fns[k] = p as usize;
        }
    });
    Ok(p as usize)
}

// ------------------------------------------------------------------ scopes

#[derive(Default)]
struct Scopes {
    names: Vec<CString>,
    by_name: HashMap<String, usize>,
    userdata: HashMap<(usize, usize), usize>,
}

static SCOPES: std::sync::LazyLock<Mutex<Scopes>> = std::sync::LazyLock::new(|| Mutex::new(Scopes::default()));

fn scope_id(name: &str) -> usize {
    let mut sc = SCOPES.lock().unwrap();
    if let Some(&i) = sc.by_name.get(name) {
        return i;
    }
    let i = sc.names.len();
    sc.by_name.insert(name.to_string(), i);
    sc.names.push(CString::new(name).unwrap_or_default());
    i
}

fn scope_name(id: usize) -> Option<String> {
    SCOPES.lock().unwrap().names.get(id).map(|c| c.to_string_lossy().into_owned())
}

fn cur_scope() -> Option<usize> {
    CTX.with(|c| c.borrow().last().map(|x| x.0))
}

struct CtxGuard;
impl CtxGuard {
    fn new(scope: usize, imp: usize, site: u64) -> CtxGuard {
        CTX.with(|c| c.borrow_mut().push((scope, imp, site)));
        CtxGuard
    }
}

/// the call site of import i (its hidden input), 0 if unknown
fn call_site(k: &mut Kernel, imp: &DImport) -> u64 {
    imp.caller.map_or(0, |v| k.get(v, 0).lo())
}
impl Drop for CtxGuard {
    fn drop(&mut self) {
        CTX.with(|c| {
            c.borrow_mut().pop();
        });
    }
}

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

fn flush_c() {
    unsafe {
        fflush(std::ptr::null_mut());
    }
}

// ------------------------------------------------------------------ calls from SystemVerilog

fn arg_int(k: &mut Kernel, a: Option<&SysArg>) -> Result<i64, String> {
    match a {
        Some(SysArg::E(e)) => Ok(Ev::new(k).eval(e)?.lo() as i64),
        _ => Err("bad DPI call".into()),
    }
}

fn arg_var(a: Option<&SysArg>) -> Result<VarId, String> {
    match a {
        Some(SysArg::E(Expr { k: EK::Var(v), .. })) => Ok(*v),
        _ => Err("bad DPI call".into()),
    }
}

/// `$__dpi*` system tasks (bodies of imports, see elab_dpi.rs)
pub fn systask(k: &mut Kernel, name: &str, args: &[SysArg]) -> Result<Flow, String> {
    match name {
        "$__dpi" => {
            let i = arg_int(k, args.first())? as usize;
            call_import(k, i)?;
        }
        "$__dpi_co_start" => {
            let i = arg_int(k, args.first())? as usize;
            let cv = arg_var(args.get(1))?;
            co_start(k, i, cv)?;
        }
        "$__dpi_co_args" => {
            let cv = arg_var(args.first())?;
            co_args(k, cv)?;
        }
        "$__dpi_co_resume" => {
            let cv = arg_var(args.first())?;
            co_resume(k, cv)?;
        }
        _ => return Err(format!("unknown {}", name)),
    }
    Ok(if k.finished { Flow::Finish } else { Flow::Normal })
}

fn take_err() -> Result<(), String> {
    match PENDING_ERR.with(|e| e.borrow_mut().take()) {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// call import i on this (the simulation) thread
/// per import: its thunk and scope id, once looked up (a call looks them up
/// by name otherwise)
fn import_cache(i: usize, imp: &DImport) -> Result<(Thunk, usize), String> {
    thread_local! {
        static C: RefCell<Vec<Option<(Thunk, usize)>>> = const { RefCell::new(Vec::new()) };
    }
    if let Some(x) = C.with(|c| c.borrow().get(i).copied().flatten()) {
        return Ok(x);
    }
    let x = (thunk(&sig_of(&imp.args, &imp.ret, imp.is_task))?, scope_id(&imp.scope));
    C.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() <= i {
            c.resize(i + 1, None);
        }
        c[i] = Some(x);
    });
    Ok(x)
}

fn call_import(k: &mut Kernel, i: usize) -> Result<(), String> {
    let d = k.d.clone();
    let imp = &d.dpi.imports[i];
    let fp = import_fn(i, &imp.c_name)?;
    let (th, scope) = import_cache(i, imp)?;
    let mut f = marshal(k, &imp.args);
    let site = call_site(k, imp);
    let _ = k.out.flush();
    {
        let _c = CtxGuard::new(scope, i, site);
        let _k = KGuard::new(k);
        let _v = if k.vpi_on { Some(crate::vpi::kernel_guard(k)) } else { None };
        unsafe { th(fp as *const c_void, f.slots.as_ptr(), &mut f.ret) };
    }
    flush_c();
    take_err()?;
    unmarshal(k, &imp.args, &imp.ret, &f);
    Ok(())
}

// ------------------------------------------------------------------ calls from C (exports)

/// raw pointers handed between threads (only one of them runs at a time)
struct SendBox<T>(T);
unsafe impl<T> Send for SendBox<T> {}

/// a request of a coroutine to the simulation thread
enum Req {
    /// call the export with C name index idx with these arguments (scope of the caller)
    Call(usize, SendBox<*mut *mut c_void>, Option<usize>),
    /// the C function returned (its frame, with the outputs, and the
    /// disable state of the coroutine)
    Done(SendBox<Box<Frame>>, u8),
    /// the C code panicked or failed
    Fail(String),
}

struct Link {
    to_main: Sender<Req>,
    /// the result of an exported task: 0, or 1 when the import was disabled
    from_main: Receiver<c_int>,
}

struct Co {
    to_co: Sender<c_int>,
    from_co: Receiver<Req>,
    import: usize,
    /// the SystemVerilog thread that called the import
    owner: Option<u32>,
    /// a pending exported task call: entry, arguments
    pending: Option<(usize, SendBox<*mut *mut c_void>)>,
}

/// the export entry called as C name `idx` in scope `scope`
fn export_entry(idx: usize, scope: Option<usize>) -> Option<usize> {
    let scope = scope.and_then(scope_name);
    MAIN.with(|m| {
        let m = m.borrow();
        let ents = m.exports.get(idx)?;
        let d = m.d.as_ref()?;
        if let Some(s) = &scope {
            if let Some(&j) = ents.iter().find(|&&j| &d.dpi.exports[j].scope == s) {
                return Some(j);
            }
        }
        ents.first().copied()
    })
}

/// the C entry of every export stub
#[no_mangle]
pub unsafe extern "C" fn talos_dpi_export(idx: c_int, p: *mut *mut c_void) -> c_int {
    let link = LINK.with(|l| l.borrow().as_ref().map(|l| (l.to_main.clone(), ())));
    if let Some((tx, ())) = link {
        // a disabled import task: exported tasks return at once (§35.9)
        if DISABLED.with(|d| d.get()) != 0 {
            return 1;
        }
        // on a coroutine: the simulation thread runs the export (after
        // what C printed so far)
        flush_c();
        let scope = cur_scope();
        if tx.send(Req::Call(idx as usize, SendBox(p), scope)).is_err() {
            return 0;
        }
        let r = LINK.with(|l| match l.borrow().as_ref() {
            Some(l) => l.from_main.recv().unwrap_or(0),
            None => 0,
        });
        if r != 0 {
            DISABLED.with(|d| d.set(1));
        }
        return r;
    }
    let j = match export_entry(idx as usize, cur_scope()) {
        Some(j) => j,
        None => {
            eprintln!("error: DPI export #{} called before the simulation started", idx);
            return 0;
        }
    };
    let kp = KERNEL.with(|c| c.get());
    if kp.is_null() {
        eprintln!("error: DPI export called outside of a call of an imported function");
        return 0;
    }
    let k = &mut *kp;
    flush_c();
    if let Err(e) = run_export(k, j, p) {
        PENDING_ERR.with(|x| {
            let mut x = x.borrow_mut();
            if x.is_none() {
                *x = Some(e);
            }
        });
    }
    0
}

/// the elements of a one-dimensional open array handle C passes to an
/// export (in increasing index order; the handle comes from an import
/// that is still running, 35.5.6.1)
unsafe fn oa_read(oa: *const OpenArray, a: &DArg, w: u32) -> Result<Vec<V>, String> {
    let mut elems = Vec::new();
    if !oa.is_null() && (*oa).nd == 1 {
        let es = (*oa).elem_size as usize;
        if es != elem_size(a.ty) {
            return Err("open array of another element type".into());
        }
        let n = (((*oa).ul[0] as i64 - (*oa).ur[0] as i64).unsigned_abs() + 1) as usize;
        for c in 0..n {
            elems.push(decode(a.ty, std::slice::from_raw_parts(((*oa).data as *const u8).add(c * es), es), w));
        }
        // the formal holds the elements left to right (7.6), as for imports
        if (*oa).ul[0] > (*oa).ur[0] {
            elems.reverse();
        }
    }
    Ok(elems)
}

/// write the elements of an open array formal of an export back into
/// the handle C passed (at most as many as the handle holds)
unsafe fn oa_write(oa: *const OpenArray, a: &DArg, w: u32, q: &[V], strs: &mut Vec<CString>) {
    if oa.is_null() || (*oa).nd != 1 || (*oa).elem_size as usize != elem_size(a.ty) {
        return;
    }
    let es = (*oa).elem_size as usize;
    let n = (((*oa).ul[0] as i64 - (*oa).ur[0] as i64).unsigned_abs() + 1) as usize;
    let desc = (*oa).ul[0] > (*oa).ur[0];
    for (c, x) in q.iter().take(n).enumerate() {
        let c = if desc { n - 1 - c } else { c };
        encode(a.ty, x, w, std::slice::from_raw_parts_mut(((*oa).data as *mut u8).add(c * es), es), strs);
    }
}

/// run export entry j on the simulation thread with C arguments p
unsafe fn run_export(k: &mut Kernel, j: usize, p: *mut *mut c_void) -> Result<(), String> {
    let d = k.d.clone();
    let e = &d.dpi.exports[j];
    let mut vals = Vec::new();
    for (i, a) in e.args.iter().enumerate() {
        let ptr = *p.add(i + 1) as *const u8;
        match a.arr {
            DArr::Fixed(l, r) => {
                // a C array: element c is the element at offset c (increasing index)
                let n = ((l - r).unsigned_abs() + 1) as usize;
                let (w, es) = (k.d.vars[a.var as usize].w, elem_size(a.ty));
                if a.dir != "output" && !ptr.is_null() {
                    for c in 0..n {
                        let x = decode(a.ty, std::slice::from_raw_parts(ptr.add(c * es), es), w);
                        k.put(a.var, c, x);
                    }
                }
                if a.dir != "output" {
                    vals.push(crate::cont::AV::V(k.get(a.var, 0)));
                }
                continue;
            }
            DArr::Open => {
                if a.dir == "output" {
                    continue;
                }
                let elems = oa_read(ptr as *const OpenArray, a, elem_w(k, a)).map_err(|m| format!("DPI export {}: argument {}: {}", e.sv_name, a.name, m))?;
                vals.push(crate::cont::AV::O(crate::heap::Obj::Seq(elems.into())));
                continue;
            }
            _ => {}
        }
        if a.dir == "output" {
            continue;
        }
        let w = k.d.vars[a.var as usize].w;
        let b = std::slice::from_raw_parts(ptr, elem_size(a.ty));
        vals.push(crate::cont::AV::V(decode(a.ty, b, w)));
    }
    let _ = k.out.flush();
    let _c = CtxGuard::new(scope_id(&e.scope), usize::MAX, 0);
    let (fl, r, outs) = Ev::new(k).call_formals(e.func, vals)?;
    if fl == Flow::Finish {
        k.finished = true;
    }
    let mut strs = Vec::new();
    let mut oi = outs.into_iter();
    for (i, a) in e.args.iter().enumerate() {
        if a.dir == "input" {
            continue;
        }
        let out = oi.next();
        let ptr = *p.add(i + 1) as *mut u8;
        if ptr.is_null() {
            continue;
        }
        match (a.arr, out) {
            (DArr::Fixed(l, r), _) => {
                let n = ((l - r).unsigned_abs() + 1) as usize;
                let (w, es) = (k.d.vars[a.var as usize].w, elem_size(a.ty));
                for c in 0..n {
                    let x = k.get(a.var, c);
                    encode(a.ty, &x, w, std::slice::from_raw_parts_mut(ptr.add(c * es), es), &mut strs);
                }
            }
            (DArr::Open, Some(crate::cont::AV::O(crate::heap::Obj::Seq(q)))) => {
                let q: Vec<V> = q.into_iter().collect();
                oa_write(ptr as *const OpenArray, a, elem_w(k, a), &q, &mut strs);
            }
            (DArr::None, Some(crate::cont::AV::V(v))) => {
                let w = k.d.vars[a.var as usize].w;
                let b = std::slice::from_raw_parts_mut(ptr, elem_size(a.ty));
                encode(a.ty, &v, w, b, &mut strs);
            }
            _ => {}
        }
    }
    if let (Some((t, _, rv)), Some(v)) = (e.ret, r) {
        if !(*p).is_null() {
            let w = k.d.vars[rv as usize].w;
            let b = std::slice::from_raw_parts_mut(*p as *mut u8, elem_size(t));
            encode(t, &v, w, b, &mut strs);
        }
    }
    keep_strings(strs);
    Ok(())
}

/// strings handed to C stay valid for a while (until 64 more are handed out)
fn keep_strings(s: Vec<CString>) {
    thread_local! {
        static KEEP: RefCell<std::collections::VecDeque<CString>> = const { RefCell::new(std::collections::VecDeque::new()) };
    }
    KEEP.with(|k| {
        let mut k = k.borrow_mut();
        k.extend(s);
        while k.len() > 64 {
            k.pop_front();
        }
    });
}

// ------------------------------------------------------------------ coroutines (imported tasks)

enum Step {
    Pending,
    Done(Box<Frame>),
}

/// run a coroutine until it finishes or asks for an exported task
fn drive(k: &mut Kernel, co: &mut Co) -> Result<Step, String> {
    loop {
        let req = co.from_co.recv().map_err(|_| "DPI coroutine ended unexpectedly".to_string())?;
        match req {
            Req::Done(f, _) => return Ok(Step::Done(f.0)),
            Req::Fail(e) => return Err(e),
            Req::Call(idx, p, scope) => {
                let j = match export_entry(idx, scope) {
                    Some(j) => j,
                    None => return Err(format!("DPI export #{} not found", idx)),
                };
                if k.d.dpi.exports[j].is_task {
                    co.pending = Some((j, p));
                    return Ok(Step::Pending);
                }
                let r = {
                    let _k = KGuard::new(k);
                    unsafe { run_export(k, j, p.0) }
                };
                let _ = co.to_co.send(0);
                r?;
            }
        }
    }
}

fn co_finish(k: &mut Kernel, i: usize, f: &Frame) -> Result<(), String> {
    let d = k.d.clone();
    let imp = &d.dpi.imports[i];
    unmarshal(k, &imp.args, &imp.ret, f);
    Ok(())
}

fn co_start(k: &mut Kernel, i: usize, cv: VarId) -> Result<(), String> {
    let d = k.d.clone();
    let imp = &d.dpi.imports[i];
    let fp = import_fn(i, &imp.c_name)?;
    let th = thunk(&sig_of(&imp.args, &imp.ret, imp.is_task))?;
    let f = Box::new(marshal(k, &imp.args));
    let (to_main, from_co) = channel::<Req>();
    let (to_co, from_main) = channel::<c_int>();
    let scope = scope_id(&imp.scope);
    let site = call_site(k, imp);
    let fb = SendBox((f, fp));
    let _ = k.out.flush();
    let tx = to_main.clone();
    let r = std::thread::Builder::new().name(format!("dpi:{}", imp.c_name)).stack_size(16 << 20).spawn(move || {
        let fb = fb;
        let (mut f, fp) = fb.0;
        LINK.with(|l| *l.borrow_mut() = Some(Link { to_main: tx.clone(), from_main }));
        CTX.with(|c| c.borrow_mut().push((scope, i, site)));
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { th(fp as *const c_void, f.slots.as_ptr(), &mut f.ret) }));
        flush_c();
        match r {
            Ok(()) => {
                let _ = tx.send(Req::Done(SendBox(f), DISABLED.with(|d| d.get())));
            }
            Err(_) => {
                let _ = tx.send(Req::Fail("DPI import task panicked".into()));
            }
        }
    });
    r.map_err(|e| format!("cannot start a DPI coroutine: {}", e))?;
    let mut co = Co { to_co, from_co, import: i, owner: k.current_thread(), pending: None };
    match drive(k, &mut co)? {
        Step::Done(f) => {
            flush_c();
            take_err()?;
            co_finish(k, i, &f)?;
            k.put(cv, 0, V::zero(64));
        }
        Step::Pending => {
            let id = MAIN.with(|m| {
                let mut m = m.borrow_mut();
                match m.cos.iter().position(|c| c.is_none()) {
                    Some(p) => {
                        m.cos[p] = Some(co);
                        p
                    }
                    None => {
                        m.cos.push(Some(co));
                        m.cos.len() - 1
                    }
                }
            });
            k.put(cv, 0, V::from_u64(64, id as u64 + 1));
        }
    }
    Ok(())
}

fn co_get(k: &mut Kernel, cv: VarId) -> Option<usize> {
    let h = k.get(cv, 0).lo() as usize;
    if h == 0 {
        None
    } else {
        Some(h - 1)
    }
}

/// `$__dpi_co_req(co)`: the export entry + 1 a coroutine waits for, 0 when done
pub fn co_req(k: &mut Kernel, args: &[Expr]) -> Result<V, String> {
    let cv = match args.first().map(|e| &e.k) {
        Some(EK::Var(v)) => *v,
        _ => return Err("bad DPI call".into()),
    };
    let r = match co_get(k, cv) {
        Some(id) => MAIN.with(|m| m.borrow().cos.get(id).and_then(|c| c.as_ref()).and_then(|c| c.pending.as_ref().map(|p| p.0 as u64 + 1)).unwrap_or(0)),
        None => 0,
    };
    Ok(V::from_u64(32, r))
}

/// copy the arguments of the pending exported task call into its staging variables
fn co_args(k: &mut Kernel, cv: VarId) -> Result<(), String> {
    let id = co_get(k, cv).ok_or("no DPI coroutine")?;
    let (j, p) = MAIN.with(|m| m.borrow().cos[id].as_ref().and_then(|c| c.pending.as_ref().map(|p| (p.0, p.1 .0)))).ok_or("no pending DPI export call")?;
    let d = k.d.clone();
    let e = &d.dpi.exports[j];
    for (i, (a, &sv)) in e.args.iter().zip(e.stage.iter()).enumerate() {
        let w = k.d.vars[sv as usize].w;
        if a.arr == DArr::Open {
            // an open array handle: staged in a dynamic array
            let elems = if a.dir == "output" {
                Vec::new()
            } else {
                unsafe { oa_read(*p.add(i + 1) as *const OpenArray, a, elem_w(k, a)) }.map_err(|m| format!("DPI export {}: argument {}: {}", e.sv_name, a.name, m))?
            };
            set_cont_elems(k, sv, elems);
            continue;
        }
        if let DArr::Fixed(l, r) = a.arr {
            // a C array: element c is the element at offset c
            let n = ((l - r).unsigned_abs() + 1) as usize;
            let es = elem_size(a.ty);
            for c in 0..n {
                let v = if a.dir == "output" {
                    k.d.vars[sv as usize].init.clone()
                } else {
                    let b = unsafe { std::slice::from_raw_parts((*p.add(i + 1) as *const u8).add(c * es), es) };
                    decode(a.ty, b, w)
                };
                k.put(sv, c, v);
            }
            continue;
        }
        let v = if a.dir == "output" {
            k.d.vars[sv as usize].init.clone()
        } else {
            let b = unsafe { std::slice::from_raw_parts(*p.add(i + 1) as *const u8, elem_size(a.ty)) };
            decode(a.ty, b, w)
        };
        k.put(sv, 0, v);
    }
    Ok(())
}

/// the exported task returned: hand its outputs to the coroutine and run it on
fn co_resume(k: &mut Kernel, cv: VarId) -> Result<(), String> {
    let id = co_get(k, cv).ok_or("no DPI coroutine")?;
    let mut co = MAIN.with(|m| m.borrow_mut().cos[id].take()).ok_or("no DPI coroutine")?;
    let (j, p) = co.pending.take().ok_or("no pending DPI export call")?;
    let d = k.d.clone();
    let e = &d.dpi.exports[j];
    let mut strs = Vec::new();
    for (i, (a, &sv)) in e.args.iter().zip(e.stage.iter()).enumerate() {
        if a.dir == "input" {
            continue;
        }
        let w = k.d.vars[sv as usize].w;
        if a.arr == DArr::Open {
            let q = cont_elems(k, sv);
            unsafe { oa_write(*p.0.add(i + 1) as *const OpenArray, a, elem_w(k, a), &q, &mut strs) };
            continue;
        }
        if let DArr::Fixed(l, r) = a.arr {
            let n = ((l - r).unsigned_abs() + 1) as usize;
            let es = elem_size(a.ty);
            for c in 0..n {
                let v = k.get(sv, c);
                let b = unsafe { std::slice::from_raw_parts_mut((*p.0.add(i + 1) as *mut u8).add(c * es), es) };
                encode(a.ty, &v, w, b, &mut strs);
            }
            continue;
        }
        let v = k.get(sv, 0);
        let b = unsafe { std::slice::from_raw_parts_mut(*p.0.add(i + 1) as *mut u8, elem_size(a.ty)) };
        encode(a.ty, &v, w, b, &mut strs);
    }
    keep_strings(strs);
    let _ = k.out.flush();
    let _ = co.to_co.send(0);
    match drive(k, &mut co)? {
        Step::Done(f) => {
            flush_c();
            take_err()?;
            co_finish(k, co.import, &f)?;
            k.put(cv, 0, V::zero(64));
        }
        Step::Pending => {
            MAIN.with(|m| m.borrow_mut().cos[id] = Some(co));
        }
    }
    Ok(())
}

/// SystemVerilog thread `tid` was killed (disable fork, process::kill):
/// an imported task it was running, suspended in an exported task, is
/// disabled (§35.9): the exported task returns 1 to C, which acknowledges
/// with svAckDisabledState and returns 1; its outputs are not copied back
pub fn thread_killed(k: &mut Kernel, tid: u32) {
    loop {
        let co = MAIN.with(|m| {
            let mut m = m.borrow_mut();
            let i = m.cos.iter().position(|c| c.as_ref().is_some_and(|c| c.owner == Some(tid)))?;
            m.cos[i].take()
        });
        let Some(co) = co else { return };
        let d = k.d.clone();
        let name = d.dpi.imports[co.import].sv_name.clone();
        let _ = k.out.flush();
        let _ = co.to_co.send(1);
        let r = loop {
            match co.from_co.recv() {
                Ok(Req::Done(f, st)) => break Some((f.0.ret as u32 as c_int, st)),
                Ok(Req::Call(..)) => {
                    // a function call of a disabled import: not run
                    let _ = co.to_co.send(1);
                }
                Ok(Req::Fail(e)) => {
                    let _ = writeln!(k.out, "error: DPI import task {}: {}", name, e);
                    break None;
                }
                Err(_) => break None,
            }
        };
        flush_c();
        if let Some((ret, st)) = r {
            if st != 2 {
                let _ = writeln!(k.out, "error: DPI import task {} was disabled but did not call svAckDisabledState", name);
            } else if ret != 1 {
                let _ = writeln!(k.out, "error: DPI import task {} was disabled but did not return 1", name);
            }
        }
    }
}

/// a DPI import task is suspended in an exported task
pub fn has_coroutines() -> bool {
    MAIN.with(|m| m.borrow().cos.iter().any(|c| c.is_some()))
}

// ------------------------------------------------------------------ svdpi.h (the part that needs the simulator)

pub type SvScope = *mut c_void;

fn to_scope(id: Option<usize>) -> SvScope {
    match id {
        Some(i) => (i + 1) as SvScope,
        None => std::ptr::null_mut(),
    }
}

fn of_scope(s: SvScope) -> Option<usize> {
    let i = s as usize;
    if i == 0 {
        None
    } else {
        Some(i - 1)
    }
}

#[no_mangle]
pub extern "C" fn svDpiVersion() -> *const c_char {
    c"1800-2005".as_ptr()
}

#[no_mangle]
pub extern "C" fn svGetScope() -> SvScope {
    to_scope(cur_scope())
}

#[no_mangle]
pub extern "C" fn svSetScope(s: SvScope) -> SvScope {
    CTX.with(|c| {
        let mut c = c.borrow_mut();
        match c.last_mut() {
            Some(top) => {
                let prev = top.0;
                if let Some(n) = of_scope(s) {
                    top.0 = n;
                }
                to_scope(Some(prev))
            }
            None => {
                // outside of any call: becomes the context of later calls into SV
                if let Some(n) = of_scope(s) {
                    c.push((n, usize::MAX, 0));
                }
                std::ptr::null_mut()
            }
        }
    })
}

#[no_mangle]
pub extern "C" fn svGetNameFromScope(s: SvScope) -> *const c_char {
    match of_scope(s) {
        Some(i) => SCOPES.lock().unwrap().names.get(i).map_or(std::ptr::null(), |c| c.as_ptr()),
        None => std::ptr::null(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn svGetScopeFromName(name: *const c_char) -> SvScope {
    if name.is_null() {
        return std::ptr::null_mut();
    }
    let n = CStr::from_ptr(name).to_string_lossy();
    let sc = SCOPES.lock().unwrap();
    match sc.by_name.get(n.as_ref()) {
        Some(&i) => to_scope(Some(i)),
        None => std::ptr::null_mut(),
    }
}

#[no_mangle]
pub extern "C" fn svPutUserData(s: SvScope, key: *mut c_void, data: *mut c_void) -> c_int {
    match of_scope(s) {
        Some(i) => {
            SCOPES.lock().unwrap().userdata.insert((i, key as usize), data as usize);
            0
        }
        None => -1,
    }
}

#[no_mangle]
pub extern "C" fn svGetUserData(s: SvScope, key: *mut c_void) -> *mut c_void {
    match of_scope(s) {
        Some(i) => SCOPES.lock().unwrap().userdata.get(&(i, key as usize)).copied().unwrap_or(0) as *mut c_void,
        None => std::ptr::null_mut(),
    }
}

/// file and line of the call of the running context import (§35.5.3)
#[no_mangle]
pub unsafe extern "C" fn svGetCallerInfo(file: *mut *const c_char, line: *mut c_int) -> c_int {
    let (imp, site) = match CTX.with(|c| c.borrow().last().map(|x| (x.1, x.2))) {
        Some((i, site)) if i != usize::MAX => (i, site),
        _ => return 0,
    };
    let info = MAIN.with(|m| {
        let m = m.borrow();
        let d = m.d.as_ref()?;
        let i = d.dpi.imports.get(imp)?;
        let (f, l) = if site != 0 { ((site >> 32) as usize, site as u32) } else { (i.loc.file as usize, i.loc.line) };
        Some((d.files.get(f).cloned().unwrap_or_default(), l))
    });
    match info {
        Some((f, l)) => {
            thread_local! {
                static FILES: RefCell<HashMap<String, CString>> = RefCell::new(HashMap::new());
            }
            let p = FILES.with(|x| x.borrow_mut().entry(f.clone()).or_insert_with(|| CString::new(f).unwrap_or_default()).as_ptr());
            if !file.is_null() {
                *file = p;
            }
            if !line.is_null() {
                *line = l as c_int;
            }
            1
        }
        None => 0,
    }
}

/// the running import task was disabled while in an exported task (§35.9)
#[no_mangle]
pub extern "C" fn svIsDisabledState() -> c_int {
    (DISABLED.with(|d| d.get()) == 1) as c_int
}

#[no_mangle]
pub extern "C" fn svAckDisabledState() {
    DISABLED.with(|d| {
        if d.get() == 1 {
            d.set(2)
        }
    });
}

fn keep_exports() -> usize {
    #[allow(unused_mut)]
    let mut v: Vec<usize> = vec![
        talos_dpi_export as *const () as usize,
        svDpiVersion as *const () as usize,
        svGetScope as *const () as usize,
        svSetScope as *const () as usize,
        svGetNameFromScope as *const () as usize,
        svGetScopeFromName as *const () as usize,
        svPutUserData as *const () as usize,
        svGetUserData as *const () as usize,
        svGetCallerInfo as *const () as usize,
        svIsDisabledState as *const () as usize,
        svAckDisabledState as *const () as usize,
    ];
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    v.push(talos_dpi_export_regs as *const () as usize);
    v.iter().chain(&svdpi::exports()).sum::<usize>() + unsafe { talos_dpi_c_anchor() } as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let mut s = Vec::new();
        for (t, w, v) in [
            (DTy::Int, 32, V::N(0xdeadbeef, 0)),
            (DTy::Byte, 8, V::N(0x80, 0)),
            (DTy::BitVec(70), 70, V::from_words(70, &[0x1234_5678_9abc_def0, 0x2a], &[0, 0])),
            (DTy::LogicVec(40), 40, V::from_words(40, &[0xff_0000_ffff], &[0x0f_0000_00f0])),
            (DTy::Logic, 1, V::N(1, 1)),
        ] {
            let mut b = vec![0u8; elem_size(t)];
            encode(t, &v, w, &mut b, &mut s);
            assert_eq!(decode(t, &b, w), v);
        }
    }
}
