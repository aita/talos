//! Recovery after a syntax error (see diag.rs): the error is recorded and
//! parsing goes on after the item or statement it is in. The end of that
//! item is found from its first token, following begin-end, case-endcase
//! ... and parentheses.

use super::*;

/// what is being skipped
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Level {
    /// a statement of a block or subroutine
    Stmt,
    /// a module, package, generate block or class item
    Item,
    /// a design unit or an item of the compilation unit
    Unit,
}

/// the keywords that close what `k` opens
fn closers(k: &str) -> &'static [&'static str] {
    match k {
        "begin" => &["end"],
        "case" | "casez" | "casex" | "randcase" => &["endcase"],
        "fork" => &["join", "join_any", "join_none"],
        _ => &[],
    }
}

/// the same for a keyword at the start of an item
fn item_closers(k: &str) -> &'static [&'static str] {
    match k {
        "function" => &["endfunction"],
        "task" => &["endtask"],
        "class" => &["endclass"],
        "covergroup" => &["endgroup"],
        "checker" => &["endchecker"],
        "property" => &["endproperty"],
        "sequence" => &["endsequence"],
        "specify" => &["endspecify"],
        "generate" => &["endgenerate"],
        "module" | "macromodule" => &["endmodule"],
        "interface" => &["endinterface"],
        "package" => &["endpackage"],
        "program" => &["endprogram"],
        "primitive" => &["endprimitive"],
        _ => &[],
    }
}

const PREFIXES: &[&str] = &["virtual", "static", "automatic", "local", "protected"];
const CLOSERS: &[&str] = &[
    "end", "endcase", "join", "join_any", "join_none", "endfunction", "endtask", "endclass", "endchecker", "endgroup", "endproperty", "endsequence", "endspecify", "endgenerate",
];
/// never inside an item other than a module
const UNIT_KWS: &[&str] = &["module", "macromodule", "package", "program", "primitive", "endmodule", "endinterface", "endpackage", "endprogram", "endprimitive"];
/// never inside a statement
const ITEM_KWS: &[&str] = &[
    "always", "always_ff", "always_comb", "always_latch", "initial", "final", "function", "task", "endfunction", "endtask", "endclass", "endchecker", "generate", "endgenerate", "genvar", "input", "output",
    "inout",
];
/// start an item when first on their line
const LINE_KWS: &[&str] = &["assign", "parameter", "localparam", "typedef", "import", "modport", "class", "covergroup", "property", "sequence", "struct", "enum", "defparam", "specify"];
/// start both items and statements: after an error they say nothing about
/// whether an item starts here
const VAGUE_KWS: &[&str] = &["if", "else", "for", "case", "casez", "casex", "begin", "repeat", "while", "do", "forever", "fork", "unique", "priority", "default", "assert", "return", "wait"];

impl Parser {
    fn word_at(&self, j: usize) -> &str {
        match &self.toks[j].t {
            Tok::Kw(s) | Tok::Op(s) => s,
            Tok::Id(s) if !self.toks[j].plain => s,
            _ => "",
        }
    }

    fn constraint_at(&self, start: usize) -> bool {
        self.word_at(start) == "constraint" || self.word_at(start) == "static" && self.word_at(start + 1) == "constraint"
    }

    /// the end of a class is missing: at an item no class can hold
    pub(super) fn past_class(&self) -> bool {
        let w = self.word_at(self.i);
        UNIT_KWS.contains(&w) || matches!(w, "always" | "always_ff" | "always_comb" | "always_latch" | "initial" | "assign")
    }

    /// token `j` is the first one of its line
    fn first_on_line(&self, j: usize) -> bool {
        j == 0 || (self.toks[j - 1].file, self.toks[j - 1].line) != (self.toks[j].file, self.toks[j].line)
    }

