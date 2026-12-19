//! Parsing of specify blocks (IEEE 1800-2017 §30, §31): specparams, module
//! path declarations and timing checks.
//!
//! A child module of `parser`. The lexer has no `=>` or `*>` operators
//! (and `&&&` may be written `&& &`); their token sequences are found before
//! an operand list is parsed and the first token is replaced by `;`, which
//! ends the expression.

use super::*;
use std::rc::Rc;

impl Parser {
    fn sp_word(&self, k: usize, s: &str) -> bool {
        match self.peek(k) {
            Tok::Id(x) => x == s,
            Tok::Kw(x) | Tok::Op(x) => *x == s,
            _ => false,
        }
    }

    /// `specparam [range] name = value, ...;` (as local parameters)
    pub(super) fn specparams(&mut self) -> R<Vec<Item>> {
        self.adv();
        if self.at("[") {
            // a range is allowed; the value's type is used
            while !self.at("]") && !matches!(self.tok(), Tok::Eof) {
                self.adv();
            }
            self.expect("]")?;
        }
        let mut out = Vec::new();
        let mut sp = Specify::default();
        loop {
            // PATHPULSE$ specparams have a (reject [, error]) value list
            if matches!(self.tok(), Tok::Id(n) if n.starts_with("PATHPULSE$")) && matches!(self.peek(1), Tok::Op("=")) {
                let n = match self.tok() {
                    Tok::Id(n) => n.clone(),
                    _ => unreachable!(),
                };
                self.adv();
                self.adv();
                let (r, e) = if self.accept("(") {
                    let r = self.sp_mintypmax()?;
                    let e = if self.accept(",") { Some(self.sp_mintypmax()?) } else { None };
                    self.expect(")")?;
                    (r, e)
                } else {
                    (self.sp_mintypmax()?, None)
                };
                sp.pulses.push((n["PATHPULSE$".len()..].to_string(), r, e));
            } else {
                let mut p = self.param_assign(None, true, false)?;
                p.spec = true;
                out.push(Item::Param(p));
            }
            if !self.accept(",") {
                break;
            }
        }
        self.expect(";")?;
        if !sp.pulses.is_empty() {
            out.push(Item::Specify(Rc::new(sp)));
        }
        Ok(out)
    }

    /// index of the first token of a top-level (depth 0) token sequence
    /// matching one of `pats`, before the closing `)` of the current list
    fn sp_find(&self, pats: &[&[&str]]) -> Option<usize> {
        self.sp_find_upto(pats, false)
    }

    /// as sp_find; with `arg`, the search also ends at a `,` at depth 0
    /// (the end of a timing check argument)
    fn sp_find_upto(&self, pats: &[&[&str]], arg: bool) -> Option<usize> {
        let mut depth = 0i32;
        let mut i = self.i;
        while i < self.toks.len() {
            match &self.toks[i].t {
                Tok::Op("(") | Tok::Op("[") | Tok::Op("{") => depth += 1,
                Tok::Op(")") | Tok::Op("]") | Tok::Op("}") => {
                    if depth == 0 {
                        return None;
                    }
                    depth -= 1
                }
                Tok::Op(";") | Tok::Eof => return None,
                Tok::Op(",") if arg && depth == 0 => return None,
                _ => {}
            }
            if depth == 0 {
                for p in pats {
                    if p.iter().enumerate().all(|(k, s)| matches!(self.toks.get(i + k).map(|t| &t.t), Some(Tok::Op(x)) if x == s)) {
                        return Some(i);
                    }
                }
            }
            i += 1;
        }
        None
    }

    /// a delay value: expr or min:typ:max (the typical value)
    fn sp_mintypmax(&mut self) -> R<Expr> {
        self.mintypmax()
    }

