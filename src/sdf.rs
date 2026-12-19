//! Standard Delay Format files (IEEE 1497-2001): parsing into the entries
//! `$sdf_annotate` applies (see sdf_annotate.rs).
//!
//! The file is read as S-expressions with line numbers. Header entries
//! (DIVIDER, TIMESCALE) set how names and values are read; every CELL names
//! a cell type and an instance (a path below the annotation scope, empty
//! for the scope itself, or `*` for every instance of the cell type) and
//! carries DELAY (ABSOLUTE / INCREMENT: IOPATH with COND / CONDELSE,
//! INTERCONNECT, PORT, DEVICE, PATHPULSE, PATHPULSEPERCENT) and
//! TIMINGCHECK entries. Values are min:typ:max triples, each part optional.
//! Escaped characters (`\.`, `\[`) belong to the name they appear in, so
//! that `a\.b` is one instance and `a.b` a hierarchical path.

/// an S-expression with the line it starts on
#[derive(Debug, Clone)]
pub enum Sx {
    Atom(String, u32),
    /// a quoted string (without the quotes)
    Str(String, u32),
    List(Vec<Sx>, u32),
}

impl Sx {
    pub fn line(&self) -> u32 {
        match self {
            Sx::Atom(_, l) | Sx::Str(_, l) | Sx::List(_, l) => *l,
        }
    }
    /// the keyword of a list `(KEYWORD ...)`, upper case
    pub fn head(&self) -> Option<String> {
        match self {
            Sx::List(l, _) => match l.first() {
                Some(Sx::Atom(a, _)) => Some(a.to_ascii_uppercase()),
                _ => None,
            },
            _ => None,
        }
    }
    /// the items of a list after its keyword
    pub fn items(&self) -> &[Sx] {
        match self {
            Sx::List(l, _) if !l.is_empty() => &l[1..],
            _ => &[],
        }
    }
    pub fn atom(&self) -> Option<&str> {
        match self {
            Sx::Atom(a, _) | Sx::Str(a, _) => Some(a),
            _ => None,
        }
    }
    /// the source text of the expression (conditions)
    pub fn text(&self) -> String {
        match self {
            Sx::Atom(a, _) => a.clone(),
            Sx::Str(a, _) => format!("\"{}\"", a),
            Sx::List(l, _) => format!("({})", l.iter().map(|x| x.text()).collect::<Vec<_>>().join(" ")),
        }
    }
}

fn tokens(t: &str) -> Vec<(String, u32, bool)> {
    let mut out = Vec::new();
    let b = t.as_bytes();
    let mut i = 0;
    let mut line = 1u32;
    while i < b.len() {
        let c = b[i];
        if c == b'\n' {
            line += 1;
            i += 1;
        } else if c.is_ascii_whitespace() {
            i += 1;
        } else if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                if b[i] == b'\n' {
                    line += 1;
                }
                i += 1;
            }
            i += 2;
        } else if c == b'(' || c == b')' {
            out.push(((c as char).to_string(), line, false));
            i += 1;
        } else if c == b'"' {
            let (s, l0) = (i + 1, line);
            i += 1;
            while i < b.len() && b[i] != b'"' {
                if b[i] == b'\\' {
                    i += 1;
                }
                if i < b.len() && b[i] == b'\n' {
                    line += 1;
                }
                i += 1;
            }
            out.push((String::from_utf8_lossy(&b[s..i.min(b.len())]).into_owned(), l0, true));
            i += 1;
        } else {
            let s = i;
            while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'(' && b[i] != b')' {
                // an escaped character is part of the atom
                if b[i] == b'\\' && i + 1 < b.len() {
                    i += 1;
                }
                i += 1;
            }
            out.push((String::from_utf8_lossy(&b[s..i.min(b.len())]).into_owned(), line, false));
        }
    }
    out
}

fn parse_sx(toks: &[(String, u32, bool)], i: &mut usize) -> Result<Sx, (u32, String)> {
    let (t, line, q) = match toks.get(*i) {
        Some(t) => t.clone(),
        None => return Err((toks.last().map_or(1, |t| t.1), "unexpected end of file".into())),
    };
    *i += 1;
    if q {
        return Ok(Sx::Str(t, line));
    }
    if t == "(" {
        let mut l = Vec::new();
        loop {
            match toks.get(*i) {
                None => return Err((line, "unbalanced parentheses".into())),
                Some((x, _, false)) if x == ")" => break,
                _ => l.push(parse_sx(toks, i)?),
            }
        }
        *i += 1;
        Ok(Sx::List(l, line))
    } else if t == ")" {
        Err((line, "syntax error".into()))
    } else {
        Ok(Sx::Atom(t, line))
    }
}

