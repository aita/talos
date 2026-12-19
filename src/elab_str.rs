//! Elaboration of the conversions between `string` and other types (IEEE
//! 1800-2017 6.16, 6.24): a value of type string is a handle (see strs.rs),
//! so every place where a string meets an integral value converts
//! explicitly: `$__bits2str` makes a string of the bytes of an integral
//! value, `$__str2bits` the integral value of the characters of a string.

use super::{self_det, to_width};
use crate::ir::*;
use crate::strs::{self, STR_W};

/// an expression of type string (not a string literal, which is integral)
#[inline]
pub fn is_str(e: &Expr) -> bool {
    e.st && e.w == STR_W && !e.real && e.ct.is_none()
}

/// a string expression
fn str_expr(k: EK) -> Expr {
    let mut x = Expr::new(k, STR_W, false);
    x.st = true;
    x
}

/// `e` converted to type string: the bytes of an integral value, NULs left
/// out (a real value is first converted to an integral one)
pub fn to_string(e: Expr) -> Expr {
    if is_str(&e) {
        return e;
    }
    let e = if e.real { to_width(e, 64) } else { self_det(e) };
    if let EK::Const(v) = &e.k {
        return str_expr(EK::Const(strs::from_bits(e.w, v)));
    }
    str_expr(EK::Sys("$__bits2str".into(), vec![e]))
}

/// a string `e` as an integral value of `w` bits: its characters, the last
/// one in the least significant byte, truncated on the left or zero-filled
pub fn str_bits(e: Expr, w: u32, s: bool) -> Expr {
    if let EK::Const(v) = &e.k {
        return Expr::konst(w, s, strs::to_bits(v.lo(), w));
    }
    Expr::new(EK::Sys("$__str2bits".into(), vec![e]), w, s)
}

/// a comparison of which an operand is of type string: both are compared
/// as strings (IEEE 1800-2017 6.16, table 6-9); equal strings have equal
/// handles, `<` ... compare the characters
pub fn str_compare(op: BOp, a: Expr, b: Expr) -> Expr {
    let (a, b) = (to_string(a), to_string(b));
    match op {
        BOp::Lt | BOp::Le | BOp::Gt | BOp::Ge => {
            let c = Expr::new(EK::Sys("$__strcmp".into(), vec![a, b]), 32, true);
            Expr::new(EK::Bin(op, Box::new(c), Box::new(Expr::int32(0))), 1, false)
        }
        _ => Expr::new(EK::Bin(op, Box::new(a), Box::new(b)), 1, false),
    }
}

/// `e` converted for a target of type string (`string`) or of `w` bits
/// (an assignment-like context)
pub fn to_target(e: Expr, string: bool, w: u32) -> Expr {
    if string {
        to_string(e)
    } else {
        to_width(e, w)
    }
}

/// `c ? a : b` of two strings
pub fn str_cond(c: Expr, a: Expr, b: Expr) -> Expr {
    str_expr(EK::Cond(Box::new(c), Box::new(a), Box::new(b)))
}
