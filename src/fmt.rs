//! $display-style value formatting (matches Icarus Verilog output).

use crate::value::{self as val, V};
use num_bigint::BigUint;
use num_traits::One;

pub fn dec_width(w: u32, signed: bool) -> usize {
    if w == 0 {
        return 1;
    }
    if signed {
        (BigUint::one() << (w - 1)).to_string().len() + 1
    } else {
        ((BigUint::one() << w) - 1u32).to_string().len()
    }
}

fn pad_left(n: usize, s: String) -> String {
    if s.len() >= n {
        s
    } else {
        format!("{}{}", " ".repeat(n - s.len()), s)
    }
}

/// digit character for bits [lo, lo+n)
fn group_char(v: &V, w: u32, lo: u32, n: u32) -> char {
    let n = n.min(w - lo);
    let (mut allx, mut allz, mut anyx, mut anyz) = (true, true, false, false);
    let mut value = 0u32;
    for i in (0..n).rev() {
        let (ba, bb) = v.bit(lo + i);
        if bb {
            if ba {
                anyx = true;
                allz = false;
            } else {
                anyz = true;
                allx = false;
            }
        } else {
            allx = false;
            allz = false;
        }
        value = (value << 1) | (ba && !bb) as u32;
    }
    if anyx {
        if allx {
            'x'
        } else {
            'X'
        }
    } else if anyz {
        if allz {
            'z'
        } else {
            'Z'
        }
    } else {
        std::char::from_digit(value, 16).unwrap()
    }
}

fn fmt_radix(bits: u32, v: &V, w: u32, strip: bool) -> String {
    let w = w.max(1);
    let ndig = (w + bits - 1) / bits;
    let mut s: String = (0..ndig).map(|k| group_char(v, w, (ndig - 1 - k) * bits, bits)).collect();
    if strip {
        let t = s.trim_start_matches('0');
        s = if t.is_empty() { "0".into() } else { t.to_string() };
    }
    s
}

pub fn fmt_dec(v: &V, w: u32, signed: bool) -> String {
    if v.has_xz() {
        let bm = V::ones(w);
        let all_b = val::ceq(w, &V::N(0, 0).clone(), &V::N(0, 0)) && {
            let (_, b) = v.words(w);
            let (m, _) = bm.words(w);
            b == m
        };
        if all_b {
            let (a, _) = v.words(w);
            let (m, _) = bm.words(w);
            if a == m {
                return "x".into();
            }
            if a.iter().all(|x| *x == 0) {
                return "z".into();
            }
            return "X".into();
        }
        let (a, b) = v.words(w);
        let anyx = a.iter().zip(b.iter()).any(|(a, b)| a & b != 0);
        return if anyx { "X".into() } else { "Z".into() };
    }
    val::to_dec_string(w, signed, v)
}

/// An integral time value scaled by 10^`shift` and printed with `prec` digits
/// after the decimal point (exact decimal arithmetic, so values of any width
/// and any precision are formatted correctly; the value is truncated).
pub fn fmt_time_int(v: &V, w: u32, signed: bool, shift: i32, prec: usize) -> String {
    let dec = val::to_dec_string(w.max(1), signed, v);
    let (neg, digits) = match dec.strip_prefix('-') {
        Some(d) => (true, d.to_string()),
        None => (false, dec),
    };
    let (int, frac) = if shift >= 0 {
        (format!("{}{}", digits, "0".repeat(shift as usize)), String::new())
    } else {
        let k = (-shift) as usize;
        let d = if digits.len() <= k { format!("{}{}", "0".repeat(k + 1 - digits.len()), digits) } else { digits };
        let (i, f) = d.split_at(d.len() - k);
        (i.to_string(), f.to_string())
    };
    // digits beyond the precision are dropped (an integer time is truncated)
    let mut fr: Vec<u8> = frac.bytes().take(prec).collect();
    while fr.len() < prec {
        fr.push(b'0');
    }
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    let t = int.trim_start_matches('0');
    out.push_str(if t.is_empty() { "0" } else { t });
    if prec > 0 {
        out.push('.');
        out.push_str(&String::from_utf8(fr).unwrap());
    }
    out
}

