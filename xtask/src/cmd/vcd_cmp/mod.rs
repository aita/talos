//! `cargo xtask vcd-cmp A.vcd B.vcd`: compare the value changes of two VCD
//! files per signal name (used by tests/run_fst.sh to compare a VCD dump
//! with an FST dump converted back by fst2vcd). Vectors are compared after
//! extension to the declared width, reals as `%.14g`; several changes at
//! one time keep the last. Prints `NAME: [(t, 'v'), ...] != [...]` for
//! each difference and exits 1 if there is one.

use std::collections::{BTreeMap, BTreeSet};

type Hist = Vec<(i64, String)>;

/// `%.*g` formatting (Python / C)
fn fmt_g(x: f64, p: usize) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let p = p.max(1);
    let e = format!("{:.*e}", p - 1, x);
    let (mant, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let trim = |s: &str| -> String {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s.to_string()
        }
    };
    if exp < -4 || exp >= p as i32 {
        let sign = if exp < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", trim(mant), exp.abs())
    } else {
        trim(&format!("{:.*}", (p as i32 - 1 - exp) as usize, x))
    }
}

fn load(path: &str) -> Result<BTreeMap<String, Hist>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let toks: Vec<&str> = text.split_whitespace().collect();
    let tok = |i: usize| toks.get(i).copied().ok_or_else(|| format!("{path}: unexpected end of file"));
    let int = |s: &str| s.parse::<i64>().map_err(|_| format!("{path}: bad number '{s}'"));
    let mut ids: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let mut width: BTreeMap<String, usize> = BTreeMap::new();
    let mut sigs: BTreeMap<String, Hist> = BTreeMap::new();
    let mut scope: Vec<&str> = Vec::new();
    let mut t = 0i64;
    let mut i = 0;
    while i < toks.len() {
        let w = toks[i];
        match w {
            "$scope" => {
                scope.push(tok(i + 2)?);
                i += 4;
                continue;
            }
            "$upscope" => {
                scope.pop();
                i += 2;
                continue;
            }
            "$var" => {
                let size = int(tok(i + 2)?)?;
                let (code, name) = (tok(i + 3)?, tok(i + 4)?);
                let mut j = i + 5;
                while tok(j)? != "$end" {
                    j += 1;
                }
                let mut full: Vec<&str> = scope.clone();
                full.push(name);
                let full = full.join(".");
                ids.entry(code).or_default().push(full.clone());
                width.insert(full, size.max(0) as usize);
                i = j + 1;
                continue;
            }
            "$date" | "$version" | "$timescale" | "$comment" => {
                while tok(i)? != "$end" {
                    i += 1;
                }
                i += 1;
                continue;
            }
            _ => {}
        }
        if let Some(n) = w.strip_prefix('#') {
            t = int(n)?;
            i += 1;
            continue;
        }
        if w.starts_with('$') {
            i += 1;
            continue;
        }
        let first = w.chars().next().unwrap();
        let real = matches!(first, 'r' | 'R');
        let (val, code) = if matches!(first, 'b' | 'B') || real {
            i += 2;
            (&w[1..], tok(i - 1)?)
        } else {
            i += 1;
            (&w[..first.len_utf8()], &w[first.len_utf8()..])
        };
        for name in ids.get(code).map(Vec::as_slice).unwrap_or(&[]) {
            let size = width[name];
            let v = if real {
                if val.eq_ignore_ascii_case("nan") {
                    "nan".to_string()
                } else {
                    let x: f64 = val.trim().parse().map_err(|_| format!("{path}: bad real '{val}'"))?;
                    fmt_g(x, 14)
                }
            } else {
                let c0 = val.chars().next().ok_or_else(|| format!("{path}: empty value"))?;
                let ext = if matches!(c0, 'x' | 'X' | 'z' | 'Z') { c0 } else { '0' };
                let full: Vec<char> = std::iter::repeat_n(ext, size).chain(val.chars()).collect();
                // s[-0:] is the whole string
                let start = if size == 0 { 0 } else { full.len() - size };
                full[start..].iter().collect::<String>().to_lowercase()
            };
            let hist = sigs.entry(name.clone()).or_default();
            match hist.last_mut() {
                Some(last) if last.0 == t => *last = (t, v),
                Some(last) if last.1 == v => {}
                _ => hist.push((t, v)),
            }
        }
    }
    Ok(sigs)
}

fn repr(h: Option<&Hist>) -> String {
    match h {
        None => "None".into(),
        Some(h) => {
            let items: Vec<String> = h
                .iter()
                .map(|(t, v)| format!("({t}, {})", super::extlib::text::repr(v)))
                .collect();
            format!("[{}]", items.join(", "))
        }
    }
}

pub fn main(args: &[String]) -> i32 {
    let [a, b] = args else {
        eprintln!("usage: cargo xtask vcd-cmp A.vcd B.vcd");
        return 2;
    };
    let (a, b) = match (load(a), load(b)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => {
            eprintln!("vcd-cmp: {e}");
            return 1;
        }
    };
    let mut bad = false;
    let names: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    for k in names {
        // names in the FST carry the range: "a [3:0]"
        if a.get(k) != b.get(k) {
            println!("{k}: {} != {}", repr(a.get(k)), repr(b.get(k)));
            bad = true;
        }
    }
    i32::from(bad)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn g_format() {
        assert_eq!(fmt_g(1.5, 14), "1.5");
        assert_eq!(fmt_g(0.0, 14), "0");
        assert_eq!(fmt_g(-0.0, 14), "-0");
        assert_eq!(fmt_g(1e20, 14), "1e+20");
        assert_eq!(fmt_g(1.0 / 3.0, 14), "0.33333333333333");
        assert_eq!(fmt_g(0.0001, 14), "0.0001");
        assert_eq!(fmt_g(0.00001234, 14), "1.234e-05");
        assert_eq!(fmt_g(12345678901234.0, 14), "12345678901234");
        assert_eq!(fmt_g(123456789012345.0, 14), "1.2345678901234e+14");
        assert_eq!(fmt_g(99999999999999.9, 14), "1e+14");
    }

    #[test]
    fn compare() {
        let d = std::env::temp_dir().join(format!("vcdcmp{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let a = d.join("a.vcd");
        let b = d.join("b.vcd");
        std::fs::write(&a, "$scope module t $end $var wire 4 ! v $end $var real 64 \" r $end $upscope $end\n$enddefinitions $end\n#0 b1 ! r1.5 \"\n#5 b0001 !\n#7 bx !\n").unwrap();
        std::fs::write(&b, "$scope module t $end $var wire 4 # v $end $var real 64 $ r $end $upscope $end\n#0 b0001 # r1.50 $\n#7 bxxxx #\n").unwrap();
        let (x, y) = (load(a.to_str().unwrap()).unwrap(), load(b.to_str().unwrap()).unwrap());
        assert_eq!(x, y);
        assert_eq!(repr(x.get("t.v")), "[(0, '0001'), (7, 'xxxx')]");
        let _ = std::fs::remove_dir_all(&d);
    }
}
