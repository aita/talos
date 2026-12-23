//! Parsing of concurrent assertions, sequences and properties (IEEE 1800-2017 §16).
//!
//! A child module of `parser`: it extends `Parser` with the SVA grammar.
//! Multi-character SVA operators (`##`, `|->`, `[*` ...) are not produced by
//! the lexer, which keeps ordinary code unaffected; instead the tokens of an
//! assertion or declaration are glued together before it is parsed.

use super::*;

/// property-level words that are identifiers (not keywords) for the lexer
const SVA_WORDS: &[&str] = &[
    "and", "not", "intersect", "within", "throughout", "first_match", "until", "s_until", "until_with",
    "s_until_with", "implies", "nexttime", "s_nexttime", "s_always", "eventually", "s_eventually", "strong", "weak",
];

impl Parser {
    /// identifier or keyword `s` at offset k
    pub(super) fn word_k(&self, k: usize, s: &str) -> bool {
        match self.peek(k) {
            Tok::Id(x) => x == s && !self.plain(k),
            Tok::Kw(x) | Tok::Op(x) => *x == s,
            _ => false,
        }
    }

    fn word(&self, s: &str) -> bool {
        self.word_k(0, s)
    }

    pub(super) fn accept_word(&mut self, s: &str) -> bool {
        if self.word(s) {
            self.adv();
            true
        } else {
            false
        }
    }

    fn expect_word(&mut self, s: &str) -> R<()> {
        if self.accept_word(s) {
            Ok(())
        } else {
            self.err(format!("expected '{}', got '{}'", s, tok_text(self.tok())))
        }
    }

