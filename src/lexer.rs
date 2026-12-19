//! Preprocessor and tokenizer.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Id(String),
    Kw(&'static str),
    Num(String),
    Str(String),
    Sys(String),
    Op(&'static str),
    /// time literal: value in the unit given by the suffix (`10ns`)
    Time(String),
    Eof,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub t: Tok,
    pub line: u32,
    pub file: u16,
}

#[derive(Debug)]
pub struct LexError {
    pub file: String,
    pub line: u32,
    pub msg: String,
}

pub const KEYWORDS: &[&str] = &[
    "module", "endmodule", "input", "output", "inout", "wire", "reg", "logic", "bit", "int",
    "integer", "byte", "shortint", "longint", "signed", "unsigned", "parameter", "localparam",
    "assign", "always", "always_comb", "always_ff", "always_latch", "initial", "final", "begin",
    "end", "if", "else", "case", "casez", "casex", "endcase", "default", "for", "while", "repeat",
    "forever", "do", "posedge", "negedge", "or", "function", "endfunction", "task", "endtask",
    "return", "automatic", "static", "void", "generate", "endgenerate", "genvar", "typedef", "enum",
    "unique", "priority", "unique0", "fork", "join", "join_any", "join_none", "wait", "tri",
    "supply0", "supply1", "break", "continue", "edge", "var", "time", "package", "endpackage",
    "import", "export", "struct", "union", "packed", "string", "foreach", "inside", "assert",
    "assume", "cover", "const", "interface", "endinterface", "modport", "real", "realtime",
    "shortreal", "disable", "type", "event", "iff", "matches", "tagged", "wand", "wor", "uwire",
    "triand", "trior", "tri0", "tri1", "ref", "null", "timeunit", "timeprecision", "trireg", "scalared", "vectored", "defparam", "primitive", "endprimitive", "table", "endtable", "specify", "endspecify", "program", "endprogram", "force", "release", "deassign",
];

fn kw(s: &str) -> Option<&'static str> {
    KEYWORDS.iter().find(|k| **k == s).copied()
}

// longest first
const OPERATORS: &[&str] = &[
    "<<<=", ">>>=", "===", "!==", "==?", "!=?", "<<<", ">>>", "<<=", ">>=", "->", "<->", "+:",
    "-:", "**", "==", "!=", "<=", ">=", "&&", "||", "<<", ">>", "~&", "~|", "~^", "^~", "+=", "-=",
    "*=", "/=", "%=", "&=", "|=", "^=", "++", "--", "::", ".*", "'{", "+", "-", "*", "/", "%",
    "<", ">", "!", "~", "&", "|", "^", "?", ":", ";", ",", ".", "(", ")", "[", "]", "{", "}", "#",
    "@", "=", "'", "$",
];

fn is_id_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}
fn is_id_char(c: u8) -> bool {
    is_id_start(c) || c.is_ascii_digit() || c == b'$'
}
fn is_space(c: u8) -> bool {
    c == b' ' || c == b'\t' || c == b'\r' || c == 0x0c
}

#[derive(Clone)]
struct Macro {
    params: Option<Vec<(String, Option<String>)>>,
    body: String,
}

/// Preprocessor + lexer state shared across files.
pub struct Lexer {
    pub files: Vec<String>,
    defines: HashMap<String, Macro>,
    pub incdirs: Vec<PathBuf>,
    pub toks: Vec<Token>,
    /// `timescale changes: (index of the next token, (unit, precision) as
    /// powers of ten of a second); None = `resetall
    pub ts_marks: Vec<(usize, Option<(i32, i32)>)>,
}

/// parse a time literal like "1ns" / "100 ps" into a power of ten of a second
pub fn time_exp(s: &str) -> Option<i32> {
    let s = s.trim();
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    let unit = s[digits.len()..].trim();
    let mag = match digits.as_str() {
        "1" => 0,
        "10" => 1,
        "100" => 2,
        _ => return None,
    };
    let u = match unit {
        "s" => 0,
        "ms" => -3,
        "us" => -6,
        "ns" => -9,
        "ps" => -12,
        "fs" => -15,
        _ => return None,
    };
    Some(u + mag)
}

