//! Garbage collection of class objects.
//!
//! Containers have value semantics and are freed by their owners (see
//! heap.rs), but class objects (and the built-in mailbox, semaphore and
//! process objects, and events) are shared by reference and need a collector.
//!
//! The collector is a precise mark-and-sweep run by the kernel at safe
//! points: between processes, between the statements of a thread, and at
//! each loop iteration (`Env::safe_point`), also inside functions and
//! constructors. Handles the evaluator holds in Rust temporaries while a
//! statement runs are rooted through a shadow stack (`GcState::temps`, fed
//! by `Ev::eval` for every class-typed expression and by `Ev::eval_arg` for
//! container arguments); automatic functions and tasks pin the frames they
//! save for re-entrancy (`GcState::pins`). The kernel supplies the roots: the values of every
//! handle-typed place outside the heap (variables, automatic variables of
//! threads, pending non-blocking and delayed assignments, covergroup
//! arguments), each with its static type: a class handle or a container of a
//! known type. Values of other places are never taken for handles.
//!
//! Marking follows class properties of class or container type, mailbox
//! messages put as class handles, and the elements and keys of containers
//! whose element or key type holds handles.  A container is traced with the
//! type of the place that refers to it; a container is traced once per
//! distinct type shape it is reached with rather than once only (handles are
//! generation-tagged, see heap.rs, so a stale value cannot name a reused
//! slot; this is a second line of defence).  Mis-typed references can thus
//! only keep garbage alive, never hide live objects.
//!
//! Sweeping frees the unmarked class-like objects and the containers their
//! properties own, and the unmarked containers held by struct members
//! (`Heap::managed`, see sdyn.rs).  Other containers are left to their owners.
//!
//! Strings (see strs.rs) are collected by the same marking: every handle
//! word the marker is given, and the string-typed places it traces (class
//! properties, container elements), mark the strings they name; the
//! strings made during the simulation that are not marked are freed.

use crate::heap::{Heap, Key, Obj};
use crate::ir::{CTy, ClassRt, VKind};
use std::collections::HashMap;
use std::rc::Rc;

/// collections run when this many class objects were allocated since the
/// last one, or more if more objects are live
const MIN_ALLOCS: usize = 10_000;

#[derive(Debug)]
pub struct GcState {
    /// allocations (Heap::since_gc) that trigger the next collection
    pub next: usize,
    pub runs: u64,
    pub freed: u64,
    /// objects live after the last collection
    pub live: usize,
    /// handles saved by the evaluator while a call runs (the caller's frame
    /// of a recursive automatic function or task): extra roots
    pub pins: Vec<(u64, Option<Rc<CTy>>)>,
    /// the shadow stack of temporaries: handles produced by expressions of
    /// the statements being executed (the arguments of a call evaluated
    /// before the call, a value returned by a function and not yet stored,
    /// the object of a property being assigned). What a loop iteration
    /// pushed is popped when the next iteration starts, what a function or
    /// task body pushed when it returns; at a safe point outside any
    /// function call no expression is being evaluated and the stack is
    /// cleared. Values may thus stay rooted a little longer than needed,
    /// never shorter.
    pub temps: Vec<(u64, Option<Rc<CTy>>)>,
}

impl Default for GcState {
    fn default() -> GcState {
        GcState { next: MIN_ALLOCS, runs: 0, freed: 0, live: 0, pins: Vec::new(), temps: Vec::new() }
    }
}

/// a container type of which values hold no handles
fn plain(ct: &CTy) -> bool {
    ct.econt.is_none() && ct.ecls.is_none() && ct.kcls.is_none() && !ct.eev && !ct.ehh && !ct.est && !ct.khh
}

/// push every 64-bit word of a value of event type (an event or a fixed-size
/// array of events) as a handle
pub fn ev_words(x: &crate::value::V, w: u32, mut f: impl FnMut(u64)) {
    for k in 0..w.div_ceil(64) as usize {
        f(x.a_word(k))
    }
}

/// push every 64-bit window, at any bit offset, of a value of arbitrary type
/// (a struct member holding a handle need not be word aligned) as a possible
/// handle
pub fn any_handles(x: &crate::value::V, w: u32, mut f: impl FnMut(u64)) {
    use crate::strs::STR_W;
    let nw = w.div_ceil(64).max(1) as usize;
    // (windows reach STR_W bits below the top: a string handle there)
    if w <= 64 {
        for o in 0..=w.saturating_sub(STR_W) {
            f(x.a_word(0) >> o);
        }
        return;
    }
    for o in 0..=(w - STR_W) as usize {
        let (i, b) = (o / 64, o % 64);
        let lo = x.a_word(i) >> b;
        f(if b == 0 || i + 1 >= nw { lo } else { lo | (x.a_word(i + 1) << (64 - b)) });
    }
}

