//! Elaboration of DPI-C imports and exports (IEEE 1800-2017 chapter 35).
//!
//! A child module of `elab`. An imported function or task becomes an
//! ordinary IR function whose body is `$__dpi(k)`: the kernel marshals the
//! formals to C, calls the C function and writes back outputs and the
//! result (see dpi.rs). Unpacked array formals become dynamic arrays (the
//! C side sees a C array or an open array handle). Imports are automatic,
//! so C may re-enter SystemVerilog through exports recursively.
//!
//! An export records the function's id and argument types. When the design
//! exports tasks, imported tasks run their C code as a coroutine (on a
//! thread of its own) and their body becomes a dispatch loop: C asking for
//! an exported task suspends the coroutine, the SystemVerilog thread calls
//! the task (which may consume time) through staging variables, and the
//! coroutine resumes with its outputs.

use super::*;
use crate::dpi::{DArg, DArr, DExport, DImport, DTy};

#[derive(Default)]
pub struct DpiCtx {
    /// import declarations by prototype (the FEntry definition)
    imports: HashMap<usize, Rc<ast::DpiImport>>,
}

impl DpiCtx {
    pub fn import_of(&self, def: &Rc<ast::Func>) -> Option<Rc<ast::DpiImport>> {
        self.imports.get(&(Rc::as_ptr(def) as usize)).cloned()
    }
}

/// a formal with an open packed dimension `bit []` / `logic []`
fn packed_open(dt: &ast::DataType) -> bool {
    dt.packed.iter().any(|(m, _)| matches!(&m.k, AK::Id(n) if n == "$open"))
}

/// a formal passed by reference to its actual variable (DArr::Ref):
/// several unpacked dimensions or an open packed dimension
fn by_ref(a: &ast::FuncArg) -> bool {
    a.udims.len() > 1 || packed_open(&a.dt)
}

/// a formal with one open unpacked dimension (DArr::Open)
fn open1(a: &ast::FuncArg) -> bool {
    !by_ref(a) && matches!(a.udims.as_slice(), [UDim::Dyn])
}

fn scope_name(sc: &ScopeRef) -> String {
    let p = sc.borrow().path.clone();
    if p.is_empty() {
        "$unit".into()
    } else {
        p
    }
}

impl Elab {
    /// phase A: an import declaration is a function / task symbol
    pub(super) fn dpi_import_decl(&mut self, sc: &ScopeRef, di: &Rc<ast::DpiImport>) -> R<()> {
        let def = Rc::new(di.func.clone());
        self.dpi.imports.insert(Rc::as_ptr(&def) as usize, di.clone());
        let fe = Rc::new(RefCell::new(FEntry { def, scope: sc.clone(), id: None, cls: None, is_static: false, slot: None, pure_: false, body: None }));
        self.declare(sc, &di.func.name, Sym::Func(fe), di.loc)
    }

