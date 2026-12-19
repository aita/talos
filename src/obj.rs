//! Run-time support of class objects: properties, construction, virtual
//! dispatch, dynamic casts, the built-in classes mailbox and semaphore,
//! randomization switches and `%p` printing of objects.

use crate::cont::{fmt_p, CRef, AV};
use crate::eval::{to_i64, Env, Ev, Target, R};
use crate::heap::{Key, Modes, Obj};
use crate::ir::*;
use crate::value::{self as val, V};
use std::collections::VecDeque;

const NULL_MSG: &str = "null object handle dereference";

impl<'a, E: Env> Ev<'a, E> {
    /// notify waiters on heap objects
    pub fn heap_touch(&mut self) {
        if let Some(v) = self.env.heap_var() {
            self.env.touch(v);
        }
    }

    /// a new event object (see heap.rs)
    pub fn new_event(&mut self) -> u64 {
        self.env.heap().alloc(Obj::Event(0, 0))
    }

    /// a value of event type of width `w` (an event or a fixed-size array of
    /// events) referring to new event objects
    pub fn new_events(&mut self, w: u32) -> V {
        let words: Vec<u64> = (0..w.div_ceil(64)).map(|_| self.new_event()).collect();
        V::from_words(w, &words, &vec![0; words.len()])
    }

    /// `x` (of width `w`) with a new event object at each of the bit
    /// offsets `offs` (the events of a struct holding events)
    pub fn with_new_events(&mut self, x: &V, w: u32, offs: &[u32]) -> V {
        let mut x = x.clone();
        for &o in offs {
            let h = V::from_u64(64, self.new_event());
            val::set_bits(&mut x, w, o as i64, 64, &h);
        }
        x
    }

    /// a new value of variable `l`'s element type: its initial value, with
    /// new event objects for events (also those inside structs)
    pub fn fresh_elem(&mut self, l: VarId) -> V {
        let var = self.env.var(l);
        if var.kind == VKind::Event && var.ct.is_none() {
            let w = var.w;
            return self.new_events(w);
        }
        let (init, w) = (var.init.clone(), var.w);
        if var.evo.is_empty() {
            return init;
        }
        let offs = var.evo.clone();
        self.with_new_events(&init, w, &offs)
    }

    /// a new element of a container of type `ct` (events, also those inside
    /// structs, refer to new event objects)
    pub fn fresh_celem(&mut self, ct: &CTy) -> V {
        if ct.eev {
            V::from_u64(64, self.new_event())
        } else if !ct.eevo.is_empty() {
            self.with_new_events(&ct.einit, ct.ew, &ct.eevo)
        } else {
            ct.einit.clone()
        }
    }

    /// does element `k` of container `h` exist
    pub fn elem_exists(&mut self, h: u64, k: &Key) -> bool {
        match (self.env.heap().get(h), k) {
            (Some(Obj::Seq(q)), Key::Int(i)) => (*i as usize) < q.len(),
            (Some(Obj::Map(m, _)), _) => m.contains_key(k),
            _ => true,
        }
    }

    /// set an automatic variable to its initial value at the start of a call
    /// (events refer to new event objects)
    pub fn init_local(&mut self, l: VarId) {
        let n = self.env.var(l).elems();
        for o in 0..n {
            let x = self.fresh_elem(l);
            self.env.put(l, o, x);
        }
    }

    /// `-> e`: trigger event object `h` (null: no effect)
    pub fn ev_fire(&mut self, h: u64) -> R<()> {
        let t = self.env.time().wrapping_add(1);
        match self.env.heap().get_mut(h) {
            Some(Obj::Event(n, lt)) => {
                *n = n.wrapping_add(1);
                *lt = t;
            }
            _ => return Ok(()),
        }
        self.env.ev_fired(h)
    }

    /// the class of an object
    pub fn class_of(&mut self, h: u64) -> Option<u32> {
        match self.env.heap().get(h) {
            Some(Obj::Class(c, ..)) => Some(*c),
            _ => None,
        }
    }

