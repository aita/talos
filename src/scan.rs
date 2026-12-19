//! $sscanf / $fscanf input scanning.

use crate::value::{self as val, V};
use num_bigint::BigUint;

/// one converted item
pub enum Item {
    /// a 4-state number of the given base (digits may include x / z), its
    /// width, and whether it is negative (sign-extended into the target)
    Num(V, u32, bool),
    Str(String),
    Real(f64),
}

fn digits_value(s: &str, radix: u32) -> (V, u32) {
    // per-digit bits, x/z allowed for binary / octal / hex
    let bits = match radix {
        2 => 1,
        8 => 3,
        16 => 4,
        _ => 0,
    };
    if bits == 0 {
        let neg = s.starts_with('-');
        let d = s.trim_start_matches(['-', '+']);
        let b = BigUint::parse_bytes(d.as_bytes(), 10).unwrap_or_default();
        let w = (b.bits() as u32 + 1).max(32);
        let mut v = V::from_big(w, &b, &BigUint::default());
        if neg {
            v = val::neg(w, &v);
        }
        return (v, w);
    }
    let n = s.len() as u32;
    let w = (n * bits).max(1);
    let mut v = V::zero(w);
    for (k, c) in s.chars().rev().enumerate() {
        let (a, b) = match c.to_ascii_lowercase() {
            'x' => ((1u64 << bits) - 1, (1u64 << bits) - 1),
            'z' | '?' => (0, (1u64 << bits) - 1),
            d => (d.to_digit(16).unwrap_or(0) as u64, 0),
        };
        val::set_bits(&mut v, w, (k as u32 * bits) as i64, bits, &V::N(a, b));
    }
    (v, w)
}

/// Scan `input` from `*pos` according to `fmt`. Returns the converted items
/// (suppressed ones excluded) and the count, which is -1 when the input
/// ended before the first conversion.
pub fn scan(input: &[u8], pos: &mut usize, fmt: &str) -> (Vec<Item>, i32) {
    let f = fmt.as_bytes();
    let mut items = Vec::new();
    let mut count = 0;
    let mut i = 0;
    let mut eof = false;
    let skip_ws = |pos: &mut usize| {
        while *pos < input.len() && input[*pos].is_ascii_whitespace() {
            *pos += 1;
        }
    };
    while i < f.len() {
        let c = f[i];
        if c.is_ascii_whitespace() {
            skip_ws(pos);
            i += 1;
            continue;
        }
        if c != b'%' {
            if *pos < input.len() && input[*pos] == c {
                *pos += 1;
                i += 1;
                continue;
            }
            if *pos >= input.len() {
                eof = true;
            }
            break;
        }
        i += 1;
        let suppress = i < f.len() && f[i] == b'*';
        if suppress {
            i += 1;
        }
        let mut width = 0usize;
        while i < f.len() && f[i].is_ascii_digit() {
            width = width * 10 + (f[i] - b'0') as usize;
            i += 1;
        }
        if i >= f.len() {
            break;
        }
        let conv = f[i].to_ascii_lowercase();
        i += 1;
        if conv == b'%' {
            skip_ws(pos);
            if *pos < input.len() && input[*pos] == b'%' {
                *pos += 1;
                continue;
            }
            break;
        }
        if conv != b'c' {
            skip_ws(pos);
        }
        if *pos >= input.len() {
            eof = true;
            break;
        }
        let max = if width == 0 { usize::MAX } else { width };
        let start = *pos;
        let take = |pos: &mut usize, ok: &dyn Fn(u8, usize) -> bool| {
            let mut n = 0;
            while *pos < input.len() && n < max && ok(input[*pos], n) {
                *pos += 1;
                n += 1;
            }
        };
        let item = match conv {
            b'c' => {
                *pos += 1;
                Item::Num(V::from_u64(8, input[start] as u64), 8, false)
            }
            b's' => {
                take(pos, &|ch, _| !ch.is_ascii_whitespace());
                Item::Str(String::from_utf8_lossy(&input[start..*pos]).into_owned())
            }
            b'd' | b'u' => {
                take(pos, &|ch, n| ch.is_ascii_digit() || (n == 0 && (ch == b'-' || ch == b'+')) || ch == b'_');
                let s: String = String::from_utf8_lossy(&input[start..*pos]).replace('_', "");
                if s.is_empty() || s == "-" || s == "+" {
                    break;
                }
                let (v, w) = digits_value(&s, 10);
                Item::Num(v, w, s.starts_with('-'))
            }
            b'h' | b'x' | b'o' | b'b' => {
                let radix = match conv {
                    b'b' => 2,
                    b'o' => 8,
                    _ => 16,
                };
                take(pos, &|ch, _| ch == b'_' || matches!(ch.to_ascii_lowercase(), b'x' | b'z' | b'?') || (ch as char).to_digit(radix).is_some());
                let s: String = String::from_utf8_lossy(&input[start..*pos]).replace('_', "");
                if s.is_empty() {
                    break;
                }
                let (v, w) = digits_value(&s, radix);
                Item::Num(v, w, false)
            }
            b'f' | b'e' | b'g' | b't' => {
                take(pos, &|ch, n| ch.is_ascii_digit() || ch == b'.' || ch == b'e' || ch == b'E' || ((n == 0 || matches!(input[start + n - 1], b'e' | b'E')) && (ch == b'-' || ch == b'+')));
                let s = String::from_utf8_lossy(&input[start..*pos]).into_owned();
                match s.parse::<f64>() {
                    Ok(x) => Item::Real(x),
                    Err(_) => break,
                }
            }
            _ => break,
        };
        if !suppress {
            items.push(item);
            count += 1;
        }
    }
    (items, if count == 0 && eof { -1 } else { count })
}