/// a min:typ:max value; each part may be absent
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Mtm(pub [Option<f64>; 3]);

impl Mtm {
    /// the selected part (0 = min, 1 = typ, 2 = max)
    pub fn get(&self, sel: usize) -> Option<f64> {
        self.0[sel.min(2)]
    }
}

/// an rvalue `( [value] )`: None for `()`
fn rvalue(s: &Sx) -> Result<Option<Mtm>, String> {
    let txt = match s {
        Sx::List(l, _) => match l.as_slice() {
            [] => return Ok(None),
            [Sx::Atom(a, _)] => a.clone(),
            _ => return Err("malformed value".into()),
        },
        Sx::Atom(a, _) => a.clone(),
        Sx::Str(..) => return Err("malformed value".into()),
    };
    let num = |p: &str| -> Result<Option<f64>, String> {
        let p = p.trim();
        if p.is_empty() {
            Ok(None)
        } else {
            p.parse::<f64>().map(Some).map_err(|_| format!("bad number {}", p))
        }
    };
    let parts: Vec<&str> = txt.split(':').collect();
    Ok(Some(match parts.as_slice() {
        [v] => {
            let v = num(v)?;
            Mtm([v, v, v])
        }
        [a, b, c] => Mtm([num(a)?, num(b)?, num(c)?]),
        _ => return Err(format!("bad value {}", txt)),
    }))
}

/// a delay value of a list: `(v)` or `(v reject [error])`, each an rvalue
#[derive(Debug, Clone, Default)]
pub struct DelVal {
    pub delay: Option<Mtm>,
    pub reject: Option<Mtm>,
    pub error: Option<Mtm>,
}

fn delval(s: &Sx) -> Result<DelVal, String> {
    match s {
        // ((d) (r) (e)): a value with pulse limits
        Sx::List(l, _) if l.first().is_some_and(|x| matches!(x, Sx::List(..))) => {
            let mut v = DelVal::default();
            for (k, x) in l.iter().enumerate() {
                let r = rvalue(x)?;
                match k {
                    0 => v.delay = r,
                    1 => v.reject = r,
                    2 => v.error = r,
                    _ => return Err("malformed delay value".into()),
                }
            }
            Ok(v)
        }
        _ => Ok(DelVal { delay: rvalue(s)?, ..Default::default() }),
    }
}

/// the name with escapes removed
pub fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            if let Some(n) = it.next() {
                out.push(n);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// split a hierarchical identifier at unescaped dividers (escapes kept)
fn split_path(s: &str, div: char) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            out.last_mut().unwrap().push(c);
            if let Some(n) = it.next() {
                out.last_mut().unwrap().push(n);
            }
        } else if c == div {
            out.push(String::new());
        } else {
            out.last_mut().unwrap().push(c);
        }
    }
    out
}

/// a bit or part select of a port: [i] or [msb:lsb] (declared indices)
pub type Sel = Option<(i64, i64)>;

/// a port (or pin) below the cell instance: instance path, name, select
#[derive(Debug, Clone, PartialEq)]
pub struct PortPath {
    pub inst: Vec<String>,
    pub name: String,
    pub sel: Sel,
}

/// a trailing unescaped `[i]` or `[m:n]` of a raw name
fn split_select(raw: &str) -> Result<(String, Sel), String> {
    if !raw.ends_with(']') || raw.ends_with("\\]") {
        return Ok((raw.to_string(), None));
    }
    let open = match raw.rfind('[') {
        Some(p) if p == 0 || raw.as_bytes()[p - 1] != b'\\' => p,
        _ => return Ok((raw.to_string(), None)),
    };
    let inner = &raw[open + 1..raw.len() - 1];
    let num = |x: &str| x.trim().parse::<i64>().map_err(|_| format!("bad index in {}", raw));
    let sel = match inner.split_once(':') {
        Some((a, b)) => (num(a)?, num(b)?),
        None => {
            let i = num(inner)?;
            (i, i)
        }
    };
    Ok((raw[..open].to_string(), Some(sel)))
}

