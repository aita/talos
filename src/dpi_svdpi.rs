//! The part of the DPI C API (svdpi.h, IEEE 1800-2017 Annex H) that needs
//! no simulator state: bit and part selects of canonical packed vectors and
//! access to open arrays (`OpenArray`, built by the parent module). The
//! functions taking a variable number of indices (svGetArrElemPtr,
//! svGetBitArrElem, ...) are C variadic functions, which stable Rust cannot
//! define: src/c/dpi.c reads their indices and calls `talos_dpi_elemv` and
//! the `talos_dpi_*_vec` / `talos_dpi_*_scalar` helpers below.
#![allow(non_snake_case, clippy::missing_safety_doc)]

use super::{OpenArray, OA_MAXD};
use std::os::raw::{c_char, c_int, c_void};

pub type SvBit = u8;
pub type SvLogic = u8;
pub type SvBitVecVal = u32;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SvLogicVecVal {
    pub aval: u32,
    pub bval: u32,
}

const SV_X: SvLogic = 3;
/// largest packed element handled by the element accessors, in words
const MAXW: usize = 64;

// ------------------------------------------------------------ bit and part selects

/// the word holding bit i of a vector of words `stride` u32s apart
unsafe fn word(s: *const u32, stride: usize, i: c_int) -> *const u32 {
    s.offset(((i >> 5) as isize) * stride as isize)
}

#[no_mangle]
pub unsafe extern "C" fn svGetBitselBit(s: *const SvBitVecVal, i: c_int) -> SvBit {
    ((*word(s, 1, i) >> (i & 31)) & 1) as SvBit
}

#[no_mangle]
pub unsafe extern "C" fn svGetBitselLogic(s: *const SvLogicVecVal, i: c_int) -> SvLogic {
    let w = &*s.offset((i >> 5) as isize);
    (((w.aval >> (i & 31)) & 1) | (((w.bval >> (i & 31)) & 1) << 1)) as SvLogic
}

#[no_mangle]
pub unsafe extern "C" fn svPutBitselBit(d: *mut SvBitVecVal, i: c_int, s: SvBit) {
    let m = 1u32 << (i & 31);
    let p = word(d, 1, i) as *mut u32;
    *p = (*p & !m) | if s & 1 != 0 { m } else { 0 };
}

#[no_mangle]
pub unsafe extern "C" fn svPutBitselLogic(d: *mut SvLogicVecVal, i: c_int, s: SvLogic) {
    let m = 1u32 << (i & 31);
    let w = &mut *d.offset((i >> 5) as isize);
    w.aval = (w.aval & !m) | if s & 1 != 0 { m } else { 0 };
    w.bval = (w.bval & !m) | if s & 2 != 0 { m } else { 0 };
}

/// w (<= 32) bits of the word array s starting at bit i
unsafe fn get_bits(s: *const u32, stride: usize, i: c_int, w: c_int) -> u32 {
    let mut x = (*word(s, stride, i) as u64) >> (i & 31);
    if (i & 31) + w > 32 {
        x |= (*word(s, stride, i).add(stride) as u64) << (32 - (i & 31));
    }
    if w >= 32 {
        x as u32
    } else {
        (x as u32) & ((1u32 << w) - 1)
    }
}

unsafe fn put_bits(d: *mut u32, stride: usize, i: c_int, w: c_int, v: u32) {
    for k in 0..w {
        let b = i + k;
        let m = 1u32 << (b & 31);
        let p = word(d, stride, b) as *mut u32;
        *p = (*p & !m) | if (v >> k) & 1 != 0 { m } else { 0 };
    }
}

#[no_mangle]
pub unsafe extern "C" fn svGetPartselBit(d: *mut SvBitVecVal, s: *const SvBitVecVal, mut i: c_int, mut w: c_int) {
    let mut k = 0;
    while w > 0 {
        *d.add(k) = get_bits(s, 1, i, w.min(32));
        k += 1;
        w -= 32;
        i += 32;
    }
}

#[no_mangle]
pub unsafe extern "C" fn svGetPartselLogic(d: *mut SvLogicVecVal, s: *const SvLogicVecVal, mut i: c_int, mut w: c_int) {
    let a = s as *const u32;
    let mut k = 0;
    while w > 0 {
        let n = w.min(32);
        *d.add(k) = SvLogicVecVal { aval: get_bits(a, 2, i, n), bval: get_bits(a.add(1), 2, i, n) };
        k += 1;
        w -= 32;
        i += 32;
    }
}

