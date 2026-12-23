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
    /// an identifier that is never a keyword: an escaped identifier, or a
    /// keyword of a later standard that the active `begin_keywords set
    /// does not reserve (the parser must not take it as a contextual keyword)
    pub plain: bool,
    /// read under a 1364 keyword set (`begin_keywords, --std): the
    /// parser reports SystemVerilog-only syntax (IEEE 1800-2017 22.14)
    pub v1364: bool,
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
    "triand", "trior", "tri0", "tri1", "ref", "null", "timeunit", "timeprecision", "trireg", "scalared", "vectored", "defparam", "primitive", "endprimitive", "table", "endtable", "specify", "endspecify", "program", "endprogram", "force", "release", "deassign", "chandle",
];

/// A language version: the keyword set of IEEE 1800-2017 Annex B / 22.14.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Std {
    V1995,
    V2001,
    V2001Noconfig,
    V2005,
    Sv2005,
    Sv2009,
    Sv2012,
    Sv2017,
}

impl Std {
    /// a `begin_keywords version specifier
    pub fn from_specifier(s: &str) -> Option<Std> {
        Some(match s {
            "1364-1995" => Std::V1995,
            "1364-2001" => Std::V2001,
            "1364-2001-noconfig" => Std::V2001Noconfig,
            "1364-2005" => Std::V2005,
            "1800-2005" => Std::Sv2005,
            "1800-2009" => Std::Sv2009,
            "1800-2012" => Std::Sv2012,
            "1800-2017" | "1800-2023" => Std::Sv2017,
            _ => return None,
        })
    }

    /// a --std value: a version specifier or a short form
    pub fn parse(s: &str) -> Option<Std> {
        if let Some(v) = Std::from_specifier(s) {
            return Some(v);
        }
        Some(match s {
            "1995" => Std::V1995,
            "2001" => Std::V2001,
            "2001-noconfig" => Std::V2001Noconfig,
            "2005" => Std::V2005,
            "sv2005" | "2005-sv" => Std::Sv2005,
            "sv2009" | "2009" => Std::Sv2009,
            "sv2012" | "2012" => Std::Sv2012,
            "sv2017" | "2017" | "sv2023" | "2023" | "sv" => Std::Sv2017,
            _ => return None,
        })
    }
}

const KW_1995: &[&str] = &[
    "always", "and", "assign", "begin", "buf", "bufif0", "bufif1", "case", "casex", "casez", "cmos", "deassign",
    "default", "defparam", "disable", "edge", "else", "end", "endcase", "endfunction", "endmodule", "endprimitive",
    "endspecify", "endtable", "endtask", "event", "for", "force", "forever", "fork", "function", "highz0", "highz1",
    "if", "ifnone", "initial", "inout", "input", "integer", "join", "large", "macromodule", "medium", "module",
    "nand", "negedge", "nmos", "nor", "not", "notif0", "notif1", "or", "output", "parameter", "pmos", "posedge",
    "primitive", "pull0", "pull1", "pulldown", "pullup", "rcmos", "real", "realtime", "reg", "release", "repeat",
    "rnmos", "rpmos", "rtran", "rtranif0", "rtranif1", "scalared", "small", "specify", "specparam", "strong0",
    "strong1", "supply0", "supply1", "table", "task", "time", "tran", "tranif0", "tranif1", "tri", "tri0", "tri1",
    "triand", "trior", "trireg", "vectored", "wait", "wand", "weak0", "weak1", "while", "wire", "wor", "xnor", "xor",
];
const KW_2001: &[&str] = &[
    "automatic", "endgenerate", "generate", "genvar", "localparam", "noshowcancelled", "pulsestyle_ondetect",
    "pulsestyle_onevent", "showcancelled", "signed", "unsigned",
];
/// the configuration keywords of 1364-2001 (absent from "1364-2001-noconfig")
const KW_2001_CONFIG: &[&str] =
    &["cell", "config", "design", "endconfig", "incdir", "include", "instance", "liblist", "library", "use"];
const KW_2005: &[&str] = &["uwire"];
const KW_SV2005: &[&str] = &[
    "alias", "always_comb", "always_ff", "always_latch", "assert", "assume", "before", "bind", "bins", "binsof",
    "bit", "break", "byte", "chandle", "class", "clocking", "const", "constraint", "context", "continue", "cover",
    "covergroup", "coverpoint", "cross", "dist", "do", "endclass", "endclocking", "endgroup", "endinterface",
    "endpackage", "endprogram", "endproperty", "endsequence", "enum", "expect", "export", "extends", "extern",
    "final", "first_match", "foreach", "forkjoin", "iff", "ignore_bins", "illegal_bins", "import", "inside", "int",
    "interface", "intersect", "join_any", "join_none", "local", "logic", "longint", "matches", "modport", "new",
    "null", "package", "packed", "priority", "program", "property", "protected", "pure", "rand", "randc",
    "randcase", "randsequence", "ref", "return", "sequence", "shortint", "shortreal", "solve", "static", "string",
    "struct", "super", "tagged", "this", "throughout", "timeprecision", "timeunit", "type", "typedef", "union",
    "unique", "var", "virtual", "void", "wait_order", "wildcard", "with", "within",
];
const KW_SV2009: &[&str] = &[
    "accept_on", "checker", "endchecker", "eventually", "global", "implies", "let", "nexttime", "reject_on",
    "restrict", "s_always", "s_eventually", "s_nexttime", "s_until", "s_until_with", "strong", "sync_accept_on",
    "sync_reject_on", "unique0", "until", "until_with", "untyped", "weak",
];
const KW_SV2012: &[&str] = &["implements", "interconnect", "nettype", "soft"];