    /// Record the error `e` of the item or statement that starts at token
    /// `start` and skip it. Err: nothing more can be read at this level (an
    /// error without a text is one already recorded).
    pub(super) fn recover(&mut self, start: usize, e: ParseError, lv: Level) -> R<()> {
        if !crate::diag::on() {
            return Err(e);
        }
        let done = |e: &ParseError| Err(ParseError { loc: e.loc, msg: String::new() });
        if !e.msg.is_empty() {
            // after an error, text that does not start with a keyword of an
            // item is more likely the rest of the broken one
            let w = self.word_at(start);
            let vague = lv != Level::Stmt && self.lost && (!matches!(self.toks[start].t, Tok::Kw(_)) || CLOSERS.contains(&w) || VAGUE_KWS.contains(&w));
            if !vague && !crate::diag::push(e.loc, &format!("syntax error: {}", e.msg)) {
                return done(&e);
            }
        }
        // (a statement skipped in place leaves the structure around it intact)
        self.lost |= lv != Level::Stmt;
        let at = self.i;
        if lv != Level::Stmt && CLOSERS.contains(&self.word_at(start)) {
            // closes nothing: only itself is skipped
            self.i = start + 1;
            self.end_label();
            return Ok(());
        }
        let mut open: Vec<&'static [&'static str]> = Vec::new();
        // parentheses: of a `for` header (its semicolons end nothing) or not
        let mut parens: Vec<bool> = Vec::new();
        let mut j = start;
        // the leading keyword of an item
        if lv != Level::Stmt {
            let mut k = start;
            while PREFIXES.contains(&self.word_at(k)) {
                k += 1;
            }
            let c = item_closers(self.word_at(k));
            if !c.is_empty() {
                open.push(c);
                j = k + 1;
            }
        }
        let missing_semi = e.msg.starts_with("expected ';'");
        loop {
            if matches!(self.toks[j].t, Tok::Eof) {
                self.i = j;
                return done(&e);
            }
            let w = self.word_at(j).to_string();
            let w = w.as_str();
            let past = j >= at && (j > start || lv == Level::Stmt);
            if past {
                if UNIT_KWS.contains(&w) && !(lv == Level::Unit && open.first().is_some_and(|c| c.contains(&w))) {
                    self.i = j;
                    return if lv == Level::Stmt { done(&e) } else { Ok(()) };
                }
                if ITEM_KWS.contains(&w) && lv != Level::Unit {
                    // a function or task ends its own statements only
                    let own = open.first().is_some_and(|c| c.contains(&w));
                    if lv == Level::Stmt {
                        self.i = j;
                        return if matches!(w, "endfunction" | "endtask") && j > start { Ok(()) } else { done(&e) };
                    }
                    if !own {
                        self.i = j;
                        return Ok(());
                    }
                }
                if open.is_empty() && self.first_on_line(j) {
                    let starts = lv != Level::Stmt && (LINE_KWS.contains(&w) || TYPE_KWS.contains(&w));
                    if starts || (missing_semi && j == at && parens.is_empty()) {
                        self.i = j;
                        return Ok(());
                    }
                }
            }
            let mut ended = false;
            match w {
                // the members of a struct, the items of a constraint
                "{" if matches!(self.word_at(j.saturating_sub(1)), "struct" | "union" | "packed" | "tagged" | "signed" | "unsigned") || self.constraint_at(start) => open.push(&["}"]),
                "}" if open.last().is_some_and(|c| c.contains(&"}")) => {
                    open.pop();
                    ended = open.is_empty() && self.constraint_at(start);
                }
                "(" => parens.push(j > 0 && self.word_at(j - 1) == "for"),
                ")" => drop(parens.pop()),
                ";" if parens.last() != Some(&true) => {
                    parens.clear();
                    ended = open.is_empty();
                }
                _ if CLOSERS.contains(&w) || UNIT_KWS.contains(&w) || w == "endinterface" => match open.iter().rposition(|c| c.contains(&w)) {
                    Some(k) => {
                        open.truncate(k);
                        parens.clear();
                        ended = open.is_empty();
                    }
                    // closes what this item is in
                    None if past => {
                        self.i = j;
                        return if j > start { Ok(()) } else { done(&e) };
                    }
                    None => {}
                },
                "fork" if j > 0 && matches!(self.word_at(j - 1), "disable" | "wait") => {}
                _ => {
                    let c = closers(w);
                    if !c.is_empty() && matches!(self.toks[j].t, Tok::Kw(_)) || w == "randcase" {
                        open.push(c);
                    }
                }
            }
            j += 1;
            if ended && j >= at {
                if self.word_at(j) == ":" && matches!(self.toks[j + 1].t, Tok::Id(_)) && self.word_at(j - 1) != ";" {
                    j += 2;
                }
                if self.word_at(j) == "else" {
                    continue;
                }
                self.i = j;
                return Ok(());
            }
        }
    }

    /// an error in the header of a design unit: its items can still be read
    pub(super) fn skip_header(&mut self, e: ParseError) -> R<()> {
        if !crate::diag::push(e.loc, &format!("syntax error: {}", e.msg)) {
            return Err(e);
        }
        while self.word_at(self.i) != ";" {
            let w = self.word_at(self.i);
            if matches!(self.tok(), Tok::Eof) || UNIT_KWS.contains(&w) || matches!(w, "always" | "always_ff" | "always_comb" | "initial" | "assign") {
                return Ok(());
            }
            self.i += 1;
        }
        self.i += 1;
        Ok(())
    }

    /// `module_item` for the loops over the items of a unit or block
    pub(super) fn item_or_skip(&mut self) -> R<Vec<Item>> {
        let (start, scopes) = (self.i, self.scopes.len());
        match self.module_item() {
            Ok(v) => {
                self.lost = false;
                Ok(v)
            }
            Err(e) => {
                self.scopes.truncate(scopes);
                self.recover(start, e, Level::Item)?;
                self.type_of_failed(start);
                Ok(vec![])
            }
        }
    }

    /// a statement of a block or subroutine
    pub(super) fn stmt_or_skip(&mut self) -> R<Stmt> {
        let (start, loc, scopes) = (self.i, self.loc(), self.scopes.len());
        match self.stmt() {
            Err(e) => {
                self.scopes.truncate(scopes);
                self.recover(start, e, Level::Stmt)?;
                Ok(Stmt { s: StmtKind::Null, loc })
            }
            r => r,
        }
    }

    /// a declaration of a block or subroutine
    pub(super) fn decl_or_skip(&mut self) -> R<Vec<Decl>> {
        let start = self.i;
        match self.decl() {
            Err(e) => {
                self.recover(start, e, Level::Stmt)?;
                Ok(vec![])
            }
            r => r,
        }
    }

    /// a typedef that could not be read still declares its name, or every
    /// use of it would be an error
    fn type_of_failed(&mut self, start: usize) {
        if self.word_at(start) == "typedef" && self.i > start + 2 {
            if let (Tok::Id(n), Tok::Op(";")) = (self.toks[self.i - 2].t.clone(), &self.toks[self.i - 1].t) {
                self.typedefs.insert(n.clone());
                self.defined_types.insert(n.clone());
                self.declare(&n, true);
            }
        }
    }
}