#[no_mangle]
pub unsafe extern "C" fn svPutPartselBit(d: *mut SvBitVecVal, s: SvBitVecVal, i: c_int, w: c_int) {
    put_bits(d, 1, i, w.min(32), s);
}

#[no_mangle]
pub unsafe extern "C" fn svPutPartselLogic(d: *mut SvLogicVecVal, s: SvLogicVecVal, i: c_int, w: c_int) {
    let a = d as *mut u32;
    put_bits(a, 2, i, w.min(32), s.aval);
    put_bits(a.add(1), 2, i, w.min(32), s.bval);
}

// ------------------------------------------------------------ open arrays

unsafe fn oa<'a>(h: *const c_void) -> &'a OpenArray {
    &*(h as *const OpenArray)
}

#[no_mangle]
pub unsafe extern "C" fn svLeft(h: *const c_void, d: c_int) -> c_int {
    let a = oa(h);
    match d {
        0 => a.pleft,
        d if d >= 1 && d <= a.nd => a.ul[d as usize - 1],
        _ => 0,
    }
}

#[no_mangle]
pub unsafe extern "C" fn svRight(h: *const c_void, d: c_int) -> c_int {
    let a = oa(h);
    match d {
        0 => a.pright,
        d if d >= 1 && d <= a.nd => a.ur[d as usize - 1],
        _ => 0,
    }
}

#[no_mangle]
pub unsafe extern "C" fn svLow(h: *const c_void, d: c_int) -> c_int {
    svLeft(h, d).min(svRight(h, d))
}

#[no_mangle]
pub unsafe extern "C" fn svHigh(h: *const c_void, d: c_int) -> c_int {
    svLeft(h, d).max(svRight(h, d))
}

#[no_mangle]
pub unsafe extern "C" fn svIncrement(h: *const c_void, d: c_int) -> c_int {
    if svLeft(h, d) >= svRight(h, d) {
        1
    } else {
        -1
    }
}

#[no_mangle]
pub unsafe extern "C" fn svSize(h: *const c_void, d: c_int) -> c_int {
    svHigh(h, d) - svLow(h, d) + 1
}

#[no_mangle]
pub unsafe extern "C" fn svDimensions(h: *const c_void) -> c_int {
    oa(h).nd
}

#[no_mangle]
pub unsafe extern "C" fn svGetArrayPtr(h: *const c_void) -> *mut c_void {
    oa(h).data
}

#[no_mangle]
pub unsafe extern "C" fn svSizeOfArray(h: *const c_void) -> c_int {
    let n: c_int = (1..=oa(h).nd).map(|d| svSize(h, d)).product();
    n * oa(h).elem_size
}

/// the element at unpacked indices ix[0..n), null when out of range or
/// when n is not the number of unpacked dimensions (with none: the data);
/// also used by the variadic accessors in src/c/dpi.c
#[no_mangle]
pub unsafe extern "C" fn talos_dpi_elemv(h: *const c_void, n: c_int, ix: *const c_int) -> *mut c_char {
    let a = oa(h);
    if n != a.nd && !(a.nd == 0 && n == 1) {
        return std::ptr::null_mut();
    }
    let mut off = 0usize;
    for d in 1..=a.nd {
        let k = *ix.add(d as usize - 1) - svLow(h, d);
        if k < 0 || k >= svSize(h, d) {
            return std::ptr::null_mut();
        }
        off = off * svSize(h, d) as usize + k as usize;
    }
    (a.data as *mut c_char).add(off * a.elem_size as usize)
}

unsafe fn elem(h: *const c_void, ix: &[c_int]) -> *mut c_char {
    debug_assert!(ix.len() <= OA_MAXD);
    talos_dpi_elemv(h, ix.len() as c_int, ix.as_ptr())
}

/// words of the packed element type
fn pwords(a: &OpenArray) -> usize {
    ((a.pleft - a.pright).unsigned_abs() as usize + 1).div_ceil(32)
}

