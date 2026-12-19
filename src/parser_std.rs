//! Language versions (IEEE 1800-2017 22.14): source read under a 1364
//! keyword set (`` `begin_keywords "1364-2005" ``, `--std 1364-2005`) is
//! Verilog, so SystemVerilog-only syntax in it is an error.
//!
//! A child module of `parser`. The keywords of later standards are already
//! ordinary identifiers there (the lexer marks every token read under a 1364
//! keyword set). This module reports the SystemVerilog syntax that does not
//! depend on a keyword: operators (`++`, `+=`, `::`, `'{`, casts, `==?`,
//! `<->`, `.*`, `##`), unbased unsized literals (`'0`) and time literals
//! (checked over the tokens before parsing), and, from the parser, labels
//! after `end` keywords, statement labels, declarations in unnamed blocks
//! and unpacked dimensions given by a size.

use super::*;

/// operators of IEEE 1800 that IEEE 1364 does not have
const SV_OPS: &[&str] = &[
    "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>=", "<<<=", ">>>=", "::", "'{", "'", "==?", "!=?",
    "<->", ".*",
];

fn std_err(loc: Loc, what: &str) -> ParseError {
    ParseError { loc, msg: format!("{} is SystemVerilog syntax, not allowed under a 1364 keyword set (`begin_keywords / --std)", what) }
}

impl Parser {
    /// the first SystemVerilog-only token read under a 1364 keyword set
    /// (recorded as if found by the parser)
    pub(super) fn check_1364_tokens(&mut self) {
        let r = self.find_1364_token();
        if let Err(e) = r {
            self.std_error = Some(e);
        }
    }

    fn find_1364_token(&self) -> Result<(), (usize, ParseError)> {
        for (k, t) in self.toks.iter().enumerate() {
            if !t.v1364 {
                continue;
            }
            let loc = Loc { line: t.line, file: t.file };
            match &t.t {
                Tok::Op(o) if SV_OPS.contains(o) => return Err((k, std_err(loc, &format!("`{}`", o)))),
                Tok::Op("#") if matches!(self.toks.get(k + 1), Some(n) if n.t == Tok::Op("#") && n.v1364) => {
                    return Err((k, std_err(loc, "a cycle delay `##`")));
                }
                Tok::Num(n) if n.len() == 2 && n.starts_with('\'') => return Err((k, std_err(loc, &format!("the unbased unsized literal `{}`", n)))),
                Tok::Time(n) => return Err((k, std_err(loc, &format!("the time literal `{}`", n)))),
                _ => {}
            }
        }
        Ok(())
    }

    /// whether the current token was read under a 1364 keyword set
    pub(super) fn in_1364(&self) -> bool {
        self.toks[self.i].v1364
    }

    /// report SystemVerilog-only syntax at the current token when it was
    /// read under a 1364 keyword set (the first one is kept and returned
    /// at the end of parsing)
    pub(super) fn sv_only(&mut self, what: &str) {
        if self.in_1364() && self.std_error.as_ref().map_or(true, |e| e.0 > self.i) {
            self.std_error = Some((self.i, std_err(self.loc(), what)));
        }
    }
}