/// the bits of a key of an associative array (bytes of a byte-string key,
/// big-endian)
fn key_bits(k: &Key) -> (crate::value::V, u32) {
    use crate::value::{self as val, V};
    match k {
        Key::Int(i) => (V::N(*i as u64, 0), 64),
        Key::Str(s) => {
            let n = s.chars().count() as u32;
            let w = (n * 8).max(8);
            let mut x = V::zero(w);
            for (i, c) in s.chars().enumerate() {
                val::set_bits(&mut x, w, ((n - 1 - i as u32) * 8) as i64, 8, &V::from_u64(8, c as u32 as u64 & 0xff));
            }
            (x, w)
        }
    }
}

/// do two container types trace their values alike
fn same_shape(a: &CTy, b: &CTy) -> bool {
    if a.ecls.is_some() != b.ecls.is_some() || a.kcls.is_some() != b.kcls.is_some() || a.eev != b.eev || a.ehh != b.ehh || a.est != b.est || a.khh != b.khh {
        return false;
    }
    match (&a.econt, &b.econt) {
        (None, None) => true,
        (Some(x), Some(y)) => Rc::ptr_eq(x, y) || same_shape(x, y),
        _ => false,
    }
}

pub struct Marker<'a> {
    heap: &'a Heap,
    classes: &'a [ClassRt],
    live: Vec<bool>,
    /// container types each container was traced with
    traced: HashMap<u64, Vec<Rc<CTy>>>,
    work: Vec<(u64, Option<Rc<CTy>>)>,
    /// the strings reached
    strs: crate::strs::Marks,
}