/// whether `w` is a reserved keyword of version `std`
pub fn is_keyword_of(std: Std, w: &str) -> bool {
    let has = |l: &[&str]| l.contains(&w);
    has(KW_1995)
        || std >= Std::V2001 && has(KW_2001)
        || (std == Std::V2001 || std >= Std::V2005) && has(KW_2001_CONFIG)
        || std >= Std::V2005 && has(KW_2005)
        || std >= Std::Sv2005 && has(KW_SV2005)
        || std >= Std::Sv2009 && has(KW_SV2009)
        || std >= Std::Sv2012 && has(KW_SV2012)
}

fn kw(s: &str) -> Option<&'static str> {
    KEYWORDS.iter().find(|k| **k == s).copied()
}

// longest first
const OPERATORS: &[&str] = &[
    "<<<=", ">>>=", "&&&", "===", "!==", "==?", "!=?", "<<<", ">>>", "<<=", ">>=", "->", "<->", "+:",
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
    /// `unconnected_drive changes (IEEE 1800-2017 22.9): (index of the next
    /// token, Some(true) pull1 / Some(false) pull0 / None no pull)
    pub ud_marks: Vec<(usize, Option<bool>)>,
    /// default language version (--std) and the one of .v files (--std-v)
    pub std: Std,
    pub std_v: Option<Std>,
    /// the default version of the current top-level file
    file_std: Std,
    /// `begin_keywords versions in effect, innermost last
    kw_stack: Vec<Std>,
    /// nesting of design elements (module ... endmodule) in the token stream
    unit_depth: u32,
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
        // the coverage control constants (IEEE 1800-2017 20.14.1)
        let defines = [
            ("SV_COV_START", "0"),
            ("SV_COV_STOP", "1"),
            ("SV_COV_RESET", "2"),
            ("SV_COV_CHECK", "3"),
            ("SV_COV_MODULE", "10"),
            ("SV_COV_HIER", "11"),
            ("SV_COV_ASSERTION", "20"),
            ("SV_COV_FSM_STATE", "21"),
            ("SV_COV_STATEMENT", "22"),
            ("SV_COV_TOGGLE", "23"),
            ("SV_COV_OVERFLOW", "-2"),
            ("SV_COV_ERROR", "-1"),
            ("SV_COV_NOCOV", "0"),
            ("SV_COV_OK", "1"),
            ("SV_COV_PARTIAL", "2"),
        ]
        .iter()
        .map(|(n, v)| (n.to_string(), Macro { params: None, body: v.to_string() }))
        .collect();
        Lexer {
            files: Vec::new(),
            defines,
            incdirs: Vec::new(),
            toks: Vec::new(),
            ts_marks: Vec::new(),
            ud_marks: Vec::new(),
            std: Std::Sv2017,
            std_v: None,
            file_std: Std::Sv2017,
            kw_stack: Vec::new(),
            unit_depth: 0,
        }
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
        let mut st = Scan { src: src.as_bytes().to_vec(), i: 0, line: 1, fid, dir, cond: Vec::new(), fixed_line: None, end_line: None };
        self.scan(&mut st)?;
        if !st.cond.is_empty() {
            return Err(LexError { file: name.to_string(), line: st.line, msg: "unterminated `ifdef".into() });
        }
        Ok(())
    }

    /// the declaration of the built-in class weak_reference (IEEE 1800-2023
    /// 8.30), as the first item of the compilation unit of a source that
    /// uses the name and does not declare it
    pub fn add_weak_reference(&mut self) {
        let is = |t: &Token, n: &str| matches!(&t.t, Tok::Id(x) if x == n);
        let uses: Vec<usize> = (0..self.toks.len()).filter(|&i| is(&self.toks[i], "weak_reference") && !self.toks[i].v1364).collect();
        let declared = |i: usize| i > 0 && (is(&self.toks[i - 1], "class") || matches!(&self.toks[i - 1].t, Tok::Kw("class")));
        if uses.is_empty() || uses.iter().any(|&i| declared(i)) {
            return;
        }
        let n = self.toks.len();
        let at = (self.toks[uses[0]].line, self.toks[uses[0]].file);
        self.kw_stack.clear();
        self.file_std = Std::Sv2017;
        if self.lex_source("weak_reference", WEAK_REFERENCE, None).is_err() {
            return;
        }
        self.files.pop();
        let user = self.toks.drain(..n).collect::<Vec<_>>();
        for t in &mut self.toks {
            (t.line, t.file) = at;
        }
        // (`std::weak_reference` is written without the package name)
        let mut moved = Vec::with_capacity(n + 1);
        let std = |i: usize| is(&user[i], "std") && matches!(user.get(i + 1).map(|t| &t.t), Some(Tok::Op("::"))) && user.get(i + 2).is_some_and(|t| is(t, "weak_reference"));
        for (i, t) in user.iter().enumerate() {
            moved.push(self.toks.len());
            if !(std(i) || i > 0 && std(i - 1)) {
                self.toks.push(t.clone());
            }
        }
        moved.push(self.toks.len());
        self.ts_marks.iter_mut().for_each(|m| m.0 = moved[m.0]);
        self.ud_marks.iter_mut().for_each(|m| m.0 = moved[m.0]);
    }

    pub fn finish(mut self) -> (Vec<Token>, Vec<String>) {
        let line = self.toks.last().map(|t| t.line).unwrap_or(1);
        let file = self.toks.last().map(|t| t.file).unwrap_or(0);
        self.toks.push(Token { t: Tok::Eof, line, file, plain: false, v1364: false });
        (self.toks, self.files)
    }

    fn err(&self, st: &Scan, msg: impl Into<String>) -> LexError {
        LexError { file: self.files[st.fid as usize].clone(), line: st.fixed_line.unwrap_or(st.line), msg: msg.into() }
    }

    fn push(&mut self, st: &Scan, t: Tok) {
        if st.active() {
            // design elements in the token stream, for `resetall
            if let Tok::Kw(k) = &t {
                match *k {
                    "module" | "macromodule" | "program" | "package" | "primitive" | "interface" if self.unit_depth == 0 => {
                        let after_virtual = matches!(self.toks.last(), Some(Token { t: Tok::Kw("virtual"), .. }));
                        if !after_virtual {
                            self.unit_depth = 1;
                        }
                    }
                    "class" if matches!(self.toks.last(), Some(Token { t: Tok::Kw("interface"), .. })) => {
                        // `interface class`: a class, not an interface
                        self.unit_depth = self.unit_depth.saturating_sub(1);
                    }
                    "endmodule" | "endprogram" | "endpackage" | "endprimitive" | "endinterface" => self.unit_depth = self.unit_depth.saturating_sub(1),
                    _ => {}
                }
            }
            // a size from a macro followed by a based literal: `W'h1
            if let Tok::Num(n) = &t {
                let nt = self.toks.len();
                let after_hash = nt >= 2 && matches!(self.toks[nt - 2].t, Tok::Op("#"));
                if n.starts_with('\'') && n.len() > 1 && !b"01xXzZ".contains(&n.as_bytes()[1]) && !after_hash {
                    if let Some(Token { t: Tok::Num(p), .. }) = self.toks.last_mut() {
                        if p.bytes().all(|c| c.is_ascii_digit() || c == b'_') {
                            p.push_str(n);
                            return;
                        }
                    }
                }
            }
            let v1364 = self.keywords() < Std::Sv2005;
            self.toks.push(Token { t, line: st.fixed_line.unwrap_or(st.line), file: st.fid, plain: false, v1364 });
        }
    }

    /// push an identifier that cannot be a keyword
    fn push_plain(&mut self, st: &Scan, s: String) {
        if st.active() {
            let v1364 = self.keywords() < Std::Sv2005;
            self.toks.push(Token { t: Tok::Id(s), line: st.fixed_line.unwrap_or(st.line), file: st.fid, plain: true, v1364 });
        }
    }

    /// the keyword set in effect: the innermost `begin_keywords, else the
    /// default version of the file being read
    pub fn keywords(&self) -> Std {
        self.kw_stack.last().copied().unwrap_or(self.file_std)
    }

    /// set the default versions from the --std / --std-v options
    pub fn set_std(&mut self, std: Option<&str>, std_v: Option<&str>) -> Result<(), String> {
        if let Some(s) = std {
            self.std = Std::parse(s).ok_or_else(|| format!("unknown language version '{}' (--std)", s))?;
        }
        self.std_v = match std_v {
            Some(s) => Some(Std::parse(s).ok_or_else(|| format!("unknown language version '{}' (--std-v)", s))?),
            None => None,
        };
        Ok(())
    }

    /// read a source file given on the command line or as a library: its
    /// default keyword set follows its extension (--std-v for .v/.vh/.vlib)
    pub fn lex_top_file(&mut self, path: &Path) -> Result<(), LexError> {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        self.file_std = match (ext, self.std_v) {
            ("v" | "vh" | "vlib", Some(v)) => v,
            _ => self.std,
        };
        self.lex_file(path)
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
                if st.starts("\"\"\"") {
                    let e = skip_string(&st.src, st.i);
                    st.line += st.src[st.i..e].iter().filter(|&&c| c == b'\n').count() as u32;
                    st.i = e;
                } else if c == b'"' {
                    st.i += 1;
                    while st.i < st.src.len() && st.src[st.i] != b'"' && st.src[st.i] != b'\n' {
                        if st.src[st.i] == b'\\' {
                            st.i += 1;
                            if st.src.get(st.i) == Some(&b'\n') {
                                st.line += 1;
                            }
                        }
                        st.i += 1;
                    }
                    // the closing quote; a newline is left to be counted
                    if st.src.get(st.i) == Some(&b'"') {
                        st.i += 1;
                    }
                } else {
                    st.i += 1;
                }
            } else if st.starts("(*") && st.src.get(st.skip_ws_nl(st.i + 2)) != Some(&b')') {
                // an attribute instance (* name [= value], ... *): accepted in
                // any position and ignored (IEEE 1800-2017 5.12); `(*)` is
                // the implicit event list
                let start_line = st.line;
                st.i += 2;
                while st.i < st.src.len() && !st.starts("*)") {
                    match st.src[st.i] {
                        b'\n' => {
                            st.line += 1;
                            st.i += 1;
                        }
                        b'"' => {
                            let e = skip_string(&st.src, st.i);
                            st.line += st.src[st.i..e].iter().filter(|&&c| c == b'\n').count() as u32;
                            st.i = e;
                        }
                        _ => st.i += 1,
                    }
                }
                if st.i >= st.src.len() {
                    st.line = start_line;
                    return Err(self.err(st, "unterminated attribute instance (* ... *)"));
                }
                st.i += 2;
            } else if c == b'"' {
                let mut buf = Vec::new();
                let triple = st.starts("\"\"\"");
                let first = st.line;
                st.i += if triple { 3 } else { 1 };
                while st.i < st.src.len() && if triple { !st.starts("\"\"\"") } else { st.src[st.i] != b'"' } {
                    if st.src[st.i] == b'\\' && st.i + 1 < st.src.len() {
                        let e = st.src[st.i + 1];
                        match e {
                            b'n' => buf.push(b'\n'),
                            b't' => buf.push(b'\t'),
                            b'\\' => buf.push(b'\\'),
                            b'"' => buf.push(b'"'),
                            b'v' => buf.push(0x0b),
                            b'f' => buf.push(0x0c),
                            b'a' => buf.push(0x07),
                            b'x' if st.src.get(st.i + 2).is_some_and(|c| c.is_ascii_hexdigit()) => {
                                // \xdd: one or two hex digits (IEEE 1800-2017 5.9.1)
                                let mut v = 0u32;
                                let mut k = 0;
                                while k < 2 && st.src.get(st.i + 2 + k).is_some_and(|c| c.is_ascii_hexdigit()) {
                                    v = v * 16 + (st.src[st.i + 2 + k] as char).to_digit(16).unwrap();
                                    k += 1;
                                }
                                buf.push(v as u8);
                                st.i += 2 + k;
                                continue;
                            }
                            b'\n' => st.line += 1,
                            b'0'..=b'7' => {
                                let mut v = 0u32;
                                let mut k = 0;
                                while k < 3 && st.i + 1 + k < st.src.len() && (b'0'..=b'7').contains(&st.src[st.i + 1 + k]) {
                                    v = v * 8 + (st.src[st.i + 1 + k] - b'0') as u32;
                                    k += 1;
                                }
                                buf.push(v as u8);
                                st.i += 1 + k;
                                continue;
                            }
                            _ => {
                                buf.push(b'\\');
                                buf.push(e)
                            }
                        }
                        st.i += 2;
                    } else {
                        if st.src[st.i] == b'\n' && triple {
                            st.line += 1;
                        } else if st.src[st.i] == b'\n' {
                            // only an escaped newline continues a string
                            // literal on the next line (IEEE 1800-2017 5.9)
                            return Err(self.err(st, "unterminated string literal (a newline in a string must be escaped with \\)"));
                        }
                        buf.push(st.src[st.i]);
                        st.i += 1;
                    }
                }
                if st.i >= st.src.len() {
                    if triple {
                        st.line = first;
                    }
                    return Err(self.err(st, "unterminated string literal"));
                }
                st.i += if triple { 3 } else { 1 };
                self.push(st, Tok::Str(String::from_utf8_lossy(&buf).into_owned()));
            } else if c == b'$' && st.i + 1 < st.src.len() && is_id_start(st.src[st.i + 1]) {
                let j = st.ident_end(st.i + 1);
                let s = st.text(st.i, j);
                st.i = j;
                if s == "$unit" {
                    // the compilation-unit scope, as in `$unit::name`
                    self.push_plain(st, s);
                    continue;
                }
                self.push(st, Tok::Sys(s));
            } else if c.is_ascii_digit() {
                let mut j = st.i;
                while j < st.src.len() && (st.src[j].is_ascii_digit() || st.src[j] == b'_') {
                    j += 1;
                }
                // a delay value is not the size of a based literal after
                // white space: `#1 'h5` is a delay and a value
                let after_hash = matches!(self.toks.last(), Some(Token { t: Tok::Op("#"), .. }));
                let k = if after_hash { j } else { st.skip_ws(j) };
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
                let std = self.keywords();
                if std != Std::Sv2017 && is_keyword_of(Std::Sv2017, &s) && !is_keyword_of(std, &s) {
                    // a keyword of a later standard: an ordinary identifier here
                    self.push_plain(st, s);
                    continue;
                }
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
                self.push_plain(st, s);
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

    /// expand the uses of macros without arguments in a directive's text
    fn expand_simple(&self, text: &str) -> String {
        let mut cur = text.to_string();
        for _ in 0..16 {
            if !cur.contains('`') {
                break;
            }
            let b = cur.as_bytes();
            let mut out = String::new();
            let mut q = 0;
            while q < b.len() {
                if b[q] == b'`' && b.get(q + 1).is_some_and(|&c| is_id_start(c)) {
                    let mut e = q + 1;
                    while e < b.len() && is_id_char(b[e]) {
                        e += 1;
                    }
                    match self.defines.get(&cur[q + 1..e]) {
                        Some(m) if m.params.is_none() => out.push_str(&m.body),
                        Some(m) => match macro_args(&cur, e) {
                            // actual arguments in parentheses
                            Some((args, after)) if args.len() <= m.params.as_ref().unwrap().len().max(1) => {
                                let params = m.params.as_ref().unwrap();
                                let vals: Option<Vec<String>> = params
                                    .iter()
                                    .enumerate()
                                    .map(|(ix, (_, d))| args.get(ix).cloned().filter(|a| !a.is_empty()).or_else(|| d.clone()).or_else(|| (ix < args.len()).then(String::new)))
                                    .collect();
                                match vals {
                                    Some(vals) => {
                                        out.push_str(&substitute(&m.body, params, &vals));
                                        q = after;
                                        continue;
                                    }
                                    None => out.push_str(&cur[q..e]),
                                }
                            }
                            _ => out.push_str(&cur[q..e]),
                        },
                        _ => out.push_str(&cur[q..e]),
                    }
                    q = e;
                } else {
                    let ch = cur[q..].chars().next().unwrap();
                    out.push(ch);
                    q += ch.len_utf8();
                }
            }
            if out == cur {
                break;
            }
            cur = out;
        }
        cur
    }

    /// read an included file: the directory of the including file first,
    /// then the include directories, then the current directory
    fn include_file(&mut self, st: &Scan, fname: &str) -> Result<(), LexError> {
        let mut cands = Vec::new();
        if let Some(d) = &st.dir {
            cands.push(d.join(fname));
        }
        for d in &self.incdirs {
            cands.push(d.join(fname));
        }
        cands.push(PathBuf::from(fname));
        let path = cands.into_iter().find(|p| p.exists());
        let path = path.ok_or_else(|| self.err(st, format!("cannot find include file {}", fname)))?;
        self.lex_file(&path)
    }

    /// the condition of `ifdef / `ifndef / `elsif: a macro name, or an
    /// expression in parentheses (see pp_cond.rs)
    fn condition(&self, st: &mut Scan, directive: &str) -> Result<bool, LexError> {
        let k = st.skip_ws(st.i);
        if st.src.get(k) == Some(&b'(') {
            let lines = |a: usize, b: usize| st.src[a..b].iter().filter(|&&c| c == b'\n').count() as u32;
            let r = crate::pp_cond::eval(&st.src, k, &|n| self.defines.contains_key(n));
            let (Ok((_, e)) | Err((e, _))) = &r;
            let n = lines(k, *e);
            st.line += n;
            return match r {
                Ok((v, e)) => {
                    st.i = e;
                    Ok(v)
                }
                Err((_, m)) => Err(self.err(st, m)),
            };
        }
        let e = st.ident_end(k);
        if e == k {
            return Err(self.err(st, format!("`{} needs a macro name or an expression in parentheses", directive)));
        }
        st.i = e;
        Ok(self.defines.contains_key(&st.text(k, e)))
    }

    fn directive(&mut self, st: &mut Scan) -> Result<(), LexError> {
        let j = st.ident_end(st.i + 1);
        let name = st.text(st.i + 1, j);
        st.i = j;
        match name.as_str() {
            "ifdef" | "ifndef" | "elsif" => {
                // the condition matters only where the text around the
                // conditional is used and no earlier branch was taken
                let used = match name.as_str() {
                    "elsif" => st.cond.last().map_or(false, |c| c.parent_on && !c.taken),
                    _ => st.active(),
                };
                let def = used && self.condition(st, &name)?;
                match name.as_str() {
                    "ifdef" => st.cond.push(Cond::new(st.active(), def)),
                    "ifndef" => st.cond.push(Cond::new(st.active(), !def)),
                    _ => {
                        if st.cond.is_empty() {
                            return Err(self.err(st, "`elsif without `ifdef"));
                        }
                        let c = st.cond.last_mut().unwrap();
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
                if st.cond.is_empty() {
                    return Err(self.err(st, "`else without `ifdef"));
                }
                let c = st.cond.last_mut().unwrap();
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
                    // formal arguments with optional defaults; defaults may nest
                    let mut depth = 0;
                    let mut p = st.i;
                    let mut list: Vec<(String, Option<String>)> = Vec::new();
                    let mut cur = Vec::new();
                    loop {
                        if p >= st.src.len() || st.src[p] == b'\n' {
                            return Err(self.err(st, "bad macro parameters"));
                        }
                        let ch = st.src[p];
                        if ch == b'"' {
                            let e = skip_string(&st.src, p);
                            cur.extend_from_slice(&st.src[p..e]);
                            p = e;
                            continue;
                        }
                        if ch == b'(' || ch == b'[' || ch == b'{' {
                            if depth > 0 {
                                cur.push(ch);
                            }
                            depth += 1;
                        } else if ch == b')' || ch == b']' || ch == b'}' {
                            depth -= 1;
                            if depth == 0 {
                                list.push(split_formal(&cur));
                                break;
                            }
                            cur.push(ch);
                        } else if ch == b',' && depth == 1 {
                            list.push(split_formal(&cur));
                            cur.clear();
                        } else {
                            cur.push(ch);
                        }
                        p += 1;
                    }
                    if list.len() == 1 && list[0].0.is_empty() {
                        list.clear();
                    }
                    params = Some(list);
                    st.i = p + 1;
                }
                // a directive name cannot be redefined as a macro (IEEE 1800-2017 22.5.1)
                if DIRECTIVES.contains(&m.as_str()) {
                    return Err(self.err(st, format!("`{} is a compiler directive and cannot be defined as a macro", m)));
                }
                let body = macro_body(st).ok_or_else(|| self.err(st, format!("unterminated string literal in the text of macro `{}", m)))?;
                self.defines.insert(m, Macro { params, body });
            }
            "undefineall" => {
                self.defines.clear();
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
                if st.src.get(k) == Some(&b'`') {
                    // the file name given by text macros: expand the rest of the line
                    let mut e = k;
                    while e < st.src.len() && st.src[e] != b'\n' {
                        e += 1;
                    }
                    let text = self.expand_simple(&st.text(k, e));
                    st.i = e;
                    let t = text.trim();
                    let fname = match (t.chars().next(), t.chars().last()) {
                        (Some('"'), Some('"')) | (Some('<'), Some('>')) if t.len() >= 2 => t[1..t.len() - 1].to_string(),
                        _ => return Err(self.err(st, format!("bad `include {}", t))),
                    };
                    return self.include_file(st, &fname);
                }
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
                self.include_file(st, &fname)?;
            }
            "timescale" => {
                let a = st.i;
                while st.i < st.src.len() && st.src[st.i] != b'\n' && !st.starts("//") {
                    st.i += 1;
                }
                // text macros in the directive's arguments are expanded
                let text = self.expand_simple(&st.text(a, st.i));
                let mut it = text.splitn(2, '/');
                let u = it.next().and_then(time_exp);
                let p = it.next().and_then(time_exp);
                match (u, p) {
                    (Some(u), Some(p)) if p <= u => self.ts_marks.push((self.toks.len(), Some((u, p)))),
                    _ => return Err(self.err(st, format!("bad `timescale {}", text.trim()))),
                }
            }
            "resetall" => {
                // only outside design elements (IEEE 1800-2017 22.3)
                if self.unit_depth > 0 {
                    return Err(self.err(st, "`resetall inside a design element"));
                }
                self.ts_marks.push((self.toks.len(), None));
                self.ud_marks.push((self.toks.len(), None));
            }
            "line" => {
                // `line number "filename" level (IEEE 1800-2017 22.12)
                let a = st.i;
                while st.i < st.src.len() && st.src[st.i] != b'\n' {
                    st.i += 1;
                }
                let text = st.text(a, st.i);
                if !line_directive_ok(&text) {
                    return Err(self.err(st, format!("bad `line directive: `line{}", text.trim_end())));
                }
            }
            "pragma" => {
                // `pragma pragma_name [expressions] (IEEE 1800-2017 22.11)
                let k = st.skip_ws(st.i);
                if st.ident_end(k) == k {
                    return Err(self.err(st, "`pragma needs a pragma name"));
                }
                while st.i < st.src.len() && st.src[st.i] != b'\n' {
                    st.i += 1;
                }
            }
            "unconnected_drive" => {
                // `unconnected_drive pull1 | pull0 (IEEE 1800-2017 22.9)
                let a = st.i;
                while st.i < st.src.len() && st.src[st.i] != b'\n' {
                    st.i += 1;
                }
                let text = self.expand_simple(&st.text(a, st.i));
                let arg = text.split("//").next().unwrap_or("").trim().to_string();
                match arg.as_str() {
                    "pull1" => self.ud_marks.push((self.toks.len(), Some(true))),
                    "pull0" => self.ud_marks.push((self.toks.len(), Some(false))),
                    _ => return Err(self.err(st, format!("`unconnected_drive needs pull0 or pull1, not `{}`", arg))),
                }
            }
            "nounconnected_drive" => {
                while st.i < st.src.len() && st.src[st.i] != b'\n' {
                    st.i += 1;
                }
                self.ud_marks.push((self.toks.len(), None));
            }
            "default_nettype" | "celldefine" | "endcelldefine" => {
                while st.i < st.src.len() && st.src[st.i] != b'\n' {
                    st.i += 1;
                }
            }
            "begin_keywords" => {
                // `begin_keywords "version_specifier" (IEEE 1800-2017 22.14)
                let k = st.skip_ws(st.i);
                if st.src.get(k) != Some(&b'"') {
                    return Err(self.err(st, "`begin_keywords needs a quoted version specifier"));
                }
                let e = skip_string(&st.src, k);
                let v = st.text(k + 1, e.saturating_sub(1).max(k + 1));
                st.i = e;
                match Std::from_specifier(&v) {
                    Some(sv) => self.kw_stack.push(sv),
                    None => return Err(self.err(st, format!("unknown `begin_keywords version specifier \"{}\"", v))),
                }
            }
            "end_keywords" => {
                if self.kw_stack.pop().is_none() {
                    return Err(self.err(st, "`end_keywords without `begin_keywords"));
                }
            }
            "__LINE__" => {
                let l = st.end_line.or(st.fixed_line).unwrap_or(st.line).to_string();
                self.push(st, Tok::Num(l));
            }
            "__FILE__" => {
                let f = self.files[st.fid as usize].clone();
                self.push(st, Tok::Str(f));
            }
            _ => {
                let use_line = st.fixed_line.unwrap_or(st.line);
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
                    loop {
                        if p >= st.src.len() {
                            return Err(self.err(st, "unterminated macro arguments"));
                        }
                        let ch = st.src[p];
                        if ch == b'\n' {
                            st.line += 1;
                        }
                        if ch == b'"' {
                            let e = skip_string(&st.src, p);
                            st.line += st.src[p..e].iter().filter(|&&c| c == b'\n').count() as u32;
                            cur.extend_from_slice(&st.src[p..e]);
                            p = e;
                            continue;
                        }
                        if ch == b'/' && st.src.get(p + 1) == Some(&b'/') {
                            while p < st.src.len() && st.src[p] != b'\n' {
                                p += 1;
                            }
                            continue;
                        }
                        if ch == b'/' && st.src.get(p + 1) == Some(&b'*') {
                            p += 2;
                            while p + 1 < st.src.len() && !(st.src[p] == b'*' && st.src[p + 1] == b'/') {
                                if st.src[p] == b'\n' {
                                    st.line += 1;
                                }
                                p += 1;
                            }
                            p += 2;
                            cur.push(b' ');
                            continue;
                        }
                        if ch == b'(' || ch == b'[' || ch == b'{' {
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
                    if params.is_empty() && args.len() == 1 && args[0].is_empty() {
                        args.clear();
                    }
                    if args.len() > params.len() {
                        return Err(self.err(st, format!("too many arguments to macro `{}", name)));
                    }
                    let mut vals = Vec::new();
                    for (ix, (pn, def)) in params.iter().enumerate() {
                        let a = args.get(ix).cloned().filter(|a| !a.is_empty());
                        match a.or_else(|| def.clone()) {
                            Some(v) => vals.push(v),
                            None if ix < args.len() => vals.push(String::new()),
                            None => return Err(self.err(st, format!("missing argument {} of macro `{}", pn, name))),
                        }
                    }
                    body = substitute(&body, params, &vals);
                }
                // lex the expansion in place (same line)
                // tokens of the expansion get the line of the macro use
                let line = use_line;
                // `__LINE__ in the expansion of a call spanning several lines is the
                // line of its closing parenthesis (as iverilog and Verilator do)
                let end_line = st.end_line.unwrap_or(st.line);
                let mut sub = Scan {
                    src: body.into_bytes(),
                    i: 0,
                    line,
                    fid: st.fid,
                    dir: st.dir.clone(),
                    cond: Vec::new(),
                    fixed_line: Some(line),
                    end_line: Some(end_line),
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
    /// inside a macro expansion: the line of the macro use
    fixed_line: Option<u32>,
    /// inside a macro expansion: the last line of the macro call (`__LINE__)
    end_line: Option<u32>,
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

/// (the handle is kept as a number, which does not keep the object alive)
const WEAK_REFERENCE: &str = "
class weak_reference #(type T = int);
  local longint unsigned id;
  function new(T referent); id = $__weak_id(referent); endfunction
  function T get(); T t; return $__weak_get(id, t); endfunction
  function void clear(); id = 0; endfunction
  static function longint get_id(T obj); return $__weak_id(obj); endfunction
endclass
";

/// the quotes of a string literal that may hold newlines and quotes
/// (IEEE 1800-2023 5.9)
const TRIPLE: &[u8] = b"\"\"\"";

/// end (exclusive) of the string literal starting at `p` (a `"`)
fn skip_string(src: &[u8], mut p: usize) -> usize {
    if src[p..].starts_with(TRIPLE) {
        p += 3;
        while p < src.len() && !src[p..].starts_with(TRIPLE) {
            p += if src[p] == b'\\' { 2 } else { 1 };
        }
        return (p + 3).min(src.len());
    }
    p += 1;
    while p < src.len() && src[p] != b'"' {
        if src[p] == b'\\' {
            p += 1;
        }
        p += 1;
    }
    (p + 1).min(src.len())
}

/// the actual arguments of a macro use in `text` whose name ends at `p`:
/// (arguments split at top-level commas, the position after the `)`)
fn macro_args(text: &str, mut p: usize) -> Option<(Vec<String>, usize)> {
    let b = text.as_bytes();
    while p < b.len() && (b[p] == b' ' || b[p] == b'\t') {
        p += 1;
    }
    if b.get(p) != Some(&b'(') {
        return None;
    }
    let mut args = Vec::new();
    let mut depth = 0;
    let mut a0 = p + 1;
    while p < b.len() {
        match b[p] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    args.push(text[a0..p].trim().to_string());
                    return Some((args, p + 1));
                }
            }
            b',' if depth == 1 => {
                args.push(text[a0..p].trim().to_string());
                a0 = p + 1;
            }
            b'"' => {
                p = skip_string(b, p);
                continue;
            }
            _ => {}
        }
        p += 1;
    }
    None
}

/// "name = default" of a macro formal argument
fn split_formal(b: &[u8]) -> (String, Option<String>) {
    let s = String::from_utf8_lossy(b);
    match s.find('=') {
        Some(e) => (s[..e].trim().to_string(), Some(s[e + 1..].trim().to_string())),
        None => (s.trim().to_string(), None),
    }
}

/// the text of a `define: to the end of the line, with backslash-newline
/// continuations (kept as newlines); comments are dropped (a // comment
/// ending in a backslash continues the macro); string literals are kept
/// the names of the compiler directives (IEEE 1800-2017 22.1)
const DIRECTIVES: &[&str] = &[
    "__FILE__", "__LINE__", "begin_keywords", "celldefine", "default_nettype", "define", "else", "elsif", "end_keywords",
    "endcelldefine", "endif", "ifdef", "ifndef", "include", "line", "nounconnected_drive", "pragma", "resetall",
    "timescale", "unconnected_drive", "undef", "undefineall",
];

/// the text after `line: number "filename" level
fn line_directive_ok(text: &str) -> bool {
    let t = text.trim();
    let digits = t.bytes().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 {
        return false;
    }
    let rest = t[digits..].trim_start();
    if !rest.starts_with('"') {
        return false;
    }
    let b = rest.as_bytes();
    let mut i = 1;
    while i < b.len() && b[i] != b'"' {
        if b[i] == b'\\' {
            i += 1;
        }
        i += 1;
    }
    if i >= b.len() {
        return false;
    }
    let mut lvl = rest[i + 1..].trim();
    if let Some(c) = lvl.find("//") {
        lvl = lvl[..c].trim();
    }
    matches!(lvl, "0" | "1" | "2")
}

/// the text of a macro (None: a string literal in it is not terminated on its line)
fn macro_body(st: &mut Scan) -> Option<String> {
    let mut body = Vec::new();
    let src = &st.src;
    let mut i = st.i;
    while i < src.len() && src[i] != b'\n' {
        let c = src[i];
        if c == b'\\' && (src.get(i + 1) == Some(&b'\n') || (src.get(i + 1) == Some(&b'\r') && src.get(i + 2) == Some(&b'\n'))) {
            body.push(b'\n');
            i += if src[i + 1] == b'\r' { 3 } else { 2 };
            st.line += 1;
            continue;
        }
        if c == b'/' && src.get(i + 1) == Some(&b'/') {
            let mut e = i;
            while e < src.len() && src[e] != b'\n' {
                e += 1;
            }
            // continuation at the end of the comment
            let mut t = e;
            while t > i && (src[t - 1] == b'\r' || src[t - 1] == b' ' || src[t - 1] == b'\t') {
                t -= 1;
            }
            if t > i + 2 && src[t - 1] == b'\\' && e < src.len() {
                body.push(b'\n');
                st.line += 1;
                i = e + 1;
                continue;
            }
            i = e;
            break;
        }
        if c == b'/' && src.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < src.len() && !(src[i] == b'*' && src[i + 1] == b'/') {
                if src[i] == b'\n' {
                    st.line += 1;
                }
                i += 1;
            }
            i += 2;
            body.push(b' ');
            continue;
        }
        if c == b'"' {
            let e = skip_string(src, i);
            if src[i..].starts_with(TRIPLE) {
                if e < i + 6 || !src[..e].ends_with(TRIPLE) {
                    return None;
                }
                st.line += src[i..e].iter().filter(|&&c| c == b'\n').count() as u32;
                body.extend_from_slice(&src[i..e]);
                i = e;
                continue;
            }
            // a string literal ends on its line (a `\` line continuation aside)
            let mut k = i + 1;
            while k < e {
                if src[k] == b'\\' {
                    k += 2;
                    continue;
                }
                if src[k] == b'\n' {
                    return None;
                }
                k += 1;
            }
            if e <= i + 1 || src[e - 1] != b'"' {
                return None;
            }
            body.extend_from_slice(&src[i..e]);
            i = e;
            continue;
        }
        body.push(c);
        i += 1;
    }
    st.i = i.min(src.len());
    Some(String::from_utf8_lossy(&body).trim().to_string())
}

/// substitute the actual arguments of a macro into its body: identifiers
/// outside string literals (and inside `" ... `" strings), `` pastes
/// tokens, `" makes a string quote and `\`" an escaped quote in it
fn substitute(body: &str, params: &[(String, Option<String>)], vals: &[String]) -> String {
    let b = body.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut q = 0;
    // inside a `" ... `" string
    let mut quoted = false;
    while q < b.len() {
        let c = b[q];
        if is_id_start(c) {
            let mut e = q;
            while e < b.len() && is_id_char(b[e]) {
                e += 1;
            }
            let id = &body[q..e];
            match params.iter().position(|(n, _)| n == id) {
                // the line breaks of an argument written on several lines
                // are white space in the string made from it
                Some(ix) if quoted => out.extend(vals[ix].bytes().map(|c| if c == b'\n' || c == b'\r' { b' ' } else { c })),
                Some(ix) => out.extend_from_slice(vals[ix].as_bytes()),
                None => out.extend_from_slice(id.as_bytes()),
            }
            q = e;
        } else if c == b'`' && b.get(q + 1) == Some(&b'`') {
            q += 2;
        } else if c == b'`' && b.get(q + 1) == Some(&b'"') {
            out.push(b'"');
            quoted = !quoted;
            q += 2;
        } else if c == b'`' && b.get(q + 1) == Some(&b'\\') && b.get(q + 2) == Some(&b'`') && b.get(q + 3) == Some(&b'"') {
            out.extend_from_slice(b"\\\"");
            q += 4;
        } else if c == b'`' && b.get(q + 1).map_or(false, |&d| is_id_start(d)) {
            // a macro name: copied verbatim
            let mut e = q + 1;
            while e < b.len() && is_id_char(b[e]) {
                e += 1;
            }
            out.extend_from_slice(&b[q..e]);
            q = e;
        } else if c == b'"' {
            let e = skip_string(b, q);
            out.extend_from_slice(&b[q..e]);
            q = e;
        } else if c == b'\\' {
            // escaped identifier: up to white space
            let mut e = q + 1;
            while e < b.len() && !b[e].is_ascii_whitespace() {
                e += 1;
            }
            out.extend_from_slice(&b[q..e]);
            q = e;
        } else if c.is_ascii_digit() {
            // numbers: do not substitute inside 'h1F or 1e3
            let mut e = q;
            while e < b.len() && is_id_char(b[e]) {
                e += 1;
            }
            out.extend_from_slice(&b[q..e]);
            q = e;
        } else {
            out.push(c);
            q += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