impl Lexer {
    pub fn new() -> Self {
        Lexer { files: Vec::new(), defines: HashMap::new(), incdirs: Vec::new(), toks: Vec::new(), ts_marks: Vec::new() }
    }

    pub fn define(&mut self, name: &str, val: &str) {
        self.defines.insert(name.to_string(), Macro { params: None, body: val.to_string() });
    }

    pub fn lex_file(&mut self, path: &Path) -> Result<(), LexError> {
        let src = std::fs::read_to_string(path).map_err(|e| LexError {
            file: path.display().to_string(),
            line: 0,
            msg: e.to_string(),
        })?;
        self.lex_source(&path.display().to_string(), &src, path.parent().map(|p| p.to_path_buf()))
    }

    pub fn lex_source(&mut self, name: &str, src: &str, dir: Option<PathBuf>) -> Result<(), LexError> {
        let fid = self.files.len() as u16;
        self.files.push(name.to_string());
        let mut st = Scan { src: src.as_bytes().to_vec(), i: 0, line: 1, fid, dir, cond: Vec::new() };
        self.scan(&mut st)?;
        if !st.cond.is_empty() {
            return Err(LexError { file: name.to_string(), line: st.line, msg: "unterminated `ifdef".into() });
        }
        Ok(())
    }

    pub fn finish(mut self) -> (Vec<Token>, Vec<String>) {
        let line = self.toks.last().map(|t| t.line).unwrap_or(1);
        let file = self.toks.last().map(|t| t.file).unwrap_or(0);
        self.toks.push(Token { t: Tok::Eof, line, file });
        (self.toks, self.files)
    }

    fn err(&self, st: &Scan, msg: impl Into<String>) -> LexError {
        LexError { file: self.files[st.fid as usize].clone(), line: st.line, msg: msg.into() }
    }

    fn push(&mut self, st: &Scan, t: Tok) {
        if st.active() {
            self.toks.push(Token { t, line: st.line, file: st.fid });
        }
    }