impl<'a> Marker<'a> {
    pub fn new(heap: &'a Heap, classes: &'a [ClassRt]) -> Marker<'a> {
        let mut m = Marker { heap, classes, live: vec![false; heap.slots()], traced: HashMap::new(), work: Vec::new(), strs: crate::strs::Marks::new() };
        for (h, ct) in heap.gc.pins.iter().chain(heap.gc.temps.iter()) {
            m.root(*h, ct.as_ref());
        }
        m
    }

    /// a handle held by a place of class type (ct = None) or of container type ct
    pub fn root(&mut self, h: u64, ct: Option<&Rc<CTy>>) {
        self.strs.mark(h);
        if self.heap.slot_of(h).is_some() {
            self.work.push((h, ct.cloned()));
            if self.work.len() > 4096 {
                self.drain();
            }
        }
    }

    fn drain(&mut self) {
        while let Some((h, ct)) = self.work.pop() {
            self.visit(h, ct);
        }
    }

    /// the strings held by a string-typed value of `w` bits (a string or a
    /// fixed-size array of strings)
    pub fn root_strs(&mut self, x: &crate::value::V, w: u32) {
        self.strs.mark_any(x, w);
    }

    fn push(&mut self, h: u64, ct: Option<&Rc<CTy>>) {
        self.strs.mark(h);
        if self.heap.slot_of(h).is_some() {
            self.work.push((h, ct.cloned()));
        }
    }

    fn visit(&mut self, h: u64, ct: Option<Rc<CTy>>) {
        let heap = self.heap;
        let i = match heap.slot_of(h) {
            Some(i) => i,
            None => return,
        };
        // dispatch on what the object is, not on what the place says: a stale
        // place may name a handle reused for a container of another type
        match heap.get(h) {
            None => {}
            Some(Obj::Class(c, f, _)) => {
                if self.live[i] {
                    return;
                }
                self.live[i] = true;
                let classes = self.classes;
                if let Some(cl) = classes.get(*c as usize) {
                    for (fd, x) in cl.fields.iter().zip(f.iter()) {
                        if let Some(fct) = &fd.ct {
                            self.push(x.lo(), Some(fct));
                        } else if fd.desc.ehh {
                            any_handles(x, fd.w, |h| self.push(h, None));
                        } else if fd.kind == VKind::Event {
                            ev_words(x, fd.w, |h| self.push(h, None));
                        } else if fd.cls.is_some() || fd.kind == VKind::Handle {
                            self.push(x.lo(), None);
                        } else if fd.kind == VKind::Str {
                            self.strs.mark_any(x, fd.w);
                        }
                    }
                }
            }
            Some(Obj::Mailbox(q, _)) => {
                if self.live[i] {
                    return;
                }
                self.live[i] = true;
                // a message may be a class handle, an event, a struct holding
                // handles or anything else: take every 64-bit word of it for
                // a possible handle (handles are generation-tagged, so a
                // plain number can only keep garbage alive, never free a live
                // object)
                for (x, w, _, _) in q {
                    any_handles(x, *w, |h| self.push(h, None));
                }
            }
            Some(Obj::Sem(_)) | Some(Obj::Process(..)) | Some(Obj::Event(..)) => self.live[i] = true,
            Some(o @ (Obj::Seq(_) | Obj::Map(..))) => {
                self.live[i] = true;
                // a container held by a struct member is found among the
                // struct's bits without a type: it is known by the heap
                let ct = ct.or_else(|| heap.managed.get(&h).cloned());
                let ct = match ct {
                    Some(ct) if !plain(&ct) => ct,
                    _ => return,
                };
                let seen = self.traced.entry(h).or_default();
                if seen.iter().any(|s| Rc::ptr_eq(s, &ct) || same_shape(s, &ct)) {
                    return;
                }
                seen.push(ct.clone());
                let el: Option<Option<&Rc<CTy>>> = match (&ct.econt, ct.ecls) {
                    (Some(et), _) => Some(Some(et)),
                    (None, Some(_)) => Some(None),
                    (None, None) if ct.eev => Some(None),
                    _ => None,
                };
                let hh = ct.ehh.then_some(ct.ew);
                if ct.est {
                    let w = ct.ew;
                    match o {
                        Obj::Seq(q) => q.iter().for_each(|x| self.strs.mark_any(x, w)),
                        Obj::Map(m, dflt) => m.values().chain(dflt.iter()).for_each(|x| self.strs.mark_any(x, w)),
                        _ => {}
                    }
                }
                match o {
                    Obj::Seq(q) => {
                        if let Some(et) = el {
                            for x in q {
                                self.push(x.lo(), et);
                            }
                        }
                        if let Some(w) = hh {
                            for x in q {
                                any_handles(x, w, |h| self.push(h, None));
                            }
                        }
                    }
                    Obj::Map(m, dflt) => {
                        if let Some(et) = el {
                            for x in m.values().chain(dflt.iter()) {
                                self.push(x.lo(), et);
                            }
                        }
                        if let Some(w) = hh {
                            for x in m.values().chain(dflt.iter()) {
                                any_handles(x, w, |h| self.push(h, None));
                            }
                        }
                        if ct.kcls.is_some() {
                            for k in m.keys() {
                                if let Key::Int(k) = k {
                                    self.push(*k as u64, None);
                                }
                            }
                        }
                        if ct.khh {
                            // keys that are structs holding class handles or
                            // strings: their bits (a wide key, or the contents
                            // of a key holding containers, is a byte string;
                            // see cont::key_of and sdyn::ckey) are scanned
                            for k in m.keys() {
                                let (x, w) = key_bits(k);
                                self.strs.mark_any(&x, w);
                                any_handles(&x, w, |h| self.push(h, None));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// finish marking: the live flags by handle - 1, and the strings reached
    pub fn finish(mut self) -> (Vec<bool>, crate::strs::Marks) {
        self.drain();
        (self.live, self.strs)
    }
}

impl Heap {
    /// free the unmarked class-like objects and the containers they own;
    /// returns the number of objects freed
    pub fn sweep(&mut self, live: &[bool], classes: &[ClassRt]) -> usize {
        let mut freed = 0;
        for (i, &l) in live.iter().enumerate() {
            let h = self.handle_at(i);
            if l {
                continue;
            }
            let mct = if self.managed.is_empty() { None } else { self.managed.get(&h).cloned() };
            if mct.is_none() && !matches!(self.get(h), Some(Obj::Class(..) | Obj::Mailbox(..) | Obj::Sem(_) | Obj::Process(..) | Obj::Event(..))) {
                continue;
            }
            let o = self.take(h);
            freed += 1;
            if let (Some(ct), Some(o)) = (&mct, &o) {
                // a container of a struct member: the containers it owns
                if let Some(et) = &ct.econt {
                    for x in crate::heap::handles(o) {
                        freed += self.free_unmarked(x, et, live);
                    }
                }
                continue;
            }
            if let Some(Obj::Class(c, f, _)) = o {
                if let Some(cl) = classes.get(c as usize) {
                    for (fd, x) in cl.fields.iter().zip(f.iter()) {
                        if let Some(ct) = &fd.ct {
                            freed += self.free_unmarked(x.lo(), ct, live);
                        }
                    }
                }
            }
        }
        freed
    }

    /// free a container owned by a dead object and the containers it owns,
    /// unless something live still refers to them
    fn free_unmarked(&mut self, h: u64, ct: &CTy, live: &[bool]) -> usize {
        let i = match self.slot_of(h) {
            Some(i) => i,
            None => return 0,
        };
        if live.get(i).copied().unwrap_or(true) || !matches!(self.get(h), Some(Obj::Seq(_) | Obj::Map(..))) {
            return 0;
        }
        let o = self.take(h).unwrap();
        let mut n = 1;
        if let Some(et) = &ct.econt {
            for x in crate::heap::handles(&o) {
                n += self.free_unmarked(x, et, live);
            }
        }
        n
    }

    /// after a collection: schedule the next one
    pub fn gc_done(&mut self, freed: usize) {
        self.since_gc = 0;
        self.gc.runs += 1;
        self.gc.freed += freed as u64;
        self.gc.live = self.live();
        self.gc.next = MIN_ALLOCS.max(self.gc.live);
    }
}
