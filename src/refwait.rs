//! Event controls on reference formals. While a task runs, a `ref` formal
//! is bound to the storage of its actual (see `Kernel::ref_set`), but a
//! wait records the variables its event expression reads and is woken by
//! changes of those variables. `@(posedge clk)` on a formal `ref logic clk`
//! therefore has to wait on the actual: the expressions of the wait are
//! rewritten to read the actuals of the formals bound when it starts.

use crate::ir::*;
use std::collections::HashMap;

/// `e` with each bound reference formal (a whole variable bound to a whole
/// variable of the same shape) replaced by its actual; None if `e` reads
/// no such formal or reads one in a form not handled here
pub fn rebind(e: &Expr, tgt: &HashMap<VarId, (VarId, usize)>, d: &Design) -> Option<Expr> {
    let mut hit = false;
    let x = go(e, tgt, d, &mut hit)?;
    if hit {
        Some(x)
    } else {
        None
    }
}

fn actual(v: VarId, tgt: &HashMap<VarId, (VarId, usize)>, d: &Design) -> Option<Option<VarId>> {
    match tgt.get(&v) {
        None => Some(None),
        Some(&(a, 0)) if d.vars[a as usize].elems() == d.vars[v as usize].elems() && d.vars[a as usize].w == d.vars[v as usize].w => Some(Some(a)),
        // bound to a part of a variable: not rewritten
        Some(_) => None,
    }
}

fn go(e: &Expr, tgt: &HashMap<VarId, (VarId, usize)>, d: &Design, hit: &mut bool) -> Option<Expr> {
    let mut b = |x: &Expr| go(x, tgt, d, hit).map(Box::new);
    let k = match &e.k {
        EK::Var(v) => match actual(*v, tgt, d)? {
            Some(a) => {
                *hit = true;
                EK::Var(a)
            }
            None => EK::Var(*v),
        },
        EK::Const(_) => e.k.clone(),
        EK::Slice { base, idx, mul, c } => EK::Slice {
            base: b(base)?,
            idx: match idx {
                Some(i) => Some(b(i)?),
                None => None,
            },
            mul: *mul,
            c: *c,
        },
        EK::Un(o, a) => EK::Un(*o, b(a)?),
        EK::Bin(o, x, y) => EK::Bin(*o, b(x)?, b(y)?),
        EK::Cond(x, y, z) => EK::Cond(b(x)?, b(y)?, b(z)?),
        EK::Ext(a) => EK::Ext(b(a)?),
        EK::Concat(l) => EK::Concat(l.iter().map(|x| go(x, tgt, d, hit)).collect::<Option<Vec<_>>>()?),
        EK::Elem(v, ix) => {
            let ix = ix.iter().map(|x| go(x, tgt, d, hit)).collect::<Option<Vec<_>>>()?;
            match actual(*v, tgt, d)? {
                Some(a) => {
                    *hit = true;
                    EK::Elem(a, ix)
                }
                None => EK::Elem(*v, ix),
            }
        }
        _ => {
            // other forms: only if they read no bound formal
            let mut r = Vec::new();
            expr_reads(e, &mut r, d);
            if r.iter().any(|s| tgt.contains_key(&s.var)) {
                return None;
            }
            e.k.clone()
        }
    };
    Some(Expr { k, ..e.clone() })
}