    /// Glue SVA operator tokens in toks[from..to); returns the new end.
    pub(super) fn sva_glue(&mut self, from: usize, mut to: usize) -> usize {
        let pats: &[(&[&str], &'static str)] = &[
            (&["[", "+", "]"], "[+]"),
            (&["[", "->"], "[->"),
            (&["[", "*"], "[*"),
            (&["[", "="], "[="),
            (&["|", "->"], "|->"),
            (&["|=", ">"], "|=>"),
            (&["#", "-", "#"], "#-#"),
            (&["#", "=", "#"], "#=#"),
            (&["#", "#"], "##"),
        ];
        let mut i = from;
        while i < to {
            for (seq, op) in pats {
                let n = seq.len();
                if i + n <= to && seq.iter().enumerate().all(|(k, s)| matches!(&self.toks[i + k].t, Tok::Op(o) if o == s)) {
                    self.toks[i].t = Tok::Op(op);
                    self.toks.drain(i + 1..i + n);
                    to -= n - 1;
                    break;
                }
            }
            i += 1;
        }
        to
    }

    /// index of the token after the parenthesized group starting at self.i
    pub(super) fn paren_end(&self) -> usize {
        let mut depth = 0i32;
        let mut j = self.i;
        while j < self.toks.len() {
            match &self.toks[j].t {
                Tok::Op("(") => depth += 1,
                Tok::Op(")") => {
                    depth -= 1;
                    if depth == 0 {
                        return j + 1;
                    }
                }
                Tok::Eof => return j,
                _ => {}
            }
            j += 1;
        }
        j
    }

    /// `[label:] assert|assume|cover property|sequence ( spec ) action_block`
    pub(super) fn sva_is_assertion(&self) -> bool {
        let mut k = 0;
        if self.is_id(0) && self.at_k(1, ":") {
            k = 2;
        }
        (matches!(self.peek(k), Tok::Kw("assert" | "assume" | "cover")) && (self.word_k(k + 1, "property") || self.word_k(k + 1, "sequence")))
            || (self.word_k(k, "restrict") && self.word_k(k + 1, "property"))
    }

    pub(super) fn sva_assertion(&mut self) -> R<Option<Item>> {
        let l = self.loc();
        let label = if self.is_id(0) && self.at_k(1, ":") {
            let n = self.ident()?;
            self.adv();
            Some(n)
        } else {
            None
        };
        if self.accept_word("restrict") {
            // restrict property: a constraint for formal tools; no effect in simulation
            self.skip_to_semi()?;
            return Ok(None);
        }
        let kind = match self.tok() {
            Tok::Kw("assert") => "assert",
            Tok::Kw("assume") => "assume",
            _ => "cover",
        };
        self.adv();
        if !self.accept_word("property") {
            self.expect_word("sequence")?;
        }
        if !self.at("(") {
            return self.err("expected '(' after property");
        }
        let end = self.paren_end();
        self.sva_glue(self.i, end);
        self.expect("(")?;
        let prop = self.prop_spec()?;
        self.expect(")")?;
        let pass = if self.at("else") || self.at(";") { None } else { Some(self.stmt()?) };
        if pass.is_none() {
            let _ = self.accept(";");
        }
        let fail = if self.accept("else") { Some(self.stmt_or_null()?) } else { None };
        Ok(Some(Item::Assertion(Box::new(ConcAssert { kind, label, prop, pass, fail, loc: l }))))
    }

    /// `expect (property_spec) action_block`
    pub(super) fn sva_expect(&mut self) -> R<ConcAssert> {
        let l = self.loc();
        self.adv();
        let end = self.paren_end();
        self.sva_glue(self.i, end);
        self.expect("(")?;
        let prop = self.prop_spec()?;
        self.expect(")")?;
        let pass = if self.at("else") || self.at(";") { None } else { Some(self.stmt()?) };
        if pass.is_none() {
            let _ = self.accept(";");
        }
        let fail = if self.accept("else") { Some(self.stmt_or_null()?) } else { None };
        Ok(ConcAssert { kind: "expect", label: None, prop, pass, fail, loc: l })
    }

    /// property / sequence declaration
    pub(super) fn sva_decl(&mut self) -> R<Item> {
        let l = self.loc();
        let is_seq = self.word("sequence");
        self.adv();
        let endw = if is_seq { "endsequence" } else { "endproperty" };
        // glue up to the end keyword
        let mut j = self.i;
        while j < self.toks.len() && !matches!(&self.toks[j].t, Tok::Id(s) if s == endw) && self.toks[j].t != Tok::Eof {
            j += 1;
        }
        self.sva_glue(self.i, j);
        let name = self.ident()?;
        let mut args = Vec::new();
        if self.accept("(") {
            let mut last_kind = "untyped";
            let mut last_ty: Option<DataType> = None;
            let mut last_dir = "input";
            let mut last_local: Option<&'static str> = None;
            while !self.at(")") {
                let mut local = if self.accept_word("local") {
                    // the direction defaults to the previous local formal's
                    for d in ["input", "inout", "output"] {
                        if self.accept(d) {
                            last_dir = d;
                        }
                    }
                    Some(last_dir)
                } else {
                    if self.at("inout") || self.at("output") {
                        return self.err("a direction other than input needs a local variable formal argument ('local')");
                    }
                    let _ = self.accept("input");
                    None
                };
                let (kind, ty) = if let Some(k) = ["untyped", "sequence", "property", "event"].iter().find(|k| self.word(k)) {
                    self.adv();
                    (*k, None)
                } else if self.is_id(0) && (self.at_k(1, ",") || self.at_k(1, ")") || self.at_k(1, "=") || self.at_k(1, "[")) {
                    // no type: same as the previous formal (also its local
                    // qualifier and direction, 16.8.2)
                    if local.is_none() {
                        local = last_local;
                    }
                    (last_kind, last_ty.clone())
                } else {
                    ("data", Some(self.data_type()?))
                };
                last_kind = kind;
                last_ty = ty.clone();
                last_local = local;
                let n = self.ident()?;
                let _ = self.udims()?;
                let default = if self.accept("=") { Some(self.p_prop()?) } else { None };
                if local.is_some() && kind != "data" {
                    return self.err(format!("local variable formal argument {} needs a data type", n));
                }
                if local.is_some_and(|d| d != "input") && default.is_some() {
                    return self.err(format!("local {} formal argument {} cannot have a default", local.unwrap_or(""), n));
                }
                args.push(PropArg { name: n, kind, ty, default, local });
                if !self.accept(",") {
                    break;
                }
            }
            self.expect(")")?;
        }
        self.expect(";")?;
        // local variable declarations (16.10)
        let mut locals = Vec::new();
        while self.is_decl_start() && !self.at("(") {
            locals.extend(self.decl()?);
        }
        let body = self.prop_spec()?;
        let _ = self.accept(";");
        self.expect_word(endw)?;
        self.end_label();
        Ok(Item::PropDecl(std::rc::Rc::new(PropDecl { name, is_seq, args, locals, body, loc: l })))
    }

    /// `[default] clocking [name] @(ev); ... endclocking`, `default clocking name;`,
    /// `default disable iff (e);` (`global` already taken)
    pub(super) fn sva_clocking(&mut self, global: bool) -> R<Item> {
        let l = self.loc();
        let default = self.accept("default");
        if self.accept("disable") {
            self.expect("iff")?;
            self.expect("(")?;
            let e = self.expr()?;
            self.expect(")")?;
            self.expect(";")?;
            return Ok(Item::DefaultDisable(e, l));
        }
        self.expect_word("clocking")?;
        let name = if self.is_id(0) { Some(self.ident()?) } else { None };
        if default && self.accept(";") {
            return Ok(Item::Clocking { name, ev: None, default, body: None, loc: l });
        }
        self.expect("@")?;
        let ev = self.event_expr()?;
        self.expect(";")?;
        let mut body = ClockingBody { global, ..Default::default() };
        while !self.word("endclocking") {
            if matches!(self.tok(), Tok::Eof) {
                return self.err("missing endclocking");
            }
            self.clocking_item(&mut body)?;
        }
        self.adv();
        self.end_label();
        Ok(Item::Clocking { name, ev: Some(ev), default, body: Some(std::rc::Rc::new(body)), loc: l })
    }

    /// `#1step`, `#d`, `#(d)`, `posedge|negedge|edge [#d]`
    fn clocking_skew(&mut self) -> R<Option<Skew>> {
        for (w, e) in [("posedge", Edge::Pos), ("negedge", Edge::Neg), ("edge", Edge::Any)] {
            if self.accept(w) {
                let d = self.clocking_skew()?;
                if matches!(d, Some(Skew::Edge(..))) {
                    return self.err("two edges in a clocking skew");
                }
                return Ok(Some(Skew::Edge(e, d.map(Box::new))));
            }
        }
        if !self.accept("#") {
            return Ok(None);
        }
        if matches!(self.tok(), Tok::Num(n) if n == "1") && matches!(self.peek(1), Tok::Id(s) if s == "step") {
            self.adv();
            self.adv();
            return Ok(Some(Skew::Step));
        }
        Ok(Some(Skew::Delay(self.delay_value()?)))
    }

    fn clocking_item(&mut self, body: &mut ClockingBody) -> R<()> {
        if self.accept("default") {
            // default input skew / output skew
            loop {
                if self.accept("input") {
                    body.def_in = self.clocking_skew()?;
                } else if self.accept("output") {
                    body.def_out = self.clocking_skew()?;
                } else {
                    break;
                }
            }
            return self.expect(";");
        }
        let (dir, in_skew, out_skew) = if self.accept("inout") {
            (ClkDir::InOut, None, None)
        } else if self.accept("input") {
            let s = self.clocking_skew()?;
            if self.accept("output") {
                (ClkDir::InOut, s, self.clocking_skew()?)
            } else {
                (ClkDir::In, s, None)
            }
        } else if self.accept("output") {
            (ClkDir::Out, None, self.clocking_skew()?)
        } else if self.id_kw(0, "property") || self.id_kw(0, "sequence") {
            if let Item::PropDecl(d) = self.sva_decl()? {
                body.decls.push(d);
            }
            return Ok(());
        } else if self.at("let") {
            return self.err("let declarations in clocking blocks are not supported");
        } else {
            return self.err("expected a clocking item");
        };
        loop {
            let loc = self.loc();
            let name = self.ident()?;
            let expr = if self.accept("=") { Some(self.expr()?) } else { None };
            body.vars.push(ClockVar { dir, in_skew: in_skew.clone(), out_skew: out_skew.clone(), name, expr, loc });
            if !self.accept(",") {
                break;
            }
        }
        self.expect(";")
    }

    /// `@(event)` as an argument of $past/$rose/...: encoded as
    /// `$__clock($__posedge(e, iff), ...)`
    pub(super) fn sva_event_arg(&mut self) -> R<Expr> {
        let l = self.loc();
        self.expect("@")?;
        let terms = match self.event_expr()? {
            EventSpec::Events(t) => t,
            EventSpec::Star => return self.err("@* is not a clocking event"),
        };
        let enc = terms
            .into_iter()
            .map(|(edge, e, iff)| {
                let n = match edge {
                    Edge::Pos => "$__posedge",
                    Edge::Neg => "$__negedge",
                    Edge::Any => "$__edge",
                };
                Some(mk(ExprKind::SysCall(n.into(), vec![Some(e), iff]), l))
            })
            .collect();
        Ok(mk(ExprKind::SysCall("$__clock".into(), enc), l))
    }

    // ---------------------------------------------------------------- property expressions

    /// [clocking_event] [disable iff (e)] property_expr
    pub(super) fn prop_spec(&mut self) -> R<PExpr> {
        if self.accept("@") {
            let ev = self.event_expr()?;
            let p = self.prop_spec()?;
            return Ok(PExpr::Clocked(ev, Box::new(p)));
        }
        if self.at("disable") && self.at_k(1, "iff") {
            self.i += 2;
            self.expect("(")?;
            let e = self.expr()?;
            self.expect(")")?;
            let p = self.p_prop()?;
            return Ok(PExpr::DisableIff(e, Box::new(p)));
        }
        self.p_prop()
    }

    pub(super) fn p_prop(&mut self) -> R<PExpr> {
        let lhs = self.p_until()?;
        for op in ["|->", "|=>", "#-#", "#=#"] {
            if self.accept(op) {
                let rhs = self.p_prop()?;
                return Ok(PExpr::Bin(op, Box::new(lhs), Box::new(rhs)));
            }
        }
        Ok(lhs)
    }

    fn p_until(&mut self) -> R<PExpr> {
        let lhs = self.p_iff()?;
        for op in ["until", "s_until", "until_with", "s_until_with", "implies"] {
            if self.accept_word(op) {
                let rhs = self.p_until()?;
                return Ok(PExpr::Bin(op, Box::new(lhs), Box::new(rhs)));
            }
        }
        Ok(lhs)
    }

    fn p_iff(&mut self) -> R<PExpr> {
        let lhs = self.p_or()?;
        if self.accept("iff") {
            let rhs = self.p_iff()?;
            return Ok(PExpr::Bin("iff", Box::new(lhs), Box::new(rhs)));
        }
        Ok(lhs)
    }

    fn p_or(&mut self) -> R<PExpr> {
        let mut lhs = self.p_and()?;
        while self.accept("or") {
            let rhs = self.p_and()?;
            lhs = PExpr::Bin("or", Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn p_and(&mut self) -> R<PExpr> {
        let mut lhs = self.p_not()?;
        while self.accept_word("and") {
            let rhs = self.p_not()?;
            lhs = PExpr::Bin("and", Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn p_not(&mut self) -> R<PExpr> {
        if self.accept_word("not") {
            let p = self.p_not()?;
            return Ok(PExpr::Un("not", Box::new(p)));
        }
        for op in ["nexttime", "s_nexttime"] {
            if self.accept_word(op) {
                let r = if self.at("[") {
                    self.adv();
                    let n = self.expr()?;
                    self.expect("]")?;
                    Some(PRange { lo: n, hi: RangeHi::Same })
                } else {
                    None
                };
                let p = self.p_not()?;
                return Ok(PExpr::Ranged(op, r, Box::new(p)));
            }
        }
        self.p_intersect()
    }

    fn p_intersect(&mut self) -> R<PExpr> {
        let mut lhs = self.p_within()?;
        while self.accept_word("intersect") {
            let rhs = self.p_within()?;
            lhs = PExpr::Bin("intersect", Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn p_within(&mut self) -> R<PExpr> {
        let mut lhs = self.p_thru()?;
        while self.accept_word("within") {
            let rhs = self.p_thru()?;
            lhs = PExpr::Bin("within", Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn p_thru(&mut self) -> R<PExpr> {
        let lhs = self.p_delay()?;
        if self.accept_word("throughout") {
            let rhs = self.p_thru()?;
            return Ok(PExpr::Bin("throughout", Box::new(lhs), Box::new(rhs)));
        }
        Ok(lhs)
    }

    /// cycle delay range after `##`: n, (expr), [m:n], [m:$], [*], [+]
    fn delay_range(&mut self) -> R<PRange> {
        let l = self.loc();
        let zero = || mk(ExprKind::Num(parse_number(l, "0").unwrap()), l);
        let one = || mk(ExprKind::Num(parse_number(l, "1").unwrap()), l);
        if self.accept("[*") {
            self.expect("]")?;
            return Ok(PRange { lo: zero(), hi: RangeHi::Inf });
        }
        if self.accept("[+]") {
            return Ok(PRange { lo: one(), hi: RangeHi::Inf });
        }
        if self.accept("[") {
            return self.range_tail();
        }
        let n = self.primary()?;
        Ok(PRange { lo: n, hi: RangeHi::Same })
    }

    /// `lo [: hi|$] ]` (the opening bracket is consumed)
    fn range_tail(&mut self) -> R<PRange> {
        let lo = self.expr()?;
        let hi = if self.accept(":") {
            if self.accept("$") {
                RangeHi::Inf
            } else {
                RangeHi::Val(self.expr()?)
            }
        } else {
            RangeHi::Same
        };
        self.expect("]")?;
        Ok(PRange { lo, hi })
    }

    fn p_delay(&mut self) -> R<PExpr> {
        let mut lhs = if self.accept("##") {
            let r = self.delay_range()?;
            let rhs = self.p_rep()?;
            PExpr::Delay(None, r, Box::new(rhs))
        } else {
            self.p_rep()?
        };
        while self.accept("##") {
            let r = self.delay_range()?;
            let rhs = self.p_rep()?;
            lhs = PExpr::Delay(Some(Box::new(lhs)), r, Box::new(rhs));
        }
        Ok(lhs)
    }

    fn p_rep(&mut self) -> R<PExpr> {
        let mut x = self.p_primary()?;
        loop {
            let l = self.loc();
            if self.accept("[*") {
                let r = if self.accept("]") {
                    PRange { lo: mk(ExprKind::Num(parse_number(l, "0").unwrap()), l), hi: RangeHi::Inf }
                } else {
                    self.range_tail()?
                };
                x = PExpr::Rep(Box::new(x), RepKind::Consec, r);
            } else if self.accept("[+]") {
                x = PExpr::Rep(Box::new(x), RepKind::Consec, PRange { lo: mk(ExprKind::Num(parse_number(l, "1").unwrap()), l), hi: RangeHi::Inf });
            } else if self.accept("[->") {
                let r = self.range_tail()?;
                x = PExpr::Rep(Box::new(x), RepKind::Goto, r);
            } else if self.accept("[=") {
                let r = self.range_tail()?;
                x = PExpr::Rep(Box::new(x), RepKind::NonConsec, r);
            } else {
                return Ok(x);
            }
        }
    }

    fn ranged_prefix(&mut self, op: &'static str) -> R<PExpr> {
        let r = if self.accept("[") { Some(self.range_tail()?) } else { None };
        let p = self.p_prop()?;
        Ok(PExpr::Ranged(op, r, Box::new(p)))
    }

    /// `case (e) i, ...: p; default: p; endcase` (16.12.16): the property
    /// of the first item with an expression equal (`===`) to `e`, else the
    /// default property; true (vacuously) when no item matches and there is no default
    fn case_prop(&mut self) -> R<PExpr> {
        self.expect("(")?;
        let e = self.expr()?;
        self.expect(")")?;
        let mut items: Vec<(Vec<Expr>, PExpr)> = Vec::new();
        let mut default = None;
        while !self.accept_word("endcase") {
            if self.accept_word("default") {
                let _ = self.accept(":");
                if default.is_some() {
                    return self.err("more than one default item in a case property");
                }
                default = Some(self.p_prop()?);
            } else {
                let mut v = vec![self.expr()?];
                while self.accept(",") {
                    v.push(self.expr()?);
                }
                self.expect(":")?;
                items.push((v, self.p_prop()?));
            }
            self.expect(";")?;
        }
        let mut r = default.map(Box::new);
        for (v, p) in items.into_iter().rev() {
            let eq = |x: Expr| {
                let loc = x.loc;
                Expr { k: ExprKind::Binop("===", Box::new(e.clone()), Box::new(x)), loc }
            };
            let mut it = v.into_iter();
            let mut c = eq(it.next().unwrap());
            for x in it {
                let loc = c.loc;
                c = Expr { k: ExprKind::Binop("||", Box::new(c), Box::new(eq(x))), loc };
            }
            r = Some(Box::new(PExpr::If(c, Box::new(p), r)));
        }
        match r {
            Some(p) => Ok(*p),
            None => self.err("a case property needs at least one item"),
        }
    }

    fn p_primary(&mut self) -> R<PExpr> {
        let l = self.loc();
        if self.at("(") {
            // a parenthesized boolean expression (which may continue as an
            // expression), or a parenthesized sequence / property
            let save = self.i;
            if let Ok(e) = self.expr() {
                return Ok(PExpr::Bool(e));
            }
            self.i = save;
            self.adv();
            let p = self.prop_spec()?;
            let p = self.match_items(p)?;
            self.expect(")")?;
            return Ok(p);
        }
        if self.accept("always") {
            return self.ranged_prefix("always");
        }
        for op in ["s_always", "eventually", "s_eventually"] {
            if self.accept_word(op) {
                return self.ranged_prefix(op);
            }
        }
        if self.accept("if") {
            self.expect("(")?;
            let c = self.expr()?;
            self.expect(")")?;
            let t = self.p_prop()?;
            let e = if self.accept("else") { Some(Box::new(self.p_prop()?)) } else { None };
            return Ok(PExpr::If(c, Box::new(t), e));
        }
        for op in ["accept_on", "reject_on", "sync_accept_on", "sync_reject_on"] {
            if self.word(op) && self.at_k(1, "(") {
                self.i += 2;
                let c = self.expr()?;
                self.expect(")")?;
                let p = self.p_prop()?;
                return Ok(PExpr::Abort(op, c, Box::new(p)));
            }
        }
        if self.accept_word("case") {
            return self.case_prop();
        }
        if self.accept("@") {
            // a clocking event inside a sequence or property (16.13): it
            // clocks the sequence that follows (an operator of lower
            // precedence, such as an implication, applies to the whole
            // operand, which the clock flows through, 16.13.3)
            let ev = self.event_expr()?;
            let p = self.p_or()?;
            return Ok(PExpr::Clocked(ev, Box::new(p)));
        }
        if self.at("disable") && self.at_k(1, "iff") {
            return self.prop_spec();
        }
        for op in ["strong", "weak", "first_match"] {
            if self.word(op) && self.at_k(1, "(") {
                self.i += 2;
                let p = self.p_prop()?;
                let p = if op == "first_match" { self.match_items(p)? } else { p };
                self.expect(")")?;
                return Ok(PExpr::Un(op, Box::new(p)));
            }
        }
        if let Tok::Id(s) = self.tok() {
            if SVA_WORDS.contains(&s.as_str()) {
                return self.err(format!("unexpected '{}'", s));
            }
            // instance with named arguments: s(.a(x), .b(y))
            if self.at_k(1, "(") && (self.at_k(2, ".") || self.at_k(2, ")")) || self.at_k(1, "(") && self.inst_needs_seq_args() {
                let n = self.ident()?;
                self.expect("(")?;
                let mut args = Vec::new();
                while !self.at(")") {
                    if self.accept(".") {
                        let an = self.ident()?;
                        self.expect("(")?;
                        let a = if self.at(")") { None } else { Some(self.p_prop()?) };
                        self.expect(")")?;
                        args.push((Some(an), a));
                    } else if self.at(",") {
                        args.push((None, None));
                    } else {
                        args.push((None, Some(self.p_prop()?)));
                    }
                    if !self.accept(",") {
                        break;
                    }
                }
                self.expect(")")?;
                return Ok(PExpr::Inst(n, args, l));
            }
        }
        Ok(PExpr::Bool(self.expr()?))
    }

    /// `, sequence_match_item ...` after a sequence expression in parentheses
    fn match_items(&mut self, p: PExpr) -> R<PExpr> {
        let mut items = Vec::new();
        while self.accept(",") {
            items.push(self.match_item()?);
        }
        Ok(if items.is_empty() { p } else { PExpr::Match(Box::new(p), items) })
    }

    /// operator assignment, increment / decrement, or subroutine call
    fn match_item(&mut self) -> R<Stmt> {
        let l = self.loc();
        if let Tok::Sys(name) = self.tok().clone() {
            self.adv();
            let mut args = Vec::new();
            if self.accept("(") {
                if !self.at(")") {
                    loop {
                        if self.at(",") || self.at(")") {
                            args.push(None);
                        } else {
                            args.push(Some(self.expr()?));
                        }
                        if !self.accept(",") {
                            break;
                        }
                    }
                }
                self.expect(")")?;
            }
            return Ok(Stmt { s: StmtKind::SysTask(name, args), loc: l });
        }
        if self.is_id(0) {
            // a task or void function call: name(...) / a.b(...) followed by , or )
            let save = self.i;
            if let Ok(e) = self.expr() {
                if self.at(",") || self.at(")") {
                    match e.k {
                        ExprKind::Call(f, a) => return Ok(Stmt { s: StmtKind::Call(*f, a), loc: l }),
                        ExprKind::MethodCall(o, m, a) => return Ok(Stmt { s: StmtKind::MethodCall(*o, m, a), loc: l }),
                        _ => {}
                    }
                }
            }
            self.i = save;
        }
        self.simple_assign(false)
    }

    /// at `name(`: do the arguments fail to parse as expressions (i.e. are
    /// they sequences)?
    fn inst_needs_seq_args(&mut self) -> bool {
        let save = self.i;
        let ok = self.expr().is_ok();
        self.i = save;
        !ok
    }
}