    /// the DPI type of a formal or result of declared type `dt` (resolved: `t`)
    fn dpi_ty(&mut self, sc: &ScopeRef, dt: &ast::DataType, t: &Ty, what: &str, l: Loc) -> R<(DTy, bool)> {
        // chandle is a keyword (a base type) or, in older parses, a name
        if matches!(dt.kind, TypeKind::Base("chandle")) && dt.packed.is_empty() {
            return Ok((DTy::Chandle, false));
        }
        if let TypeKind::Named(None, n) = &dt.kind {
            match n.as_str() {
                "chandle" => return Ok((DTy::Chandle, false)),
                "shortreal" => return Ok((DTy::ShortReal, true)),
                _ => {}
            }
        }
        match t.kind {
            VKind::Real => return Ok((DTy::Real, true)),
            VKind::Str => return Ok((DTy::Str, false)),
            VKind::Logic => {}
            _ => return err(l, format!("{}: type not supported in DPI", what)),
        }
        if t.cont.is_some() || t.cls.is_some() {
            return err(l, format!("{}: type not supported in DPI", what));
        }
        // Annex H maps by the declared base type (through enums and
        // typedefs): the C integer types and svBit / svLogic for the
        // integer atoms and scalars, svBitVecVal / svLogicVecVal arrays for
        // every packed vector, `bit [7:0]` included
        let int_of = |w: u32| match w {
            8 => Some(DTy::Byte),
            16 => Some(DTy::ShortInt),
            32 => Some(DTy::Int),
            64 => Some(DTy::LongInt),
            _ => None,
        };
        let ty = match self.dpi_scalar(sc, dt, 0) {
            Some(Some(ty)) => Some(ty),
            Some(None) => None,
            // a type parameter: no declaration to go by
            None if t.two && t.strukt.is_none() && t.enm.is_none() && t.s && int_of(t.w).is_some() => int_of(t.w),
            None if t.w == 1 && t.strukt.is_none() => Some(if t.two { DTy::Bit } else { DTy::Logic }),
            None => None,
        };
        let ty = match ty {
            Some(ty) => ty,
            None if t.two => DTy::BitVec(t.w),
            None => DTy::LogicVec(t.w),
        };
        Ok((ty, t.s))
    }

    /// the DPI type of a declared type that is an integer atom (byte,
    /// shortint, int, longint) or a scalar bit / logic, through enum base
    /// types and typedefs: Some(None) for packed vectors, structs and the
    /// rest; None when a named type has no typedef declaration (a type
    /// parameter)
    fn dpi_scalar(&mut self, sc: &ScopeRef, dt: &ast::DataType, depth: u32) -> Option<Option<DTy>> {
        if !dt.packed.is_empty() || depth > 32 {
            return Some(None);
        }
        Some(match &dt.kind {
            TypeKind::Base(b) => match *b {
                "byte" => Some(DTy::Byte),
                "shortint" => Some(DTy::ShortInt),
                "int" => Some(DTy::Int),
                "longint" => Some(DTy::LongInt),
                "bit" => Some(DTy::Bit),
                "logic" | "reg" => Some(DTy::Logic),
                _ => None,
            },
            TypeKind::Implicit => Some(DTy::Logic),
            TypeKind::Enum(None, _) => Some(DTy::Int),
            TypeKind::Enum(Some(b), _) => return self.dpi_scalar(sc, b, depth + 1),
            TypeKind::Named(pkg, n) => {
                let sym = match pkg {
                    Some(p) => self.scoped_lookup(sc, p, n, dt.loc).ok().flatten(),
                    None => lookup_type(sc, n),
                };
                let (tdt, tsc) = match sym {
                    Some(Sym::Type(t)) => {
                        let (_, tdt, tsc) = self.typedef_decls.get(&Rc::as_ptr(&t))?;
                        (tdt.clone(), tsc.clone())
                    }
                    _ => return Some(None),
                };
                return self.dpi_scalar(&tsc, &tdt, depth + 1);
            }
            _ => None,
        })
    }

