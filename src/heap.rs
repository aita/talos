//! The kernel heap: storage of dynamic objects.
//!
//! A variable of a dynamic type holds a 64-bit handle (0 = empty / null) of an
//! object in the heap. Containers (dynamic arrays, queues, associative arrays)
//! have value semantics: every handle stored in a variable or a container
//! element is owned by that place, assignment copies the object and nested
//! containers are deep-copied. Class objects (reference semantics) can share
//! the same store with shared handles.
//!
//! A handle is `generation << 32 | slot + 1`. When an object is freed its
//! slot's generation is incremented, so a new object reusing the slot gets a
//! different handle: a stale handle kept only for comparison (the previous
//! value of an `@(h)` wait, `$monitor` history, SVA sampled values, keys of
//! associative arrays) never equals the new object's handle, and looking it
//! up finds nothing.

use crate::ir::{CKind, CTy};
use crate::value::V;
use std::collections::{BTreeMap, HashMap, VecDeque};

/// key of an associative array (integral keys are kept sign- or zero-extended)
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Key {
    Int(i128),
    Str(String),
}

#[derive(Debug, Clone)]
pub enum Obj {
    /// dynamic array or queue
    Seq(VecDeque<V>),
    /// associative array with an optional default value for missing keys
    Map(BTreeMap<Key, V>, Option<V>),
    /// class object: class id, properties (containers in properties are owned
    /// by the object), rand_mode / constraint_mode state
    Class(u32, Vec<V>, Option<Box<Modes>>),
    /// mailbox: messages (value, width, signed, is a class handle), bound (0 = unbounded)
    Mailbox(VecDeque<(V, u32, bool, bool)>, u32),
    /// semaphore: available keys
    Sem(i64),
    /// process: thread id and its serial number
    Process(u32, u64),
    /// event (synchronization object, IEEE 1800-2017 15.5): trigger count and
    /// time + 1 of the last trigger (0: never triggered). Every event
    /// variable, array element, container element and event property holds
    /// a handle of one (0 = null); assigning an event copies the handle, so
    /// both names then refer to the same object
    Event(u64, u64),
}

/// per-object randomization switches
#[derive(Debug, Clone, Default)]
pub struct Modes {
    /// properties with rand_mode(0)
    pub rand_off: Vec<u32>,
    /// constraint blocks with constraint_mode(0)
    pub cons_off: Vec<String>,
    /// state of the object's own random generator (set by srandom)
    pub rng: Option<u64>,
}

impl Obj {
    pub fn empty(ct: &CTy) -> Obj {
        match ct.kind {
            CKind::Assoc(_) => Obj::Map(BTreeMap::new(), None),
            _ => Obj::Seq(VecDeque::new()),
        }
    }
    pub fn len(&self) -> usize {
        match self {
            Obj::Seq(q) => q.len(),
            Obj::Map(m, _) => m.len(),
            Obj::Class(_, f, _) => f.len(),
            Obj::Mailbox(q, _) => q.len(),
            Obj::Sem(_) | Obj::Process(..) | Obj::Event(..) => 0,
        }
    }
}

/// randc permutation state of one object (or of the variables, handle
/// u64::MAX): (property, element) -> values not yet used in the cycle
type Decks = HashMap<(u32, i64), Vec<u64>>;

/// slot index of a handle (None for null)
#[inline]
fn slot(h: u64) -> Option<usize> {
    let s = (h & 0xFFFF_FFFF) as usize;
    if s == 0 {
        None
    } else {
        Some(s - 1)
    }
}

#[derive(Default)]
pub struct Heap {
    objs: Vec<Option<Obj>>,
    /// generation of each slot (incremented when its object is freed)
    gens: Vec<u32>,
    free: Vec<usize>,
    /// randc decks by object handle; dropped when the object is freed so that
    /// a new object reusing the handle starts fresh cycles
    randc: HashMap<u64, Decks>,
    /// class, mailbox, semaphore and process objects allocated since the last
    /// garbage collection
    pub since_gc: usize,
    /// garbage collection state (see gc.rs)
    pub gc: crate::gc::GcState,
    /// containers held by struct members (see sdyn.rs), by handle, with
    /// their type: shared by the copies of the struct value and freed by
    /// the collector
    pub managed: HashMap<u64, std::rc::Rc<CTy>>,
    /// by slot: the managed container is held by one place only and may be
    /// changed in place (see sdyn.rs)
    owned: Vec<bool>,
    /// number of slots marked in `owned`
    n_owned: usize,
}