    /// value of property `idx` of object `h`
    pub fn prop_get(&mut self, h: u64, idx: u32) -> R<V> {
        match self.env.heap().get(h) {
            Some(Obj::Class(_, f, _)) => f.get(idx as usize).cloned().ok_or_else(|| "invalid property index".to_string()),
            _ => Err(if h == 0 { NULL_MSG.to_string() } else { "invalid object handle".to_string() }),
        }
    }

    /// set property `idx` of object `h` (no notification)
    pub fn prop_set(&mut self, h: u64, idx: u32, x: V) {
        if let Some(Obj::Class(_, f, _)) = self.env.heap().get_mut(h) {
            if let Some(y) = f.get_mut(idx as usize) {
                *y = x;
            }
        }
    }

    /// write target of a property
    pub fn prop_target(&mut self, b: &Expr, idx: u32) -> R<Target> {
        let h = self.eval(b)?.lo();
        let c = match self.class_of(h) {
            Some(c) => c,
            None => return Err(NULL_MSG.into()),
        };
        let desc = match self.env.classes().get(c as usize).and_then(|cl| cl.fields.get(idx as usize)) {
            Some(f) => f.desc.clone(),
            None => return Err("invalid property index".into()),
        };
        let var = self.env.heap_var().unwrap_or(0);
        Ok(Target { var, off: 0, lo: 0, n: desc.ew, full: true, valid: true, cel: Some((h, Key::Int(idx as i128), desc)) })
    }

    /// allocate an object of class `c` and run its constructor
    pub fn new_obj(&mut self, c: u32, ctor: Option<FuncId>, args: &[Expr]) -> R<u64> {
        let mut vals = Vec::with_capacity(args.len() + 1);
        for a in args {
            vals.push(self.eval_arg(a)?);
        }
        let (mut f, evs): (Vec<V>, Vec<(usize, u32)>) = match self.env.classes().get(c as usize) {
            Some(cl) => (cl.fields.iter().map(|f| f.init.clone()).collect(), cl.fields.iter().enumerate().filter(|(_, f)| (f.kind == VKind::Event && f.ct.is_none()) || !f.desc.eevo.is_empty()).map(|(i, f)| (i, f.w)).collect()),
            None => return Err("unknown class".into()),
        };
        // every event property (and every event inside a struct property)
        // refers to a new event object
        for (i, w) in evs {
            let desc = self.env.classes()[c as usize].fields[i].desc.clone();
            f[i] = if desc.eevo.is_empty() { self.new_events(w) } else { self.with_new_events(&f[i], w, &desc.eevo) };
        }
        // an object that can be randomized gets its own generator, seeded
        // with the next value of the creating process's (IEEE 1800-2017 §18.14.1)
        let modes = self.rand_modes(c);
        let h = self.env.heap().alloc(Obj::Class(c, f, modes));
        if let Some(fid) = ctor {
            vals.insert(0, AV::V(V::from_u64(64, h)));
            self.call_vals(fid, vals, false)?;
        }
        Ok(h)
    }

    /// shallow copy of an object (`new h`)
    pub fn copy_obj(&mut self, h: u64) -> R<u64> {
        let (c, mut f) = match self.env.heap().get(h) {
            Some(Obj::Class(c, f, _)) => (*c, f.clone()),
            _ => return Err(NULL_MSG.into()),
        };
        // containers held by properties are copied (value semantics)
        let fields = self.env.classes()[c as usize].fields.clone();
        for (k, fd) in fields.iter().enumerate() {
            if let Some(ct) = &fd.ct {
                let ch = f[k].lo();
                if ch != 0 {
                    let o = self.env.heap().copy_of(ch, ct);
                    f[k] = V::from_u64(64, self.env.heap().alloc(o));
                }
            } else if fd.desc.ehh {
                // a struct holding containers: they are now shared (see sdyn.rs)
                self.env.heap().disown_bits(&f[k], fd.w);
            }
        }
        let modes = self.rand_modes(c);
        let n = self.env.heap().alloc(Obj::Class(c, f, modes));
        Ok(n)
    }

