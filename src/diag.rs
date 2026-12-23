//! Reporting more than one error.
//!
//! A design is read with every stage stopping at its first error. If there
//! is one, that stage runs again with a collector (`start`): it then records
//! an error, skips the item or statement and goes on. So a correct design
//! never takes the recovery code, and the first error reported is the same
//! whatever the recovery does. Errors that may only follow from an earlier
//! one are left out: a missing error costs one more run, a false one costs
//! the user's trust.

use crate::ast::Loc;
use std::cell::RefCell;

struct Collector {
    errs: Vec<(Loc, String)>,
    max: usize,
}

thread_local! {
    static COLLECT: RefCell<Option<Collector>> = const { RefCell::new(None) };
}

/// record up to `max` errors from now on
pub fn start(max: usize) {
    COLLECT.with(|c| *c.borrow_mut() = Some(Collector { errs: Vec::new(), max }));
}

/// errors are being collected
pub fn on() -> bool {
    COLLECT.with(|c| c.borrow().is_some())
}

/// the number of errors recorded
pub fn count() -> usize {
    COLLECT.with(|c| c.borrow().as_ref().map_or(0, |c| c.errs.len()))
}

/// Record an error; false: do not go on (no collector, or it is full).
/// The same text is recorded once: an undeclared name is one error however
/// often it is used, and so is an error in a module with many instances.
pub fn push(loc: Loc, msg: &str) -> bool {
    COLLECT.with(|c| match c.borrow_mut().as_mut() {
        None => false,
        Some(c) => {
            if c.errs.len() >= c.max {
                return false;
            }
            let named = ["undeclared", "unknown ", "not found", "before its declaration", "not declared", "declarations must appear"].iter().any(|k| msg.contains(k));
            if !c.errs.iter().any(|(l, m)| m == msg && (named || (l.file, l.line) == (loc.file, loc.line))) {
                c.errs.push((loc, msg.to_string()));
            }
            true
        }
    })
}

/// stop collecting: the errors, in source order
pub fn finish() -> Vec<(Loc, String)> {
    let mut v = COLLECT.with(|c| c.borrow_mut().take()).map_or(Vec::new(), |c| c.errs);
    v.sort_by_key(|(l, _)| (l.file, l.line));
    v
}