/// an element in canonical 4-state form (n words)
unsafe fn elem_get(a: &OpenArray, e: *const c_char, av: &mut [u32], bv: &mut [u32]) {
    av.fill(0);
    bv.fill(0);
    let size = a.elem_size as usize;
    let e = e as *const u8;
    if a.kind == 2 && size == 1 {
        av[0] = (*e & 1) as u32;
        bv[0] = ((*e >> 1) & 1) as u32;
    } else if a.kind == 2 {
        let p = e as *const u32;
        for k in (0..av.len()).take_while(|k| 8 * k < size) {
            av[k] = p.add(2 * k).read_unaligned();
            bv[k] = p.add(2 * k + 1).read_unaligned();
        }
    } else if a.kind == 1 && size == 1 {
        av[0] = (*e & 1) as u32;
    } else {
        let m = size.min(av.len() * 4);
        std::ptr::copy_nonoverlapping(e, av.as_mut_ptr() as *mut u8, m);
    }
}

unsafe fn elem_put(a: &OpenArray, e: *mut c_char, av: &[u32], bv: &[u32]) {
    let size = a.elem_size as usize;
    let e = e as *mut u8;
    if a.kind == 2 && size == 1 {
        *e = ((av[0] & 1) | ((bv[0] & 1) << 1)) as u8;
    } else if a.kind == 2 {
        let p = e as *mut u32;
        for k in (0..av.len()).take_while(|k| 8 * k < size) {
            p.add(2 * k).write_unaligned(av[k]);
            p.add(2 * k + 1).write_unaligned(bv[k]);
        }
    } else if a.kind == 1 && size == 1 {
        *e = (av[0] & 1) as u8;
    } else {
        let m = size.min(av.len() * 4);
        std::ptr::copy_nonoverlapping(av.as_ptr() as *const u8, e, m);
    }
}

/// element e as svBitVecVal[] (bd) or svLogicVecVal[] (ld)
#[no_mangle]
pub unsafe extern "C" fn talos_dpi_get_vec(bd: *mut SvBitVecVal, ld: *mut SvLogicVecVal, h: *const c_void, e: *const c_char) {
    let a = oa(h);
    let n = pwords(a);
    if e.is_null() || n > MAXW {
        return;
    }
    let (mut av, mut bv) = ([0u32; MAXW], [0u32; MAXW]);
    elem_get(a, e, &mut av[..n], &mut bv[..n]);
    for k in 0..n {
        if !bd.is_null() {
            *bd.add(k) = av[k];
        }
        if !ld.is_null() {
            *ld.add(k) = SvLogicVecVal { aval: av[k], bval: bv[k] };
        }
    }
}

/// store svBitVecVal[] (bs) or svLogicVecVal[] (ls) into element e
#[no_mangle]
pub unsafe extern "C" fn talos_dpi_put_vec(h: *const c_void, bs: *const SvBitVecVal, ls: *const SvLogicVecVal, e: *mut c_char) {
    let a = oa(h);
    let n = pwords(a);
    if e.is_null() || n > MAXW {
        return;
    }
    let (mut av, mut bv) = ([0u32; MAXW], [0u32; MAXW]);
    for k in 0..n {
        if bs.is_null() {
            let l = *ls.add(k);
            (av[k], bv[k]) = (l.aval, l.bval);
        } else {
            av[k] = *bs.add(k);
        }
    }
    elem_put(a, e, &av[..n], &bv[..n]);
}

/// bit 0 of element e
#[no_mangle]
pub unsafe extern "C" fn talos_dpi_get_scalar(h: *const c_void, e: *const c_char) -> SvLogic {
    let a = oa(h);
    let n = pwords(a);
    if e.is_null() || n > MAXW {
        return SV_X;
    }
    let (mut av, mut bv) = ([0u32; MAXW], [0u32; MAXW]);
    elem_get(a, e, &mut av[..n], &mut bv[..n]);
    ((av[0] & 1) | ((bv[0] & 1) << 1)) as SvLogic
}

/// set bit 0 of element e
#[no_mangle]
pub unsafe extern "C" fn talos_dpi_put_scalar(h: *const c_void, v: SvLogic, e: *mut c_char) {
    let a = oa(h);
    let n = pwords(a);
    if e.is_null() || n > MAXW {
        return;
    }
    let (mut av, mut bv) = ([0u32; MAXW], [0u32; MAXW]);
    elem_get(a, e, &mut av[..n], &mut bv[..n]);
    av[0] = (av[0] & !1) | (v & 1) as u32;
    bv[0] = (bv[0] & !1) | ((v >> 1) & 1) as u32;
    elem_put(a, e, &av[..n], &bv[..n]);
}