impl Heap {
    pub fn alloc(&mut self, o: Obj) -> u64 {
        if matches!(o, Obj::Class(..) | Obj::Mailbox(..) | Obj::Sem(_) | Obj::Process(..) | Obj::Event(..)) {
            self.since_gc += 1;
        }
        let i = match self.free.pop() {
            Some(i) => {
                self.objs[i] = Some(o);
                i
            }
            None => {
                self.objs.push(Some(o));
                self.gens.push(0);
                self.objs.len() - 1
            }
        };
        self.handle_at(i)
    }

    /// a new container held by a struct member (see `managed`)
    pub fn alloc_managed(&mut self, o: Obj, ct: &std::rc::Rc<CTy>) -> u64 {
        // weighted by size: the copies a write makes are garbage soon
        self.since_gc += 1 + o.len() / 64;
        let h = self.alloc(o);
        self.managed.insert(h, ct.clone());
        h
    }

    /// the handle of the object in slot `i`
    #[inline]
    pub fn handle_at(&self, i: usize) -> u64 {
        ((self.gens[i] as u64) << 32) | (i as u64 + 1)
    }

    /// the slot of a handle that names a live object
    #[inline]
    pub fn slot_of(&self, h: u64) -> Option<usize> {
        let i = slot(h)?;
        if self.gens.get(i).copied() == Some((h >> 32) as u32) {
            Some(i)
        } else {
            None
        }
    }

    pub fn get(&self, h: u64) -> Option<&Obj> {
        let i = self.slot_of(h)?;
        self.objs[i].as_ref()
    }

    pub fn get_mut(&mut self, h: u64) -> Option<&mut Obj> {
        let i = self.slot_of(h)?;
        self.objs[i].as_mut()
    }

    /// remove an object from the heap and return it (its nested objects stay owned by it)
    pub fn take(&mut self, h: u64) -> Option<Obj> {
        let i = self.slot_of(h)?;
        let o = self.objs[i].take();
        if o.is_some() {
            self.free.push(i);
            self.gens[i] = self.gens[i].wrapping_add(1);
            if !self.randc.is_empty() {
                self.randc.remove(&h);
            }
            if !self.managed.is_empty() {
                self.managed.remove(&h);
            }
            if self.n_owned > 0 && self.owned.get(i).copied() == Some(true) {
                self.owned[i] = false;
                self.n_owned -= 1;
            }
        }
        o
    }

    /// mark a managed container as held by one place only (see sdyn.rs)
    pub fn own(&mut self, h: u64) {
        if let Some(i) = self.slot_of(h) {
            if self.owned.len() <= i {
                self.owned.resize(i + 1, false);
            }
            if !self.owned[i] {
                self.owned[i] = true;
                self.n_owned += 1;
            }
        }
    }

    /// whether a managed container is held by one place only
    #[inline]
    pub fn is_owned(&self, h: u64) -> bool {
        self.n_owned > 0 && self.slot_of(h).is_some_and(|i| self.owned.get(i).copied() == Some(true))
    }

    /// whether some container is marked as held by one place only
    #[inline]
    pub fn any_owned(&self) -> bool {
        self.n_owned > 0
    }

    /// a managed container may now be held by more than one place
    #[inline]
    pub fn disown(&mut self, h: u64) {
        if let Some(i) = self.slot_of(h) {
            if self.owned.get(i).copied() == Some(true) {
                self.owned[i] = false;
                self.n_owned -= 1;
            }
        }
    }

    /// every managed container whose handle is among the bits of a value
    /// of `w` bits (at any bit offset) may now be held by more than one
    /// place: the value is a copy (a plain number that happens to equal a
    /// handle only costs a copy later)
    pub fn disown_bits(&mut self, x: &V, w: u32) {
        if self.n_owned == 0 || w < 64 {
            return;
        }
        let nw = w.div_ceil(64) as usize;
        for o in 0..=(w - 64) as usize {
            let (i, b) = (o / 64, o % 64);
            let lo = x.a_word(i) >> b;
            let h = if b == 0 || i + 1 >= nw { lo } else { lo | (x.a_word(i + 1) << (64 - b)) };
            if h != 0 && (h & 0xFFFF_FFFF) as usize <= self.owned.len() {
                self.disown(h);
                if self.n_owned == 0 {
                    return;
                }
            }
        }
    }

