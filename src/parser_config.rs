//! Parsing of configurations (IEEE 1800-2017 33.4), a child module of
//! `parser`.

use super::*;

impl Parser {
    pub(super) fn at_config(&self) -> bool {
        self.id_kw(0, "config") && self.is_id(1) && self.at_k(2, ";")
    }

    /// `[library.]cell`
    fn lib_cell(&mut self) -> R<(Option<String>, String)> {
        let a = self.ident()?;
        if self.accept(".") {
            return Ok((Some(a), self.ident()?));
        }
        Ok((None, a))
    }

    fn liblist(&mut self) -> R<Vec<String>> {
        let mut v = Vec::new();
        while self.is_id(0) {
            v.push(self.ident()?);
        }
        Ok(v)
    }

    pub(super) fn config_decl(&mut self) -> R<Module> {
        let start = self.i;
        let loc = self.loc();
        self.adv();
        let name = self.ident()?;
        self.expect(";")?;
        let mut c = ConfigDecl { name: name.clone(), params: vec![], design: vec![], default: None, rules: vec![], loc };
        while self.at("localparam") {
            for it in self.module_item()? {
                if let Item::Param(p) = it {
                    c.params.push(p);
                }
            }
        }
        if !self.accept_word("design") {
            return self.err(format!("config {} has no design statement", name));
        }
        while !self.at(";") {
            c.design.push(self.lib_cell()?);
        }
        if c.design.is_empty() {
            return self.err(format!("the design statement of config {} names no cell", name));
        }
        self.expect(";")?;
        while !self.word_k(0, "endconfig") {
            let l = self.loc();
            if self.accept("default") {
                if !self.accept_word("liblist") {
                    return self.err("expected liblist after default");
                }
                if c.default.replace(self.liblist()?).is_some() {
                    return Err(ParseError { loc: l, msg: format!("config {} has more than one default clause", name) });
                }
            } else {
                let target = if self.accept_word("instance") {
                    let mut p = vec![self.ident()?];
                    loop {
                        if self.accept(".") {
                            p.push(self.ident()?);
                        } else if self.accept("[") {
                            let e = self.expr()?;
                            self.expect("]")?;
                            let ExprKind::Num(n) = &e.k else {
                                return Err(ParseError { loc: l, msg: "the index of an instance in a config must be a number".into() });
                            };
                            p.last_mut().unwrap().push_str(&format!("[{}]", n.a));
                        } else {
                            break;
                        }
                    }
                    ConfigTarget::Inst(p)
                } else if self.accept_word("cell") {
                    let (lib, cell) = self.lib_cell()?;
                    ConfigTarget::Cell(lib, cell)
                } else {
                    return self.err(format!("expected default, instance, cell or endconfig in config {}", name));
                };
                let act = if self.accept_word("liblist") {
                    if let ConfigTarget::Cell(Some(lib), cell) = &target {
                        return Err(ParseError { loc: l, msg: format!("a liblist clause for the cell {}.{}, which names its library", lib, cell) });
                    }
                    ConfigAct::Liblist(self.liblist()?)
                } else if self.accept_word("use") {
                    let cell = if self.is_id(0) { Some(self.lib_cell()?) } else { None };
                    let mut params = None;
                    if self.accept("#") {
                        self.expect("(")?;
                        let list = if self.at(")") { vec![] } else { self.conn_list(true)? };
                        let v = list.into_iter().map(|c| match c {
                            Conn::Named(n, e) => Ok((n, e)),
                            _ => Err(ParseError { loc: l, msg: "a parameter of a use clause must be given by name".into() }),
                        });
                        let v = v.collect::<R<Vec<_>>>()?;
                        self.expect(")")?;
                        params = Some(v);
                    }
                    let config = self.accept(":");
                    if config && !self.accept_word("config") {
                        return self.err("expected config after ':'");
                    }
                    if cell.is_none() && (config || params.is_none()) {
                        return self.err("expected a cell or parameters after use");
                    }
                    ConfigAct::Use { cell, params, config }
                } else {
                    return self.err("expected liblist or use");
                };
                if c.rules.iter().any(|r| r.target == target) {
                    return Err(ParseError { loc: l, msg: format!("config {} has more than one clause for {}", name, target) });
                }
                c.rules.push(ConfigRule { target, act, loc: l });
            }
            self.expect(";")?;
        }
        self.adv();
        self.end_label();
        Ok(Module { kind: UnitKind::Config, name, params: vec![], ports: vec![], items: vec![Item::Config(std::rc::Rc::new(c))], loc, ts: self.ts_at(start), udp: None, pull: None, unit_pos: None })
    }
}