// ------------------------------------------------------------ fixed-arity element access

#[no_mangle]
pub unsafe extern "C" fn svGetArrElemPtr1(h: *const c_void, i1: c_int) -> *mut c_void {
    elem(h, &[i1]) as *mut c_void
}
#[no_mangle]
pub unsafe extern "C" fn svGetArrElemPtr2(h: *const c_void, i1: c_int, i2: c_int) -> *mut c_void {
    elem(h, &[i1, i2]) as *mut c_void
}
#[no_mangle]
pub unsafe extern "C" fn svGetArrElemPtr3(h: *const c_void, i1: c_int, i2: c_int, i3: c_int) -> *mut c_void {
    elem(h, &[i1, i2, i3]) as *mut c_void
}

#[no_mangle]
pub unsafe extern "C" fn svPutBitArrElem1VecVal(d: *const c_void, s: *const SvBitVecVal, i1: c_int) {
    talos_dpi_put_vec(d, s, std::ptr::null(), elem(d, &[i1]))
}
#[no_mangle]
pub unsafe extern "C" fn svPutBitArrElem2VecVal(d: *const c_void, s: *const SvBitVecVal, i1: c_int, i2: c_int) {
    talos_dpi_put_vec(d, s, std::ptr::null(), elem(d, &[i1, i2]))
}
#[no_mangle]
pub unsafe extern "C" fn svPutBitArrElem3VecVal(d: *const c_void, s: *const SvBitVecVal, i1: c_int, i2: c_int, i3: c_int) {
    talos_dpi_put_vec(d, s, std::ptr::null(), elem(d, &[i1, i2, i3]))
}

#[no_mangle]
pub unsafe extern "C" fn svPutLogicArrElem1VecVal(d: *const c_void, s: *const SvLogicVecVal, i1: c_int) {
    talos_dpi_put_vec(d, std::ptr::null(), s, elem(d, &[i1]))
}
#[no_mangle]
pub unsafe extern "C" fn svPutLogicArrElem2VecVal(d: *const c_void, s: *const SvLogicVecVal, i1: c_int, i2: c_int) {
    talos_dpi_put_vec(d, std::ptr::null(), s, elem(d, &[i1, i2]))
}
#[no_mangle]
pub unsafe extern "C" fn svPutLogicArrElem3VecVal(d: *const c_void, s: *const SvLogicVecVal, i1: c_int, i2: c_int, i3: c_int) {
    talos_dpi_put_vec(d, std::ptr::null(), s, elem(d, &[i1, i2, i3]))
}

#[no_mangle]
pub unsafe extern "C" fn svGetBitArrElem1VecVal(d: *mut SvBitVecVal, s: *const c_void, i1: c_int) {
    talos_dpi_get_vec(d, std::ptr::null_mut(), s, elem(s, &[i1]))
}
#[no_mangle]
pub unsafe extern "C" fn svGetBitArrElem2VecVal(d: *mut SvBitVecVal, s: *const c_void, i1: c_int, i2: c_int) {
    talos_dpi_get_vec(d, std::ptr::null_mut(), s, elem(s, &[i1, i2]))
}
#[no_mangle]
pub unsafe extern "C" fn svGetBitArrElem3VecVal(d: *mut SvBitVecVal, s: *const c_void, i1: c_int, i2: c_int, i3: c_int) {
    talos_dpi_get_vec(d, std::ptr::null_mut(), s, elem(s, &[i1, i2, i3]))
}

#[no_mangle]
pub unsafe extern "C" fn svGetLogicArrElem1VecVal(d: *mut SvLogicVecVal, s: *const c_void, i1: c_int) {
    talos_dpi_get_vec(std::ptr::null_mut(), d, s, elem(s, &[i1]))
}
#[no_mangle]
pub unsafe extern "C" fn svGetLogicArrElem2VecVal(d: *mut SvLogicVecVal, s: *const c_void, i1: c_int, i2: c_int) {
    talos_dpi_get_vec(std::ptr::null_mut(), d, s, elem(s, &[i1, i2]))
}
#[no_mangle]
pub unsafe extern "C" fn svGetLogicArrElem3VecVal(d: *mut SvLogicVecVal, s: *const c_void, i1: c_int, i2: c_int, i3: c_int) {
    talos_dpi_get_vec(std::ptr::null_mut(), d, s, elem(s, &[i1, i2, i3]))
}