    /// the IR function of an import: formals, result and the `$__dpi` body
    pub(super) fn dpi_import_ir(&mut self, di: &ast::DpiImport, def: &Rc<ast::Func>, fscope: &ScopeRef, fsc: &ScopeRef, id: FuncId) -> R<()> {
        let l = di.loc;
        let k = self.d.dpi.imports.len();
        let saved_auto = self.auto_locals.replace(Vec::new());
        let r = (|| -> R<DImport> {
            let ret = match &def.rtype {
                Some(t) => {
                    let rt = self.resolve_type(fscope, t)?;
                    let (ty, s) = self.dpi_ty(fscope, t, &rt, &format!("result of {}", def.name), l)?;
                    let ok = match ty {
                        DTy::BitVec(w) => w <= 32,
                        DTy::LogicVec(_) => false,
                        _ => true,
                    };
                    if !ok {
                        return err(l, format!("DPI import {}: result type must be a small integer, real, chandle, string, bit or logic", def.name));
                    }
                    let v = self.make_var(fsc, &def.name, &rt, vec![], false, l);
                    fsc.borrow_mut().tbl.insert(def.name.clone(), Sym::Var(v));
                    Some((ty, s, v))
                }
                None => None,
            };
            let mut args = Vec::new();
            for a in &def.args {
                if by_ref(a) {
                    // the actual variable itself is accessed (its id in a hidden input)
                    let popen = packed_open(&a.dt);
                    let mut dt = a.dt.clone();
                    if popen {
                        dt.packed.clear();
                    }
                    let et = self.resolve_type(fscope, &dt)?;
                    let (ty, s) = self.dpi_ty(fscope, &dt, &et, &format!("argument {} of {}", a.name, def.name), l)?;
                    let ty = match ty {
                        DTy::Bit if popen => DTy::BitVec(0),
                        DTy::Logic if popen => DTy::LogicVec(0),
                        _ if popen => return err(l, format!("DPI import {}: argument {}: an open packed dimension needs bit or logic", def.name, a.name)),
                        t => t,
                    };
                    for u in &a.udims {
                        if !matches!(u, UDim::Dyn | UDim::Range(..) | UDim::Size(_)) {
                            return err(l, format!("DPI import {}: argument {}: unsupported unpacked dimension", def.name, a.name));
                        }
                    }
                    let t = Rc::new(Ty::bits(64, false, true));
                    let v = self.make_var(fsc, &a.name, &t, vec![], false, l);
                    self.declare(fsc, &a.name, Sym::Var(v), l)?;
                    args.push(DArg { name: a.name.clone(), dir: a.dir, ty, signed: s, arr: DArr::Ref, var: v, range: None, popen });
                    continue;
                }
                let arr = match a.udims.as_slice() {
                    [] => DArr::None,
                    [UDim::Dyn] => DArr::Open,
                    [UDim::Range(x, y)] => DArr::Fixed(self.const_int(fscope, x)?, self.const_int(fscope, y)?),
                    [UDim::Size(x)] => DArr::Fixed(0, self.const_int(fscope, x)? - 1),
                    _ => return err(l, format!("DPI import {}: argument {}: unsupported unpacked dimension", def.name, a.name)),
                };
                let et = self.resolve_type(fscope, &a.dt)?;
                let (ty, s) = self.dpi_ty(fscope, &a.dt, &et, &format!("argument {} of {}", a.name, def.name), l)?;
                // array formals are dynamic arrays; C writes into a copy of the actual
                let ud: Vec<UDim> = if arr == DArr::None { vec![] } else { vec![UDim::Dyn] };
                let (t, uds) = self.decl_type(fscope, &a.dt, &ud, l)?;
                let v = self.make_var(fsc, &a.name, &t, uds, false, l);
                self.declare(fsc, &a.name, Sym::Var(v), l)?;
                let dir = if arr != DArr::None && a.dir == "output" { "inout" } else { a.dir };
                args.push(DArg { name: a.name.clone(), dir, ty, signed: s, arr, var: v, range: None, popen: false });
            }
            // open arrays: a hidden input after the formals carries the
            // actual's range (Ref: the actual variable), then one the call
            // site (see bind_args / dpi_range_arg)
            for a in args.iter_mut().filter(|a| matches!(a.arr, DArr::Open | DArr::Ref)) {
                let t = Rc::new(Ty::bits(64, false, true));
                a.range = Some(self.make_var(fsc, &format!("$range_{}", a.name), &t, vec![], false, l));
            }
            let caller = self.make_var(fsc, "$caller", &Rc::new(Ty::bits(64, false, true)), vec![], false, l);
            Ok(DImport {
                c_name: di.c_name.clone(),
                sv_name: def.name.clone(),
                func: id,
                args,
                ret,
                context: di.context,
                pure_: di.pure_,
                is_task: def.is_task,
                scope: scope_name(fscope),
                loc: l,
                co: None,
                caller: Some(caller),
            })
        })();
        let extra = std::mem::replace(&mut self.auto_locals, saved_auto).unwrap_or_default();
        let imp = r?;
        {
            let f = &mut self.d.funcs[id as usize];
            f.ret = imp.ret.map(|r| r.2);
            // Ref formals are dummy inputs: C accesses the actual itself
            f.args = imp
                .args
                .iter()
                .map(|a| (if a.arr == DArr::Ref { "input" } else { a.dir }, a.var))
                .chain(imp.args.iter().filter_map(|a| a.range.map(|r| ("input", r))))
                .chain(imp.caller.map(|c| ("input", c)))
                .collect();
            f.locals = extra.into_iter().filter(|v| !imp.args.iter().any(|a| a.var == *v || a.range == Some(*v)) && imp.ret.map(|r| r.2) != Some(*v) && imp.caller != Some(*v)).collect();
            f.automatic = true;
            f.body = Stmt::Sys("$__dpi".into(), vec![SysArg::E(Expr::int32(k as i64))], Rc::from(scope_name(fscope).as_str()), l);
        }
        for v in imp.ret.iter().map(|r| r.2).chain(imp.args.iter().map(|a| a.var)).chain(imp.args.iter().filter_map(|a| a.range)).chain(imp.caller) {
            self.d.vars[v as usize].automatic = true;
        }
        self.d.dpi.imports.push(imp);
        Ok(())
    }

