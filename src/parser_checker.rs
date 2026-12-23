//! Parsing of checkers and their instances (IEEE 1800-2017 §17), a child
//! module of `parser`.

use super::*;

impl Parser {
    /// the names of the checkers of the source: an instance is told from a
    /// module instance or a declaration by the name (17.3)
    pub(super) fn find_checkers(&mut self) {
        for k in 0..self.toks.len().saturating_sub(2) {
            if let (Tok::Id(c), false, Tok::Id(n), Tok::Op("(" | ";")) = (&self.toks[k].t, self.toks[k].plain, &self.toks[k + 1].t, &self.toks[k + 2].t) {
                if c == "checker" {
                    self.checkers.insert(n.clone());
                }
            }
        }
    }

    pub(super) fn at_checker_decl(&self) -> bool {
        self.id_kw(0, "checker") && self.is_id(1) && (self.at_k(2, "(") || self.at_k(2, ";"))
    }

    /// `name inst (` or `pkg::name inst (` of a checker
    pub(super) fn at_checker_inst(&self) -> bool {
        if self.checkers.is_empty() {
            return false;
        }
        let k = if self.is_id(0) && self.at_k(1, "::") { 2 } else { 0 };
        self.id_at(k).is_some_and(|n| self.checkers.contains(n)) && self.is_id(k + 1) && (self.at_k(k + 2, "(") || self.at_k(k + 2, "["))
    }

    pub(super) fn checker_decl(&mut self) -> R<Item> {
        let tp = self.type_params.clone();
        let r = self.scoped(|p| p.checker_in());
        self.type_params = tp;
        r
    }

    fn checker_in(&mut self) -> R<Item> {
        let loc = self.loc();
        let start = self.i;
        self.adv();
        let name = self.ident()?;
        let mut ports = Vec::new();
        if self.at("(") {
            let end = self.paren_end();
            self.sva_glue(self.i, end);
            self.adv();
            self.checker_ports(&mut ports)?;
            self.expect(")")?;
        }
        self.expect(";")?;
        for p in &ports {
            self.declare(&p.arg.name, false);
        }
        let mut items = Vec::new();
        let mut free = Vec::new();
        while !self.id_kw(0, "endchecker") {
            if matches!(self.tok(), Tok::Eof) {
                return self.err(if crate::diag::count() > 0 { String::new() } else { "missing endchecker".to_string() });
            }
            if self.word_k(0, "rand") {
                // free variables (17.7.2)
                self.adv();
                let is_const = self.accept("const");
                for it in self.item_or_skip()? {
                    match &it {
                        Item::Decl(d) if d.kind == DKind::Var => free.push((d.name.clone(), is_const)),
                        _ => return Err(ParseError { loc, msg: "rand is only allowed before a variable declaration".into() }),
                    }
                    items.push(it);
                }
                continue;
            }
            items.extend(self.item_or_skip()?);
        }
        self.adv();
        self.end_label();
        let unit = Module { kind: UnitKind::Checker, name, params: vec![], ports: vec![], items, loc, ts: self.ts_at(start), udp: None, pull: None, unit_pos: None };
        Ok(Item::Checker(std::rc::Rc::new(CheckerDecl { ports, free, unit })))
    }

    fn checker_ports(&mut self, out: &mut Vec<CheckerPort>) -> R<()> {
        let mut kind = "untyped";
        let mut ty: Option<DataType> = None;
        let mut output = false;
        while !self.at(")") {
            let dir = self.at("input") || self.at("output");
            if dir {
                output = self.at("output");
                self.adv();
            }
            if let Some(k) = ["untyped", "sequence", "property", "event"].iter().find(|k| self.word_k(0, k)) {
                self.adv();
                (kind, ty) = (*k, None);
            } else if self.is_id(0) && (self.at_k(1, ",") || self.at_k(1, ")") || self.at_k(1, "=") || self.at_k(1, "[")) {
                // no type: the one of the previous formal, unless a
                // direction is given (17.2)
                if dir {
                    (kind, ty) = ("untyped", None);
                }
            } else {
                (kind, ty) = ("data", Some(self.data_type()?));
            }
            let loc = self.loc();
            let name = self.ident()?;
            if output && matches!(kind, "sequence" | "property" | "event") {
                return Err(ParseError { loc, msg: format!("output argument {} of a checker cannot be a {}", name, kind) });
            }
            let udims = self.udims()?;
            if kind != "data" && !udims.is_empty() {
                return Err(ParseError { loc, msg: format!("argument {} has unpacked dimensions but no data type", name) });
            }
            let default = if self.accept("=") { Some(self.checker_actual()?) } else { None };
            out.push(CheckerPort { output, udims, arg: PropArg { name, kind, ty: ty.clone(), default, local: None }, loc });
            if !self.accept(",") {
                break;
            }
        }
        Ok(())
    }