    pub(super) fn specify_block(&mut self) -> R<Vec<Item>> {
        let l = self.loc();
        self.adv();
        let mut sp = Specify::default();
        let mut out = Vec::new();
        while !self.at("endspecify") {
            if matches!(self.tok(), Tok::Eof) {
                return self.err("missing endspecify");
            }
            if self.sp_word(0, "specparam") {
                out.extend(self.specparams()?);
            } else if let Some(w) = ["showcancelled", "noshowcancelled", "pulsestyle_onevent", "pulsestyle_ondetect"].iter().find(|w| self.sp_word(0, w)) {
                self.adv();
                let mut outs = Vec::new();
                loop {
                    outs.push(self.expr()?);
                    if !self.accept(",") {
                        break;
                    }
                }
                self.expect(";")?;
                sp.styles.push((w.to_string(), outs));
            } else if let Tok::Sys(n) = self.tok().clone() {
                let tl = self.loc();
                self.adv();
                sp.checks.push(self.timing_check(n, tl)?);
            } else {
                sp.paths.push(self.spec_path()?);
            }
        }
        self.expect("endspecify")?;
        out.push(Item::Specify(Rc::new(sp)));
        let _ = l;
        Ok(out)
    }

    /// `[if (c) | ifnone] ( [edge] srcs [pol] =>|*> dsts ) = delays ;`
    fn spec_path(&mut self) -> R<SpecPath> {
        let l = self.loc();
        let mut cond = None;
        let mut ifnone = false;
        if self.accept("if") {
            self.expect("(")?;
            cond = Some(self.expr()?);
            self.expect(")")?;
        } else if self.sp_word(0, "ifnone") {
            self.adv();
            ifnone = true;
        }
        self.expect("(")?;
        let edge = if self.accept("posedge") {
            Edge::Pos
        } else if self.accept("negedge") {
            Edge::Neg
        } else {
            let _ = self.accept("edge");
            Edge::Any
        };
        // the connection operator, with an optional polarity before it
        let arrows: [&[&str]; 8] = [&["+", "=", ">"], &["-", "=", ">"], &["+=", ">"], &["-=", ">"], &["+", "*", ">"], &["-", "*", ">"], &["=", ">"], &["*", ">"]];
        let at = match self.sp_find(&arrows) {
            Some(p) => p,
            None => return self.err("expected => or *> in a module path"),
        };
        let first = std::mem::replace(&mut self.toks[at].t, Tok::Op(";"));
        let mut srcs = Vec::new();
        loop {
            srcs.push(self.expr()?);
            if !self.accept(",") {
                break;
            }
        }
        if self.i != at {
            return self.err("bad module path source");
        }
        self.toks[at].t = first;
        // skip the operator; it is full if it has a `*`
        let mut full = false;
        while !self.at(">") {
            full |= self.at("*");
            self.adv();
        }
        self.adv();
        let mut dsts = Vec::new();
        if self.accept("(") {
            // edge-sensitive path: (dsts [+|-]: data)
            loop {
                dsts.push(self.expr()?);
                if !self.accept(",") {
                    break;
                }
            }
            if self.accept("+:") || self.accept("-:") || self.accept(":") {
                self.expr()?;
            }
            self.expect(")")?;
        } else {
            loop {
                dsts.push(self.expr()?);
                if !self.accept(",") {
                    break;
                }
            }
        }
        self.expect(")")?;
        self.expect("=")?;
        let mut delays = Vec::new();
        if self.accept("(") {
            loop {
                delays.push(self.sp_mintypmax()?);
                if !self.accept(",") {
                    break;
                }
            }
            self.expect(")")?;
        } else {
            delays.push(self.sp_mintypmax()?);
        }
        self.expect(";")?;
        if !matches!(delays.len(), 1 | 2 | 3 | 6 | 12) {
            return Err(ParseError { loc: l, msg: format!("a module path takes 1, 2, 3, 6 or 12 delays, not {}", delays.len()) });
        }
        Ok(SpecPath { cond, ifnone, edge, srcs, full, dsts, delays, loc: l })
    }

    /// `$check ( args ) ;`
    fn timing_check(&mut self, name: String, l: Loc) -> R<TimingCheck> {
        self.expect("(")?;
        let mut args = Vec::new();
        loop {
            if self.at(",") || self.at(")") {
                args.push(None);
            } else {
                args.push(Some(self.tc_arg()?));
            }
            if !self.accept(",") {
                break;
            }
        }
        self.expect(")")?;
        self.expect(";")?;
        Ok(TimingCheck { name, args, loc: l })
    }