    /// the input expression of formal `k` of a call of an import when it
    /// is not the actual itself: the dummy input of a Ref formal, and the
    /// hidden inputs after the formals: per open array / Ref formal the
    /// range of the actual if it is a fixed-size array ((left << 32) |
    /// right as 32-bit values, 0 for containers, indexed from 0) / the
    /// actual variable (id + 1), then the call site ((file << 32) | line)
    pub(super) fn dpi_range_arg(&mut self, sc: &ScopeRef, def: &Rc<ast::Func>, k: usize, args: &[Option<ast::Expr>], l: Loc) -> R<Option<Expr>> {
        if self.dpi.import_of(def).is_none() {
            return Ok(None);
        }
        if k < def.args.len() {
            if by_ref(&def.args[k]) {
                return Ok(Some(Expr::konst(64, false, V::zero(64))));
            }
            return Ok(None);
        }
        if k == def.args.len() && args.len() > def.args.len() {
            return err(l, format!("too many arguments to {}", def.name));
        }
        let hidden: Vec<usize> = (0..def.args.len()).filter(|&j| open1(&def.args[j]) || by_ref(&def.args[j])).collect();
        let j = match hidden.get(k - def.args.len()) {
            Some(&j) => j,
            None => {
                let site = ((l.file as u64) << 32) | l.line as u64;
                return Ok(Some(Expr::konst(64, false, V::from_u64(64, site))));
            }
        };
        let mut r = 0u64;
        if by_ref(&def.args[j]) {
            let fa = &def.args[j];
            let v = match args.get(j) {
                Some(Some(x)) => match self.whole_array(sc, x)? {
                    Some(v) => Some(v),
                    None => match self.expr(sc, x)?.k {
                        EK::Var(v) => Some(v),
                        _ => None,
                    },
                },
                _ => None,
            };
            let v = match v {
                Some(v) if self.d.vars[v as usize].ct.is_none() && self.d.vars[v as usize].kind == VKind::Logic => v,
                _ => return err(l, format!("argument {} of {}: the actual must be a variable (a fixed-size array for unpacked dimensions)", fa.name, def.name)),
            };
            if self.d.vars[v as usize].udims.len() != fa.udims.len() {
                return err(l, format!("argument {} of {}: the actual has {} unpacked dimensions, the formal {}", fa.name, def.name, self.d.vars[v as usize].udims.len(), fa.udims.len()));
            }
            if fa.dir != "input" {
                // C may write x / z into it (kept four-state with --two-state)
                self.d.four_state.push(v);
            }
            r = v as u64 + 1;
        } else if let Some(Some(x)) = args.get(j) {
            if let Some(v) = self.whole_array(sc, x)? {
                if let Some(&(l, rr)) = self.d.vars[v as usize].udims.first() {
                    r = ((l as i32 as u32 as u64) << 32) | (rr as i32 as u32 as u64);
                }
            }
        }
        Ok(Some(Expr::konst(64, false, V::from_u64(64, r))))
    }