    /// the initial randomization state of a new object of class `c`: its own
    /// generator when the class has random properties or constraints
    fn rand_modes(&mut self, c: u32) -> Option<Box<crate::heap::Modes>> {
        let cl = &self.env.classes()[c as usize];
        if !(cl.fields.iter().any(|f| f.rand != 0) || !cl.cons.is_empty()) {
            return None;
        }
        let x = (((self.env.random() as u64) << 32) | self.env.random() as u64) | 1;
        Some(Box::new(crate::heap::Modes { rng: Some(x), ..Default::default() }))
    }

    /// the implementation of virtual method `slot` for object `h`
    pub fn resolve_virtual(&mut self, f: FuncId, slot: u32, h: u64) -> R<FuncId> {
        let c = match self.class_of(h) {
            Some(c) => c,
            None => return Err(format!("{} (call of {})", NULL_MSG, self.env.func(f).name)),
        };
        if slot == IFACE_SLOT {
            return match self.env.classes().get(c as usize).and_then(|cl| cl.imap.iter().find(|(i, _)| *i == f)) {
                Some((_, t)) => Ok(*t),
                None => Err(format!("class {} does not implement interface method {}", self.env.classes()[c as usize].name, self.env.func(f).name)),
            };
        }
        match self.env.classes().get(c as usize).and_then(|cl| cl.vtable.get(slot as usize)) {
            Some(&t) if t != u32::MAX => Ok(t),
            _ => Err(format!("call of pure virtual method {}", self.env.func(f).name)),
        }
    }

    pub fn vcall_av(&mut self, f: FuncId, slot: u32, args: &[Expr], cont: bool) -> R<AV> {
        let mut vals = Vec::with_capacity(args.len());
        for a in args {
            vals.push(self.eval_arg(a)?);
        }
        let h = match vals.first() {
            Some(AV::V(x)) => x.lo(),
            _ => 0,
        };
        let t = self.resolve_virtual(f, slot, h)?;
        self.call_vals(t, vals, cont)
    }

    /// map the output formals of the statically bound method to those of the target
    pub fn remap_outs(&mut self, f: FuncId, t: FuncId, outs: &[(LV, VarId)]) -> Vec<(LV, VarId)> {
        if f == t {
            return outs.to_vec();
        }
        // formals by position; the return variable last
        let base: Vec<VarId> = self.env.func(f).args.iter().map(|a| a.1).chain(self.env.func(f).ret).collect();
        let tgt: Vec<VarId> = self.env.func(t).args.iter().map(|a| a.1).chain(self.env.func(t).ret).collect();
        outs.iter()
            .map(|(lv, fv)| {
                let p = base.iter().position(|x| x == fv).unwrap_or(0);
                (lv.clone(), tgt.get(p).copied().unwrap_or(*fv))
            })
            .collect()
    }

    pub fn vtask(&mut self, f: FuncId, slot: u32, ins: &[Expr], outs: &[(LV, VarId)]) -> R<crate::eval::Flow> {
        let mut vals = Vec::with_capacity(ins.len());
        for a in ins {
            vals.push(self.eval_arg(a)?);
        }
        let h = match vals.first() {
            Some(AV::V(x)) => x.lo(),
            _ => 0,
        };
        let t = self.resolve_virtual(f, slot, h)?;
        let outs = self.remap_outs(f, t, outs);
        self.task_vals(t, vals, &outs)
    }

    /// `$cast(lv, src)`
    pub fn dyncast(&mut self, lv: &LV, src: &Expr, to: &CastTo) -> R<V> {
        let v = self.eval(src)?;
        let ok = match to {
            CastTo::Class(c) => {
                let h = v.lo();
                if h == 0 {
                    true
                } else {
                    match self.env.heap().get(h) {
                        Some(Obj::Class(oc, ..)) => {
                            let oc = *oc;
                            ClassRt::derives(self.env.classes(), oc, *c)
                        }
                        Some(Obj::Mailbox(..)) => self.env.classes().get(*c as usize).map(|x| x.builtin == Some(Builtin::Mailbox)).unwrap_or(false),
                        Some(Obj::Sem(..)) => self.env.classes().get(*c as usize).map(|x| x.builtin == Some(Builtin::Semaphore)).unwrap_or(false),
                        Some(Obj::Process(..)) => self.env.classes().get(*c as usize).map(|x| x.builtin == Some(Builtin::Process)).unwrap_or(false),
                        _ => false,
                    }
                }
            }
            CastTo::Enum(info) => {
                if v.has_xz() {
                    false
                } else {
                    let w = src.w.max(info.w);
                    let x = val::ext(&v, src.w, w, src.s);
                    info.items.iter().any(|(_, y)| val::ceq(w, &x, &val::ext(y, info.w, w, false)))
                }
            }
            CastTo::Any => true,
        };
        if ok {
            self.assign_val(lv, v, src.w)?;
        }
        Ok(V::from_u64(32, ok as u64))
    }

