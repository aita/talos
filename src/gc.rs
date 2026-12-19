//! Garbage collection of class objects.
//!
//! Containers have value semantics and are freed by their owners (see
//! heap.rs), but class objects (and the built-in mailbox, semaphore and
//! process objects) are shared by reference and need a collector.
//!
//! The collector is a precise mark-and-sweep run by the kernel at safe
//! points only, when no handle is held by a temporary of the evaluator:
//! between processes, between the statements of a thread, and at each loop
//! iteration of a statement executed outside any function (`Env::safe_point`;
//! automatic tasks pin the frames they save, see `Ev::task_vals`). The kernel supplies the roots: the values of every
//! handle-typed place outside the heap (variables, automatic variables of
//! threads, pending non-blocking and delayed assignments, covergroup
//! arguments), each with its static type: a class handle or a container of a
//! known type. Values of other places are never taken for handles.
//!
//! Marking follows class properties of class or container type, mailbox
//! messages put as class handles, and the elements and keys of containers
//! whose element or key type holds handles.  A container is traced with the
//! type of the place that refers to it; because a stale value (e.g. the
//! storage of a suspended thread's automatic variable) can name a handle
//! that was since reused for a container of another type, a container is
//! traced once per distinct type shape it is reached with rather than once
//! only.  Mis-typed stale references can thus only keep garbage alive, never
//! hide live objects.
//!
//! Sweeping frees the unmarked class-like objects and the containers their
//! properties own.  Other containers are left to their owners.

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
    /// handles saved by the evaluator while a statement runs (the caller's
    /// frame of a recursive automatic task): extra roots
    pub pins: Vec<(u64, Option<Rc<CTy>>)>,
}

impl Default for GcState {
    fn default() -> GcState {
        GcState { next: MIN_ALLOCS, runs: 0, freed: 0, live: 0, pins: Vec::new() }
    }
}

/// a container type of which values hold no handles
fn plain(ct: &CTy) -> bool {
    ct.econt.is_none() && ct.ecls.is_none() && ct.kcls.is_none()
}

/// do two container types trace their values alike
fn same_shape(a: &CTy, b: &CTy) -> bool {
    if a.ecls.is_some() != b.ecls.is_some() || a.kcls.is_some() != b.kcls.is_some() {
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
}

impl<'a> Marker<'a> {
    pub fn new(heap: &'a Heap, classes: &'a [ClassRt]) -> Marker<'a> {
        let mut m = Marker { heap, classes, live: vec![false; heap.slots()], traced: HashMap::new(), work: Vec::new() };
        for (h, ct) in &heap.gc.pins {
            m.root(*h, ct.as_ref());
        }
        m
    }

    /// a handle held by a place of class type (ct = None) or of container type ct
    pub fn root(&mut self, h: u64, ct: Option<&Rc<CTy>>) {
        if h != 0 && h as usize <= self.live.len() {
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

    fn push(&mut self, h: u64, ct: Option<&Rc<CTy>>) {
        if h != 0 && h as usize <= self.live.len() {
            self.work.push((h, ct.cloned()));
        }
    }

    fn visit(&mut self, h: u64, ct: Option<Rc<CTy>>) {
        let heap = self.heap;
        let i = h as usize - 1;
        // dispatch on what the object is, not on what the place says: a stale
        // place may name a reused handle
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
                        } else if fd.cls.is_some() || fd.kind == VKind::Handle {
                            self.push(x.lo(), None);
                        }
                    }
                }
            }
            Some(Obj::Mailbox(q, _)) => {
                if self.live[i] {
                    return;
                }
                self.live[i] = true;
                for (x, _, _, is_h) in q {
                    if *is_h {
                        self.push(x.lo(), None);
                    }
                }
            }
            Some(Obj::Sem(_)) | Some(Obj::Process(..)) => self.live[i] = true,
            Some(o @ (Obj::Seq(_) | Obj::Map(..))) => {
                self.live[i] = true;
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
                    _ => None,
                };
                match o {
                    Obj::Seq(q) => {
                        if let Some(et) = el {
                            for x in q {
                                self.push(x.lo(), et);
                            }
                        }
                    }
                    Obj::Map(m, dflt) => {
                        if let Some(et) = el {
                            for x in m.values().chain(dflt.iter()) {
                                self.push(x.lo(), et);
                            }
                        }
                        if ct.kcls.is_some() {
                            for k in m.keys() {
                                if let Key::Int(k) = k {
                                    self.push(*k as u64, None);
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// finish marking: the live flags by handle - 1
    pub fn finish(mut self) -> Vec<bool> {
        self.drain();
        self.live
    }
}

impl Heap {
    /// free the unmarked class-like objects and the containers they own;
    /// returns the number of objects freed
    pub fn sweep(&mut self, live: &[bool], classes: &[ClassRt]) -> usize {
        let mut freed = 0;
        for (i, &l) in live.iter().enumerate() {
            let h = i as u64 + 1;
            if l || !matches!(self.get(h), Some(Obj::Class(..) | Obj::Mailbox(..) | Obj::Sem(_) | Obj::Process(..))) {
                continue;
            }
            let o = self.take(h);
            freed += 1;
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
        if h == 0 || live.get(h as usize - 1).copied().unwrap_or(true) || !matches!(self.get(h), Some(Obj::Seq(_) | Obj::Map(..))) {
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