    /// `export "DPI-C" [c_name =] function / task name;` (end of the scope)
    pub(super) fn dpi_export(&mut self, sc: &ScopeRef, c_name: &str, name: &str, is_task: bool, l: Loc) -> R<()> {
        let fe = match sc.borrow().tbl.get(name) {
            Some(Sym::Func(fe)) => fe.clone(),
            _ => return err(l, format!("DPI export: no function or task {} in this scope", name)),
        };
        if fe.borrow().def.is_task != is_task {
            return err(l, format!("DPI export: {} is not a {}", name, if is_task { "task" } else { "function" }));
        }
        if self.dpi.import_of(&fe.borrow().def).is_some() {
            return err(l, format!("DPI export: {} is an imported {}", name, if is_task { "task" } else { "function" }));
        }
        let def = fe.borrow().def.clone();
        let fscope = fe.borrow().scope.clone();
        let fid = self.func_ir(&fe)?;
        let func = self.d.funcs[fid as usize].clone();
        let ret = match (&def.rtype, func.ret) {
            (Some(t), Some(rv)) => {
                let rt = self.var_ty[rv as usize].clone();
                let (ty, s) = self.dpi_ty(&fscope, t, &rt, &format!("result of {}", name), l)?;
                if matches!(ty, DTy::BitVec(w) if w > 32) || matches!(ty, DTy::LogicVec(_)) {
                    return err(l, format!("DPI export {}: result type must be a small integer, real, chandle, string, bit or logic", name));
                }
                Some((ty, s, rv))
            }
            _ => None,
        };
        let mut args = Vec::new();
        for (a, (dir, v)) in def.args.iter().zip(func.args.iter()) {
            // unpacked arrays: one dimension, sized (a C array) or open (an
            // svOpenArrayHandle C got from an import), in exported functions
            let arr = match a.udims.as_slice() {
                [] => DArr::None,
                [UDim::Dyn] if is_task => return err(l, format!("DPI export {}: open array argument {} of a task is not supported (use a sized array)", name, a.name)),
                [UDim::Dyn] => DArr::Open,
                [UDim::Range(..) | UDim::Size(_)] => match self.d.vars[*v as usize].udims.first() {
                    Some(&(x, y)) if self.d.vars[*v as usize].udims.len() == 1 => DArr::Fixed(x, y),
                    _ => return err(l, format!("DPI export {}: array argument {} is not supported", name, a.name)),
                },
                _ => return err(l, format!("DPI export {}: array argument {} is not supported", name, a.name)),
            };
            if arr != DArr::None && *dir != "input" && func.automatic {
                return err(l, format!("DPI export {}: array output {} of an automatic function is not supported", name, a.name));
            }
            if packed_open(&a.dt) {
                return err(l, format!("DPI export {}: argument {}: open packed dimensions are not supported", name, a.name));
            }
            // the element type of arrays
            let t = if arr == DArr::None { self.var_ty[*v as usize].clone() } else { self.resolve_type(&fscope, &a.dt)? };
            let (ty, s) = self.dpi_ty(&fscope, &a.dt, &t, &format!("argument {} of {}", a.name, name), l)?;
            args.push(DArg { name: a.name.clone(), dir, ty, signed: s, arr, var: *v, range: None, popen: false });
        }
        // staging variables of an exported task called from a coroutine
        let mut stage = Vec::new();
        if is_task {
            let ssc = new_scope(Some(sc), &format!("{}.$dpi_{}", sc.borrow().path, name));
            for a in &args {
                let t = self.var_ty[a.var as usize].clone();
                // a sized array argument is staged in an array of its own
                let ud = if matches!(a.arr, DArr::Fixed(..)) { self.d.vars[a.var as usize].udims.clone() } else { vec![] };
                let sv = self.make_var(&ssc, &a.name, &t, ud, false, l);
                stage.push(sv);
            }
        }
        let scope = scope_name(sc);
        if self.d.dpi.exports.iter().any(|e| e.c_name == c_name && e.scope == scope) {
            return err(l, format!("DPI export {} declared twice", c_name));
        }
        self.d.dpi.exports.push(DExport { c_name: c_name.to_string(), sv_name: name.to_string(), func: fid, args, ret, is_task, scope, stage, loc: l });
        Ok(())
    }