    /// `%p` text of an object
    pub fn fmt_class(&mut self, h: u64, depth: u32) -> String {
        if h == 0 {
            return "null".into();
        }
        let (c, f) = match self.env.heap().get(h) {
            Some(Obj::Class(c, f, _)) => (*c, f.clone()),
            Some(Obj::Mailbox(q, _)) => return format!("mailbox:{}", q.len()),
            Some(Obj::Sem(n)) => return format!("semaphore:{}", n),
            Some(Obj::Process(..)) => return "process".into(),
            _ => return format!("{}", h),
        };
        if depth > 2 {
            return "'{...}".into();
        }
        let fields = self.env.classes()[c as usize].fields.clone();
        let mut parts = Vec::new();
        for (fd, x) in fields.iter().zip(f.iter()) {
            if fd.name == "$builtin" {
                // the built-in object of a class derived from a built-in class
                continue;
            }
            let s = if let Some(ct) = &fd.ct {
                self.fmt_obj(&CRef::H(x.lo()), ct)
            } else if fd.cls.is_some() {
                self.fmt_class(x.lo(), depth + 1)
            } else if let Some((ew, n, es, _)) = &fd.elem {
                let el: Vec<String> = (0..*n).rev().map(|k| fmt_p(&val::get_bits(x, fd.w, (k * ew) as i64, *ew), *ew, *es, false, false)).collect();
                format!("'{{{}}}", el.join(", "))
            } else if let Some(e) = &fd.enm {
                match e.items.iter().find(|(_, y)| val::ceq(e.w, y, x)) {
                    Some((n, _)) => n.clone(),
                    None => fmt_p(x, fd.w, fd.s, false, false),
                }
            } else {
                fmt_p(x, fd.w, fd.s, fd.kind == VKind::Str, fd.kind == VKind::Real)
            };
            parts.push(format!("{}:{}", fd.name, s));
        }
        format!("'{{{}}}", parts.join(", "))
    }

    fn modes_mut(&mut self, h: u64) -> R<&mut Modes> {
        match self.env.heap().get_mut(h) {
            Some(Obj::Class(_, _, m)) => Ok(m.get_or_insert_with(Default::default)),
            _ => Err(NULL_MSG.into()),
        }
    }