    fn scan(&mut self, st: &mut Scan) -> Result<(), LexError> {
        while st.i < st.src.len() {
            let c = st.src[st.i];
            if c == b'\n' {
                st.line += 1;
                st.i += 1;
            } else if is_space(c) {
                st.i += 1;
            } else if st.starts("//") {
                while st.i < st.src.len() && st.src[st.i] != b'\n' {
                    st.i += 1;
                }
            } else if st.starts("/*") {
                st.i += 2;
                while st.i < st.src.len() && !st.starts("*/") {
                    if st.src[st.i] == b'\n' {
                        st.line += 1;
                    }
                    st.i += 1;
                }
                if st.i >= st.src.len() {
                    return Err(self.err(st, "unterminated comment"));
                }
                st.i += 2;
            } else if c == b'`' {
                self.directive(st)?;
            } else if !st.active() {
                // skip anything else inside an inactive conditional, but keep strings intact
                if c == b'"' {
                    st.i += 1;
                    while st.i < st.src.len() && st.src[st.i] != b'"' && st.src[st.i] != b'\n' {
                        if st.src[st.i] == b'\\' {
                            st.i += 1;
                        }
                        st.i += 1;
                    }
                }
                st.i += 1;
            } else if c == b'"' {
                let mut buf = Vec::new();
                st.i += 1;
                while st.i < st.src.len() && st.src[st.i] != b'"' {
                    if st.src[st.i] == b'\\' && st.i + 1 < st.src.len() {
                        let e = st.src[st.i + 1];
                        match e {
                            b'n' => buf.push(b'\n'),
                            b't' => buf.push(b'\t'),
                            b'\\' => buf.push(b'\\'),
                            b'"' => buf.push(b'"'),
                            b'\n' => st.line += 1,
                            b'0'..=b'7' => {
                                let mut v = 0u32;
                                let mut k = 0;
                                while k < 3 && st.i + 1 + k < st.src.len() && (b'0'..=b'7').contains(&st.src[st.i + 1 + k]) {
                                    v = v * 8 + (st.src[st.i + 1 + k] - b'0') as u32;
                                    k += 1;
                                }
                                buf.push(v as u8);
                                st.i += 2 + k;
                                continue;
                            }
                            _ => {
                                buf.push(b'\\');
                                buf.push(e)
                            }
                        }
                        st.i += 2;
                    } else {
                        if st.src[st.i] == b'\n' {
                            st.line += 1;
                        }
                        buf.push(st.src[st.i]);
                        st.i += 1;
                    }
                }
                st.i += 1;
                self.push(st, Tok::Str(String::from_utf8_lossy(&buf).into_owned()));
            } else if c == b'$' && st.i + 1 < st.src.len() && is_id_start(st.src[st.i + 1]) {
                let j = st.ident_end(st.i + 1);
                let s = st.text(st.i, j);
                st.i = j;
                self.push(st, Tok::Sys(s));
            } else if c.is_ascii_digit() {
                let mut j = st.i;
                while j < st.src.len() && (st.src[j].is_ascii_digit() || st.src[j] == b'_') {
                    j += 1;
                }
                let k = st.skip_ws(j);
                if k < st.src.len() && st.src[k] == b'\'' {
                    if let Some(e) = st.based_tail(k + 1) {
                        let t = st.collect(st.i, e);
                        st.i = e;
                        self.push(st, Tok::Num(t));
                        continue;
                    }
                }
                let mut real = false;
                if j < st.src.len() && st.src[j] == b'.' && j + 1 < st.src.len() && st.src[j + 1].is_ascii_digit() {
                    real = true;
                    j += 1;
                    while j < st.src.len() && (st.src[j].is_ascii_digit() || st.src[j] == b'_') {
                        j += 1;
                    }
                }
                if j < st.src.len() && (st.src[j] == b'e' || st.src[j] == b'E') {
                    let mut k = j + 1;
                    if k < st.src.len() && (st.src[k] == b'+' || st.src[k] == b'-') {
                        k += 1;
                    }
                    if k < st.src.len() && st.src[k].is_ascii_digit() {
                        real = true;
                        j = k;
                        while j < st.src.len() && st.src[j].is_ascii_digit() {
                            j += 1;
                        }
                    }
                }
                // time literal
                for unit in ["fs", "ps", "ns", "us", "ms", "s"] {
                    if st.src[j..].starts_with(unit.as_bytes())
                        && !(j + unit.len() < st.src.len() && is_id_char(st.src[j + unit.len()]))
                    {
                        let t = format!("{}{}", st.collect(st.i, j), unit);
                        st.i = j + unit.len();
                        self.push(st, Tok::Time(t));
                        real = false;
                        j = usize::MAX;
                        break;
                    }
                }
                if j == usize::MAX {
                    continue;
                }
                let _ = real;
                let t = st.collect(st.i, j);
                st.i = j;
                self.push(st, Tok::Num(t));
            } else if c == b'\'' && st.based_tail(st.i + 1).is_some() {
                let e = st.based_tail(st.i + 1).unwrap();
                let t = st.collect(st.i, e);
                st.i = e;
                self.push(st, Tok::Num(t));
            } else if c == b'\''
                && st.i + 1 < st.src.len()
                && b"01xXzZ".contains(&st.src[st.i + 1])
                && !(st.i + 2 < st.src.len() && is_id_char(st.src[st.i + 2]))
            {
                let t = st.text(st.i, st.i + 2);
                st.i += 2;
                self.push(st, Tok::Num(t));
            } else if is_id_start(c) {
                let j = st.ident_end(st.i);
                let s = st.text(st.i, j);
                st.i = j;
                let t = match kw(&s) {
                    Some(k) => Tok::Kw(k),
                    None => Tok::Id(s),
                };
                self.push(st, t);
            } else if c == b'\\' {
                let mut j = st.i + 1;
                while j < st.src.len() && !(is_space(st.src[j]) || st.src[j] == b'\n') {
                    j += 1;
                }
                let s = st.text(st.i + 1, j);
                st.i = j;
                self.push(st, Tok::Id(s));
            } else {
                match OPERATORS.iter().find(|op| st.starts(op)) {
                    Some(op) => {
                        st.i += op.len();
                        self.push(st, Tok::Op(op));
                    }
                    None => return Err(self.err(st, format!("unexpected character '{}'", c as char))),
                }
            }
        }
        Ok(())
    }

