//! Parsing of covergroups (IEEE 1800-2017 §19).
//!
//! A child module of `parser`. The covergroup name becomes a type name, so
//! `cg c = new(...);` parses as a declaration. Transition operators (`=>`,
//! `[*`, `[->`, `[=`) are not produced by the lexer; the tokens of a bins
//! item are glued together before it is parsed.

use super::*;
use std::rc::Rc;

impl Parser {
    fn cv_word(&self, k: usize, s: &str) -> bool {
        match self.peek(k) {
            Tok::Id(x) => x == s && !self.plain(k),
            Tok::Kw(x) | Tok::Op(x) => *x == s,
            _ => false,
        }
    }

    fn cv_accept(&mut self, s: &str) -> bool {
        if self.cv_word(0, s) {
            self.adv();
            true
        } else {
            false
        }
    }

    fn cv_expect(&mut self, s: &str) -> R<()> {
        if self.cv_accept(s) {
            Ok(())
        } else {
            self.err(format!("expected '{}', got '{}'", s, tok_text(self.tok())))
        }
    }

    /// glue transition operators in the tokens from self.i to the next `;` at depth 0
    fn cv_glue(&mut self) {
        let pats: &[(&[&str], &'static str)] = &[(&["[", "->"], "[->"), (&["[", "*"], "[*"), (&["[", "="], "[="), (&["=", ">"], "=>")];
        let mut i = self.i;
        let mut depth = 0i32;
        while i < self.toks.len() {
            match &self.toks[i].t {
                Tok::Op("(" | "{" | "[") => depth += 1,
                Tok::Op(")" | "}" | "]") => depth -= 1,
                Tok::Op(";") if depth <= 0 => break,
                Tok::Eof => break,
                _ => {}
            }
            for (seq, op) in pats {
                let n = seq.len();
                if i + n <= self.toks.len() && seq.iter().enumerate().all(|(k, s)| matches!(&self.toks[i + k].t, Tok::Op(o) if o == s)) {
                    self.toks[i].t = Tok::Op(op);
                    self.toks.drain(i + 1..i + n);
                    break;
                }
            }
            i += 1;
        }
    }

    /// `( [tf_port_list] )` of a covergroup or its sample function
    fn cv_formals(&mut self) -> R<Vec<FuncArg>> {
        let l = self.loc();
        self.expect("(")?;
        let mut args = Vec::new();
        let mut d: &'static str = "input";
        let mut dt = DataType { kind: TypeKind::Implicit, signed: None, packed: vec![], loc: l };
        while !self.at(")") {
            match self.tok().clone() {
                Tok::Kw(k @ ("input" | "output" | "inout" | "ref")) => {
                    self.adv();
                    d = k;
                    let _ = self.accept("var");
                    dt = self.opt_dtype(true)?.unwrap();
                }
                Tok::Kw("const") if self.at_k(1, "ref") => {
                    self.i += 2;
                    d = "ref";
                    dt = self.opt_dtype(true)?.unwrap();
                }
                _ => {
                    if !(self.is_id(0) && (self.at_k(1, ",") || self.at_k(1, ")") || self.at_k(1, "=") || self.at_k(1, "["))) {
                        if let Some(t) = self.opt_dtype(false)? {
                            dt = t;
                        }
                    }
                }
            }
            let n = self.ident()?;
            let ud = self.udims()?;
            let default = if self.accept("=") { Some(self.expr()?) } else { None };
            args.push(FuncArg { dir: d, refk: 0, dt: dt.clone(), name: n, udims: ud, default });
            if !self.accept(",") {
                break;
            }
        }
        self.expect(")")?;
        Ok(args)
    }

    /// `covergroup name [(args)] [event] ; items endgroup [: name]`
    pub(super) fn covergroup(&mut self) -> R<Item> {
        let l = self.loc();
        self.adv();
        // `covergroup extends NAME ;` in a derived class
        let extends = self.word_k(0, "extends");
        if extends {
            self.adv();
            if self.cur_class.is_none() || !self.at_k(1, ";") {
                return self.err("covergroup extends NAME; is only allowed in a class");
            }
        }
        let name = self.ident()?;
        self.typedefs.insert(name.clone());
        let args = if self.at("(") { self.cv_formals()? } else { vec![] };
        let event = if self.at("@") && self.at_k(1, "@") {
            self.i += 2;
            self.expect("(")?;
            let begin = if self.accept("begin") {
                true
            } else {
                self.expect("end")?;
                false
            };
            let mut n = self.ident()?;
            while self.accept(".") {
                n = format!("{}.{}", n, self.ident()?);
            }
            self.expect(")")?;
            CgEvent::Block(begin, n)
        } else if self.accept("@") {
            CgEvent::Clock(self.event_expr()?)
        } else if self.cv_word(0, "with") && self.at_k(1, "function") {
            self.i += 2;
            self.cv_expect("sample")?;
            CgEvent::Sample(self.cv_formals()?)
        } else {
            CgEvent::None
        };
        self.expect(";")?;
        let mut cg = Covergroup { name, args, event, opts: vec![], points: vec![], crosses: vec![], extends, loc: l };
        loop {
            if matches!(self.tok(), Tok::Eof) {
                return self.err("missing endgroup");
            }
            if self.cv_accept("endgroup") {
                break;
            }
            if self.accept(";") {
                continue;
            }
            if self.cv_word(0, "option") || self.cv_word(0, "type_option") {
                cg.opts.push(self.cv_option()?);
                self.expect(";")?;
                continue;
            }
            let il = self.loc();
            // [data_type] [label :] coverpoint | [label :] cross
            let dt = if self.cv_word(0, "coverpoint") || self.cv_word(0, "cross") || (self.is_id(0) && self.at_k(1, ":")) {
                None
            } else {
                self.opt_dtype(false)?
            };
            let label = if self.is_id(0) && self.at_k(1, ":") {
                let n = self.ident()?;
                self.adv();
                Some(n)
            } else {
                None
            };
            if self.cv_accept("coverpoint") {
                let e = self.expr()?;
                let iff = self.cv_iff()?;
                let mut cp = Coverpoint { name: label, dt, e, iff, bins: vec![], opts: vec![], loc: il };
                if self.accept("{") {
                    while !self.accept("}") {
                        if matches!(self.tok(), Tok::Eof) {
                            return self.err("unterminated coverpoint");
                        }
                        if self.accept(";") {
                            continue;
                        }
                        if self.cv_word(0, "option") || self.cv_word(0, "type_option") {
                            cp.opts.push(self.cv_option()?);
                        } else {
                            cp.bins.push(self.cv_bins()?);
                        }
                        self.expect(";")?;
                    }
                } else {
                    self.expect(";")?;
                }
                cg.points.push(cp);
            } else if self.cv_accept("cross") {
                let mut items = vec![self.ident()?];
                while self.accept(",") {
                    items.push(self.ident()?);
                }
                let iff = self.cv_iff()?;
                let mut cr = Cross { name: label, items, iff, bins: vec![], opts: vec![], funcs: vec![], loc: il };
                if self.accept("{") {
                    while !self.accept("}") {
                        if matches!(self.tok(), Tok::Eof) {
                            return self.err("unterminated cross");
                        }
                        if self.accept(";") {
                            continue;
                        }
                        if self.at("function") {
                            // the implicit types of a cross body (§19.6.1.1)
                            self.typedefs.insert("CrossValType".into());
                            self.typedefs.insert("CrossQueueType".into());
                            cr.funcs.push(self.func()?);
                            continue;
                        }
                        if self.cv_word(0, "option") || self.cv_word(0, "type_option") {
                            cr.opts.push(self.cv_option()?);
                        } else {
                            let bl = self.loc();
                            let kind = self.cv_bins_kw()?;
                            let name = self.ident()?;
                            let arr = self.accept("[");
                            if arr {
                                self.expect("]")?;
                            }
                            self.expect("=")?;
                            let sel = self.cv_select()?;
                            let sel = self.cv_select_with(sel)?;
                            let iff = self.cv_iff()?;
                            cr.bins.push(CrossBins { kind, name, arr, sel, iff, loc: bl });
                        }
                        self.expect(";")?;
                    }
                } else {
                    self.expect(";")?;
                }
                cg.crosses.push(cr);
            } else {
                return self.err(format!("expected coverpoint, cross or option in covergroup, got '{}'", tok_text(self.tok())));
            }
        }
        self.end_label();
        Ok(Item::Covergroup(Rc::new(cg)))
    }

    fn cv_iff(&mut self) -> R<Option<Expr>> {
        if self.accept("iff") {
            self.expect("(")?;
            let e = self.expr()?;
            self.expect(")")?;
            Ok(Some(e))
        } else {
            Ok(None)
        }
    }

    fn cv_option(&mut self) -> R<CgOption> {
        let l = self.loc();
        let type_opt = self.cv_word(0, "type_option");
        self.adv();
        self.expect(".")?;
        let name = self.ident()?;
        self.expect("=")?;
        let val = self.expr()?;
        Ok(CgOption { type_opt, name, val, loc: l })
    }

    fn cv_bins_kw(&mut self) -> R<&'static str> {
        for k in ["bins", "ignore_bins", "illegal_bins"] {
            if self.cv_accept(k) {
                return Ok(k);
            }
        }
        self.err(format!("expected bins, ignore_bins or illegal_bins, got '{}'", tok_text(self.tok())))
    }

    fn cv_bins(&mut self) -> R<BinsDecl> {
        let l = self.loc();
        self.cv_glue();
        let wildcard = self.cv_accept("wildcard");
        let kind = self.cv_bins_kw()?;
        let name = self.ident()?;
        let arr = if self.accept("[") {
            if self.accept("]") {
                Some(None)
            } else {
                let n = self.expr()?;
                self.expect("]")?;
                Some(Some(n))
            }
        } else {
            None
        };
        self.expect("=")?;
        let spec = if self.accept("default") {
            if self.cv_accept("sequence") {
                BinsSpec::DefaultSeq
            } else {
                BinsSpec::Default
            }
        } else if self.at("{") {
            BinsSpec::Values(self.inside_set()?)
        } else if self.at("(") {
            let mut sets = vec![self.cv_trans_set()?];
            while self.at(",") && self.at_k(1, "(") {
                self.adv();
                sets.push(self.cv_trans_set()?);
            }
            BinsSpec::Trans(sets)
        } else if self.is_id(0) && self.cv_word(1, "with") {
            BinsSpec::Point(self.ident()?)
        } else {
            BinsSpec::Expr(self.expr()?)
        };
        let with = if self.cv_word(0, "with") && self.at_k(1, "(") {
            self.i += 2;
            let e = self.expr()?;
            self.expect(")")?;
            Some(e)
        } else {
            None
        };
        let iff = self.cv_iff()?;
        Ok(BinsDecl { kind, wildcard, name, arr, spec, with, iff, loc: l })
    }

    /// `( trans_range_list => trans_range_list ... )`
    fn cv_trans_set(&mut self) -> R<Vec<TransStep>> {
        self.expect("(")?;
        let mut steps = Vec::new();
        loop {
            let mut set = vec![self.range_or_expr()?];
            while self.accept(",") {
                set.push(self.range_or_expr()?);
            }
            let rep = if let Tok::Op(o @ ("[*" | "[->" | "[=")) = self.tok() {
                let k = match *o {
                    "[*" => RepKind::Consec,
                    "[->" => RepKind::Goto,
                    _ => RepKind::NonConsec,
                };
                self.adv();
                let lo = self.expr()?;
                let hi = if self.accept(":") { Some(self.expr()?) } else { None };
                self.expect("]")?;
                Some((k, lo, hi))
            } else {
                None
            };
            steps.push(TransStep { set, rep });
            if !self.accept("=>") {
                break;
            }
        }
        self.expect(")")?;
        Ok(steps)
    }

    fn cv_select(&mut self) -> R<SelectExpr> {
        let mut a = self.cv_select_and()?;
        while self.accept("||") {
            let b = self.cv_select_and()?;
            a = SelectExpr::Or(Box::new(a), Box::new(b));
        }
        Ok(a)
    }

    /// `select with (expr) [matches n]`, repeated
    fn cv_select_with(&mut self, mut s: SelectExpr) -> R<SelectExpr> {
        while self.cv_word(0, "with") {
            let l = self.loc();
            self.adv();
            self.expect("(")?;
            let e = self.expr()?;
            self.expect(")")?;
            let m = self.cv_matches()?;
            s = SelectExpr::With(Box::new(s), e, m, l);
        }
        Ok(s)
    }

    fn cv_matches(&mut self) -> R<Option<Expr>> {
        if !self.accept("matches") {
            return Ok(None);
        }
        let l = self.loc();
        if self.accept("$") {
            return Ok(Some(mk(ExprKind::Dollar, l)));
        }
        Ok(Some(self.unary()?))
    }

    fn cv_select_and(&mut self) -> R<SelectExpr> {
        let mut a = self.cv_select_un()?;
        while self.accept("&&") {
            let b = self.cv_select_un()?;
            a = SelectExpr::And(Box::new(a), Box::new(b));
        }
        Ok(a)
    }

    fn cv_select_un(&mut self) -> R<SelectExpr> {
        if self.accept("!") {
            return Ok(SelectExpr::Not(Box::new(self.cv_select_un()?)));
        }
        if self.accept("(") {
            let s = self.cv_select()?;
            self.expect(")")?;
            return self.cv_select_with(s);
        }
        let l = self.loc();
        if !self.cv_word(0, "binsof") {
            // cross_set_expression
            let e = self.unary()?;
            let m = self.cv_matches()?;
            return Ok(SelectExpr::Set(e, m, l));
        }
        self.cv_expect("binsof")?;
        self.expect("(")?;
        let p = self.ident()?;
        let b = if self.accept(".") { Some(self.ident()?) } else { None };
        self.expect(")")?;
        let isect = if self.cv_accept("intersect") { Some(self.inside_set()?) } else { None };
        self.cv_select_with(SelectExpr::Binsof(p, b, isect, l))
    }
}