fn valid_ident(raw: &str) -> bool {
    let mut it = raw.chars();
    let mut any = false;
    while let Some(c) = it.next() {
        any = true;
        if c == '\\' {
            if it.next().is_none() {
                return false;
            }
        } else if !(c.is_ascii_alphanumeric() || c == '_' || c == '$' || c == '[' || c == ']' || c == ':' || c == '-') {
            return false;
        }
    }
    any
}

fn port_path(raw: &str, div: char) -> Result<PortPath, String> {
    let mut comps = split_path(raw, div);
    let last = comps.pop().unwrap_or_default();
    let (name, sel) = split_select(&last)?;
    if !comps.iter().all(|c| valid_ident(c)) || !valid_ident(&name) {
        return Err(format!("malformed port {}", raw));
    }
    Ok(PortPath { inst: comps.iter().map(|c| unescape(c)).collect(), name: unescape(&name), sel })
}

/// an edge of a port specification (posedge, negedge or a 1497 edge
/// identifier 01, 10, 0z, z1, 1z, z0)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SdfEdge {
    Pos,
    Neg,
    /// transitions as in `ast::TC_EDGES` (a mask)
    Mask(u8),
}

#[derive(Debug, Clone)]
pub struct PortSpec {
    pub port: PortPath,
    pub edge: Option<SdfEdge>,
}

fn edge_word(w: &str) -> Option<SdfEdge> {
    let w = w.to_ascii_lowercase();
    Some(match w.as_str() {
        "posedge" => SdfEdge::Pos,
        "negedge" => SdfEdge::Neg,
        _ => {
            let t: Vec<char> = w.chars().collect();
            if t.len() != 2 {
                return None;
            }
            let v = |c: char| match c {
                '0' => Some(0u8),
                '1' => Some(1),
                'x' => Some(2),
                'z' => Some(3),
                _ => None,
            };
            let (a, b) = (v(t[0])?, v(t[1])?);
            let a = a.min(2);
            let b = b.min(2);
            let i = crate::ast::TC_EDGES.iter().position(|e| *e == (a, b))?;
            SdfEdge::Mask(1 << i)
        }
    })
}

fn port_spec(s: &Sx, div: char) -> Result<PortSpec, String> {
    match s {
        Sx::Atom(a, _) => Ok(PortSpec { port: port_path(a, div)?, edge: None }),
        Sx::List(l, _) => match l.as_slice() {
            [Sx::Atom(e, _), Sx::Atom(p, _)] => {
                let edge = edge_word(e).ok_or_else(|| format!("bad edge {}", e))?;
                Ok(PortSpec { port: port_path(p, div)?, edge: Some(edge) })
            }
            _ => Err("malformed port specification".into()),
        },
        Sx::Str(..) => Err("malformed port specification".into()),
    }
}

/// which module paths an IOPATH annotates
#[derive(Debug, Clone)]
pub enum CondSel {
    /// a plain IOPATH: every path between the ports
    Any,
    /// COND: the paths whose condition is this expression (source text)
    Cond(String),
    /// CONDELSE: the `ifnone` paths
    Else,
}

#[derive(Debug, Clone)]
pub enum DelEntry {
    IoPath { sel: CondSel, src: PortSpec, dst: PortPath, vals: Vec<DelVal> },
    Interconnect { src: PortPath, dst: PortPath, vals: Vec<DelVal> },
    Port { port: PortPath, vals: Vec<DelVal> },
    Device { port: Option<PortPath>, vals: Vec<DelVal> },
    /// PATHPULSE[PERCENT] [in out] reject [error]
    PathPulse { ports: Option<(PortPath, PortPath)>, reject: Option<Mtm>, error: Option<Mtm>, percent: bool },
}

#[derive(Debug, Clone)]
pub struct Del {
    pub incr: bool,
    pub e: DelEntry,
    pub line: u32,
}