    /// an actual argument: an event expression with an edge (encoded as for
    /// `$past(.., @(ev))`), or a property expression
    fn checker_actual(&mut self) -> R<PExpr> {
        let edge = |p: &Parser, k: usize| ["posedge", "negedge", "edge"].iter().any(|e| p.at_k(k, e));
        let mut k = 0;
        while self.at_k(k, "(") {
            k += 1;
        }
        if !edge(self, k) {
            return self.p_prop();
        }
        if k > 0 {
            // `(posedge a or posedge b)`
            let l = self.toks[self.i].clone();
            self.toks.insert(self.i, Token { t: Tok::Op("@"), ..l });
            return Ok(PExpr::Bool(self.sva_event_arg()?));
        }
        // `posedge a [iff b]`: up to the end of the argument
        let mut depth = 0;
        let mut j = self.i;
        while !(depth == 0 && matches!(&self.toks[j].t, Tok::Op("," | ")" | ";"))) && self.toks[j].t != Tok::Eof {
            match &self.toks[j].t {
                Tok::Op("(" | "[" | "{") => depth += 1,
                Tok::Op(")" | "]" | "}") => depth -= 1,
                _ => {}
            }
            j += 1;
        }
        let l = self.toks[self.i].clone();
        self.toks.insert(j, Token { t: Tok::Op(")"), ..l.clone() });
        self.toks.insert(self.i, Token { t: Tok::Op("("), ..l.clone() });
        self.toks.insert(self.i, Token { t: Tok::Op("@"), ..l });
        Ok(PExpr::Bool(self.sva_event_arg()?))
    }

    /// `[pkg::]checker_name inst [(args)] {, inst (args)} ;`
    pub(super) fn checker_inst(&mut self) -> R<Vec<CheckerInst>> {
        let mut name = self.ident()?;
        let mut pkg = None;
        if self.accept("::") {
            pkg = Some(std::mem::replace(&mut name, self.ident()?));
        }
        let mut out = Vec::new();
        loop {
            let loc = self.loc();
            let iname = self.ident()?;
            self.declare(&iname, false);
            if self.at("[") {
                return self.err("arrays of checker instances are not supported");
            }
            let end = self.paren_end();
            self.sva_glue(self.i, end);
            self.expect("(")?;
            let mut args = Vec::new();
            let mut wild = false;
            while !self.at(")") {
                if self.accept(".*") {
                    wild = true;
                } else if self.accept(".") {
                    let l = self.loc();
                    let n = self.ident()?;
                    let a = if self.accept("(") {
                        let a = if self.at(")") { None } else { Some(self.checker_actual()?) };
                        self.expect(")")?;
                        a
                    } else {
                        Some(PExpr::Bool(mk(ExprKind::Id(n.clone()), l)))
                    };
                    args.push((Some(n), a));
                } else if self.at(",") {
                    args.push((None, None));
                } else {
                    args.push((None, Some(self.checker_actual()?)));
                }
                if !self.accept(",") {
                    break;
                }
            }
            self.expect(")")?;
            out.push(CheckerInst { pkg: pkg.clone(), name: name.clone(), iname, args, wild, loc });
            if !self.accept(",") {
                break;
            }
        }
        self.expect(";")?;
        Ok(out)
    }
}