#[no_mangle]
pub unsafe extern "C" fn svGetBitArrElem1(s: *const c_void, i1: c_int) -> SvBit {
    talos_dpi_get_scalar(s, elem(s, &[i1])) & 1
}
#[no_mangle]
pub unsafe extern "C" fn svGetBitArrElem2(s: *const c_void, i1: c_int, i2: c_int) -> SvBit {
    talos_dpi_get_scalar(s, elem(s, &[i1, i2])) & 1
}
#[no_mangle]
pub unsafe extern "C" fn svGetBitArrElem3(s: *const c_void, i1: c_int, i2: c_int, i3: c_int) -> SvBit {
    talos_dpi_get_scalar(s, elem(s, &[i1, i2, i3])) & 1
}

#[no_mangle]
pub unsafe extern "C" fn svGetLogicArrElem1(s: *const c_void, i1: c_int) -> SvLogic {
    talos_dpi_get_scalar(s, elem(s, &[i1]))
}
#[no_mangle]
pub unsafe extern "C" fn svGetLogicArrElem2(s: *const c_void, i1: c_int, i2: c_int) -> SvLogic {
    talos_dpi_get_scalar(s, elem(s, &[i1, i2]))
}
#[no_mangle]
pub unsafe extern "C" fn svGetLogicArrElem3(s: *const c_void, i1: c_int, i2: c_int, i3: c_int) -> SvLogic {
    talos_dpi_get_scalar(s, elem(s, &[i1, i2, i3]))
}

#[no_mangle]
pub unsafe extern "C" fn svPutLogicArrElem1(d: *const c_void, v: SvLogic, i1: c_int) {
    talos_dpi_put_scalar(d, v, elem(d, &[i1]))
}
#[no_mangle]
pub unsafe extern "C" fn svPutLogicArrElem2(d: *const c_void, v: SvLogic, i1: c_int, i2: c_int) {
    talos_dpi_put_scalar(d, v, elem(d, &[i1, i2]))
}
#[no_mangle]
pub unsafe extern "C" fn svPutLogicArrElem3(d: *const c_void, v: SvLogic, i1: c_int, i2: c_int, i3: c_int) {
    talos_dpi_put_scalar(d, v, elem(d, &[i1, i2, i3]))
}

#[no_mangle]
pub unsafe extern "C" fn svPutBitArrElem1(d: *const c_void, v: SvBit, i1: c_int) {
    talos_dpi_put_scalar(d, v & 1, elem(d, &[i1]))
}
#[no_mangle]
pub unsafe extern "C" fn svPutBitArrElem2(d: *const c_void, v: SvBit, i1: c_int, i2: c_int) {
    talos_dpi_put_scalar(d, v & 1, elem(d, &[i1, i2]))
}
#[no_mangle]
pub unsafe extern "C" fn svPutBitArrElem3(d: *const c_void, v: SvBit, i1: c_int, i2: c_int, i3: c_int) {
    talos_dpi_put_scalar(d, v & 1, elem(d, &[i1, i2, i3]))
}