    /// disown_bits for the elements of a container value of type `ct`
    /// (elements that are structs holding containers, or containers of
    /// such elements)
    pub fn disown_obj(&mut self, o: &Obj, ct: &CTy) {
        if self.n_owned == 0 || !(ct.edeep || ct.econt.is_some()) {
            return;
        }
        let vals: Vec<&V> = match o {
            Obj::Seq(q) => q.iter().collect(),
            Obj::Map(m, d) => m.values().chain(d.iter()).collect(),
            _ => return,
        };
        if let Some(et) = &ct.econt {
            if !(et.edeep || et.econt.is_some()) {
                return;
            }
            let hs: Vec<u64> = vals.iter().map(|x| x.lo()).collect();
            for h in hs {
                if let Some(inner) = self.get(h).cloned() {
                    self.disown_obj(&inner, et);
                }
            }
        } else {
            for x in vals {
                self.disown_bits(x, ct.ew);
            }
        }
    }

    /// randc deck of (object handle, property, element)
    pub fn randc_get(&self, key: &(u64, u32, i64)) -> Option<&Vec<u64>> {
        self.randc.get(&key.0).and_then(|d| d.get(&(key.1, key.2)))
    }

    pub fn randc_get_mut(&mut self, key: &(u64, u32, i64)) -> Option<&mut Vec<u64>> {
        self.randc.get_mut(&key.0).and_then(|d| d.get_mut(&(key.1, key.2)))
    }

    pub fn randc_insert(&mut self, key: (u64, u32, i64), deck: Vec<u64>) {
        self.randc.entry(key.0).or_default().insert((key.1, key.2), deck);
    }

    /// number of slots (live or free)
    pub fn slots(&self) -> usize {
        self.objs.len()
    }

    /// number of live objects
    pub fn live(&self) -> usize {
        self.objs.len() - self.free.len()
    }

    /// free an object and everything it owns
    pub fn free(&mut self, h: u64, ct: &CTy) {
        if let Some(o) = self.take(h) {
            self.release(o, ct);
        }
    }

    /// free the objects owned by an object value
    pub fn release(&mut self, o: Obj, ct: &CTy) {
        if let Some(et) = &ct.econt {
            for x in handles(&o) {
                self.free(x, et);
            }
        }
    }

    /// a copy of an object value with its nested objects copied too
    pub fn deep(&mut self, o: &Obj, ct: &CTy) -> Obj {
        let et = match &ct.econt {
            Some(et) => et.clone(),
            None => {
                // (elements holding containers of struct members: those
                // are now shared, see sdyn.rs)
                self.disown_obj(o, ct);
                return o.clone();
            }
        };
        let mut c = o.clone();
        let copy = |heap: &mut Heap, x: &mut V| {
            let h = x.lo();
            if h != 0 {
                let inner = heap.get(h).cloned();
                if let Some(inner) = inner {
                    let d = heap.deep(&inner, &et);
                    *x = V::N(heap.alloc(d), 0);
                }
            }
        };
        match &mut c {
            Obj::Seq(q) => q.iter_mut().for_each(|x| copy(self, x)),
            Obj::Map(m, _) => m.values_mut().for_each(|x| copy(self, x)),
            _ => {}
        }
        c
    }

    /// a deep copy of the object behind a handle (an empty object for handle 0)
    pub fn copy_of(&mut self, h: u64, ct: &CTy) -> Obj {
        match self.get(h).cloned() {
            Some(o) => self.deep(&o, ct),
            None => Obj::empty(ct),
        }
    }

    /// replace the contents of an object, freeing what the old contents owned
    pub fn replace(&mut self, h: u64, o: Obj, ct: &CTy) {
        if let Some(i) = self.slot_of(h) {
            let old = std::mem::replace(&mut self.objs[i], Some(o));
            if let Some(old) = old {
                self.release(old, ct);
            }
        }
    }
}

pub(crate) fn handles(o: &Obj) -> Vec<u64> {
    match o {
        Obj::Seq(q) => q.iter().map(|x| x.lo()).filter(|h| *h != 0).collect(),
        Obj::Map(m, _) => m.values().map(|x| x.lo()).filter(|h| *h != 0).collect(),
        _ => Vec::new(),
    }
}