    fn directive(&mut self, st: &mut Scan) -> Result<(), LexError> {
        let j = st.ident_end(st.i + 1);
        let name = st.text(st.i + 1, j);
        st.i = j;
        match name.as_str() {
            "ifdef" | "ifndef" | "elsif" => {
                let k = st.skip_ws(st.i);
                let e = st.ident_end(k);
                let m = st.text(k, e);
                st.i = e;
                let def = self.defines.contains_key(&m);
                match name.as_str() {
                    "ifdef" => st.cond.push(Cond::new(st.active(), def)),
                    "ifndef" => st.cond.push(Cond::new(st.active(), !def)),
                    _ => {
                        let c = st.cond.last_mut().ok_or_else(|| LexError {
                            file: String::new(),
                            line: st.line,
                            msg: "`elsif without `ifdef".into(),
                        })?;
                        if c.taken {
                            c.on = false;
                        } else {
                            c.on = def;
                            c.taken = def;
                        }
                    }
                }
            }
            "else" => {
                let c = st.cond.last_mut().ok_or_else(|| LexError {
                    file: String::new(),
                    line: st.line,
                    msg: "`else without `ifdef".into(),
                })?;
                c.on = !c.taken;
                c.taken = true;
            }
            "endif" => {
                if st.cond.pop().is_none() {
                    return Err(self.err(st, "`endif without `ifdef"));
                }
            }
            _ if !st.active() => {}
            "define" => {
                let k = st.skip_ws(st.i);
                let e = st.ident_end(k);
                let m = st.text(k, e);
                st.i = e;
                let mut params = None;
                if st.i < st.src.len() && st.src[st.i] == b'(' {
                    let close = st.src[st.i..].iter().position(|&c| c == b')').map(|p| st.i + p);
                    let close = close.ok_or_else(|| self.err(st, "bad macro parameters"))?;
                    let inner = st.text(st.i + 1, close);
                    params = Some(
                        inner
                            .split(',')
                            .map(|p| {
                                let mut it = p.splitn(2, '=');
                                let n = it.next().unwrap().trim().to_string();
                                (n, it.next().map(|d| d.trim().to_string()))
                            })
                            .filter(|(n, _)| !n.is_empty())
                            .collect(),
                    );
                    st.i = close + 1;
                }
                // body to end of line, with backslash continuation
                let mut body = Vec::new();
                while st.i < st.src.len() && st.src[st.i] != b'\n' {
                    if st.src[st.i] == b'\\' && st.i + 1 < st.src.len() && st.src[st.i + 1] == b'\n' {
                        body.push(b'\n');
                        st.i += 2;
                        st.line += 1;
                        continue;
                    }
                    if st.starts("//") {
                        while st.i < st.src.len() && st.src[st.i] != b'\n' {
                            st.i += 1;
                        }
                        break;
                    }
                    body.push(st.src[st.i]);
                    st.i += 1;
                }
                let body = String::from_utf8_lossy(&body).trim().to_string();
                self.defines.insert(m, Macro { params, body });
            }
            "undef" => {
                let k = st.skip_ws(st.i);
                let e = st.ident_end(k);
                let m = st.text(k, e);
                st.i = e;
                self.defines.remove(&m);
            }
            "include" => {
                let k = st.skip_ws(st.i);
                let (open, close) = match st.src.get(k) {
                    Some(b'"') => (b'"', b'"'),
                    Some(b'<') => (b'<', b'>'),
                    _ => return Err(self.err(st, "bad `include")),
                };
                let _ = open;
                let end = st.src[k + 1..].iter().position(|&c| c == close).map(|p| k + 1 + p);
                let end = end.ok_or_else(|| self.err(st, "bad `include"))?;
                let fname = st.text(k + 1, end);
                st.i = end + 1;
                let mut cands = Vec::new();
                if let Some(d) = &st.dir {
                    cands.push(d.join(&fname));
                }
                for d in &self.incdirs {
                    cands.push(d.join(&fname));
                }
                cands.push(PathBuf::from(&fname));
                let path = cands.into_iter().find(|p| p.exists());
                let path = path.ok_or_else(|| self.err(st, format!("cannot find include file {}", fname)))?;
                self.lex_file(&path)?;
            }
            "timescale" => {
                let a = st.i;
                while st.i < st.src.len() && st.src[st.i] != b'\n' && !st.starts("//") {
                    st.i += 1;
                }
                let text = st.text(a, st.i);
                let mut it = text.splitn(2, '/');
                let u = it.next().and_then(time_exp);
                let p = it.next().and_then(time_exp);
                match (u, p) {
                    (Some(u), Some(p)) if p <= u => self.ts_marks.push((self.toks.len(), Some((u, p)))),
                    _ => return Err(self.err(st, format!("bad `timescale {}", text.trim()))),
                }
            }
            "resetall" => {
                self.ts_marks.push((self.toks.len(), None));
            }
            "default_nettype" | "celldefine" | "endcelldefine" | "pragma"
            | "line" | "unconnected_drive" | "nounconnected_drive" | "begin_keywords" | "end_keywords" => {
                while st.i < st.src.len() && st.src[st.i] != b'\n' {
                    st.i += 1;
                }
            }
            "__LINE__" => {
                let l = st.line.to_string();
                self.push(st, Tok::Num(l));
            }
            "__FILE__" => {
                let f = self.files[st.fid as usize].clone();
                self.push(st, Tok::Str(f));
            }
            _ => {
                let m = match self.defines.get(&name) {
                    Some(m) => m.clone(),
                    None => return Err(self.err(st, format!("undefined macro `{}", name))),
                };
                let mut body = m.body.clone();
                if let Some(params) = &m.params {
                    // parse actual arguments, respecting nesting
                    let k = st.skip_ws_nl(st.i);
                    if k >= st.src.len() || st.src[k] != b'(' {
                        return Err(self.err(st, format!("macro `{} needs arguments", name)));
                    }
                    let mut depth = 0;
                    let mut args = Vec::new();
                    let mut cur = Vec::new();
                    let mut p = k;
                    let mut in_str = false;
                    loop {
                        if p >= st.src.len() {
                            return Err(self.err(st, "unterminated macro arguments"));
                        }
                        let ch = st.src[p];
                        if ch == b'\n' {
                            st.line += 1;
                        }
                        if in_str {
                            cur.push(ch);
                            if ch == b'\\' {
                                p += 1;
                                cur.push(st.src[p]);
                            } else if ch == b'"' {
                                in_str = false;
                            }
                        } else if ch == b'"' {
                            in_str = true;
                            cur.push(ch);
                        } else if ch == b'(' || ch == b'[' || ch == b'{' {
                            if depth > 0 {
                                cur.push(ch);
                            }
                            depth += 1;
                        } else if ch == b')' || ch == b']' || ch == b'}' {
                            depth -= 1;
                            if depth == 0 {
                                args.push(String::from_utf8_lossy(&cur).trim().to_string());
                                break;
                            }
                            cur.push(ch);
                        } else if ch == b',' && depth == 1 {
                            args.push(String::from_utf8_lossy(&cur).trim().to_string());
                            cur.clear();
                        } else {
                            cur.push(ch);
                        }
                        p += 1;
                    }
                    st.i = p + 1;
                    let mut out = String::new();
                    // substitute parameters as whole identifiers
                    let b = body.as_bytes();
                    let mut q = 0;
                    while q < b.len() {
                        if is_id_start(b[q]) {
                            let mut e = q;
                            while e < b.len() && is_id_char(b[e]) {
                                e += 1;
                            }
                            let id = &body[q..e];
                            match params.iter().position(|(n, _)| n == id) {
                                Some(ix) => {
                                    let a = args.get(ix).cloned().filter(|a| !a.is_empty());
                                    let a = a.or_else(|| params[ix].1.clone()).unwrap_or_default();
                                    out.push_str(&a)
                                }
                                None => out.push_str(id),
                            }
                            q = e;
                        } else if b[q] == b'`' && q + 1 < b.len() && b[q + 1] == b'`' {
                            q += 2; // token pasting
                        } else if b[q] == b'`' && q + 1 < b.len() && b[q + 1] == b'"' {
                            out.push('"');
                            q += 2;
                        } else {
                            out.push(b[q] as char);
                            q += 1;
                        }
                    }
                    body = out;
                }
                // lex the expansion in place (same line)
                let line = st.line;
                let mut sub = Scan {
                    src: body.into_bytes(),
                    i: 0,
                    line,
                    fid: st.fid,
                    dir: st.dir.clone(),
                    cond: Vec::new(),
                };
                self.scan(&mut sub)?;
            }
        }
        Ok(())
    }
}