/// a timing check port: the port with its edge and an optional condition
#[derive(Debug, Clone)]
pub struct TcPort {
    pub spec: PortSpec,
    pub cond: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Tc {
    /// SETUP, HOLD, ...
    pub kind: String,
    pub ports: Vec<TcPort>,
    pub vals: Vec<Option<Mtm>>,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum InstSel {
    /// a path below the annotation scope (empty: the scope itself); a
    /// component `*` matches any instance name
    Path(Vec<String>),
    /// `*`: every instance of the cell type
    All,
}

#[derive(Debug, Clone)]
pub struct Cell {
    pub celltype: String,
    pub inst: InstSel,
    pub line: u32,
    pub dels: Vec<Del>,
    pub checks: Vec<Tc>,
}

#[derive(Debug, Default)]
pub struct SdfFile {
    /// the time unit as a power of ten of a second and a multiplier
    pub unit: (f64, i32),
    pub cells: Vec<Cell>,
    /// diagnostics: (line, message, error)
    pub msgs: Vec<(u32, String, bool)>,
}

fn timescale(it: &Sx) -> Option<(f64, i32)> {
    let txt: String = it.items().iter().filter_map(|x| x.atom()).collect::<Vec<_>>().join("");
    let n: String = txt.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let e = match txt[n.len()..].trim() {
        "s" => 0,
        "ms" => -3,
        "us" => -6,
        "ns" => -9,
        "ps" => -12,
        "fs" => -15,
        _ => return None,
    };
    let m = if n.is_empty() { 1.0 } else { n.parse().ok()? };
    Some((m, e))
}

fn vals(l: &[Sx]) -> Result<Vec<DelVal>, String> {
    l.iter().map(delval).collect()
}

fn del_entry(ent: &Sx, div: char) -> Result<Option<DelEntry>, String> {
    let a = ent.items();
    Ok(Some(match ent.head().as_deref() {
        Some("IOPATH") => {
            if a.len() < 2 {
                return Err("malformed IOPATH".into());
            }
            let src = port_spec(&a[0], div)?;
            let dst = match &a[1] {
                Sx::Atom(x, _) => port_path(x, div)?,
                _ => return Err("malformed IOPATH".into()),
            };
            // (RETAIN ...) is not simulated
            let rest: Vec<Sx> = a[2..].iter().filter(|x| x.head().as_deref() != Some("RETAIN")).cloned().collect();
            DelEntry::IoPath { sel: CondSel::Any, src, dst, vals: vals(&rest)? }
        }
        Some("COND") => {
            let io = match a.last() {
                Some(x) if x.head().as_deref() == Some("IOPATH") => x,
                _ => return Ok(None),
            };
            let mut parts = &a[..a.len() - 1];
            if let Some(Sx::Str(..)) = parts.first() {
                parts = &parts[1..];
            }
            let text: Vec<String> = parts.iter().map(|x| x.text()).collect();
            match del_entry(io, div)? {
                Some(DelEntry::IoPath { src, dst, vals, .. }) => DelEntry::IoPath { sel: CondSel::Cond(text.join(" ")), src, dst, vals },
                _ => return Ok(None),
            }
        }
        Some("CONDELSE") => match a.last() {
            Some(x) if x.head().as_deref() == Some("IOPATH") => match del_entry(x, div)? {
                Some(DelEntry::IoPath { src, dst, vals, .. }) => DelEntry::IoPath { sel: CondSel::Else, src, dst, vals },
                _ => return Ok(None),
            },
            _ => return Ok(None),
        },
        Some("INTERCONNECT") => match a {
            [Sx::Atom(s, _), Sx::Atom(d, _), rest @ ..] => DelEntry::Interconnect { src: port_path(s, div)?, dst: port_path(d, div)?, vals: vals(rest)? },
            _ => return Err("Invalid/malformed INTERCONNECT".into()),
        },
        Some("PORT") => match a {
            [Sx::Atom(p, _), rest @ ..] => DelEntry::Port { port: port_path(p, div)?, vals: vals(rest)? },
            _ => return Err("malformed PORT".into()),
        },
        Some("DEVICE") => match a {
            [Sx::Atom(p, _), rest @ ..] => DelEntry::Device { port: Some(port_path(p, div)?), vals: vals(rest)? },
            rest => DelEntry::Device { port: None, vals: vals(rest)? },
        },
        Some(h @ ("PATHPULSE" | "PATHPULSEPERCENT")) => {
            let (ports, rest) = match a {
                [Sx::Atom(i, _), Sx::Atom(o, _), rest @ ..] => (Some((port_path(i, div)?, port_path(o, div)?)), rest),
                rest => (None, rest),
            };
            let mut v = rest.iter().map(rvalue);
            let reject = v.next().transpose()?.flatten();
            let error = v.next().transpose()?.flatten();
            DelEntry::PathPulse { ports, reject, error, percent: h == "PATHPULSEPERCENT" }
        }
        _ => return Ok(None),
    }))
}

fn tc_port(s: &Sx, div: char) -> Result<TcPort, String> {
    if s.head().as_deref() == Some("COND") {
        let a = s.items();
        let (last, mut parts) = match a.split_last() {
            Some((l, p)) => (l, p),
            None => return Err("malformed COND".into()),
        };
        if let Some(Sx::Str(..)) = parts.first() {
            parts = &parts[1..];
        }
        let text: Vec<String> = parts.iter().map(|x| x.text()).collect();
        return Ok(TcPort { spec: port_spec(last, div)?, cond: Some(text.join(" ")) });
    }
    Ok(TcPort { spec: port_spec(s, div)?, cond: None })
}

fn timing_check(tc: &Sx, div: char) -> Result<Option<Tc>, String> {
    let kind = match tc.head() {
        Some(h) => h,
        None => return Ok(None),
    };
    let nports = match kind.as_str() {
        "SETUP" | "HOLD" | "SETUPHOLD" | "RECOVERY" | "REMOVAL" | "RECREM" | "SKEW" | "NOCHANGE" => 2,
        "WIDTH" | "PERIOD" => 1,
        _ => return Ok(None),
    };
    let a = tc.items();
    if a.len() <= nports {
        return Err(format!("malformed {}", kind));
    }
    let mut ports = Vec::new();
    for p in &a[..nports] {
        ports.push(tc_port(p, div)?);
    }
    let mut vs = Vec::new();
    for v in &a[nports..] {
        // SETUPHOLD / RECREM may end with (SCOND ...) (CCOND ...)
        if matches!(v.head().as_deref(), Some("SCOND" | "CCOND")) {
            continue;
        }
        vs.push(rvalue(v)?);
    }
    Ok(Some(Tc { kind, ports, vals: vs, line: tc.line() }))
}

/// read an SDF file; errors in one CELL skip that cell
pub fn parse(text: &str) -> SdfFile {
    let mut f = SdfFile { unit: (1.0, -9), ..Default::default() };
    let toks = tokens(text);
    let mut i = 0;
    let top = match parse_sx(&toks, &mut i) {
        Ok(t) => t,
        Err((l, m)) => {
            f.msgs.push((l, m, true));
            return f;
        }
    };
    if top.head().as_deref() != Some("DELAYFILE") {
        f.msgs.push((top.line(), "not an SDF file (no DELAYFILE)".into(), true));
        return f;
    }
    let mut div = '.';
    for it in top.items() {
        match it.head().as_deref() {
            Some("TIMESCALE") => match timescale(it) {
                Some(u) => f.unit = u,
                None => f.msgs.push((it.line(), "malformed TIMESCALE".into(), true)),
            },
            Some("DIVIDER") => {
                if let Some(d) = it.items().first().and_then(|x| x.atom()) {
                    div = d.chars().next().unwrap_or('.');
                }
            }
            Some("CELL") => match cell(it, div) {
                Ok(c) => f.cells.push(c),
                Err((l, m)) => f.msgs.push((l, m, true)),
            },
            _ => {}
        }
    }
    f
}

fn cell(it: &Sx, div: char) -> Result<Cell, (u32, String)> {
    let mut c = Cell { celltype: String::new(), inst: InstSel::Path(vec![]), line: it.line(), dels: vec![], checks: vec![] };
    for x in it.items() {
        let l = x.line();
        match x.head().as_deref() {
            Some("CELLTYPE") => c.celltype = x.items().first().and_then(|a| a.atom()).map(unescape).unwrap_or_default(),
            Some("INSTANCE") => {
                c.inst = match x.items() {
                    [] => InstSel::Path(vec![]),
                    [Sx::Atom(a, _)] if a == "*" => InstSel::All,
                    [Sx::Atom(a, _)] if split_path(a, div).iter().all(|p| p == "*" || valid_ident(p)) => InstSel::Path(split_path(a, div).iter().map(|p| unescape(p)).collect()),
                    _ => return Err((l, "Invalid/malformed INSTANCE argument".into())),
                };
            }
            Some("DELAY") => {
                for ab in x.items() {
                    let incr = match ab.head().as_deref() {
                        Some("ABSOLUTE") => false,
                        Some("INCREMENT") => true,
                        Some(h @ ("PATHPULSE" | "PATHPULSEPERCENT")) => {
                            let _ = h;
                            match del_entry(ab, div) {
                                Ok(Some(e)) => c.dels.push(Del { incr: false, e, line: ab.line() }),
                                Ok(None) => {}
                                Err(m) => return Err((ab.line(), m)),
                            }
                            continue;
                        }
                        _ => continue,
                    };
                    for ent in ab.items() {
                        match del_entry(ent, div) {
                            Ok(Some(e)) => c.dels.push(Del { incr, e, line: ent.line() }),
                            Ok(None) => {}
                            Err(m) => return Err((ent.line(), m)),
                        }
                    }
                }
            }
            Some("TIMINGCHECK") => {
                for tc in x.items() {
                    match timing_check(tc, div) {
                        Ok(Some(t)) => c.checks.push(t),
                        Ok(None) => {}
                        Err(m) => return Err((tc.line(), m)),
                    }
                }
            }
            _ => {}
        }
    }
    Ok(c)
}

/// the ports that INTERCONNECT and PORT entries delay (as paths relative
/// to the annotation scope; a wildcard instance contributes only the path
/// below the cell): elaboration inserts delay nodes at those ports
pub fn load_ports(f: &SdfFile) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    for c in &f.cells {
        let base: Vec<String> = match &c.inst {
            InstSel::Path(p) => p.clone(),
            InstSel::All => vec![],
        };
        for d in &c.dels {
            let p = match &d.e {
                DelEntry::Interconnect { dst, .. } => dst,
                DelEntry::Port { port, .. } => port,
                _ => continue,
            };
            let mut v: Vec<String> = base.iter().filter(|x| *x != "*").cloned().collect();
            if base.iter().any(|x| x == "*") {
                v.clear();
            }
            v.extend(p.inst.iter().cloned());
            v.push(p.name.clone());
            out.push(v);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_and_paths() {
        let f = parse(
            "(DELAYFILE (DIVIDER /) (TIMESCALE 100 ps)\n (CELL (CELLTYPE \"c\") (INSTANCE a\\/b/u)\n (DELAY (ABSOLUTE (IOPATH (posedge A[1]) Y (1:2:3) () (::4))\n (INTERCONNECT u/Q[2] v/I (5)))) (TIMINGCHECK (SETUP D (COND en (posedge C)) (7)))))",
        );
        assert!(f.msgs.is_empty(), "{:?}", f.msgs);
        assert_eq!(f.unit, (100.0, -12));
        let c = &f.cells[0];
        assert_eq!(c.inst, InstSel::Path(vec!["a/b".into(), "u".into()]));
        match &c.dels[0].e {
            DelEntry::IoPath { src, dst, vals, .. } => {
                assert_eq!(src.port.name, "A");
                assert_eq!(src.port.sel, Some((1, 1)));
                assert_eq!(src.edge, Some(SdfEdge::Pos));
                assert_eq!(dst.name, "Y");
                assert_eq!(vals[0].delay.unwrap().get(1), Some(2.0));
                assert!(vals[1].delay.is_none());
                assert_eq!(vals[2].delay.unwrap().get(1), None);
                assert_eq!(vals[2].delay.unwrap().get(2), Some(4.0));
            }
            e => panic!("{:?}", e),
        }
        match &c.dels[1].e {
            DelEntry::Interconnect { src, dst, .. } => {
                assert_eq!(src.inst, vec!["u".to_string()]);
                assert_eq!(src.sel, Some((2, 2)));
                assert_eq!((dst.inst.clone(), dst.name.as_str(), dst.sel), (vec!["v".to_string()], "I", None));
            }
            e => panic!("{:?}", e),
        }
        assert_eq!(c.checks[0].ports[1].cond.as_deref(), Some("en"));
        assert_eq!(c.dels[0].line, 3);
        assert_eq!(load_ports(&f), vec![vec!["a/b".to_string(), "u".into(), "v".into(), "I".into()]]);
    }

    #[test]
    fn malformed_instance() {
        let f = parse("(DELAYFILE (CELL (CELLTYPE \"c\") (INSTANCE +)) (CELL (CELLTYPE \"c\") (INSTANCE *)))");
        assert_eq!(f.cells.len(), 1);
        assert_eq!(f.msgs.len(), 1);
        assert_eq!(f.cells[0].inst, InstSel::All);
    }
}