    /// a timing check argument: `[edge] signal [&&& cond]` or an expression
    fn tc_arg(&mut self) -> R<TcArg> {
        let mut edges = None;
        if self.accept("posedge") {
            edges = Some(TC_POS);
        } else if self.accept("negedge") {
            edges = Some(TC_NEG);
        } else if self.accept("edge") {
            // edge [01, 1x, ...]: the descriptors lex as numbers / identifiers
            self.expect("[")?;
            let mut m = 0u8;
            while !self.at("]") {
                let txt = match self.tok() {
                    Tok::Num(s) | Tok::Id(s) => s.clone(),
                    Tok::Op(",") => String::new(),
                    _ => return self.err("bad edge descriptor"),
                };
                self.adv();
                let mut cs: Vec<u8> = txt
                    .bytes()
                    .filter_map(|c| match c {
                        b'0' => Some(0),
                        b'1' => Some(1),
                        b'x' | b'X' | b'z' | b'Z' => Some(2),
                        _ => None,
                    })
                    .collect();
                // a descriptor split by the lexer (e.g. `x` `1`)
                if cs.len() == 1 {
                    if let Tok::Num(s) | Tok::Id(s) = self.tok().clone() {
                        if !self.at(",") {
                            self.adv();
                            cs.extend(s.bytes().filter_map(|c| match c {
                                b'0' => Some(0),
                                b'1' => Some(1),
                                b'x' | b'X' | b'z' | b'Z' => Some(2),
                                _ => None,
                            }));
                        }
                    }
                }
                if cs.len() == 2 {
                    if let Some(k) = TC_EDGES.iter().position(|e| *e == (cs[0], cs[1])) {
                        m |= 1 << k;
                    }
                }
            }
            self.expect("]")?;
            edges = Some(m);
        }
        let amp = self.sp_find_upto(&[&["&&&"], &["&&", "&"]], true);
        let e = match amp {
            Some(p) => {
                let first = std::mem::replace(&mut self.toks[p].t, Tok::Op(";"));
                let e = self.expr();
                self.toks[p].t = first;
                e?
            }
            None => self.expr()?,
        };
        if amp.is_some() {
            if !self.accept("&&&") {
                self.expect("&&")?;
                self.expect("&")?;
            }
            let c = self.expr()?;
            tc_cond_check(&c)?;
            return Ok(TcArg::Event(TcEvent { edges: edges.unwrap_or(TC_ANY), e, cond: Some(c) }));
        }
        Ok(match edges {
            Some(m) => TcArg::Event(TcEvent { edges: m, e, cond: None }),
            // a limit may be a min:typ:max expression
            None => TcArg::Expr(self.mintypmax_tail(e)?),
        })
    }
}

/// IEEE 1800-2017 31.4 / A.7.5.3 (1364-2005 15.1): a comparison of a timing
/// check condition with a constant (scalar_timing_check_condition) uses a
/// scalar_constant: 1'b0, 1'b1, 'b0, 'b1, 0 or 1 (no x / z, no wider or
/// signed sized constants). Any other expression, such as a comparison of
/// two signals, is the plain `expression` form of the condition.
fn tc_cond_check(c: &Expr) -> R<()> {
    if let ExprKind::Binop(op @ ("==" | "===" | "!=" | "!=="), _, r) = &c.k {
        let ok = match &r.k {
            ExprKind::Num(n) => {
                n.fill.is_none()
                    && n.b == BigUint::default()
                    && n.a <= BigUint::from(1u32)
                    && match n.size {
                        None => true,
                        Some(w) => w == 1 && !n.signed,
                    }
            }
            _ => true,
        };
        if !ok {
            return Err(ParseError {
                loc: c.loc,
                msg: format!("a timing check condition `{op}` must compare with a scalar constant (1'b0, 1'b1, 0 or 1)"),
            });
        }
    }
    Ok(())
}