/// the addresses of the entry points (only called by dynamically loaded
/// libraries), so that the linker keeps them
pub fn exports() -> Vec<usize> {
    vec![
        svGetBitselBit as *const () as usize,
        svGetBitselLogic as *const () as usize,
        svPutBitselBit as *const () as usize,
        svPutBitselLogic as *const () as usize,
        svGetPartselBit as *const () as usize,
        svGetPartselLogic as *const () as usize,
        svPutPartselBit as *const () as usize,
        svPutPartselLogic as *const () as usize,
        svLeft as *const () as usize,
        svRight as *const () as usize,
        svLow as *const () as usize,
        svHigh as *const () as usize,
        svIncrement as *const () as usize,
        svSize as *const () as usize,
        svDimensions as *const () as usize,
        svGetArrayPtr as *const () as usize,
        svSizeOfArray as *const () as usize,
        talos_dpi_elemv as *const () as usize,
        talos_dpi_get_vec as *const () as usize,
        talos_dpi_put_vec as *const () as usize,
        talos_dpi_get_scalar as *const () as usize,
        talos_dpi_put_scalar as *const () as usize,
        svGetArrElemPtr1 as *const () as usize,
        svGetArrElemPtr2 as *const () as usize,
        svGetArrElemPtr3 as *const () as usize,
        svPutBitArrElem1VecVal as *const () as usize,
        svPutBitArrElem2VecVal as *const () as usize,
        svPutBitArrElem3VecVal as *const () as usize,
        svPutLogicArrElem1VecVal as *const () as usize,
        svPutLogicArrElem2VecVal as *const () as usize,
        svPutLogicArrElem3VecVal as *const () as usize,
        svGetBitArrElem1VecVal as *const () as usize,
        svGetBitArrElem2VecVal as *const () as usize,
        svGetBitArrElem3VecVal as *const () as usize,
        svGetLogicArrElem1VecVal as *const () as usize,
        svGetLogicArrElem2VecVal as *const () as usize,
        svGetLogicArrElem3VecVal as *const () as usize,
        svGetBitArrElem1 as *const () as usize,
        svGetBitArrElem2 as *const () as usize,
        svGetBitArrElem3 as *const () as usize,
        svGetLogicArrElem1 as *const () as usize,
        svGetLogicArrElem2 as *const () as usize,
        svGetLogicArrElem3 as *const () as usize,
        svPutLogicArrElem1 as *const () as usize,
        svPutLogicArrElem2 as *const () as usize,
        svPutLogicArrElem3 as *const () as usize,
        svPutBitArrElem1 as *const () as usize,
        svPutBitArrElem2 as *const () as usize,
        svPutBitArrElem3 as *const () as usize,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects() {
        unsafe {
            let mut v = [0u32; 3];
            svPutPartselBit(v.as_mut_ptr(), 0xabcd, 28, 16);
            assert_eq!(v, [0xd000_0000, 0xabc, 0]);
            let mut d = [0u32; 2];
            svGetPartselBit(d.as_mut_ptr(), v.as_ptr(), 28, 40);
            assert_eq!(d, [0xabcd, 0]);
            assert_eq!(svGetBitselBit(v.as_ptr(), 28), 1);
            svPutBitselBit(v.as_mut_ptr(), 33, 1);
            assert_eq!(v[1], 0xabe);
            let mut l = [SvLogicVecVal { aval: 0, bval: 0 }; 2];
            svPutBitselLogic(l.as_mut_ptr(), 35, 3);
            assert_eq!(svGetBitselLogic(l.as_ptr(), 35), 3);
            svPutPartselLogic(l.as_mut_ptr(), SvLogicVecVal { aval: 0xf, bval: 0x5 }, 30, 4);
            let mut o = [SvLogicVecVal { aval: 0, bval: 0 }; 1];
            svGetPartselLogic(o.as_mut_ptr(), l.as_ptr(), 30, 8);
            assert_eq!((o[0].aval, o[0].bval), (0x2f, 0x25));
        }
    }

    #[test]
    fn open_array() {
        let mut data = [0u32; 6];
        let mut a = OpenArray {
            data: data.as_mut_ptr() as *mut c_void,
            elem_size: 4,
            pleft: 31,
            pright: 0,
            kind: 0,
            nd: 2,
            ul: [0; OA_MAXD],
            ur: [0; OA_MAXD],
        };
        (a.ul[0], a.ur[0], a.ul[1], a.ur[1]) = (1, 0, 2, 4);
        let h = &a as *const OpenArray as *const c_void;
        unsafe {
            assert_eq!((svLow(h, 1), svHigh(h, 1), svIncrement(h, 1), svSize(h, 2)), (0, 1, 1, 3));
            assert_eq!(svSizeOfArray(h), 24);
            svPutBitArrElem2VecVal(h, &7, 1, 3);
            assert_eq!(data[4], 7);
            assert!(svGetArrElemPtr2(h, 2, 3).is_null());
            assert!(svGetArrElemPtr1(h, 1).is_null());
            let mut x = 0u32;
            svGetBitArrElem2VecVal(&mut x, h, 1, 3);
            assert_eq!(x, 7);
        }
    }
}