    /// once the whole design is elaborated: with exported tasks, imported
    /// tasks run C as a coroutine and dispatch the exported task calls
    pub(super) fn dpi_finalize(&mut self) -> R<()> {
        let tasks: Vec<usize> = (0..self.d.dpi.exports.len()).filter(|&j| self.d.dpi.exports[j].is_task).collect();
        if tasks.is_empty() {
            return Ok(());
        }
        let hs = new_scope(None, "$dpi");
        for k in 0..self.d.dpi.imports.len() {
            if !self.d.dpi.imports[k].is_task {
                continue;
            }
            let t = Rc::new(Ty::bits(64, false, true));
            let co = self.make_var(&hs, &format!("co{}", k), &t, vec![], false, Loc::default());
            self.d.vars[co as usize].automatic = true;
            let imp = &self.d.dpi.imports[k];
            let (fid, l) = (imp.func, imp.loc);
            let scope: Rc<str> = Rc::from(imp.scope.as_str());
            let cov = Expr::new(EK::Var(co), 64, false);
            let sys = |n: &str, a: Vec<Expr>| Stmt::Sys(n.into(), a.into_iter().map(SysArg::E).collect(), scope.clone(), l);
            let req = Expr::new(EK::Sys("$__dpi_co_req".into(), vec![cov.clone()]), 32, true);
            let mut arms = Vec::new();
            for &j in &tasks {
                let e = self.d.dpi.exports[j].clone();
                let mut ins = Vec::new();
                let mut outs = Vec::new();
                for (a, &sv) in e.args.iter().zip(e.stage.iter()) {
                    if a.dir != "output" {
                        if matches!(a.arr, DArr::Fixed(..)) {
                            // an unpacked array formal takes a dynamic array of its elements
                            let et = self.var_ty[a.var as usize].clone();
                            let t = self.cont_ty(&UD::Dyn, et, l)?;
                            let mut x = Expr::new(EK::CLit(vec![CItem::Arr(sv)]), 64, false);
                            x.ct = t.cont.as_ref().map(|c| c.ct.clone());
                            ins.push(x);
                        } else {
                            ins.push(self.var_expr(sv).0);
                        }
                    }
                    if a.dir != "input" {
                        outs.push((LV::Var(sv), a.var));
                    }
                }
                let body = Stmt::Block(
                    None,
                    vec![
                        sys("$__dpi_co_args", vec![cov.clone()]),
                        Stmt::Task(e.func, ins, outs),
                        sys("$__dpi_co_resume", vec![cov.clone()]),
                    ],
                );
                arms.push((vec![InsideItem::Val(Expr::int32(j as i64 + 1))], body));
            }
            let body = Stmt::Block(
                None,
                vec![
                    sys("$__dpi_co_start", vec![Expr::int32(k as i64), cov.clone()]),
                    Stmt::While(req.clone(), Box::new(Stmt::Case(CaseKind::Case, req, arms, Box::new(Stmt::Null)))),
                ],
            );
            let f = &mut self.d.funcs[fid as usize];
            f.locals.push(co);
            f.body = body;
            self.d.dpi.imports[k].co = Some(co);
        }
        Ok(())
    }
}