struct Cond {
    parent_on: bool,
    on: bool,
    taken: bool,
}
impl Cond {
    fn new(parent_on: bool, v: bool) -> Self {
        Cond { parent_on, on: v, taken: v }
    }
}

struct Scan {
    src: Vec<u8>,
    i: usize,
    line: u32,
    fid: u16,
    dir: Option<PathBuf>,
    cond: Vec<Cond>,
}

impl Scan {
    fn active(&self) -> bool {
        self.cond.iter().all(|c| c.on && c.parent_on)
    }
    fn starts(&self, s: &str) -> bool {
        self.src[self.i..].starts_with(s.as_bytes())
    }
    fn ident_end(&self, mut j: usize) -> usize {
        while j < self.src.len() && is_id_char(self.src[j]) {
            j += 1;
        }
        j
    }
    fn text(&self, a: usize, b: usize) -> String {
        String::from_utf8_lossy(&self.src[a..b]).into_owned()
    }
    fn skip_ws(&self, mut j: usize) -> usize {
        while j < self.src.len() && is_space(self.src[j]) {
            j += 1;
        }
        j
    }
    fn skip_ws_nl(&self, mut j: usize) -> usize {
        while j < self.src.len() && (is_space(self.src[j]) || self.src[j] == b'\n') {
            j += 1;
        }
        j
    }
    /// based literal tail after the quote: [sS]?[bodhBODH] digits
    fn based_tail(&self, mut j: usize) -> Option<usize> {
        let n = self.src.len();
        if j < n && (self.src[j] == b's' || self.src[j] == b'S') {
            j += 1;
        }
        if j < n && b"bBoOdDhH".contains(&self.src[j]) {
            j += 1;
            j = self.skip_ws(j);
            let st = j;
            while j < n && b"0123456789abcdefABCDEFxXzZ?_".contains(&self.src[j]) {
                j += 1;
            }
            if j > st {
                return Some(j);
            }
        }
        None
    }
    fn collect(&self, a: usize, b: usize) -> String {
        self.src[a..b].iter().filter(|c| !is_space(**c)).map(|&c| c as char).collect()
    }
}