/// format one value with a conversion character. width: None = default, Some(n) = explicit
pub fn format(conv: char, width: Option<usize>, v: &V, w: u32, signed: bool) -> String {
    let w1 = w.max(1);
    match conv {
        'd' | 'D' => {
            let s = fmt_dec(v, w1, signed);
            match width {
                None => pad_left(dec_width(w1, signed), s),
                Some(n) => pad_left(n, s),
            }
        }
        'b' | 'B' | 'h' | 'H' | 'x' | 'X' | 'o' | 'O' => {
            let bits = match conv {
                'b' | 'B' => 1,
                'o' | 'O' => 3,
                _ => 4,
            };
            let s = fmt_radix(bits, v, w1, width == Some(0));
            match width {
                Some(n) if n > 0 => pad_left(n, s),
                _ => s,
            }
        }
        'c' | 'C' => {
            let s = ((v.lo() & 0xff) as u8 as char).to_string();
            match width {
                Some(n) if n > 0 => pad_left(n, s),
                _ => s,
            }
        }
        's' | 'S' => {
            let s = val::to_str(w1, v);
            match width {
                Some(n) if n > 0 => pad_left(n, s),
                _ => s,
            }
        }
        't' | 'T' => {
            let s = fmt_dec(v, w1, false);
            match width {
                None => pad_left(20, s),
                Some(n) => pad_left(n, s),
            }
        }
        'u' | 'U' | 'z' | 'Z' => {
            // raw binary: emit bytes little-endian (rarely used in text output)
            let (a, _) = v.words(w1);
            a.iter().flat_map(|x| x.to_le_bytes()).take(((w1 + 7) / 8) as usize).map(|b| b as char).collect()
        }
        'v' | 'V' => {
            // strength format: only drive strength St / HiZ for scalars
            let (a, b) = v.bit(0);
            match (a, b) {
                (false, false) => "St0".into(),
                (true, false) => "St1".into(),
                (true, true) => "StX".into(),
                (false, true) => "HiZ".into(),
            }
        }
        _ => fmt_dec(v, w1, signed),
    }
}

pub fn format_real(conv: char, width: Option<usize>, prec: Option<usize>, f: f64) -> String {
    let s = match conv {
        'f' | 'F' => format!("{:.*}", prec.unwrap_or(6), f),
        'e' | 'E' => {
            let s = format!("{:.*e}", prec.unwrap_or(6), f);
            // Rust: 1.5e2 -> C: 1.500000e+02
            fix_exp(&s)
        }
        _ => {
            // %g (C99 7.19.6.1): with precision P (default 6, 0 means 1)
            // and X the exponent of the %e form, i.e. after rounding to P
            // significant digits (999.5 with P = 3 is 1.00e+03: X = 3),
            // %f with precision P - 1 - X if P > X >= -4, else %e with
            // precision P - 1; trailing zeros removed
            let p = prec.unwrap_or(6).max(1);
            if f == 0.0 {
                if f.is_sign_negative() { "-0" } else { "0" }.to_string()
            } else if !f.is_finite() {
                format!("{:.*e}", p - 1, f)
            } else {
                let es = format!("{:.*e}", p - 1, f);
                let exp: i32 = es.rsplit('e').next().and_then(|e| e.parse().ok()).unwrap_or(0);
                if exp < -4 || exp >= p as i32 {
                    let s = fix_exp(&es);
                    // strip trailing zeros in mantissa
                    let (m, e) = s.split_at(s.find('e').unwrap());
                    let m = if m.contains('.') { m.trim_end_matches('0').trim_end_matches('.') } else { m };
                    format!("{}{}", m, e)
                } else {
                    let decimals = (p as i32 - 1 - exp).max(0) as usize;
                    let s = format!("{:.*}", decimals, f);
                    if s.contains('.') {
                        s.trim_end_matches('0').trim_end_matches('.').to_string()
                    } else {
                        s
                    }
                }
            }
        }
    };
    match width {
        Some(n) => pad_left(n, s),
        None => s,
    }
}

fn fix_exp(s: &str) -> String {
    match s.find('e') {
        Some(p) => {
            let (m, e) = s.split_at(p);
            let e = &e[1..];
            let (sign, digits) = if let Some(d) = e.strip_prefix('-') { ('-', d) } else { ('+', e) };
            format!("{}e{}{:0>2}", m, sign, digits)
        }
        None => s.to_string(),
    }
}