    /// built-in operations on heap objects (`$__h_*`)
    pub fn builtin_sys(&mut self, e: &Expr, name: &str, args: &[Expr]) -> R<V> {
        let w = e.w;
        let av = |ev: &mut Self, i: usize| -> R<V> {
            match args.get(i) {
                Some(a) => ev.eval(a),
                None => Err(format!("{} needs more arguments", name)),
            }
        };
        let int = |v: &V, i: usize| -> i64 { args.get(i).and_then(|a| to_i64(v, a.w, a.s)).unwrap_or(0) };
        Ok(match name {
            "$__h_mb_new" => {
                let b = av(self, 0)?;
                let b = int(&b, 0).max(0) as u32;
                V::from_u64(64, self.env.heap().alloc(Obj::Mailbox(VecDeque::new(), b)))
            }
            "$__h_sem_new" => {
                let n = av(self, 0)?;
                let n = int(&n, 0);
                V::from_u64(64, self.env.heap().alloc(Obj::Sem(n)))
            }
            _ => {
                let h = av(self, 0)?.lo();
                // an object of a class derived from a built-in class: the
                // built-in object it holds
                let cls = match self.env.heap().get(h) {
                    Some(Obj::Class(c, ..)) => Some(*c),
                    _ => None,
                };
                let h = match cls.and_then(|c| self.env.classes().get(c as usize).and_then(|x| x.bbase)) {
                    Some(i) => match self.env.heap().get(h) {
                        Some(Obj::Class(_, f, _)) => f.get(i as usize).map(|x| x.lo()).unwrap_or(0),
                        _ => 0,
                    },
                    None => h,
                };
                if self.env.heap().get(h).is_none() {
                    return Err(format!("{} (in {})", NULL_MSG, &name[5..]));
                }
                match name {
                    "$__h_mb_num" => V::from_u64(w, self.env.heap().get(h).map(|o| o.len()).unwrap_or(0) as u64),
                    "$__h_mb_canget" => V::bool1(self.env.heap().get(h).map(|o| o.len()).unwrap_or(0) > 0),
                    "$__h_mb_canput" => V::bool1(match self.env.heap().get(h) {
                        Some(Obj::Mailbox(q, b)) => *b == 0 || q.len() < *b as usize,
                        _ => false,
                    }),
                    "$__h_mb_push" | "$__h_mb_tryput" => {
                        let a = &args[1];
                        let x = self.eval(a)?;
                        let ok = match self.env.heap().get_mut(h) {
                            Some(Obj::Mailbox(q, b)) => {
                                if name == "$__h_mb_push" || *b == 0 || q.len() < *b as usize {
                                    q.push_back((x, a.w, a.s, a.cls.is_some()));
                                    true
                                } else {
                                    false
                                }
                            }
                            _ => false,
                        };
                        if ok {
                            self.heap_touch();
                        }
                        V::from_u64(w, ok as u64)
                    }
                    "$__h_mb_pop" | "$__h_mb_peekv" => {
                        let m = match self.env.heap().get_mut(h) {
                            Some(Obj::Mailbox(q, _)) => {
                                if name == "$__h_mb_pop" {
                                    q.pop_front()
                                } else {
                                    q.front().cloned()
                                }
                            }
                            _ => None,
                        };
                        match m {
                            Some((x, mw, ms, _)) => {
                                if name == "$__h_mb_pop" {
                                    self.heap_touch();
                                }
                                val::ext(&x, mw, w, ms)
                            }
                            None => return Err("get from an empty mailbox".into()),
                        }
                    }
                    "$__h_mb_tryget" | "$__h_mb_trypeek" => {
                        let n = self.env.heap().get(h).map(|o| o.len()).unwrap_or(0);
                        if n == 0 {
                            V::from_u64(w, 0)
                        } else {
                            self.eval(&args[1])?;
                            V::from_u64(w, 1)
                        }
                    }
                    "$__h_sem_canget" | "$__h_sem_take" | "$__h_sem_tryget" | "$__h_sem_put" => {
                        let n = match args.get(1) {
                            Some(a) => {
                                let x = self.eval(a)?;
                                to_i64(&x, a.w, a.s).unwrap_or(1)
                            }
                            None => 1,
                        };
                        let keys = match self.env.heap().get(h) {
                            Some(Obj::Sem(k)) => *k,
                            _ => 0,
                        };
                        let set = |ev: &mut Self, k: i64| {
                            if let Some(Obj::Sem(x)) = ev.env.heap().get_mut(h) {
                                *x = k;
                            }
                        };
                        match name {
                            "$__h_sem_canget" => V::bool1(keys >= n),
                            "$__h_sem_take" => {
                                set(self, keys - n);
                                V::from_u64(w, 1)
                            }
                            "$__h_sem_put" => {
                                set(self, keys + n);
                                self.heap_touch();
                                V::from_u64(w, 1)
                            }
                            _ => {
                                if keys >= n {
                                    set(self, keys - n);
                                    V::from_u64(w, 1)
                                } else {
                                    V::from_u64(w, 0)
                                }
                            }
                        }
                    }
                    "$__h_srandom" => {
                        let s = av(self, 1)?.lo();
                        self.modes_mut(h)?.rng = Some(splitmix(s) | 1);
                        V::from_u64(w, 0)
                    }
                    "$__h_getrs" => {
                        // the object gets its own generator, seeded from the
                        // process's, the first time its state is read
                        let cur = match self.env.heap().get(h) {
                            Some(Obj::Class(_, _, Some(m))) => m.rng,
                            _ => None,
                        };
                        let st = match cur {
                            Some(x) => x,
                            None => {
                                let x = (((self.env.random() as u64) << 32) | self.env.random() as u64) | 1;
                                self.modes_mut(h)?.rng = Some(x);
                                x
                            }
                        };
                        rand_state_str(st, w)
                    }
                    "$__h_setrs" => {
                        let x = av(self, 1)?;
                        let st = parse_rand_state(&val::to_str(args[1].w, &x))?;
                        self.modes_mut(h)?.rng = Some(st | 1);
                        V::from_u64(w, 0)
                    }
                    "$__h_pgetrs" => {
                        let st = self.env.rng_get(Some(h));
                        rand_state_str(st, w)
                    }
                    "$__h_psetrs" => {
                        let x = av(self, 1)?;
                        let st = parse_rand_state(&val::to_str(args[1].w, &x))?;
                        self.env.rng_set(Some(h), st);
                        V::from_u64(w, 0)
                    }
                    "$__h_psrandom" => {
                        let s = av(self, 1)?.lo();
                        let z = splitmix(s);
                        self.env.rng_set(Some(h), z);
                        V::from_u64(w, 0)
                    }
                    "$__h_randmode" | "$__h_randmode_q" => {
                        // property index (-1: all), new mode
                        let ix = av(self, 1)?;
                        let ix = int(&ix, 1);
                        if name == "$__h_randmode_q" {
                            let off = match self.env.heap().get(h) {
                                Some(Obj::Class(_, _, Some(m))) => m.rand_off.contains(&(ix as u32)),
                                _ => false,
                            };
                            return Ok(V::from_u64(w, !off as u64));
                        }
                        let on = av(self, 2)?.lo() != 0;
                        let idxs: Vec<u32> = if ix < 0 {
                            let c = self.class_of(h).unwrap_or(0);
                            self.env.classes()[c as usize].fields.iter().enumerate().filter(|(_, f)| f.rand != 0).map(|(i, _)| i as u32).collect()
                        } else {
                            vec![ix as u32]
                        };
                        let m = self.modes_mut(h)?;
                        for i in idxs {
                            m.rand_off.retain(|x| *x != i);
                            if !on {
                                m.rand_off.push(i);
                            }
                        }
                        V::from_u64(w, 0)
                    }
                    "$__h_consmode" | "$__h_consmode_q" => {
                        let nm = av(self, 1)?;
                        let nm = val::to_str(args[1].w, &nm);
                        if name == "$__h_consmode_q" {
                            let off = match self.env.heap().get(h) {
                                Some(Obj::Class(_, _, Some(m))) => m.cons_off.contains(&nm),
                                _ => false,
                            };
                            return Ok(V::from_u64(w, !off as u64));
                        }
                        let on = av(self, 2)?.lo() != 0;
                        let names: Vec<String> = if nm.is_empty() {
                            let c = self.class_of(h).unwrap_or(0);
                            self.env.classes()[c as usize].cons.iter().map(|c| c.name.clone()).collect()
                        } else {
                            vec![nm]
                        };
                        let m = self.modes_mut(h)?;
                        for n in names {
                            m.cons_off.retain(|x| *x != n);
                            if !on {
                                m.cons_off.push(n);
                            }
                        }
                        V::from_u64(w, 0)
                    }
                    "$__h_copy" => V::from_u64(64, self.copy_obj(h)?),
                    _ => return self.env.sysfunc(name, args, w),
                }
            }
        })
    }
}

/// splitmix64 of a seed
fn splitmix(s: u64) -> u64 {
    let mut z = s.wrapping_add(0x9E3779B97F4A7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
    z ^ (z >> 31)
}

/// the string of get_randstate(): "TRS" and 16 hex digits
fn rand_state_str(st: u64, w: u32) -> V {
    val::str_val(w, &format!("TRS{:016x}", st))
}

fn parse_rand_state(s: &str) -> R<u64> {
    s.strip_prefix("TRS").and_then(|h| u64::from_str_radix(h, 16).ok()).ok_or_else(|| format!("set_randstate: \"{}\" is not a state returned by get_randstate", s))
}
